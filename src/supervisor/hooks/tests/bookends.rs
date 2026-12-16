use super::*;

// ---- the book-end walks' laws ----
// `before_init` is the birth gate: mid-raise (the `Rising` abort
// watches it), plain scripts only (no deltas, no feed), the context
// vars WITHOUT a death reason, a failure the birth's Err shape.
// `post_cleanup` is the ending's walk: detached, the selection's
// layers read before the banish clears them, every failure
// warn-and-continue — the banish completes regardless. The swap's
// retiring entry reads the SEAT-carried old body instead — by then
// the selection already names the fresh one.

use crate::entity::HookFailureMode;
use crate::entity::LifecycleHook;

fn bookend(script: &str) -> LifecycleHook {
    LifecycleHook {
        cmd: "/bin/sh".to_string(),
        args: vec![String::from("-c"), script.to_string()],
        ..Default::default()
    }
}

fn gate_instruction(hooks: Vec<LifecycleHook>) -> ProcessInstruction {
    let mut instruction = instruction();
    instruction.before_init = hooks;
    instruction
}

fn gate_state() -> Arc<ProcessMetadata> {
    // The attempt's own claim: the gate's abort watch holds `Rising`,
    // exactly as the summon path writes it before the raise.
    let meta = bare_meta();
    meta.state.send_replace(State::Rising);
    meta
}

#[test]
fn the_birth_gate_speaks_its_context_and_its_settle() {
    // The env law: the pre-spawn agg (the plan's layer rides) plus
    // NECROPROC_PROCESS + NECROPROC_ATTEMPT — and NO death reason: a
    // birth is not a death, the var stays unset.
    let meta = gate_state();
    let instruction = gate_instruction(vec![bookend(
        "echo born=$NECROPROC_PROCESS/$NECROPROC_ATTEMPT; echo layer=$GATE_LAYER; echo death=${NECROPROC_DEATH_REASON:-none}",
    )]);
    run_before_init(
        &ProcessName::new("hooked"),
        &meta,
        &instruction,
        &plan_with(&[("GATE_LAYER", "yes")], None),
        7,
        &daemon(&[]),
        None,
    )
    .expect("the gate passes");
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("before-init #1: /bin/sh -c echo born="),
        "the start separator speaks the expanded argv: {screen}"
    );
    assert!(
        screen.contains("born=hooked/7"),
        "the context vars ride the gate's env: {screen}"
    );
    assert!(
        screen.contains("layer=yes"),
        "the plan's layer joins the agg: {screen}"
    );
    assert!(
        screen.contains("death=none"),
        "a birth carries no death reason: {screen}"
    );
    assert!(
        screen.contains("before-init #1 ok (exit 0)"),
        "the settle speaks the walk's label: {screen}"
    );
}

#[test]
fn a_failing_gate_hook_is_the_birth_crash_shape() {
    let meta = gate_state();
    let instruction = gate_instruction(vec![bookend("echo doomed; exit 7")]);
    let err = run_before_init(
        &ProcessName::new("hooked"),
        &meta,
        &instruction,
        &plan_with(&[], None),
        1,
        &daemon(&[]),
        None,
    )
    .expect_err("the gate refuses the birth");
    match err {
        SpawnError::BeforeInit { index, detail, .. } => {
            assert_eq!(index, 1);
            assert!(detail.contains("exit 7"), "{detail}");
        }
        other => panic!("the hooks' own reason family, not {other:?}"),
    }
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("before-init #1 failed (exit 7)"),
        "the failure speaks its separator: {screen}"
    );
    assert!(
        !screen.contains("before-init #1 ok"),
        "a failed gate never settles ok: {screen}"
    );
}

#[test]
fn a_gate_timeout_group_kills_and_crashes_the_birth() {
    let meta = gate_state();
    let instruction = gate_instruction(vec![LifecycleHook {
        cmd: "/bin/sh".to_string(),
        args: vec![String::from("-c"), String::from("sleep 30")],
        timeout: Some(Duration::from_millis(300)),
        ..Default::default()
    }]);
    let err = run_before_init(
        &ProcessName::new("hooked"),
        &meta,
        &instruction,
        &plan_with(&[], None),
        1,
        &daemon(&[]),
        None,
    )
    .expect_err("the deadline crashes the birth");
    match err {
        SpawnError::BeforeInit { detail, .. } => {
            assert!(detail.contains("timeout after 300ms"), "{detail}");
        }
        other => panic!("the deadline is the gate's failure, not {other:?}"),
    }
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("before-init #1 failed (timeout after 300ms)"),
        "the timeout speaks its separator: {screen}"
    );
}

#[test]
fn an_empty_gate_array_costs_zero_work() {
    let meta = gate_state();
    let instruction = gate_instruction(vec![]);
    run_before_init(
        &ProcessName::new("hooked"),
        &meta,
        &instruction,
        &plan_with(&[], None),
        1,
        &daemon(&[]),
        None,
    )
    .expect("no hooks, no work");
    let screen = meta.screen.lock().screen().contents();
    assert!(
        !screen.contains("before-init"),
        "an empty array speaks nothing: {screen:?}"
    );
}

#[test]
fn the_cleanup_walk_reads_the_selection_layers_and_warns_on_failure() {
    // The selection's own layer rides (the prep law: the ended
    // attempt's four layers, fresh-reloaded); a failing first hook
    // warns and the walk continues; the context vars carry NO death
    // reason — the cleanup follows every ending alike.
    let mut selected = instruction();
    selected.env.process_env.set("CLEANUP_LAYER", "yes");
    selected.post_cleanup = vec![
        bookend("echo doomed; exit 7"),
        bookend(
            "echo after=$NECROPROC_ATTEMPT layer=$CLEANUP_LAYER death=${NECROPROC_DEATH_REASON:-none}",
        ),
    ];
    let meta = bare_meta();
    meta.selection.send_replace(Some(selected));
    run_post_cleanup(&ProcessName::new("hooked"), &meta, 4, &daemon(&[]), None);
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("post-cleanup #1 failed (exit 7)"),
        "the failure speaks its separator: {screen}"
    );
    assert!(
        screen.contains("post-cleanup #2: /bin/sh -c echo after=") && screen.contains("after=4"),
        "the walk continued to hook #2, the ended attempt named: {screen}"
    );
    assert!(
        screen.contains("layer=yes"),
        "the selection's own layer rides the prep: {screen}"
    );
    assert!(
        screen.contains("death=none"),
        "a cleanup carries no death reason: {screen}"
    );
    assert!(
        screen.contains("post-cleanup #2 ok (exit 0)"),
        "the survivor settles ok: {screen}"
    );
}

#[test]
fn a_cleanup_prep_failure_warns_one_banner_and_skips() {
    // The selection's env file is unreadable: the prep fails — one
    // banner, zero hooks, and the CALLER's banish continues (this
    // function returns normally either way).
    let mut selected = instruction();
    selected.env.process_env_files = vec![crate::config::EnvFile::Path(std::path::PathBuf::from(
        "/definitely/not/a/place.env",
    ))];
    selected.post_cleanup = vec![bookend("echo never")];
    let meta = bare_meta();
    meta.selection.send_replace(Some(selected));
    run_post_cleanup(&ProcessName::new("hooked"), &meta, 1, &daemon(&[]), None);
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("post-cleanup failed ("),
        "the prep failure warns one banner: {screen}"
    );
    assert!(
        !screen.contains("post-cleanup #1:"),
        "a failed prep runs zero hooks: {screen:?}"
    );
}

#[test]
fn a_cleanup_without_a_selection_is_quiet() {
    // An unselected corpse-banish: nothing to read, nothing to run —
    // the banish completes in silence.
    let meta = bare_meta();
    run_post_cleanup(&ProcessName::new("hooked"), &meta, 1, &daemon(&[]), None);
    let screen = meta.screen.lock().screen().contents();
    assert!(
        !screen.contains("post-cleanup"),
        "no selection, no walk: {screen:?}"
    );
}

#[test]
fn the_retiring_cleanup_walks_the_retiring_bodys_layers_not_the_selections() {
    // THE SWAP ARC's first half: the seat carries the OLD body — by
    // the time the drive walks, the selection already names the FRESH
    // one (the announce spoke it at the walk's entry). The walk reads
    // the instruction it is GIVEN: the retiring body's own layer
    // feeds the env, the selection's never does.
    let meta = bare_meta();
    let mut fresh = instruction();
    fresh.env.process_env.set("RETIRING_LAYER", "new-body");
    meta.selection.send_replace(Some(fresh));
    let mut retiring = instruction();
    retiring.env.process_env.set("RETIRING_LAYER", "old-body");
    retiring.post_cleanup = vec![bookend("echo era=$RETIRING_LAYER")];
    run_retiring_cleanup(
        &ProcessName::new("hooked"),
        &meta,
        &retiring,
        3,
        &daemon(&[]),
        None,
    );
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("post-cleanup #1: /bin/sh -c echo era=") && screen.contains("era=old-body"),
        "the retiring body's layer feeds the walk, never the selection's: {screen}"
    );
    assert!(
        screen.contains("post-cleanup #1 ok (exit 0)"),
        "the retiring ending settles ok: {screen}"
    );
    assert!(
        !screen.contains("era=new-body"),
        "the fresh body's layer stays unread: {screen:?}"
    );
}

#[test]
fn the_retiring_cleanup_stays_quiet_on_zero_work() {
    // A retiring body without hooks: the swap's ending half is
    // silence — the fresh birth's gate speaks alone.
    let meta = bare_meta();
    let mut retiring = instruction();
    retiring.post_cleanup = Vec::new();
    run_retiring_cleanup(
        &ProcessName::new("hooked"),
        &meta,
        &retiring,
        1,
        &daemon(&[]),
        None,
    );
    let screen = meta.screen.lock().screen().contents();
    assert!(
        !screen.contains("post-cleanup"),
        "no hooks, no retiring speech: {screen:?}"
    );
}

// ---- the failure-mode consult (the post_cleanup face) ----
// The cleanup walk's `abort` stops ONLY the HOOK list: the walk
// returns after one `post-cleanup aborted (#N)` separator and the
// ending itself — the selection clear, the `Banished` write, the
// deps release — is the caller's own work, beyond any hook's reach.
// And per WALK: a postmortem abort stops the postmortem's list
// alone; the cleanup walk behind it runs whole.

fn mode_bookend(script: &str, mode: HookFailureMode) -> LifecycleHook {
    LifecycleHook {
        cmd: "/bin/sh".to_string(),
        args: vec![String::from("-c"), script.to_string()],
        failure_mode: mode,
        ..Default::default()
    }
}

fn cleanup_instruction(hooks: Vec<LifecycleHook>) -> ProcessInstruction {
    let mut instruction = instruction();
    instruction.post_cleanup = hooks;
    instruction
}

#[test]
fn an_abort_mode_cleanup_stops_the_hook_list_only() {
    let meta = bare_meta();
    meta.selection.send_replace(Some(cleanup_instruction(vec![
        mode_bookend("echo doomed; exit 7", HookFailureMode::Abort),
        bookend("echo survivor"),
    ])));
    run_post_cleanup(&ProcessName::new("hooked"), &meta, 1, &daemon(&[]), None);
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("post-cleanup #1 failed (exit 7)"),
        "the failure banner lands before the consult: {screen}"
    );
    assert_eq!(
        screen.matches("post-cleanup aborted (#1)").count(),
        1,
        "ONE walk-abort separator speaks: {screen}"
    );
    assert!(
        !screen.contains("post-cleanup #2:"),
        "the remaining hook never speaks: {screen}"
    );
}

#[test]
fn an_aborted_postmortem_leaves_the_cleanup_walk_whole() {
    // PER WALK: the postmortem's abort stops the postmortem's own
    // hook list; the post_cleanup walk behind it runs ALL its hooks —
    // the ending's unconditional law survives the abort.
    let mut instruction = instruction();
    instruction.postmortem = vec![
        HookScript {
            cmd: "/bin/sh".to_string(),
            args: vec![String::from("-c"), String::from("echo doomed; exit 7")],
            failure_mode: HookFailureMode::Abort,
            ..HookScript::default()
        },
        HookScript {
            cmd: "/bin/sh".to_string(),
            args: vec![String::from("-c"), String::from("echo second")],
            ..HookScript::default()
        },
    ];
    instruction.post_cleanup = vec![bookend("echo swept-one"), bookend("echo swept-two")];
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
    run_post_cleanup(&ProcessName::new("hooked"), &meta, 1, &daemon(&[]), None);
    let screen = meta.screen.lock().screen().contents();
    assert!(
        screen.contains("postmortem aborted (#1)"),
        "the postmortem abort spoke: {screen}"
    );
    assert!(
        !screen.contains("postmortem #2:"),
        "the postmortem's remaining hook never spoke: {screen}"
    );
    assert!(
        screen.contains("post-cleanup #1:")
            && screen.contains("post-cleanup #1 ok")
            && screen.contains("post-cleanup #2:")
            && screen.contains("post-cleanup #2 ok"),
        "the cleanup walk ran whole — both its hooks: {screen}"
    );
    assert!(
        !screen.contains("post-cleanup aborted"),
        "the cleanup itself never aborted: {screen}"
    );
}
