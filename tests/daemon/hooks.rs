//! The lifecycle hooks: the pre-spawn liturgy, the bequeathed deltas,
//! the stdin-dead guarantee, the group kill, the postmortem walk.

use serde_json::Value;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

mod lifecycle;

/// The other failure transition: a pre-spawn hook that fails crashes
/// the raise, and the stream's failure names the node with the hook's
/// verdict — after the pre-spawn stage it died in.
#[test]
fn the_failing_pre_spawn_hook_fails_the_stream_at_the_liturgy() {
    let dir = temp_e2e_dir("necroproc-e2e-stream-failhook-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, alive-now, --stdout-every, \"200\"]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"exit 7\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PIN dies in the liturgy (off-thread — the reply is the
    // settled arc): the corpse is on record, its hook separators on
    // the screen.
    let mortal_socket = socket.clone();
    let mortal_pin = std::thread::spawn(move || {
        let _ = post_json(&mortal_socket, "/pin", r#"{"names":["mortal"]}"#);
    });
    wait_for_process(&socket, "mortal", |p| {
        p["state"]["crashed"] == "pre_spawn_failed"
    });
    mortal_pin.join().expect("the mortal pin thread");
    wait_for_dump(&socket, "mortal", "pre-spawn #1");

    // THE STREAMED RESTART re-walks the liturgy and dies in it again —
    // the failure frame names the node with the hook's verdict, after
    // the pre-spawn stage it died in.
    let (mut stream, head) = open_progress(&socket, "/processes/mortal/restart", "{}");
    assert!(head.contains("200"), "{head}");
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");

    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-pre-spawn".to_owned(),
            "failure".to_owned()
        ],
        "the walk died in the liturgy: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    let failure = &terminal["failure"];
    assert_eq!(failure["node"], "mortal", "{terminal}");
    let reason = failure["reason"].as_str().expect("the verdict rides");
    assert!(
        reason.contains("pre-spawn"),
        "the verdict names the liturgy: {reason}"
    );
    drop(stream);

    // The corpse stands again — the rite failed in the liturgy once
    // more, and the pin that raised mortal KEEPS it pinned (the state
    // is the outcome; the retry verb owns the arc).
    wait_for_process(&socket, "mortal", |p| {
        p["state"]["crashed"] == "pre_spawn_failed"
    });
    assert_eq!(summary(&processes(&socket), "mortal")["pinned"], true);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE HOOK CONTRACT: a flagged
/// `pre_spawn` hook's stdout is the env bequest — parsed as env lines,
/// diffed against what the hook was sent, the DELTAS bequeathed; the
/// deltas OVERLAY the expanded, agg'ed env maps — the config's env
/// layers stand beneath, the delta rides on top. Both pinned at once:
/// the process-env var arrives (the base rule) AND the delta arrives
/// (the bequest).
#[test]
fn a_flagged_hook_bequeaths_its_deltas_over_the_base_rule() {
    let dir = temp_e2e_dir("necro10-e2e-bequest-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: hooked\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, ready, --stdout-every, \"300\"]\n    env:\n      NECRO10_HOOKLESS: untouched\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo NECRO10_DELTA=hello\"]\n        stdout_as_env_bequest: true\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["hooked"]}"#);
    wait_for_process(&socket, "hooked", |p| p["state"] == "alive");

    // The delta bequeathed: the child's env print names it.
    // The deltas OVERLAY the agg'ed env maps: the process-env layer
    // stands beneath (the base rule) AND the delta rides on top. The
    // env print is key-sorted, so waiting on the LATER var proves the
    // whole print flushed — DELTA (earlier) is then certain.
    let dump = wait_for_dump(&socket, "hooked", "NECRO10_HOOKLESS=untouched");
    assert!(
        dump.contains("NECRO10_DELTA=hello"),
        "the bequeathed delta rides on top of the base rule: {dump}"
    );
    assert!(
        dump.contains("NECRO10_HOOKLESS=untouched"),
        "the base rule's env layer stands beneath the bequest: {dump}"
    );
    // The liturgy is on the screen: the two separators + the ok line
    // naming the delta count — the hook's stdout is pure protocol (the
    // canonical shape: silences intermediates, pure export lines), so
    // the count is exactly the one export.
    assert!(dump.contains("pre-spawn #1: /bin/sh"), "{dump}");
    assert!(
        dump.contains("pre-spawn #1 ok (exit 0, +1 env deltas)"),
        "the ok separator names the delta count: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A hook with its own `cwd`/`env`/`env_file` runs where it is told
/// and sees its own values — the process's cwd is never its cwd, and
/// its layers shape its execution only.
#[test]
fn a_hook_runs_where_it_is_told_with_its_own_layers() {
    let dir = temp_e2e_dir("necro10-e2e-hookplace-");
    std::fs::create_dir_all(dir.join("sub")).expect("create the temp dirs");
    std::fs::create_dir_all(dir.join("other")).expect("create the process cwd");
    // macOS /var → /private/var: the hook's `pwd` speaks the canonical
    // form — canonicalize up front so the receipt compares honestly.
    let dir = dir.canonicalize().expect("canonicalize the temp dir");
    // The hook's env file lives under the HOOK's effective cwd (118):
    // the hook declares `cwd: $NECRO10_BASE/sub`, so `./hook.env`
    // resolves there — the daemon's directory is never consulted.
    std::fs::write(dir.join("sub/hook.env"), "NECRO10_FROM_FILE=file-value\n")
        .expect("write the hook env file under the hook's cwd");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: placed\n    cmd: {poltergeist}\n    args: [--stdout-text, ready, --stdout-every, \"300\"]\n    cwd: {dir_display}/other\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"pwd; echo V=$NECRO10_OWN F=$NECRO10_FROM_FILE\"]\n        cwd: $NECRO10_BASE/sub\n        env:\n          NECRO10_OWN: own-value\n        env_files: [./hook.env]\n",
            socket.display(),
            dir_display = dir.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[("NECRO10_BASE", dir.to_str().expect("utf8"))]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["placed"]}"#);
    wait_for_process(&socket, "placed", |p| p["state"] == "alive");

    // The hook's echo, between its separators: its own cwd (expanded
    // from the daemon env, anchored vs the config dir), its own env
    // map, its own env file.
    let dump = wait_for_dump(&socket, "placed", "ready");
    assert!(
        dump.contains(&format!("{}/sub", dir.display())),
        "the hook ran in ITS cwd: {dump}"
    );
    assert!(
        dump.contains("V=own-value F=file-value"),
        "the hook's own map + file fed its env: {dump}"
    );
    // The hook's layers shape the HOOK only: the child's world keeps
    // the process cwd (receipt via --print-cwd would need an arg; the
    // absence of the hook vars in the child is the displacement-free
    // base rule at work).
    assert!(
        !dump.contains("NECRO10_FROM_FILE=fil"),
        "the hook's env_file never leaks to the child: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A failing hook crashes the WHOLE raise as `pre_spawn_failed` — on
/// the wire, in the rite's refusal body, on the screen — and the
/// corpse is revivable: a revive RE-WALKS the hooks (fails again while
/// the jinx stands, then lives once it is gone).
#[test]
fn a_failing_hook_crashes_the_raise_as_pre_spawn_failed_and_revive_rewalks() {
    let dir = temp_e2e_dir("necro10-e2e-jinx-");
    let jinx = dir.join("jinx");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, alive-now, --stdout-every, \"200\"]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"[ -f {jinx_display} ] && exit 7; true\"]\n",
            socket.display(),
            jinx_display = jinx.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // First raise: no jinx, the hook passes, the process lives.
    let _ = post_json(&socket, "/pin", r#"{"names":["mortal"]}"#);
    wait_for_process(&socket, "mortal", |p| p["state"] == "alive");
    wait_for_dump(&socket, "mortal", "alive-now");

    // The jinx lands; the restart's re-walk hits it. The rite refuses,
    // naming the hook; the corpse is `pre_spawn_failed`.
    std::fs::write(&jinx, b"").expect("lay the jinx");
    // The verb commands (the receipt answers at once); the re-walk's
    // hook failure lands on the state — the screen names the hook.
    let (head, body) = post_json(&socket, "/processes/mortal/restart", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.contains("attempt"), "the receipt: {body}");
    wait_for_process(&socket, "mortal", |p| {
        p["state"]["crashed"] == "pre_spawn_failed"
    });

    // The screen names the failure between the daemon's separators.
    let dump = wait_for_dump(&socket, "mortal", "pre-spawn #1 failed (exit 7)");
    assert!(dump.contains("pre-spawn #1: /bin/sh"), "{dump}");

    // A revive RE-WALKS the hooks: the batch rite detaches the walk —
    // the reply is the claimed names; the re-walk's failure lands on
    // the state watch (still jinxed, still pre_spawn_failed).
    let (head, body) = post_json(&socket, "/processes/revive", "");
    let reply: Value = serde_json::from_str(&body)
        .unwrap_or_else(|_| panic!("the receipt parses: {head} {body:?}"));
    assert_eq!(
        reply["kicked"],
        serde_json::json!(["mortal"]),
        "the batch rite claimed the corpse: {reply}"
    );
    wait_for_process(&socket, "mortal", |p| {
        p["state"]["crashed"] == "pre_spawn_failed"
    });

    // The jinx lifted: the revive's re-walk passes — alive again.
    std::fs::remove_file(&jinx).expect("lift the jinx");
    let _ = post_json(&socket, "/processes/revive", "");
    wait_for_process(&socket, "mortal", |p| p["state"] == "alive");
    wait_for_dump(&socket, "mortal", "alive-now");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// Hooks are stdin-dead — the no-input guarantee extends to the
/// liturgy: a hook that reads stdin sees EOF instantly and the raise
/// proceeds.
#[test]
fn hooks_are_stdin_dead() {
    let dir = temp_e2e_dir("necro10-e2e-stdin-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: reader\n    cmd: {poltergeist}\n    args: [--stdout-text, ready, --stdout-every, \"300\"]\n    pre_spawn:\n      - cmd: /bin/cat\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["reader"]}"#);
    // `cat` on a dead stdin exits 0 at once — alive lands well inside
    // the deadline (a live stdin would hang the walk past it).
    wait_for_process(&socket, "reader", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "reader", "ready");
    assert!(
        dump.contains("pre-spawn #1 ok (exit 0)"),
        "the plain hook's ok separator carries no delta clause: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// An UNFLAGGED hook is a plain script: BOTH channels echo between its
/// separators and nothing is parsed — its stdout never bequeaths (the
/// other kind of hook, unbroken).
#[test]
fn an_unflagged_hook_echoes_but_bequeaths_nothing() {
    let dir = temp_e2e_dir("necro10-e2e-plain-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: plain\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, ready, --stdout-every, \"300\"]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo NECRO10_LEAK=1; echo noisy >&2\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["plain"]}"#);
    wait_for_process(&socket, "plain", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "plain", "ready");

    // Both channels echoed — stdout (the leak line) and stderr (the
    // noise) sit between the separators, and each echoed line commits
    // to column 0 (the echo does the tty's ONLCR work: bare pipe LFs
    // would otherwise leave the cursor mid-row and mangle the next
    // separator — the user-found bug).
    // The echoed line is the leak OUTSIDE the separator rows (the
    // start separator legitimately carries it inside the argv).
    let leak_row = dump
        .lines()
        .find(|line| line.contains("NECRO10_LEAK=1") && !line.contains("───"))
        .expect("the stdout echo row");
    assert!(
        flush_left(leak_row).starts_with("NECRO10_LEAK=1"),
        "the echoed line is flush-left: {leak_row:?}"
    );
    let noisy_row = dump
        .lines()
        .find(|line| line.contains("noisy") && !line.contains("───"))
        .expect("the stderr echo row");
    assert!(
        flush_left(noisy_row).starts_with("noisy"),
        "the echoed line is flush-left: {noisy_row:?}"
    );
    let ok_row = dump
        .lines()
        .find(|line| line.contains("pre-spawn #1 ok"))
        .expect("the ok separator row");
    assert!(
        flush_left(ok_row).starts_with("───"),
        "the separator starts at column 0: {ok_row:?}"
    );
    // Nothing parsed: the ok separator names no deltas...
    assert!(
        dump.contains("pre-spawn #1 ok (exit 0)"),
        "the plain ok separator: {dump}"
    );
    // ...and the CHILD's env print (everything after the spawn
    // separator is the child's own voice) carries no leak — the
    // hook's stdout echoed but bequeathed nothing. (The start
    // separator legitimately shows the leak inside the hook's argv —
    // that's the daemon speaking the command, not the env.)
    let child_voice = dump
        .split("spawn #1 (spawn)")
        .nth(1)
        .expect("the spawn separator is on the screen");
    assert!(
        !child_voice.contains("NECRO10_LEAK"),
        "the hook's stdout never bequeaths: {child_voice}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// Chatty junk on a flagged hook's stdout warns in the daemon's log
/// and is skipped — the lines that parse still apply.
#[test]
fn chatty_junk_stdout_warns_without_poisoning_the_deltas() {
    let dir = temp_e2e_dir("necro10-e2e-junk-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: chatty\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, ready, --stdout-every, \"300\"]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo this line is junk; echo NECRO10_GOOD=yes\"]\n        stdout_as_env_bequest: true\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["chatty"]}"#);
    wait_for_process(&socket, "chatty", |p| p["state"] == "alive");
    // The parseable line bequeathed, the junk gone from the walk.
    let dump = wait_for_dump(&socket, "chatty", "NECRO10_GOOD=yes");
    let child_voice = dump
        .split("spawn #1 (spawn)")
        .nth(1)
        .expect("the spawn separator is on the screen");
    assert!(
        !child_voice.contains("this line is junk"),
        "junk is not bequeathed as a value: {child_voice}"
    );

    // The daemon's own narration warned about the junk line.
    let _ = post_json(&socket, "/shutdown", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "the daemon never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut log = daemon.stderr_log();
    log.extend_from_slice(&daemon.stdout_log());
    let log = String::from_utf8_lossy(&log).to_string();
    assert!(
        log.contains("not KEY=VALUE"),
        "the junk line was warned, not swallowed: {log}"
    );
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// Empty stdout on a flagged hook → no deltas → THE BASE RULE STANDS:
/// the child runs on the full spawn-time env (process layers included),
/// not on a deltas-only contract.
#[test]
fn an_empty_bequest_keeps_the_base_rule() {
    let dir = temp_e2e_dir("necro10-e2e-empty-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: quiet\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, ready, --stdout-every, \"300\"]\n    env:\n      NECRO10_BASE_RULE: stands\n    pre_spawn:\n      - cmd: /usr/bin/true\n        stdout_as_env_bequest: true\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["quiet"]}"#);
    wait_for_process(&socket, "quiet", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "quiet", "NECRO10_BASE_RULE=stands");
    assert!(
        dump.contains("pre-spawn #1 ok (exit 0, +0 env deltas)"),
        "a flagged hook's ok separator speaks even at zero deltas: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A hook past its `timeout` is GROUP-killed and the walk treats it as
/// the hook's FAILURE: the raise crashes `pre-spawn-failed`, the pin
/// SUCCEEDS with the corpse pinned (the state is the outcome), a
/// re-pin retries the hook, the screen's end separator names
/// the timeout, and the daemon stays up for a healthy neighbor.
#[test]
fn a_hook_past_its_timeout_is_group_killed_and_the_raise_crashes() {
    let dir = temp_e2e_dir("necro10-e2e-timeout-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: sleeper\n    cmd: {poltergeist}\n    args: [--stdout-text, never, --stdout-every, \"300\"]\n    pre_spawn:\n      - cmd: /bin/sleep\n        args: [\"30\"]\n        timeout: 1\n  - name: healthy\n    cmd: {poltergeist}\n    args: [--stdout-text, still-fine, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PIN walks the liturgy (off-thread — the reply is the settled
    // arc): the hook burns its timeout, the group-kill reaps the
    // sleeper, and the attempt crashes `pre-spawn-failed` — the corpse
    // on record.
    let started = Instant::now();
    let liturgy_socket = socket.clone();
    let liturgy = std::thread::spawn(move || {
        let _ = post_json(&liturgy_socket, "/pin", r#"{"names":["sleeper"]}"#);
    });
    wait_for_process(&socket, "sleeper", |p| {
        p["state"].get("crashed") == Some(&serde_json::json!("pre_spawn_failed"))
    });
    liturgy.join().expect("the liturgy pin thread");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the timeout reaped promptly: {:?}",
        started.elapsed()
    );

    // The pin retries the failed hook and waits for the new timeout.
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["sleeper"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "the pin retries: {body}");
    assert!(body.contains(r#""pinned""#), "the receipt rides: {body}");
    let dump = get(&socket, "/processes/sleeper/output").1;
    assert_eq!(
        dump.matches("pre-spawn #1 failed (timeout after 1s)")
            .count(),
        2,
        "the end separator names the timeout: {dump}"
    );

    // The daemon stays up: the healthy neighbor pins and lives.
    let _ = post_json(&socket, "/pin", r#"{"names":["healthy"]}"#);
    wait_for_process(&socket, "healthy", |p| p["state"] == "alive");
    wait_for_dump(&socket, "healthy", "still-fine");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A PRESET SWAP SWAPS THE LITURGY: each
/// preset carries its own `pre_spawn` list; raising under `development`
/// walks development's hooks, swapping to `staging` walks staging's —
/// the old preset's hooks never run again for the new attempt.
#[test]
fn a_preset_swap_swaps_the_pre_spawn_liturgy() {
    let dir = temp_e2e_dir("necro10-e2e-swaplit-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: api\n    default_pin_preset: development\n    presets:\n      - name: development\n        cmd: {poltergeist}\n        args: [--stdout-text, dev-verse, --stdout-every, \"200\"]\n        pre_spawn:\n          - cmd: /bin/sh\n            args: [-c, \"echo DEV-LITURGY\"]\n      - name: staging\n        cmd: {poltergeist}\n        args: [--stdout-text, staging-verse, --stdout-every, \"200\"]\n        pre_spawn:\n          - cmd: /bin/sh\n            args: [-c, \"echo STAGING-LITURGY\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Raise under `development`: its liturgy runs, staging's does not.
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "api", "dev-verse");
    assert!(
        dump.contains("DEV-LITURGY"),
        "the development liturgy ran: {dump}"
    );
    assert!(
        !dump.contains("STAGING-LITURGY"),
        "the other preset's hooks stay out: {dump}"
    );

    // The swap: the fresh attempt walks the NEW preset's liturgy.
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["api"],"preset":"staging"}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "the swap lands");
    wait_for_process(&socket, "api", |p| {
        p["state"] == "alive" && p["active_preset"] == "staging"
    });
    let dump = wait_for_dump(&socket, "api", "staging-verse");
    assert!(
        dump.contains("STAGING-LITURGY"),
        "the staging liturgy ran on the swapped attempt: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A WITNESSED death walks the dead attempt's postmortem liturgy: the
/// crash banner, then hook 1 — whose failure only WARNS (the walk
/// continues) — then hook 2, which reads the death reason from its
/// env. The lifecycle state stays `crashed`, untouched by any hook
/// ending.
#[test]
fn a_crash_walks_the_postmortem_liturgy_and_the_reason_reaches_the_hook() {
    let dir = temp_e2e_dir("necro10-e2e-requiem-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, alive-verse, --stdout-every, \"200\", --exit-after, \"1\", --exit-code, \"3\"]\n    postmortem:\n      - cmd: /bin/sh\n        args: [-c, \"echo doomed-hook; exit 7\"]\n      - cmd: /bin/sh\n        args: [-c, \"echo requiem=\\\"$NECROPROC_DEATH_REASON\\\"\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["mortal"]}"#);
    wait_for_process(&socket, "mortal", |p| p["state"] == "alive");
    wait_for_dump(&socket, "mortal", "alive-verse");

    // The crash, then the walk — the reason rides the second hook's
    // env, past the first hook's failure. THE WAIT ANCHORS ON THE
    // SETTLE: the screen voice's line now STREAMS during the hook —
    // the ok separator provably follows it (the drains join before
    // the settle speaks), so waiting there puts every assert on
    // solid ground. The unquoted-echo law still rules the requiem
    // assert: the separator itself carries the expanded argv (with
    // quotes), so only the streamed row proves the hook spoke.
    let dump = wait_for_dump(&socket, "mortal", "postmortem #2 ok");
    assert!(
        dump.contains("crashed #1 (exited (code 3))"),
        "the death banner speaks the crash: {dump}"
    );
    assert!(
        dump.contains("postmortem #1: /bin/sh -c echo doomed-hook; exit 7")
            && dump.contains("postmortem #1 failed (exit 7)"),
        "the failing hook's separators speak: {dump}"
    );
    assert!(
        dump.contains("requiem=exited (code 3)"),
        "NECROPROC_DEATH_REASON reached the hook — the banner's own words: {dump}"
    );
    assert!(
        dump.contains("postmortem #2 ok"),
        "the walk continued past the failure: {dump}"
    );
    wait_for_process(&socket, "mortal", |p| p["state"].is_object());
    let snapshot = processes(&socket);
    let mortal = summary(&snapshot, "mortal");
    assert!(
        mortal["state"].is_object() && mortal["state"].to_string().contains("exited"),
        "the lifecycle state is untouched by the walk: {mortal}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE STDIN HAND-OFF — a `stdin`-voiced pre-spawn hook at the walk's
/// last hands its stdout to the
/// main command as the whole of its stdin — a real pipe, closed
/// behind the bytes (ruled: the same law as a task's). The child's
/// own reprint is the proof: the terminal echoes nothing, no
/// canonical line cap trims the feed, and the read meets EOF. The
/// token is assembled at runtime, so the needle can only be what the
/// child read and printed, never the separator's argv (and the piping
/// hook's stdout is consumed, never echoed).
#[test]
fn a_piping_walk_hands_its_stdout_to_the_main_command_as_a_closed_pipe() {
    let dir = temp_e2e_dir("necro89-e2e-inject-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: fed\n    cmd: /bin/sh\n    args: [-c, \"read line; rest=$$(wc -c | tr -d ' '); echo fed:$$line rest:$$rest; echo ready; sleep 30\"]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo necro89-$$(printf %s inj)ected; printf 'x%.0s' $$(seq 6000)\"]\n        stdout_piped_to: stdin\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["fed"]}"#);
    wait_for_process(&socket, "fed", |p| p["state"] == "alive");

    // The bytes landed through the pipe, whole and to EOF: the child
    // read the line, counted the 6,000-byte run behind it past what a
    // terminal's line buffer would keep, and moved on to `ready`.
    let dump = wait_for_dump(&socket, "fed", "ready");
    assert!(
        dump.contains("fed:necro89-injected rest:6000"),
        "the child read the hook's bytes through the pipe, whole: {dump}"
    );
    assert_eq!(
        dump.matches("necro89-injected").count(),
        1,
        "nothing echoes — the only copy is the child's reprint: {dump}"
    );
    assert!(
        !dump.contains("xxxxx"),
        "the long run never echoes onto the glass: {dump}"
    );
    assert!(
        dump.contains("pre-spawn #1 ok (exit 0, piped to stdin)"),
        "the hook's stdout was consumed, the tail says so: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE BIRTH GATE: a `before_init` hook that fails crashes the birth
/// before the exec window ever opens — the pin's summon lands the
/// corpse with the pinned WIRE WORD (`before-init-failed`), the
/// gate's speech streams onto the glass, and the raise separator
/// never speaks. The needle is runtime-assembled (`gate''d`): the
/// separator echoes the expanded argv with quotes, so only the
/// STREAM can match the plain word.
#[test]
fn a_failing_before_init_hook_crashes_the_birth_at_the_gate() {
    let dir = temp_e2e_dir("necroproc-e2e-gate-failhook-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, alive-now, --stdout-every, \"200\"]\n    before_init:\n      - cmd: /bin/sh\n        args: [-c, \"echo gate''d; exit 7\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PIN dies in the gate (off-thread — the reply is the settled
    // arc): the corpse is on record, the wire word pinned.
    let mortal_socket = socket.clone();
    let mortal_pin = std::thread::spawn(move || {
        let _ = post_json(&mortal_socket, "/pin", r#"{"names":["mortal"]}"#);
    });
    wait_for_process(&socket, "mortal", |p| {
        p["state"]["crashed"] == "before-init-failed"
    });
    let _ = mortal_pin.join();

    // The wait anchors on the FAILURE SETTLE: the gate's line STREAMED
    // during the hook; the failure separator provably follows it.
    let dump = wait_for_dump(&socket, "mortal", "before-init #1 failed (exit 7)");
    assert!(
        dump.contains("gated"),
        "the gate's line streamed live: {dump}"
    );
    assert!(
        dump.contains("before-init #1: /bin/sh -c echo gate''d; exit 7"),
        "the separator carries the expanded argv: {dump}"
    );
    assert!(
        !dump.contains("spawn #1"),
        "the gate crashed before the exec window opened: {dump}"
    );
    assert_eq!(
        summary(&processes(&socket), "mortal")["pinned"],
        true,
        "the corpse keeps its pin — the revive owns the retry arc"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
