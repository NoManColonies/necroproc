//! Env expansion and env-file watching: the expanded cwd, the missing
//! variable, the preset env, the file-change voice, the rapid edits,
//! the moved watch — and the chain's own variables (121): the
//! daemon's directory never reaching a child.

use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// THE INLINE EXPANSION, end to end: the config's `$VAR` forms become
/// exec vocabulary at spawn time. `cwd: $BASE/dir` seats the child in
/// the RESOLVED directory (its own `cwd` receipt reads the anchored
/// path), `env_files: [$CONF/app.env]` loads the file at the EXPANDED
/// path (its contribution reaches the child env but could never have
/// fed its own path), and the WIRE speaks the raw config vocabulary —
/// the summary's `cwd` is the `$VAR` form, untouched.
#[test]
fn an_expanded_cwd_and_env_file_land_in_the_child() {
    let dir = temp_e2e_dir("necroproc-e2e-expand-");
    let base = dir.join("base");
    std::fs::create_dir_all(base.join("dir")).expect("create the resolved cwd");
    std::fs::create_dir_all(dir.join("conf")).expect("create the conf dir");
    std::fs::write(dir.join("conf/app.env"), "FROM_FILE=file-loaded\n")
        .expect("write the env file");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: expanded\n    cmd: {poltergeist}\n    args:\n      - --print-cwd\n      - --print-env\n      - --stdout-text\n      - heartbeating\n      - --stdout-every\n      - \"200\"\n    cwd: $BASE/dir\n    env_files: [$CONF/app.env]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    let conf_dir_string = dir.join("conf").display().to_string();
    let base_string = base.display().to_string();

    // THE LAW'S SEAT (120): the cwd STEP opens the walk — under the
    // shorthand its `$BASE` rides the DAEMON env (spawn_daemon's
    // overrides, beside `CONF`); the env file's `$CONF` rides it too
    // (the path expands at its position, after the step).
    let mut command = spawn_daemon(
        &config,
        &[("CONF", &conf_dir_string), ("BASE", &base_string)],
    );
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE WIRE SPEAKS RAW: the summary carries the config's `$VAR`
    // form, not the resolved strings — the expansion is exec-time, the
    // display is config-time.
    let snapshot = processes(&socket);
    let summary = summary(&snapshot, "expanded");
    assert_eq!(
        summary["cwd"], "$BASE/dir",
        "the wire speaks the config's vocabulary: {}",
        summary["cwd"]
    );

    let _ = post_json(&socket, "/pin", r#"{"names":["expanded"]}"#);
    wait_for_process(&socket, "expanded", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "expanded", "heartbeating");

    // THE RESOLVED CWD: the child's own receipt reads the anchored path
    // (canonicalized — macOS answers current_dir with /private/var).
    let resolved = std::fs::canonicalize(base.join("dir")).expect("the resolved cwd exists");
    assert!(
        dump.contains(&format!("cwd {}", resolved.display())),
        "the child sits in the expanded cwd: {dump:?}"
    );
    // THE EXPANDED ENV FILE: its contents reached the child env.
    assert!(
        dump.contains("FROM_FILE=file-loaded"),
        "the file at the expanded path loaded: {dump:?}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE RELATIVE ENV FILE'S ANCHOR, end to end: `env_files: [./.env]`
/// under `cwd: ./work` resolves against the process's own directory —
/// the file at `work/.env` loads, a DECOY beside the config unheard —
/// and the watcher watches the RESOLVED path: the work file's edit
/// restarts once under the `file-change` voice, the decoy's edit
/// nothing.
#[test]
fn a_relative_env_file_resolves_under_the_declared_cwd() {
    let dir = temp_e2e_dir("necro118-anchor-");
    std::fs::create_dir_all(dir.join("work")).expect("create the declared cwd");
    std::fs::write(dir.join("work/.env"), "VERSE=the-work-verse\n")
        .expect("write the anchored env file");
    std::fs::write(dir.join(".env"), "VERSE=the-decoy-verse\n")
        .expect("write the decoy beside the config");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: cwdanchored\n    cmd: {poltergeist}\n    args: [--stdout-text, \"$VERSE\", --stdout-every, \"200\"]\n    cwd: ./work\n    env_files: [./.env]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["cwdanchored"]}"#);
    wait_for_process(&socket, "cwdanchored", |p| p["state"] == "alive");

    // THE ANCHOR: the dump reads the WORK file's verse — the decoy
    // beside the config was never consulted.
    let dump = wait_for_dump(&socket, "cwdanchored", "the-work-verse");
    assert!(
        !dump.contains("the-decoy-verse"),
        "the decoy beside the config is unheard: {dump}"
    );

    // THE WATCHER AGREES: the resolved path's edit restarts ONCE under
    // the file-change voice, and the fresh raise re-reads (the new
    // verse flows).
    std::fs::write(dir.join("work/.env"), "VERSE=the-work-verse-two\n")
        .expect("rewrite the anchored env file");
    wait_for_process(&socket, "cwdanchored", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let dump = wait_for_dump(&socket, "cwdanchored", "the-work-verse-two");
    assert!(
        dump.contains("spawn #2 (file-change)"),
        "the resolved path's edit speaks the file-change voice: {dump}"
    );

    // THE DECOY IS UNWATCHED: an edit beside the config does nothing.
    std::fs::write(dir.join(".env"), "VERSE=the-decoy-verse-two\n").expect("rewrite the decoy");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "cwdanchored");
    assert_eq!(
        row["restarts"], 1,
        "the decoy's edit restarts nothing: {row}"
    );
    assert_eq!(row["state"], "alive");
    let dump = get(&socket, "/processes/cwdanchored/output").1;
    assert!(
        !dump.contains("the-decoy-verse-two"),
        "no decoy verse flowed: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FAIL-FAST REFUSAL, end to end: an undefined `$VAR` in a launcher
/// field refuses THE ATTEMPT with the variable named — and the refusal
/// SPEAKS ON THE WIRE (the pin's error body names it, the daemon's log
/// names the pattern as written). The pin walk rolls the never-alive
/// node back to `banished` (a spawn-failed attempt never lived:
/// `restarts` stays 0), the daemon itself stays fully functional — the
/// healthy neighbor pins and lives — and a re-pin re-runs the expansion
/// and refuses again: no cached half-truths.
#[test]
fn a_missing_variable_refuses_the_attempt_and_the_daemon_stays_up() {
    let dir = temp_e2e_dir("necroproc-e2e-missing-var-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: refused\n    cmd: {poltergeist}\n    args: [--stdout-text, never-lands]\n    cwd: $NECRO9_MISSING_VAR/dir\n  - name: healthy\n    cmd: {poltergeist}\n    args: [--stdout-text, still-fine, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PIN fails fast (off-thread — the reply is the settled arc;
    // the corpse on record, restarts 0): the verdict speaks on the
    // wire, the detail rides the daemon's log (asserted at the tail,
    // after the exit).
    let refused_socket = socket.clone();
    let refused_pin = std::thread::spawn(move || {
        let _ = post_json(&refused_socket, "/pin", r#"{"names":["refused"]}"#);
    });
    wait_for_process(&socket, "refused", |p| {
        p["state"].get("crashed") == Some(&serde_json::json!("spawn_failed"))
    });
    refused_pin.join().expect("the refused pin thread");
    let snapshot = processes(&socket);
    let refused = summary(&snapshot, "refused");
    assert_eq!(
        refused["restarts"], 0,
        "a spawn-failed attempt never lived: {refused}"
    );
    assert!(
        refused["last_death"].is_null(),
        "a failed raise leaves last_death untouched: {refused}"
    );
    let refused_dump = get(&socket, "/processes/refused/output").1;
    assert!(
        refused_dump.contains("spawn #1 (spawn) failed (")
            && refused_dump.contains("NECRO9_MISSING_VAR is not set"),
        "the spawn failure speaks its banner on screen: {refused_dump}"
    );

    // THE DAEMON STAYS UP: the healthy neighbor pins and lives.
    let _ = post_json(&socket, "/pin", r#"{"names":["healthy"]}"#);
    wait_for_process(&socket, "healthy", |p| p["state"] == "alive");
    wait_for_dump(&socket, "healthy", "still-fine");

    // THE RESTART RE-RUNS THE EXPANSION (env resolution is spawn-time):
    // still undefined, still a corpse — the refusal table's spawn row
    // is the walk's own verdict on the wire.
    let _ = post_json(&socket, "/processes/refused/restart", "");
    wait_for_process(&socket, "refused", |p| {
        p["state"].get("crashed") == Some(&serde_json::json!("spawn_failed"))
    });

    // The pattern is named as written in the daemon's own narration.
    let _ = post_json(&socket, "/shutdown", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "the daemon never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut log = daemon.stderr_log();
    log.extend_from_slice(&daemon.stdout_log());
    let log = String::from_utf8_lossy(&log).into_owned();
    assert!(
        log.contains("NECRO9_MISSING_VAR is not set"),
        "the refusal names the variable in the log: {log}"
    );
    assert!(
        log.contains("$NECRO9_MISSING_VAR/dir"),
        "the pattern is spoken as written: {log}"
    );

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE PRESET'S OWN ENV FEEDS ITS OWN FIELDS, end to end: a preset whose `env` defines the variable its own args
/// reference resolves it at spawn — the child receives the RESOLVED
/// text. The preset `env_files` list sits beneath the map: its contents feed
/// too, and the map outranks them on the shared key. The map's own
/// values chain SEQUENTIALLY in declaration order (ABC → DEF → GHI).
/// The wire still speaks the raw `$VAR` forms.
#[test]
fn a_preset_env_feeds_its_own_instruction() {
    let dir = temp_e2e_dir("necroproc-e2e-preset-env-");
    std::fs::write(
        dir.join("dev.env"),
        "PRESET_FROM_FILE=file-loaded\nPRESET_SHARED=from-file\n",
    )
    .expect("write the preset env file");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: development\n    presets:\n      - name: dev\n        cmd: {poltergeist}\n        args:\n          - --stdout-text\n          - \"$PRESET_RESPONSE :: $PRESET_FROM_FILE :: $PRESET_SHARED :: $PRESET_GHI\"\n          - --stdout-every\n          - \"200\"\n        cwd: .\n        env_files: [./dev.env]\n        env:\n          PRESET_RESPONSE: \"GET /v1/wraiths 200\"\n          PRESET_SHARED: from-preset-map\n          PRESET_ABC: \"123\"\n          PRESET_DEF: \"$PRESET_ABC/456\"\n          PRESET_GHI: \"$PRESET_DEF/789\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The pin selects the only preset; the child's line proves the
    // layered resolution.
    let _ = post_json(&socket, "/pin", r#"{"names":["development"]}"#);
    wait_for_process(&socket, "development", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "development", "GET /v1/wraiths 200");
    // The preset env map fed its own arg; the preset file loaded beneath
    // it; the map outranks the file on the shared key; and the map's
    // own values chained SEQUENTIALLY (ABC → DEF → GHI).
    assert!(
        dump.contains("GET /v1/wraiths 200 :: file-loaded :: from-preset-map :: 123/456/789"),
        "the layered + sequential expansion resolved in order: {dump:?}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FILE-CHANGE VOICE: the process-level `env_files` entry
/// feeds the running selection — a settled edit restarts IN PLACE,
/// the fresh raise separator names the cause (`spawn #N
/// (file-change)`), the fresh attempt RE-READS the file at raise (the
/// child prints the NEW value — env resolution is spawn-time), and
/// the retire ruling holds: no death banner, `last_death` untouched —
/// the raise banner IS the boundary.
#[test]
fn an_env_file_edit_restarts_the_running_selection_under_the_file_change_voice() {
    let dir = temp_e2e_dir("necro114-voice-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let env_file = dir.join("feeder.env");
    std::fs::write(&env_file, "VERSE=old-verse\n").expect("write the env file");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: feeder\n    cmd: {poltergeist}\n    args: [--stdout-text, \"$VERSE\", --stdout-every, \"200\"]\n    cwd: .\n    env_files: [./feeder.env]\n    on_restart:\n      - cmd: /bin/sh\n        args: [-c, 'echo gate=$$VERSE']\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["feeder"]}"#);
    wait_for_process(&socket, "feeder", |p| p["state"] == "alive");
    wait_for_dump(&socket, "feeder", "old-verse");

    // THE EDIT: the watched file changes under the running attempt.
    std::fs::write(&env_file, "VERSE=new-verse\n").expect("rewrite the env file");
    wait_for_process(&socket, "feeder", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });

    // THE VOICE NAMES THE CAUSE, THE VALUE IS FRESH: the raise
    // separator speaks `file-change`, the child prints the NEW verse
    // (the re-read at raise).
    let dump = wait_for_dump(&socket, "feeder", "new-verse");
    assert!(dump.contains("gate=new-verse"), "{dump}");
    assert!(
        dump.contains("spawn #2 (file-change)"),
        "the raise voice names the cause: {dump}"
    );

    // THE RETIRE RULING: the retiring attempt wrote no death banner
    // and recorded nothing — `last_death` is still `null`.
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "feeder");
    assert_eq!(row["restarts"], 1, "exactly one in-place restart: {row}");
    assert!(
        row["last_death"].is_null(),
        "the file-change retire records no death: {row}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE UNSELECTED FEEDER (the classification's scope): an env_files entry feeding only
/// UNSELECTED presets does NOTHING at edit time — env resolution is
/// at-spawn, so no restart, the attempt byte-identical — and the
/// later swap reads the fresh file naturally (a note, not even a
/// swap... and not even that on the wire).
#[test]
fn an_unselected_preset_env_file_edit_does_nothing_until_a_swap() {
    let dir = temp_e2e_dir("necro114-unsel-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let prod_env = dir.join("prod.env");
    let stage_env = dir.join("staging.env");
    std::fs::write(&prod_env, "VERSE=prod-one\n").expect("write prod's env");
    std::fs::write(&stage_env, "VERSE=stage-one\n").expect("write staging's env");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: split\n    default_pin_preset: prod\n    presets:\n      - name: prod\n        cmd: {poltergeist}\n        args: [--stdout-text, \"$VERSE\", --stdout-every, \"200\"]\n        cwd: .\n        env_files: [./prod.env]\n      - name: staging\n        cmd: {poltergeist}\n        args: [--stdout-text, \"$VERSE\", --stdout-every, \"200\"]\n        cwd: .\n        env_files: [./staging.env]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["split"]}"#);
    wait_for_process(&socket, "split", |p| p["state"] == "alive");
    wait_for_dump(&socket, "split", "prod-one");

    // THE UNSELECTED EDIT: staging's file changes under prod's run.
    std::fs::write(&stage_env, "VERSE=stage-two\n").expect("rewrite staging's env");
    // Longer than the debounce window: nothing classifies.
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "split");
    assert_eq!(
        row["restarts"], 0,
        "no restart from an unselected feed: {row}"
    );
    assert_eq!(row["state"], "alive");
    let dump = get(&socket, "/processes/split/output").1;
    assert!(
        !dump.contains("stage-two"),
        "the running attempt is byte-identical: {dump}"
    );

    // THE SWAP READS FRESH: the preset swap's raise re-resolves and
    // re-reads — the new value flows with no further machinery.
    let (status, _) = post_json(&socket, "/pin", r#"{"names":["split"],"preset":"staging"}"#);
    assert!(status.contains("200"), "the swap landed: {status}");
    wait_for_process(&socket, "split", |p| {
        p["state"] == "alive" && p["restarts"] == 1 && p["active_preset"] == "staging"
    });
    let dump = wait_for_dump(&socket, "split", "stage-two");
    assert!(
        dump.contains("spawn #2 (preset-swap)"),
        "the swap speaks its own voice, not file-change: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FILE-CHANGE TEMPO: the file-change restart is the
/// restart family — the retiring attempt dies under the grace it was
/// BORN under. A silent sync-only edit (stop_timeout 1s → 8s, no
/// restart) moves the FUTURE grace; the first file-change kill still
/// walks the old 1s (fast), and the fresh attempt's birth binds the
/// new 8s — the second file-change kill walks it (slow). The grace
/// never binds backwards.
#[test]
fn a_file_change_restart_kills_under_the_birth_grace() {
    let dir = temp_e2e_dir("necro114-tempo-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let env_file = dir.join("tempo.env");
    std::fs::write(&env_file, "EDITION=one\n").expect("write the env file");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: immortal\n    cmd: /bin/sh\n    args: [-c, \"trap '' TERM; echo verse-$EDITION; sleep 60\"]\n    cwd: .\n    env_files: [./tempo.env]\n    stop_timeout: \"1s\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["immortal"]}"#);
    wait_for_process(&socket, "immortal", |p| p["state"] == "alive");
    wait_for_dump(&socket, "immortal", "verse-one");

    // THE SILENT SYNC: stop_timeout 1s → 8s is the sync-only
    // family — the apply restarts NOTHING.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    std::fs::write(
        &config,
        edited.replace("stop_timeout: \"1s\"", "stop_timeout: \"8s\""),
    )
    .expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the sync-only family restarts nothing: {body}"
    );

    // THE FIRST FILE-CHANGE RESTART: the kill walks the OLD 1s grace
    // (the child ignores TERM, so the ladder must escalate after it) —
    // had the new 8s bound the kill, the restart would have hung ~8s.
    let started = Instant::now();
    std::fs::write(&env_file, "EDITION=two\n").expect("rewrite the env file");
    wait_for_process(&socket, "immortal", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let first = started.elapsed();
    assert!(
        first < Duration::from_secs(6),
        "the kill walked the OLD 1s grace, not the new 8s: {first:?}"
    );
    wait_for_dump(&socket, "immortal", "verse-two");

    // THE NEW GRACE BINDS FROM THE NEXT KILL: the fresh attempt was
    // born under 8s — the second file-change kill walks it (the child
    // still ignores TERM; the ladder waits the full window).
    let started = Instant::now();
    std::fs::write(&env_file, "EDITION=three\n").expect("rewrite the env file");
    let deadline = Instant::now() + Duration::from_secs(20);
    let second;
    loop {
        let snapshot = processes(&socket);
        let row = summary(&snapshot, "immortal");
        if row["state"] == "alive" && row["restarts"] == 2 {
            second = started.elapsed();
            break;
        }
        assert!(Instant::now() < deadline, "the second restart never landed");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        second >= Duration::from_secs(7),
        "the kill walked the NEW 8s grace: {second:?}"
    );
    wait_for_dump(&socket, "immortal", "verse-three");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DEBOUNCE (one edit = one classification): rapid successive
/// edits fold into ONE settled observe — ONE restart — and the raise
/// re-reads the file at raise time, so the fresh attempt prints the
/// NEWEST verse.
#[test]
fn rapid_env_file_edits_land_one_restart() {
    let dir = temp_e2e_dir("necro114-debounce-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let env_file = dir.join("storm.env");
    std::fs::write(&env_file, "VERSE=storm-zero\n").expect("write the env file");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: storm\n    cmd: {poltergeist}\n    args: [--stdout-text, \"$VERSE\", --stdout-every, \"200\"]\n    cwd: .\n    env_files: [./storm.env]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["storm"]}"#);
    wait_for_process(&socket, "storm", |p| p["state"] == "alive");

    // THE STORM: two edits inside the debounce window.
    std::fs::write(&env_file, "VERSE=storm-one\n").expect("first edit");
    std::thread::sleep(Duration::from_millis(80));
    std::fs::write(&env_file, "VERSE=storm-two\n").expect("second edit");
    wait_for_process(&socket, "storm", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    // Past any second debounce: still exactly one restart.
    std::thread::sleep(Duration::from_millis(700));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "storm");
    assert_eq!(row["restarts"], 1, "one edit batch = one restart: {row}");
    // THE RAISE READS THE NEWEST CONTENT: env resolution is at raise.
    wait_for_dump(&socket, "storm", "storm-two");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FAILURE POSTURE: a DELETED env file is not an event the
/// watcher acts on — the running attempt is untouched (the deletion
/// surfaces only when it matters, at the next raise) — and the next
/// raise fails through the existing spawn-failure family, the daemon
/// unbothered.
#[test]
fn a_deleted_env_file_surfaces_only_at_the_next_raise() {
    let dir = temp_e2e_dir("necro114-del-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let env_file = dir.join("gone.env");
    std::fs::write(&env_file, "VERSE=last-verse\n").expect("write the env file");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: fragile\n    cmd: {poltergeist}\n    args: [--stdout-text, \"$VERSE\", --stdout-every, \"200\"]\n    cwd: .\n    env_files: [./gone.env]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["fragile"]}"#);
    wait_for_process(&socket, "fragile", |p| p["state"] == "alive");
    wait_for_dump(&socket, "fragile", "last-verse");

    // THE DELETION: no restart — the watcher classifies existing
    // files only; the running attempt keeps its already-loaded env.
    std::fs::remove_file(&env_file).expect("delete the env file");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "fragile");
    assert_eq!(row["restarts"], 0, "a deletion restarts nothing: {row}");
    assert_eq!(row["state"], "alive");

    // THE NEXT RAISE FAILS THROUGH THE EXISTING FAMILY: the user's
    // restart commands the walk, the raise fails (the unreadable
    // env_file is a spawn error), and the refusal table's spawn row
    // lands the corpse. The receipt answers at once; the file's name
    // rides the daemon's own narration (asserted at the tail).
    let (status, body) = post_json(&socket, "/processes/fragile/restart", "");
    assert!(
        status.contains("200"),
        "the verb commands — the receipt answers: {status} {body}"
    );
    wait_for_process(&socket, "fragile", |p| {
        p["state"].get("crashed") == Some(&serde_json::json!("spawn_failed"))
    });

    // THE DAEMON IS UNBOTHERED: the surface still answers.
    let (status, _) = get(&socket, "/processes");
    assert!(status.contains("200"));

    // The spawn error's own narration names the file.
    let _ = post_json(&socket, "/shutdown", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "the daemon never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut log = daemon.stderr_log();
    log.extend_from_slice(&daemon.stdout_log());
    let log = String::from_utf8_lossy(&log).into_owned();
    assert!(
        log.contains("gone.env"),
        "the spawn error names the missing file in the log: {log}"
    );
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE MOVED RESOLUTION: an apply that changes an expansion input
/// (the process env map) moves a resolved env_file path — the
/// classification restarts for the env change itself (the `config-apply` voice), the
/// fresh attempt reads the NEW file (re-resolution at raise), AND the
/// watcher follows: the newly resolved path's edits restart
/// (`file-change`), the abandoned path's edits do nothing.
#[test]
fn an_apply_moving_a_resolved_env_file_path_moves_the_watch_with_it() {
    let dir = temp_e2e_dir("necro114-move-");
    let dir1 = dir.join("home-one");
    let dir2 = dir.join("home-two");
    std::fs::create_dir_all(&dir1).expect("create dir one");
    std::fs::create_dir_all(&dir2).expect("create dir two");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(dir1.join("live.env"), "VERSE=base-one\n").expect("write file one");
    std::fs::write(dir2.join("live.env"), "VERSE=base-two\n").expect("write file two");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: mover\n    presets:\n      - name: only\n        cmd: {poltergeist}\n        args: [--stdout-text, \"$VERSE\", --stdout-every, \"200\"]\n        env_files: [$ENV_BASE/live.env]\n    env:\n      ENV_BASE: {}\n",
            socket.display(),
            dir1.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["mover"]}"#);
    wait_for_process(&socket, "mover", |p| p["state"] == "alive");
    wait_for_dump(&socket, "mover", "base-one");

    // THE MOVE: ENV_BASE points at dir two — an env-map change is an
    // execution change (the restart classification): the apply restarts in place under
    // its own voice, and the raise re-resolves the path (now dir
    // two's file).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    std::fs::write(
        &config,
        edited.replace("ENV_BASE: ", "ENV_BASE_MOVED: ").replace(
            &format!("      ENV_BASE_MOVED: {}", dir1.display()),
            &format!(
                "      ENV_BASE_MOVED: {}\n      ENV_BASE: {}",
                dir1.display(),
                dir2.display()
            ),
        ),
    )
    .expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":["mover"]"#),
        "the env change restarts per the classification: {body}"
    );
    wait_for_process(&socket, "mover", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    // THE RAISE RE-RESOLVED: the fresh attempt reads dir two's file.
    // The apply's walk is detached — under full-suite load its raise
    // can lag; this poll is generous.
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let dump = get(&socket, "/processes/mover/output").1;
        if dump.contains("base-two") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the re-resolved raise never read dir two's file"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // THE WATCH FOLLOWED: the NEWLY resolved path's edit restarts
    // under the file-change voice.
    std::fs::write(dir2.join("live.env"), "VERSE=base-three\n").expect("edit the new path");
    wait_for_process(&socket, "mover", |p| {
        p["state"] == "alive" && p["restarts"] == 2
    });
    let dump = wait_for_dump(&socket, "mover", "base-three");
    assert!(
        dump.contains("spawn #3 (file-change)"),
        "the followed watch speaks the file-change voice: {dump}"
    );

    // THE ABANDONED PATH IS UNWATCHED: dir one's file edits to
    // nothing — the resolution no longer names it.
    std::fs::write(dir1.join("live.env"), "VERSE=stale-verse\n").expect("edit the old path");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "mover");
    assert_eq!(row["restarts"], 2, "the abandoned path is unwatched: {row}");
    let dump = get(&socket, "/processes/mover/output").1;
    assert!(
        !dump.contains("stale-verse"),
        "no stale verse flowed: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// SHELL-FAITHFUL `PWD` END TO END: boot a daemon with `PWD` REMOVED
/// The child's `PWD` names its effective cwd (shell `cd` parity, the
/// exec-time rewrite — 121's last-word law), with the daemon env
/// carrying no `PWD` at all: the OPENING owns the variable, never the
/// inheritance. The daemon launched from a directory that may lack
/// the variable (the `devcontainer exec` / systemd / launchd launcher
/// shape), loading an included config whose process declares
/// `cwd: ../..` and references `"$PWD"` in its args — the process
/// spawns cleanly, `$PWD` in args expands to the clean normalized
/// effective `cwd` (no `..` segments), and the child's own `PWD` env
/// var matches.
#[test]
fn the_child_s_pwd_names_its_effective_cwd() {
    let dir = temp_e2e_dir("necroproc-e2e-pwd-")
        .canonicalize()
        .expect("canonicalize temp dir");
    let nested = dir.join("examples").join("configs");
    std::fs::create_dir_all(&nested).expect("create nested config dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let root_config = dir.join("examples").join("necroproc.yaml");
    let sub_config = nested.join("example.yaml");
    std::fs::write(
        &root_config,
        format!(
            "includes:\n  - ./configs/example.yaml\n\nserver:\n  socket: {}\n  rows: 24\n  cols: 120\n  scrollback_capacity: 2MiB\n",
            socket.display()
        ),
    )
    .expect("write root config");
    std::fs::write(
        &sub_config,
        format!(
            "processes:\n  - name: crasher\n    cmd: {poltergeist}\n    cwd: ../..\n    args:\n      - --print-env\n      - --stdout-text\n      - 'feeling faint; I need help at \"$PWD\"'\n      - --stdout-every\n      - \"200\"\n"
        ),
    )
    .expect("write included config");

    let mut command = spawn_daemon(&root_config, &[]);
    command.env_remove("PWD");
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (head, body) = post_json(&socket, "/pin", r#"{"names":["crasher"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "pin landed: {head} {body}");
    wait_for_process(&socket, "crasher", |p| p["state"] == "alive");

    let expected_arg = format!("feeling faint; I need help at \"{}\"", dir.display());
    let expected_env = format!("PWD={}", dir.display());
    let dump = wait_for_dump(&socket, "crasher", &expected_arg);
    assert!(
        dump.contains(&expected_env),
        "child env carries truthful PWD matching effective cwd: {dump}"
    );
    assert!(
        !dump.contains(".."),
        "normalized PWD contains no parent-dir segments: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean temp dir");
}

/// THE DAEMON'S DIRECTORY NEVER REACHES A CHILD (121, end to end):
/// the daemon launched from a directory that is NOT the config's — a
/// cwd-less process, a cwd-less `postmortem` hook, a relative env
/// file and a relative `watchs` entry. The chain opens `PWD` at the
/// config dir: the child runs THERE (`cwd` receipt, the delivered
/// `PWD`), `DAEMON_PWD` names the daemon's other directory, the env
/// file's `$PWD` value reads the config dir, the watched entry roots
/// there (one edit, one `file-change` restart), and the hook — its
/// effective cwd the process's — prints the config dir too.
#[test]
fn the_daemon_s_directory_never_reaches_a_child() {
    let dir = temp_e2e_dir("necro121-dpwd-")
        .canonicalize()
        .expect("canonicalize temp dir");
    let elsewhere = dir.join("launched-from-here");
    std::fs::create_dir_all(&elsewhere).expect("create the daemon's launch directory");
    let nested = dir.join("nested");
    std::fs::create_dir_all(&nested).expect("create the nested config dir");
    // The declaring file's directory is where the chain opens `PWD`:
    // the relative env file and the relative watched entry sit BESIDE
    // the config (nested), not beside the fixture root.
    std::fs::create_dir_all(nested.join("drifter-watch")).expect("create the watched directory");
    std::fs::write(nested.join("drifter.env"), "HERE=$PWD\n").expect("write the env file");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = nested.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 120\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: drifter121\n    cmd: {poltergeist}\n    args:\n      - --print-cwd\n      - --print-env\n      - --stdout-text\n      - drifting\n      - --stdout-every\n      - \"200\"\n    env_files: [./drifter.env]\n    watchs: [./drifter-watch]\n    postmortem:\n      - cmd: {poltergeist}\n        args: [--print-cwd, --stdout-text, hook-cwd-proved, --exit-after, \"1\"]\n",
            socket.display()
        ),
    )
    .expect("write the config");

    // The break: the daemon's own directory is the OTHER directory.
    let mut command = spawn_daemon(&config, &[]);
    command.current_dir(&elsewhere);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (head, body) = post_json(&socket, "/pin", r#"{"names":["drifter121"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "pin landed: {head} {body}");
    wait_for_process(&socket, "drifter121", |p| p["state"] == "alive");

    let config_dir = dir.to_string_lossy().into_owned();
    let other = elsewhere.to_string_lossy().into_owned();
    let dump = wait_for_dump(&socket, "drifter121", "drifting");
    assert!(
        dump.contains(&format!("cwd {config_dir}")),
        "the cwd-less child runs at the chain's `PWD` — the config dir: {dump:?}"
    );
    assert!(
        dump.contains(&format!("PWD={config_dir}")),
        "the delivered `PWD` names the child's directory: {dump:?}"
    );
    assert!(
        dump.contains(&format!("DAEMON_PWD={other}")),
        "`DAEMON_PWD` names the daemon's own — the other directory: {dump:?}"
    );
    assert!(
        dump.contains(&format!("HERE={config_dir}")),
        "the env file's `$PWD` value read the config dir: {dump:?}"
    );

    // The watched entry rooted at the config dir: one settled edit,
    // one `file-change` restart.
    std::fs::write(nested.join("drifter-watch/knob.conf"), "k=one\n")
        .expect("seed the watched file");
    let dump = wait_for_dump(&socket, "drifter121", "spawn #2 (file-change)");
    assert!(
        dump.contains("drifting"),
        "the restart re-raised the child: {dump:?}"
    );

    // The witnessed death walks the postmortem hook — cwd-less, so it
    // runs where the process's `PWD` pointed, printing the config dir.
    let _ = post_json(&socket, "/unpin", r#"{"names":["drifter121"]}"#);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut final_dump = String::new();
    while Instant::now() < deadline {
        let (_, fresh) = get(&socket, "/processes/drifter121/output?history=true");
        final_dump = fresh;
        if final_dump.contains("hook-cwd-proved") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        final_dump.contains("hook-cwd-proved"),
        "the postmortem hook spoke: {final_dump:?}"
    );
    assert!(
        final_dump.matches(&format!("cwd {config_dir}")).count() >= 2,
        "the hook's own `cwd` receipt reads the config dir too: {final_dump:?}"
    );
    assert!(
        !final_dump.contains(&format!("cwd {other}")),
        "the daemon's directory never reached the child or the hook: {final_dump:?}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean temp dir");
}

/// THE LAW, END TO END (120): a shorthand process — `cwd: ./work`
/// opening the walk, `env_files: [./base.env, ./app.env]` loading in
/// order under it (the later file naming the earlier's variable),
/// `env` naming the files', `args` naming the map's — the dump reads
/// the chain's end. A neighbor whose `cwd` names a variable only its
/// own `env` declares refuses the attempt (the cutoff), the banner
/// naming `cwd` and the variable, the daemon itself staying up.
#[test]
fn the_law_end_to_end() {
    let dir = temp_e2e_dir("necro120-law-e2e-");
    std::fs::create_dir_all(dir.join("work")).expect("create the declared cwd");
    std::fs::write(dir.join("work/base.env"), "FROM_BASE=base\n").expect("write the first file");
    std::fs::write(dir.join("work/app.env"), "FROM_APP=$FROM_BASE/app\n")
        .expect("write the second file");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: lawchain\n    cmd: {poltergeist}\n    args:\n      - --stdout-text\n      - \"$CHAIN\"\n      - --stdout-every\n      - \"200\"\n    cwd: ./work\n    env_files: [./base.env, ./app.env]\n    env:\n      CHAIN: \"$FROM_APP/joined\"\n  - name: cutref\n    cmd: {poltergeist}\n    args: [--stdout-text, never-lands]\n    cwd: $APP_DIR/run\n    env:\n      APP_DIR: ./work\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE CHAIN: the files loaded in order under the resolved cwd, the
    // map read the files, the args read the map — the dump speaks the
    // chain's end.
    let _ = post_json(&socket, "/pin", r#"{"names":["lawchain"]}"#);
    wait_for_process(&socket, "lawchain", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "lawchain", "base/app/joined");
    assert!(
        !dump.contains("$CHAIN"),
        "the wire speaks raw, the exec speaks resolved: {dump:?}"
    );

    // THE CUTOFF: the step refuses, `cwd` and the variable named —
    // the pin fails fast (off-thread; the reply is the settled arc).
    let cutref_socket = socket.clone();
    let cutref_pin = std::thread::spawn(move || {
        let _ = post_json(&cutref_socket, "/pin", r#"{"names":["cutref"]}"#);
    });
    wait_for_process(&socket, "cutref", |p| {
        p["state"].get("crashed") == Some(&serde_json::json!("spawn_failed"))
    });
    cutref_pin.join().expect("the cutoff pin thread");
    let cutref_dump = get(&socket, "/processes/cutref/output").1;
    assert!(
        cutref_dump.contains("spawn #1 (spawn) failed (")
            && cutref_dump.contains("cwd")
            && cutref_dump.contains("APP_DIR is not set"),
        "the cutoff banner names cwd and the variable: {cutref_dump}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
