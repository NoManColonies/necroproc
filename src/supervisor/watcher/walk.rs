use std::sync::Arc;
use std::time::Instant;

use crate::entity::AttemptPump;
use crate::entity::CrashReason;
use crate::entity::DeferredWait;
use crate::entity::DependencyEdge;
use crate::entity::Health;
use crate::entity::ProcessHandle;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::supervisor::forest::GATE_TIMEOUT;
use crate::supervisor::grimoire::Acquired;
use crate::supervisor::grimoire::Grimoire;
use crate::supervisor::grimoire::LANDING_LIMIT;
use crate::supervisor::grimoire::raise_attempt;
use crate::supervisor::grimoire::register_edge;
use crate::supervisor::hooks::Watch;
use crate::supervisor::hooks::run_on_restart;
use crate::supervisor::spawn::RaiseReason;
use crate::util::signal::signal_group;

use super::ChildGuard;
use super::HANDLE_SETTLE;
use super::InFlight;
use super::POLL;
use super::Teardown;
use super::kill::teardown_with_grace;

impl InFlight {
    /// Only the walk that still owns its mark may announce a refusal.
    pub(super) fn land(self, meta: &ProcessMetadata, landing: State) -> bool {
        meta.state.send_if_modified(|state| {
            if !self.holds(state) {
                return false;
            }
            *state = landing;
            true
        })
    }
}

/// No ending to record: name the attempt the verb expected.
pub(super) fn refusal_notice(meta: &Arc<ProcessMetadata>, reason: RaiseReason, landing: &State) {
    let attempt = meta.attempts.load(std::sync::atomic::Ordering::Relaxed) + 1;
    let words = match landing {
        State::Crashed(cause) => cause.as_text(),
        State::DepsFailed => "deps-failed".to_owned(),
        State::Degraded(crate::entity::DegradedReason::Dependency) => "degraded deps".to_owned(),
        _ => unreachable!("unexpected gate landing"),
    };
    meta.write_banner(&format!(
        "spawn #{attempt} ({}) refused ({words})",
        reason.as_str()
    ));
}

/// The walk's transient handle upgrade, bounded: the claim constructed
/// the handle a few statements after its flip — this waits that gap out
/// (the claimer's Arc is the guarantee the upgrade eventually succeeds).
/// `None` = the wait was preempted (a rival claimed the flow) or the
/// construct never came — the caller stands down either way.
pub(super) async fn wait_walk_handle(
    grimoire: &Grimoire,
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    mark: InFlight,
) -> Option<Arc<ProcessHandle>> {
    let deadline = Instant::now() + HANDLE_SETTLE;
    loop {
        if let Some(handle) = grimoire.handle(name) {
            return Some(handle);
        }
        if !mark.holds(&meta.state.borrow()) {
            tracing::debug!(%name, "the handle wait was preempted — the kill owns the flow");
            return None;
        }
        if Instant::now() >= deadline {
            tracing::error!(name = %name.as_str(), "the walk's handle never landed");
            return None;
        }
        tokio::time::sleep(POLL).await;
    }
}

// THE WALK'S SHARED MACHINERY — the legs every drive composes: ONE
// gate implementation and ONE raise path, serving every command mark.
// The dep POLICY differs per mark (the retry flips unsatisfied deps;
// the raise and the restart never flip) — that policy lives in each
// drive's flip leg; the gate, the handle wait, and the dispatch below
// are mark-blind.

/// Why the gate refused — the landing's detail. A name the catalog
/// does not hold can never gate; a terminal dep fails fast; a burned
/// window means deps stayed unsatisfied throughout.
#[derive(Clone, Copy)]
pub(super) enum GateRefusal {
    Unconfigured,
    Terminal,
    Timeout,
}

/// The walk's gate verdict: opened (every required dep ready),
/// preempted (the walk's own mark moved — a rival owns the flow), or
/// refused (the caller lands its refusal row, cause attached).
pub(super) enum GateVerdict {
    Opened,
    Preempted,
    Refused(GateRefusal),
}

/// THE GATE — one implementation for every mark. One receiver pair per
/// direct edge. `Alive` requires a latched check or none configured.
/// Either degradation is a live attempt, even with a failed probe.
/// The walk's own mark is re-checked each beat; a terminal
/// dep refuses fast (no window burned); the whole wait is bounded by
/// [`GATE_TIMEOUT`]. Unreported: the progress stage is the caller's
/// voice (the retry's `waiting-healthy-deps`, the raise's own).
pub(super) async fn walk_gate(
    grimoire: &Grimoire,
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    deps: &[ProcessName],
    mark: InFlight,
) -> GateVerdict {
    let cyclic_set = meta.cyclic();
    let mut pending = Vec::new();
    for dep in deps {
        match grimoire.metadata(dep) {
            Some(dep_meta) => {
                // DEFERRED DEPENDENCIES: parents never wait on a deferred
                // dep before starting — the deferred dep waits on the
                // parent via its own `DeferredGate` instead.
                if dep_meta.is_deferred() {
                    continue;
                }
                pending.push((
                    dep_meta.state.subscribe(),
                    dep_meta.health.subscribe(),
                    cyclic_set.contains(dep),
                ));
            }
            None => {
                tracing::warn!(
                    name = %name.as_str(),
                    dep = %dep.as_str(),
                    "the walk's gate names a dep the catalog does not hold"
                );
                return GateVerdict::Refused(GateRefusal::Unconfigured);
            }
        }
    }
    let deadline = Instant::now() + GATE_TIMEOUT;
    loop {
        // The command state is exclusive: a rival claim (the unpin's
        // `dying`) aborts before any raise — the queued kill owns the
        // flow.
        if !mark.holds(&meta.state.borrow()) {
            tracing::debug!(%name, "the walk was preempted — the kill owns the flow");
            return GateVerdict::Preempted;
        }
        // THE DEADLOCK BREAKER: a cyclic dep reading `Summoning` drops
        // from pending so mutual raises proceed concurrently; every
        // other state — and every non-cyclic dep in `Summoning` — keeps
        // today's wait/terminal rules byte-for-byte.
        pending.retain(|(state_rx, health_rx, is_cyclic)| {
            let dep_state = state_rx.borrow().clone();
            match dep_state {
                State::Alive => !matches!(*health_rx.borrow(), Health::None | Health::Healthy),
                State::Degraded(_) => false,
                State::Summoning if *is_cyclic => false,
                _ => true,
            }
        });
        if pending.iter().any(|(state_rx, _, _)| {
            matches!(
                *state_rx.borrow(),
                State::Crashed(_) | State::DepsFailed | State::Dying | State::Banished
            )
        }) {
            // Terminal refusal — fail fast, no window burned.
            return GateVerdict::Refused(GateRefusal::Terminal);
        }
        if pending.is_empty() {
            return GateVerdict::Opened; // the gate opened — every direct dep is ready
        }
        if Instant::now() >= deadline {
            return GateVerdict::Refused(GateRefusal::Timeout);
        }
        tokio::time::sleep(POLL).await;
    }
}

/// THE RAISE DISPATCH — one path for every mark: the attempt off-thread
/// (`spawn_blocking` — the pre-spawn liturgy and the exec never block
/// the worker), the kill-race re-check inside (a kill claiming in the
/// dispatch→exec window reaps the fresh child HERE). The dispatch rides
/// the frame's slot: a kill landing mid-raise awaits THIS handle before
/// tearing down. The state vocabulary carries the outcome back; the
/// `Adopt` rides the command channel into the loop above.
pub(super) fn dispatch_walk_raise(
    handle: Arc<ProcessHandle>,
    meta: Arc<ProcessMetadata>,
    fresh: crate::entity::ProcessInstruction,
    reason: RaiseReason,
    progress: Option<crate::supervisor::progress::Emitter>,
    raise_in_flight: &mut Option<tokio::task::JoinHandle<()>>,
    birth_preset: &mut Option<crate::entity::PresetName>,
) {
    // THE BIRTH PRESET, captured at every raise: the attempted body's
    // preset IS the attempt's birth truth — retained through `Crashed`
    // (the frame outlives the verdict), read by the swap mark's
    // same-preset reject.
    *birth_preset = Some(fresh.preset.clone());
    let raise = move || {
        let attempt = raise_attempt(
            &handle,
            &meta,
            &fresh,
            reason,
            CrashReason::SpawnFailed,
            progress.as_ref(),
        );
        if attempt.is_ok() && matches!(*meta.state.borrow(), State::Dying | State::Banished) {
            let pid = handle.pid.load(std::sync::atomic::Ordering::Acquire);
            if pid != 0 {
                signal_group(pid, libc::SIGKILL);
            }
            tracing::warn!(
                name = %handle.name.as_str(),
                "the walk's raise lost a kill race — the fresh child is reaped"
            );
        }
    };
    *raise_in_flight = Some(tokio::task::spawn_blocking(raise));
}

// ---- THE WATCHDOG SUPERVISOR ----
// The retry cascade's per-node executor. The state watch is the only
// command channel: a `retrying-deps` mark (the restart verb's atomic
// flip, the batch rite's, or a dependent's cascade flip) is consumed
// by the mark drain above and drives [`drive_retry`] — flip the
// unsatisfied deps, await the gate, raise. No timers, no auto-retry:
// states command, the watchdog executes.

/// THE ONE RESTART WALK — consumed on a `restarting` mark; the
/// `swapping-preset` mark consumes the SAME stage shape through this
/// body, its payload naming the target preset. The verb classified,
/// seated the plan ([`crate::supervisor::grimoire::RestartPlan`]), and
/// flipped; this drive is the work, and every outcome lands per THE
/// REFUSAL TABLE. The `on_restart` gate precedes any retirement or
/// dependency rewiring. Refusal there restores the prior state:
///
/// | prior (the seat's capture) | dep-gate refusal | spawn / pre-spawn failure |
/// |---|---|---|
/// | `alive`/`degraded` (live) | killed (stage 3) → `deps-failed` | `crashed(spawn-failed)` |
/// | `crashed` (corpse) | stands → `crashed(restart-failed)` | `crashed(spawn-failed)` |
/// | `deps-failed` (hold) | stands → `deps-failed` (defensive — the retry verb intercepts) | `crashed(spawn-failed)` |
/// | `idle` (fresh node) | → `deps-failed` (the initial-raise hold) | `crashed(spawn-failed)` |
///
/// The stages, the previously-pinned shape:
///
/// 1. THE PRIOR + THE ALWAYS-LANDS GUARD: the seat's `prior` names the
///    landing row; a [`std::mem::DropGuard`] replays the walk's word
///    idempotently (`send_if_modified` — a landed or preempted state
///    no-ops the replay), so an unwind or a task-drop mid-drive never
///    wedges the mark. THE SWAP'S RESTORE rides the same guard: the
///    same-preset reject rewrites the word to the seat's prior and
///    returns — the replay puts the prior back.
/// 2. THE DEPS SECURE: the fresh body's edges acquired ALL AT ONCE
///    (the JoinSet — kept edges re-take the same handles, a
///    never-raised edge gets its construct kick) and installed as the
///    fresh keep-alive. A named retirement splits this install: wire
///    reuse now, prune after cleanup, then wait before any fresh kick.
///    Otherwise removed refs stay held through the gate. THE SWAP EXTRAS:
///    SAME-PRESET REJECT — the mark's preset against the frame's
///    birth-preset capture; equal, nothing would change, the prior
///    restores and NO walk runs — and the fresh body RE-DERIVES FOR
///    THE NAMED PRESET, the selection rewrite (the announce) landing
///    at the walk's entry.
/// 3. THE KILL-IF-LIVE: the current child dies BEFORE the gate, under
///    the SEATED birth grace (the death boundary's law — the seat
///    captured it before the apply voice's announce). A corpse takes
///    the quiet pass. THE PREVIOUSLY-PINNED STAGE ORDER.
/// 4. SWAP OR PRESET DRIFT ONLY: every required dep ready, the node's own mark
///    re-checked each beat (a killer's `dying` claim preempts before
///    any raise). The swap voice's stream names the closure stage
///    (the merged `waiting-new-deps`, after the kill — the stage order
///    above); the restart voice's stream stays as it was.
/// 5. GATE PASSED — the removed edges' refs drop (the sole-holder
///    prune, the structural query attributing), the state flips
///    `summoning`, and the standard raise dispatches off-thread; the
///    `Adopt` rides the command channel, the raise lands `rising` and
///    the verdict, and the frame's birth-preset capture re-arms at the
///    dispatch.
/// 6. GATE REFUSED — the landing word per the table, the removed
///    edges' refs dropped after the mark. Record a witnessed ending
///    and run postmortem, or write only a notice for a childless walk.
#[allow(clippy::too_many_arguments)]
pub(super) async fn drive_restart(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    grimoire: &Arc<Grimoire>,
    child: &mut ChildGuard,
    pump: &mut Option<AttemptPump>,
    raise_in_flight: &mut Option<tokio::task::JoinHandle<()>>,
    birth_preset: &mut Option<crate::entity::PresetName>,
    mark: InFlight,
    swap: Option<&crate::entity::PresetName>,
) {
    // THE ALWAYS-LANDS WORD, seated before anything else: the refusal
    // row for a walk that ends early — a witnessed frame (a live
    // attempt's wreckage) lands `deps-failed`, a bare corpse stands
    // `crashed(restart-failed)`. Whatever happens to this task — an
    // unwind mid-kill, a runtime drop mid-gate — the mark lands the
    // table's row; the happy path rewrites it at the handoff, and a
    // rival's claim no-ops the replay (send_if_modified). THE SWAP'S
    // RESTORE rides the same guard: the same-preset reject rewrites
    // the word to the seat's prior and returns — the replay puts the
    // prior back.
    let witnessed = child.is_some() || pump.is_some();
    let word: Arc<std::sync::Mutex<Option<State>>> =
        Arc::new(std::sync::Mutex::new(Some(if witnessed {
            State::DepsFailed
        } else {
            State::Crashed(crate::entity::CrashReason::RestartFailed)
        })));
    let landing_meta = Arc::clone(meta);
    let landing_word = Arc::clone(&word);
    let landing_guard = std::mem::DropGuard::new((), move |_| {
        if let Some(w) = landing_word
            .lock()
            .map(|mut slot| slot.take())
            .ok()
            .flatten()
        {
            mark.land(&landing_meta, w);
        }
    });
    // THE STREAM'S SLOT, consumed first: the verb seated an emitter
    // before the flip — the stages of THIS walk speak into it.
    let progress = grimoire.take_progress(name);
    // THE SEAT: the classification's verdict. A mark without a seat
    // cannot name a row — the conservative landing applies (the word
    // above, replayed by the guard).
    let Some(plan) = grimoire.take_restart(name) else {
        tracing::warn!(%name, "a restart mark without a plan — landing the conservative row");
        return;
    };
    let prior = plan.prior.clone();
    let reason = plan.reason;
    // THE GATE-REFUSAL ROW for this prior replaces the conservative
    // word — the table's landing the rest of the walk replays.
    let gate_refusal = match prior {
        State::Crashed(_) => State::Crashed(crate::entity::CrashReason::RestartFailed),
        _ => State::DepsFailed,
    };
    *word.lock().expect("the landing word's lock") = Some(gate_refusal.clone());

    // THE BIRTH GRACE rides the seat: the retiring attempt dies under
    // the grace it was born under — captured at the SEAT (the apply
    // voice's callside announce precedes the flip, so the selection at
    // consumption is no longer the birth truth for it; the swap voice's
    // announce lives below, after this capture either way).
    let birth_grace = plan.birth_grace;

    // THE FRESH BODY, per voice: the swap's extras land here — the
    // reject, then the named preset's body with its announce — and the
    // restart's re-derivation reads the synced view.
    let selection_at_entry = meta.selection.borrow().clone();
    let fresh = if let (InFlight::Swap, Some(target)) = (mark, swap) {
        // THE SAME-PRESET REJECT (defense in depth — the issuer's
        // pins-record no-op already guards): the mark names the preset
        // the attempt was BORN under. Equal: nothing would change —
        // the mark is refused, the prior restores through the guard,
        // NO walk runs.
        if birth_preset.as_ref() == Some(target) {
            *word.lock().expect("the landing word's lock") = Some(prior.clone());
            tracing::info!(
                %name,
                preset = %target.as_str(),
                "the same-preset swap was refused — the attempt already speaks it"
            );
            return;
        }
        // THE FRESH BODY for the NAMED preset — the mark's payload is
        // the truth, not the selection. A view that lost the name (an
        // apply racing the pin) refuses honestly, the prior restoring.
        let Some(derived) = meta.preset(target) else {
            if mark.holds(&meta.state.borrow()) {
                grimoire.refuse_swap(
                    name,
                    target,
                    &plan,
                    format!("{name} has no preset `{target}`"),
                );
            }
            *word.lock().expect("the landing word's lock") = Some(prior.clone());
            tracing::warn!(
                %name,
                preset = %target.as_str(),
                "the swap names a preset the view no longer holds — the prior restores"
            );
            return;
        };
        derived
    } else {
        // THE RESTART VOICE: the selection is the birth truth; the
        // fresh body re-derives from the synced view ("restart it
        // manually" is how a post-apply config takes effect).
        let Some(birth) = &selection_at_entry else {
            tracing::warn!(%name, "a restart mark without a selection — landing the refusal row");
            return;
        };
        meta.fresh_instruction(birth)
    };
    if let Err(reason_text) = run_on_restart(meta, &fresh, Watch::Restart).await {
        let still_claimed = mark.holds(&meta.state.borrow());
        if still_claimed {
            if let (InFlight::Swap, Some(target)) = (mark, swap) {
                grimoire.refuse_swap(name, target, &plan, reason_text);
            } else {
                if let (Some(announced), Some(retiring)) = (&selection_at_entry, &plan.retiring) {
                    grimoire.restore_restart_selection(name, meta, announced, retiring, reason);
                }
                if let Some(emitter) = &progress {
                    emitter.refuse_restart(name, reason_text);
                }
            }
        }
        *word.lock().expect("the landing word's lock") = Some(prior);
        return;
    }
    if !mark.holds(&meta.state.borrow()) {
        return;
    }
    let is_swap = matches!(mark, InFlight::Swap);
    let closure = reason.gates_deps(
        plan.retiring
            .as_ref()
            .is_some_and(|old| old.preset != fresh.preset),
    );
    if is_swap {
        meta.announce_selection(&fresh);
    }
    let fresh_set: std::collections::HashSet<_> = fresh.depends_on.iter().cloned().collect();
    let mut retired: Vec<Arc<ProcessHandle>> = meta
        .deps
        .lock()
        .iter()
        .filter_map(|edge| edge.direct_handle())
        .filter(|held| !fresh_set.contains(&held.name))
        .map(Arc::clone)
        .collect();

    // (The acquisition tolerates non-kickable shapes; a missing NAME
    // is the gate's discovery below.)
    // THE KEEP-ALIVE INSTALLS — ALWAYS, the empty closure included: a
    // swap to a DEP-LESS body must swap the vec to empty HERE, or the
    // abandoned edges' Arcs stay held past their banish (live husks a
    // later acquisition would reuse and gate-refuse on forever — the
    // registry invariant: every strong ref lives in exactly one of
    // {the pins, a live deps vec}). The removed edges' Arcs survive in
    // `retired` until the controlled prune below.
    let holding = !plan.hold.peers.is_empty();
    let acquire = async || {
        let cyclic_set = meta.cyclic();
        let mut kicks = tokio::task::JoinSet::new();
        for dep in &fresh.depends_on {
            let grimoire = Arc::clone(grimoire);
            let caller = name.clone();
            let dep = dep.clone();
            kicks.spawn(async move {
                let acquired = grimoire.acquire(&caller, &dep, closure).await;
                (dep, acquired)
            });
        }
        let mut landed: Vec<(ProcessName, Acquired)> = Vec::new();
        while let Some(joined) = kicks.join_next().await {
            let (dep, acquired) = joined.expect("the acquisition task never panics");
            match acquired {
                Some(acquired) => landed.push((dep, acquired)),
                None => tracing::debug!(
                    name = %name.as_str(),
                    dep = %dep.as_str(),
                    "no dependency handle available"
                ),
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
            .collect::<Vec<DependencyEdge>>()
    };
    let wired = if holding {
        grimoire
            .reused_edges(meta, &fresh.depends_on, &plan.hold)
            .await
    } else {
        acquire().await
    };
    *meta.deps.lock() = wired;
    grimoire.restore_ownership();
    // 3. THE KILL-IF-LIVE — the child dies BEFORE the gate (the
    //    previously-pinned stage order). A live attempt takes the
    //    ladder under the birth grace; a corpse takes the quiet pass.
    //    Defer the death banner: only a refused gate needs it.
    let was_live = matches!(prior, State::Alive | State::Degraded(_));
    if was_live && let Some(emitter) = &progress {
        emitter.waiting_kill();
    }
    let witnessed = child.is_some() || pump.is_some();
    if let Some(handle) = grimoire.handle(name)
        && let Some(probe) = handle.probe.lock().take()
    {
        probe.abort();
    }
    if witnessed {
        teardown_with_grace(
            meta,
            child,
            pump,
            if child.is_some() {
                Teardown::Signals
            } else {
                Teardown::Quiet
            },
            Some(birth_grace),
        )
        .await;
    }
    if was_live && let Some(emitter) = &progress {
        emitter.waiting_postmortem();
    }

    // THE RETIRING ERA'S ENDING — the swap arc's first half: the seat
    // carries the OLD body (captured before any selection rewrite),
    // and its `post_cleanup` walks here, between the old attempt's
    // death and the fresh birth (the raise's gate then speaks the NEW
    // body's `before_init` — the arc the swap promises: old ending,
    // then new birth). Same warn-and-continue law as the banish ride;
    // the layers read off the RETIRING body (the selection already
    // names the fresh one). A corpse-shape swap — no kill — walks it
    // here all the same: the era ends at the swap, wherever its
    // attempt stood.
    if reason == RaiseReason::PresetSwap
        && let Some(retiring) = plan.retiring.as_ref()
    {
        // THE BASE (122): the daemon env (inherited, then the server
        // layer) resolved fresh for this walk — a failed layer skips
        // the walk, warned (the swap's warn-and-continue law), and
        // the swap completes.
        match crate::supervisor::spawn::daemon_env() {
            Ok(daemon_env) => {
                let daemon_cwd = std::env::current_dir().ok();
                crate::supervisor::hooks::run_retiring_cleanup(
                    name,
                    meta,
                    retiring,
                    meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
                    &daemon_env,
                    daemon_cwd.as_deref(),
                );
            }
            Err(error) => {
                tracing::warn!(
                    %name,
                    "the daemon env layer failed to resolve — the \
                     retiring-cleanup walk is skipped: {error}"
                );
            }
        }
    }

    // THE ANNOUNCE — between the death and the birth, the raise's own
    // words: clients see the new body exactly when the new attempt is
    // about to exist. (The swap voice announced at its entry — this
    // no-ops there, the slot already naming the fresh body.)
    if !is_swap {
        meta.announce_selection(&fresh);
    }

    // THE SWAP'S CLOSURE STAGE — the merged `waiting-new-deps`, spoken
    // after the kill (the previously-pinned shape: the old attempt is
    // down, the new closure proves itself before the fresh body
    // raises). The restart voice's stream stays as it was.
    if (holding || (is_swap && !fresh.depends_on.is_empty()))
        && let Some(emitter) = &progress
    {
        emitter.waiting_new_deps();
    }
    let _bridges;
    if holding {
        prune_retired(grimoire, name, std::mem::take(&mut retired));
        if !grimoire
            .await_retired(
                &plan.hold,
                || mark.holds(&meta.state.borrow()),
                LANDING_LIMIT,
            )
            .await
        {
            return;
        }
        let wired = acquire().await;
        // The named peers are gone. Keep the temporary refs while the
        // newly claimed intermediates install their own edges.
        _bridges = std::mem::replace(&mut *meta.deps.lock(), wired);
        grimoire.restore_ownership();
    }

    // 3.5. THE DEFERRED GATE — if the fresh body is `deferred: true`,
    //      wait until every active dependee resolves (a restart of a
    //      crashed deferred dep whose dependees already settled finds
    //      all permits available in the pool and passes immediately).
    if fresh.deferred
        && matches!(
            meta.wait_deferred(|state| mark.holds(state)).await,
            DeferredWait::Preempted
        )
    {
        return;
    }

    // 4. THE GATE — the shared walk gate checks readiness and
    //    re-checks the node's own mark each beat. A refusal
    //    claims the table's row before speaking; removed edges prune
    //    only after the mark.
    if closure {
        match walk_gate(grimoire, name, meta, &fresh.depends_on, mark).await {
            GateVerdict::Opened => {}
            GateVerdict::Preempted => return,
            GateVerdict::Refused(_) => {
                let landed = mark.land(meta, gate_refusal.clone());
                *word.lock().expect("the landing word's lock") = None;
                drop(landing_guard);
                prune_retired(grimoire, name, retired);
                drop(meta.release_deferred_holds());
                if !landed {
                    return;
                }
                if witnessed {
                    super::death::gate_death(name, meta, None);
                } else {
                    refusal_notice(meta, reason, &gate_refusal);
                }
                tracing::warn!(
                    %name,
                    "the walk's gate refused — the prior shape stands per the refusal table"
                );
                return;
            }
        }
    }

    // 5. THE RAISE — the removed edges' refs drop first (the
    //    sole-holder prune: a removed dep's last ref fires its `dying`
    //    and its own watchdog walks the ending), the state flips
    //    `summoning`, and the attempt dispatches off-thread.
    prune_retired(grimoire, name, retired);
    let Some(handle) = wait_walk_handle(grimoire, name, meta, mark).await else {
        return;
    };
    if !meta.state.send_if_modified(|state| {
        if mark.holds(state) {
            *state = State::Summoning;
            true
        } else {
            false
        }
    }) {
        return;
    }
    // The walk hands the state to the raise — the replay must never
    // fire again (it would no-op on `summoning`, but the word names
    // the handoff for the reader).
    *word.lock().expect("the landing word's lock") = Some(State::Summoning);
    drop(landing_guard);
    dispatch_walk_raise(
        handle,
        Arc::clone(meta),
        fresh,
        reason,
        progress,
        raise_in_flight,
        birth_preset,
    );
}

/// The removed edges' prune — the held refs drop AFTER the mark (their
/// verdicts must not strike a live walk). THE ATTRIBUTION rides the
/// registry's structural query: a sole-held dep gets its `Pruned`
/// announcement and the `dying` mark (its own watchdog walks the
/// ending); a co-held dep is only announced-worthy, never marked — its
/// ref elsewhere keeps it running.
fn prune_retired(grimoire: &Grimoire, name: &ProcessName, retired: Vec<Arc<ProcessHandle>>) {
    if retired.is_empty() {
        return;
    }
    grimoire.restore_ownership();
    for handle in &retired {
        tracing::info!(
            name = %name.as_str(),
            dep = %handle.name.as_str(),
            "the walk dropped the removed edge — the prune cascade decides"
        );
    }
    for handle in &retired {
        grimoire.release_mark(handle, name);
    }
    drop(retired);
}
