//! DEFERRED DEPENDENCIES (item 104), end-to-end against the real daemon
//! binary and real poltergeist children on PTYs.
//!
//! A `deferred: true` dependency inverts the gate: the PARENT starts
//! without waiting, and the deferred process starts only after every
//! dependee raising it has resolved (regardless of outcome).
//!
//! Readiness is held deterministically by poltergeist's
//! `--http-healthcheck-flip` (the endpoint answers 404 until the flip
//! file exists), so every "has not started yet" assertion is a state
//! read, never a timing bet:
//!
//! 1. `deferred_dep_waits_for_parent_readiness_and_pin_returns_on_root`
//! 2. `pin_returns_before_a_slow_deferred_dep_finishes_raising`
//! 3. `sibling_spawn_failure_still_releases_the_deferred_dep`
//! 4. `multi_hop_fan_in_starts_the_last_deferred_after_every_dependee`
//! 5. `multi_hop_chain_without_fan_in_lets_tail_deferred_start_after_its_own_dependee`
//! 6. `mid_life_crash_of_the_deferred_dep_degrades_the_parent_and_revival_recovers`
//! 7. `mid_raise_unpin_never_spawns_the_solely_held_deferred_dep`
//! 8. `direct_pin_of_a_deferred_process_starts_immediately`
//! 9. `deferred_rides_the_wire_status_and_describe`
//! 10. `config_apply_syncs_deferred_before_the_next_retry`
//! 11. `a_deferred_cycle_refuses_at_config_verify`

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// A process whose readiness is held back until `flip` exists.
fn held_process(poltergeist: &str, name: &str, port: u16, flip: &Path, extra: &str) -> String {
    format!(
        "  - name: {name}\n\
         \x20   cmd: {poltergeist}\n\
         \x20   args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n\
         {extra}\
         \x20   check:\n\
         \x20     http:\n\
         \x20       url: \"http://127.0.0.1:{port}/healthz\"\n",
        flip.display()
    )
}

/// A config header naming the socket.
fn header(socket: &Path) -> String {
    format!(
        "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n",
        socket.display()
    )
}

/// A quiet forever-running poltergeist.
fn quiet(poltergeist: &str, name: &str, extra: &str) -> String {
    format!("  - name: {name}\n    cmd: {poltergeist}\n    args: []\n{extra}")
}

/// Hold all reservations until the last port has been chosen.
fn free_ports<const N: usize>() -> [u16; N] {
    let listeners = std::array::from_fn(|_| {
        std::net::TcpListener::bind("127.0.0.1:0").expect("bind an ephemeral port")
    });
    listeners.map(|listener| listener.local_addr().unwrap().port())
}

#[test]
fn paired_ports_are_distinct_and_ready_for_handoff() {
    let _tcp = crate::tcp_permit();
    let [first, second] = free_ports();
    assert_ne!(first, second);
    let _listeners = [first, second].map(|port| {
        std::net::TcpListener::bind(("127.0.0.1", port)).expect("reservation released")
    });
}

/// A fresh E2E dir with its runtime socket path.
fn world(tag: &str) -> (TempDir, PathBuf) {
    let dir = temp_e2e_dir(tag);
    let socket = dir.join("daemon.sock");
    (dir, socket)
}

/// POST a pin from a background thread — the plain face HOLDS until the
/// roots land, so the test keeps reading `/processes` meanwhile.
fn pin_in_background(socket: PathBuf, names: &[&str]) -> std::thread::JoinHandle<(String, String)> {
    let body = serde_json::json!({ "names": names }).to_string();
    std::thread::spawn(move || {
        post_json_with_timeout(&socket, "/pin", &body, Duration::from_secs(20))
    })
}

/// The deferred dep's parked shape: `summoning`, no pid, zero attempts.
fn assert_parked(snapshot: &serde_json::Value, name: &str, what: &str) {
    let proc = summary(snapshot, name);
    assert_eq!(
        proc["state"], "summoning",
        "{what}: {name} is parked: {proc}"
    );
    assert!(
        proc["pid"].is_null(),
        "{what}: {name} has no pid yet: {proc}"
    );
    assert_eq!(proc["restarts"], 0, "{what}: {name} never spawned: {proc}");
}

#[test]
fn deferred_dep_waits_for_parent_readiness_and_pin_returns_on_root() {
    let _tcp = crate::tcp_permit();
    let (dir, socket) = world("necroproc-e2e-dfr-wait-");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let [port] = free_ports();
    let flip = dir.join("a-ready");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "{}{}{}",
            header(&socket),
            quiet(poltergeist, "c", "    deferred: true\n"),
            held_process(poltergeist, "a", port, &flip, "    depends_on: [c]\n"),
        ),
    )
    .expect("write config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let pin = pin_in_background(socket.clone(), &["a"]);
    wait_for_process(&socket, "a", |p| p["state"] == "rising");
    // The parent is `rising` (check pending) and the deferred dep is
    // parked — the inversion: `a` did NOT wait for `c`.
    std::thread::sleep(Duration::from_millis(400));
    let snapshot = processes(&socket);
    assert_parked(&snapshot, "c", "while the parent proves its check");
    assert_eq!(summary(&snapshot, "a")["state"], "rising");
    assert!(!pin.is_finished(), "the pin holds on the ROOT only");

    // The root resolves — the pin returns at once, `c` rises after.
    std::fs::write(&flip, "").expect("flip the parent's readiness");
    let (head, body) = pin.join().expect("pin thread");
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    wait_for_process(&socket, "c", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "a")["state"], "alive");
    let a_up = summary(&snapshot, "a")["uptime_ms"]
        .as_u64()
        .expect("a uptime");
    let c_up = summary(&snapshot, "c")["uptime_ms"]
        .as_u64()
        .expect("c uptime");
    assert!(
        c_up < a_up,
        "the deferred dep is YOUNGER than its parent: a={a_up}ms c={c_up}ms"
    );
    assert_eq!(summary(&snapshot, "c")["deferred"], true);
    assert_eq!(summary(&snapshot, "a")["deferred"], false);

    let _ = post_json(&socket, "/shutdown", "");
}

#[test]
fn pin_returns_before_a_slow_deferred_dep_finishes_raising() {
    let _tcp = crate::tcp_permit();
    let (dir, socket) = world("necroproc-e2e-dfr-slow-");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let [port_c] = free_ports();
    let flip_c = dir.join("c-ready");
    let config = dir.join("necroproc.yaml");
    // `c` holds its own HTTP readiness check behind `flip_c`, so it
    // cannot reach `alive` until AFTER `pin` has already returned.
    std::fs::write(
        &config,
        format!(
            "{}{}{}",
            header(&socket),
            held_process(poltergeist, "c", port_c, &flip_c, "    deferred: true\n"),
            quiet(poltergeist, "a", "    depends_on: [c]\n"),
        ),
    )
    .expect("write config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let started = Instant::now();
    let (head, body) = post_json_with_timeout(
        &socket,
        "/pin",
        r#"{"names":["a"]}"#,
        Duration::from_secs(20),
    );
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the pin returned on the root's landing, not the deferred dep's: {:?}",
        started.elapsed()
    );
    // `a` is already `alive`, while `c` is still proving its own check.
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "a")["state"], "alive");
    assert_ne!(
        summary(&snapshot, "c")["state"],
        "alive",
        "the deferred dep is still raising after the pin returned: {snapshot}"
    );

    std::fs::write(&flip_c, "").expect("flip c readiness");
    wait_for_process(&socket, "c", |p| p["state"] == "alive");

    let _ = post_json(&socket, "/shutdown", "");
}

#[test]
fn sibling_spawn_failure_still_releases_the_deferred_dep() {
    let _tcp = crate::tcp_permit();
    let (dir, socket) = world("necroproc-e2e-dfr-sib-");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let [port] = free_ports();
    let flip = dir.join("a-ready");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "{}{}{}{}",
            header(&socket),
            quiet(poltergeist, "c", "    deferred: true\n"),
            held_process(poltergeist, "a", port, &flip, "    depends_on: [c]\n"),
            "  - name: b\n    cmd: /nonexistent/necroproc-deferred-b\n    depends_on: [c]\n"
        ),
    )
    .expect("write config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let pin = pin_in_background(socket.clone(), &["a", "b"]);
    wait_for_process(&socket, "b", |p| p["state"]["crashed"] == "spawn_failed");
    wait_for_process(&socket, "a", |p| p["state"] == "rising");
    // `b` already crashed (its permit dropped), while `a` is still
    // proving its check — `c` MUST keep waiting for `a`.
    std::thread::sleep(Duration::from_millis(300));
    let snapshot = processes(&socket);
    assert_parked(
        &snapshot,
        "c",
        "one sibling crashed, the other still rising",
    );
    assert!(!pin.is_finished(), "the swarm holds on `a`");

    // Once `a` resolves, `c` rises even though `b` failed spawn.
    std::fs::write(&flip, "").expect("flip a readiness");
    let (head, body) = pin.join().expect("pin thread");
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    wait_for_process(&socket, "c", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "a")["state"], "alive");
    assert_eq!(summary(&snapshot, "b")["state"]["crashed"], "spawn_failed");

    let _ = post_json(&socket, "/shutdown", "");
}

#[test]
fn multi_hop_fan_in_starts_the_last_deferred_after_every_dependee() {
    let _tcp = crate::tcp_permit();
    // Topology: `a -> c(deferred) -> d -> e(deferred)` AND `a -> e(deferred)`.
    // Both `a` and `d` hold readiness behind separate flip files so we
    // verify the full causality order deterministically:
    // 1. `d` (normal dep of `c`) starts immediately alongside `a` without
    //    waiting for `a`, `c`, or `e`.
    // 2. Flip `a` first -> `a` lands `alive`, `pin` returns 200, yet
    //    BOTH `c` (normal dep gate on `d`) and `e` (pre-claimed `(d, e)`
    //    permit) stay parked at `summoning`!
    // 3. Flip `d` -> `d` lands `alive`, and ONLY THEN do `c` and `e` spawn!
    let (dir, socket) = world("necroproc-e2e-dfr-fan-");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let [port_a, port_d] = free_ports();
    let flip_a = dir.join("a-ready");
    let flip_d = dir.join("d-ready");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "{}{}{}{}{}",
            header(&socket),
            quiet(poltergeist, "e", "    deferred: true\n"),
            held_process(poltergeist, "d", port_d, &flip_d, "    depends_on: [e]\n"),
            quiet(
                poltergeist,
                "c",
                "    deferred: true\n    depends_on: [d]\n"
            ),
            held_process(
                poltergeist,
                "a",
                port_a,
                &flip_a,
                "    depends_on: [c, e]\n"
            ),
        ),
    )
    .expect("write config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let pin = pin_in_background(socket.clone(), &["a"]);
    wait_for_process(&socket, "a", |p| p["state"] == "rising");
    wait_for_process(&socket, "d", |p| p["state"] == "rising");
    std::thread::sleep(Duration::from_millis(250));
    let snapshot = processes(&socket);
    assert_parked(&snapshot, "c", "c waits on a and d");
    assert_parked(&snapshot, "e", "e waits on both a and d");

    // Flip `a` first: `pin a` returns immediately while `d` is still rising.
    std::fs::write(&flip_a, "").expect("flip a");
    let (head, body) = pin.join().expect("pin thread");
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    std::thread::sleep(Duration::from_millis(300));
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "a")["state"], "alive");
    assert_eq!(summary(&snapshot, "d")["state"], "rising");
    assert_parked(&snapshot, "c", "c still waits on its normal dep d");
    assert_parked(
        &snapshot,
        "e",
        "e still waits on d even after a resolved (fan-in pre-claim)",
    );

    // Now flip `d`: both `c` and `e` unblock and land `alive`.
    std::fs::write(&flip_d, "").expect("flip d");
    wait_for_process(&socket, "d", |p| p["state"] == "alive");
    wait_for_process(&socket, "c", |p| p["state"] == "alive");
    wait_for_process(&socket, "e", |p| p["state"] == "alive");

    let _ = post_json(&socket, "/shutdown", "");
}

#[test]
fn multi_hop_chain_without_fan_in_lets_tail_deferred_start_after_its_own_dependee() {
    let _tcp = crate::tcp_permit();
    // Same chain WITHOUT `a -> e(deferred)`: `e` answers to `d` alone,
    // so flipping `d` first starts `e` while `a` is still `rising` and
    // `c` stays parked behind `a`.
    let (dir, socket) = world("necroproc-e2e-dfr-chain-");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let [port_a, port_d] = free_ports();
    let flip_a = dir.join("a-ready");
    let flip_d = dir.join("d-ready");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "{}{}{}{}{}",
            header(&socket),
            quiet(poltergeist, "e", "    deferred: true\n"),
            held_process(poltergeist, "d", port_d, &flip_d, "    depends_on: [e]\n"),
            quiet(
                poltergeist,
                "c",
                "    deferred: true\n    depends_on: [d]\n"
            ),
            held_process(poltergeist, "a", port_a, &flip_a, "    depends_on: [c]\n"),
        ),
    )
    .expect("write config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let pin = pin_in_background(socket.clone(), &["a"]);
    wait_for_process(&socket, "a", |p| p["state"] == "rising");
    wait_for_process(&socket, "d", |p| p["state"] == "rising");
    std::thread::sleep(Duration::from_millis(200));
    let snapshot = processes(&socket);
    assert_parked(&snapshot, "c", "c waits on a");
    assert_parked(&snapshot, "e", "e waits on d");

    // Flip `d` while `a` stays `rising`: `e` starts immediately, `c` stays parked!
    std::fs::write(&flip_d, "").expect("flip d");
    wait_for_process(&socket, "d", |p| p["state"] == "alive");
    wait_for_process(&socket, "e", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "a")["state"],
        "rising",
        "e rose while a is still proving its check — no fan-in edge: {snapshot}"
    );
    assert_parked(&snapshot, "c", "c still waits on a");

    std::fs::write(&flip_a, "").expect("flip a");
    let (head, body) = pin.join().expect("pin thread");
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    wait_for_process(&socket, "c", |p| p["state"] == "alive");

    let _ = post_json(&socket, "/shutdown", "");
}

#[test]
fn mid_life_crash_of_the_deferred_dep_degrades_the_parent_and_revival_recovers() {
    let (dir, socket) = world("necroproc-e2e-dfr-crash-");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "{}{}{}",
            header(&socket),
            quiet(poltergeist, "c", "    deferred: true\n"),
            quiet(poltergeist, "a", "    depends_on: [c]\n"),
        ),
    )
    .expect("write config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    pin_and_wait(&socket, &["a"]);
    wait_for_process(&socket, "c", |p| p["state"] == "alive");
    let a_pid = summary(&processes(&socket), "a")["pid"].clone();

    // Kill the deferred dep mid-life: the parent degrades (`degraded(dependency)`),
    // keeping its PID; reviving `c` restarts without deadlock (no banish)
    // and auto-recovers `a` to `alive` with the same PID.
    let c_pid = summary(&processes(&socket), "c")["pid"]
        .as_u64()
        .expect("c pid") as i32;
    unsafe {
        libc::kill(c_pid, libc::SIGKILL);
    }
    wait_for_process(&socket, "c", |p| p["state"].get("crashed").is_some());
    wait_for_process(&socket, "a", |p| is_degraded(p, "dependency"));
    assert_eq!(summary(&processes(&socket), "a")["pid"], a_pid);

    let (head, body) = post_json(&socket, "/processes/c/restart", "{}");
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    wait_for_process(&socket, "c", |p| p["state"] == "alive");
    wait_for_process(&socket, "a", |p| p["state"] == "alive");
    assert_eq!(
        summary(&processes(&socket), "a")["pid"],
        a_pid,
        "parent recovered without restarting"
    );

    let _ = post_json(&socket, "/shutdown", "");
}

#[test]
fn mid_raise_unpin_never_spawns_the_solely_held_deferred_dep() {
    let _tcp = crate::tcp_permit();
    let (dir, socket) = world("necroproc-e2e-dfr-unpin-");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let [port] = free_ports();
    let flip = dir.join("a-ready");
    let marker = dir.join("c-spawned");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "{}{}  - name: c\n    cmd: /bin/sh\n    args: [-c, 'touch {} && sleep 30']\n    deferred: true\n",
            header(&socket),
            held_process(poltergeist, "a", port, &flip, "    depends_on: [c]\n"),
            marker.display(),
        ),
    )
    .expect("write config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let pin = pin_in_background(socket.clone(), &["a"]);
    wait_for_process(&socket, "a", |p| p["state"] == "rising");
    wait_for_process(&socket, "c", |p| p["state"] == "summoning");

    // Unpin `a` mid-raise: `banish(a)` flips solely-held `c` to `dying`
    // BEFORE releasing `a`'s deferred permit — `c` must banish without
    // ever exec'ing its command (`marker` never created).
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["a"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    let (pin_head, pin_body) = pin.join().expect("pin thread");
    assert!(
        pin_head.starts_with("HTTP/1.1 2"),
        "user-dropped mid-raise pin concludes cleanly: {pin_head} {pin_body}"
    );
    wait_for_process(&socket, "a", |p| p["state"] == "banished");
    wait_for_process(&socket, "c", |p| p["state"] == "banished");
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        !marker.exists(),
        "solely-held deferred dep must NEVER spawn during mid-raise unpin"
    );

    let _ = post_json(&socket, "/shutdown", "");
}

#[test]
fn direct_pin_of_a_deferred_process_starts_immediately() {
    let (dir, socket) = world("necroproc-e2e-dfr-dir-");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "{}{}",
            header(&socket),
            quiet(poltergeist, "sidecar", "    deferred: true\n"),
        ),
    )
    .expect("write config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    pin_and_wait(&socket, &["sidecar"]);
    assert_eq!(summary(&processes(&socket), "sidecar")["deferred"], true);

    // Unpin banishes cleanly (resetting `DeferredGate`), and a second
    // direct pin rises again cleanly.
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["sidecar"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    wait_for_process(&socket, "sidecar", |p| p["state"] == "banished");

    pin_and_wait(&socket, &["sidecar"]);
    assert_eq!(summary(&processes(&socket), "sidecar")["restarts"], 1);

    let _ = post_json(&socket, "/shutdown", "");
}

#[test]
fn deferred_rides_the_wire_status_and_describe() {
    let dir = temp_e2e_dir("necroproc-e2e-dfr-cli-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent")).expect("mkdir");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "{}\
             \x20 - name: sidecar\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n\
             \x20   deferred: true\n\
             \x20 - name: worker\n\
             \x20   presets:\n\
             \x20     - name: bg\n\
             \x20       cmd: {poltergeist}\n\
             \x20       args: []\n\
             \x20       deferred: true\n\
             \x20     - name: fg\n\
             \x20       cmd: {poltergeist}\n\
             \x20       args: []\n\
             \x20 - name: app\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n\
             \x20   depends_on: [sidecar, worker]\n",
            header(&socket),
        ),
    )
    .expect("write config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    pin_and_wait(&socket, &["app"]);
    wait_for_process(&socket, "sidecar", |p| p["state"] == "alive");
    wait_for_process(&socket, "worker", |p| p["state"] == "alive");

    // `status` marks implicit-default `sidecar` and explicit preset `[bg]`.
    let status = run_cli(&dir, &["status", "--nerd-font"]);
    assert!(status.status.success(), "{:?}", status.status);
    let stdout = String::from_utf8_lossy(&status.stdout);
    assert!(
        stdout.contains("sidecar · alive") && stdout.contains("· deferred"),
        "status renders deferred marker on sidecar: {stdout}"
    );
    assert!(
        stdout.contains("[bg] · selected · default · deferred"),
        "status renders deferred marker on preset row: {stdout}"
    );

    // `describe` prints `- **Deferred:** true` on implicit-default
    // `sidecar` and on `worker`'s `### bg` preset only.
    let desc = run_cli(&dir, &["describe"]);
    assert!(desc.status.success(), "{:?}", desc.status);
    let md = String::from_utf8_lossy(&desc.stdout);
    assert!(
        md.contains("\n## sidecar") && md.contains("- **Deferred:** true"),
        "describe speaks Deferred on sidecar: {md}"
    );
    assert!(
        md.contains("\n### bg\n\n- **Command:**") && md.contains("\n### fg"),
        "describe speaks both presets: {md}"
    );
    // Exactly two `- **Deferred:** true` bullets: `sidecar` and `worker / bg`.
    assert_eq!(
        md.matches("- **Deferred:** true").count(),
        2,
        "non-deferred `app` and `worker / fg` omit the bullet: {md}"
    );

    let _ = post_json(&socket, "/shutdown", "");
}

#[test]
fn config_apply_syncs_deferred_before_the_next_retry() {
    let _tcp = crate::tcp_permit();
    let dir = temp_e2e_dir("dfr-apply-");
    let socket = dir.join(".necroproc/daemon.sock");
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    let flip = dir.join("ready");
    std::fs::write(&flip, "").unwrap();
    let [app_port, dep_port] = free_ports();
    let write = |deferred| {
        std::fs::write(
            &config,
            format!(
                "{}{}{}",
                header(&socket),
                held_process(
                    poltergeist,
                    "app",
                    app_port,
                    &flip,
                    "    depends_on: [dep]\n"
                ),
                held_process(
                    poltergeist,
                    "dep",
                    dep_port,
                    &flip,
                    &format!("    deferred: {deferred}\n")
                ),
            ),
        )
        .unwrap();
    };
    write(false);
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["app"]);

    for deferred in [true, false] {
        let before = processes(&socket);
        write(deferred);
        wait_for_pending(&socket);
        let apply = run_cli(
            &dir,
            &["config", "apply", "--config", config.to_str().unwrap()],
        );
        assert!(apply.status.success(), "{apply:?}");
        let after = processes(&socket);
        for name in ["app", "dep"] {
            assert_eq!(summary(&after, name)["pid"], summary(&before, name)["pid"]);
        }
        let dep = summary(&after, "dep");
        assert_eq!(dep["deferred"], deferred);
        for (args, marker) in [
            (&["status", "--nerd-font"][..], "· deferred"),
            (&["describe"][..], "- **Deferred:** true"),
        ] {
            let output = run_cli(&dir, args);
            assert!(output.status.success(), "{output:?}");
            let text = String::from_utf8_lossy(&output.stdout);
            assert_eq!(text.contains(marker), deferred, "{text}");
        }

        // Hold both checks closed. Only the first process can reach
        // Rising; the other must stay behind its gate until the flip.
        std::fs::remove_file(&flip).unwrap();
        let pid = dep["pid"].as_i64().unwrap() as i32;
        assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
        wait_for_process(&socket, "app", |p| is_degraded(p, "dependency"));
        let (head, body) = post_json(&socket, "/processes/app/restart", "{}");
        assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
        let (first, second) = if deferred {
            ("app", "dep")
        } else {
            ("dep", "app")
        };
        wait_for_process(&socket, first, |p| p["state"] == "rising");
        assert_eq!(
            summary(&processes(&socket), second)["state"],
            "retrying-deps"
        );
        std::fs::write(&flip, "").unwrap();
        for name in [first, second] {
            wait_for_process(&socket, name, |p| p["state"] == "alive");
        }
    }
    let _ = post_json(&socket, "/shutdown", "");
}

#[test]
fn a_deferred_cycle_refuses_at_config_verify() {
    let (dir, socket) = world("necroproc-e2e-dfr-cyc-");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "{}\
             \x20 - name: a\n\
             \x20   cmd: /usr/bin/true\n\
             \x20   depends_on: [b]\n\
             \x20 - name: b\n\
             \x20   cmd: /usr/bin/true\n\
             \x20   depends_on: [a]\n\
             \x20   deferred: true\n",
            header(&socket),
        ),
    )
    .expect("write cyclic deferred config");

    let output = run_cli(
        &dir,
        &[
            "config",
            "verify",
            "--config",
            config.to_str().expect("utf8"),
        ],
    );
    assert!(
        !output.status.success(),
        "deferred cycle must refuse at config verify"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("`b`") && stderr.contains("deferred: true") && stderr.contains("cycle"),
        "verdict names the deferred cycle member: {stderr}"
    );
}
