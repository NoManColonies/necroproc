//! The daemon-wide env layer (122): `[server]`'s `env_files` and
//! `env` — the sync that restarts nothing, the server file's
//! hot-reload stroke, the root-directory anchor, the process list
//! beside presets anchored at the declaring file, and the precedence
//! over the inherited environment.

use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// A SERVER ENV CHANGE IS A SYNC (122): the root's `[server] env`
/// edited, pending, applied — the diff EMPTY, the pid unmoved, no
/// "do not hot-reload" warn — and the next walk (the restart verb's)
/// reads the new value.
#[test]
fn a_server_env_change_syncs_without_restarting_a_live_process() {
    let dir = temp_e2e_dir("necro122-sync-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n  env:\n    GREETING: \"one\"\n\nprocesses:\n  - name: greeted\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, \"$GREETING\", --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["greeted"]}"#);
    wait_for_process(&socket, "greeted", |p| p["state"] == "alive");

    // The boot world: the server value reached the child.
    let before = processes(&socket);
    let pid_before = summary(&before, "greeted")["pid"].clone();
    let dump = wait_for_dump(&socket, "greeted", "one");
    assert!(
        !dump.contains("\nGREETING=two"),
        "the old value only, so far: {dump:?}"
    );

    // The apply's honesty window: the shared log is append-only, so
    // the pin reads FROM HERE.
    let log = std::fs::read(daemon_stderr_log()).unwrap_or_default().len();

    // THE EDIT: the server layer's map changes, nothing else.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("GREETING: \"one\"", "GREETING: \"two\"");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);

    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    // THE DIFF IS EMPTY: no instruction changed — the classifier's
    // own truth. THE PID IS UNMOVED: nothing restarted.
    assert!(
        body.contains(r#""released":[]"#)
            && body.contains(r#""restarted":[]"#)
            && body.contains(r#""added":[]"#),
        "a server-only apply reads as an empty diff: {body}"
    );
    let after = processes(&socket);
    assert_eq!(
        summary(&after, "greeted")["pid"],
        pid_before,
        "the sync restarted nothing"
    );

    // THE WARN IS SILENT for an env-only change (the socket and the
    // geometry are the warn's whole subject now).
    let tail = std::fs::read(daemon_stderr_log())
        .unwrap_or_default()
        .split_at(log)
        .1
        .to_vec();
    let tail = String::from_utf8_lossy(&tail).into_owned();
    assert!(
        !tail.contains("do not hot-reload"),
        "an env-only [server] edit never warns: {tail}"
    );

    // THE NEXT WALK READS THE NEW BYTES: the restart verb's raise
    // re-resolves the layer.
    let (_, _) = post_json(&socket, "/processes/greeted/restart", "");
    wait_for_process(&socket, "greeted", |p| p["state"] == "alive");
    wait_for_dump(&socket, "greeted", "two");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A SERVER ENV FILE'S SETTLED EDIT HOT-RELOADS WITHOUT A RESTART
/// (122, ruled — "watched, but don't restart any process"): the
/// `watches` entry fed by a server value MOVES with the file's bytes —
/// no restart, `/config/pending` reads `none`; the OLD path's edit
/// restarts nothing, the NEW path's does; the restart verb's walk
/// reads the new value.
#[test]
fn a_server_env_file_edit_hot_reloads_without_a_restart() {
    let dir = temp_e2e_dir("necro122-hot-");
    std::fs::create_dir_all(dir.join("watch-one")).expect("create the first watch");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n  env_files: [./daemon.env]\n\nprocesses:\n  - name: reaimed\n    cmd: {poltergeist}\n    args: [--stdout-text, \"$WATCH_DIR\", --stdout-every, \"200\"]\n    watches: [$WATCH_DIR]\n",
            socket.display()
        ),
    )
    .expect("write the config");
    std::fs::write(dir.join("daemon.env"), "WATCH_DIR=$PWD/watch-one\n")
        .expect("write the server env file");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["reaimed"]}"#);
    wait_for_process(&socket, "reaimed", |p| p["state"] == "alive");
    let root_string = dir.to_string_lossy().into_owned();
    let dump = wait_for_dump(&socket, "reaimed", "watch-one");
    assert!(
        !dump.contains("watch-two"),
        "the first path only, so far: {dump:?}"
    );
    let before = processes(&socket);
    let pid_before = summary(&before, "reaimed")["pid"].clone();

    // THE SERVER FILE REWRITTEN: the watches entry's feed moves to
    // watch-two. THE STROKE: hot-reload — no restart, no pending.
    std::fs::create_dir_all(dir.join("watch-two")).expect("create the second watch");
    std::fs::write(dir.join("daemon.env"), "WATCH_DIR=$PWD/watch-two\n")
        .expect("rewrite the server env file");

    // The debounce settles, the stroke bumps, the watchers re-derive.
    std::thread::sleep(Duration::from_millis(1500));
    let (_, pending) = get(&socket, "/config/pending");
    assert!(
        pending.contains("\"none\""),
        "a server env file is NOT a config edit — no pending: {pending}"
    );
    let mid = processes(&socket);
    assert_eq!(
        summary(&mid, "reaimed")["pid"],
        pid_before,
        "the hot-reload restarted nothing"
    );

    // THE OLD PATH IS DETACHED: its edit restarts nothing.
    std::fs::write(dir.join("watch-one/old.conf"), "k=old\n").expect("edit the old path");
    std::thread::sleep(Duration::from_millis(1500));
    let still = processes(&socket);
    assert_eq!(
        summary(&still, "reaimed")["pid"],
        pid_before,
        "the old path's edit is unheard"
    );

    // THE NEW PATH IS LIVE: its first edit restarts — the re-target
    // proved end to end.
    std::fs::write(dir.join("watch-two/new.conf"), "k=new\n").expect("edit the new path");
    let dump = wait_for_dump(&socket, "reaimed", "spawn #2 (file-change)");
    assert!(
        dump.contains("drifting") || dump.contains(&root_string),
        "{dump:?}"
    );
    wait_for_process(&socket, "reaimed", |p| p["state"] == "alive");

    // THE NEXT WALK READS THE NEW VALUE: the restart verb's raise
    // re-resolves the layer — the child prints watch-two.
    let (_, _) = post_json(&socket, "/processes/reaimed/restart", "");
    wait_for_process(&socket, "reaimed", |p| p["state"] == "alive");
    wait_for_dump(&socket, "reaimed", "watch-two");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SERVER LAYER'S ANCHOR (122): the daemon launched from a
/// directory that is NOT the root config's — a RELATIVE server entry
/// is read from the ROOT's directory; the decoy beside the daemon's
/// own directory unheard.
#[test]
fn a_server_entry_anchors_at_the_root_config_dir() {
    let dir = temp_e2e_dir("necro122-anchor-")
        .canonicalize()
        .expect("canonicalize temp dir");
    let elsewhere = dir.join("launched-from-here");
    std::fs::create_dir_all(&elsewhere).expect("create the daemon's launch directory");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n  env_files: [./daemon.env]\n\nprocesses:\n  - name: anchored\n    cmd: {poltergeist}\n    args: [--stdout-text, \"$FROM_SERVER\", --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the config");
    // THE ROOT'S file: the one the walk reads.
    std::fs::write(dir.join("daemon.env"), "FROM_SERVER=file-at-root\n")
        .expect("write the root's server env file");
    // THE DECOY beside the daemon's own directory: never consulted.
    std::fs::write(elsewhere.join("daemon.env"), "FROM_SERVER=the-decoy\n")
        .expect("write the decoy");

    // The break: the daemon's own directory is the OTHER directory.
    let mut command = spawn_daemon(&config, &[]);
    command.current_dir(&elsewhere);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["anchored"]}"#);
    wait_for_process(&socket, "anchored", |p| p["state"] == "alive");

    let dump = wait_for_dump(&socket, "anchored", "file-at-root");
    assert!(
        !dump.contains("the-decoy"),
        "the decoy beside the daemon was never consulted: {dump:?}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE PROCESS LIST BESIDE PRESETS (122, rule 4 fallen), END TO END:
/// an include in a SUBDIRECTORY declares a process with two presets
/// and a RELATIVE top-level `env_files` — BOTH presets read the file
/// from the DECLARING file's directory; the decoy beside the ROOT
/// unheard.
#[test]
fn a_top_level_env_files_beside_presets_anchors_at_the_declaring_file() {
    let dir = temp_e2e_dir("necro122-presets-")
        .canonicalize()
        .expect("canonicalize temp dir");
    let sub = dir.join("sub");
    std::fs::create_dir_all(&sub).expect("create the declaring directory");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nincludes: [sub/app.yaml]\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the root config");
    std::fs::write(
        sub.join("app.yaml"),
        format!(
            "processes:\n  - name: split\n    env_files: [./app.env]\n    presets:\n      - name: dev\n        cmd: {poltergeist}\n        args: [--stdout-text, \"$PRESET_VERSE\", --stdout-every, \"200\"]\n      - name: prod\n        cmd: {poltergeist}\n        args: [--stdout-text, \"$PRESET_VERSE\", --stdout-every, \"200\"]\n"
        ),
    )
    .expect("write the include");
    // THE DECLARING FILE'S file: the one both presets read.
    std::fs::write(sub.join("app.env"), "PRESET_VERSE=sub-file\n")
        .expect("write the declaring file's env file");
    // THE DECOY beside the ROOT: never consulted.
    std::fs::write(dir.join("app.env"), "PRESET_VERSE=root-decoy\n").expect("write the decoy");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["split"]}"#);
    wait_for_process(&socket, "split", |p| p["state"] == "alive");

    // THE DEV PRESET read the subdirectory's file.
    let dump = wait_for_dump(&socket, "split", "sub-file");
    assert!(
        !dump.contains("root-decoy"),
        "the decoy beside the root was never consulted: {dump:?}"
    );

    // THE PROD PRESET reads the same file from the same directory —
    // the swap's raise re-resolves the process list.
    let (status, _) = post_json(&socket, "/pin", r#"{"names":["split"],"preset":"prod"}"#);
    assert!(status.contains("200"), "the swap landed: {status}");
    wait_for_process(&socket, "split", |p| {
        p["state"] == "alive" && p["active_preset"] == "prod"
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut dump = String::new();
    while Instant::now() < deadline {
        let (_, fresh) = get(&socket, "/processes/split/output?history=true");
        dump = fresh;
        if dump.matches("sub-file").count() >= 2 && dump.contains("spawn #2 (preset-swap)") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        dump.contains("spawn #2 (preset-swap)"),
        "the swap spoke its own voice: {dump:?}"
    );
    assert!(
        dump.matches("sub-file").count() >= 2,
        "the prod preset read the declaring file's env too: {dump:?}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE PRECEDENCE (122, ruled — "`[server]` win"): the daemon
/// launched with an extra variable that `[server] env` REDEFINES —
/// the dump reads the server's value; a second, unnamed, survives
/// from the daemon's own environment.
#[test]
fn the_server_layer_overwrites_the_inherited_environment() {
    let dir = temp_e2e_dir("necro122-win-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n  env:\n    PORT: \"4000\"\n\nprocesses:\n  - name: winner\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the config");

    // THE INHERITED ENVIRONMENT: PORT=3000 exported at the daemon's
    // launch, EXTRA beside it.
    let mut command = spawn_daemon(&config, &[("PORT", "3000"), ("EXTRA", "survives")]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["winner"]}"#);
    wait_for_process(&socket, "winner", |p| p["state"] == "alive");

    let dump = wait_for_dump(&socket, "winner", "heartbeating");
    assert!(
        dump.contains("\nPORT=4000"),
        "the server value overwrote the inherited one: {dump:?}"
    );
    assert!(
        !dump.contains("\nPORT=3000"),
        "no trace of the inherited value: {dump:?}"
    );
    assert!(
        dump.contains("\nEXTRA=survives"),
        "what the server layer does not name survives: {dump:?}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SCROLLBACK BUDGET'S ENV RUNG (127.2): the env is all strings,
/// and the byte vocabulary reads them — `NECROPROC_SCROLLBACK_CAPACITY`
/// beats the YAML's budget, reaches the daemon's boot line humanized
/// and the wire in BYTES (no line count rides the wire any more); and
/// a value that refuses FAILS THE BOOT, the field named.
#[test]
fn the_scrollback_budget_rides_the_env_to_the_boot_line_and_the_wire() {
    let dir = temp_e2e_dir("necro127-budget-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  scrollback_capacity: 512KiB\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the config");

    let mark = std::fs::read(daemon_stdout_log()).unwrap_or_default().len();
    let mut command = spawn_daemon(&config, &[("NECROPROC_SCROLLBACK_CAPACITY", "3MiB")]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE WIRE: the env's budget in bytes — the YAML's 512KiB lost.
    let (_, body) = get(&socket, "/screen");
    let geometry: serde_json::Value = serde_json::from_str(&body).expect("the geometry parses");
    assert_eq!(
        geometry["scrollback_capacity"],
        serde_json::json!(3 * 1024 * 1024),
        "{body}"
    );
    assert!(
        geometry.get("scrollback").is_none(),
        "the line count is gone from the wire: {body}"
    );

    // THE BOOT LINE: humanized — the vocabulary's own spelling (the
    // compact log styles its field names; the escapes are stripped).
    let spoken = std::fs::read(daemon_stdout_log())
        .unwrap_or_default()
        .split_at(mark)
        .1
        .to_vec();
    let spoken = plain(&String::from_utf8_lossy(&spoken));
    assert!(
        spoken.contains("scrollback_capacity=3MiB"),
        "the boot line speaks the budget: {spoken}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);

    // A VALUE THAT REFUSES FAILS THE BOOT: the daemon exits non-zero,
    // the verdict names the field and the grammar, and no socket.
    let _ = std::fs::remove_file(&socket);
    let mark = std::fs::read(daemon_stderr_log()).unwrap_or_default().len();
    let output = spawn_daemon(&config, &[("NECROPROC_SCROLLBACK_CAPACITY", "4.5MiB")])
        .output()
        .expect("the daemon runs");
    assert!(
        !output.status.success(),
        "the refusing budget refuses the boot: {:?}",
        output.status
    );
    let spoken = std::fs::read(daemon_stderr_log())
        .unwrap_or_default()
        .split_at(mark)
        .1
        .to_vec();
    let spoken = String::from_utf8_lossy(&spoken).into_owned();
    assert!(
        spoken.contains("`server.scrollback_capacity`"),
        "the field is named: {spoken}"
    );
    assert!(
        spoken.contains("is not a byte count"),
        "the grammar's words: {spoken}"
    );
    assert!(!socket.exists(), "a refused boot binds nothing");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A log's words without the compact format's styling.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('\x1b') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        rest = match after.find('m') {
            Some(end) => &after[end + 1..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}
