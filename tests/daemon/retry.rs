//! The retry cascade: the dep burn and the degrade it lands, the
//! flips, the mid-cascade preemption, the revivable corpse, the
//! batch rite over the deps-failed holds, the birth grace.

use std::time::Duration;

use crate::common::*;
use crate::helpers::*;

/// THE LIVE ROW, END TO END: a live bounce whose dep dies MID-WALK
/// (the kill stage holds the walk while the dep's group is signalled)
/// raises immediately. Restarting the degraded replacement repairs both.
#[test]
fn a_live_bounce_over_a_killed_dep_degrades_and_the_retry_repairs_it() {
    let dir = temp_e2e_dir("necroproc-e2e-live-hold-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 100\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: dep\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-up, --stdout-every, \"200\"]\n  - name: root\n    cmd: {poltergeist}\n    args: [--ignore-int]\n    depends_on: [dep]\n    stop_timeout: 1500ms\n    postmortem:\n      - cmd: /bin/sh\n        args: [-c, 'echo ending=\"$NECROPROC_DEATH_REASON\"']\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "dep", |p| p["state"] == "alive");
    wait_for_process(&socket, "root", |p| p["state"] == "alive");
    // THE CHILD SETTLES (see the stubborn test — the verb's INT must
    // hit an installed ignore, never a startup race).
    std::thread::sleep(Duration::from_millis(300));
    let snapshot = processes(&socket);
    let root_pid = summary(&snapshot, "root")["pid"]
        .as_u64()
        .expect("the live child");

    // THE COMMAND, THEN THE MID-WALK KILL: the walk holds `restarting`
    // through its own kill ladder; the dep's group dies inside that
    // window — the new attempt will see a corpse.
    let (head, _) = post_json(&socket, "/processes/root/restart", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let snapshot = processes(&socket);
    let dep_pid = summary(&snapshot, "dep")["pid"]
        .as_u64()
        .expect("the dep child");
    necroproc::util::signal::signal_group(dep_pid as u32, libc::SIGKILL);

    wait_for_process(&socket, "root", |p| is_degraded(p, "dependency"));
    wait_for_process(&socket, "dep", |p| {
        p["state"].is_object() && p["state"]["crashed"]["exited"].is_null()
    });
    let dump = wait_for_dump(&socket, "root", "spawn #2 (manual-restart)");
    assert!(!dump.contains("postmortem #1"), "{dump}");
    assert!(!dump.contains("stopped #1"), "{dump}");
    assert!(!dump.contains("refused ("), "{dump}");
    let snapshot = processes(&socket);
    let held = summary(&snapshot, "root");
    assert!(held["last_death"].is_null());
    assert_eq!(held["restarts"], 1, "{held}");
    let replacement = held["pid"].as_u64().unwrap();
    assert_ne!(replacement, root_pid);
    let (head, body) = post_json(&socket, "/processes/root/restart", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.contains("\"attempt\":3"), "{body}");
    wait_for_process(&socket, "dep", |p| p["state"] == "alive");
    wait_for_process(&socket, "root", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "root");
    assert_eq!(row["restarts"], 2, "{row}");
    assert_ne!(
        row["pid"].as_u64(),
        Some(replacement),
        "a fresh child on the same slot: {row}"
    );
    wait_for_dump(&socket, "root", "spawn #3 (deps-retry)");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DAY'S SCENARIO, apply voice, one arc: a dep-only diff restarts
/// the dep (its fresh body's verse no longer matches its own log
/// check), the check burns — `crashed(healthcheck-failed)` — and the
/// dep-watchdog marks the LIVE dependent `degraded(dependency)`. The
/// both-changed diff restarts the pair TOGETHER: the dependent's walk
/// raises immediately and the dep's failure degrades the fresh child.
/// The healed config syncs (a corpse is nobody's flip); the retry
/// verb commands the cascade, the flipped dep re-raises on the
/// HEALED view, and the arc completes — both alive again.
#[test]
fn the_days_scenario_dep_burn_degrade_both_changed_bounce_and_the_retry_arc() {
    let dir = temp_e2e_dir("necro11-e2e-day-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: service\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, service-v1, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n  - name: dep-a\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-v1, --stdout-every, \"200\"]\n    check:\n      log:\n        pattern: dep-v1\n        timeout: \"2s\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["service"]}"#);
    for name in ["dep-a", "service"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }

    // THE DEP-ONLY DIFF: dep-a's verse moves; its check still expects
    // the old one. The apply restarts DEP-A ALONE (service's body is
    // untouched — the classification's scope rule).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("--stdout-text, dep-v1", "--stdout-text, dep-v2");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":["dep-a"]"#),
        "the dep-only diff restarts the dep alone: {body}"
    );

    // THE CHECK BURNS, THE DEGRADE LANDS: dep-a's fresh attempt never
    // speaks `dep-v1` — the daemon ends it — and the live dependent
    // is MARKED: `degraded(dependency)`, the same child still running.
    wait_for_process(&socket, "dep-a", |p| {
        p["state"]["crashed"] == "healthcheck_failed"
    });
    wait_for_process(&socket, "service", |p| is_degraded(p, "dependency"));
    let service_pid = summary(&processes(&socket), "service")["pid"].clone();

    // THE WAY BACK IS THE WATCHDOG (no verb touches the dependent):
    // the healed verse is applied (a corpse is nobody's flip — the
    // apply SYNCES ONLY, the healed body sitting in the view for the
    // next raise), the dep is revived by its verb (the fresh raise
    // speaks the healed view — the check latches), and the moment
    // every direct dep reads alive the dependent's mark flips back —
    // no walk, the same child (pid unchanged), the no-auto-recovery
    // rejection intact (it forbids resurrecting CORPSES; nothing
    // spawned anything here).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("--stdout-text, dep-v2", "--stdout-text, dep-v1");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the heal landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "a corpse is nobody's flip — the heal syncs only: {body}"
    );
    let (status, _) = post_json(&socket, "/processes/dep-a/restart", "");
    assert!(status.contains("200"), "the dep revives: {status}");
    wait_for_process(&socket, "dep-a", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    assert_eq!(
        summary(&processes(&socket), "service")["pid"],
        service_pid,
        "the recovery walks nothing — the marked child never died"
    );

    // THE BOTH-CHANGED DIFF: service's verse moves AND dep-a's verse
    // moves (still off-check). Both flip `restarting` — the
    // dependent starts without waiting for the dep's new probe.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("--stdout-text, service-v1", "--stdout-text, service-v2");
    let edited = edited.replace("--stdout-text, dep-v1", "--stdout-text, dep-v3");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    let restarted = body
        .split(r#""restarted":["#)
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .map(|list| list.split(',').collect::<Vec<_>>())
        .expect("the diff names the restarted set");
    assert!(
        restarted.len() == 2
            && restarted.contains(&"\"service\"")
            && restarted.contains(&"\"dep-a\""),
        "the both-changed diff restarts the pair: {body}"
    );
    wait_for_process(&socket, "dep-a", |p| {
        p["state"]["crashed"] == "healthcheck_failed"
    });
    wait_for_process(&socket, "service", |p| is_degraded(p, "dependency"));
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert!(service["pid"].is_u64());
    assert_ne!(service["pid"], service_pid);
    assert_eq!(
        service["active_preset"], "production",
        "the preset is kept regardless of outcome: {service}"
    );
    wait_for_dump(&socket, "service", "service-v2");
    let dep_a = summary(&snapshot, "dep-a");
    assert!(
        dep_a["state"]["crashed"] == "healthcheck_failed",
        "the dep's fresh body burned its check again: {dep_a}"
    );

    // THE HEALED CONFIG: dep-a's verse matches its check again. A
    // corpse is nobody's flip — the apply SYNCES ONLY, the healed body
    // sitting in the view for the next raise to speak.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("--stdout-text, dep-v3", "--stdout-text, dep-v1");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the heal landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "a corpse is nobody's flip — the heal syncs only: {body}"
    );

    // THE RETRY ARC: the restart verb commands the degraded child's cascade —
    // the flipped dep re-raises on the healed view (the check latches),
    // service's gate opens on the healthy dep, and the fresh attempt
    // speaks the announced body.
    let (status, _) = post_json(&socket, "/processes/service/restart", "");
    assert!(status.contains("200"), "the retry command landed: {status}");
    wait_for_process(&socket, "dep-a", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    wait_for_dump(&socket, "dep-a", "dep-v1");
    wait_for_dump(&socket, "service", "service-v2");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
// ---- the process watchdog + the retention state machine ----
