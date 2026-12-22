//! The spawn gate accepts live but unwell dependencies without
//! repairing them or propagating their degradation.

use std::os::unix::net::UnixListener;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

fn start(dir: &Path, nodes: &str) -> (Daemon, PathBuf) {
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\nprocesses:\n{nodes}",
            socket.display()
        ),
    )
    .unwrap();
    let daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    (daemon, socket)
}

fn pin(socket: &Path, name: &str) {
    let (head, body) = post_json(socket, "/pin", &format!(r#"{{"names":["{name}"]}}"#));
    assert!(head.starts_with("HTTP/1.1 200"), "{head}: {body}");
}

fn restart(socket: &Path) {
    let (head, body) = post_json(socket, "/processes/app/restart", "{}");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}: {body}");
}

fn pid(socket: &Path, name: &str) -> u32 {
    summary(&processes(socket), name)["pid"].as_u64().unwrap() as u32
}

fn kill_leaf(socket: &Path) {
    necroproc::util::signal::signal_group(pid(socket, "leaf"), libc::SIGKILL);
    wait_for_process(socket, "dep", |p| is_degraded(p, "dependency"));
}

fn assert_open(socket: &Path, since: Instant, restarts: u64, cause: &str, original: u32) {
    wait_for_process(socket, "app", |p| {
        p["state"] == "alive" && p["restarts"] == restarts
    });
    assert!(
        since.elapsed() < Duration::from_secs(1),
        "gate took {:?}",
        since.elapsed()
    );
    let snapshot = processes(socket);
    let dep = summary(&snapshot, "dep");
    assert!(is_degraded(dep, cause), "{dep}");
    assert_eq!(dep["pid"], original);
    assert_eq!(dep["restarts"], 0);
}

#[test]
fn pin_and_live_restart_over_a_failed_probe_reuse_the_degraded_attempt() {
    let dir = temp_e2e_dir("np-gate-check-");
    let path = dir.join("probe");
    let listener = UnixListener::bind(&path).unwrap();
    let (_daemon, socket) = start(
        &dir,
        &format!(
            r#"
  - name: dep
    cmd: /bin/sleep
    args: ['60']
    check:
      uds: {{path: {}, frequency: 100ms}}
  - {{name: app, cmd: /bin/sleep, args: ['60'], depends_on: [dep]}}
"#,
            path.display()
        ),
    );
    pin(&socket, "dep");
    wait_for_process(&socket, "dep", |p| p["health"] == "healthy");
    let original = pid(&socket, "dep");
    drop(listener);
    wait_for_process(&socket, "dep", |p| {
        is_degraded(p, "check") && p["health"] == "failed"
    });

    let since = Instant::now();
    pin(&socket, "app");
    assert_open(&socket, since, 0, "check", original);
    let since = Instant::now();
    restart(&socket);
    assert_open(&socket, since, 1, "check", original);
}

const CHAIN: &str = r#"
  - {name: leaf, cmd: /bin/sleep, args: ['60']}
  - {name: dep, cmd: /bin/sleep, args: ['60'], depends_on: [leaf]}
"#;

#[test]
fn pin_over_a_dependency_degradation_stops_at_the_live_middle() {
    let dir = temp_e2e_dir("np-gate-deps-");
    let (_daemon, socket) = start(
        &dir,
        &format!("{CHAIN}  - {{name: app, cmd: /bin/sleep, args: ['60'], depends_on: [dep]}}\n"),
    );
    pin(&socket, "dep");
    wait_for_process(&socket, "dep", |p| p["state"] == "alive");
    let original = pid(&socket, "dep");
    kill_leaf(&socket);
    let since = Instant::now();
    pin(&socket, "app");
    assert_open(&socket, since, 0, "dependency", original);
    assert!(summary(&processes(&socket), "leaf")["state"]["crashed"].is_object());
}

#[test]
fn a_dead_dep_refuses_fast_then_retry_passes_a_degraded_sibling() {
    let dir = temp_e2e_dir("np-gate-retry-");
    let path = dir.join("probe");
    let (_daemon, socket) = start(
        &dir,
        &format!(
            r#"{CHAIN}
  - name: blocker
    cmd: /bin/sleep
    args: ['60']
    check:
      uds: {{path: {}, timeout: 500ms}}
  - {{name: app, cmd: /bin/sleep, args: ['60'], depends_on: [dep, blocker]}}
"#,
            path.display()
        ),
    );
    pin(&socket, "app");
    wait_for_process(&socket, "blocker", |p| p["state"].get("crashed").is_some());
    wait_for_process(&socket, "app", |p| p["state"] == "deps-failed");
    let original = pid(&socket, "dep");
    kill_leaf(&socket);
    // Only blocker needs a fresh attempt. The cascade must not
    // descend through the still-running dep to re-kick leaf.
    let _listener = UnixListener::bind(&path).unwrap();
    let since = Instant::now();
    restart(&socket);
    assert_open(&socket, since, 0, "dependency", original);
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "blocker")["state"], "alive");
    assert!(summary(&snapshot, "leaf")["state"]["crashed"].is_object());
    assert_eq!(summary(&snapshot, "leaf")["restarts"], 0);
}
