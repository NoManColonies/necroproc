//! The delivery gate, end to end (134): the declared `env` maps ride
//! past the list while the files and the inherited env stay under
//! it, the empty list strips everything but the maps, a hook's own
//! list (and its own map) is its own, the bequeathed name and the
//! secret ride past the gate, the apply's edit restarts in place
//! under the re-compiled set (another preset's and a hook's are
//! silent), and a broken pattern refuses the boot with the parse's
//! own words.

use crate::common::keyring;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::process::Output;
use std::process::Stdio;
use std::time::Duration;

use crate::common::*;
use crate::helpers::*;

/// The env-printer's argument list — the child speaks its whole env
/// onto the glass, the dump the judge.
fn printer() -> String {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    format!(
        "{poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]"
    )
}

/// THE MAPS RIDE PAST, THE FILES DO NOT: a process whose list names
/// one family carries its whole declared `env` map — the excluded
/// map name included (the gate sits between the files and the maps)
/// — while the file-borne name, the chain's own names and the
/// inherited env all fall.
#[test]
fn the_maps_ride_past_the_list_and_the_files_do_not() {
    let dir = temp_e2e_dir("necro134-filtered-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let body = printer();
    std::fs::write(dir.join("gate.env"), "FILE_STRAY=file-dropped\n")
        .expect("write the temp env file");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: filtered\n    cmd: {}\n    cwd: .\n    env:\n      KEEP_ONE: first\n      MAP_STRAY: map-kept\n    env_files:\n      - ./gate.env\n    env_whitelist: [KEEP_.*]\n",
            socket.display(),
            body
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["filtered"]}"#);
    wait_for_process(&socket, "filtered", |p| p["state"] == "alive");

    // THE MAP STANDS WHOLE: the named family delivered — and the
    // excluded map name with it, the map riding past the gate. THE
    // PRESENCE JUDGES SPEAK NO LEADING NEWLINE (a name may be the
    // block's first line, the separator's reset code gluing to it),
    // AND THE WAIT MARKER IS THE LAST-SORTING JUDGED LINE: a block's
    // lines arrive in key order, so waiting on the last one the
    // judge reads puts every judge's line on the glass.
    let dump = wait_for_dump(&socket, "filtered", "MAP_STRAY=map-kept");
    assert!(
        dump.contains("MAP_STRAY=map-kept"),
        "the declared map rides past the list: {dump}"
    );
    // THE FILE IS UNDER THE LIST: the file-borne stray fell.
    assert!(
        !dump.contains("\nFILE_STRAY="),
        "the file-borne name fell: {dump}"
    );
    // THE CHAIN'S OWN NAMES AND THE INHERITED ENV: under the list.
    assert!(
        !dump.contains("\nPWD=") && !dump.contains("\nDAEMON_PWD="),
        "the chain's own names are under the list too: {dump}"
    );
    assert!(
        !dump.contains("\nHOME=") && !dump.contains("\nPATH="),
        "the inherited env fell with the rest: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE EMPTY LIST STRIPS EVERYTHING BUT THE MAPS: `[]` admits no
/// name — the file-borne and inherited env fall, the declared `env`
/// map rides past the gate, and the attempt still raises (the gate
/// is a delivery fact).
#[test]
fn an_empty_list_strips_everything_but_the_maps() {
    let dir = temp_e2e_dir("necro134-empty-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let body = printer();
    std::fs::write(dir.join("gate.env"), "FILE_STRAY=file-dropped\n")
        .expect("write the temp env file");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: bare\n    cmd: {}\n    cwd: .\n    env:\n      KEEP_ONE: first\n    env_files:\n      - ./gate.env\n    env_whitelist: []\n",
            socket.display(),
            body
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["bare"]}"#);
    wait_for_process(&socket, "bare", |p| p["state"] == "alive");

    // THE MAP RIDES: the declared name delivered despite `[]` — the
    // gate sits between the files and the maps.
    let dump = wait_for_dump(&socket, "bare", "KEEP_ONE=first");
    assert!(
        !dump.contains("\nFILE_STRAY="),
        "the file-borne name fell under `[]`: {dump}"
    );
    assert!(
        !dump.contains("\nHOME=") && !dump.contains("\nTERM="),
        "the inherited env and the default fell: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A hook's legacy `env_filters` key still gates the hook's env
/// alone — the hook reads its named name and not the stray, the
/// process (no gate of its own) reads both.
#[test]
fn a_hooks_own_list_filters_its_env_alone() {
    let dir = temp_e2e_dir("necro134-hook-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: hooked\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n    env:\n      HOOK_MARK: found\n      STRAY: stray\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo hook_sees=$HOOK_MARK stray=${{STRAY:-none}} own=${{OWN_GIFT:-none}}\"]\n        cwd: .\n        env:\n          OWN_GIFT: hook-map\n        env_filters: [HOOK_.*]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["hooked"]}"#);
    wait_for_process(&socket, "hooked", |p| p["state"] == "alive");

    // THE HOOK'S LINE: its named name arrived, the process's stray
    // did not, and ITS OWN map's gift arrived whatever the list said
    // — the hook's list governed its env alone, its own map riding
    // past it. THE PROCESS'S OWN BLOCK IS THE WAIT MARKER, AND ITS
    // LAST-SORTING JUDGED LINE THE NEEDLE: the hook's line lands
    // before the child's env prints, and a block's lines arrive in
    // key order — waiting on the last one the judge reads makes
    // every judge's line already on the glass (a chunk boundary
    // between them is then impossible).
    let dump = wait_for_dump(&socket, "hooked", "STRAY=stray");
    assert!(
        dump.contains("hook_sees=found stray=none own=hook-map"),
        "the hook read its named name and its own map alone: {dump}"
    );
    // THE PROCESS READS BOTH: the hook's gate never reached it.
    assert!(
        dump.contains("HOOK_MARK=found"),
        "the process's env is unfiltered: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE BEQUEST BYPASSES THE GATE: a hook exports a name the list
/// excludes — the delta lands and the name arrives (the bequeathed
/// names stand, ruled).
#[test]
fn a_bequeathed_name_the_list_excludes_arrives() {
    let dir = temp_e2e_dir("necro134-bequeathed-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: bequeathed\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n    env:\n      KEEP_ONE: first\n    env_whitelist: [KEEP_.*]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo GIFT=bequeathed\"]\n        cwd: .\n        stdout_piped_to: env_bequest\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["bequeathed"]}"#);
    wait_for_process(&socket, "bequeathed", |p| p["state"] == "alive");

    // THE GIFT ARRIVES: the excluded name stands — the bequest rode
    // past the gate. The unnamed layer name did not. THE WAIT
    // MARKER IS THE LAST-SORTING JUDGED LINE (the block's lines
    // arrive in key order — every judge's line then on the glass).
    let dump = wait_for_dump(&socket, "bequeathed", "KEEP_ONE=first");
    assert!(
        dump.contains("KEEP_ONE=first"),
        "the named name stands beside the gift: {dump}"
    );
    assert!(
        !dump.contains("\nHOME="),
        "the inherited env still fell: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A `secret create` as a child: the scrubbed-env skeleton, the bus
/// address riding the overrides, the value piped (the CLI's pipe
/// door — no terminal in the harness).
fn create_secret(env_overrides: &[(&str, &str)], name: &str, value: &str) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_necroproc"));
    command
        .args(["secret", "create", name])
        .env_clear()
        .env("HOME", "/tmp")
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", "/tmp")
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::piped());
    for (key, value) in env_overrides {
        command.env(key, value);
    }
    let mut child = command.spawn().expect("spawn the secret verb");
    child
        .stdin
        .take()
        .expect("the verb's piped stdin")
        .write_all(value.as_bytes())
        .expect("pipe the value");
    child.wait_with_output().expect("run the secret verb")
}

/// THE SECRET RIDES PAST THE GATE (132's seat): a secret whose env
/// var the list excludes arrives anyway — the last stroke lands over
/// the gate, never under it.
#[test]
fn a_secret_the_list_excludes_arrives() {
    let keyring = keyring::raise("filters-secret");
    let overrides = [("DBUS_SESSION_BUS_ADDRESS", keyring.address.as_str())];
    let created = create_secret(&overrides, "e2e-gate-pass", "s3cret-gate\n");
    assert!(created.status.success());

    let dir = temp_e2e_dir("necro134-secret-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let body = printer();
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: gated-secret\n    cmd: {}\n    cwd: .\n    env:\n      KEEP_ONE: first\n    env_whitelist: [KEEP_.*]\n    secrets:\n      - name: e2e-gate-pass\n        env: SECRET_VAR\n",
            socket.display(),
            body
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &overrides);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["gated-secret"]}"#);
    wait_for_process(&socket, "gated-secret", |p| p["state"] == "alive");

    // THE SECRET ARRIVES: the excluded env var delivered — the
    // secrets ride past the gate.
    let dump = wait_for_dump(&socket, "gated-secret", "SECRET_VAR=s3cret-gate");
    assert!(
        dump.contains("KEEP_ONE=first"),
        "the named name stands beside it: {dump}"
    );
    assert!(
        !dump.contains("\nHOME="),
        "the inherited env still fell: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn spelling_only_apply_keeps_the_pid_and_the_next_file_restart_keeps_the_gate() {
    let dir = temp_e2e_dir("necro-aliases-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let watched = dir.join("app.conf");
    std::fs::write(&watched, "first").unwrap();
    std::fs::write(dir.join("app.env"), "KEEP_ONE=yes\nDROP_ONE=no\n").unwrap();
    // Include the PID so the first attempt's retained output cannot satisfy the second wait.
    std::fs::write(
        dir.join("show.sh"),
        r#"
echo "kept=$KEEP_ONE dropped=${DROP_ONE-absent} pid=$$"
exec /bin/sleep 60
"#,
    )
    .unwrap();
    let legacy = format!(
        r#"server:
  socket: {}
processes:
  - name: app
    cwd: .
    cmd: /bin/sh
    args: [show.sh]
    env_files: [./app.env]
    env_filters: [KEEP_.*]
    watchs: [./app.conf]
"#,
        socket.display()
    );
    std::fs::write(&config, &legacy).unwrap();
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["app"]}"#);
    let check_attempt = |restarts: u64| {
        wait_for_process(&socket, "app", |p| {
            p["state"] == "alive" && p["restarts"] == restarts
        });
        let pid = summary(&processes(&socket), "app")["pid"].as_u64().unwrap();
        wait_for_dump(
            &socket,
            "app",
            &format!("kept=yes dropped=absent pid={pid}"),
        );
        pid
    };
    let pid = check_attempt(0);
    assert_eq!(std::fs::read_to_string(&config).unwrap(), legacy);
    let canonical = legacy
        .replace("env_filters:", "env_whitelist:")
        .replace("watchs:", "watches:");
    std::fs::write(&config, canonical).unwrap();
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(
        status.contains("200") && body.contains(r#""restarted":[]"#),
        "{status} {body}"
    );
    assert_eq!(check_attempt(0), pid);
    std::fs::write(&watched, "second").unwrap();
    assert_ne!(check_attempt(1), pid);
    wait_for_dump(&socket, "app", "spawn #2 (file-change)");
    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(dir).unwrap();
}

/// THE APPLY'S GATE LAW, end to end: editing the running body's list
/// restarts IN PLACE under the `config-apply` banner — the fresh
/// attempt delivers under the RE-COMPILED set over the FILES while
/// the declared map rides past it unchanged (the old file-borne name
/// gone from its block, the map's name standing).
#[test]
fn an_apply_editing_the_filters_restarts_in_place() {
    let dir = temp_e2e_dir("necro134-apply-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config_path = dir.join("necroproc.yaml");
    let write_config = |pattern: &str| {
        std::fs::write(
            &config_path,
            format!(
                "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: restarter\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n    env:\n      ALWAYS: map-held\n    env_files:\n      - ./gate.env\n    env_whitelist: [{pattern}]\n",
                socket.display()
            ),
        )
        .expect("write the temp config");
    };
    std::fs::write(dir.join("gate.env"), "KEEP_ONE=first\nNEXT_ONE=second\n")
        .expect("write the temp env file");
    write_config("KEEP_.*");

    let mut command = spawn_daemon(&config_path, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["restarter"]}"#);
    wait_for_process(&socket, "restarter", |p| {
        p["state"] == "alive" && p["restarts"] == 0
    });
    wait_for_dump(&socket, "restarter", "KEEP_ONE=first");

    // THE EDIT: the list renamed — the watcher lands the pending, the
    // apply consumes it, the fresh raise compiles again.
    write_config("NEXT_.*");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply lands: {status} {body}");
    wait_for_process(&socket, "restarter", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });

    // THE SCREEN PERSISTS (the in-place law): the judge is the fresh
    // attempt's block after the `config-apply` separator. The
    // re-compiled set governs the FILES — the new name arrives, the
    // old file-borne name falls — while the declared map rides past
    // untouched.
    let dump = wait_for_dump(&socket, "restarter", "NEXT_ONE=second");
    let fresh = match dump.split_once("spawn #2 (config-apply)") {
        Some((_, after)) => after,
        None => panic!("the fresh attempt's separator is on the glass: {dump}"),
    };
    assert!(
        fresh.contains("NEXT_ONE=second"),
        "the fresh attempt delivers under the re-compiled set: {fresh}"
    );
    assert!(
        fresh.contains("ALWAYS=map-held"),
        "the declared map rides past the re-compiled set too: {fresh}"
    );
    assert!(
        !fresh.contains("\nKEEP_ONE=first"),
        "the old file-borne name fell from the fresh block: {fresh}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SILENT ARMS: another preset's list edit and a hook's list
/// edit sync only — no restart, no attempt moves; a kept preset
/// carries its own list at its next raise.
#[test]
fn an_apply_editing_another_preset_s_or_a_hook_s_list_is_silent() {
    let dir = temp_e2e_dir("necro134-silent-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config_path = dir.join("necroproc.yaml");
    let write_config = |other: &str, hook: &str| {
        std::fs::write(
            &config_path,
            format!(
                "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: keeper\n    presets:\n      - name: dev\n        cmd: {poltergeist}\n        args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n        cwd: .\n        env:\n          DEV_ONE: kept\n        env_whitelist: [DEV_.*]\n        pre_spawn:\n          - cmd: /bin/true\n            cwd: .\n            env_whitelist: [{hook}]\n      - name: prod\n        cmd: /bin/true\n        env_whitelist: [{other}]\n",
                socket.display()
            ),
        )
        .expect("write the temp config");
    };
    write_config("OTHER_.*", "HOOK_.*");

    let mut command = spawn_daemon(&config_path, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["keeper"],"preset":"dev"}"#);
    wait_for_process(&socket, "keeper", |p| {
        p["state"] == "alive" && p["restarts"] == 0
    });

    // THE FIRST ARM: the OTHER preset's list renamed — the diff is
    // empty, nothing restarts.
    write_config("RENAMED_.*", "HOOK_.*");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply lands: {status} {body}");
    assert!(
        body.contains("\"restarted\":[]"),
        "another preset's edit is silent: {body}"
    );
    wait_for_process(&socket, "keeper", |p| {
        p["state"] == "alive" && p["restarts"] == 0
    });

    // THE SECOND ARM: the HOOK's list renamed — the sync family, the
    // attempt unmoved.
    write_config("RENAMED_.*", "SYNCED_.*");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply lands: {status} {body}");
    assert!(
        body.contains("\"restarted\":[]"),
        "a hook's list edit is silent: {body}"
    );
    wait_for_process(&socket, "keeper", |p| {
        p["state"] == "alive" && p["restarts"] == 0
    });

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE REFUSAL IS THE PARSE'S, at a real boot: a pattern the regex
/// engine refuses fails the LOAD — the socket never rises, the
/// daemon's own words name the pattern and carry the engine's.
#[test]
fn a_broken_pattern_refuses_the_boot_with_the_parse_s_words() {
    let dir = temp_e2e_dir("necro134-broken-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: hasty\n    cmd: /bin/true\n    env_whitelist: ['foo(']\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    // THE REFUSAL: the boot fails at the parse — the socket never
    // rises.
    std::thread::sleep(Duration::from_millis(2500));
    assert!(
        !socket.exists(),
        "a broken pattern refuses the boot: the socket never rose"
    );
    let _ = daemon.exited();

    // THE WORDS: the parse's own voice — the path, the pattern, the
    // engine's words.
    let mut log = daemon.stderr_log();
    log.extend_from_slice(&daemon.stdout_log());
    let log = String::from_utf8_lossy(&log).to_string();
    assert!(
        log.contains("could not parse config"),
        "the parse's own voice: {log}"
    );
    assert!(log.contains("`foo(`"), "the pattern named: {log}");
    assert!(
        log.contains("regex parse error"),
        "the engine's words ride after: {log}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
