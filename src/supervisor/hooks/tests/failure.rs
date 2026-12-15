use super::*;

// ---- the failure-mode consult (the postmortem face) ----
// A hook's mode is consulted at THAT HOOK'S OWN failure: `ignored`
// keeps today's law byte-for-byte, `abort` lands the failure banner
// (failures stay self-debugging) then speaks ONE `postmortem
// aborted (#N)` separator — the remaining hooks never speak. An ok
// exit never consults; a build failure (the hook never ran) never
// consults; a timeout consults.

fn mode_hook(script: &str, mode: HookFailureMode) -> HookScript {
    HookScript {
        cmd: "/bin/sh".to_string(),
        args: vec![String::from("-c"), script.to_string()],
        failure_mode: mode,
        ..HookScript::default()
    }
}

#[test]
fn an_abort_mode_failure_stops_the_walk_after_one_separator() {
    let meta = selected_meta(vec![
        mode_hook("echo doomed; exit 7", HookFailureMode::Abort),
        echo_hook("echo survivor"),
    ]);
    run_postmortem(
        &ProcessName::new("hooked"),
        &meta,
        1,
        DeathReason::Unpin,
        &BTreeMap::new(),
        None,
    );
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("postmortem #1 failed (exit 7)"),
        "the failure banner lands before the consult: {screen}"
    );
    assert!(
        screen.contains("doomed"),
        "a failed hook's channels echo either way — failures stay \
         self-debugging: {screen}"
    );
    assert_eq!(
        screen.matches("postmortem aborted (#1)").count(),
        1,
        "ONE walk-abort separator speaks: {screen}"
    );
    assert!(
        !screen.contains("postmortem #2:"),
        "the remaining hook never speaks — its separator never \
         appears: {screen}"
    );
    assert!(!screen.contains("survivor"), "hook #2 never ran: {screen}");
}

#[test]
fn a_mixed_list_continues_past_an_ignored_failure() {
    // THE MIXING LAW, by name: #1 is abort-mode but SUCCEEDS (an ok
    // exit never consults), #2 is ignored-mode and FAILS (today's
    // law — the walk goes on), #3 runs. Each failure consults only
    // the FAILED hook's mode.
    let meta = selected_meta(vec![
        mode_hook("echo fine", HookFailureMode::Abort),
        mode_hook("echo broken >&2; exit 3", HookFailureMode::Ignored),
        echo_hook("echo tail"),
    ]);
    run_postmortem(
        &ProcessName::new("hooked"),
        &meta,
        1,
        DeathReason::Unpin,
        &BTreeMap::new(),
        None,
    );
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("postmortem #1 ok"),
        "an ok exit never consults its abort mode: {screen}"
    );
    assert!(
        screen.contains("postmortem #2 failed (exit 3)"),
        "the ignored failure speaks its banner: {screen}"
    );
    assert!(
        !screen.contains("aborted"),
        "an ignored failure never aborts: {screen}"
    );
    assert!(
        screen.contains("postmortem #3:") && screen.contains("tail"),
        "the walk continued past the ignored failure to hook #3: \
         {screen}"
    );
}

#[test]
fn a_build_failure_never_consults_even_in_abort_mode() {
    // The hook never RAN: the build's expansion failure is the
    // warned skip, and the walk continues past it even though the
    // hook's own mode is abort.
    let hook = mode_hook("echo $NECRO93_NO_SUCH_VAR", HookFailureMode::Abort);
    let meta = selected_meta(vec![hook, echo_hook("echo after")]);
    run_postmortem(
        &ProcessName::new("hooked"),
        &meta,
        1,
        DeathReason::Unpin,
        &BTreeMap::new(),
        None,
    );
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("postmortem #1 failed (")
            && screen.contains("NECRO93_NO_SUCH_VAR is not set"),
        "the build failure names its variable: {screen}"
    );
    assert!(
        !screen.contains("aborted"),
        "a build failure never consults the mode: {screen}"
    );
    assert!(
        screen.contains("postmortem #2:") && screen.contains("after"),
        "warn-and-skip stands — the walk went on: {screen}"
    );
}

#[test]
fn an_abort_mode_timeout_aborts_the_walk() {
    // The timeout is a consulting ending: the group-kill's failure
    // banner lands, then the abort separator — hook #2 never speaks.
    let mut hook = mode_hook("sleep 30", HookFailureMode::Abort);
    hook.timeout = Some(Duration::from_millis(300));
    let meta = selected_meta(vec![hook, echo_hook("echo survivor")]);
    run_postmortem(
        &ProcessName::new("hooked"),
        &meta,
        1,
        DeathReason::Unpin,
        &BTreeMap::new(),
        None,
    );
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("postmortem #1 failed (timeout after 300ms)"),
        "the timeout's failure banner lands: {screen}"
    );
    assert!(
        screen.contains("postmortem aborted (#1)"),
        "the timeout consults the mode: {screen}"
    );
    assert!(
        !screen.contains("postmortem #2:"),
        "the remaining hook never speaks: {screen}"
    );
}

#[test]
fn the_aborted_postmortem_leaves_the_cleanup_frame_on_the_glass() {
    // THE PTY WALK, the per-walk isolation at the glass: hook #1
    // streams its speech live (the needle is runtime-assembled) and
    // abort-fails; hook #2's separator never appears; and the
    // post-cleanup walk — the ending BEHIND the aborted walk — still
    // lands its frame whole.
    let mut instruction = instruction();
    instruction.postmortem = vec![
        mode_hook("echo NECRO93_ST''REAMED; exit 5", HookFailureMode::Abort),
        echo_hook("echo survivor"),
    ];
    instruction.post_cleanup = vec![LifecycleHook {
        cmd: "/bin/sh".to_string(),
        args: vec![String::from("-c"), String::from("echo swept")],
        ..Default::default()
    }];
    let meta = bare_meta();
    meta.selection.send_replace(Some(instruction));
    run_postmortem(
        &ProcessName::new("hooked"),
        &meta,
        1,
        DeathReason::Unpin,
        &BTreeMap::new(),
        None,
    );
    run_post_cleanup(
        &ProcessName::new("hooked"),
        &meta,
        1,
        &BTreeMap::new(),
        None,
    );
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("NECRO93_STREAMED"),
        "the failed hook's stream landed live — 91's streaming \
         untouched: {screen}"
    );
    assert!(
        screen.contains("postmortem aborted (#1)"),
        "the abort separator speaks: {screen}"
    );
    assert!(
        !screen.contains("postmortem #2:"),
        "hook #2's separator never appears: {screen}"
    );
    assert!(
        screen.contains("post-cleanup #1:") && screen.contains("post-cleanup #1 ok"),
        "the ending behind the aborted walk lands whole: {screen}"
    );
}
