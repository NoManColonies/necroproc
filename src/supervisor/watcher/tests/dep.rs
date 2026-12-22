//! The dependency watch's pins: the flip-down on the trigger set, the
//! structural one-hop stop, the idempotence, the all-deps recovery,
//! the health-fact-aware landing, and the apply re-derivation (an
//! added dead edge consults immediately; a dropped edge releases and
//! unblocks the flip-back).

use super::*;

const DEP: &str = "dependee";
const OTHER: &str = "other-dep";

/// The parent's instruction with a named closure — the selection's
/// shape the dep watch derives from. The body is LONG-RUNNING (a
/// shell reading its pty): the birth raise lands `alive` and stays.
fn parent_instruction(deps: &[&str]) -> ProcessInstruction {
    let mut body = instruction("/bin/sh");
    body.process = ProcessName::new(NAME);
    body.depends_on = deps.iter().map(|&dep| ProcessName::new(dep)).collect();
    body
}

/// A dep registered in the catalog under `name`, its state watch
/// forced to `state` — the catalog lookup is the companion's only
/// route to a dep's verdict. The body is long-running: the parent's
/// birth acquisition constructs the dep's own handle and its
/// watchdog raises it (a LIVE dep, not a corpse the gate refuses).
fn seat_dep(grimoire: &Grimoire, name: &str, state: State) -> Arc<ProcessMetadata> {
    let mut presets = HashMap::new();
    presets.insert(PresetName::new("default"), instruction("/bin/sh"));
    let meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new(NAME),
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    meta.state.send_replace(state);
    grimoire
        .metadata
        .write()
        .insert(ProcessName::new(name), Arc::clone(&meta));
    meta
}

/// The parent seated and settled: the selection (the closure named)
/// sits before the watchdog — the birth derivation opens every
/// edge — and the birth raise runs the real arc: the dep constructs
/// and rises, the gate opens, the parent lands `alive`.
async fn live_parent(
    grimoire: &Arc<Grimoire>,
    meta: &Arc<ProcessMetadata>,
    deps: &[&str],
) -> (Arc<ProcessHandle>, UnboundedSender<WatchEvent>) {
    meta.selection.send_replace(Some(parent_instruction(deps)));
    // THE KEEP-ALIVE RIDES HOME: the handle's Arc IS the parent's
    // life support — dropped, the `dying` mark fires and every
    // dependency verdict would find a corpse.
    let (keep, tx) = watcher(grimoire, meta).await;
    wait_for_async(|| *meta.state.borrow() == State::Alive).await;
    (keep, tx)
}

#[tokio::test]
async fn a_dead_dep_marks_the_live_parent_degraded_dependency() {
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let dep = seat_dep(&grimoire, DEP, State::Alive);
    let (_keep, _tx) = live_parent(&grimoire, &meta, &[DEP]).await;

    // THE TRIGGER SET: the dep crashes — the parent's OWN watchdog
    // lands the mark. The parent is a LIVE node: no walk, no banner,
    // the mark is all that moves.
    dep.state
        .send_replace(State::Crashed(CrashReason::Exited(None)));
    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Degraded(crate::entity::DegradedReason::Dependency)
        )
    })
    .await;
}

#[tokio::test]
async fn the_hold_lands_the_mark_too() {
    // The deps-failed hold is in the trigger set (the swap abort's
    // kill is a dependency loss for every live dependent).
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let dep = seat_dep(&grimoire, DEP, State::Alive);
    let (_keep, _tx) = live_parent(&grimoire, &meta, &[DEP]).await;

    dep.state.send_replace(State::DepsFailed);
    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Degraded(crate::entity::DegradedReason::Dependency)
        )
    })
    .await;
}

#[tokio::test]
async fn a_degraded_dep_marks_nothing() {
    // THE STRUCTURAL ONE-HOP: a degradation is not a death — the
    // dependent never reacts to it (P2 stays alive because P1
    // degraded is not P1 dead).
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let dep = seat_dep(&grimoire, DEP, State::Alive);
    let (_keep, _tx) = live_parent(&grimoire, &meta, &[DEP]).await;

    dep.state
        .send_replace(State::Degraded(crate::entity::DegradedReason::Check));
    // A bounded beat: the forwarder → companion → watchdog path has
    // every chance to speak — and stays silent.
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(
        *meta.state.borrow(),
        State::Alive,
        "a degraded dep is no death: the parent holds"
    );
}

#[tokio::test]
async fn a_replay_of_the_mark_bumps_nothing() {
    // THE IDEMPOTENCE: a re-derivation while the mark sits (the
    // consult forwarding over an already-marked parent) is a
    // no-stroke — the ghost-notify law (a version bump would fan a
    // ghost State event into every subscriber).
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let dep = seat_dep(&grimoire, DEP, State::Alive);
    let (_keep, _tx) = live_parent(&grimoire, &meta, &[DEP]).await;

    dep.state
        .send_replace(State::Crashed(CrashReason::Exited(None)));
    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Degraded(crate::entity::DegradedReason::Dependency)
        )
    })
    .await;
    // The bump detector: a receiver caught up at the mark — any
    // further stroke flips it.
    let mut bump_rx = meta.state.subscribe();
    bump_rx.borrow_and_update();

    // The apply-shaped re-consult: the same closure, rewritten (a
    // fresh body, the same edges) — the consult fires the flip-down
    // candidate again and the guard refuses it silently.
    meta.selection
        .send_replace(Some(parent_instruction(&[DEP])));
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(
        !bump_rx.has_changed().expect("the sender lives"),
        "the replay bumped nothing"
    );
    assert_eq!(
        *meta.state.borrow(),
        State::Degraded(crate::entity::DegradedReason::Dependency),
        "the mark stands"
    );
}

#[tokio::test]
async fn the_recovery_waits_for_every_dep_and_flips_back() {
    // THE ALL-DEPS BAR: the flipping dep alone is not enough — every
    // direct dep of the active selection reads alive before the mark
    // moves. The landing: the child never died, the mark just
    // follows reality.
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let a = seat_dep(&grimoire, DEP, State::Alive);
    let b = seat_dep(&grimoire, OTHER, State::Alive);
    let (_keep, _tx) = live_parent(&grimoire, &meta, &[DEP, OTHER]).await;

    a.state
        .send_replace(State::Crashed(CrashReason::Exited(None)));
    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Degraded(crate::entity::DegradedReason::Dependency)
        )
    })
    .await;
    let mut bump_rx = meta.state.subscribe();
    bump_rx.borrow_and_update();

    // THE SECOND DEP DIES TOO: two corpses in the closure, the mark
    // already sitting (idempotent under the second trigger).
    b.state
        .send_replace(State::Crashed(CrashReason::Exited(None)));
    tokio::time::sleep(Duration::from_millis(100)).await;

    // ONE revives: the OTHER is still dead — the mark holds, no
    // stroke (the recovery scan reads ALL deps).
    a.state.send_replace(State::Alive);
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(
        !bump_rx.has_changed().expect("the sender lives"),
        "a half-alive closure recovers nothing"
    );

    // The second revives: every direct dep reads alive — the flip.
    b.state.send_replace(State::Alive);
    wait_for_async(|| *meta.state.borrow() == State::Alive).await;
}

#[tokio::test]
async fn a_revived_dep_cannot_clear_the_mark_while_a_sibling_is_degraded() {
    use crate::entity::DegradedReason;

    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let a = seat_dep(&grimoire, DEP, State::Alive);
    let b = seat_dep(&grimoire, OTHER, State::Alive);
    let (_keep, _tx) = live_parent(&grimoire, &meta, &[DEP, OTHER]).await;
    b.state.send_replace(State::Degraded(DegradedReason::Check));
    a.state
        .send_replace(State::Crashed(CrashReason::Exited(None)));
    let marked = State::Degraded(DegradedReason::Dependency);
    wait_for_async(|| *meta.state.borrow() == marked).await;
    a.state.send_replace(State::Alive);
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(*meta.state.borrow(), marked);
    b.state.send_replace(State::Alive);
    wait_for_async(|| *meta.state.borrow() == State::Alive).await;
}

#[tokio::test]
async fn the_recovery_lands_the_check_cause_while_the_probe_still_fails() {
    // THE HEALTH-FACT LANDING: a continuous check still failed at
    // recovery time lands `Degraded(Check)` — no flicker (the probe
    // would only re-mark within one interval). The health fact and
    // the cause agree by construction on both sides of the flip.
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let dep = seat_dep(&grimoire, DEP, State::Alive);
    let (_keep, _tx) = live_parent(&grimoire, &meta, &[DEP]).await;
    meta.health.send_replace(crate::entity::Health::Failed);

    dep.state
        .send_replace(State::Crashed(CrashReason::Exited(None)));
    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Degraded(crate::entity::DegradedReason::Dependency)
        )
    })
    .await;

    dep.state.send_replace(State::Alive);
    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Degraded(crate::entity::DegradedReason::Check)
        )
    })
    .await;
    assert_eq!(
        *meta.health.borrow(),
        crate::entity::Health::Failed,
        "the failing check's fact still speaks"
    );
}

#[tokio::test]
async fn a_dropped_edge_unblocks_the_flip_back() {
    // THE APPLY LAW, the release half: the dead dep is UNCONFIGURED
    // from the closure — the recovery scan reads the CURRENT set, so
    // the removed dep stops blocking and the mark clears (vacuous
    // all-alive). No forwarder survives the dropped edge to speak
    // its stale verdict.
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let dep = seat_dep(&grimoire, DEP, State::Alive);
    let (_keep, _tx) = live_parent(&grimoire, &meta, &[DEP]).await;

    dep.state
        .send_replace(State::Crashed(CrashReason::Exited(None)));
    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Degraded(crate::entity::DegradedReason::Dependency)
        )
    })
    .await;

    meta.selection.send_replace(Some(parent_instruction(&[])));
    wait_for_async(|| *meta.state.borrow() == State::Alive).await;
}

#[tokio::test]
async fn an_added_dead_edge_consults_immediately() {
    // THE APPLY LAW, the consult half: a newly-attached dep that is
    // ALREADY dead flips the parent immediately — the landing law's
    // twin. No raise, no gate: the edge opens and the verdict rides
    // home in the same stroke.
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let dep = seat_dep(&grimoire, DEP, State::Alive);
    let (_keep, _tx) = live_parent(&grimoire, &meta, &[]).await;

    dep.state
        .send_replace(State::Crashed(CrashReason::Exited(None)));
    // The dead dep sits unwatched — the parent stays alive (no edge,
    // no watch).
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(*meta.state.borrow(), State::Alive);

    // THE EDGE ARRIVES: the selection names the dead dep — the flip.
    meta.selection
        .send_replace(Some(parent_instruction(&[DEP])));
    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Degraded(crate::entity::DegradedReason::Dependency)
        )
    })
    .await;
}

#[tokio::test]
async fn an_edge_removed_mid_flight_ignores_its_stale_event() {
    // THE STALE-EDGE GUARD: every dep event re-checks membership in
    // the current selection before flipping — the dropped edge's
    // last event (its crash landing after the apply) marks nothing.
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let dep = seat_dep(&grimoire, DEP, State::Alive);
    let (_keep, _tx) = live_parent(&grimoire, &meta, &[DEP]).await;

    // The edge drops; the crash lands just after — the stale event
    // must find no membership and stay silent.
    meta.selection.send_replace(Some(parent_instruction(&[])));
    tokio::time::sleep(Duration::from_millis(100)).await;
    dep.state
        .send_replace(State::Crashed(CrashReason::Exited(None)));
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(
        *meta.state.borrow(),
        State::Alive,
        "a removed edge's verdict is nobody's"
    );
}
