//! The apply's re-derivations and retargets: the role re-derivation
//! with its new deps and pin record, the snapshot path's move, the
//! degraded latch's clear, the reply before the walks land.

use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// THE VANISHED PRESET — the running preset's NAME vanished: the process restarts
/// IN-PLACE re-deriving BY ROLE — `default_pin_preset` for a pinned
/// root, `default_dep_preset` for an unpinned dep-role spawn. Both
/// voices speak `config-apply`.
#[test]
fn a_vanished_running_preset_re_derives_by_role() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-rederive-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: service\n    default_pin_preset: production\n    default_dep_preset: production\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, production-verse, --stdout-every, \"200\"]\n      - name: standby\n        cmd: {poltergeist}\n        args: [--stdout-text, standby-verse, --stdout-every, \"200\"]\n  - name: root\n    cmd: {poltergeist}\n    args: [--stdout-text, root-verse, --stdout-every, \"200\"]\n    depends_on: [service]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The PINNED root runs `production`; the DEP-ROLE spawn (unpinned,
    // auto-raised) runs it too.
    let _ = post_json(&socket, "/pin", r#"{"names":["service"]}"#);
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    wait_for_dump(&socket, "service", "production-verse");
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "alive");

    // THE EDIT: `production` vanishes; `standby` becomes BOTH role
    // defaults. (Root keeps its dep edge — the name stayed.)
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace(
            &format!(
                "      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, production-verse, --stdout-every, \"200\"]\n      "
            ),
            "      ",
        )
        .replace("default_pin_preset: production", "default_pin_preset: standby")
        .replace("default_dep_preset: production", "default_dep_preset: standby");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":["service"]"#),
        "the vanished-preset restart is the diff's fact: {body}"
    );

    // BOTH roles re-derived to `standby` — the pinned root (pin
    // default) and the unpinned dep (dep default) — each speaking the
    // config-apply voice, in place.
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    wait_for_dump(&socket, "service", "standby-verse");
    let dump = wait_for_dump(&socket, "service", "spawn #2 (config-apply)");
    assert!(
        dump.contains("production-verse"),
        "the screen persisted across the role re-derivation: {dump}"
    );
    // The unpinned dep-role spawn spoke the dep default too — but it
    // was never restarted (its `production` body came from the SAME
    // vanished preset... it must restart as well). It shares the
    // `service` name — the same process! The dep edge resolved to the
    // SAME entity; one restart covers both roles. Assert the pin
    // survived and the count is exact.
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(service["restarts"], 1, "exactly one in-place restart");
    assert_eq!(service["pinned"], true, "pinned stays pinned");
    assert_eq!(
        service["active_preset"], "standby",
        "the role default speaks"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `snapshot_file` ALONE is config sync — and the next shutdown dumps
/// to the NEW path (the view's process-level fact spoke).
#[test]
fn a_snapshot_file_change_dumps_to_the_new_path_at_shutdown() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-snap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let old_snap = dir.join("old-snap.bin");
    let new_snap = dir.join("new-snap.bin");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: watchee\n    cmd: {poltergeist}\n    args: [--stdout-text, snap-verse, --stdout-every, \"200\"]\n    snapshot_file: {}\n",
            socket.display(),
            old_snap.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["watchee"]}"#);
    wait_for_process(&socket, "watchee", |p| p["state"] == "alive");
    wait_for_dump(&socket, "watchee", "snap-verse");

    // THE EDIT: the snapshot moves (sync-only).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        &old_snap.display().to_string(),
        &new_snap.display().to_string(),
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the snapshot path is sync-only: nothing restarts: {body}"
    );

    // THE NEXT SHUTDOWN DUMPS TO THE NEW PATH.
    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    assert!(
        new_snap.exists(),
        "the dump landed at the NEW path: {:?}",
        dir.read_dir()
            .map(|entries| entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name())
                .collect::<Vec<_>>())
            .unwrap_or_default()
    );
    let dump = std::fs::read_to_string(&new_snap).expect("read the new snapshot");
    assert!(
        dump.contains("snap-verse") || dump.contains("dumped to snapshot"),
        "the new snapshot carries the screen: {dump}"
    );
    assert!(!old_snap.exists(), "the old path never received a dump");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE TURNOVER'S FRESH EVALUATION: a Degraded latch the OLD check made
/// clears to `Alive` at the turnover — the new check never made that
/// verdict — and the NEW check then speaks for itself: the endpoint is
/// still soured, so its first failing probe degrades again.
#[test]
fn a_continuous_turnover_clears_a_degraded_latch_until_the_new_check_fails() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-turnover-deg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 33_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready").expect("the flip starts present");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"5s\"\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    let alive_pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // Degraded under the OLD check (slow cadence — the verdict stands).
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "degraded" && p["health"] == "failed"
    });

    // THE EDIT: a NEW cadence on the same endpoint — the turnover
    // fires while the endpoint STAYS soured.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("frequency: \"5s\"", "frequency: \"300ms\"");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status}");

    // THE CLEAR: the degraded verdict retires with the old watch —
    // alive (and healthy) at least once before the new check speaks.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "postgres")["pid"], alive_pid);
    assert_eq!(summary(&snapshot, "postgres")["restarts"], 0);

    // AND THE NEW RULE SPEAKS: the endpoint never recovered — its
    // first failing probe (300ms) degrades again.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "degraded" && p["health"] == "failed"
    });

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE VANISHED-PRESET ARC: a pinned process's
/// running preset vanishes from the config, the role re-derivation
/// restarts it onto the default preset, and (1) the NEW preset's
/// dependencies COME UP with it (the rewire targets the next body's
/// edges: the dropped dep dies under the sole-holder latch, the added
/// dep is raised gated) — and (2) the PIN RECORD follows the
/// re-derivation, so re-pinning the ORIGINAL preset after a config
/// revert is a REAL swap, not an idempotent no-op.
#[test]
fn a_role_re_derivation_brings_the_new_deps_and_the_pin_record_along() {
    let dir =
        std::env::temp_dir().join(format!("necro11-e2e-rederive-deps-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: service\n    default_pin_preset: production\n    default_dep_preset: standby\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      - name: standby\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-standby, --stdout-every, \"200\"]\n        depends_on: [dep-b]\n  - name: dep-a\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-a-verse, --stdout-every, \"200\"]\n  - name: dep-b\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-b-verse, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    // The pin raises the whole closure: dep-a, then service on
    // `production`.
    let _ = post_json(&socket, "/pin", r#"{"names":["service"]}"#);
    for name in ["dep-a", "service"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }
    wait_for_dump(&socket, "service", "verse-prod");

    // THE EDIT: `production` is disabled; `standby` becomes the pin
    // default. THE APPLY.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace(
            &format!(
                "      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      "
            ),
            "      ",
        )
        .replace("default_pin_preset: production", "default_pin_preset: standby")
        .replace("default_dep_preset: production", "default_dep_preset: standby");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":["service"]"#),
        "the role re-derivation is the diff's fact: {body}"
    );

    // (1) THE NEW PRESET'S DEPS CAME UP: the dropped edge's dep died
    // (solely held by service), the added edge's dep was RAISED — the
    // default preset does not run dependency-less.
    wait_for_process(&socket, "dep-a", |p| p["state"] == "banished");
    wait_for_process(&socket, "dep-b", |p| p["state"] == "alive");
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    wait_for_dump(&socket, "service", "verse-standby");
    wait_for_dump(&socket, "service", "spawn #2 (config-apply)");
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(service["active_preset"], "standby");
    assert_eq!(service["restarts"], 1, "one in-place restart");

    // THE REVERT: `production` returns. The apply moves NOTHING — the
    // selection is `standby`, still configured, still running; the
    // rules have no "a preset came back" class.
    let reverted = format!(
        "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: service\n    default_pin_preset: production\n    default_dep_preset: standby\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      - name: standby\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-standby, --stdout-every, \"200\"]\n        depends_on: [dep-b]\n  - name: dep-a\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-a-verse, --stdout-every, \"200\"]\n  - name: dep-b\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-b-verse, --stdout-every, \"200\"]\n",
        socket.display()
    );
    std::fs::write(&config, reverted).expect("revert the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(
        status.contains("200"),
        "the revert apply landed: {status} {body}"
    );
    assert!(
        body.contains(r#""restarted":[]"#),
        "the revert restarts nothing — the process legitimately runs standby: {body}"
    );
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "service")["active_preset"], "standby");

    // (2) THE PIN RECORD MOVED WITH THE RE-DERIVATION: re-pinning the
    // ORIGINAL preset is a REAL swap now (the record says standby —
    // the idempotence check passes it through), the closure's dep
    // re-raises, and service speaks production again.
    let (status, _) = post_json(
        &socket,
        "/pin",
        r#"{"names":["service"],"preset":"production"}"#,
    );
    assert!(status.contains("200"), "the re-pin landed: {status}");
    wait_for_process(&socket, "dep-a", |p| p["state"] == "alive");
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    wait_for_dump(&socket, "service", "verse-prod");
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(service["active_preset"], "production");
    // dep-b: released by the swap (solely held, its edge dropped) —
    // the forest's own law, unchanged by the apply machinery.
    wait_for_process(&socket, "dep-b", |p| p["state"] == "banished");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE APPLY REPLIES BEFORE THE WALKS LAND (the batch rite's law):
/// the diff DTO is complete when the response returns — the walks go
/// DETACHED. With a re-derivation whose new dependency's check latch
/// is held behind a flip file, the apply answers long before any of
/// that (the TUI's note cannot hang on a walk's gates and ladders),
/// the facts are already spoken — and the swap itself still WAITS for
/// the healthy dependency (the command does not start a breath early;
/// the flip's landing is what releases it).
#[test]
fn an_apply_replies_before_the_walks_land() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-detach-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip_b = dir.join("flip-b");
    let port: u16 = 34_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: service\n    default_pin_preset: production\n    default_dep_preset: production\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      - name: standby\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-standby, --stdout-every, \"200\"]\n        depends_on: [dep-b]\n  - name: dep-a\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-a-verse, --stdout-every, \"200\"]\n  - name: dep-b\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n",
            socket.display(),
            flip_b.display()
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

    // THE EDIT: `production` vanishes; `standby` (whose dep-b's check
    // latch is still flip-locked) becomes the pin default.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace(
            &format!(
                "      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      "
            ),
            "      ",
        )
        .replace("default_pin_preset: production", "default_pin_preset: standby")
        .replace("default_dep_preset: production", "default_dep_preset: standby");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);

    // THE APPLY ANSWERS IN A FRACTION OF THE DEP'S LATCH WINDOW: the
    // diff DTO is complete when the response returns — the walk is
    // still raising dep-b and holding service at its gate.
    let started = Instant::now();
    let (status, body) = post_json(&socket, "/config/apply", "");
    let reply_elapsed = started.elapsed();
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":["service"]"#),
        "the facts were decided before the walks: {body}"
    );
    assert!(
        reply_elapsed < Duration::from_millis(600),
        "the reply did not wait the ~800ms latch: {reply_elapsed:?}"
    );

    // THE GATE HELD: dep-b's latch is flip-locked — no timing window
    // to race. Service has NOT restarted while the walk sits at the
    // closed gate.
    std::thread::sleep(Duration::from_millis(300));
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(
        service["restarts"], 0,
        "the swap waits for the healthy dep: {} at +300ms",
        service["state"]
    );

    // AND THE WALK LANDS: the flip opens dep-b's gate, service
    // restarts onto standby under the config-apply voice.
    std::fs::write(&flip_b, b"healthy").expect("open dep-b's gate");
    wait_for_process(&socket, "dep-b", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    wait_for_dump(&socket, "service", "verse-standby");
    wait_for_dump(&socket, "service", "spawn #2 (config-apply)");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE RETENTION LAW, apply voice: a re-derivation whose new
/// dependency NEVER latches holds the swap — the dep's verdict burns
/// (the daemon ends the unhealthy attempt), the recipe's gate refuses
/// (Never) — and the swap LANDS AS A HOLD: the previous attempt is
/// killed under its birth grace, the new preset is CHOSEN (announced
/// at the death boundary), the abandoned dep prunes away, the failed
/// dep is HELD, and the node marks `deps-failed`. THE PRESET IS KEPT
/// REGARDLESS OF OUTCOME — and the retry verb completes the arc: the
/// cascade flips the held dep, its watchdog raises it (the flip file
/// is present now — the check latches), and the gate opens the
/// chosen preset's raise.
#[test]
fn a_vanished_preset_swap_keeps_the_preset_when_deps_fail() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-gatehold-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: service\n    default_pin_preset: production\n    default_dep_preset: production\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      - name: standby\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-standby, --stdout-every, \"200\"]\n        depends_on: [dep-b]\n  - name: dep-a\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-a-verse, --stdout-every, \"200\"]\n  - name: dep-b\n    cmd: /bin/sh\n    args: [-c, \"until [ -f {flip_path} ]; do sleep 0.1; done; echo dep-b-ready; sleep 30\"]\n    check:\n      log:\n        pattern: dep-b-ready\n        timeout: \"2s\"\n",
            socket.display(),
            flip_path = flip.display()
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

    // THE EDIT: production vanishes, standby (whose dep-b cannot latch
    // — the flip file is absent) becomes the pin default. THE APPLY
    // decides the fact — and the swap's CLOSURE cannot come up: dep-b's
    // raise burns its verdict, and NOTHING reverts — the swap's
    // retention keeps the new deps, the old attempt dies under the
    // birth grace, and the hold lands ON THE NEW PRESET.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace(
            &format!(
                "      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      "
            ),
            "      ",
        )
        .replace("default_pin_preset: production", "default_pin_preset: standby")
        .replace("default_dep_preset: production", "default_dep_preset: standby");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(body.contains(r#""restarted":["service"]"#));

    // THE SELECTION REWROTE AT THE FLIP: the fresh body announces
    // immediately — the role re-derivation's answer is visible before
    // any walk has landed anything.
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "service")["active_preset"],
        "standby",
        "the fresh body announced at the flip: {snapshot}"
    );

    // THE HOLD LANDS, THE PRESET IS KEPT: the closure could not come up
    // (dep-b's raise burned its verdict) — no rollback exists. Service
    // marks `deps-failed` on STANDBY (the swap's selection rewrite is
    // the announce), its old production attempt died under the birth
    // grace, the kept closure holds the crashed dep-b; dep-a — whose
    // keep-alive edge the swap dropped — cascades banished (sole-held).
    wait_for_process(&socket, "dep-b", |p| p["state"].get("crashed").is_some());
    wait_for_process(&socket, "service", |p| p["state"] == "deps-failed");
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(
        service["state"], "deps-failed",
        "the hold stands: {service}"
    );
    assert_eq!(
        service["pid"],
        serde_json::Value::Null,
        "the old attempt died under the birth grace: {service}"
    );
    assert_eq!(
        service["active_preset"], "standby",
        "the preset is kept regardless of outcome: {service}"
    );
    assert_eq!(service["pinned"], true, "the hold stays pinned: {service}");
    let dep_b = summary(&snapshot, "dep-b");
    assert!(
        dep_b["state"].get("crashed").is_some(),
        "the failed new dep is a KEPT corpse: {dep_b}"
    );
    // The dropped edge cascades the sole-held old dep — awaited to its
    // landing (the kill walk is the cascade's own beat).
    wait_for_process(&socket, "dep-a", |p| p["state"] == "banished");
    let snapshot = processes(&socket);
    let dep_a = summary(&snapshot, "dep-a");
    assert_eq!(
        dep_a["state"], "banished",
        "the dropped edge cascades the sole-held old dep: {dep_a}"
    );

    // THE ARC COMPLETES, by verb: the flip lands, dep-b's restart
    // revives it (the check latches), and service's restart COMMANDS
    // the hold's retry — the cascade re-derives the vanished slot BY
    // ROLE (the pin default: standby) — its gate opens on the healthy
    // dep and the fresh attempt raises.
    std::fs::write(&flip, b"ready").expect("the flip lands");
    let (status, _) = post_json(&socket, "/processes/dep-b/restart", "");
    assert!(status.contains("200"), "the corpse revives: {status}");
    wait_for_process(&socket, "dep-b", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let (status, _) = post_json(&socket, "/processes/service/restart", "");
    assert!(status.contains("200"), "{status}");
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(
        service["active_preset"], "standby",
        "the preset is kept regardless of outcome: {service}"
    );
    let dump = wait_for_dump(&socket, "service", "verse-standby");
    assert!(
        dump.contains("(deps-retry)"),
        "the retry cascade's raise speaks its token: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
