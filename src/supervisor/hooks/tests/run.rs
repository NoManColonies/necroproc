use super::*;

use crate::entity::StdoutPipe;

// ---- the postmortem walk's DRIVER law ----
// Same runner, different failure posture: warn-and-continue, the
// state untouched, the death reason in the hook's env, no state
// watch (a hook's timeout is its only bound).

/// A metadata whose selection carries the postmortem hooks under
/// test — the walk reads the dead attempt's instruction from the
/// selection (the corpse keeps its revive target).
fn selected_meta(hooks: Vec<HookScript>) -> Arc<ProcessMetadata> {
    let meta = bare_meta();
    let mut instruction = instruction();
    instruction.postmortem = hooks;
    meta.selection.send_replace(Some(instruction));
    meta
}

fn echo_hook(script: &str) -> HookScript {
    HookScript {
        cmd: "/bin/sh".to_string(),
        args: vec![String::from("-c"), script.to_string()],
        ..HookScript::default()
    }
}

#[test]
fn a_failing_postmortem_hook_warns_and_the_walk_continues() {
    let meta = selected_meta(vec![
        echo_hook("echo doomed; echo broken >&2; exit 7"),
        echo_hook("echo survivor"),
    ]);
    let state_before = meta.state.borrow().clone();
    run_postmortem(
        &ProcessName::new("hooked"),
        &meta,
        1,
        DeathReason::Crashed(crate::entity::CrashReason::Exited(Some(7))),
        &BTreeMap::new(),
    );
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("postmortem #1 failed (exit 7)"),
        "the failure speaks its separator: {screen}"
    );
    assert!(
        screen.contains("doomed") && screen.contains("broken"),
        "a failed hook's channels echo either way: {screen}"
    );
    assert!(
        screen.contains("postmortem #2: /bin/sh -c echo survivor")
            && screen.contains("postmortem #2 ok"),
        "the walk continued past the failure to hook #2: {screen}"
    );
    assert_eq!(
        *meta.state.borrow(),
        state_before,
        "the lifecycle state is untouched by any hook ending"
    );
}

#[test]
fn the_death_reason_reaches_the_hook_env() {
    // The banner's own words ride NECROPROC_DEATH_REASON — the
    // hook that fires on a crash knows it is a crash.
    let meta = selected_meta(vec![echo_hook(
        "echo reason=\"$NECROPROC_DEATH_REASON\"; echo who=$NECROPROC_PROCESS/$NECROPROC_ATTEMPT",
    )]);
    meta.state.send_replace(State::Rising);
    run_postmortem(
        &ProcessName::new("hooked"),
        &meta,
        3,
        DeathReason::Crashed(crate::entity::CrashReason::Exited(Some(7))),
        &BTreeMap::new(),
    );
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("reason=exited (code 7)"),
        "the crash verdict rides the env var: {screen}"
    );
    assert!(
        screen.contains("who=hooked/3"),
        "the context vars join the death var: {screen}"
    );
}

#[test]
fn the_unpin_reason_reads_as_the_banner_names_it() {
    let meta = selected_meta(vec![echo_hook("echo reason=\"$NECROPROC_DEATH_REASON\"")]);
    run_postmortem(
        &ProcessName::new("hooked"),
        &meta,
        2,
        DeathReason::Unpin,
        &BTreeMap::new(),
    );
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("reason=unpin"),
        "a kill-owned ending reads `unpin`: {screen}"
    );
}

#[test]
fn a_postmortem_hook_is_stdin_dead() {
    // `cat` on a dead stdin reads EOF and exits at once — the
    // no-input guarantee extends to the postmortem walk (a leaked
    // pty would hang the walk, and with it the settle).
    let meta = selected_meta(vec![HookScript {
        cmd: "/bin/cat".to_string(),
        ..HookScript::default()
    }]);
    run_postmortem(
        &ProcessName::new("hooked"),
        &meta,
        1,
        DeathReason::Unpin,
        &BTreeMap::new(),
    );
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("postmortem #1 ok (exit 0)"),
        "cat read EOF from the dead stdin: {screen}"
    );
}

#[test]
fn no_postmortem_hooks_is_zero_work_and_no_separators() {
    let meta = selected_meta(Vec::new());
    run_postmortem(
        &ProcessName::new("hooked"),
        &meta,
        1,
        DeathReason::Unpin,
        &BTreeMap::new(),
    );
    assert!(
        !meta
            .screen
            .lock()
            .screen()
            .contents()
            .contains("postmortem"),
        "no separators without hooks"
    );
}

#[test]
fn a_postmortem_hook_past_its_timeout_warns_and_the_walk_goes_on() {
    // Detached: no state watch aborts the walk — the timeout is
    // the only bound. The failure warns, the walk continues.
    let mut sleeper = HookScript {
        cmd: "/bin/sleep".to_string(),
        args: vec![String::from("30")],
        ..HookScript::default()
    };
    sleeper.timeout = Some(Duration::from_millis(300));
    let meta = selected_meta(vec![sleeper, echo_hook("echo survivor")]);
    let started = Instant::now();
    run_postmortem(
        &ProcessName::new("hooked"),
        &meta,
        1,
        DeathReason::Unpin,
        &BTreeMap::new(),
    );
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(10),
        "the group-kill reaps promptly: {elapsed:?}"
    );
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("postmortem #1 failed (timeout after 300ms)")
            && screen.contains("postmortem #2 ok"),
        "the timeout warned, the walk continued: {screen}"
    );
    assert_eq!(
        *meta.state.borrow(),
        State::Idle,
        "the state stays whatever the death landed it"
    );
}

#[test]
fn deltas_accumulate_across_the_walk_and_hook_n_sees_hook_n_minus_1() {
    let mut instruction = instruction();
    instruction.pre_spawn = vec![
        {
            let mut h = make_hook("/bin/sh", &["-c", "echo NECRO10_D1=one"]);
            h.stdout_piped_to = StdoutPipe::EnvBequest;
            h
        },
        // Hook 2 expands its arg against the agg WITH hook 1's
        // delta, then bequeaths a chain off it.
        {
            let mut h = make_hook(
                "/bin/sh",
                &[
                    "-c",
                    "echo NECRO10_D1=two; echo NECRO10_CHAIN=$NECRO10_D1/plus",
                ],
            );
            h.stdout_piped_to = StdoutPipe::EnvBequest;
            h
        },
    ];
    let meta = bare_meta();
    meta.state.send_replace(State::Rising);
    let plan = plan_with(&[], None);
    let (deltas, piped) = run_pre_spawn(
        &ProcessName::new("hooked"),
        &meta,
        &instruction,
        &plan,
        1,
        &daemon(&[]),
    )
    .expect("the walk completes");
    assert_eq!(
        deltas.get("NECRO10_D1").map(String::as_str),
        Some("two"),
        "later hooks overwrite earlier deltas on the same key"
    );
    assert_eq!(
        deltas.get("NECRO10_CHAIN").map(String::as_str),
        Some("one/plus"),
        "hook 2 ran on hook 1's bequeathed delta — its shell saw \
             NECRO10_D1=one, and so did its field expansion"
    );
    assert!(piped.is_none(), "protocol voices leave nothing to carry");
}

#[test]
fn a_hook_past_its_timeout_is_group_killed_and_the_walk_treats_it_as_failure() {
    let mut instruction = instruction();
    let mut sleeper = make_hook("/bin/sleep", &["30"]);
    sleeper.timeout = Some(Duration::from_millis(300));
    instruction.pre_spawn = vec![sleeper];
    let meta = bare_meta();
    meta.state.send_replace(State::Rising);
    let plan = plan_with(&[], None);
    let started = Instant::now();
    let err = run_pre_spawn(
        &ProcessName::new("hooked"),
        &meta,
        &instruction,
        &plan,
        1,
        &daemon(&[]),
    )
    .expect_err("the timed-out hook crashes the walk");
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(10),
        "the group-kill reaps promptly: {elapsed:?}"
    );
    match err {
        SpawnError::PreSpawn { detail, .. } => {
            assert!(
                detail.contains("timeout after 300ms"),
                "the timeout is named: {detail}"
            );
        }
        other => panic!("the timeout is a PreSpawn failure: {other:?}"),
    }
    // The screen named the timeout too.
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("pre-spawn #1 failed (timeout after 300ms)"),
        "the end separator names the timeout: {screen}"
    );
}

#[test]
fn the_dying_abort_group_kills_and_yields_no_crash() {
    let mut instruction = instruction();
    // No timeout: the `Dying` abort is the manual escape hatch.
    instruction.pre_spawn = vec![make_hook("/bin/sleep", &["30"])];
    let meta = bare_meta();
    meta.state.send_replace(State::Rising);
    // The killer lands mid-walk: a thread flips the state off
    // `Rising` shortly in.
    let state = meta.state.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        state.send_replace(State::Banished);
    });
    let plan = plan_with(&[], None);
    let err = run_pre_spawn(
        &ProcessName::new("hooked"),
        &meta,
        &instruction,
        &plan,
        1,
        &daemon(&[]),
    )
    .expect_err("the abort ends the walk");
    match err {
        SpawnError::Abandoned { .. } => {}
        other => panic!("the abort is an Abandoned raise: {other:?}"),
    }
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("pre-spawn #1 aborted"),
        "the abort speaks its separator: {screen}"
    );
}

/// THE MANGLED-SEPARATOR BUG (user finding): the hook's pipes are
/// plain pipes — no tty driver — so its stderr/stdout line feeds
/// stay BARE, and a bare LF on a vt100 moves down KEEPING THE
/// COLUMN. The echo must do the tty's ONLCR work itself: every
/// line commits to column 0, and the daemon's next separator never
/// starts mid-row (where it would wrap mid-word).
#[test]
fn the_echo_commits_its_lines_so_separators_start_at_column_zero() {
    let meta = bare_meta();
    // Exactly the repro's shape: sh's stderr line + bare LF, then
    // the daemon's failure separator.
    meta.write_output(b"sh: export ...: command not found\n");
    meta.write_banner("pre-spawn #1 failed (exit 127)");
    let screen = meta.screen.lock().screen().contents();
    let banner_row = screen
        .lines()
        .find(|line| line.contains("pre-spawn #1 failed"))
        .expect("the separator row");
    assert!(
        banner_row.starts_with("───"),
        "the separator starts at column 0, never riding the echo's row: {banner_row:?}"
    );
    // The echoed line itself is flush-left too.
    let echo_row = screen
        .lines()
        .find(|line| line.contains("command not found"))
        .expect("the echo row");
    assert!(
        echo_row.starts_with("sh:"),
        "the echo's line commits to column 0: {echo_row:?}"
    );
}

#[test]
fn a_failing_hook_crashes_the_walk_with_the_exit_named() {
    let mut instruction = instruction();
    instruction.pre_spawn = vec![make_hook(
        "/bin/sh",
        &["-c", "echo on stdout; echo on stderr >&2; exit 7"],
    )];
    let meta = bare_meta();
    meta.state.send_replace(State::Rising);
    let plan = plan_with(&[], None);
    let err = run_pre_spawn(
        &ProcessName::new("hooked"),
        &meta,
        &instruction,
        &plan,
        1,
        &daemon(&[]),
    )
    .expect_err("exit 7 crashes the walk");
    match err {
        SpawnError::PreSpawn { detail, .. } => {
            assert_eq!(detail, "exit 7", "the exit code is named: {detail}");
        }
        other => panic!("a non-zero exit is a PreSpawn failure: {other:?}"),
    }
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("pre-spawn #1 failed (exit 7)"),
        "the failure separator names the exit: {screen}"
    );
    assert!(
        screen.contains("on stdout") && screen.contains("on stderr"),
        "a failed hook's channels echo either way: {screen}"
    );
}

#[test]
fn no_hooks_is_zero_work_and_no_separators() {
    let instruction = instruction();
    let meta = bare_meta();
    meta.state.send_replace(State::Rising);
    let plan = plan_with(&[], None);
    let (deltas, piped) = run_pre_spawn(
        &ProcessName::new("hooked"),
        &meta,
        &instruction,
        &plan,
        1,
        &daemon(&[]),
    )
    .expect("zero hooks, zero walk");
    assert!(deltas.is_empty());
    assert!(piped.is_none(), "no hooks, nothing to carry");
    assert!(
        !meta.screen.lock().screen().contents().contains("pre-spawn"),
        "no separators without hooks"
    );
}

// ---- the stdin chain ----

/// THE CHAIN: hook 1 echoes a token and pipes (`stdout_piped_to:
/// stdin`), hook 2 `cat`s its stdin into its stdout — the token
/// arrives between hook 2's separators. The pipe fed from its own
/// thread, EOF at the bytes' end.
#[test]
fn a_piping_hook_feeds_the_next_hook_s_stdin() {
    let mut instruction = instruction();
    instruction.pre_spawn = vec![
        {
            // The token is ASSEMBLED at runtime — the start separator
            // echoes the argv, and the needle must be able to prove
            // the token traveled through the pipe.
            let mut h = make_hook("/bin/sh", &["-c", "echo NECRO10_VIA_''STDIN"]);
            h.stdout_piped_to = StdoutPipe::Stdin;
            h
        },
        make_hook("/bin/cat", &[]),
    ];
    let meta = bare_meta();
    meta.state.send_replace(State::Rising);
    let plan = plan_with(&[], None);
    let (deltas, piped) = run_pre_spawn(
        &ProcessName::new("hooked"),
        &meta,
        &instruction,
        &plan,
        1,
        &daemon(&[]),
    )
    .expect("the chain completes");
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("NECRO10_VIA_STDIN"),
        "the token rode hook 1's stdout into hook 2's stdin and out: {screen}"
    );
    assert!(
        screen.contains("pre-spawn #1 ok (exit 0, piped to stdin)"),
        "the ok separator names the pipe: {screen}"
    );
    assert!(
        deltas.is_empty() && piped.is_none(),
        "the chain ends at a screen-voice hook: nothing carried"
    );
}

/// THE CONSUMED VOICE: a piping hook's stdout is the NEXT process's
/// stdin — never echoed (the ok separator's tail says so); stderr
/// keeps its debugging echo.
#[test]
fn a_piping_hook_s_stdout_is_consumed_not_echoed() {
    let mut instruction = instruction();
    let mut piping = make_hook(
        "/bin/sh",
        // The token is ASSEMBLED at runtime (shell concatenation) —
        // the start separator echoes the EXPANDED argv, and the
        // needle must be able to prove the stdout stayed silent.
        &["-c", "echo NECRO10_SEC''RET; echo a-debug-line >&2"],
    );
    piping.stdout_piped_to = StdoutPipe::Stdin;
    instruction.pre_spawn = vec![piping];
    let meta = bare_meta();
    meta.state.send_replace(State::Rising);
    let plan = plan_with(&[], None);
    let (_, piped) = run_pre_spawn(
        &ProcessName::new("hooked"),
        &meta,
        &instruction,
        &plan,
        1,
        &daemon(&[]),
    )
    .expect("the walk completes");
    let screen = meta.screen.lock().screen().contents();
    assert!(
        !screen.contains("NECRO10_SECRET"),
        "the piped stdout never echoes: {screen}"
    );
    assert!(
        screen.contains("a-debug-line"),
        "stderr stays the debugging channel: {screen}"
    );
    assert!(
        screen.contains("pre-spawn #1 ok (exit 0, piped to stdin)"),
        "the tail says where the stdout went: {screen}"
    );
    assert_eq!(
        piped.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
        Some(String::from("NECRO10_SECRET\n")),
        "the last hook's stdout comes back for the main command"
    );
}
