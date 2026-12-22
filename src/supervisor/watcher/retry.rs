use std::sync::Arc;

use crate::entity::AttemptPump;
use crate::entity::DeferredWait;
use crate::entity::DegradedReason;
use crate::entity::DependencyEdge;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::supervisor::grimoire::Acquired;
use crate::supervisor::grimoire::Grimoire;
use crate::supervisor::grimoire::register_edge;
use crate::supervisor::hooks::Watch;
use crate::supervisor::hooks::run_on_restart;
use crate::supervisor::spawn::RaiseReason;

use super::ChildGuard;
use super::InFlight;
use super::Teardown;
use super::kill::teardown_with_grace;
use super::walk::GateVerdict;
use super::walk::dispatch_walk_raise;
use super::walk::wait_walk_handle;
use super::walk::walk_gate;

/// THE RETRY CASCADE, one node: the process stands `retrying-deps`
/// (its dependent — or the restart verb — flipped it), the deps-failed
/// hold kept its selection and its deps, and this node's watchdog
/// completes the arc:
///
/// 1. THE FLIP: only UNSATISFIED direct deps — `Crashed`/`DepsFailed`
///    — join the cascade (`retrying-deps`, the atomic send_if_modified:
///    a rival walk that claimed first simply doesn't flip). Healthy
///    deps are left untouched — they already open the gate; flipping
///    one would kill a working process. THIS is the mark's own dep
///    policy — the leg that keeps the retry its own walk (the restart
///    and the raise never flip a dep).
/// 2. THE DEPS SECURE: what nothing holds any more is REACQUIRED —
///    a `banished` dep (the old shape's prune raced this hold into
///    existence) or a never-raised idle one is constructed and raised
///    fresh. THE BANISHED-DEP LAW: a `banished` dep never counts as
///    `deps-failed` — the parent initializing it restarts it, and the
///    hold is never stuck refusing on a dep it can re-raise.
/// 3. THE GATE: the shared walk gate accepts degraded deps too.
///    A dep in a terminal state refuses NOW (the burn wave —
///    childless nodes return to `deps-failed`, but a live re-kick
///    returns to dependency degradation); the window is
///    bounded by [`GATE_TIMEOUT`]. The node's own mark is re-checked
///    every beat: a kill in flight (the unpin's `dying` claim) aborts
///    the retry before any raise — the queued kill owns the flow.
/// 4. THE RAISE: the shared handle wait, then the shared dispatch —
///    the fresh body re-derives from the selection (the synced view
///    may have moved under the hold — a retry speaks new), the
///    deps-retry voice, the standard machinery. A raise failure lands
///    `crashed` — the preset kept, awaiting manual restart.
///
/// THE ALWAYS-LANDS WORD: the hold is the retry's fallback, seated
/// before anything else — an unwind or a task-drop mid-gate replays it
/// through the guard; the happy path DISCHARGES it before the dispatch
/// (from there the raise owns the mark — `raise_attempt`'s guarded
/// `RetryingDeps → Rising` — and the replay must never fight it).
pub(super) async fn drive_retry(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    grimoire: &Arc<Grimoire>,
    raise_in_flight: &mut Option<tokio::task::JoinHandle<()>>,
    birth_preset: &mut Option<crate::entity::PresetName>,
    child: &mut ChildGuard,
    pump: &mut Option<AttemptPump>,
) {
    let word: Arc<std::sync::Mutex<Option<State>>> =
        Arc::new(std::sync::Mutex::new(Some(State::DepsFailed)));
    let landing_meta = Arc::clone(meta);
    let landing_word = Arc::clone(&word);
    let landing_guard = std::mem::DropGuard::new((), move |_| {
        if let Some(w) = landing_word
            .lock()
            .map(|mut slot| slot.take())
            .ok()
            .flatten()
        {
            InFlight::Retry.land(&landing_meta, w);
        }
    });
    // THE STREAM'S SLOT, consumed first: a streamed walk installed an
    // emitter here before flipping this hold — the batch's install and
    // the single retry verb's streamed face both speak — and the
    // command is spent whether the cascade lands or aborts, so the
    // take is unconditional. `None` for every unstreamed command (the
    // plain face's reply is the flip; the cascade's own dep flips
    // install nothing — the failed deps' raises merge into the
    // target's dep stage).
    let progress = grimoire.take_progress(name);
    let plan = grimoire.take_restart(name);
    // The hold's selection is the retry's truth — a deps-failed node
    // always carries one (the pin populated it; the swap announced it).
    // The raise half of the tempo: the body re-derives from the view.
    let birth = match meta.selection.borrow().clone() {
        Some(birth) => birth,
        None => {
            tracing::warn!(%name, "a retry mark without a selection — reverting to the hold");
            abort_retry(meta);
            return;
        }
    };
    let fresh = meta.fresh_instruction(&birth);
    if let Err(reason) = run_on_restart(meta, &fresh, Watch::Retry).await {
        if InFlight::Retry.holds(&meta.state.borrow())
            && let Some(emitter) = &progress
        {
            emitter.refuse_restart(name, reason);
        }
        if let Some(plan) = &plan {
            *word.lock().expect("the landing word's lock") = Some(plan.prior.clone());
        }
        return;
    }
    if !InFlight::Retry.holds(&meta.state.borrow()) {
        return;
    }

    // 1. THE FLIP — unsatisfied direct deps only. send_if_modified,
    //    never send_modify: a dep already claimed by a rival rite (its
    //    `Summoning`/`Rising` matching nothing) must not bump the
    //    dep's state version — the notify IS a transition to every
    //    receiver, and the fresh attempt's verdict evaluator retires
    //    on any transition (THE GHOST-NOTIFY WEDGE: the skipped flip
    //    stood down the rite's just-armed watch and the dep sat
    //    `rising` forever, its dependent's gate with it).
    for dep in &fresh.depends_on {
        if let Some(dep_meta) = grimoire.metadata(dep) {
            // If retrying a crashed/held deferred dep, claim our
            // deferred permit strictly BEFORE flipping it to
            // `RetryingDeps` so it waits for THIS retry to settle.
            let prior = dep_meta.state.borrow().clone();
            if !matches!(prior, State::Crashed(_) | State::DepsFailed) {
                continue;
            }
            let permit = if dep_meta.is_deferred() {
                let gate = dep_meta.deferred_gate();
                if meta.holds_deferred(dep, &gate) {
                    None
                } else {
                    gate.claim().await
                }
            } else {
                None
            };
            let flipped = grimoire.claim_retry(dep, &dep_meta, &prior, None);
            if flipped && let Some(permit) = permit {
                meta.hold_deferred(dep.clone(), permit);
            }
        }
    }

    // 2. THE DEPS SECURE — the hold's closure re-proved BEFORE the
    //    gate. The flip above commands the HELD corpses (their cascades
    //    run in their own watchdogs); this leg picks up what nothing
    //    holds any more: a BANISHED dep (the old shape's prune raced
    //    this hold into existence) or a never-raised idle one is
    //    REACQUIRED — constructed and raised fresh, the parent
    //    initializing it, never inheriting the old shape's refusal.
    //    THE BANISHED-DEP LAW: a `banished` dep never counts as
    //    `deps-failed`. The wired set IS the keep-alive (the held
    //    corpses' Arcs re-grade through the same acquire) — and the
    //    INSTALL IS UNCONDITIONAL: an empty closure swaps the vec to
    //    empty too, so no stale Arc can husk past its own banish.
    let cyclic_set = meta.cyclic();
    let wired: Vec<DependencyEdge> = if fresh.depends_on.is_empty() {
        Vec::new()
    } else {
        let mut kicks = tokio::task::JoinSet::new();
        for dep in &fresh.depends_on {
            let grimoire = Arc::clone(grimoire);
            let caller = name.clone();
            let dep = dep.clone();
            kicks.spawn(async move {
                let acquired = grimoire.acquire(&caller, &dep).await;
                (dep, acquired)
            });
        }
        let mut landed: Vec<(ProcessName, Acquired)> = Vec::new();
        while let Some(joined) = kicks.join_next().await {
            let (dep, acquired) = joined.expect("the acquisition task never panics");
            if acquired.is_none() {
                tracing::debug!(
                    name = %name.as_str(),
                    dep = %dep.as_str(),
                    "nothing to kick — the gate judges or waits it out"
                );
            }
            if let Some(acquired) = acquired {
                landed.push((dep, acquired));
            }
        }
        fresh
            .depends_on
            .iter()
            .filter_map(|dep| {
                landed
                    .iter()
                    .find(|(landed_name, _)| landed_name == dep)
                    .map(|(_, acquired)| {
                        register_edge(
                            Arc::clone(&acquired.handle),
                            acquired.constructed,
                            cyclic_set.contains(dep),
                        )
                    })
            })
            .collect()
    };
    *meta.deps.lock() = wired;
    grimoire.restore_ownership();

    // 2.5. THE DEFERRED GATE — wait until every active dependee resolves
    //      before retrying this deferred process's own gate and raise.
    if fresh.deferred
        && matches!(
            meta.wait_deferred(|state| InFlight::Retry.holds(state))
                .await,
            DeferredWait::Preempted
        )
    {
        return;
    }

    // 3. THE GATE — the shared walk gate (this task sleeps, never
    //    blocks a worker). THE SEAM: the gate wait is the streamed
    //    cascade's `waiting-healthy-deps` — the failed deps' own
    //    raises (each flipped dep's watchdog running its own cascade,
    //    emitter-less) merge beneath it.
    if let Some(emitter) = &progress {
        emitter.waiting_healthy_deps();
    }
    match walk_gate(grimoire, name, meta, &fresh.depends_on, InFlight::Retry).await {
        GateVerdict::Opened => {}
        GateVerdict::Preempted => return,
        GateVerdict::Refused(_) => {
            // Only a dependency-degraded re-kick can bring a live child.
            // try_wait caches an exit for the next death poll; leave its
            // child and pump together and let that poll speak alone.
            let live = child.as_mut().is_some_and(|slot| {
                slot.try_wait()
                    .expect("try_wait on our own child")
                    .is_none()
            });
            let landing = if live {
                State::Degraded(DegradedReason::Dependency)
            } else {
                State::DepsFailed
            };
            if !InFlight::Retry.land(meta, landing.clone()) {
                return;
            }
            *word.lock().expect("the landing word's lock") = None;
            tracing::info!(%name, ?landing, "the retry's gate refused");
            drop(meta.release_deferred_holds());
            if child.is_some() && !live {
                return;
            }
            if !live && pump.is_some() {
                super::death::gate_death(name, meta, pump.take());
            } else {
                super::walk::refusal_notice(meta, RaiseReason::DepsRetry, &landing);
            }
            return;
        }
    }

    // 4. THE RAISE — the shared handle wait (a hold's handle already
    //    exists; the wait only bounds the preempt window) and the
    //    shared dispatch. The outcome is the state vocabulary: the
    //    raise landed `Alive`, or a corpse (`crashed`, the preset
    //    kept, awaiting manual restart) — the dependents' gates read
    //    it either way; the Err's detail rides the log inside
    //    `raise_attempt`.
    let Some(handle) = wait_walk_handle(grimoire, name, meta, InFlight::Retry).await else {
        tracing::warn!(%name, "the retry's handle is gone — back to the hold");
        abort_retry(meta);
        return;
    };
    if let Some(probe) = handle.probe.lock().take() {
        probe.abort();
    }
    // A dependency-degraded attempt can still have its old child.
    // Stop it after the dependency gate and before the new birth.
    if child.is_some() || pump.is_some() {
        teardown_with_grace(
            meta,
            child,
            pump,
            Teardown::Signals,
            Some(birth.stop_timeout),
        )
        .await;
    }
    if !InFlight::Retry.holds(&meta.state.borrow()) {
        return;
    }
    meta.announce_selection(&fresh);
    // THE HANDOFF DISCHARGE: from here the raise owns the mark
    // (`raise_attempt`'s guarded `RetryingDeps → Rising` on the
    // blocking thread) — the replay must never fight it. Only
    // unfallible closure setup remains below.
    *word.lock().expect("the landing word's lock") = None;
    drop(landing_guard);
    dispatch_walk_raise(
        handle,
        Arc::clone(meta),
        fresh,
        RaiseReason::DepsRetry,
        progress,
        raise_in_flight,
        birth_preset,
    );
}

/// Missing selection or handle: the command mark reverts to the hold —
/// atomically, never overwriting a rival's `Dying`/`Banished` claim
/// (a kill in flight owns the state; the queued kill owns the flow).
/// send_if_modified: a lost revert bumps nothing (the ghost-notify
/// wedge — see [`claim_spawn`]).
pub(super) fn abort_retry(meta: &ProcessMetadata) {
    InFlight::Retry.land(meta, State::DepsFailed);
}
