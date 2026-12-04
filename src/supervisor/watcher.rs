//! The kill/death watcher thread: ONE per handle, for the handle's
//! whole life. It serializes every death over the handle's sync channel,
//! owns the current attempt's child outright (sole signer and reaper — the
//! signal guard is exact: `try_wait` on a child WE own sees our zombie, so
//! a reaped pid can never be signaled), and exits after `Banished`.
//!
//! Death detection is the watcher's own poll: while a child is unreaped it
//! waits on the command channel with a timeout and `try_wait`s on expiry.
//! This replaces the plan's blocking-`wait()` helper — std threads cannot
//! select over a blocking wait and a command channel, and owning the child
//! (not lending it to a helper) is what makes the signal guard airtight.
//! Poll latency (≤ [`POLL`]) is invisible at supervisor timescales.
//!
//! Signals go to the process GROUP (`kill(-pid)`): the child is a session
//! leader (setsid in portable-pty's pre_exec), so pgid == child pid. That
//! reaps the whole tree — which is ALSO the wedged-pump breaker: trailing
//! output can only keep a pump alive while some grandchild holds the slave
//! open. (A grandchild that daemonized into a NEW session escapes the
//! group; the bounded pump join absorbs that corner instead of stalling
//! the cascade behind a `JoinHandle::join` with no timeout.)
//!
//! The event set covers the spawn paths (`Adopt`, death, `Kill`,
//! `Cleanup`) and the restart verb's attempt-scoped teardown —
//! "kill the old attempt, then `Adopt` on the SAME watcher" — which must
//! NOT route through the banishing [`WatchEvent::Kill`].
//!
//! The daemon also SPEAKS each ending it witnesses — the death
//! banner (`crashed #N (detail)` / `stopped #N (unpin)`) lands
//! AFTER the pump drains, so it sits below the last child byte in the
//! continuous history. Exactly one banner per death: `detect_death`
//! speaks the self-exits (only when the state lands `Crashed` — under
//! `Dying` the kill owns the ending), the `Kill` arm speaks the
//! kill-owned endings, and `Retire`/`Cleanup` stay silent (the fresh
//! raise banner / the death poll's own banner already spoke).
//!
//! And each witnessed death is WALKED: the dead attempt's `postmortem`
//! hooks run right after the banner they belong to (the
//! same sites, the same once-per-death partition; `Retire`/`Cleanup`
//! stay silent AND walk nothing). The kill arm's walk runs BEFORE
//! `banish` — the selection is still the dead attempt's, and the
//! settle (which waits for `Banished` everywhere) therefore waits for
//! the walk: hooks are inside the settle, so shutdown snapshots carry
//! their lines. A walk's failure warns and continues — it never moves
//! the state.

use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;
use std::time::Instant;

use portable_pty::Child;
use portable_pty::ExitStatus;
use tokio::sync::watch;

use crate::entity::AttemptPump;
use crate::entity::CrashReason;
use crate::entity::DeathReason;
use crate::entity::Health;
use crate::entity::ProcessHandle;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::entity::WatchEvent;
use crate::supervisor::forest::GATE_TIMEOUT;
use crate::supervisor::grimoire::Grimoire;
use crate::supervisor::grimoire::raise_attempt;
use crate::supervisor::hooks::run_postmortem;
use crate::supervisor::spawn::RaiseReason;
use crate::supervisor::spawn::write_death_banner;
use crate::util::signal::signal_group;
use crate::wire::LifecycleEvent;

/// Death-poll interval while a child is unreaped — and the retry
/// gate-wait's cadence; latency is invisible at supervisor timescales.
const POLL: Duration = Duration::from_millis(150);

/// Extra window granted to the pump AFTER the child group is confirmed
/// dead — drain time for in-flight pty bytes before a bounded join gives
/// up on a wedged (grandchild-held) feed.
const PUMP_DRAIN: Duration = Duration::from_secs(2);

/// How far past SIGKILL the watcher waits for the final reap before
/// giving up (SIGKILL cannot be caught; this bounds only a pathological
/// kernel-stuck exit).
const REAP_LIMIT: Duration = Duration::from_secs(5);

/// How the teardown phase signals — `Kill` runs the ladder, `Cleanup`
/// trusts the `Crashed` verdict and never signals.
#[derive(Clone, Copy)]
enum Teardown {
    Signals,
    Quiet,
}

/// Run the watcher until its handle is banished (or dropped pre-adoption).
/// The `Arc<ProcessMetadata>` and the REGISTRY are the only strong refs
/// the thread holds — never the handle itself (no strong handle refs
/// outside pins and dependents' deps vecs, or `Drop` could never fire;
/// the registry strongly holds only pinned handles, which must stay
/// alive anyway). The registry is what makes prune attribution a
/// structural query ([`Grimoire::solely_held`]) instead of a ref-count
/// read.
pub fn run(
    name: ProcessName,
    meta: Arc<ProcessMetadata>,
    kill_rx: Receiver<WatchEvent>,
    grimoire: Arc<Grimoire>,
) {
    let mut child: Option<Box<dyn Child + Send>> = None;
    let mut pump: Option<AttemptPump> = None;
    // THE WATCHDOG'S COMMAND CHANNEL: the process's own
    // state watch. A `retrying-deps` mark on it is the retry cascade's
    // command — the restart verb (or the batch rite, or a dependent's
    // cascade flip) flips the state and THIS thread does the work.
    let mut state_rx = meta.state.subscribe();
    // THE RE-ENTRY GUARD: the retry's raise is dispatched OFF-thread
    // (spawn_blocking — the evaluators need the runtime), so the mark
    // can still read `retrying-deps` after [`drive_retry`] returned.
    // The guard holds the cycle closed until the mark moves (the raise
    // landed `Rising`, or an abort wrote `deps-failed`): one mark, one
    // raise.
    let mut retry_in_progress = false;

    loop {
        let event = if child.is_some() {
            // A live (unreaped) attempt: multiplex commands with the death
            // poll. A command arriving early just resets the wait — events
            // are rare and the poll resumes.
            match kill_rx.recv_timeout(POLL) {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout) => {
                    detect_death(&name, &meta, &mut child, &mut pump);
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            // Parked: no unreaped child — `Crashed`/`DepsFailed` await
            // user action. Poll the command channel AND the state watch:
            // the retry mark is consumed here, between events.
            match kill_rx.recv_timeout(POLL) {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout) => {
                    if retry_in_progress {
                        // The raise is in flight off-thread: the cycle
                        // closes when the mark moves (Rising on a
                        // landed raise; deps-failed on an abort).
                        if !matches!(*state_rx.borrow_and_update(), State::RetryingDeps) {
                            retry_in_progress = false;
                        }
                    } else if retry_marked(&mut state_rx) {
                        retry_in_progress = true;
                        drive_retry(&name, &meta, &grimoire);
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        };

        match event {
            WatchEvent::Adopt {
                child: new_child,
                pump: new_pump,
            } => {
                child = Some(new_child);
                pump = Some(new_pump);
            }
            WatchEvent::Retire { reply, grace } => {
                // Attempt-scoped teardown: the ladder runs, the
                // pump joins — but the watcher STAYS: no banish, no
                // selection clear, no deps release. The grimoire adopts a
                // fresh attempt right after the reply (manual-restart
                // semantics; the handle identity is preserved). No death
                // banner: the fresh attempt's raise banner IS the
                // boundary — two daemon lines back-to-back is noise.
                // The grace rides the event: the swap voices announce
                // their preset BEFORE this teardown, so the ladder
                // walks the grace captured at the decision, never the
                // rewritten selection.
                teardown_with_grace(&meta, &mut child, &mut pump, Teardown::Signals, grace);
                tracing::info!(%name, "old attempt exited — restarting");
                let _ = reply.send(());
            }
            WatchEvent::Kill { deps } => {
                teardown(&meta, &mut child, &mut pump, Teardown::Signals);
                // The kill owns the ending, so its banner speaks
                // even when the child self-exited mid-kill (the poll
                // reaped under `Dying` and wrote nothing). The teardown's
                // pump join guarantees the banner lands after the last
                // child byte. One token for the whole unpin family —
                // the last holder's drop and the prune cascade's released
                // deps arrive here identically.
                write_death_banner(
                    &meta,
                    meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
                    DeathReason::Unpin,
                );
                // The walk after the banner, BEFORE the banish: the
                // selection is still the dead attempt's, and `Banished`
                // — what `at_rest` waits for — only lands once the walk
                // is done. Hooks inside the settle.
                {
                    let daemon_env: std::collections::BTreeMap<String, String> =
                        std::env::vars().collect();
                    run_postmortem(
                        &name,
                        &meta,
                        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
                        DeathReason::Unpin,
                        &daemon_env,
                    );
                }
                banish(&name, &meta, &deps, &grimoire);
                return;
            }
            WatchEvent::Cleanup { deps } => {
                // Already dead (reaped by the death poll): no signal phase.
                // No death banner: the poll's `crashed #N` banner
                // already spoke this ending — exactly one banner per death.
                // DEFENSIVE ESCALATION: a Cleanup queued while the node
                // stood `retrying-deps` (childless at Drop time) can race
                // the retry's raise — a child here means the ending is
                // kill-owned: the full ladder speaks for it.
                let witnessed = child.is_some();
                teardown(
                    &meta,
                    &mut child,
                    &mut pump,
                    if witnessed {
                        Teardown::Signals
                    } else {
                        Teardown::Quiet
                    },
                );
                if witnessed {
                    write_death_banner(
                        &meta,
                        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
                        DeathReason::Unpin,
                    );
                    let daemon_env: std::collections::BTreeMap<String, String> =
                        std::env::vars().collect();
                    run_postmortem(
                        &name,
                        &meta,
                        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
                        DeathReason::Unpin,
                        &daemon_env,
                    );
                }
                banish(&name, &meta, &deps, &grimoire);
                return;
            }
            WatchEvent::Healthcheck => {
                // The daemon's verdict: the check never passed within
                // its window. The verdict owns a LIVE attempt —
                // `Rising` (a checked attempt waits there; alive
                // means ready and a checked attempt never reached it)
                // or `Alive` (the belt for any future path). If the
                // poll already reaped a self-exit (or a kill claimed
                // `Dying`), the ending is spoken and this verdict
                // retires silently (exactly one banner per death; the
                // single-threaded watcher closes the race).
                if !matches!(*meta.state.borrow(), State::Alive | State::Rising) {
                    tracing::debug!(
                        %name,
                        "the healthcheck verdict arrived late — the ending was already spoken"
                    );
                    continue;
                }
                // The same ladder a kill runs, the same banner grammar
                // a self-exit speaks — but the reason is the daemon's
                // own: `crashed #N (healthcheck-failed)`.
                teardown(&meta, &mut child, &mut pump, Teardown::Signals);
                write_death_banner(
                    &meta,
                    meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
                    DeathReason::Crashed(CrashReason::HealthcheckFailed),
                );
                meta.health.send_replace(crate::entity::Health::None);
                meta.state
                    .send_replace(State::Crashed(CrashReason::HealthcheckFailed));
                tracing::warn!(
                    %name,
                    "the readiness check never passed — the attempt is a corpse"
                );
                // The walk: after the banner, after the state has
                // landed — nothing a hook does can move the verdict.
                {
                    let daemon_env: std::collections::BTreeMap<String, String> =
                        std::env::vars().collect();
                    run_postmortem(
                        &name,
                        &meta,
                        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
                        DeathReason::Crashed(CrashReason::HealthcheckFailed),
                        &daemon_env,
                    );
                }
                // NO banish, NO selection clear: a corpse like any
                // self-exit — revivable, its deps held, its
                // dependents heralded through the state watch. The
                // loop parks, awaiting a revive or the final drop.
            }
        }
    }
}

/// The watcher's own death detection: reap an exited child and mark the
/// wreckage. `Dying` must never be overwritten back to `Crashed` — a kill
/// is in flight and owns the ending (the counterpart of Drop's atomic
/// claim). When the state lands `Crashed`, the daemon speaks the
/// death banner — but only after the pump DRAINS: the poll can
/// reap while trailing bytes are still in flight (the pump ends on the
/// pty's EOF on its own), so the join here is what puts the banner
/// strictly below the last child byte in the continuous history. The
/// pump is taken, so the kill path's later join becomes a no-op.
fn detect_death(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    child: &mut Option<Box<dyn Child + Send>>,
    pump: &mut Option<AttemptPump>,
) {
    let Some(slot) = child.as_mut() else {
        return;
    };
    let Some(status) = slot.try_wait().expect("try_wait on our own child") else {
        return; // still alive
    };
    // Reaped: the attempt is over. The pump may still be draining trailing
    // bytes; it ends on its own and is joined at teardown. Clearing the
    // slot also ends the poll — never signal a reaped pid.
    *child = None;
    let reason = crash_reason(&status);
    // send_if_modified: the Dying branch writes nothing and must bump
    // nothing — the killer's own write already spoke (the ghost-notify
    // wedge — see [`Grimoire::claim_spawn`]).
    let mut dying = false;
    meta.state.send_if_modified(|state| {
        if matches!(state, State::Dying) {
            dying = true;
            false
        } else {
            *state = State::Crashed(reason);
            true
        }
    });
    // The attempt ended: its health fact retires with it — the fact
    // speaks only for a live attempt (death unhealthies trivially; the
    // state machine owns life and death).
    meta.health.send_replace(crate::entity::Health::None);
    if dying {
        tracing::debug!(%name, "self-exit observed while dying — the kill owns the ending");
        // No banner here: the kill's `stopped #N (unpin)` speaks
        // for this attempt. The pump is left for the kill path's
        // teardown join, which keeps the banner below the last byte.
    } else {
        tracing::warn!(%name, reason = ?reason, "child exited on its own");
        // The ending is ours to speak: drain the pump, then the
        // death banner.
        if let Some(pump) = pump.take() {
            pump.join_bounded(PUMP_DRAIN);
        }
        write_death_banner(
            meta,
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            DeathReason::Crashed(reason),
        );
        // The walk after the banner — adjacency pinned, the state
        // already landed `Crashed`.
        let daemon_env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
        run_postmortem(
            name,
            meta,
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            DeathReason::Crashed(reason),
            &daemon_env,
        );
    }
}

/// Map the portable-pty status onto the `CrashReason`: a signal death has
/// no exit code (the `None` arm); a clean exit carries its code.
fn crash_reason(status: &ExitStatus) -> CrashReason {
    if status.signal().is_some() {
        CrashReason::Exited(None)
    } else {
        CrashReason::Exited(Some(status.exit_code() as i32))
    }
}

/// Kill's ladder or Cleanup's quiet pass, then the caller's epilogue.
/// Order: signals (Kill only) → reap → join pump. The selection
/// clear and `Banished` belong to [`banish`] — a `Retire` shares this
/// teardown but keeps both the watcher and the restart target alive.
fn teardown(
    meta: &Arc<ProcessMetadata>,
    child: &mut Option<Box<dyn Child + Send>>,
    pump: &mut Option<AttemptPump>,
    mode: Teardown,
) {
    teardown_with_grace(meta, child, pump, mode, None);
}

/// [`teardown`] with the ladder's grace override — the swap voices'
/// birth-grace capture rides here (`Some`), every other caller reads
/// the selection (`None`).
fn teardown_with_grace(
    meta: &Arc<ProcessMetadata>,
    child: &mut Option<Box<dyn Child + Send>>,
    pump: &mut Option<AttemptPump>,
    mode: Teardown,
    grace: Option<Duration>,
) {
    if let (Teardown::Signals, Some(child)) = (mode, child.as_mut()) {
        signal_ladder(meta, child.as_mut(), grace);
    }
    // Reap whatever remains (no-op when the death poll got there first).
    if let Some(child) = child.as_mut() {
        let _ = child.try_wait();
    }
    *child = None;

    if let Some(pump) = pump.take() {
        pump.join_bounded(PUMP_DRAIN);
    }
}

/// SIGTERM → grace (`stop_timeout` from the CURRENT selection — or the
/// caller's captured birth grace, `override`) → SIGKILL,
/// each aimed at the process group and only while our child is still
/// unreaped (the signal guard — a kill racing a self-exit resolves safely:
/// the
/// group is already gone, and the reap confirms nothing is left to signal).
fn signal_ladder(
    meta: &Arc<ProcessMetadata>,
    child: &mut (dyn Child + Send),
    grace_override: Option<Duration>,
) {
    let Some(pid) = child.process_id() else {
        return;
    };
    let grace = grace_override.unwrap_or_else(|| {
        meta.selection
            .borrow()
            .as_ref()
            .map(|instruction| instruction.stop_timeout)
            .unwrap_or(crate::entity::DEFAULT_STOP_TIMEOUT)
    });

    let reaped =
        |child: &mut (dyn Child + Send)| child.try_wait().is_ok_and(|status| status.is_some());
    if reaped(child) {
        return;
    }
    signal_group(pid, libc::SIGTERM);
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        if reaped(child) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if !reaped(child) {
        signal_group(pid, libc::SIGKILL);
        // SIGKILL cannot be caught; the bound covers a pathological
        // kernel-stuck exit only.
        let deadline = Instant::now() + REAP_LIMIT;
        while Instant::now() < deadline && !reaped(child) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The shared epilogue: `Banished` on the shared watch, then the deps go —
/// those `Arc` drops fire each dep's `Drop` → `Kill` into its own watcher
/// (the prune cascade, across threads, no recursion). An intentional death
/// clears the restart target. A dep this banish is about to release
/// — the STRUCTURAL holder query runs before the release, asking the
/// registry the structural way: no pin holds it and no other live deps
/// vec holds
/// it — gets a `Pruned` event: it was auto-raised and the cascade is
/// taking it down.
fn banish(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    deps: &[Arc<ProcessHandle>],
    grimoire: &Arc<Grimoire>,
) {
    for dep in deps {
        if grimoire.solely_held(&dep.name, name) {
            let _ = grimoire.events.send(LifecycleEvent::Pruned {
                name: dep.name.clone(),
            });
        }
    }
    meta.selection.send_replace(None);
    meta.health.send_replace(crate::entity::Health::None);
    meta.state.send_replace(State::Banished);
    tracing::info!(%name, deps = deps.len(), "laid to rest");
}

// ---- THE WATCHDOG SUPERVISOR ----
// The retry cascade's per-node executor. The state watch is the only
// command channel: a `retrying-deps` mark (the restart verb's atomic
// flip, the batch rite's, or a dependent's cascade flip) is consumed
// by the parked loop above and drives [`drive_retry`] — flip the
// unsatisfied deps, await the gate, raise. No timers, no auto-retry:
// states command, the watchdog executes.

/// Whether the state watch carries an unconsumed `retrying-deps`
/// mark — the retry command.
fn retry_marked(state_rx: &mut watch::Receiver<State>) -> bool {
    matches!(*state_rx.borrow_and_update(), State::RetryingDeps)
}

/// The retry's refusal path: the command mark reverts to the hold —
/// atomically, never overwriting a rival's `Dying`/`Banished` claim
/// (a kill in flight owns the state; the queued event speaks for it).
/// send_if_modified: a lost revert bumps nothing (the ghost-notify
/// wedge — see [`claim_spawn`]).
fn abort_retry(meta: &ProcessMetadata) {
    meta.state.send_if_modified(|state| {
        if matches!(state, State::RetryingDeps) {
            *state = State::DepsFailed;
            true
        } else {
            false
        }
    });
}

/// THE RETRY CASCADE, one node: the process stands `retrying-deps`
/// (its dependent — or the restart verb — flipped it), the deps-failed
/// hold kept its selection and its deps, and this node's watchdog
/// completes the arc:
///
/// 1. THE FLIP: only UNSATISFIED direct deps — `Crashed`/`DepsFailed`
///    — join the cascade (`retrying-deps`, the atomic send_modify:
///    a rival rite that claimed first simply doesn't flip). Healthy
///    deps are left untouched — they already open the gate; flipping
///    one would kill a working process.
/// 2. THE GATE: every direct dep `Alive`+healthy. A dep in a terminal
///    state refuses NOW (the burn wave — every ancestor's gate lands
///    here too, the whole chain back to `deps-failed` within one
///    poll of the refusal); the window is bounded by
///    [`GATE_TIMEOUT`]. The node's own state is re-checked every
///    beat: a kill in flight (the unpin's `Dying` claim) aborts the
///    retry before any raise — the queued event owns the flow.
/// 3. THE RAISE: the fresh body re-derives from the selection (the
///    synced view may have moved under the hold — a retry speaks
///    new), the deps-retry voice, the standard machinery. A raise
///    failure lands `crashed` — the preset kept, awaiting manual
///    restart.
fn drive_retry(name: &ProcessName, meta: &Arc<ProcessMetadata>, grimoire: &Arc<Grimoire>) {
    // THE STREAM'S SLOT, consumed first: a streamed walk installed an
    // emitter here before flipping this hold — the batch's install and
    // the single retry verb's streamed face both speak — and the
    // command is spent whether the cascade lands or aborts, so the
    // take is unconditional. `None` for every unstreamed command (the
    // plain face's reply is the flip; the cascade's own dep flips
    // install nothing — the failed deps' raises merge into the
    // target's dep stage).
    let progress = grimoire.take_progress(name);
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
            dep_meta.state.send_if_modified(|state| {
                if matches!(state, State::Crashed(_) | State::DepsFailed) {
                    *state = State::RetryingDeps;
                    true
                } else {
                    false
                }
            });
        }
    }

    // 2. THE GATE — sync poll (this is a std thread; the machinery's
    // async gate is the same predicate). THE SEAM: the gate wait is
    // the streamed cascade's `waiting-healthy-deps` — the failed deps'
    // own raises (each flipped dep's watchdog running its own cascade,
    // emitter-less) merge beneath it.
    if let Some(emitter) = &progress {
        emitter.waiting_healthy_deps();
    }
    let mut gate_deps = Vec::new();
    for dep in &fresh.depends_on {
        if let Some(dep_meta) = grimoire.metadata(dep) {
            gate_deps.push((dep_meta.state.subscribe(), dep_meta.health.subscribe()));
        }
    }
    let deadline = Instant::now() + GATE_TIMEOUT;
    loop {
        // The command state is exclusive: a rival claim (the unpin's
        // `Dying`, a banish) aborts before any raise.
        if !matches!(*meta.state.borrow(), State::RetryingDeps) {
            tracing::debug!(%name, "the retry was preempted — the kill owns the flow");
            return;
        }
        let mut unsatisfied = false;
        for (state_rx, health_rx) in &gate_deps {
            let state = *state_rx.borrow();
            let healthy = matches!(*health_rx.borrow(), Health::None | Health::Healthy);
            if matches!(state, State::Alive) && healthy {
                continue;
            }
            if matches!(
                state,
                State::Crashed(_) | State::DepsFailed | State::Dying | State::Banished
            ) {
                // Terminal refusal — fail fast, no window burned.
                tracing::info!(%name, "the retry's gate refused — back to the hold");
                abort_retry(meta);
                return;
            }
            unsatisfied = true;
        }
        if !unsatisfied {
            break; // the gate opened — every direct dep is ready
        }
        if Instant::now() >= deadline {
            abort_retry(meta);
            tracing::warn!(%name, "the retry's gate timed out — back to the hold");
            return;
        }
        std::thread::sleep(POLL);
    }

    // 3. THE RAISE — the weak map is the handle's home (the watcher
    // never holds a strong ref; Drop must stay able to fire). The
    // outcome is the state vocabulary: the raise landed `Alive`, or a
    // corpse (`crashed`, the preset kept, awaiting manual restart) —
    // the dependents' gates read it either way; the Err's detail rides
    // the log inside `raise_attempt`.
    let Some(handle) = grimoire.handle(name) else {
        tracing::warn!(%name, "the retry's handle is gone — back to the hold");
        abort_retry(meta);
        return;
    };
    // THE RAISE lands on the runtime: the watcher is a std thread, and
    // the raise arms evaluator tasks — a bare `tokio::spawn` here would
    // panic without a context (found by the first cascade test: the
    // child rose, the watcher died, the attempt sat Rising forever).
    // The state vocabulary carries the outcome back; the Adopt event
    // rides the kill channel into the loop above.
    //
    // THE PREEMPTION RACE: a kill claiming `Dying` in the dispatch→exec
    // window queues behind the raise — the Adopt would land on a watcher
    // that already banished (or never runs: the child would leak). The
    // closure re-checks after the exec: a kill in flight claims the
    // fresh child HERE (group SIGKILL; the master/pump die with the
    // handle refs the banish released).
    let raise = {
        let handle = Arc::clone(&handle);
        let meta = Arc::clone(meta);
        let fresh = fresh.clone();
        move || {
            let attempt = raise_attempt(
                &handle,
                &meta,
                &fresh,
                RaiseReason::DepsRetry,
                CrashReason::SpawnFailed,
                progress.as_ref(),
            );
            if attempt.is_ok() && matches!(*meta.state.borrow(), State::Dying | State::Banished) {
                let pid = handle.pid.load(std::sync::atomic::Ordering::Acquire);
                if pid != 0 {
                    crate::util::signal::signal_group(pid, libc::SIGKILL);
                }
                tracing::warn!(name = %handle.name.as_str(), "the retry's raise lost a kill race — the fresh child is reaped");
            }
        }
    };
    match &handle.rt {
        Some(rt) => {
            rt.spawn_blocking(raise);
        }
        None => {
            std::thread::spawn(raise);
        }
    };
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::sync::mpsc::Sender;
    use std::time::Duration;
    use std::time::Instant;

    use parking_lot::RwLock;
    use portable_pty::CommandBuilder;
    use portable_pty::PtySize;
    use portable_pty::native_pty_system;
    use tokio::sync::broadcast;

    use super::abort_retry;
    use super::run;
    use crate::entity::CrashReason;
    use crate::entity::EnvLayers;
    use crate::entity::HookScript;
    use crate::entity::PresetName;
    use crate::entity::ProcessHandle;
    use crate::entity::ProcessInstruction;
    use crate::entity::ProcessMetadata;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::entity::WatchEvent;
    use crate::supervisor::grimoire::Grimoire;
    use crate::wire::LifecycleEvent;

    const NAME: &str = "testling";

    /// A real registry housing `meta` — the watcher consults it for prune
    /// attribution (the structural holder query), so the fixture IS part
    /// of the test's meaning, not ceremony. Returned bare so a test can
    /// register extra processes before wrapping it for the thread.
    fn grimoire(meta: Arc<ProcessMetadata>) -> Grimoire {
        let grimoire = Grimoire {
            metadata: parking_lot::RwLock::new(HashMap::new()),
            handles: RwLock::new(HashMap::new()),
            pins: RwLock::new(Vec::new()),
            events: broadcast::channel(64).0,
            boot_geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            applies: parking_lot::Mutex::new(HashMap::new()),
            progress: parking_lot::Mutex::new(HashMap::new()),
        };
        grimoire
            .metadata
            .write()
            .insert(ProcessName::new(NAME), meta);
        grimoire
    }

    fn env_layers() -> EnvLayers {
        EnvLayers {
            process_env_file: None,
            process_env: Default::default(),
            preset_env_file: None,
            preset_env: Default::default(),
        }
    }

    /// The watcher's metadata: grace window short enough for fast tests.
    fn metadata() -> Arc<ProcessMetadata> {
        let mut presets = HashMap::new();
        presets.insert(
            PresetName::new("default"),
            ProcessInstruction {
                process: ProcessName::new(NAME),
                preset: PresetName::new("default"),
                cmd: "/usr/bin/true".to_string(),
                args: Vec::new(),
                cwd: None,
                config_dir: PathBuf::new(),
                env: env_layers(),
                depends_on: Vec::new(),
                stop_timeout: Duration::from_millis(300),
                snapshot_file: None,
                pre_spawn: Vec::new(),
                postmortem: Vec::new(),
                check: None,
                watchs: crate::entity::WatchLayers::default(),
            },
        );
        Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ))
    }

    /// Start the real watcher thread over a real channel.
    fn watcher(meta: &Arc<ProcessMetadata>) -> Sender<WatchEvent> {
        let (tx, rx) = mpsc::channel();
        let name = ProcessName::new(NAME);
        let meta = Arc::clone(meta);
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        std::thread::spawn(move || run(name, meta, rx, grimoire));
        tx
    }

    /// THE GHOST-NOTIFY LAW, the retry's own half: `abort_retry` on a
    /// non-command state bumps nothing (a refusal's notify IS a
    /// transition to every receiver — see the grimoire claims' test),
    /// while the real revert speaks.
    #[test]
    fn abort_retry_bumps_only_on_a_real_revert() {
        let meta = metadata();
        let mut rx = meta.state.subscribe();

        meta.state.send_replace(State::Alive);
        rx.borrow_and_update();
        abort_retry(&meta);
        assert!(
            !rx.has_changed().expect("the watch is open"),
            "abort_retry on a live attempt bumped the watch"
        );
        assert_eq!(
            *meta.state.borrow(),
            State::Alive,
            "the live attempt stands"
        );

        meta.state.send_replace(State::RetryingDeps);
        rx.borrow_and_update();
        abort_retry(&meta);
        assert!(
            rx.has_changed().expect("the watch is open"),
            "the abort's revert is a real write and spoke"
        );
        assert_eq!(*meta.state.borrow(), State::DepsFailed, "back to the hold");
    }

    /// An `Adopt` payload the way the spawner builds it: a real child on a
    /// real pty with a real pump ticket.
    fn adoptable(meta: &Arc<ProcessMetadata>, script: &str) -> WatchEvent {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let mut cmd = CommandBuilder::new("/bin/sh");
        cmd.args(["-c", script]);
        let child = pair.slave.spawn_command(cmd).expect("spawn the child");
        let reader = pair.master.try_clone_reader().expect("clone the reader");
        let pump =
            crate::supervisor::pump::start(&ProcessName::new(NAME), reader, Arc::clone(meta));
        WatchEvent::Adopt { child, pump }
    }

    /// The plain text of the attempt's screen — what the wire would carry.
    fn screen_text(meta: &Arc<ProcessMetadata>) -> String {
        meta.screen.lock().screen().contents()
    }

    /// Fake the raise's counter bump: the fixture's [`adoptable`] skips
    /// the spawner, so death banners would otherwise read `#0` — the
    /// tests pin attempt #1 to speak the daemon's dialect.
    fn fake_attempt(meta: &Arc<ProcessMetadata>) {
        meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// Mirror `ProcessHandle::drop`'s verdict: a `Crashed` state sends
    /// `Cleanup`, anything else sends `Kill` — with the atomic `Dying`
    /// claim in between.
    fn drop_as_handle_would(tx: &Sender<WatchEvent>, meta: &Arc<ProcessMetadata>) {
        let was_dead = matches!(*meta.state.borrow(), State::Crashed(_));
        meta.state.send_replace(State::Dying);
        let event = if was_dead {
            WatchEvent::Cleanup { deps: Vec::new() }
        } else {
            WatchEvent::Kill { deps: Vec::new() }
        };
        tx.send(event).expect("watcher alive");
    }

    fn wait_for(mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if predicate() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("predicate never held within 3s");
    }

    #[test]
    fn a_clean_self_exit_lands_crashed_with_the_exit_code() {
        let meta = metadata();
        fake_attempt(&meta);
        let tx = watcher(&meta);
        tx.send(adoptable(&meta, "echo doomed-out; exit 7"))
            .expect("watcher alive");

        wait_for(|| matches!(*meta.state.borrow(), State::Crashed(_)));
        assert_eq!(
            *meta.state.borrow(),
            State::Crashed(crate::entity::CrashReason::Exited(Some(7))),
            "a clean exit carries its code"
        );

        // The death banner speaks the ending, BELOW the last child
        // byte — the pump drain before the banner is the ordering.
        wait_for(|| {
            let text = screen_text(&meta);
            match (
                text.find("doomed-out"),
                text.find("crashed #1 (exited (code 7))"),
            ) {
                (Some(out), Some(banner)) => out < banner,
                _ => false,
            }
        });
    }

    #[test]
    fn the_healthcheck_verdict_ends_a_live_attempt_as_a_corpse() {
        // The check never passed within its window: the evaluator's
        // verdict arrives at a RISING attempt — the checked attempt
        // waits there, since alive means ready and the check never
        // passed. The ladder ends it, the banner speaks the daemon's
        // own reason — `healthcheck-failed` — and the corpse keeps
        // everything a self-exit's corpse keeps: the selection (revive
        // target), the deps, the handle.
        let meta = metadata();
        fake_attempt(&meta);
        meta.selection.send_replace(Some(ProcessInstruction {
            process: ProcessName::new(NAME),
            preset: PresetName::new("default"),
            cmd: "/bin/sh".to_string(),
            args: Vec::new(),
            cwd: None,
            config_dir: PathBuf::new(),
            env: env_layers(),
            depends_on: Vec::new(),
            stop_timeout: Duration::from_millis(300),
            snapshot_file: None,
            pre_spawn: Vec::new(),
            postmortem: Vec::new(),
            check: None,
            watchs: crate::entity::WatchLayers::default(),
        }));
        meta.health.send_replace(crate::entity::Health::Pending);
        let tx = watcher(&meta);
        tx.send(adoptable(&meta, "trap '' TERM; while :; do :; done"))
            .expect("watcher alive");
        meta.state.send_replace(State::Rising);

        tx.send(WatchEvent::Healthcheck).expect("watcher alive");
        wait_for(|| {
            matches!(
                *meta.state.borrow(),
                State::Crashed(crate::entity::CrashReason::HealthcheckFailed)
            )
        });
        assert_eq!(
            *meta.state.borrow(),
            State::Crashed(crate::entity::CrashReason::HealthcheckFailed),
            "the daemon's own verdict, not the child's exit"
        );
        assert!(
            meta.selection.borrow().is_some(),
            "the corpse keeps its revive target"
        );
        assert_eq!(
            *meta.health.borrow(),
            crate::entity::Health::None,
            "the fact speaks only for a live attempt"
        );
        // The banner: the shared vocabulary composes the daemon's
        // verdict into the death grammar.
        wait_for(|| screen_text(&meta).contains("crashed #1 (healthcheck-failed)"));
        // The twin record: the summary row can never disagree with
        // the banner.
        let death = *meta.last_death.lock();
        assert!(
            matches!(
                death,
                Some(crate::entity::LastDeath {
                    attempt: 1,
                    reason: crate::entity::DeathReason::Crashed(
                        crate::entity::CrashReason::HealthcheckFailed
                    ),
                })
            ),
            "{death:?}"
        );
    }

    #[test]
    fn a_late_healthcheck_verdict_is_silent() {
        // The verdict only owns a LIVE attempt: if the poll already
        // reaped a self-exit, the ending is spoken — a second banner
        // would be noise (exactly one banner per death).
        let meta = metadata();
        fake_attempt(&meta);
        let tx = watcher(&meta);
        tx.send(adoptable(&meta, "exit 3")).expect("watcher alive");

        wait_for(|| matches!(*meta.state.borrow(), State::Crashed(_)));
        let spoken = screen_text(&meta);
        assert!(
            spoken.contains("crashed #1 (exited (code 3))"),
            "{spoken:?}"
        );

        tx.send(WatchEvent::Healthcheck).expect("watcher alive");
        std::thread::sleep(Duration::from_millis(200));
        let text = screen_text(&meta);
        assert!(
            !text.contains("healthcheck-failed"),
            "the late verdict stays silent: {text:?}"
        );
        assert_eq!(
            text.matches("crashed #1").count(),
            1,
            "exactly one banner per death: {text:?}"
        );
    }

    #[test]
    fn a_signal_death_is_crashed_without_a_code() {
        let meta = metadata();
        fake_attempt(&meta);
        let tx = watcher(&meta);
        // The child kills ITSELF with SIGKILL — the status reports the
        // signal, not a code.
        tx.send(adoptable(&meta, "kill -9 $$"))
            .expect("watcher alive");

        wait_for(|| matches!(*meta.state.borrow(), State::Crashed(_)));
        assert_eq!(
            *meta.state.borrow(),
            State::Crashed(crate::entity::CrashReason::Exited(None)),
            "signal deaths have no exit code"
        );
        wait_for(|| screen_text(&meta).contains("crashed #1 (killed by signal)"));
    }

    #[test]
    fn kill_runs_the_ladder_and_banishes() {
        let meta = metadata();
        fake_attempt(&meta);
        let tx = watcher(&meta);
        // Adopt first (channel FIFO — the watcher processes it before the
        // Kill), a child that would outlive the test un-killed.
        tx.send(adoptable(&meta, "sleep 30"))
            .expect("watcher alive");
        std::thread::sleep(Duration::from_millis(200));

        meta.state.send_replace(State::Alive);
        drop_as_handle_would(&tx, &meta);

        wait_for(|| matches!(*meta.state.borrow(), State::Banished));
        // The kill owns the ending and its banner speaks it — one
        // token for the whole unpin family.
        wait_for(|| screen_text(&meta).contains("stopped #1 (unpin)"));
    }

    #[test]
    fn cleanup_from_crashed_skips_the_signal_phase() {
        let meta = metadata();
        fake_attempt(&meta);
        let tx = watcher(&meta);
        tx.send(adoptable(&meta, "exit 3")).expect("watcher alive");
        wait_for(|| matches!(*meta.state.borrow(), State::Crashed(_)));
        // The poll spoke the ending.
        wait_for(|| screen_text(&meta).contains("crashed #1 (exited (code 3))"));

        drop_as_handle_would(&tx, &meta);
        wait_for(|| matches!(*meta.state.borrow(), State::Banished));
        // Exactly ONE banner per death: the cleanup stays silent —
        // the corpse's ending was already spoken by the death poll.
        let text = screen_text(&meta);
        assert!(
            !text.contains("stopped #"),
            "the cleanup adds no second banner: {text:?}"
        );
        assert_eq!(
            text.matches("· default ·").count(),
            1,
            "one banner, the poll's — the unselected fixture speaks the \
             default preset: {text:?}"
        );
    }

    #[test]
    fn a_self_exit_while_dying_leaves_the_ending_to_the_kill() {
        let meta = metadata();
        fake_attempt(&meta);
        let tx = watcher(&meta);
        // The `Dying` claim lands BEFORE the adopt: when the child self-
        // exits mid-kill, the poll reaps under `Dying` and must write
        // NOTHING — the kill owns the ending and speaks it alone.
        meta.state.send_replace(State::Dying);
        tx.send(adoptable(&meta, "sleep 0.3"))
            .expect("watcher alive");
        std::thread::sleep(Duration::from_millis(600));

        drop_as_handle_would(&tx, &meta);
        wait_for(|| matches!(*meta.state.borrow(), State::Banished));
        let text = screen_text(&meta);
        assert!(
            text.contains("stopped #1 (unpin)"),
            "the kill's banner speaks the ending: {text:?}"
        );
        assert!(
            !text.contains("crashed #"),
            "the poll stayed silent under `Dying` — one banner per death: {text:?}"
        );
    }

    #[test]
    fn an_intentional_death_clears_the_selection() {
        let meta = metadata();
        meta.selection.send_replace(Some(ProcessInstruction {
            process: ProcessName::new(NAME),
            preset: PresetName::new("default"),
            cmd: "/usr/bin/true".to_string(),
            args: Vec::new(),
            cwd: None,
            config_dir: PathBuf::new(),
            env: env_layers(),
            depends_on: Vec::new(),
            stop_timeout: Duration::from_secs(5),
            snapshot_file: None,
            pre_spawn: Vec::new(),
            postmortem: Vec::new(),
            check: None,
            watchs: crate::entity::WatchLayers::default(),
        }));
        let tx = watcher(&meta);
        tx.send(adoptable(&meta, "sleep 30"))
            .expect("watcher alive");
        std::thread::sleep(Duration::from_millis(200));

        meta.state.send_replace(State::Alive);
        drop_as_handle_would(&tx, &meta);
        wait_for(|| matches!(*meta.state.borrow(), State::Banished));
        assert!(
            meta.selection.borrow().is_none(),
            "Banished clears the target"
        );
    }

    #[test]
    fn a_dying_state_is_never_overwritten_back_to_crashed() {
        // Death racing a claim: the child dies while `Dying` — the kill
        // owns the ending; the wreckage must not resurrect as `Crashed`.
        let meta = metadata();
        let tx = watcher(&meta);
        tx.send(adoptable(&meta, "sleep 0.4"))
            .expect("watcher alive");
        std::thread::sleep(Duration::from_millis(200)); // adopted, alive

        meta.state.send_replace(State::Dying);
        // Wait out the child's natural death AND the poll that reaps it
        // (POLL = 150ms) — then the Cleanup teardown finds no child.
        std::thread::sleep(Duration::from_millis(800));
        tx.send(WatchEvent::Cleanup { deps: Vec::new() })
            .expect("watcher alive");

        wait_for(|| matches!(*meta.state.borrow(), State::Banished));
        assert_eq!(
            *meta.state.borrow(),
            State::Banished,
            "no Crashed resurrection after the Dying claim"
        );
    }

    #[test]
    fn the_grace_ladder_escalates_to_sigkill() {
        // The group leader ignores SIGTERM and has no children that would
        // die on its behalf — only the SIGKILL escalation ends it.
        let meta = metadata();
        // The ladder reads the grace from the CURRENT selection (as the
        // summon path always guarantees one by kill time).
        meta.selection.send_replace(Some(ProcessInstruction {
            process: ProcessName::new(NAME),
            preset: PresetName::new("default"),
            cmd: "/bin/true".to_string(),
            args: Vec::new(),
            cwd: None,
            config_dir: PathBuf::new(),
            env: env_layers(),
            depends_on: Vec::new(),
            stop_timeout: Duration::from_millis(300),
            snapshot_file: None,
            pre_spawn: Vec::new(),
            postmortem: Vec::new(),
            check: None,
            watchs: crate::entity::WatchLayers::default(),
        }));
        let tx = watcher(&meta);
        tx.send(adoptable(&meta, "trap '' TERM; while :; do :; done"))
            .expect("watcher alive");
        std::thread::sleep(Duration::from_millis(200));

        meta.state.send_replace(State::Alive);
        let started = Instant::now();
        drop_as_handle_would(&tx, &meta);

        wait_for(|| matches!(*meta.state.borrow(), State::Banished));
        let elapsed = started.elapsed();
        assert!(
            elapsed >= Duration::from_millis(300),
            "the grace window was honored before the SIGKILL: {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "escalation must not drag past the ladder: {elapsed:?}"
        );
    }

    #[test]
    fn the_watcher_thread_exits_after_banishing() {
        let meta = metadata();
        let (tx, rx) = mpsc::channel();
        let name = ProcessName::new(NAME);
        let thread_meta = Arc::clone(&meta);
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let handle = std::thread::spawn(move || run(name, thread_meta, rx, grimoire));

        tx.send(adoptable(&meta, "sleep 30"))
            .expect("watcher alive");
        std::thread::sleep(Duration::from_millis(200));
        meta.state.send_replace(State::Alive);
        meta.state.send_replace(State::Dying);
        tx.send(WatchEvent::Kill { deps: Vec::new() })
            .expect("watcher alive");
        drop(tx);

        wait_for(|| matches!(*meta.state.borrow(), State::Banished));
        handle
            .join()
            .expect("the watcher exits after its work is done");
    }

    #[test]
    fn a_retire_tears_down_the_attempt_but_keeps_the_watcher_parked() {
        // The restart rite: the attempt-scoped teardown replies and
        // RETURNS TO PARKED — no `Banished`, no selection clear — so the
        // same watcher can adopt the fresh attempt.
        let meta = metadata();
        let tx = watcher(&meta);
        tx.send(adoptable(&meta, "sleep 30"))
            .expect("watcher alive");
        std::thread::sleep(Duration::from_millis(200));
        meta.state.send_replace(State::Alive);

        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        tx.send(WatchEvent::Retire {
            reply: reply_tx,
            grace: None,
        })
        .expect("watcher alive");
        std::thread::spawn(move || {
            let _ = tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("runtime for the reply await")
                .block_on(reply_rx);
        })
        .join()
        .expect("the retire reply arrived — the ladder already ran");

        assert_ne!(
            *meta.state.borrow(),
            State::Banished,
            "a retire never banishes"
        );

        // The same watcher adopts a fresh attempt and keeps working.
        tx.send(adoptable(&meta, "exit 5")).expect("watcher alive");
        wait_for(|| matches!(*meta.state.borrow(), State::Crashed(_)));
        assert_eq!(
            *meta.state.borrow(),
            State::Crashed(crate::entity::CrashReason::Exited(Some(5))),
            "death detection continues across the retire"
        );
    }

    // ---- the postmortem walk's PLACEMENT law ----
    // The walk fires at exactly the sites that speak death banners —
    // the poll's crashes, the kill arm, the healthcheck verdict — and
    // never at `Retire`/`Cleanup` (the fresh raise banner owns that
    // boundary; the poll already walked the corpse's death).

    /// A selection carrying one unflagged postmortem hook, so the
    /// units can watch the screen for the walk's separators.
    fn select_with_postmortem(meta: &Arc<ProcessMetadata>, script: &str) {
        let mut instruction = ProcessInstruction {
            process: ProcessName::new(NAME),
            preset: PresetName::new("default"),
            cmd: "/usr/bin/true".to_string(),
            args: Vec::new(),
            cwd: None,
            config_dir: PathBuf::new(),
            env: env_layers(),
            depends_on: Vec::new(),
            stop_timeout: Duration::from_millis(300),
            snapshot_file: None,
            pre_spawn: Vec::new(),
            postmortem: Vec::new(),
            check: None,
            watchs: crate::entity::WatchLayers::default(),
        };
        instruction.postmortem = vec![HookScript {
            cmd: "/bin/sh".to_string(),
            args: vec![String::from("-c"), script.to_string()],
            ..HookScript::default()
        }];
        meta.selection.send_replace(Some(instruction));
    }

    #[test]
    fn a_crash_walks_the_postmortem_liturgy_after_its_banner() {
        let meta = metadata();
        fake_attempt(&meta);
        select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
        let tx = watcher(&meta);
        tx.send(adoptable(&meta, "exit 7")).expect("watcher alive");

        wait_for(|| matches!(*meta.state.borrow(), State::Crashed(_)));
        wait_for(|| screen_text(&meta).contains("POSTMORTEM-SPOKEN"));
        wait_for(|| screen_text(&meta).contains("postmortem #1 ok"));
        let text = screen_text(&meta);
        let banner = text.find("crashed #1").expect("the death banner");
        let walk = text.find("postmortem #1:").expect("the walk separator");
        let ok = text.find("postmortem #1 ok").expect("the ok separator");
        assert!(
            banner < walk && walk < ok,
            "banner, then the walk, then its ok: {text:?}"
        );
    }

    #[test]
    fn a_kill_walks_the_postmortem_liturgy_inside_the_settle() {
        // The kill owns the ending: its banner, then the walk, THEN
        // `Banished` — so whatever waits for at-rest (the shutdown
        // settle) waits for the walk, and the snapshots carry its
        // lines.
        let meta = metadata();
        fake_attempt(&meta);
        select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
        let tx = watcher(&meta);
        tx.send(adoptable(&meta, "sleep 30"))
            .expect("watcher alive");
        std::thread::sleep(Duration::from_millis(200));

        meta.state.send_replace(State::Alive);
        drop_as_handle_would(&tx, &meta);
        wait_for(|| matches!(*meta.state.borrow(), State::Banished));
        // Banished implies the walk is done (banish runs after it).
        let text = screen_text(&meta);
        let banner = text.find("stopped #1 (unpin)").expect("the kill banner");
        let walk = text.find("postmortem #1:").expect("the walk separator");
        assert!(banner < walk, "banner, then the walk: {text:?}");
        assert!(text.contains("postmortem #1 ok"), "{text:?}");
    }

    #[test]
    fn a_retire_speaks_no_postmortem_walk() {
        // A retire (restart / preset swap) is a transition, not a
        // death: no banner, no walk — the fresh attempt's raise banner
        // is the boundary.
        let meta = metadata();
        fake_attempt(&meta);
        select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
        let tx = watcher(&meta);
        tx.send(adoptable(&meta, "sleep 30"))
            .expect("watcher alive");
        std::thread::sleep(Duration::from_millis(200));
        meta.state.send_replace(State::Alive);

        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        tx.send(WatchEvent::Retire {
            reply: reply_tx,
            grace: None,
        })
        .expect("watcher alive");
        std::thread::spawn(move || {
            let _ = tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("runtime for the reply await")
                .block_on(reply_rx);
        })
        .join()
        .expect("the retire reply arrived");
        std::thread::sleep(Duration::from_millis(300));

        assert!(
            !screen_text(&meta).contains("postmortem"),
            "a retire walks nothing: {text:?}",
            text = screen_text(&meta)
        );
    }

    #[test]
    fn a_cleanup_adds_no_second_walk() {
        // The corpse's death was walked by the poll that spoke it; the
        // subsequent Cleanup (the handle's drop verdict) must not walk
        // it again — exactly one walk per witnessed death.
        let meta = metadata();
        fake_attempt(&meta);
        select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
        let tx = watcher(&meta);
        tx.send(adoptable(&meta, "exit 3")).expect("watcher alive");
        wait_for(|| matches!(*meta.state.borrow(), State::Crashed(_)));
        wait_for(|| screen_text(&meta).contains("postmortem #1 ok"));

        drop_as_handle_would(&tx, &meta);
        wait_for(|| matches!(*meta.state.borrow(), State::Banished));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            screen_text(&meta).matches("postmortem #1:").count(),
            1,
            "one walk, the poll's: {text:?}",
            text = screen_text(&meta)
        );
    }

    #[test]
    fn the_healthcheck_verdict_walks_the_postmortem_liturgy() {
        // The daemon's own verdict is a witnessed death: banner, state
        // landed, then the walk.
        let meta = metadata();
        fake_attempt(&meta);
        select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
        meta.health.send_replace(crate::entity::Health::Pending);
        let tx = watcher(&meta);
        tx.send(adoptable(&meta, "trap '' TERM; while :; do :; done"))
            .expect("watcher alive");
        meta.state.send_replace(State::Rising);

        tx.send(WatchEvent::Healthcheck).expect("watcher alive");
        wait_for(|| {
            matches!(
                *meta.state.borrow(),
                State::Crashed(CrashReason::HealthcheckFailed)
            )
        });
        wait_for(|| screen_text(&meta).contains("POSTMORTEM-SPOKEN"));
        let text = screen_text(&meta);
        let banner = text
            .find("crashed #1 (healthcheck-failed)")
            .expect("the verdict banner");
        let walk = text.find("postmortem #1:").expect("the walk separator");
        assert!(banner < walk, "banner, then the walk: {text:?}");
    }

    #[test]
    fn a_pruned_sole_held_dep_is_attributed_on_the_hub() {
        // The cascade's victim: at banish, a dep the STRUCTURAL query says
        // is sole-held (no pin, no other live deps vec) gets a Pruned
        // event; a dep another registered process holds does not. The
        // second holder must be visible to the GRAPH — a bare extra Arc in
        // the test would be invisible to it, which is exactly the
        // strong-count-blindness this query buys.
        fn bare_handle(name: &str) -> Arc<ProcessHandle> {
            Arc::new(ProcessHandle {
                name: ProcessName::new(name),
                state: tokio::sync::watch::channel(State::Alive).0,
                pid: std::sync::atomic::AtomicU32::new(0),
                spawned_at_ms: std::sync::atomic::AtomicU64::new(0),
                master: parking_lot::Mutex::new(None),
                kill_tx: mpsc::channel().0,
                watcher: std::thread::spawn(|| {}),
                deps: parking_lot::Mutex::new(Vec::new()),
                state_lock: parking_lot::Mutex::new(()),
                probe: parking_lot::Mutex::new(None),
                rt: None,
            })
        }

        let meta = metadata();
        let grimoire = grimoire(Arc::clone(&meta));
        let mut hub_rx = grimoire.events.subscribe();
        // `sole` travels into the event as the registry's only known
        // holder; `shared` is ALSO held by a registered second process's
        // deps vec (its live handle stays in the map).
        let sole = bare_handle("sole");
        let shared = bare_handle("shared");
        let other = bare_handle("other");
        *other.deps.lock() = vec![Arc::clone(&shared)];
        grimoire.metadata.write().insert(
            ProcessName::new("other"),
            Arc::new(ProcessMetadata::new(
                HashMap::new(),
                PresetName::new("default"),
                PresetName::new("default"),
                std::num::NonZeroU16::new(24).unwrap(),
                std::num::NonZeroU16::new(80).unwrap(),
                1000,
            )),
        );
        grimoire
            .handles
            .write()
            .insert(ProcessName::new("other"), Arc::downgrade(&other));
        let grimoire = Arc::new(grimoire);

        let (tx, rx) = mpsc::channel();
        let name = ProcessName::new(NAME);
        let thread_meta = Arc::clone(&meta);
        let thread_grimoire = Arc::clone(&grimoire);
        std::thread::spawn(move || run(name, thread_meta, rx, thread_grimoire));

        meta.state.send_replace(State::Dying);
        tx.send(WatchEvent::Kill {
            deps: vec![sole, shared],
        })
        .expect("watcher alive");

        wait_for(|| {
            hub_rx.try_recv().is_ok_and(|event| {
                matches!(event, LifecycleEvent::Pruned { ref name } if name.as_str() == "sole")
            })
        });
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            !hub_rx
                .try_recv()
                .is_ok_and(|event| matches!(event, LifecycleEvent::Pruned { ref name } if name.as_str() == "shared")),
            "a dep with another STRUCTURAL holder is not pruned"
        );
        let _ = other;
    }
}
