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
            "server:\n  socket: {}\n  cols: 140\nprocesses:\n{nodes}",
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

fn swap(socket: &Path, preset: &str) {
    let (head, body) = post_json(
        socket,
        "/pin",
        &format!(r#"{{"names":["app"],"preset":"{preset}"}}"#),
    );
    assert!(head.starts_with("HTTP/1.1 200"), "{head}: {body}");
}

#[test]
fn a_refused_swap_records_the_old_attempt_under_the_new_preset() {
    let dir = temp_e2e_dir("np-gate-swap-");
    let (_daemon, socket) = start(
        &dir,
        r#"
  - {name: broken, cmd: /bin/false}
  - name: app
    presets:
      - {name: old, cmd: /bin/sh, args: [-c, 'echo old-output; exec sleep 60']}
      - name: new
        cmd: /bin/true
        depends_on: [broken]
        postmortem:
          - {cmd: /bin/sh, args: [-c, 'echo new-hook="$NECROPROC_DEATH_REASON"']}
"#,
    );
    pin(&socket, "broken");
    wait_for_process(&socket, "broken", |p| p["state"].get("crashed").is_some());
    swap(&socket, "old");
    wait_for_dump(&socket, "app", "old-output");
    swap(&socket, "new");
    wait_for_process(&socket, "app", |p| p["state"] == "deps-failed");
    let dump = wait_for_dump(&socket, "app", "postmortem #1 ok");
    let death = dump.find("[new] · stopped #1 (deps-failed)").unwrap();
    assert!(dump.find("old-output").unwrap() < death);
    assert!(death < dump.find("new-hook=deps-failed").unwrap());
    assert_eq!(dump.matches("stopped #").count(), 1);
    assert!(!dump.contains("refused ("));
    assert_eq!(
        summary(&processes(&socket), "app")["last_death"],
        serde_json::json!({"attempt":1,"reason":"deps-failed"})
    );
}

#[test]
fn cold_pin_retry_and_childless_swap_each_leave_one_notice() {
    let dir = temp_e2e_dir("np-gate-hold-");
    let (_daemon, socket) = start(
        &dir,
        r#"
  - {name: broken, cmd: /nonexistent/necroproc-gate}
  - name: app
    presets:
      - {name: first, cmd: /bin/true, depends_on: [broken]}
      - {name: next, cmd: /bin/true, depends_on: [broken]}
"#,
    );
    swap(&socket, "first");
    wait_for_dump(&socket, "app", "spawn #1 (spawn) refused (deps-failed)");
    restart(&socket);
    wait_for_dump(
        &socket,
        "app",
        "spawn #1 (deps-retry) refused (deps-failed)",
    );
    swap(&socket, "next");
    let dump = wait_for_dump(
        &socket,
        "app",
        "[next] · spawn #1 (preset-swap) refused (deps-failed)",
    );
    assert_eq!(dump.matches("refused (").count(), 3, "{dump}");
    assert!(!dump.contains("stopped #"));
    let snapshot = processes(&socket);
    let app = summary(&snapshot, "app");
    assert_eq!(app["state"], "deps-failed");
    assert!(app["last_death"].is_null());
}

#[test]
fn refused_revive_keeps_the_original_crash_record() {
    let dir = temp_e2e_dir("np-gate-revive-");
    let (_daemon, socket) = start(
        &dir,
        r#"
  - {name: dep, cmd: /bin/sleep, args: ['60']}
  - {name: app, cmd: /bin/sh, args: [-c, 'exit 3'], depends_on: [dep]}
"#,
    );
    pin(&socket, "app");
    wait_for_dump(&socket, "app", "crashed #1 (exited (code 3))");
    let original = summary(&processes(&socket), "app")["last_death"].clone();
    necroproc::util::signal::signal_group(pid(&socket, "dep"), libc::SIGKILL);
    wait_for_process(&socket, "dep", |p| p["state"].get("crashed").is_some());
    restart(&socket);
    let dump = wait_for_dump(&socket, "app", "spawn #2 (revive) refused (restart failed)");
    assert_eq!(dump.matches("refused (").count(), 1);
    assert_eq!(summary(&processes(&socket), "app")["last_death"], original);
}

fn retry_with_failing_probe(dir: &Path) -> (Daemon, PathBuf, serde_json::Value) {
    let probe = dir.join("probe");
    let listener = UnixListener::bind(&probe).unwrap();
    let exit = dir.join("exit");
    // Config expansion turns $$$$ into the shell's $$ (its own PID).
    let (daemon, socket) = start(
        dir,
        &format!(
            r#"
  - name: dep
    cmd: /bin/sleep
    args: ['60']
    check:
      uds: {{path: {}, timeout: 2s}}
  - name: app
    cmd: /bin/sh
    args: [-c, 'until test -f {}; do sleep 0.05; done; echo still-running-$$$$; exit 3']
    depends_on: [dep]
"#,
            probe.display(),
            exit.display()
        ),
    );
    pin(&socket, "app");
    wait_for_process(&socket, "app", |p| p["state"] == "alive");
    drop(listener);
    necroproc::util::signal::signal_group(pid(&socket, "dep"), libc::SIGKILL);
    wait_for_process(&socket, "app", |p| is_degraded(p, "dependency"));
    let before = summary(&processes(&socket), "app").clone();
    restart(&socket);
    wait_for_process(&socket, "dep", |p| p["state"] == "rising");
    (daemon, socket, before)
}

#[test]
fn retry_refusal_with_a_live_child_writes_only_a_notice() {
    let dir = temp_e2e_dir("np-gate-live-");
    let (_daemon, socket, before) = retry_with_failing_probe(&dir);
    let dump = wait_for_dump(
        &socket,
        "app",
        "spawn #2 (deps-retry) refused (degraded deps)",
    );
    assert_eq!(dump.matches("refused (").count(), 1);
    let snapshot = processes(&socket);
    let app = summary(&snapshot, "app");
    assert!(is_degraded(app, "dependency"));
    let original = before["pid"].as_u64().unwrap();
    assert_eq!(app["pid"], original);
    assert!(app["uptime_ms"].as_u64().unwrap() > before["uptime_ms"].as_u64().unwrap());
    assert!(app["last_death"].is_null());
    // The original attempt still owns the PTY and can exit normally.
    std::fs::write(dir.join("exit"), "").unwrap();
    let dump = wait_for_dump(&socket, "app", "crashed #1 (exited (code 3))");
    assert!(
        dump.contains(&format!("still-running-{original}")),
        "{dump}"
    );
}

#[test]
fn self_exit_during_a_refused_retry_gets_only_the_crash_line() {
    let dir = temp_e2e_dir("np-gate-exit-");
    let (_daemon, socket, _) = retry_with_failing_probe(&dir);
    std::fs::write(dir.join("exit"), "").unwrap();
    let dump = wait_for_dump(&socket, "app", "crashed #1 (exited (code 3))");
    assert_eq!(dump.matches("crashed #").count(), 1);
    assert!(
        !dump.contains("refused (") && !dump.contains("stopped #"),
        "{dump}"
    );
    assert_eq!(
        summary(&processes(&socket), "app")["last_death"]["reason"]["crashed"]["exited"],
        3
    );
}
