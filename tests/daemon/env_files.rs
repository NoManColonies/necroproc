//! The `env_files` list, end to end: the list's order law (the later
//! file wins), the missing OPTIONAL file's spares-and-arrives cycle,
//! the malformed file's boot refusal — the load gate's reach at a
//! real boot (the gate checks under a declared, `$`-free `cwd`, so
//! every fixture declares `cwd: .`) — and the entry's `prefix`, the
//! rename at load, end to end.

use std::time::Duration;

use crate::common::*;
use crate::helpers::*;

/// THE LIST'S ORDER LAW, end to end: `env_files: [./one.env,
/// ./two.env]` under `cwd: .` — both files define the shared key (the
/// LATER file's value stands) and one key each; the dump reads all
/// three. The later file's edit restarts ONCE under the file-change
/// voice; the fresh raise re-reads.
#[test]
fn an_env_files_list_layers_in_order_the_later_file_wins() {
    let dir = temp_e2e_dir("necro119-order-");
    std::fs::write(dir.join("one.env"), "SHARED=from-one\nONLY_ONE=first\n")
        .expect("write the first file");
    std::fs::write(dir.join("two.env"), "SHARED=from-two\nONLY_TWO=second\n")
        .expect("write the second file");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: orderer\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n    env_files: [./one.env, ./two.env]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["orderer"]}"#);
    wait_for_process(&socket, "orderer", |p| p["state"] == "alive");

    // THE ORDER: the dump reads the LATER file's shared value and
    // both singles.
    let dump = wait_for_dump(&socket, "orderer", "SHARED=from-two");
    assert!(
        dump.contains("ONLY_ONE=first") && dump.contains("ONLY_TWO=second"),
        "both files' own keys landed: {dump}"
    );
    assert!(
        !dump.contains("SHARED=from-one"),
        "the later file's value stands for the shared key: {dump}"
    );

    // THE WATCH AGREES: the later file's edit restarts ONCE under the
    // file-change voice, the fresh raise re-reading.
    std::fs::write(
        dir.join("two.env"),
        "SHARED=from-two-again\nONLY_TWO=second\n",
    )
    .expect("rewrite the later file");
    wait_for_process(&socket, "orderer", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let dump = wait_for_dump(&socket, "orderer", "SHARED=from-two-again");
    assert!(
        dump.contains("spawn #2 (file-change)"),
        "the later file's edit speaks the file-change voice: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE OPTIONAL'S CYCLE, end to end: `{path: ./local.env, optional:
/// true}` ABSENT at the boot — the spawn stands (`alive`, no
/// spawn-failed banner, the dump lacking its key); the file WRITTEN —
/// ONE restart under the file-change voice, the dump reading it;
/// REMOVED again — no restart (the failure posture's), the process
/// alive.
#[test]
fn a_missing_optional_file_spares_the_spawn_and_its_arrival_restarts() {
    let dir = temp_e2e_dir("necro119-optional-");
    std::fs::write(dir.join("real.env"), "FROM_REAL=loaded\n").expect("write the real file");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: laisser\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n    env_files:\n      - path: ./local.env\n        optional: true\n      - ./real.env\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["laisser"]}"#);
    wait_for_process(&socket, "laisser", |p| p["state"] == "alive");

    // SPARED: the missing optional never failed the spawn — alive,
    // no spawn-failed banner, its key absent from the dump.
    let dump = wait_for_dump(&socket, "laisser", "FROM_REAL=loaded");
    assert!(
        !dump.contains("FROM_LOCAL"),
        "the absent file's key is nowhere: {dump}"
    );
    assert!(
        !dump.contains("spawn failed"),
        "no spawn-failed banner spoke: {dump}"
    );

    // THE ARRIVAL: writing the file moves the digest None → Some —
    // ONE restart, the fresh attempt reading it.
    std::fs::write(dir.join("local.env"), "FROM_LOCAL=arrived\n")
        .expect("write the missing optional");
    wait_for_process(&socket, "laisser", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let dump = wait_for_dump(&socket, "laisser", "FROM_LOCAL=arrived");
    assert!(
        dump.contains("spawn #2 (file-change)"),
        "the arrival speaks the file-change voice: {dump}"
    );

    // THE DELETION AGAIN: the failure posture's — no restart; the
    // next raise (optional) stands.
    std::fs::remove_file(dir.join("local.env")).expect("remove the optional again");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "laisser");
    assert_eq!(row["restarts"], 1, "the deletion restarts nothing: {row}");
    assert_eq!(row["state"], "alive");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE GATE'S REACH, end to end: a MALFORMED file under `optional:
/// true` still refuses the boot — the excuse is non-existence alone.
/// The declared `cwd: .` seats the check at load: the socket never
/// rises, and the daemon's own words name the file and the line.
#[test]
fn a_malformed_optional_file_still_refuses_the_boot() {
    let dir = temp_e2e_dir("necro119-refusal-");
    std::fs::write(dir.join("broken.env"), "GOOD=1\nthis line has no equals\n")
        .expect("write the broken file");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: hasty\n    cmd: /bin/true\n    cwd: .\n    env_files:\n      - path: ./broken.env\n        optional: true\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    // THE REFUSAL: the boot fails fast at the load gate — the socket
    // never rises.
    std::thread::sleep(Duration::from_millis(2500));
    assert!(
        !socket.exists(),
        "a malformed optional file refuses the boot: the socket never rose"
    );
    let _ = daemon.exited();

    // THE WORDS: the daemon's own verdict names the file and the
    // line (the load gate's refusal, the anchor teaching riding).
    let mut log = daemon.stderr_log();
    log.extend_from_slice(&daemon.stdout_log());
    let log = String::from_utf8_lossy(&log).to_string();
    assert!(log.contains("broken.env"), "the file is named: {log}");
    assert!(log.contains("line 2"), "the malformed line is named: {log}");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE RENAME AT LOAD, end to end: a `prefix` entry renames every
/// name its file defines — the child's env carries `P_FOO` and never
/// `FOO`, whatever the file wrote.
#[test]
fn a_prefixed_file_renames_at_load() {
    let dir = temp_e2e_dir("necro133-rename-");
    std::fs::write(dir.join("app.env"), "FOO=renamed\n").expect("write the env file");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: renamed\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n    env_files:\n      - path: ./app.env\n        prefix: P_\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["renamed"]}"#);
    wait_for_process(&socket, "renamed", |p| p["state"] == "alive");

    let dump = wait_for_dump(&socket, "renamed", "P_FOO=renamed");
    assert!(
        !dump.contains("\nFOO=renamed"),
        "the raw name is never defined: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A HOOK'S OWN PREFIXED FILE: the hook's entry renames for the
/// hook's execution alone — the hook reads the prefixed name, the
/// raw one is nowhere in the hook, and the prefixed name never
/// reaches the process.
#[test]
fn a_hooks_own_prefixed_file_prefixes_its_names_alone() {
    let dir = temp_e2e_dir("necro133-hook-");
    std::fs::write(dir.join("hook.env"), "MARK=found\n").expect("write the hook's file");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: hooked\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo hook_sees=$H_MARK raw_sees=${{MARK:-none}}\"]\n        cwd: .\n        env_files:\n          - path: ./hook.env\n            prefix: H_\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["hooked"]}"#);
    wait_for_process(&socket, "hooked", |p| p["state"] == "alive");

    // THE HOOK'S LINE: its own prefixed name arrived, the raw one
    // did not.
    let dump = wait_for_dump(&socket, "hooked", "hook_sees=found raw_sees=none");
    // THE ISOLATION: the hook's prefixed name never reaches the
    // process's own env block.
    assert!(
        !dump.contains("\nH_MARK=found"),
        "the hook's prefixed name is the hook's alone: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SERVER LAYER'S PREFIX: a `[server]` entry renames at the
/// daemon-wide rung — every process's env carries the prefixed name,
/// the raw one nowhere.
#[test]
fn the_server_layer_prefixes_its_files_names() {
    let dir = temp_e2e_dir("necro133-server-");
    std::fs::write(dir.join("daemon.env"), "FROM_SERVER=everywhere\n")
        .expect("write the server file");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n  env_files:\n    - path: ./daemon.env\n      prefix: S_\n\nprocesses:\n  - name: wide\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["wide"]}"#);
    wait_for_process(&socket, "wide", |p| p["state"] == "alive");

    let dump = wait_for_dump(&socket, "wide", "S_FROM_SERVER=everywhere");
    assert!(
        !dump.contains("\nFROM_SERVER=everywhere"),
        "the raw name is nowhere at the rung: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE APPLY'S PREFIX LAW, end to end: editing the running body's
/// entry `prefix` restarts IN PLACE under the `config-apply` banner
/// — the fresh raise reads the renamed names, the old ones gone.
#[test]
fn an_apply_editing_a_prefix_restarts_in_place() {
    let dir = temp_e2e_dir("necro133-apply-");
    std::fs::write(dir.join("app.env"), "FOO=renamed\n").expect("write the env file");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config_path = dir.join("necroproc.yaml");
    let write_config = |prefix: &str| {
        std::fs::write(
            &config_path,
            format!(
                "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: restarter\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n    env_files:\n      - path: ./app.env\n        prefix: {prefix}\n",
                socket.display()
            ),
        )
        .expect("write the temp config");
    };
    write_config("P_");

    let mut command = spawn_daemon(&config_path, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["restarter"]}"#);
    wait_for_process(&socket, "restarter", |p| p["state"] == "alive");
    wait_for_dump(&socket, "restarter", "P_FOO=renamed");

    // THE EDIT: the prefix renamed — the watcher lands the pending,
    // the apply consumes it (the apply.rs law).
    write_config("Q_");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply lands: {status} {body}");
    wait_for_process(&socket, "restarter", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });

    // THE SCREEN PERSISTS (the in-place law): the old attempt's env
    // block still sits in the scrollback — the fresh attempt's block
    // alone is the judge.
    let dump = wait_for_dump(&socket, "restarter", "Q_FOO=renamed");
    let fresh = match dump.split_once("spawn #2 (config-apply)") {
        Some((_, after)) => after,
        None => panic!("the fresh attempt's separator is on the glass: {dump}"),
    };
    assert!(
        fresh.contains("Q_FOO=renamed"),
        "the fresh attempt reads the renamed name: {fresh}"
    );
    assert!(
        !fresh.contains("\nP_FOO=renamed"),
        "the old name is gone from the fresh attempt: {fresh}"
    );
    assert!(
        dump.contains("spawn #2 (config-apply)"),
        "the restart speaks the apply voice: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE READER'S REFUSAL, end to end: a typo'd key in a spec table
/// refuses the boot — the spec's open door closed, the key named in
/// the daemon's own words.
#[test]
fn a_typoed_key_refuses_the_boot_naming_the_key() {
    let dir = temp_e2e_dir("necro133-typo-");
    std::fs::write(dir.join("app.env"), "FOO=renamed\n").expect("write the env file");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: hasty\n    cmd: /bin/true\n    cwd: .\n    env_files:\n      - path: ./app.env\n        prefix: P_\n        prefx: Q_\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    // THE REFUSAL: the boot fails fast at the parse — the socket
    // never rises.
    std::thread::sleep(Duration::from_millis(2500));
    assert!(
        !socket.exists(),
        "a typo'd key refuses the boot: the socket never rose"
    );
    let _ = daemon.exited();

    // THE WORDS: the daemon's own verdict names the key.
    let mut log = daemon.stderr_log();
    log.extend_from_slice(&daemon.stdout_log());
    let log = String::from_utf8_lossy(&log).to_string();
    assert!(log.contains("prefx"), "the key named: {log}");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
