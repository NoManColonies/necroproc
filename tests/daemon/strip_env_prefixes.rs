//! The cut, end to end (135): a stripped process delivers the
//! remainders from its FILES while the declared `env` map stands
//! whole (the cut sits between the files and the map — ruled), the
//! gate reads the name before the cut, a cut over a born file name
//! wins and never lands on a declared name, a bequeathed prefixed
//! name and a secret's env name stand, a hook's own list cuts its
//! own file's names alone (its own map riding past), and an apply
//! editing the list restarts in place under the `config-apply`
//! banner (another preset's and a hook's are silent).

use crate::common::keyring;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::process::Output;
use std::process::Stdio;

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

/// A STRIPPED PROCESS DELIVERS THE REMAINDERS FROM ITS FILES: the
/// prefixed file's `APP_FOO` arrives cut while the declared `env`
/// map's `APP_ONE` stands WHOLE — the cut sits between the files and
/// the map — and the unlisted name stands whole.
#[test]
fn a_stripped_process_delivers_the_remainders() {
    let dir = temp_e2e_dir("necro135-stripped-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let body = printer();
    std::fs::write(dir.join("gate.env"), "FOO=file-loaded\n").expect("write the temp env file");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: stripped\n    cmd: {}\n    cwd: .\n    env:\n      APP_ONE: first\n      OTHER: kept\n    env_files:\n      - path: ./gate.env\n        prefix: APP_\n    strip_env_prefixes: [APP_]\n",
            socket.display(),
            body
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["stripped"]}"#);
    wait_for_process(&socket, "stripped", |p| p["state"] == "alive");

    // THE MAP'S OWN NAME STANDS WHOLE (ruled: the cut sits between
    // the files and the map — it does not affect the same-level env
    // map): the declared `APP_ONE` arrives under its own name, the
    // list inert on it; the FILE's prefixed name arrives cut. THE
    // PRESENCE JUDGES SPEAK NO LEADING NEWLINE (a name may be the
    // block's first line, the separator's reset code gluing to it),
    // AND THE WAIT MARKER IS THE LAST-SORTING JUDGED LINE: a block's
    // lines arrive in key order, so waiting on the last one the
    // judge reads puts every judge's line on the glass.
    let dump = wait_for_dump(&socket, "stripped", "OTHER=kept");
    assert!(
        dump.contains("APP_ONE=first"),
        "the declared map name stood whole: {dump}"
    );
    assert!(
        dump.contains("FOO=file-loaded"),
        "the file's prefixed name arrived cut: {dump}"
    );
    assert!(
        dump.contains("OTHER=kept"),
        "the unlisted name stood whole: {dump}"
    );
    // THE MAP'S NAME WAS NEVER CUT, the file's original gone.
    assert!(
        !dump.contains("\nONE=first") && !dump.contains("\nAPP_FOO="),
        "the cut never touched the map, the file's original gone: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE GATE READS THE NAME BEFORE THE CUT: the pattern matches the
/// FILE-borne ORIGINAL — the admitted name delivered un-prefixed.
/// THE MAP RIDES PAST BOTH (ruled): a declared `env` name the
/// pattern excludes arrives whole (the gate's bypass) and uncut (the
/// cut sitting between the files and the map), a FILE-borne stray
/// falls at the gate.
#[test]
fn the_gate_reads_the_name_before_the_cut() {
    let dir = temp_e2e_dir("necro135-gate-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let body = printer();
    std::fs::write(
        dir.join("gate.env"),
        "APP_ONE=file-gated\nFILE_STRAY=file-dropped\n",
    )
    .expect("write the temp env file");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: gated\n    cmd: {}\n    cwd: .\n    env:\n      MAP_KEPT: map-kept\n    env_files:\n      - ./gate.env\n    env_whitelist: [APP_.*]\n    strip_env_prefixes: [APP_]\n",
            socket.display(),
            body
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["gated"]}"#);
    wait_for_process(&socket, "gated", |p| p["state"] == "alive");

    // THE ADMITTED FILE NAME ARRIVES CUT: the gate spoke the
    // ORIGINAL (admitting `APP_ONE`), the cut rode behind it.
    let dump = wait_for_dump(&socket, "gated", "ONE=file-gated");
    assert!(
        dump.contains("ONE=file-gated"),
        "the admitted name delivered un-prefixed: {dump}"
    );
    // THE MAP'S NAME RODE PAST THE GATE, UNCUT: the declared name
    // bypasses the list, and no prefix of the cut's names it.
    assert!(
        dump.contains("MAP_KEPT=map-kept"),
        "the declared map name rode past both, whole: {dump}"
    );
    // THE FILE-BORNE STRAY FELL AT THE GATE, the file's original
    // name cut away.
    assert!(
        !dump.contains("\nFILE_STRAY="),
        "the file-borne stray fell at the gate: {dump}"
    );
    assert!(
        !dump.contains("\nAPP_ONE="),
        "the original name never delivered: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CUT WINS A BORN FILE NAME, silently: both names FILE-borne —
/// the cut pair lands over the born name of its remainder, whatever
/// the file's line order. (A DECLARED name is exempt — the next
/// needle.)
#[test]
fn a_cut_over_a_born_name_wins() {
    let dir = temp_e2e_dir("necro135-wins-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let body = printer();
    std::fs::write(dir.join("gate.env"), "APP_ONE=file-cut\nONE=born-file\n")
        .expect("write the temp env file");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: winner\n    cmd: {}\n    cwd: .\n    env_files:\n      - ./gate.env\n    strip_env_prefixes: [APP_]\n",
            socket.display(),
            body
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["winner"]}"#);
    wait_for_process(&socket, "winner", |p| p["state"] == "alive");

    let dump = wait_for_dump(&socket, "winner", "ONE=file-cut");
    assert!(
        dump.contains("ONE=file-cut"),
        "the cut's value won the shared remainder: {dump}"
    );
    assert!(
        !dump.contains("\nONE=born-file"),
        "the born name's value never delivered: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CUT NEVER LANDS ON A DECLARED NAME (ruled: it does not affect
/// the same-level env map): the file's `APP_ONE` cutting toward the
/// map's `ONE` — the map's value stands, the cut pair dropped —
/// while the file's unclaimed name takes its cut.
#[test]
fn a_cut_never_lands_on_a_declared_name() {
    let dir = temp_e2e_dir("necro135-declared-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let body = printer();
    std::fs::write(dir.join("gate.env"), "APP_ONE=file-cut\nAPP_TWO=file-two\n")
        .expect("write the temp env file");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: declared\n    cmd: {}\n    cwd: .\n    env:\n      ONE: map-held\n    env_files:\n      - ./gate.env\n    strip_env_prefixes: [APP_]\n",
            socket.display(),
            body
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["declared"]}"#);
    wait_for_process(&socket, "declared", |p| p["state"] == "alive");

    // THE CUT FIRES ON THE FILES: the unclaimed `APP_TWO` arrives
    // `TWO` — the marker the LAST-SORTING JUDGED LINE (the block's
    // lines arrive in key order).
    let dump = wait_for_dump(&socket, "declared", "TWO=file-two");
    assert!(
        dump.contains("TWO=file-two"),
        "the cut fired on the file's unclaimed name: {dump}"
    );
    // THE MAP'S VALUE STANDS: `ONE` carries the map's words, the
    // cut pair dropped.
    assert!(
        dump.contains("ONE=map-held"),
        "the map's value stood — the cut never landed: {dump}"
    );
    assert!(
        !dump.contains("\nONE=file-cut") && !dump.contains("\nAPP_ONE="),
        "the declared name was never affected: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE BEQUEST IS NEVER CUT (ruled): a hook exports a prefixed name
/// the list would cut — the delta lands and the name arrives WHOLE
/// (the bequeathed names stand).
#[test]
fn a_bequeathed_prefixed_name_stands() {
    let dir = temp_e2e_dir("necro135-bequest-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: bequeathed\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n    env:\n      KEEP_ONE: first\n    strip_env_prefixes: [APP_]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo APP_DELTA=bequeathed\"]\n        cwd: .\n        stdout_piped_to: env_bequest\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["bequeathed"]}"#);
    wait_for_process(&socket, "bequeathed", |p| p["state"] == "alive");

    // THE GIFT ARRIVES WHOLE: the prefixed name stood uncut — the
    // bequest rode past the cut.
    let dump = wait_for_dump(&socket, "bequeathed", "KEEP_ONE=first");
    assert!(
        dump.contains("APP_DELTA=bequeathed"),
        "the bequeathed prefixed name stood: {dump}"
    );
    assert!(
        !dump.contains("\nDELTA=bequeathed"),
        "the cut never touched the bequest: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A HOOK'S LIST IS ITS OWN: the hook's cut rebuilds the hook's env
/// alone — ITS OWN MAP RIDES PAST ITS OWN CUT (ruled: the cut sits
/// between the files and the map), the hook's own FILE's names take
/// the cut, and the process (no list of its own) delivers its env
/// whole.
#[test]
fn a_hooks_own_list_cuts_its_env_alone() {
    let dir = temp_e2e_dir("necro135-hook-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(dir.join("hook.env"), "HOOK_FILE=hook-file\n")
        .expect("write the temp hook env file");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: hooked\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n    env:\n      HOOK_MARK: found\n      STRAY: stray\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo hook_sees=${{MARK:-none}} file=${{FILE:-none}}\"]\n        cwd: .\n        env:\n          HOOK_MARK: hook-map\n        env_files:\n          - ./hook.env\n        strip_env_prefixes: [HOOK_]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["hooked"]}"#);
    wait_for_process(&socket, "hooked", |p| p["state"] == "alive");

    // THE HOOK'S LINE: ITS OWN MAP'S NAME STOOD WHOLE (the hook read
    // `HOOK_MARK` — the cut inert on its own map), its own FILE's
    // name arrived CUT (`FILE`) — the hook's list governs its env
    // alone. THE PROCESS'S OWN BLOCK IS THE WAIT MARKER, AND ITS
    // LAST-SORTING JUDGED LINE THE NEEDLE: the hook's line lands
    // before the child's env prints, and a block's lines arrive in
    // key order — waiting on the last one the judge reads makes
    // every judge's line already on the glass (speaking no leading
    // newline: the block's first env line glues to the separator's
    // reset code).
    let dump = wait_for_dump(&socket, "hooked", "STRAY=stray");
    assert!(
        dump.contains("hook_sees=none file=hook-file"),
        "the hook's own map stood whole, its own file cut: {dump}"
    );
    // THE PROCESS'S ENV IS UNTOUCHED: the hook's list never reached
    // it.
    assert!(
        dump.contains("HOOK_MARK=found") && dump.contains("STRAY=stray"),
        "the process's env delivered whole: {dump}"
    );
    assert!(
        !dump.contains("\nMARK=hook-map") && !dump.contains("\nFILE=hook-file"),
        "the hook's cut never reached the child's env: {dump}"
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

/// A SECRET'S ENV NAME STANDS (132's seat): the secret injects at
/// the LAST stroke, after the cut — its env var arrives whole
/// whatever the list would cut.
#[test]
fn a_secret_s_env_name_stands() {
    let keyring = keyring::raise("strip-secret");
    let overrides = [("DBUS_SESSION_BUS_ADDRESS", keyring.address.as_str())];
    let created = create_secret(&overrides, "e2e-strip-pass", "s3cret-strip\n");
    assert!(created.status.success());

    let dir = temp_e2e_dir("necro135-secret-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let body = printer();
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: secreted\n    cmd: {}\n    cwd: .\n    env:\n      KEEP_ONE: first\n    strip_env_prefixes: [SECRET_]\n    secrets:\n      - name: e2e-strip-pass\n        env: SECRET_VAR\n",
            socket.display(),
            body
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &overrides);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["secreted"]}"#);
    wait_for_process(&socket, "secreted", |p| p["state"] == "alive");

    // THE SECRET ARRIVES WHOLE: its env var stood uncut — the
    // secrets ride past the cut.
    let dump = wait_for_dump(&socket, "secreted", "SECRET_VAR=s3cret-strip");
    assert!(
        dump.contains("KEEP_ONE=first"),
        "the unlisted name stands beside it: {dump}"
    );
    assert!(
        !dump.contains("\nVAR=s3cret-strip"),
        "the cut never touched the secret's name: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE APPLY'S CUT LAW, end to end: editing the running body's list
/// restarts IN PLACE under the `config-apply` banner — the fresh
/// attempt delivers under the NEW list (the renamed cut applied, the
/// old cut's remainder gone from its block).
#[test]
fn an_apply_editing_the_strip_restarts_in_place() {
    let dir = temp_e2e_dir("necro135-apply-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config_path = dir.join("necroproc.yaml");
    let write_config = |list: &str| {
        std::fs::write(
            &config_path,
            format!(
                "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: restarter\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n    env_files:\n      - ./gate.env\n    strip_env_prefixes: [{list}]\n",
                socket.display()
            ),
        )
        .expect("write the temp config");
    };
    std::fs::write(dir.join("gate.env"), "A_ONE=first\nB_ONE=second\n")
        .expect("write the temp env file");
    write_config("A_");

    let mut command = spawn_daemon(&config_path, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["restarter"]}"#);
    wait_for_process(&socket, "restarter", |p| {
        p["state"] == "alive" && p["restarts"] == 0
    });
    // THE FIRST SHAPE: `A_` cut — `A_ONE` arrives `ONE`, `B_ONE`
    // stands whole.
    wait_for_dump(&socket, "restarter", "ONE=first");

    // THE EDIT: the list renamed — the watcher lands the pending, the
    // apply consumes it, the fresh raise cuts the other family.
    write_config("B_");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply lands: {status} {body}");
    wait_for_process(&socket, "restarter", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });

    // THE SCREEN PERSISTS (the in-place law): the judge is the fresh
    // attempt's block after the `config-apply` separator — `A_ONE`
    // stands whole again, `B_ONE` arrives cut, the old remainder
    // gone from the fresh block.
    let dump = wait_for_dump(&socket, "restarter", "ONE=second");
    let fresh = match dump.split_once("spawn #2 (config-apply)") {
        Some((_, after)) => after,
        None => panic!("the fresh attempt's separator is on the glass: {dump}"),
    };
    assert!(
        fresh.contains("A_ONE=first"),
        "the unlisted family stood whole again: {fresh}"
    );
    assert!(
        fresh.contains("ONE=second"),
        "the fresh attempt delivers under the new cut: {fresh}"
    );
    assert!(
        !fresh.contains("\nONE=first"),
        "the old cut's remainder fell from the fresh block: {fresh}"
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
    let dir = temp_e2e_dir("necro135-silent-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config_path = dir.join("necroproc.yaml");
    let write_config = |other: &str, hook: &str| {
        std::fs::write(
            &config_path,
            format!(
                "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: keeper\n    presets:\n      - name: dev\n        cmd: {poltergeist}\n        args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n        cwd: .\n        env:\n          DEV_ONE: kept\n        strip_env_prefixes: [DEV_]\n        pre_spawn:\n          - cmd: /bin/true\n            cwd: .\n            strip_env_prefixes: [{hook}]\n      - name: prod\n        cmd: /bin/true\n        strip_env_prefixes: [{other}]\n",
                socket.display()
            ),
        )
        .expect("write the temp config");
    };
    write_config("OTHER_", "HOOK_");

    let mut command = spawn_daemon(&config_path, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["keeper"],"preset":"dev"}"#);
    wait_for_process(&socket, "keeper", |p| {
        p["state"] == "alive" && p["restarts"] == 0
    });

    // THE FIRST ARM: the OTHER preset's list renamed — the diff is
    // empty, nothing restarts.
    write_config("RENAMED_", "HOOK_");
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
    write_config("RENAMED_", "SYNCED_");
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
