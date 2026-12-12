use super::*;

// ---- the book-end walks' laws ----
// `before_init` is the birth gate: mid-raise (the `Rising` abort
// watches it), plain scripts only (no deltas, no feed), the context
// vars WITHOUT a death reason, a failure the birth's Err shape.
// `post_cleanup` is the ending's walk: detached, the selection's
// layers read before the banish clears them, every failure
// warn-and-continue — the banish completes regardless.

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
    run_post_cleanup(&ProcessName::new("hooked"), &meta, 4, &daemon(&[]));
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
    // The selection's env_file is unreadable: the prep fails — one
    // banner, zero hooks, and the CALLER's banish continues (this
    // function returns normally either way).
    let mut selected = instruction();
    selected.env.process_env_file = Some(std::path::PathBuf::from("/definitely/not/a/place.env"));
    selected.post_cleanup = vec![bookend("echo never")];
    let meta = bare_meta();
    meta.selection.send_replace(Some(selected));
    run_post_cleanup(&ProcessName::new("hooked"), &meta, 1, &daemon(&[]));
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
    run_post_cleanup(&ProcessName::new("hooked"), &meta, 1, &daemon(&[]));
    let screen = meta.screen.lock().screen().contents();
    assert!(
        !screen.contains("post-cleanup"),
        "no selection, no walk: {screen:?}"
    );
}
