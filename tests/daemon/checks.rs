//! The latch checks and the gates: the log line, the survival
//! deadline, the death before it; the http / port / uds gates on the
//! flip, the stalled responder's timeout.

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The checked forest: postgres echoes the magic line one second into
/// its attempt; api depends on it. The gate holds api's pin until the
/// line LANDS — spawned-is-not-ready, the whole point of the check.
fn write_checked_config(
    dir: &Path,
    socket: &Path,
    magic: &str,
    delay: bool,
    timeout: Option<u64>,
) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let postgres_args = if delay {
        format!("-c, \"sleep 1; echo {magic}; exec sleep 60\"")
    } else {
        "-c, \"exec sleep 60\"".to_string()
    };
    let timeout_line = match timeout {
        Some(secs) => format!("\n        timeout: {secs}"),
        None => String::new(),
    };
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: /bin/sh\n    args: [{postgres_args}]\n    check:\n      log:\n        pattern: \"{magic}\"{timeout_line}\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// The log-line watch, black-box: the check gates BOTH the dep's
/// readiness and its dependents' gates. Postgres executes `rising` —
/// not `alive` — until the magic line lands: the check IS the
/// rising → alive transition, and api's birth gate (the birth law —
/// the catalog rises with the daemon) holds through the whole window,
/// walking the moment the latch flips. The implicit default is also on
/// the row: api has no check, so its fact stays `none` — byte-for-byte
/// yesterday's world.
#[test]
fn a_log_check_holds_the_gate_until_the_line_lands() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_checked_config(&dir, &socket, "database system is ready", true, None);

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PINS claim the pair — off-thread (the reply is the settled
    // arc). postgres's pending phase is observable while ITS gate
    // holds; api's walk gates on postgres — the dep gate WAITS through
    // the pending phase and opens at the latch.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });
    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert_eq!(
        api["health"], "none",
        "no check configured: the quiet default"
    );

    // The HOLD: postgres is up, its line is not yet spoken — the gate
    // must keep api out of `Alive` for the whole pending window
    // (however long load makes it; the echo is a fixture-second away,
    // and an early spawn is a broken gate). The window's end is the
    // latch flip itself — read from the daemon, never a clock.
    let hold = Instant::now();
    loop {
        let snapshot = processes(&socket);
        let postgres = summary(&snapshot, "postgres");
        if postgres["state"] != "rising" || postgres["health"] != "pending" {
            break;
        }
        let api = summary(&snapshot, "api");
        assert!(
            api["state"] != "alive",
            "the gate held through the pending window: {api}"
        );
        assert!(
            hold.elapsed() < Duration::from_secs(10),
            "the pending window never closed: {snapshot}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // The line lands (~1s), the latch flips rising → alive (the
    // check GATES the transition — alive means ready), the gate
    // opens, api walks.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    wait_for_dump(&socket, "api", "server-up");
    pin.join().expect("the pin thread");
    api_pin.join().expect("the api pin thread");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The verdict, black-box: a check that never passes burns ITS OWN
/// verdict window (two seconds, explicit), and the DAEMON declares it —
/// the attempt is killed and lands a corpse speaking
/// `healthcheck-failed`. The birth raises run the whole arc — no pin
/// needed: api's gate aborts on the crash (Never — no 30s burn) and
/// lands the initial-raise hold, the crashed dep HELD beneath it.
#[test]
fn a_check_that_never_passes_kills_the_attempt_as_healthcheck_failed() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-check-refusal-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_checked_config(&dir, &socket, "never spoken", false, Some(2));

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PIN claims postgres — off-thread (the reply is the settled
    // arc); the check arms pending at the raise.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });

    // Mid-window: the gate still holds — api is not alive, the check
    // still pending.
    std::thread::sleep(Duration::from_millis(800));
    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert!(
        api["state"] != "alive",
        "the gate still holds mid-window: {api}"
    );

    // THE VERDICT: the two-second window burns out, the daemon kills
    // the attempt, and the death speaks its own reason — the banner's
    // words land on the screen, the twin record rides the wire, and
    // the fact retires with the attempt.
    wait_for_dump(&socket, "postgres", "crashed #1 (healthcheck-failed)");
    wait_for_process(&socket, "postgres", |p| {
        p["last_death"]["reason"]["crashed"] == "healthcheck_failed"
    });
    pin.join().expect("the pin thread");
    let snapshot = processes(&socket);
    let postgres = summary(&snapshot, "postgres");
    assert_eq!(
        postgres["last_death"]["attempt"], 1,
        "the witnessed ending, in the banner's vocabulary: {postgres}"
    );
    assert_eq!(
        postgres["health"], "none",
        "the fact speaks only for a live attempt: {postgres}"
    );

    // THE RETENTION LAW: api's pin walks against the CORPSE — the
    // gate refuses on sight and the hold lands. api keeps its
    // announced selection and HOLDS the crashed dep; restart is the
    // retry verb that completes the arc.
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");
    api_pin.join().expect("the api pin thread");
    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert_eq!(api["state"], "deps-failed", "the hold, not a revert: {api}");
    assert_eq!(
        api["active_preset"], "production",
        "the raise target is kept: {api}"
    );
    // The corpse is HELD, not released: it stays `crashed` — a released
    // corpse would have banished the moment the walk's refs dropped.
    let snapshot = processes(&socket);
    let postgres = summary(&snapshot, "postgres");
    assert!(
        postgres["state"].get("crashed").is_some(),
        "the held corpse stands: {postgres}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The survival proxy, black-box: a PURE sleeper — silent, nothing to
/// scan — proves itself by still running when its window closes. The
/// check gates BOTH the transition and the dependent's gate: postgres
/// executes `rising` with `health: pending` for the whole window, and
/// healthy lands exactly at the deadline, where api's gate opens.
#[test]
fn a_survival_check_holds_the_gate_until_the_deadline() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-survive-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: /bin/sh\n    args: [-c, \"exec sleep 60\"]\n    check:\n      timeout: \"2s\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PINS claim the pair — off-thread (the reply is the settled
    // arc): the sleeper's pending window and api's gated walk.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });

    // The pending phase: the sleeper executes but is not ready — the
    // clock alone decides, and it is two seconds away.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });

    // The HOLD: through the pending window the gate keeps api out of
    // `Alive` (the deadline is more than a second away; an early
    // spawn is a broken gate).
    let hold = Instant::now();
    while Instant::now().duration_since(hold) < Duration::from_millis(600) {
        let snapshot = processes(&socket);
        let api = summary(&snapshot, "api");
        assert!(
            api["state"] != "alive",
            "the gate held through the pending window: {api}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // The deadline lands, the latch flips rising → alive (survival
    // IS readiness — the cheap proxy), the gate opens, api walks.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    pin.join().expect("the pin thread");
    api_pin.join().expect("the api pin thread");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The survival proxy's other half, black-box: a script that exits at
/// the two-second mark never meets its ten-second deadline, and the
/// crash path's ending aborts the gate — no verdict is named (the
/// `healthcheck-failed` ending draws nothing for a survival check),
/// and the gate never opens on a corpse.
#[test]
fn a_death_before_the_survival_deadline_never_opens_the_gate() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-survive-refusal-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: /bin/sh\n    args: [-c, \"sleep 2\"]\n    check:\n      timeout: 10\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PIN claims postgres — off-thread, because the pin's reply is
    // the SETTLED arc: the pending phase is observable only while the
    // walk runs. The check arms pending at the raise — the clock
    // starts, and the script's own two-second life ends first.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });

    // THE DEATH: a clean exit is still an ending — the attempt never
    // met its deadline, the death speaks the crash path's reason (no
    // healthcheck-failed verdict: a survival check names nothing),
    // and the fact retires with the attempt.
    wait_for_dump(&socket, "postgres", "crashed #1 (exited (code 0))");
    wait_for_process(&socket, "postgres", |p| {
        p["last_death"]["reason"]["crashed"]["exited"] == 0
    });
    pin.join().expect("the pin thread");
    let snapshot = processes(&socket);
    let postgres = summary(&snapshot, "postgres");
    assert_eq!(
        postgres["last_death"]["attempt"], 1,
        "the witnessed ending: {postgres}"
    );
    assert_eq!(
        postgres["health"], "none",
        "the fact speaks only for a live attempt: {postgres}"
    );

    // THE RETENTION LAW: api's pin walks against the CORPSE — the gate
    // refuses on sight and the hold lands. api keeps its announced
    // selection and HOLDS the crashed dep; restart is the retry verb
    // that completes the arc.
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");
    api_pin.join().expect("the api pin thread");
    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert_eq!(api["state"], "deps-failed", "the hold, not a revert: {api}");
    assert_eq!(
        api["active_preset"], "production",
        "the raise target is kept: {api}"
    );
    // The corpse is HELD, not released: it stays `crashed` — a released
    // corpse would have banished the moment the walk's refs dropped.
    let snapshot = processes(&socket);
    let postgres = summary(&snapshot, "postgres");
    assert!(
        postgres["state"].get("crashed").is_some(),
        "the held corpse stands: {postgres}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The http probe, black-box: the daemon GETs the URL and the check
/// gates on the STATUS. Poltergeist's responder answers 404 until
/// the flip file exists, then 200 — postgres executes `rising` with
/// `health: pending` through the whole pre-flip window (a broken
/// probe that answered 200 from boot would open the gate inside the
/// hold), and the gate opens only at the flip, never a probe sooner.
#[test]
fn an_http_check_gates_on_the_flip_not_the_first_probe() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-http-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 20_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PINS claim the pair — off-thread (the reply is the settled
    // arc). Poltergeist serves 404 (the flip file is absent) —
    // postgres executes but is not ready, and the probe keeps saying
    // so; api's walk gates through it.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });

    // The HOLD: through the pre-flip window the gate keeps api out
    // of `Alive` — the responder answers 404 the whole time, and a
    // probe that ignored the status would have opened the gate here.
    // The hold's own truth rides along: postgres must still read
    // rising+pending at every poll (the flip file does not exist yet,
    // so leaving pending pre-flip IS the broken-first-probe bug).
    let hold = Instant::now();
    while Instant::now().duration_since(hold) < Duration::from_millis(600) {
        let snapshot = processes(&socket);
        let postgres = summary(&snapshot, "postgres");
        assert!(
            postgres["state"] == "rising" && postgres["health"] == "pending",
            "the first probe never flipped the latch pre-flip: {postgres}"
        );
        let api = summary(&snapshot, "api");
        assert!(
            api["state"] != "alive",
            "the gate held through the pre-flip window: {api}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // THE FLIP: the file appears, the next probe sees 200, the latch
    // flips rising → alive (the answer IS readiness), the gate
    // opens, api walks.
    std::fs::write(&flip, b"ready").expect("create the flip file");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    pin.join().expect("the pin thread");
    api_pin.join().expect("the api pin thread");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The port probe, black-box: the daemon TCP-connects to the address
/// and the check gates on the CONNECT — poltergeist holds its bind
/// back 1000ms (`--tcp-bind-delay`), so the port refuses through
/// the whole pre-bind window (a broken probe that connected to
/// anything would open the gate inside the hold), and the gate
/// opens only once someone is listening, never a probe sooner.
#[test]
fn a_port_check_gates_on_the_bind_not_the_refusal() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-port-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let port: u16 = 21_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--tcp-bind-port, {port}, --tcp-bind-delay, 1000]\n    check:\n      port:\n        host: 127.0.0.1\n        port: {port}\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PINS claim the pair — off-thread (the reply is the settled
    // arc). postgres's pre-bind window is observable while its check
    // pends; api's walk gates on postgres through the whole window.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });

    // The pending phase: postgres executes but the port refuses —
    // nobody is listening for the probe to connect to.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });

    // The HOLD: through the pre-bind window the gate keeps api out
    // of `Alive` — every connect is refused, and a probe that
    // ignored the refusal would have opened the gate here.
    let hold = Instant::now();
    while Instant::now().duration_since(hold) < Duration::from_millis(600) {
        let snapshot = processes(&socket);
        let api = summary(&snapshot, "api");
        assert!(
            api["state"] != "alive",
            "the gate held through the refusal window: {api}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // The bind lands (~1s), the next connect succeeds, the latch
    // flips rising → alive (the connect IS readiness), the gate
    // opens, api walks.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    pin.join().expect("the pin thread");
    api_pin.join().expect("the api pin thread");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DUAL ROLE, end to end: the check's `timeout` is the verdict
/// window during the latch AND the per-probe bound in the watch.
/// The stall pair latches INSTANTLY (the endpoint is fast at boot —
/// the 500ms window never endangered), then the slow-flip file
/// appears and every request thinks 800ms — longer than the 500ms
/// bound — so every watch-probe TIMES OUT: a probe that exceeds the
/// bound is a failed probe, and a failed probe DEGRADES. Removing
/// the stall self-recovers it through the same path.
#[test]
fn a_stalled_responder_degrades_through_the_probe_timeout() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-degr-stall-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let slow = dir.join("slow-me");
    let port: u16 = 28_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-slow-flip, {slow}, --http-healthcheck-slow-ms, 800]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        timeout: \"500ms\"\n        frequency: \"200ms\"\n",
            socket.display(),
            slow = slow.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The latch rides the INSTANT answers (the stall file is
    // absent): alive at once, the 500ms window untroubled.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE STALL: every request now thinks 800ms > the 500ms bound —
    // the timeout IS the failed probe.
    std::fs::write(&slow, b"stall").expect("plant the stall");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "degraded" && p["health"] == "failed"
    });
    assert_eq!(
        summary(&processes(&socket), "postgres")["pid"],
        pid,
        "the stall degrades, it never kills: the child stays put"
    );

    // THE STALL LIFTED: the answers come back instant, the probes
    // pass, the watch self-recovers through the same path.
    std::fs::remove_file(&slow).expect("lift the stall");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn a_uds_check_gates_on_the_bind_not_the_deaf_path() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-uds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let sock_path = dir.join("postgres.sock");
    // THE TRAP: a plain file at the socket's path — it exists from
    // the start, nothing listens on it.
    std::fs::write(&sock_path, b"not a socket").expect("plant the deaf file");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--uds-bind-socket, {}, --uds-bind-delay, 1000]\n    check:\n      uds:\n        path: {}\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display(),
            sock_path.display(),
            sock_path.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PINS claim the pair — off-thread (the reply is the settled
    // arc). The raise executes and the path EXISTS (the planted file)
    // — yet the check stays pending; api's walk gates through it.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });

    // The HOLD: through the pre-bind window the birth gate keeps api
    // out of `Alive` EVEN THOUGH the path exists the whole time —
    // existence alone never opens a gate; the connect is the
    // evidence.
    let hold = Instant::now();
    while Instant::now().duration_since(hold) < Duration::from_millis(600) {
        let snapshot = processes(&socket);
        let api = summary(&snapshot, "api");
        assert!(
            api["state"] != "alive",
            "the gate held through the deaf-path window: {api}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // The bind lands (~1s, the planted file cleared), the next
    // connect succeeds, the latch flips rising → alive (the connect
    // IS readiness), the gate opens, api walks.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    pin.join().expect("the pin thread");
    api_pin.join().expect("the api pin thread");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
