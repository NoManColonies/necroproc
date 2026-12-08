//! The continuous family: `Degraded` self-recovery, the restarts in
//! place, the blackout flap, the probe timeout, the killed watch, the
//! unlinked socket's rebind.

use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The continuous http check's second act — DEGRADED, end to end.
/// The 6.3 flip-file responder gets its frequency: the gate opens at
/// the flip (the latch is the ENTRY), the flip file is REMOVED (the
/// endpoint turns 404 mid-life), and the watch DEGRADES the process
/// — `degraded` + `health: failed` while THE PID STAYS PUT (a
/// degradation is not a death: same pid, same attempt) — then the
/// flip returns and the watch SELF-RECOVERS it (`alive` +
/// `health: healthy`, still the same attempt). No operator action
/// anywhere in the recovery.
#[test]
fn a_degraded_process_keeps_its_pid_and_self_recovers() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-degrade-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 22_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready")
        .expect("the flip starts PRESENT — the endpoint is born healthy");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The latch is the ENTRY: the flip is present, the first probe
    // passes, the gate-less root walks alive.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let alive_pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE SOUR TURN: the flip file vanishes, the endpoint answers
    // 404, the next watch-probe fails — degraded, with the fact
    // riding WITH the state.
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| {
        is_degraded(p, "check") && p["health"] == "failed"
    });

    // NOT A DEATH: the pid stays put, the attempt counter does not
    // move.
    let snapshot = processes(&socket);
    let degraded = summary(&snapshot, "postgres");
    assert_eq!(
        degraded["pid"], alive_pid,
        "a degraded child is the same live child: {degraded}"
    );
    assert_eq!(
        degraded["restarts"], 0,
        "a degradation starts no new attempt: {degraded}"
    );

    // THE SELF-RECOVERY: the flip returns, the next passing probe
    // carries BOTH facts home — no operator action.
    std::fs::write(&flip, b"ready").expect("restore the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    assert_eq!(
        summary(&processes(&socket), "postgres")["pid"],
        alive_pid,
        "the recovery keeps the child too"
    );

    // THE SPOKEN BOUNDARIES: each landed transition is a separator
    // line on the process's own screen and fan-out — `degraded`
    // where it soured, `recovered` where it came back, in that
    // order, below the child's last byte.
    let dump = wait_for_dump(&socket, "postgres", "recovered");
    let degraded_at = dump
        .find("· degraded ───")
        .expect("the degrade rides the separator grammar");
    let recovered_at = dump
        .rfind("· recovered ───")
        .expect("the recovery rides the separator grammar");
    assert!(
        degraded_at < recovered_at,
        "the degrade line lands before the recovery line: {dump:?}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The whitelist, end to end: restart from `Degraded` bounces IN
/// PLACE — the degraded claim walks the same restart path an `Alive`
/// claim does (same route, same rite), a fresh attempt latches, and
/// the process is alive again with the attempt counter moved.
#[test]
fn a_restart_bounces_a_degraded_process_in_place() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-degr-restart-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 23_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready").expect("the flip starts present");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");

    // Degraded: the flip gone, the watch sour.
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| is_degraded(p, "check"));

    // THE RESTART FROM DEGRADED: the same verb, the same rite — the
    // degraded claim is whitelisted exactly like Alive's.
    let (head, _) = post_json(&socket, "/processes/postgres/restart", "{}");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");

    // The fresh attempt latches only when the endpoint is ready
    // again — restore the flip and the new attempt walks alive: the
    // bounce is IN PLACE (a new attempt, the same slot).
    std::fs::write(&flip, b"ready").expect("restore the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let snapshot = processes(&socket);
    let after = summary(&snapshot, "postgres");
    assert_eq!(
        after["restarts"], 1,
        "the bounce is a new attempt of the same process: {after}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The kill family from `Degraded`, end to end: unpinning a pin
/// whose root is degraded releases the closure and walks the same
/// kill ladder an `Alive` root's release does — signals, reaping,
/// banished — and the auto-raised dep is pruned with it.
#[test]
fn an_unpin_kills_a_degraded_root_and_prunes_the_closure() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-degr-unpin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 24_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready").expect("the flip starts present");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The closure walks: postgres (checked) then api, both alive.
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");

    // The DEP degrades mid-life.
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| is_degraded(p, "check"));

    // Unpin from a degraded closure: the release fires the same
    // kill ladder (the whitelist law — Degraded behaves exactly
    // like Alive), and the prune takes the dep with the root.
    let (head, _) = post_json(&socket, "/unpin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "api", |p| p["state"] == "banished");
    wait_for_process(&socket, "postgres", |p| p["state"] == "banished");
    let snapshot = processes(&socket);
    let corpse = summary(&snapshot, "postgres");
    assert_eq!(
        corpse["health"], "none",
        "death retires the fact — degraded or not: {corpse}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The retire law, visible on the wire: a degraded attempt's kill
/// lands banished and STAYS banished — the watch retired at the
/// `Dying` move, so the endpoint's recovery afterwards cannot
/// resurrect the corpse (the recovery stroke is guarded; a dead
/// attempt is nobody's to flip).
#[test]
fn an_attempt_killed_mid_watch_stays_dead_when_the_endpoint_recovers() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-degr-retire-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 25_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready").expect("the flip starts present");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");

    // Degraded (the watch is live and failing), then the kill.
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| is_degraded(p, "check"));
    let (head, _) = post_json(&socket, "/unpin", r#"{"names":["postgres"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "postgres", |p| p["state"] == "banished");
    assert_eq!(
        summary(&processes(&socket), "postgres")["health"],
        "none",
        "the dead attempt's fact retired with it"
    );

    // THE TRAP: the endpoint recovers AFTER the death. The watch is
    // gone — the corpse must not flicker back to life.
    std::fs::write(&flip, b"ready").expect("restore the flip");
    let hold = Instant::now();
    while Instant::now().duration_since(hold) < Duration::from_millis(800) {
        let snapshot = processes(&socket);
        let postgres = summary(&snapshot, "postgres");
        assert_eq!(
            postgres["state"], "banished",
            "a recovery stroke never resurrects a banished attempt: {postgres}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The gate over a DEGRADED dep: Degraded is non-terminal and not
/// healthy — a pending gate keeps waiting through the degradation
/// (no kill, no abort — a degradation is not a death), and when the
/// dep SELF-RECOVERS the gate opens on its own. The gate's predicate
/// stays HEALTHY = alive-and-latched; degraded is simply not that.
#[test]
fn a_degraded_dep_disturbs_nothing_and_self_recovers() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-degr-gate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 26_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE BIRTH LAW runs the arc: postgres latches at boot (the flip
    // file is present), api's birth gate opens, api rises — then the
    // flip file vanishes and the dep DEGRADES under the RUNNING api.
    std::fs::write(&flip, b"ready").expect("the flip starts present");
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    let api_pid = summary(&processes(&socket), "api")["pid"].clone();

    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| is_degraded(p, "check"));

    // THE DEGRADED DEP DISTURBS NOTHING: api keeps running (same pid,
    // no restart, no cascade — a degradation is not a death, the
    // structural one-hop law) while postgres sits degraded.
    std::thread::sleep(Duration::from_millis(1200));
    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert_eq!(api["pid"], api_pid, "the running attempt is untouched");
    assert_eq!(api["state"], "alive", "a degraded dep is no death: {api}");
    assert!(
        is_degraded(summary(&snapshot, "postgres"), "check"),
        "the degraded dep stands: {api}"
    );

    // THE SELF-RECOVERY: the dep returns to alive + healthy on its own.
    std::fs::write(&flip, b"ready").expect("restore the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FLAP IN ANGER: the blackout flags' reason to exist. The http
/// endpoint blackouts 200ms of every 400ms (`--http-healthcheck-
/// blackout-every/-for`), the watch samples every 300ms — the
/// process FLAPS `alive → degraded → alive → degraded` on its own,
/// the pid never moving, the attempt counter never moving: periodic
/// flapping, not one transition, the whole point the latched checks
/// could never see.
#[test]
fn a_blackout_flap_flaps_degraded_and_alive_in_anger() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-flap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let port: u16 = 27_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-blackout-every, 400, --http-healthcheck-blackout-for, 200]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    // The latch: the first probe may land IN a blackout window (503)
    // — the latch retries until an out-window ask passes; alive
    // within a couple of cycles either way.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE FLAP: down-phase → degraded; up-phase → alive. Two full
    // cycles, observed.
    for cycle in 1..=2 {
        wait_for_process(&socket, "postgres", |p| is_degraded(p, "check"));
        assert_eq!(
            summary(&processes(&socket), "postgres")["health"],
            "failed",
            "cycle {cycle}: the fact rides the flap"
        );
        wait_for_process(&socket, "postgres", |p| {
            p["state"] == "alive" && p["health"] == "healthy"
        });
        assert_eq!(
            summary(&processes(&socket), "postgres")["pid"],
            pid,
            "cycle {cycle}: the flap never moved the child"
        );
    }
    assert_eq!(
        summary(&processes(&socket), "postgres")["restarts"],
        0,
        "two flaps, zero new attempts"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The uds probe, black-box: the daemon Unix-stream-connects to the
/// path and the check gates on the CONNECT, never a stat — the
/// exists-but-deaf trap is planted BEFORE the daemon starts (a plain
/// file wearing the socket's name), so the path exists from the
/// first probe (a stat-based broken probe would open the gate
/// immediately), and poltergeist holds its bind back 1000ms
/// (`--uds-bind-delay`, clearing the planted file AT the bind), so
/// the gate opens only once the path accepts a connect, never a
/// probe sooner.
/// The continuous PORT check's second act — the 6.4 listener's
/// flap, driven by the blackout pair. The gate opens at the bind
/// (the latch is the entry), the listener DROPS mid-life (the
/// window's law: connects refuse — the only flap a connect probe
/// can see), and the watch DEGRADES the process while the child
/// lives (`degraded` + `health: failed`, THE PID STAYS PUT — not a
/// death) — then the re-bind and the next passing connect
/// SELF-RECOVER it (`alive` + `healthy`, same pid). Each landed
/// transition rides the separator grammar into the dump: `degraded`
/// where it soured, `recovered` where it came back.
#[test]
fn a_degraded_port_child_keeps_its_pid_and_self_recovers() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-port-degrade-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let port: u16 = 29_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--tcp-bind-port, {port}, --tcp-bind-blackout-every, 1500, --tcp-bind-blackout-for, 600]\n    check:\n      port:\n        host: 127.0.0.1\n        port: {port}\n        frequency: \"300ms\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    // The latch: the bind is immediate (the birth grace serves the
    // first cycle), the first connect lands, the gate opens.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE LISTENER DROPS: inside the first window (t=1500ms) the
    // connects refuse — a refused connect is a failed probe, and a
    // failed probe DEGRADES: the state and the fact move in the
    // same stroke while the child stays put.
    wait_for_process(&socket, "postgres", |p| is_degraded(p, "check"));
    let snapshot = processes(&socket);
    let degraded = summary(&snapshot, "postgres");
    assert_eq!(
        degraded["health"], "failed",
        "the twin stroke: degraded carries failed with it"
    );
    assert_eq!(
        degraded["pid"], pid,
        "the listener's flap never moved the child"
    );

    // THE RE-BIND: at the window's end the listener returns, the
    // next passing connect carries BOTH facts home — self-recovery,
    // no operator action.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    assert_eq!(
        summary(&processes(&socket), "postgres")["pid"],
        pid,
        "the recovery keeps the child too"
    );

    // THE SPOKEN BOUNDARIES: each landed transition is a separator
    // line on the process's own screen and fan-out — `degraded`
    // where it soured, `recovered` where it came back, in that
    // order, below the child's last byte.
    let dump = wait_for_dump(&socket, "postgres", "recovered");
    let degraded_at = dump
        .find("· degraded ───")
        .expect("the degrade rides the separator grammar");
    let recovered_at = dump
        .rfind("· recovered ───")
        .expect("the recovery rides the separator grammar");
    assert!(
        degraded_at < recovered_at,
        "the degrade line lands before the recovery line: {dump:?}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE RESTART FROM DEGRADED, through the port check: while the
/// listener is down (degraded), the restart verb bounces the child —
/// the degraded claim is whitelisted exactly like `Alive`'s, the old
/// attempt dies, the new attempt re-evaluates from scratch (its
/// latch waits through the rest of the window), and the re-bind
/// hands the fresh attempt its latch: the bounce is IN PLACE (a new
/// child, the same slot). The kill half of the rite rides here too —
/// the restart's first act is killing the degraded child, and the
/// old watch retires at the `Dying` move without a fight.
#[test]
fn a_restart_bounces_a_degraded_port_child_in_place() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-port-restart-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let port: u16 = 30_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--tcp-bind-port, {port}, --tcp-bind-blackout-every, 1500, --tcp-bind-blackout-for, 900]\n    check:\n      port:\n        host: 127.0.0.1\n        port: {port}\n        frequency: \"300ms\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    // The latch at the bind, then the window degrades it.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let old_pid = summary(&processes(&socket), "postgres")["pid"].clone();
    wait_for_process(&socket, "postgres", |p| is_degraded(p, "check"));

    // THE RESTART FROM DEGRADED: the same verb, the same rite — the
    // degraded claim is whitelisted exactly like Alive's. POSTed
    // INSIDE the window: the new attempt's latch waits through the
    // remaining blackout, the re-bind opens the gate.
    let (head, _) = post_json(&socket, "/processes/postgres/restart", "{}");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");

    // The fresh attempt latches once the listener is back — the
    // bounce is IN PLACE (a new child, the same slot).
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let snapshot = processes(&socket);
    let after = summary(&snapshot, "postgres");
    assert_eq!(
        after["restarts"], 1,
        "the bounce is a new attempt of the same process: {after}"
    );
    assert_ne!(
        after["pid"], old_pid,
        "the bounce raised a new child: {after}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The continuous UDS check's second act, flavor one — THE
/// EXISTS-BUT-DEAF TRAP DEGRADES. The blackout window drops the
/// listener mid-life and (the Unix law) the socket FILE STAYS: the
/// path exists, nothing is listening, and every connect refuses.
/// The LATCH would keep the check pending here (the child may
/// merely be slow to bind) — but the WATCH is stricter: a failed
/// probe DEGRADES. Asserted exactly: at the degraded sighting the
/// path STILL EXISTS (flavor pinned — this is deafness, not an
/// unlink). The re-bind clears the stale file and the next passing
/// connect self-recovers; the pid never moves; the dump speaks both
/// separator lines in order.
#[test]
fn a_degraded_uds_child_keeps_its_pid_and_self_recovers() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-uds-degrade-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let sock_path = dir.join("postgres.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--uds-bind-socket, {}, --uds-bind-blackout-every, 1500, --uds-bind-blackout-for, 600]\n    check:\n      uds:\n        path: {}\n        frequency: \"300ms\"\n",
            socket.display(),
            sock_path.display(),
            sock_path.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    // The latch: the bind is immediate (the birth grace serves the
    // first cycle), the first connect lands, the gate opens.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE LISTENER DROPS: inside the first window (t=1500ms) the
    // connects refuse — the file STAYS (the deaf trap), and the
    // watch's stricter law degrades the attempt where the latch
    // would have stayed pending. The child stays put.
    wait_for_process(&socket, "postgres", |p| is_degraded(p, "check"));
    assert!(
        sock_path.exists(),
        "THE FLAVOR PIN: the path still exists — this is the \
         exists-but-deaf trap, not an unlink"
    );
    let snapshot = processes(&socket);
    let degraded = summary(&snapshot, "postgres");
    assert_eq!(
        degraded["health"], "failed",
        "the twin stroke: degraded carries failed with it"
    );
    assert_eq!(
        degraded["pid"], pid,
        "the listener's flap never moved the child"
    );

    // THE RE-BIND: at the window's end the stale file is cleared,
    // the listener returns, the next passing connect carries BOTH
    // facts home — self-recovery, no operator action.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    assert_eq!(
        summary(&processes(&socket), "postgres")["pid"],
        pid,
        "the recovery keeps the child too"
    );

    // THE SPOKEN BOUNDARIES: each landed transition rides the
    // separator grammar into the dump, in order.
    let dump = wait_for_dump(&socket, "postgres", "recovered");
    let degraded_at = dump
        .find("· degraded ───")
        .expect("the degrade rides the separator grammar");
    let recovered_at = dump
        .rfind("· recovered ───")
        .expect("the recovery rides the separator grammar");
    assert!(
        degraded_at < recovered_at,
        "the degrade line lands before the recovery line: {dump:?}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The continuous UDS check's second act, flavor two — THE PLAIN
/// UNLINK DEGRADES. The socket file is removed mid-life while the
/// child's listener is still held (between windows: the first
/// window opens at t=2000, the unlink lands long before): every
/// connect gets ENOENT, the watch degrades the live child. Asserted
/// exactly: at the degraded sighting the path is GONE (flavor
/// pinned — this is an unlink, not the deaf trap). The child's own
/// re-bind at the next window's end recovers it. One law, two
/// flavors: the continuous rule is stricter than the latch rule.
#[test]
fn an_unlinked_socket_degrades_and_the_rebind_recovers() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-uds-unlink-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let sock_path = dir.join("postgres.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--uds-bind-socket, {}, --uds-bind-blackout-every, 2000, --uds-bind-blackout-for, 500]\n    check:\n      uds:\n        path: {}\n        frequency: \"300ms\"\n",
            socket.display(),
            sock_path.display(),
            sock_path.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    // The latch at the bind (t≈250ms — well before the first window
    // at t=2000: the birth grace serves).
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE UNLINK: the file vanishes while the listener is held and
    // NO window is open — only the missing path can explain the
    // next refusal.
    std::fs::remove_file(&sock_path).expect("the unlink lands");
    wait_for_process(&socket, "postgres", |p| is_degraded(p, "check"));
    assert!(
        !sock_path.exists(),
        "THE FLAVOR PIN: the path is gone — this is the unlink, \
         not the deaf trap"
    );
    let snapshot = processes(&socket);
    let degraded = summary(&snapshot, "postgres");
    assert_eq!(
        degraded["health"], "failed",
        "the twin stroke: degraded carries failed with it"
    );
    assert_eq!(degraded["pid"], pid, "the unlink never moved the child");

    // THE RE-BIND: at the window's end (t=2000) the listener drops
    // (already deaf) and rebinds at t=2500 — the file returns, the
    // next connect carries BOTH facts home.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    assert_eq!(
        summary(&processes(&socket), "postgres")["pid"],
        pid,
        "the recovery keeps the child too"
    );

    // THE SPOKEN BOUNDARIES, both flavors: the unlink's degrade and
    // the re-bind's recovery each ride the separator grammar.
    let dump = wait_for_dump(&socket, "postgres", "recovered");
    let degraded_at = dump
        .find("· degraded ───")
        .expect("the degrade rides the separator grammar");
    let recovered_at = dump
        .rfind("· recovered ───")
        .expect("the recovery rides the separator grammar");
    assert!(
        degraded_at < recovered_at,
        "the degrade line lands before the recovery line: {dump:?}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
