use std::sync::Arc;

use crate::entity::AttemptPump;
use crate::entity::DeferredWait;
use crate::entity::DependencyEdge;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::supervisor::grimoire::Acquired;
use crate::supervisor::grimoire::Grimoire;
use crate::supervisor::grimoire::register_edge;
use crate::supervisor::spawn::RaiseReason;

use super::ChildGuard;
use super::InFlight;
use super::walk::GateRefusal;
use super::walk::GateVerdict;
use super::walk::dispatch_walk_raise;
use super::walk::wait_walk_handle;
use super::walk::walk_gate;

/// THE RAISE — consumed on a `summoning` mark carrying the registry's
/// birth token: the birth law's first raise, or a respawn claim over a
/// banished node. The callsite already claimed the state AND constructed
/// the handle (the registry law's order — create, insert, THEN
/// subscribe); this drive is the work:
///
/// 1. THE BODY: the selection is the truth — a populated one (a pin's
///    plan, an apply's install) raises as-is; the birth mark derives the
///    default-pin body and announces it (the selection populate IS the
///    announce — the SSE fan carries the preset).
/// 2. THE GATE: every required dep ready, the node's own mark
///    re-checked each beat (a killer's `dying` claim preempts before any
///    raise). A refusal — terminal dep, timeout — lands the
///    initial-raise hold: the handle keeps its closure's deps wired
///    (the keep-alive), the state marks `deps-failed`, and the retry
///    cascade is the way out. Nothing reverts.
/// 3. THE RAISE: the handle is UPGRADED transiently (the claimer holds
///    it; this drive keeps nothing — the blind-watchdog law) and the
///    attempt dispatches off-thread (`spawn_blocking` — the pre-spawn
///    liturgy and the exec never block the worker); the `Adopt` rides
///    the command channel back into this task, the evaluator arms, the
///    verdict lands.
pub(super) async fn drive_raise(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    grimoire: &Arc<Grimoire>,
    _child: &mut ChildGuard,
    _pump: &mut Option<AttemptPump>,
    raise_in_flight: &mut Option<tokio::task::JoinHandle<()>>,
    birth_preset: &mut Option<crate::entity::PresetName>,
) {
    // THE STREAM'S SLOT, consumed first: a streamed walk installed an
    // emitter here before the mark it follows — the stages of THIS
    // raise speak into it.
    let progress = grimoire.take_progress(name);
    // Bound OUTSIDE the match: an edition-2024 match scrutinee's
    // temporaries (the watch's read guard among them) live until the
    // match ends, and the None arm writes this very watch — the guard
    // must be gone by then.
    let announced = meta.selection.borrow().clone();
    let instruction = match announced {
        Some(existing) => existing,
        None => {
            // The birth mark with no plan: the default-pin body, announced
            // by the selection populate (clients see what this node WILL
            // run before it runs).
            let derived = meta.default_pin();
            meta.announce_selection(&derived);
            derived
        }
    };

    acquire_edges(grimoire, meta, &instruction, progress.as_ref()).await;
    finish_raise(
        name,
        meta,
        grimoire,
        instruction,
        progress,
        raise_in_flight,
        birth_preset,
    )
    .await;
}

pub(super) async fn acquire_edges(
    grimoire: &Arc<Grimoire>,
    meta: &Arc<ProcessMetadata>,
    instruction: &crate::entity::ProcessInstruction,
    progress: Option<&crate::supervisor::progress::Emitter>,
) {
    let name = &instruction.process;
    // 0. THE ACQUISITION — the closure's edges, upgraded-or-constructed
    //    ALL AT ONCE (the JoinSet). The construction itself is one sync
    //    stroke per edge — seat, token, `idle`/`banished` → `summoning`
    //    flip, handle — so a claimed edge never shows `idle`; each
    //    construct seats the dep's OWN watchdog, whose drive recursively
    //    acquires ITS closure, and the forest rises breadth-parallel,
    //    ordered by the health gate below, never by a walk's topo steps.
    //    Reuse a live dep, retry a corpse or hold on its existing
    //    handle, and let the gate wait for any in-flight claim.
    //    THE KEEP-ALIVE WIRES AT ACQUISITION: every edge this attempt
    //    claims holds its Arc from the first beat (the catalog entry's
    //    vec, replaced wholesale in edge order) — a preempted root's
    //    banish cascades exactly what it claimed, nothing else, and no
    //    constructed dep ever floats unheld. THE INSTALL IS
    //    UNCONDITIONAL — an empty closure swaps the vec to empty too
    //    (a stale vec would keep a removed edge's husk alive past its
    //    banish; the registry invariant: every strong ref lives in
    //    exactly one of {the pins, a live deps vec}).
    let cyclic_set = meta.cyclic();
    let wired: Vec<DependencyEdge> = if instruction.depends_on.is_empty() {
        Vec::new()
    } else {
        let has_blocking_dep = instruction.depends_on.iter().any(|dep| {
            grimoire
                .metadata(dep)
                .is_none_or(|dep_meta| !dep_meta.is_deferred())
        });
        if has_blocking_dep && let Some(emitter) = &progress {
            emitter.waiting_healthy_deps();
        }
        let mut kicks = tokio::task::JoinSet::new();
        for dep in &instruction.depends_on {
            let grimoire = Arc::clone(grimoire);
            let caller = meta.clone();
            let dep = dep.clone();
            kicks.spawn(async move {
                let acquired = grimoire.acquire_from(Some(caller), &dep, true).await;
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
        instruction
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
}

async fn finish_raise(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    grimoire: &Arc<Grimoire>,
    instruction: crate::entity::ProcessInstruction,
    progress: Option<crate::supervisor::progress::Emitter>,
    raise_in_flight: &mut Option<tokio::task::JoinHandle<()>>,
    birth_preset: &mut Option<crate::entity::PresetName>,
) {
    // 0.5. THE DEFERRED GATE — if THIS preset is `deferred: true`, wait
    //      until every dependee currently raising it resolves (no 30s
    //      timeout; preempts on `Dying`). Step 0 already acquired this
    //      node's own deps (e.g. `D` in `A -> C(deferred) -> D`), so `D`
    //      starts immediately while `C` waits on both its dependees and
    //      its own non-deferred dep gate below.
    if instruction.deferred
        && matches!(
            meta.wait_deferred(|state| InFlight::Raise.holds(state))
                .await,
            DeferredWait::Preempted
        )
    {
        return;
    }

    let reason = if meta.attempts.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        RaiseReason::Spawn
    } else {
        RaiseReason::Respawn
    };
    // A refused birth announces the expected attempt without counting it.
    match walk_gate(
        grimoire,
        name,
        meta,
        &instruction.depends_on,
        InFlight::Raise,
    )
    .await
    {
        GateVerdict::Opened => {}
        GateVerdict::Preempted => return,
        GateVerdict::Refused(cause) => {
            let detail = match cause {
                GateRefusal::Unconfigured => "a dep is not configured",
                GateRefusal::Terminal => "a dep cannot become ready",
                GateRefusal::Timeout => "the deps gate timed out",
            };
            land_raise_hold(name, meta, grimoire, &instruction, detail, reason);
            return;
        }
    }

    // 2. THE HANDLE: constructed at the claim (the registry law) — this
    //    drive UPGRADES it transiently and keeps NOTHING; the claimer
    //    (the walking verb) is the holder. The claim→construct gap is
    //    microseconds; the wait is bounded nonetheless. THE KEEP-ALIVE
    //    ALREADY WIRED at acquisition — the gate's survivors hold their
    //    edges from the first beat; the watchdog drains the vec at
    //    banish, strictly after the teardown.
    let Some(handle) = wait_walk_handle(grimoire, name, meta, InFlight::Raise).await else {
        return;
    };

    // 3. THE RAISE — off-thread. THE PREEMPTION RACE: a kill claiming
    //    `dying` in the dispatch→exec window queues behind the raise —
    //    the Adopt would land on a watchdog that already banished (or
    //    never runs: the child would leak). The closure re-checks after
    //    the exec: a kill in flight claims the fresh child HERE (group
    //    SIGKILL; the master/pump die with the handle refs the banish
    //    released).
    dispatch_walk_raise(
        handle,
        Arc::clone(meta),
        instruction,
        reason,
        progress,
        raise_in_flight,
        birth_preset,
    );
}

/// THE RAISE'S REFUSAL LANDING — the initial-raise hold: the closure's
/// edges ALREADY WIRE at acquisition (the keep-alive — the failed dep
/// included), the state marks `deps-failed`, and the retry cascade is
/// the way out. Nothing reverts: the announced selection stands. A kill
/// racing the refusal (the state no longer `summoning`) is stood down —
/// the queued kill owns the flow.
fn land_raise_hold(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    grimoire: &Arc<Grimoire>,
    instruction: &crate::entity::ProcessInstruction,
    detail: &str,
    reason: RaiseReason,
) {
    if !InFlight::Raise.land(meta, State::DepsFailed) {
        tracing::debug!(%name, "the hold landing was preempted — the kill owns the flow");
        return;
    }
    // THE CLOSURE STANDS AS CLAIMED: the acquisition wired every edge
    // this attempt named; a name the catalog never held left nothing
    // behind (the warn names the gap for the walk's own log).
    for dep in &instruction.depends_on {
        if grimoire.metadata(dep).is_none() {
            tracing::warn!(
                name = %name.as_str(),
                dep = %dep.as_str(),
                "the hold names a dep the catalog does not hold"
            );
        }
    }
    super::walk::refusal_notice(meta, reason, &State::DepsFailed);
    drop(meta.release_deferred_holds());
    tracing::warn!(
        name = %name.as_str(),
        detail,
        "the deps gate refused — the node holds its closure (deps-failed)"
    );
}
