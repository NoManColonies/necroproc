//! The watchdog task: ONE per configured process, from metadata birth to
//! banishment. It owns every form of PTY manipulation for its node —
//! raise, kill, adopt, death-watch, resize, and every gate verdict in
//! between — consuming two channels plus its own death poll with
//! `tokio::select!{}`:
//!
//! 1. **The lifecycle state watch** — the command channel for commands
//!    whose conclusion changes the state: `dying` (kill),
//!    `retrying-deps` (the retry cascade), `summoning` (the raise — the
//!    birth mark, or a respawn claim). The callsite's flip is the whole
//!    command; the landing state is the reply.
//! 2. **The command channel** — fire-and-forget PTY work that never
//!    claims the state: `Adopt` (the raise arm's child handoff),
//!    `Retire` (the attempt-scoped teardown the restart family rides),
//!    `Healthcheck` (the evaluator's verdict), `Resize` (the geometry
//!    fact landed — no state change ever).
//! 3. plus the death-poll tick while a child is unreaped.
//!
//! The task IS the mutex: a drive body excludes every other drive for
//! the node, and channel commands serialize behind whatever drive is in
//! flight. The mark-drain order per wake is `dying > restarting >
//! swapping-preset > retrying-deps > summoning` — kill preempts
//! everything — and the channel commands sit behind all of them. The
//! `summoning` mark drives only a HANDLE-LESS node: handles are born
//! inside this task (the raise arms them), so a summoning state over an
//! existing handle is an in-place walk's claim, whose raise the walk
//! itself performs. The `swapping-preset` mark carries its target
//! preset as its payload and consumes the SAME stage shape as
//! `restarting` — one walk, two voices (the plan's named preset
//! re-derives the fresh body inside).
//!
//! Signals go to the process GROUP (`kill(-pid)`): the child is a session
//! leader (setsid in portable-pty's pre_exec), so pgid == child pid. That
//! reaps the whole tree — which is ALSO the wedged-pump breaker: trailing
//! output can only keep a pump alive while some grandchild holds the slave
//! open. (A grandchild that daemonized into a NEW session escapes the
//! group; the bounded pump join absorbs that corner instead of stalling
//! the cascade behind a `JoinHandle::join` with no timeout.)
//!
//! The no-orphan law rides the frame: the current attempt's child lives
//! in a [`ChildGuard`], whose `Drop` kills the group and reaps — an
//! unwind, a task abort, or the runtime's shutdown can never orphan a
//  child; the guard's kill is idempotent beside the drives' careful
//! ladders (a dead group ignores the signal, a reaped pid confirms it).
//!
//! The daemon also SPEAKS each ending it witnesses — the death
//! banner (`crashed #N (detail)` / `stopped #N (unpin)`) lands
//! AFTER the pump drains, so it sits below the last child byte in the
//! continuous history. Exactly one banner per death: `detect_death`
//! speaks the self-exits (only when the state lands `Crashed` — under
//! `Dying` the kill owns the ending), the kill drive speaks the
//! kill-owned endings, and `Retire`/`Resize` stay silent (the fresh
//! raise banner / the boundary's own silence already spoke).
//!
//! And each witnessed death is WALKED: the dead attempt's `postmortem`
//! hooks run right after the banner they belong to (the
//! same sites, the same once-per-death partition; `Retire`/`Resize`
//! stay silent AND walk nothing). The kill drive's walk runs BEFORE
//! `banish` — the selection is still the dead attempt's, and the
//! settle (which waits for `Banished` everywhere) therefore waits for
//! the walk: hooks are inside the settle, so shutdown snapshots carry
//! their lines. A walk's failure warns and continues — it never moves
//! the state.

use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use portable_pty::Child;
use portable_pty::ExitStatus;
use portable_pty::PtySize;
use tokio::sync::mpsc::UnboundedReceiver;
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

/// Death-poll interval while a child is unreaped — and the gates'
/// re-check cadence; latency is invisible at supervisor timescales.
const POLL: Duration = Duration::from_millis(150);

/// The construct-at-claim settle window: the drive wakes on the claim's
/// flip while the walking verb constructs the handle a few statements
/// later — this bounds the wait for that upgrade (the transient
/// upgrade's precondition: the claimer holds the Arc across the whole
/// awaited landing).
const HANDLE_SETTLE: Duration = Duration::from_secs(5);

/// Extra window granted to the pump AFTER the child group is confirmed
/// dead — drain time for in-flight pty bytes before a bounded join gives
/// up on a wedged (grandchild-held) feed.
const PUMP_DRAIN: Duration = Duration::from_secs(2);

/// How far past SIGKILL the watchdog waits for the final reap before
/// giving up (SIGKILL cannot be caught; this bounds only a pathological
/// kernel-stuck exit).
const REAP_LIMIT: Duration = Duration::from_secs(5);

/// How the teardown phase signals — the kill runs the ladder, the
/// quiet pass trusts the corpse verdict and never signals.
#[derive(Clone, Copy)]
enum Teardown {
    Signals,
    Quiet,
}

/// THE NO-ORPHAN GUARD: the current attempt's child, wrapped so its
/// life is bounded by this task's frame. Every normal ending takes the
/// child out (teardown reaps it); an ABNORMAL one — a panic unwinding
/// the drive, a task abort landing mid-ladder, the runtime dropping the
/// task at shutdown — drops the guard, and the group dies with it. The
/// guard's kill is deliberately blunt (SIGKILL, no grace): it exists
/// for the paths the careful ladders never reached.
struct ChildGuard(Option<Box<dyn Child + Send>>);

impl ChildGuard {
    fn new(child: Box<dyn Child + Send>) -> Self {
        Self(Some(child))
    }

    fn is_some(&self) -> bool {
        self.0.is_some()
    }

    fn as_mut(&mut self) -> Option<&mut Box<dyn Child + Send>> {
        self.0.as_mut()
    }

    fn take(&mut self) -> Option<Box<dyn Child + Send>> {
        self.0.take()
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            if let Some(pid) = child.process_id() {
                signal_group(pid, libc::SIGKILL);
                // SIGKILL delivery is asynchronous: the reap WAITS it out
                // (bounded), or the zombie outlives the frame — exactly
                // the leak this guard exists to close.
                let deadline = Instant::now() + REAP_LIMIT;
                while Instant::now() < deadline {
                    match child.try_wait() {
                        Ok(Some(_)) => break, // reaped
                        Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                        Err(_) => break, // nothing left to reap
                    }
                }
            } else {
                // Never exec'd (or already reaped): nothing to signal.
                let _ = child.try_wait();
            }
        }
    }
}

/// Which mark a drive is currently working — the re-entry guard: a
/// drive that dispatched its raise off-thread leaves the mark readable
/// until the raise lands (`Rising`/the verdict), and every intervening
/// wake must not re-drive it. One mark, one drive. The same naming
/// serves the walk's shared helpers: the gate's own-mark re-check and
/// the handle wait's preemption read exactly this mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InFlight {
    Raise,
    Restart,
    /// The `swapping-preset` mark — the shared walk's second voice.
    Swap,
    Retry,
}

impl InFlight {
    /// Does `state` still carry this drive's command mark? The gate
    /// re-checks each beat (a rival's claim aborts before any raise);
    /// the handle wait preempts on it.
    fn holds(self, state: &State) -> bool {
        match self {
            InFlight::Raise => matches!(state, State::Summoning),
            InFlight::Restart => matches!(state, State::Restarting),
            InFlight::Swap => matches!(state, State::SwappingPreset(_)),
            InFlight::Retry => matches!(state, State::RetryingDeps),
        }
    }
}

/// Run the watchdog until its handle is banished (or the channels
/// close). The `Arc<ProcessMetadata>` and the REGISTRY are the only
/// strong refs the task holds — never the handle itself (no strong
/// handle refs outside pins and dependents' deps vecs, or `Drop` could
/// never fire; the registry strongly holds only pinned handles, which
/// must stay alive anyway). The registry is what makes prune attribution
/// a structural query ([`Grimoire::solely_held`]) instead of a ref-count
/// read.
pub async fn run(
    name: ProcessName,
    meta: Arc<ProcessMetadata>,
    mut cmd_rx: UnboundedReceiver<WatchEvent>,
    grimoire: Arc<Grimoire>,
) {
    let mut child = ChildGuard(None);
    let mut pump: Option<AttemptPump> = None;
    // THE BLIND WATCHDOG (the registry law): the task holds NO strong
    // handle ref — its own or anyone's. Its kit is the subscription
    // part only: this command receiver, the metadata's state watch, and
    // the metadata Arc (catalog-held, not the handle). The handle's
    // strong refs live in exactly one of {the pins entry, a dependent's
    // deps vec} plus the walking verb's transient grip; the last one
    // dropped fires the `dying` mark, this task walks the ending, and
    // the rx goes quiet behind it. Drives reach the handle through the
    // weak map's transient upgrade — the claim guarantees a holder for
    // the walk's whole duration.
    // The state watch: the command marks' channel. Subscribing consumes
    // the seed — the birth mark (`summoning` at construction, or a
    // claim that raced this task's spawn) never fires `changed()`, so
    // it is drained explicitly before the loop parks.
    let mut state_rx = meta.state.subscribe();
    let mut in_flight: Option<InFlight> = None;
    // The dispatched raise, still running on the blocking pool: a kill
    // landing mid-raise AWAITS it before tearing down, so the fresh
    // attempt lands IN THIS FRAME (its Adopt drained from the channel)
    // and the ladder walks over the child that IS — never stranding an
    // orphan outside the frame, never letting the raise's unconditional
    // `Rising` write resurrect a banished state.
    let mut raise_in_flight: Option<tokio::task::JoinHandle<()>> = None;
    // THE ATTEMPT'S BIRTH PRESET, captured at every raise (the dispatch
    // names the body), retained through `Crashed` like the selection:
    // the same-preset reject's truth. A swap mark naming THIS preset
    // would change nothing — the drive refuses it (restore, no walk).
    let mut birth_preset: Option<crate::entity::PresetName> = None;

    consume_marks(
        &mut state_rx,
        &mut cmd_rx,
        &mut in_flight,
        &name,
        &meta,
        &grimoire,
        &mut child,
        &mut pump,
        &mut raise_in_flight,
        &mut birth_preset,
    )
    .await;

    loop {
        tokio::select! {
            // THE COMMAND CHANNEL: fire-and-forget PTY work, serialized
            // behind whatever drive is in flight (the task is
            // sequential — a command queued during a drive waits for it).
            command = cmd_rx.recv() => {
                let Some(event) = command else {
                    // The channel's senders are gone — the metadata is
                    // being torn down around this task; wind down.
                    return;
                };
                match event {
                    WatchEvent::Adopt {
                        child: new_child,
                        pump: new_pump,
                    } => {
                        child = ChildGuard::new(new_child);
                        pump = Some(new_pump);
                    }
                    WatchEvent::Retire { reply, grace } => {
                        // Attempt-scoped teardown: the ladder runs, the
                        // pump joins — but the watchdog STAYS: no
                        // banish, no selection clear, no deps release.
                        // The grimoire adopts a fresh attempt right
                        // after the reply (manual-restart semantics;
                        // the handle identity is preserved). No death
                        // banner: the fresh attempt's raise banner IS
                        // the boundary. The grace rides the event: the
                        // swap voices announce their preset BEFORE this
                        // teardown, so the ladder walks the grace
                        // captured at the decision, never the rewritten
                        // selection.
                        teardown_with_grace(
                            &meta,
                            &mut child,
                            &mut pump,
                            Teardown::Signals,
                            grace,
                        )
                        .await;
                        tracing::info!(%name, "old attempt exited — restarting");
                        let _ = reply.send(());
                    }
                    WatchEvent::Healthcheck => {
                        // The daemon's verdict: the check never passed
                        // within its window. The verdict owns a LIVE
                        // attempt — `Rising` (a checked attempt waits
                        // there; alive means ready and a checked
                        // attempt never reached it) or `Alive` (the
                        // belt for any future path). If the poll
                        // already reaped a self-exit (or a kill
                        // claimed `Dying`), the ending is spoken and
                        // this verdict retires silently (exactly one
                        // banner per death; the single-threaded task
                        // closes the race).
                        if !matches!(*meta.state.borrow(), State::Alive | State::Rising) {
                            tracing::debug!(
                                %name,
                                "the healthcheck verdict arrived late — the ending was already spoken"
                            );
                            continue;
                        }
                        // The same ladder a kill runs, the same banner
                        // grammar a self-exit speaks — but the reason
                        // is the daemon's own:
                        // `crashed #N (healthcheck-failed)`.
                        teardown(&meta, &mut child, &mut pump, Teardown::Signals).await;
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
                    WatchEvent::Resize => {
                        // The geometry fact landed (the verb wrote it):
                        // screen truth first, the live PTY + SIGWINCH when
                        // an attempt is live, the `Resized` broadcast.
                        // Fire-and-forget — no state change, no banner
                        // beyond the resize boundary itself.
                        drive_resize(&grimoire, &name, &meta);
                    }
                }
            }
            // THE STATE WATCH: the command marks. Drained by priority
            // per wake; a mark whose drive dispatched a detached raise
            // stays guarded until the mark moves.
            changed = state_rx.changed() => {
                if changed.is_err() {
                    // The state sender is gone — the metadata's death.
                    return;
                }
                let terminate = consume_marks(
                    &mut state_rx,
                    &mut cmd_rx,
                    &mut in_flight,
                    &name,
                    &meta,
                    &grimoire,
                    &mut child,
                    &mut pump,
                    &mut raise_in_flight,
                    &mut birth_preset,
                )
                .await;
                if terminate {
                    return;
                }
            }
            // THE DEATH POLL: while a child is unreaped, reap self-exits
            // between commands. A command arriving early just resets the
            // wait — events are rare and the poll resumes.
            _ = tokio::time::sleep(POLL), if child.is_some() => {
                detect_death(&name, &meta, &mut child, &mut pump);
            }
        }
    }
}

/// Drain the state watch's current mark, highest priority first: `dying`
/// preempts everything (and terminates the task once its banish drive
/// lands); `restarting`, `swapping-preset`, `retrying-deps` and
/// `summoning` drive their walks — each guarded against re-entry while
/// its detached raise is in flight. The
/// `summoning` mark drives only a BIRTH claim — the registry's token
/// (seat-before-flip) is the license; a `summoning` state without one is
/// an in-place walk's own claim (a `restarting`/`swapping-preset`
/// walker or a flip without a birth token) — that walker
/// raises itself.
///
/// Returns whether the task should terminate (the banish drive ran).
#[allow(clippy::too_many_arguments)]
async fn consume_marks(
    state_rx: &mut watch::Receiver<State>,
    cmd_rx: &mut UnboundedReceiver<WatchEvent>,
    in_flight: &mut Option<InFlight>,
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    grimoire: &Arc<Grimoire>,
    child: &mut ChildGuard,
    pump: &mut Option<AttemptPump>,
    raise_in_flight: &mut Option<tokio::task::JoinHandle<()>>,
    birth_preset: &mut Option<crate::entity::PresetName>,
) -> bool {
    // Close a finished cycle: a drive that dispatched its raise leaves
    // the mark readable until the mark moves (the raise lands `Rising`
    // or an abort writes its landing) — the guard holds until then.
    if let Some(kind) = in_flight {
        let still = match kind {
            InFlight::Raise => matches!(*state_rx.borrow(), State::Summoning),
            InFlight::Restart => matches!(*state_rx.borrow(), State::Restarting),
            InFlight::Swap => matches!(*state_rx.borrow(), State::SwappingPreset(_)),
            InFlight::Retry => matches!(*state_rx.borrow(), State::RetryingDeps),
        };
        if !still {
            *in_flight = None;
        }
    }
    let state = state_rx.borrow_and_update().clone();
    // THE DRAIN ORDER: kill first — a killer's claim owns the flow no
    // matter what else is pending.
    if matches!(state, State::Dying) {
        *in_flight = None;
        // THE KILL WAITS THE RAISE: a dispatched raise concludes first
        // (its post-exec abandon check owns the fresh child's fate up
        // to this point), then the channel is drained — the fresh
        // attempt's Adopt arms THIS frame, and the ladder walks over
        // the child that IS. Without the await, the drive would
        // terminate a task whose raise is still writing states (the
        // unconditional `Rising` resurrecting the banish) and whose
        // child leaks outside the frame.
        if let Some(raise) = raise_in_flight.take() {
            let _ = raise.await;
            while let Ok(event) = cmd_rx.try_recv() {
                if let WatchEvent::Adopt {
                    child: fresh,
                    pump: fresh_pump,
                } = event
                {
                    *child = ChildGuard::new(fresh);
                    *pump = Some(fresh_pump);
                }
                // A verdict/retire racing the kill: the kill owns
                // the ending — the queued event drops.
            }
        }
        drive_kill(name, meta, grimoire, child, pump).await;
        return true; // banished — the task's work is done
    }
    if matches!(state, State::Restarting) && *in_flight != Some(InFlight::Restart) {
        *in_flight = Some(InFlight::Restart);
        drive_restart(
            name,
            meta,
            grimoire,
            child,
            pump,
            raise_in_flight,
            birth_preset,
            InFlight::Restart,
            None,
        )
        .await;
        return false;
    }
    if let State::SwappingPreset(target) = &state
        && *in_flight != Some(InFlight::Swap)
    {
        *in_flight = Some(InFlight::Swap);
        drive_restart(
            name,
            meta,
            grimoire,
            child,
            pump,
            raise_in_flight,
            birth_preset,
            InFlight::Swap,
            Some(target),
        )
        .await;
        return false;
    }
    if matches!(state, State::RetryingDeps) && *in_flight != Some(InFlight::Retry) {
        *in_flight = Some(InFlight::Retry);
        drive_retry(name, meta, grimoire, raise_in_flight, birth_preset).await;
        return false;
    }
    if matches!(state, State::Summoning)
        && *in_flight != Some(InFlight::Raise)
        && grimoire.take_raise_request(name)
    {
        *in_flight = Some(InFlight::Raise);
        drive_raise(
            name,
            meta,
            grimoire,
            child,
            pump,
            raise_in_flight,
            birth_preset,
        )
        .await;
        return false;
    }
    false
}

/// THE KILL — consumed on a `dying` mark (the Drop's verdict, an unpin,
/// a release, a prune). Dead is dead: the distinction between the signal
/// ladder and the quiet pass lives HERE, in the frame — a live child
/// gets the ladder and the kill-owned banner (`stopped #N (unpin)`, one
/// token for the whole unpin family); a corpse gets the quiet pass and
/// adds no second banner (the death poll already spoke its ending and
/// walked its liturgy). Then `Banished`, then the deps release — the
/// prune cascade, across the registry's structural query.
async fn drive_kill(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    grimoire: &Arc<Grimoire>,
    child: &mut ChildGuard,
    pump: &mut Option<AttemptPump>,
) {
    // Witnessed = an attempt's wreckage sits in the frame: a live child
    // (the ladder owns it), or the pump the death poll LEFT for this
    // drive (a self-exit reaped under `Dying` — the poll spoke nothing,
    // so the kill owns the ending and must speak it). A fully drained
    // corpse (poll spoke its `crashed` banner and walked its liturgy)
    // takes the quiet pass and adds no second banner.
    let witnessed = child.is_some() || pump.is_some();
    teardown(
        meta,
        child,
        pump,
        if witnessed {
            Teardown::Signals
        } else {
            Teardown::Quiet
        },
    )
    .await;
    if witnessed {
        // The kill owns the ending, so its banner speaks even when the
        // child self-exited mid-kill (the poll reaped under `Dying` and
        // wrote nothing). The teardown's pump join guarantees the banner
        // lands after the last child byte.
        write_death_banner(
            meta,
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            DeathReason::Unpin,
        );
        // The walk after the banner, BEFORE the banish: the selection is
        // still the dead attempt's, and `Banished` — what `at_rest` waits
        // for — only lands once the walk is done. Hooks inside the settle.
        let daemon_env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
        run_postmortem(
            name,
            meta,
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            DeathReason::Unpin,
            &daemon_env,
        );
    }
    banish(name, meta, grimoire);
}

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
/// 2. THE GATE: every direct dep `Alive`+healthy, the node's own mark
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
async fn drive_raise(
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
            meta.selection.send_replace(Some(derived.clone()));
            derived
        }
    };

    // 0. THE ACQUISITION — the closure's edges, upgraded-or-constructed
    //    ALL AT ONCE (the JoinSet). The construction itself is one sync
    //    stroke per edge — seat, token, `idle`/`banished` → `summoning`
    //    flip, handle — so a claimed edge never shows `idle`; each
    //    construct seats the dep's OWN watchdog, whose drive recursively
    //    acquires ITS closure, and the forest rises breadth-parallel,
    //    ordered by the health gate below, never by a walk's topo steps.
    //    REUSE never re-claims: an alive dep is the instantiation; a
    //    corpse or a hold stands for the gate to judge; a rival's
    //    in-flight claim is awaited by the same gate.
    //    THE KEEP-ALIVE WIRES AT ACQUISITION: every edge this attempt
    //    claims holds its Arc from the first beat (the catalog entry's
    //    vec, replaced wholesale in edge order) — a preempted root's
    //    banish cascades exactly what it claimed, nothing else, and no
    //    constructed dep ever floats unheld. THE INSTALL IS
    //    UNCONDITIONAL — an empty closure swaps the vec to empty too
    //    (a stale vec would keep a removed edge's husk alive past its
    //    banish; the registry invariant: every strong ref lives in
    //    exactly one of {the pins, a live deps vec}).
    let wired: Vec<Arc<ProcessHandle>> = if instruction.depends_on.is_empty() {
        Vec::new()
    } else {
        if let Some(emitter) = &progress {
            emitter.waiting_healthy_deps();
        }
        let mut kicks = tokio::task::JoinSet::new();
        for dep in &instruction.depends_on {
            let grimoire = Arc::clone(grimoire);
            let dep = dep.clone();
            kicks.spawn(async move {
                let acquired = grimoire.acquire(&dep).await;
                (dep, acquired)
            });
        }
        let mut landed: Vec<(ProcessName, Arc<ProcessHandle>)> = Vec::new();
        while let Some(joined) = kicks.join_next().await {
            let (dep, acquired) = joined.expect("the acquisition task never panics");
            if acquired.is_none() {
                tracing::debug!(
                    name = %name.as_str(),
                    dep = %dep.as_str(),
                    "nothing to kick — the gate judges or waits it out"
                );
            }
            if let Some(handle) = acquired {
                landed.push((dep, handle));
            }
        }
        instruction
            .depends_on
            .iter()
            .filter_map(|dep| {
                landed
                    .iter()
                    .find(|(landed_name, _)| landed_name == dep)
                    .map(|(_, handle)| Arc::clone(handle))
            })
            .collect()
    };
    *meta.deps.lock() = wired;

    // 1. THE GATE — the shared walk gate; the refusal lands the
    //    initial-raise hold.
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
            land_raise_hold(name, meta, grimoire, &instruction, detail).await;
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
    let reason = if meta.attempts.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        RaiseReason::Spawn
    } else {
        RaiseReason::Respawn
    };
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

/// The walk's transient handle upgrade, bounded: the claim constructed
/// the handle a few statements after its flip — this waits that gap out
/// (the claimer's Arc is the guarantee the upgrade eventually succeeds).
/// `None` = the wait was preempted (a rival claimed the flow) or the
/// construct never came — the caller stands down either way.
async fn wait_walk_handle(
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

/// THE RAISE'S REFUSAL LANDING — the initial-raise hold: the closure's
/// edges ALREADY WIRE at acquisition (the keep-alive — the failed dep
/// included), the state marks `deps-failed`, and the retry cascade is
/// the way out. Nothing reverts: the announced selection stands. A kill
/// racing the refusal (the state no longer `summoning`) is stood down —
/// the queued kill owns the flow.
async fn land_raise_hold(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    grimoire: &Arc<Grimoire>,
    instruction: &crate::entity::ProcessInstruction,
    detail: &str,
) {
    if !matches!(*meta.state.borrow(), State::Summoning) {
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
    meta.state.send_replace(State::DepsFailed);
    tracing::warn!(
        name = %name.as_str(),
        detail,
        "the deps gate refused — the node holds its closure (deps-failed)"
    );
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
enum GateRefusal {
    Unconfigured,
    Terminal,
    Timeout,
}

/// The walk's gate verdict: opened (every direct dep alive+healthy),
/// preempted (the walk's own mark moved — a rival owns the flow), or
/// refused (the caller lands its refusal row, cause attached).
enum GateVerdict {
    Opened,
    Preempted,
    Refused(GateRefusal),
}

/// THE GATE — one implementation for every mark. One receiver pair per
/// direct edge, the walk's own mark re-checked each beat; a terminal
/// dep refuses fast (no window burned); the whole wait is bounded by
/// [`GATE_TIMEOUT`]. Unreported: the progress stage is the caller's
/// voice (the retry's `waiting-healthy-deps`, the raise's own).
async fn walk_gate(
    grimoire: &Grimoire,
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    deps: &[ProcessName],
    mark: InFlight,
) -> GateVerdict {
    let mut gate_deps = Vec::new();
    for dep in deps {
        match grimoire.metadata(dep) {
            Some(dep_meta) => {
                gate_deps.push((dep_meta.state.subscribe(), dep_meta.health.subscribe()))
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
        let mut unsatisfied = false;
        for (state_rx, health_rx) in &gate_deps {
            let dep_state = state_rx.borrow().clone();
            let healthy = matches!(*health_rx.borrow(), Health::None | Health::Healthy);
            if matches!(dep_state, State::Alive) && healthy {
                continue;
            }
            if matches!(
                dep_state,
                State::Crashed(_) | State::DepsFailed | State::Dying | State::Banished
            ) {
                // Terminal refusal — fail fast, no window burned.
                return GateVerdict::Refused(GateRefusal::Terminal);
            }
            unsatisfied = true;
        }
        if !unsatisfied {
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
fn dispatch_walk_raise(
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

/// The kill's ladder or the quiet pass, then the caller's epilogue.
/// Order: signals (kill only) → reap → join pump. The selection
/// clear and `Banished` belong to [`banish`] — a `Retire` shares this
/// teardown but keeps both the watchdog and the restart target alive.
async fn teardown(
    meta: &Arc<ProcessMetadata>,
    child: &mut ChildGuard,
    pump: &mut Option<AttemptPump>,
    mode: Teardown,
) {
    teardown_with_grace(meta, child, pump, mode, None).await;
}

/// [`teardown`] with the ladder's grace override — the swap voices'
/// birth-grace capture rides here (`Some`), every other caller reads
/// the selection (`None`).
async fn teardown_with_grace(
    meta: &Arc<ProcessMetadata>,
    child: &mut ChildGuard,
    pump: &mut Option<AttemptPump>,
    mode: Teardown,
    grace: Option<Duration>,
) {
    if let (Teardown::Signals, Some(slot)) = (mode, child.as_mut()) {
        signal_ladder(meta, &mut **slot, grace).await;
    }
    // Reap whatever remains (no-op when the death poll got there first).
    if let Some(child) = child.as_mut() {
        let _ = child.try_wait();
    }
    *child = ChildGuard(None);

    if let Some(pump) = pump.take() {
        join_pump(pump).await;
    }
}

/// SIGTERM → grace (`stop_timeout` from the CURRENT selection — or the
/// caller's captured birth grace, `override`) → SIGKILL,
/// each aimed at the process group and only while our child is still
/// unreaped (the signal guard — a kill racing a self-exit resolves safely:
/// the
/// group is already gone, and the reap confirms nothing is left to signal).
async fn signal_ladder(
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
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    if !reaped(child) {
        signal_group(pid, libc::SIGKILL);
        // SIGKILL cannot be caught; the bound covers a pathological
        // kernel-stuck exit only.
        let deadline = Instant::now() + REAP_LIMIT;
        while Instant::now() < deadline && !reaped(child) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// Wait up to [`PUMP_DRAIN`] for the feed to end, then drop the ticket:
/// joining a finished thread reaps it; a wedged one detaches.
async fn join_pump(pump: AttemptPump) {
    let deadline = Instant::now() + PUMP_DRAIN;
    while !pump.finished() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The watchdog's own death detection: reap an exited child and mark the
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
    child: &mut ChildGuard,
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
    let _ = child.take();
    let reason = crash_reason(&status);
    // send_if_modified: the Dying branch writes nothing and must bump
    // nothing — the killer's own write already spoke (the ghost-notify
    // wedge — see [`Grimoire::claim_spawn`]).
    let mut dying = false;
    meta.state.send_if_modified(|state| {
        if matches!(state, State::Dying | State::RetryingDeps) {
            // A kill in flight, or a retry mark: the COMMAND owns the
            // flow — the wreckage report must not eat it. Write nothing,
            // bump nothing.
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
            join_pump_blocking(pump);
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

/// The poll's pump drain — the tick branch is sync (a bare `try_wait`
/// probe), so the bounded wait spins its short sleeps inline. The bound
/// keeps a wedged pump from stalling the task past its drain window.
fn join_pump_blocking(pump: AttemptPump) {
    let deadline = Instant::now() + PUMP_DRAIN;
    while !pump.finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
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

/// The shared epilogue: `Banished` on the shared watch, then the deps go —
/// the catalog entry's keep-alive vec drains, and those `Arc` drops fire
/// each dep's `Drop` → its own `dying` mark → its own watchdog (the prune
/// cascade, across tasks, no recursion). An intentional death clears the
/// restart target. A dep this banish is about to release — the STRUCTURAL
/// holder query runs before the release, asking the registry the
/// structural way: no pin holds it and no other live deps vec holds
/// it — gets a `Pruned` event: it was auto-raised and the cascade is
/// taking it down.
fn banish(name: &ProcessName, meta: &Arc<ProcessMetadata>, grimoire: &Arc<Grimoire>) {
    // Attribution BEFORE the release: the vec still names every edge this
    // node kept alive.
    let deps = std::mem::take(&mut *meta.deps.lock());
    for dep in &deps {
        grimoire.release_mark(dep, name);
    }
    meta.selection.send_replace(None);
    meta.health.send_replace(crate::entity::Health::None);
    meta.state.send_replace(State::Banished);
    tracing::info!(%name, deps = deps.len(), "laid to rest");
    // The release: the cascading drops fire AFTER the mark lands — each
    // dep's watchdog sees `Banished` on its parent, never a half-state.
    // The handle itself leaves with its last holder's drop — the seat's
    // self-cleanup (the spawn wrapper) takes the map entry when this
    // task returns.
    drop(deps);
}

/// THE RESIZE DRIVE — the geometry fact landed on the watchable (the
/// verb wrote it, then sent the command): apply it. The comparison
/// against the parser's LIVE grid runs HERE — the separator's own write
/// rule: an unchanged write (or a burst coalescing into one command) is
/// SILENT — no boundary, no PTY poke, no SIGWINCH, no broadcast. Screen
/// truth FIRST (parsers before PTYs — bytes at the new size must land
/// in a parser that already fits), then the live child's PTY + SIGWINCH,
/// then the `Resized` broadcast — the IT-LANDED signal clients and E2Es
/// await. NO state change: a fresh attempt inherits the fact at
/// summon-time anyway.
fn drive_resize(grimoire: &Grimoire, name: &ProcessName, meta: &Arc<ProcessMetadata>) {
    let geometry = meta.geometry.borrow().clone();
    apply_geometry(grimoire, name, meta, &geometry);
}

/// One resize apply: the body the per-process geometry tasks used to
/// walk, now a drive of the watchdog.
/// The geometry application, shared by the drive (the living handle's
/// serialized path) and the unborn verb (the seatless node's inline
/// path — parser only, the pty comes at the raise).
pub(crate) fn apply_geometry(
    grimoire: &Grimoire,
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    geometry: &crate::wire::ScreenGeometry,
) {
    let Some(rows) = std::num::NonZeroU16::new(geometry.rows) else {
        return;
    };
    let Some(cols) = std::num::NonZeroU16::new(geometry.cols) else {
        return;
    };
    // THE comparison — the separator's own write rule, at the apply
    // site: the process's live grid is what "stored" means.
    if meta.screen.lock().screen().size() == (rows, cols) {
        return;
    }
    meta.resize_screen(rows, cols);
    // The live child: only a live attempt has a master to resize.
    let mut applied = false;
    if let Some(handle) = grimoire.handle(name)
        && matches!(
            *handle.state.subscribe().borrow(),
            State::Alive | State::Degraded
        )
    {
        let mut master = handle.master.lock();
        if let Some(master) = master.as_mut() {
            match master.resize(PtySize {
                rows: rows.get(),
                cols: cols.get(),
                pixel_width: 0,
                pixel_height: 0,
            }) {
                Ok(()) => {
                    // SIGWINCH to the child's own process group —
                    // spawn made it a session leader, so pgid ==
                    // pid; a corpse between the state read and
                    // here makes the signal a harmless ESRCH.
                    let pid = handle.pid.load(std::sync::atomic::Ordering::SeqCst);
                    if pid != 0 {
                        signal_group(pid, libc::SIGWINCH);
                    }
                    applied = true;
                }
                Err(err) => tracing::warn!("{name} refused the resize: {err}"),
            }
        }
    }
    let _ = grimoire.events.send(LifecycleEvent::Resized {
        process: name.clone(),
        rows: rows.get(),
        cols: cols.get(),
    });
    // The applied truth, in the boot line's own vocabulary.
    tracing::info!(
        screen = %format!("{}×{}", rows.get(), cols.get()),
        child = applied,
        "{name}'s geometry moved"
    );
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
/// REFUSAL TABLE (nothing reverts — dead is dead, the word names the
/// root cause):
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
///    fresh keep-alive; the REMOVED edges' refs stay held in the
///    frame, pruned only after the landing (their heralds must not
///    strike mid-walk). THE SWAP EXTRAS ride at this consumption: the
///    SAME-PRESET REJECT — the mark's preset against the frame's
///    birth-preset capture; equal, nothing would change, the prior
///    restores and NO walk runs — and the fresh body RE-DERIVES FOR
///    THE NAMED PRESET, the selection rewrite (the announce) landing
///    at the walk's entry.
/// 3. THE KILL-IF-LIVE: the current child dies BEFORE the gate, under
///    the SEATED birth grace (the death boundary's law — the seat
///    captured it before the apply voice's announce). A corpse takes
///    the quiet pass. THE PREVIOUSLY-PINNED STAGE ORDER.
/// 4. THE GATE: every direct dep `Alive`+healthy, the node's own mark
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
///    edges' refs dropped after the mark.
#[allow(clippy::too_many_arguments)]
async fn drive_restart(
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
            landing_meta.state.send_if_modified(|state| {
                if mark.holds(state) {
                    *state = w.clone();
                    true
                } else {
                    false
                }
            });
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
    *word.lock().expect("the landing word's lock") = Some(gate_refusal);

    // THE BIRTH GRACE rides the seat: the retiring attempt dies under
    // the grace it was born under — captured at the SEAT (the apply
    // voice's callside announce precedes the flip, so the selection at
    // consumption is no longer the birth truth for it; the swap voice's
    // announce lives below, after this capture either way).
    let birth_grace = plan.birth_grace;

    // THE FRESH BODY, per voice: the swap's extras land here — the
    // reject, then the named preset's body with its announce — and the
    // restart's re-derivation reads the synced view.
    let mut announced = false;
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
            *word.lock().expect("the landing word's lock") = Some(prior.clone());
            tracing::warn!(
                %name,
                preset = %target.as_str(),
                "the swap names a preset the view no longer holds — the prior restores"
            );
            return;
        };
        // THE ANNOUNCE, at the walk's entry (the user ruling: the
        // chosen preset is spoken the moment it is decided — the mark
        // named it on the wire, the selection now names the body).
        meta.selection.send_if_modified(|slot| {
            if slot.as_ref() != Some(&derived) {
                *slot = Some(derived.clone());
                true
            } else {
                false
            }
        });
        announced = true;
        derived
    } else {
        // THE RESTART VOICE: the selection is the birth truth; the
        // fresh body re-derives from the synced view ("restart it
        // manually" is how a post-apply config takes effect).
        let Some(birth) = meta.selection.borrow().clone() else {
            tracing::warn!(%name, "a restart mark without a selection — landing the refusal row");
            return;
        };
        meta.fresh_instruction(&birth)
    };
    let fresh_set: std::collections::HashSet<_> = fresh.depends_on.iter().cloned().collect();
    let retired: Vec<Arc<ProcessHandle>> = meta
        .deps
        .lock()
        .iter()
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
    let wired: Vec<Arc<ProcessHandle>> = if fresh.depends_on.is_empty() {
        Vec::new()
    } else {
        let mut kicks = tokio::task::JoinSet::new();
        for dep in &fresh.depends_on {
            let grimoire = Arc::clone(grimoire);
            let dep = dep.clone();
            kicks.spawn(async move {
                let acquired = grimoire.acquire(&dep).await;
                (dep, acquired)
            });
        }
        let mut landed: Vec<(ProcessName, Arc<ProcessHandle>)> = Vec::new();
        while let Some(joined) = kicks.join_next().await {
            let (dep, acquired) = joined.expect("the acquisition task never panics");
            match acquired {
                Some(handle) => landed.push((dep, handle)),
                // Nothing to kick: a corpse or a hold (the gate judges
                // it), a claim in flight (the gate waits it out). A
                // name the catalog never held is the gate-builder's
                // discovery below.
                None => tracing::debug!(
                    name = %name.as_str(),
                    dep = %dep.as_str(),
                    "nothing to kick — the gate judges or waits it out"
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
                    .map(|(_, handle)| Arc::clone(handle))
            })
            .collect()
    };
    *meta.deps.lock() = wired;
    // 3. THE KILL-IF-LIVE — the child dies BEFORE the gate (the
    //    previously-pinned stage order). A live attempt takes the
    //    ladder under the birth grace; a corpse takes the quiet pass.
    //    No death banner: the fresh attempt's raise banner IS the
    //    boundary.
    let was_live = matches!(prior, State::Alive | State::Degraded);
    if was_live && let Some(emitter) = &progress {
        emitter.waiting_kill();
    }
    let witnessed = child.is_some() || pump.is_some();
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

    // THE ANNOUNCE — between the death and the birth, the raise's own
    // words: clients see the new body exactly when the new attempt is
    // about to exist. (The swap voice announced at its entry — this
    // no-ops there, the slot already naming the fresh body.)
    if !announced {
        meta.selection.send_if_modified(|slot| {
            if slot.as_ref() != Some(&fresh) {
                *slot = Some(fresh.clone());
                true
            } else {
                false
            }
        });
    }

    // THE SWAP'S CLOSURE STAGE — the merged `waiting-new-deps`, spoken
    // after the kill (the previously-pinned shape: the old attempt is
    // down, the new closure proves itself before the fresh body
    // raises). The restart voice's stream stays as it was.
    if let (InFlight::Swap, Some(emitter), false) = (mark, &progress, fresh.depends_on.is_empty()) {
        emitter.waiting_new_deps();
    }

    // 4. THE GATE — the shared walk gate: every direct dep alive +
    //    healthy, the node's own mark re-checked each beat. A refusal
    //    lands the table's row (the seated word replays through the
    //    guard) and the removed edges prune only after the mark.
    match walk_gate(grimoire, name, meta, &fresh.depends_on, mark).await {
        GateVerdict::Opened => {}
        GateVerdict::Preempted => return,
        GateVerdict::Refused(_) => {
            drop(landing_guard);
            prune_retired(grimoire, name, retired);
            tracing::warn!(
                %name,
                "the walk's gate refused — the prior shape stands per the refusal table"
            );
            return;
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
    meta.state.send_if_modified(|state| {
        if mark.holds(state) {
            *state = State::Summoning;
            true
        } else {
            false
        }
    });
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
/// heralds must not strike a live walk). THE ATTRIBUTION rides the
/// registry's structural query: a sole-held dep gets its `Pruned`
/// announcement and the `dying` mark (its own watchdog walks the
/// ending); a co-held dep is only announced-worthy, never marked — its
/// ref elsewhere keeps it running.
fn prune_retired(grimoire: &Grimoire, name: &ProcessName, retired: Vec<Arc<ProcessHandle>>) {
    if retired.is_empty() {
        return;
    }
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
/// 3. THE GATE: the shared walk gate — every direct dep `Alive`+
///    healthy. A dep in a terminal state refuses NOW (the burn wave —
///    every ancestor's gate lands here too, the whole chain back to
///    `deps-failed` within one poll of the refusal); the window is
///    bounded by [`GATE_TIMEOUT`]. The node's own mark is re-checked
///    every beat: a kill in flight (the unpin's `dying` claim) aborts
///    the retry before any raise — the queued kill owns the flow.
/// 4. THE RAISE: the shared handle wait, then the shared dispatch —
///    the fresh body re-derives from the selection (the synced view
///    may have moved under the hold — a retry speaks new), the
///    deps-retry voice, the standard machinery. A raise failure lands
///    `crashed` — the preset kept, awaiting manual restart.
///
/// THE ALWAYS-LANDS WORD: the hold is the retry's landing, seated
/// before anything else — an unwind or a task-drop mid-gate replays it
/// through the guard; the happy path DISCHARGES it before the dispatch
/// (from there the raise owns the mark — `raise_attempt`'s guarded
/// `RetryingDeps → Rising` — and the replay must never fight it).
async fn drive_retry(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    grimoire: &Arc<Grimoire>,
    raise_in_flight: &mut Option<tokio::task::JoinHandle<()>>,
    birth_preset: &mut Option<crate::entity::PresetName>,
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
            landing_meta.state.send_if_modified(|state| {
                if matches!(state, State::RetryingDeps) {
                    *state = w.clone();
                    true
                } else {
                    false
                }
            });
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
    let wired: Vec<Arc<ProcessHandle>> = if fresh.depends_on.is_empty() {
        Vec::new()
    } else {
        let mut kicks = tokio::task::JoinSet::new();
        for dep in &fresh.depends_on {
            let grimoire = Arc::clone(grimoire);
            let dep = dep.clone();
            kicks.spawn(async move {
                let acquired = grimoire.acquire(&dep).await;
                (dep, acquired)
            });
        }
        let mut landed: Vec<(ProcessName, Arc<ProcessHandle>)> = Vec::new();
        while let Some(joined) = kicks.join_next().await {
            let (dep, acquired) = joined.expect("the acquisition task never panics");
            if acquired.is_none() {
                tracing::debug!(
                    name = %name.as_str(),
                    dep = %dep.as_str(),
                    "nothing to kick — the gate judges or waits it out"
                );
            }
            if let Some(handle) = acquired {
                landed.push((dep, handle));
            }
        }
        fresh
            .depends_on
            .iter()
            .filter_map(|dep| {
                landed
                    .iter()
                    .find(|(landed_name, _)| landed_name == dep)
                    .map(|(_, handle)| Arc::clone(handle))
            })
            .collect()
    };
    *meta.deps.lock() = wired;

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
            tracing::info!(%name, "the retry's gate refused — back to the hold");
            abort_retry(meta);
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

/// The retry's refusal path: the command mark reverts to the hold —
/// atomically, never overwriting a rival's `Dying`/`Banished` claim
/// (a kill in flight owns the state; the queued kill owns the flow).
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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;
    use std::time::Instant;

    use portable_pty::CommandBuilder;
    use portable_pty::PtySize;
    use portable_pty::native_pty_system;
    use tokio::sync::mpsc::UnboundedSender;

    use super::ChildGuard;
    use super::InFlight;
    use super::abort_retry;
    use super::consume_marks;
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

    /// A real registry housing `meta` — the watchdog consults it for
    /// prune attribution and materialization, so the fixture IS part
    /// of the test's meaning, not ceremony. Returned bare so a test can
    /// register extra processes before wrapping it.
    fn grimoire(meta: Arc<ProcessMetadata>) -> Grimoire {
        let grimoire = Grimoire {
            metadata: parking_lot::RwLock::new(HashMap::new()),
            handles: parking_lot::RwLock::new(HashMap::new()),
            pins: parking_lot::RwLock::new(Vec::new()),
            events: tokio::sync::broadcast::channel(64).0,
            boot_geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            watchdogs: parking_lot::Mutex::new(HashMap::new()),
            progress: parking_lot::Mutex::new(HashMap::new()),
            pending_raises: parking_lot::Mutex::new(HashMap::new()),
            pending_restarts: parking_lot::Mutex::new(HashMap::new()),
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

    fn instruction(cmd: &str) -> ProcessInstruction {
        ProcessInstruction {
            process: ProcessName::new(NAME),
            preset: PresetName::new("default"),
            cmd: cmd.to_string(),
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
        }
    }

    /// The watchdog's metadata: grace window short enough for fast
    /// tests; the preset's command exits instantly, so the birth raise
    /// (every seat's first wake) settles into a fast, deterministic
    /// corpse.
    fn metadata() -> Arc<ProcessMetadata> {
        let mut presets = HashMap::new();
        presets.insert(PresetName::new("default"), instruction("/usr/bin/true"));
        Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ))
    }

    /// The verb's shape in the fixtures: the CLAIM (`idle` →
    /// `summoning`) kick-starts the seat, and its drive raises — every
    /// adopt-based test runs on the settled corpse — the raise spoke
    /// its separator and its `crashed #1` banner before the test's
    /// choreography begins.
    async fn watcher(
        grimoire: &Arc<Grimoire>,
        meta: &Arc<ProcessMetadata>,
    ) -> (Arc<ProcessHandle>, UnboundedSender<WatchEvent>) {
        let name = ProcessName::new(NAME);
        // THE REGISTRY LAW'S STAGING: the birth token seats before the
        // mark (the waking drive's license) and the handle constructs at
        // the claim — this helper IS the claim, and the returned Arc is
        // the test's hold (the walk's life support; drop it and the
        // `dying` mark fires).
        grimoire.request_raise(&name);
        meta.state.send_replace(State::Summoning);
        grimoire.ensure_watchdog(&name, Arc::clone(meta));
        let keep = grimoire.ensure_handle(&name, &Arc::clone(meta));
        let tx = grimoire
            .watchdogs
            .lock()
            .get(&name)
            .expect("the seat")
            .cmd
            .clone();
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if matches!(
                *meta.state.borrow(),
                State::Crashed(_) | State::Alive | State::DepsFailed | State::Banished
            ) {
                return (keep, tx);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the birth raise never landed within 3s");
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

    /// THE RE-ENTRY GUARD under async, verified at the consumption
    /// cycle itself: a mark standing + the frame's `in_flight` seat
    /// means a raise was dispatched (or a drive is mid-gate) — every
    /// intervening wake must NOT re-drive (the flip leg would put a
    /// second cascade on the dep; the dispatch would double-spawn).
    /// The raise's handoff (`Rising`, raise_attempt's guarded flip on
    /// the blocking thread) is what clears the seat. One mark, one
    /// drive — for both marks.
    #[tokio::test]
    async fn one_mark_one_drive_the_in_flight_seat_holds_until_the_handoff() {
        let mut with_dep = instruction("/usr/bin/true");
        with_dep.depends_on = vec![ProcessName::new("dep")];
        let mut presets = HashMap::new();
        presets.insert(PresetName::new("default"), with_dep);
        let meta = Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        // A crashed dep: the observable wrong of a re-drive is the flip
        // leg pulling it into the cascade.
        let mut dep_presets = HashMap::new();
        dep_presets.insert(PresetName::new("default"), instruction("/usr/bin/true"));
        let dep_meta = Arc::new(ProcessMetadata::new(
            dep_presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        dep_meta
            .state
            .send_replace(State::Crashed(CrashReason::Exited(None)));
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        grimoire
            .metadata
            .write()
            .insert(ProcessName::new(NAME), Arc::clone(&meta));
        grimoire
            .metadata
            .write()
            .insert(ProcessName::new("dep"), Arc::clone(&dep_meta));
        let name = ProcessName::new(NAME);
        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel::<WatchEvent>();
        drop(cmd_tx); // no commands ever arrive — the wake is the mark's
        let mut child = ChildGuard(None);
        let mut pump = None;
        let mut raise = None;
        let mut birth = None;
        let mut state_rx = meta.state.subscribe();

        // THE RETRY MARK, mid-flight: the seat holds, nothing re-drives.
        meta.state.send_replace(State::RetryingDeps);
        state_rx.borrow_and_update();
        let mut in_flight = Some(InFlight::Retry);
        consume_marks(
            &mut state_rx,
            &mut cmd_rx,
            &mut in_flight,
            &name,
            &meta,
            &grimoire,
            &mut child,
            &mut pump,
            &mut raise,
            &mut birth,
        )
        .await;
        assert_eq!(in_flight, Some(InFlight::Retry), "the seat holds");
        assert!(
            matches!(*dep_meta.state.borrow(), State::Crashed(_)),
            "no re-drive ran the flip leg — the crashed dep was never pulled into a second cascade"
        );
        assert_eq!(
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "no raise ever dispatched behind the seat"
        );
        // THE HANDOFF: the raise's guarded flip lands — the cycle closes.
        meta.state.send_replace(State::Rising);
        consume_marks(
            &mut state_rx,
            &mut cmd_rx,
            &mut in_flight,
            &name,
            &meta,
            &grimoire,
            &mut child,
            &mut pump,
            &mut raise,
            &mut birth,
        )
        .await;
        assert_eq!(in_flight, None, "the handoff cleared the seat");

        // THE RESTART MARK, the same law: the seat holds through the
        // intervening wakes (the drive never ran — the seat consumption
        // in the grimoire is the proof), the handoff clears it.
        meta.state.send_replace(State::Restarting);
        state_rx.borrow_and_update();
        let mut in_flight = Some(InFlight::Restart);
        consume_marks(
            &mut state_rx,
            &mut cmd_rx,
            &mut in_flight,
            &name,
            &meta,
            &grimoire,
            &mut child,
            &mut pump,
            &mut raise,
            &mut birth,
        )
        .await;
        assert_eq!(in_flight, Some(InFlight::Restart), "the seat holds");
        assert!(
            grimoire.take_restart(&name).is_none(),
            "the plan was never consumed — the walk never ran"
        );
        assert_eq!(
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "no raise ever dispatched behind the seat"
        );
        // The restart's handoff is its own flip (`summoning`) — and with
        // the seat cleared, a SUMMONING without a birth token still
        // drives nothing.
        meta.state.send_replace(State::Summoning);
        consume_marks(
            &mut state_rx,
            &mut cmd_rx,
            &mut in_flight,
            &name,
            &meta,
            &grimoire,
            &mut child,
            &mut pump,
            &mut raise,
            &mut birth,
        )
        .await;
        assert_eq!(in_flight, None, "the handoff cleared the seat");
        assert_eq!(
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "a summoning with no birth token drives nothing"
        );
    }

    /// An `Adopt` payload the way the raise arm builds it: a real child
    /// on a real pty with a real pump ticket — plus the child's pid, so
    /// a test can probe its reap.
    fn adoptable(meta: &Arc<ProcessMetadata>, script: &str) -> (WatchEvent, u32) {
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
        let pid = child.process_id().expect("a spawned child has a pid");
        let reader = pair.master.try_clone_reader().expect("clone the reader");
        let pump =
            crate::supervisor::pump::start(&ProcessName::new(NAME), reader, Arc::clone(meta));
        (WatchEvent::Adopt { child, pump }, pid)
    }

    /// The plain text of the attempt's screen — what the wire would carry.
    fn screen_text(meta: &Arc<ProcessMetadata>) -> String {
        meta.screen.lock().screen().contents()
    }

    async fn wait_for_async(mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if predicate() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("predicate never held within 3s");
    }

    #[tokio::test]
    async fn a_clean_self_exit_lands_crashed_with_the_exit_code() {
        let meta = metadata();
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        let (event, _) = adoptable(&meta, "echo doomed-out; exit 7");
        tx.send(event).expect("watchdog alive");

        wait_for_async(|| matches!(*meta.state.borrow(), State::Crashed(_))).await;
        assert_eq!(
            *meta.state.borrow(),
            State::Crashed(crate::entity::CrashReason::Exited(Some(7))),
            "a clean exit carries its code"
        );

        // The death banner speaks the ending, BELOW the last child
        // byte — the pump drain before the banner is the ordering.
        wait_for_async(|| {
            let text = screen_text(&meta);
            match (
                text.find("doomed-out"),
                text.find("crashed #1 (exited (code 7))"),
            ) {
                (Some(out), Some(banner)) => out < banner,
                _ => false,
            }
        })
        .await;
    }

    #[tokio::test]
    async fn the_healthcheck_verdict_ends_a_live_attempt_as_a_corpse() {
        // The check never passed within its window: the evaluator's
        // verdict arrives at a RISING attempt — the checked attempt
        // waits there, since alive means ready and the check never
        // passed. The ladder ends it, the banner speaks the daemon's
        // own reason — `healthcheck-failed` — and the corpse keeps
        // everything a self-exit's corpse keeps: the selection (revive
        // target), the deps, the handle.
        let meta = metadata();
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        meta.selection.send_replace(Some(instruction("/bin/sh")));
        meta.health.send_replace(crate::entity::Health::Pending);
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        let (event, _) = adoptable(&meta, "trap '' TERM; while :; do :; done");
        tx.send(event).expect("watchdog alive");
        meta.state.send_replace(State::Rising);

        tx.send(WatchEvent::Healthcheck).expect("watchdog alive");
        wait_for_async(|| {
            matches!(
                *meta.state.borrow(),
                State::Crashed(crate::entity::CrashReason::HealthcheckFailed)
            )
        })
        .await;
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
        wait_for_async(|| screen_text(&meta).contains("crashed #1 (healthcheck-failed)")).await;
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

    #[tokio::test]
    async fn a_late_healthcheck_verdict_is_silent() {
        // The verdict only owns a LIVE attempt: if the poll already
        // reaped a self-exit, the ending is spoken — a second banner
        // would be noise (exactly one banner per death).
        let meta = metadata();
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        let (event, _) = adoptable(&meta, "exit 3");
        tx.send(event).expect("watchdog alive");

        wait_for_async(|| screen_text(&meta).contains("crashed #1 (exited (code 3))")).await;

        tx.send(WatchEvent::Healthcheck).expect("watchdog alive");
        tokio::time::sleep(Duration::from_millis(200)).await;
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

    #[tokio::test]
    async fn a_signal_death_is_crashed_without_a_code() {
        let meta = metadata();
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        // The child kills ITSELF with SIGKILL — the status reports the
        // signal, not a code.
        let (event, _) = adoptable(&meta, "kill -9 $$");
        tx.send(event).expect("watchdog alive");

        wait_for_async(|| {
            matches!(
                *meta.state.borrow(),
                State::Crashed(CrashReason::Exited(None))
            )
        })
        .await;
        wait_for_async(|| screen_text(&meta).contains("crashed #1 (killed by signal)")).await;
    }

    #[tokio::test]
    async fn kill_runs_the_ladder_and_banishes() {
        let meta = metadata();
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        // Adopt a child that would outlive the test un-killed.
        let (event, _) = adoptable(&meta, "sleep 30");
        tx.send(event).expect("watchdog alive");
        tokio::time::sleep(Duration::from_millis(200)).await;

        meta.state.send_replace(State::Alive);
        // THE KILL IS THE MARK: the state flip is the whole command.
        meta.state.send_replace(State::Dying);

        wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
        // The kill owns the ending and its banner speaks it — one
        // token for the whole unpin family.
        wait_for_async(|| screen_text(&meta).contains("stopped #1 (unpin)")).await;
    }

    #[tokio::test]
    async fn a_kill_of_a_corpse_takes_the_quiet_pass() {
        let meta = metadata();
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, _tx) = watcher(&grimoire, &meta).await;
        // The birth raise settled into a corpse; its ending was already
        // spoken by the death poll.
        wait_for_async(|| matches!(*meta.state.borrow(), State::Crashed(_))).await;

        meta.state.send_replace(State::Dying);
        wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
        // Exactly ONE banner per death: the quiet pass stays silent —
        // the corpse's ending was already spoken by the death poll. The
        // birth raise's separator is the only OTHER daemon line.
        let text = screen_text(&meta);
        assert!(
            !text.contains("stopped #"),
            "the quiet pass adds no banner: {text:?}"
        );
        assert_eq!(
            text.matches("crashed #1").count(),
            1,
            "one banner, the poll's: {text:?}"
        );
    }

    #[tokio::test]
    async fn a_self_exit_while_dying_leaves_the_ending_to_the_kill() {
        let meta = metadata();
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        // Adopted, then the kill lands while the child is still alive:
        // whether the ladder TERMs it or the child self-exits first, the
        // kill owns the ending — the poll must write NOTHING under
        // `Dying`, and exactly one banner speaks.
        let (event, _) = adoptable(&meta, "sleep 0.3");
        tx.send(event).expect("watchdog alive");
        tokio::time::sleep(Duration::from_millis(200)).await;

        meta.state.send_replace(State::Dying);
        wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let text = screen_text(&meta);
        assert!(
            text.contains("stopped #1 (unpin)"),
            "the kill's banner speaks the ending: {text:?}"
        );
        assert!(
            !text.contains("crashed #1 (exited (code 0))")
                && !text.contains("crashed #1 (killed by signal)"),
            "the poll stayed silent under `Dying` — one banner per death: {text:?}"
        );
    }

    #[tokio::test]
    async fn an_intentional_death_clears_the_selection() {
        let meta = metadata();
        meta.selection
            .send_replace(Some(instruction("/usr/bin/true")));
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        let (event, _) = adoptable(&meta, "sleep 30");
        tx.send(event).expect("watchdog alive");
        tokio::time::sleep(Duration::from_millis(200)).await;

        meta.state.send_replace(State::Alive);
        meta.state.send_replace(State::Dying);
        wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
        assert!(
            meta.selection.borrow().is_none(),
            "Banished clears the target"
        );
    }

    #[tokio::test]
    async fn a_dying_state_is_never_overwritten_back_to_crashed() {
        // Death racing a claim: the child dies while `Dying` — the kill
        // owns the ending; the wreckage must not resurrect as `Crashed`.
        let meta = metadata();
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        let (event, _) = adoptable(&meta, "sleep 0.4");
        tx.send(event).expect("watchdog alive");
        tokio::time::sleep(Duration::from_millis(200)).await; // adopted, alive

        meta.state.send_replace(State::Dying);
        wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
        assert_eq!(
            *meta.state.borrow(),
            State::Banished,
            "no Crashed resurrection after the Dying claim"
        );
        assert!(
            !screen_text(&meta).contains("crashed #1 (exited (code 0))"),
            "the poll wrote nothing under Dying: {text:?}",
            text = screen_text(&meta)
        );
    }

    #[tokio::test]
    async fn the_grace_ladder_escalates_to_sigkill() {
        // The group leader ignores SIGTERM and has no children that would
        // die on its behalf — only the SIGKILL escalation ends it.
        let meta = metadata();
        // The ladder reads the grace from the CURRENT selection (as the
        // raise path always guarantees one by kill time).
        meta.selection.send_replace(Some(instruction("/bin/true")));
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        let (event, _) = adoptable(&meta, "trap '' TERM; while :; do :; done");
        tx.send(event).expect("watchdog alive");
        tokio::time::sleep(Duration::from_millis(200)).await;

        meta.state.send_replace(State::Alive);
        let started = Instant::now();
        meta.state.send_replace(State::Dying);

        wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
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

    #[tokio::test]
    async fn the_watchdog_task_ends_after_banishing() {
        let meta = metadata();
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let name = ProcessName::new(NAME);
        // Settle the claim's raise first.
        let (_keep, _tx) = watcher(&grimoire, &meta).await;
        meta.state.send_replace(State::Dying);
        wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
        // THE LIFETIME LAW: the watchdog's seat leaves the map with the
        // banish that ended its handle — the task's own cleanup, not
        // the caller's.
        wait_for_async(|| grimoire.watchdogs.lock().get(&name).is_none()).await;
    }

    #[tokio::test]
    async fn a_retire_tears_down_the_attempt_but_keeps_the_watcher_parked() {
        // The restart rite: the attempt-scoped teardown replies and
        // RETURNS TO PARKED — no `Banished`, no selection clear — so the
        // same watchdog can adopt the fresh attempt.
        let meta = metadata();
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        let (event, _) = adoptable(&meta, "sleep 30");
        tx.send(event).expect("watchdog alive");
        tokio::time::sleep(Duration::from_millis(200)).await;
        meta.state.send_replace(State::Alive);

        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        tx.send(WatchEvent::Retire {
            reply: reply_tx,
            grace: None,
        })
        .expect("watchdog alive");
        tokio::time::timeout(Duration::from_secs(2), reply_rx)
            .await
            .expect("the retire reply arrived — the ladder already ran")
            .expect("the reply channel");

        assert_ne!(
            *meta.state.borrow(),
            State::Banished,
            "a retire never banishes"
        );

        // The same watchdog adopts a fresh attempt and keeps working.
        let (event, _) = adoptable(&meta, "exit 5");
        tx.send(event).expect("watchdog alive");
        wait_for_async(|| matches!(*meta.state.borrow(), State::Crashed(_))).await;
        assert_eq!(
            *meta.state.borrow(),
            State::Crashed(crate::entity::CrashReason::Exited(Some(5))),
            "death detection continues across the retire"
        );
    }

    // ---- the postmortem walk's PLACEMENT law ----
    // The walk fires at exactly the sites that speak death banners —
    // the poll's crashes, the kill drive, the healthcheck verdict — and
    // never at `Retire` (the fresh raise banner owns that boundary; the
    // poll already walked the corpse's death).

    /// A selection carrying one unflagged postmortem hook, so the
    /// units can watch the screen for the walk's separators.
    fn select_with_postmortem(meta: &Arc<ProcessMetadata>, script: &str) {
        let mut instruction = instruction("/usr/bin/true");
        instruction.postmortem = vec![HookScript {
            cmd: "/bin/sh".to_string(),
            args: vec![String::from("-c"), script.to_string()],
            ..HookScript::default()
        }];
        meta.selection.send_replace(Some(instruction));
    }

    #[tokio::test]
    async fn a_crash_walks_the_postmortem_liturgy_after_its_banner() {
        let meta = metadata();
        select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        let (event, _) = adoptable(&meta, "exit 7");
        tx.send(event).expect("watchdog alive");

        wait_for_async(|| matches!(*meta.state.borrow(), State::Crashed(_))).await;
        wait_for_async(|| screen_text(&meta).contains("POSTMORTEM-SPOKEN")).await;
        wait_for_async(|| screen_text(&meta).contains("postmortem #1 ok")).await;
        let text = screen_text(&meta);
        let banner = text.find("crashed #1").expect("the death banner");
        let walk = text.find("postmortem #1:").expect("the walk separator");
        let ok = text.find("postmortem #1 ok").expect("the ok separator");
        assert!(
            banner < walk && walk < ok,
            "banner, then the walk, then its ok: {text:?}"
        );
    }

    #[tokio::test]
    async fn a_kill_walks_the_postmortem_liturgy_inside_the_settle() {
        // The kill owns the ending: its banner, then the walk, THEN
        // `Banished` — so whatever waits for at-rest (the shutdown
        // settle) waits for the walk, and the snapshots carry its
        // lines.
        let meta = metadata();
        select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        let (event, _) = adoptable(&meta, "sleep 30");
        tx.send(event).expect("watchdog alive");
        tokio::time::sleep(Duration::from_millis(200)).await;

        meta.state.send_replace(State::Alive);
        meta.state.send_replace(State::Dying);
        wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
        // Banished implies the walk is done (banish runs after it).
        let text = screen_text(&meta);
        let banner = text.find("stopped #1 (unpin)").expect("the kill banner");
        let walk = text.find("postmortem #1:").expect("the walk separator");
        assert!(banner < walk, "banner, then the walk: {text:?}");
        assert!(text.contains("postmortem #1 ok"), "{text:?}");
    }

    #[tokio::test]
    async fn a_retire_speaks_no_postmortem_walk() {
        // A retire (restart / preset swap) is a transition, not a
        // death: no banner, no walk — the fresh attempt's raise banner
        // is the boundary.
        let meta = metadata();
        select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        let (event, _) = adoptable(&meta, "sleep 30");
        tx.send(event).expect("watchdog alive");
        tokio::time::sleep(Duration::from_millis(200)).await;
        meta.state.send_replace(State::Alive);

        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        tx.send(WatchEvent::Retire {
            reply: reply_tx,
            grace: None,
        })
        .expect("watchdog alive");
        tokio::time::timeout(Duration::from_secs(2), reply_rx)
            .await
            .expect("the retire reply arrived")
            .expect("the reply channel");
        tokio::time::sleep(Duration::from_millis(300)).await;

        assert!(
            !screen_text(&meta).contains("postmortem"),
            "a retire walks nothing: {text:?}",
            text = screen_text(&meta)
        );
    }

    #[tokio::test]
    async fn a_kill_of_a_corpse_adds_no_second_walk() {
        // The corpse's death was walked by the poll that spoke it; the
        // subsequent kill must not walk it again — exactly one walk per
        // witnessed death.
        let meta = metadata();
        select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, _tx) = watcher(&grimoire, &meta).await;
        let (event, _) = adoptable(&meta, "exit 3");
        grimoire
            .watchdogs
            .lock()
            .get(&ProcessName::new(NAME))
            .expect("the seat")
            .cmd
            .send(event)
            .expect("watchdog alive");
        wait_for_async(|| screen_text(&meta).contains("postmortem #1 ok")).await;

        meta.state.send_replace(State::Dying);
        wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            screen_text(&meta).matches("postmortem #1:").count(),
            1,
            "one walk, the poll's: {text:?}",
            text = screen_text(&meta)
        );
    }

    #[tokio::test]
    async fn the_healthcheck_verdict_walks_the_postmortem_liturgy() {
        // The daemon's own verdict is a witnessed death: banner, state
        // landed, then the walk.
        let meta = metadata();
        select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
        meta.health.send_replace(crate::entity::Health::Pending);
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&grimoire, &meta).await;
        let (event, _) = adoptable(&meta, "trap '' TERM; while :; do :; done");
        tx.send(event).expect("watchdog alive");
        meta.state.send_replace(State::Rising);

        tx.send(WatchEvent::Healthcheck).expect("watchdog alive");
        wait_for_async(|| {
            matches!(
                *meta.state.borrow(),
                State::Crashed(CrashReason::HealthcheckFailed)
            )
        })
        .await;
        wait_for_async(|| screen_text(&meta).contains("POSTMORTEM-SPOKEN")).await;
        let text = screen_text(&meta);
        let banner = text
            .find("crashed #1 (healthcheck-failed)")
            .expect("the verdict banner");
        let walk = text.find("postmortem #1:").expect("the walk separator");
        assert!(banner < walk, "banner, then the walk: {text:?}");
    }

    #[tokio::test]
    async fn a_pruned_sole_held_dep_is_attributed_on_the_hub() {
        // The cascade's victim: at banish, a dep the STRUCTURAL query says
        // is sole-held (no pin, no other live deps vec) gets a Pruned
        // event; a dep another registered process holds does not. The
        // second holder must be visible to the GRAPH — a bare extra Arc in
        // the test would be invisible to it, which is exactly the
        // strong-count-blindness this query buys. The keep-alive vecs
        // live on the catalog entries.
        fn bare_handle(name: &str) -> Arc<ProcessHandle> {
            Arc::new(ProcessHandle {
                name: ProcessName::new(name),
                state: tokio::sync::watch::channel(State::Alive).0,
                pid: std::sync::atomic::AtomicU32::new(0),
                spawned_at_ms: std::sync::atomic::AtomicU64::new(0),
                master: parking_lot::Mutex::new(None),
                kill_tx: tokio::sync::mpsc::unbounded_channel().0,
                state_lock: parking_lot::Mutex::new(()),
                probe: parking_lot::Mutex::new(None),
            })
        }

        let meta = metadata();
        let grimoire = grimoire(Arc::clone(&meta));
        let mut hub_rx = grimoire.events.subscribe();
        // `sole` travels into the metadata's keep-alive vec as the
        // registry's only known holder; `shared` is ALSO held by a
        // registered second process's deps vec.
        let sole = bare_handle("sole");
        let shared = bare_handle("shared");
        let other = bare_handle("other");
        let other_meta = Arc::new(ProcessMetadata::new(
            HashMap::new(),
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        *other_meta.deps.lock() = vec![Arc::clone(&shared)];
        grimoire
            .metadata
            .write()
            .insert(ProcessName::new("other"), Arc::clone(&other_meta));
        grimoire
            .handles
            .write()
            .insert(ProcessName::new("other"), Arc::downgrade(&other));
        let grimoire = Arc::new(grimoire);

        let name = ProcessName::new(NAME);
        grimoire.ensure_watchdog(&name, Arc::clone(&meta));
        let (_keep, _tx) = watcher(&grimoire, &meta).await; // settle the claim raise

        // Wire the keep-alive edges AFTER the settle — materialization
        // is the wiring point, and the birth raise owns it.
        *meta.deps.lock() = vec![sole, shared];
        meta.state.send_replace(State::Dying);

        wait_for_async(|| {
            hub_rx.try_recv().is_ok_and(|event| {
                matches!(event, LifecycleEvent::Pruned { ref name } if name.as_str() == "sole")
            })
        })
        .await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            !hub_rx
                .try_recv()
                .is_ok_and(|event| matches!(event, LifecycleEvent::Pruned { ref name } if name.as_str() == "shared")),
            "a dep with another STRUCTURAL holder is not pruned"
        );
        let _ = other;
    }

    // ---- the watchdog mono's own laws ----

    #[tokio::test]
    async fn dying_preempts_a_mid_gate_retry() {
        // The retry cascade's gate is the kill's inferior: a `dying`
        // claim landing mid-gate aborts the retry before any raise —
        // the queued kill owns the flow, and the unsatisfied dep was
        // never flipped into the cascade.
        let mut with_dep = instruction("/usr/bin/true");
        with_dep.depends_on = vec![ProcessName::new("dep")];
        let mut presets = HashMap::new();
        presets.insert(PresetName::new("default"), with_dep);
        let meta = Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        // A dep parked mid-gate forever: THE ACQUISITION kicks it (its
        // own watchdog claims, constructs, raises), and its check pends
        // on a pattern that never lands (a 30s window the test never
        // waits out) — the attempt sits `rising`/pending, so the root's
        // gate holds unsatisfied-but-never-terminal.
        let mut parked = instruction("/bin/sh");
        parked.args = vec![String::from("-c"), String::from("sleep 30")];
        parked.process = ProcessName::new("dep");
        parked.check = Some(crate::entity::Check::Log {
            pattern: String::from("never-lands-anywhere"),
            timeout: Some(std::time::Duration::from_secs(30)),
        });
        let mut dep_presets = HashMap::new();
        dep_presets.insert(PresetName::new("default"), parked);
        let dep_meta = Arc::new(ProcessMetadata::new(
            dep_presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        grimoire
            .metadata
            .write()
            .insert(ProcessName::new("dep"), Arc::clone(&dep_meta));

        // THE BIRTH RAISE drives into its gate and HOLDS there (the dep
        // never satisfies): the state stands `summoning`, the mark is
        // being driven.
        let name = ProcessName::new(NAME);
        let _token = grimoire.request_raise(&name);
        meta.state.send_replace(State::Summoning);
        grimoire.ensure_watchdog(&name, Arc::clone(&meta));
        let _keep = grimoire.ensure_handle(&name, &meta);
        let tx = grimoire
            .watchdogs
            .lock()
            .get(&name)
            .expect("the seat")
            .cmd
            .clone();
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(
            *meta.state.borrow(),
            State::Summoning,
            "the birth gate is holding on the parked dep"
        );
        // THE ACQUISITION KICKED the dep: its own watchdog claimed,
        // constructed, and raised it — the attempt parks `rising` under
        // its never-landing check, and the keep-alive edge wired at
        // acquisition (the catalog entry's vec holds the dep's Arc).
        wait_for_async(|| matches!(*dep_meta.state.borrow(), State::Rising | State::Summoning))
            .await;
        assert_eq!(
            meta.deps.lock().len(),
            1,
            "the edge wired at acquisition — the dep is held from the first beat"
        );

        // THE COMMAND: the retry mark flips mid-gate — the birth gate
        // yields (its re-check reads the mark) and the retry's own gate
        // waits on the same parked dep.
        meta.state.send_replace(State::RetryingDeps);
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(
            !matches!(*dep_meta.state.borrow(), State::RetryingDeps),
            "an unsatisfied-but-not-terminal dep is never flipped: {:?}",
            *dep_meta.state.borrow()
        );
        assert_eq!(
            *meta.state.borrow(),
            State::RetryingDeps,
            "the retry's gate is holding — no terminal dep to fail fast on"
        );

        // THE PREEMPTION: the kill lands mid-gate — and the CASCADE
        // proves itself: the root's banish drains the wired vec, the
        // dep's last ref drops, its `dying` mark fires, and its own
        // watchdog reaps the parked attempt down to `banished`.
        meta.state.send_replace(State::Dying);
        wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
        wait_for_async(|| matches!(*dep_meta.state.borrow(), State::Banished)).await;
        assert_eq!(
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "no raise ever executed — the birth gate and the retry gate both held, and the kill took the flow"
        );
        assert!(
            !screen_text(&meta).contains("spawn #"),
            "no attempt spoke: {text:?}",
            text = screen_text(&meta)
        );
        let _ = tx;
    }

    /// THE REFUSAL TABLE, the live row: a live prior whose dep-gate
    /// refuses lands `deps-failed` — the node was KILLED by its own
    /// walk (stage 3 precedes the gate), the fresh closure stays wired
    /// (the failed dep included), and the retry cascade is the way
    /// out. No raise ever spoke.
    #[tokio::test]
    async fn a_live_bounce_over_a_dead_dep_lands_the_hold() {
        let mut with_dep = instruction("/usr/bin/true");
        with_dep.depends_on = vec![ProcessName::new("dep")];
        let mut presets = HashMap::new();
        presets.insert(PresetName::new("default"), with_dep);
        let meta = Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        // The dep is a CORPSE: the gate refuses fast, no window burned.
        let dep_meta = Arc::new(ProcessMetadata::new(
            {
                let mut presets = HashMap::new();
                presets.insert(PresetName::new("default"), instruction("/usr/bin/true"));
                presets
            },
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        // THE CORPSE'S OWN HANDLE: retained through the failed shape —
        // the acquisition upgrades it (never a re-claim) and the
        // keep-alive wires the failed dep itself.
        dep_meta.state.send_replace(State::Summoning);
        grimoire.ensure_watchdog(&ProcessName::new("dep"), Arc::clone(&dep_meta));
        let _keep_dep = grimoire.ensure_handle(&ProcessName::new("dep"), &dep_meta);
        dep_meta
            .state
            .send_replace(State::Crashed(CrashReason::Exited(Some(1))));
        grimoire
            .metadata
            .write()
            .insert(ProcessName::new("dep"), Arc::clone(&dep_meta));
        // THE VERB'S SHAPE: seat the plan, flip `restarting`.
        grimoire.seat_restart(
            &ProcessName::new(NAME),
            Arc::new(crate::supervisor::grimoire::RestartPlan {
                prior: State::Alive,
                reason: crate::supervisor::spawn::RaiseReason::ManualRestart,
                birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
            }),
        );
        // THE CONSTRUCT LAW: the claim (summoning) precedes the
        // construct — then the settled world the verb classified
        // returns before the mark lands.
        meta.state.send_replace(State::Summoning);
        grimoire.ensure_watchdog(&ProcessName::new(NAME), Arc::clone(&meta));
        // THE KEEP-ALIVE: the test holds the claim's Arc — a dropped
        // strong ref fires `dying` and the weak dies under the walk.
        let _keep_handle = grimoire.ensure_handle(&ProcessName::new(NAME), &meta);
        // THE SETTLED WORLD: a restarted node always carries its
        // selection (retained through every failed shape).
        meta.selection
            .send_replace(Some(instruction("/usr/bin/true")));
        meta.state.send_replace(State::Alive);
        let tx = grimoire
            .watchdogs
            .lock()
            .get(&ProcessName::new(NAME))
            .expect("the seat")
            .cmd
            .clone();
        meta.state.send_replace(State::Restarting);

        wait_for_async(|| matches!(*meta.state.borrow(), State::DepsFailed)).await;
        assert_eq!(
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "the walk killed the live attempt and never raised — the hold is the landing"
        );
        assert_eq!(
            meta.deps.lock().len(),
            1,
            "the fresh closure stays wired — the failed dep included"
        );
        assert!(
            !screen_text(&meta).contains("spawn #"),
            "no attempt spoke: {text:?}",
            text = screen_text(&meta)
        );
        let _ = tx;
    }

    /// THE REFUSAL TABLE, the corpse row: a corpse prior whose dep-gate
    /// refuses STANDS a corpse — `crashed(restart-failed)`, the
    /// revivable shape. The quiet pass took nothing (no child was in
    /// the frame to kill).
    #[tokio::test]
    async fn a_corpse_restart_over_a_dead_dep_stands_restart_failed() {
        let mut with_dep = instruction("/usr/bin/true");
        with_dep.depends_on = vec![ProcessName::new("dep")];
        let mut presets = HashMap::new();
        presets.insert(PresetName::new("default"), with_dep);
        let meta = Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let dep_meta = Arc::new(ProcessMetadata::new(
            {
                let mut presets = HashMap::new();
                presets.insert(PresetName::new("default"), instruction("/usr/bin/true"));
                presets
            },
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        dep_meta
            .state
            .send_replace(State::Crashed(CrashReason::Exited(Some(1))));
        grimoire
            .metadata
            .write()
            .insert(ProcessName::new("dep"), Arc::clone(&dep_meta));
        grimoire.seat_restart(
            &ProcessName::new(NAME),
            Arc::new(crate::supervisor::grimoire::RestartPlan {
                prior: State::Crashed(CrashReason::Exited(Some(9))),
                reason: crate::supervisor::spawn::RaiseReason::Revive,
                birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
            }),
        );
        meta.state.send_replace(State::Summoning);
        grimoire.ensure_watchdog(&ProcessName::new(NAME), Arc::clone(&meta));
        // THE KEEP-ALIVE: the test holds the claim's Arc — a dropped
        // strong ref fires `dying` and the weak dies under the walk.
        let _keep_handle = grimoire.ensure_handle(&ProcessName::new(NAME), &meta);
        // THE SETTLED WORLD: a restarted node always carries its
        // selection (retained through every failed shape).
        meta.selection
            .send_replace(Some(instruction("/usr/bin/true")));
        meta.state
            .send_replace(State::Crashed(CrashReason::Exited(Some(9))));
        let tx = grimoire
            .watchdogs
            .lock()
            .get(&ProcessName::new(NAME))
            .expect("the seat")
            .cmd
            .clone();
        meta.state.send_replace(State::Restarting);

        wait_for_async(|| {
            matches!(
                *meta.state.borrow(),
                State::Crashed(CrashReason::RestartFailed)
            )
        })
        .await;
        assert_eq!(
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "the corpse row never raises"
        );
        let _ = tx;
    }

    /// THE REFUSAL TABLE, the spawn row: the gate opens (no deps) and
    /// the raise fails — every prior lands `crashed(spawn-failed)`,
    /// the attempt counter speaks the raise that was attempted.
    #[tokio::test]
    async fn a_spawn_failure_lands_the_spawn_row() {
        let mut presets = HashMap::new();
        presets.insert(
            PresetName::new("default"),
            instruction("/nonexistent/binary"),
        );
        let meta = Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        grimoire.seat_restart(
            &ProcessName::new(NAME),
            Arc::new(crate::supervisor::grimoire::RestartPlan {
                prior: State::Alive,
                reason: crate::supervisor::spawn::RaiseReason::ManualRestart,
                birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
            }),
        );
        // THE CONSTRUCT LAW: the claim (summoning) precedes the
        // construct — then the settled world the verb classified
        // returns before the mark lands.
        meta.state.send_replace(State::Summoning);
        grimoire.ensure_watchdog(&ProcessName::new(NAME), Arc::clone(&meta));
        // THE KEEP-ALIVE: the test holds the claim's Arc — a dropped
        // strong ref fires `dying` and the weak dies under the walk.
        let _keep_handle = grimoire.ensure_handle(&ProcessName::new(NAME), &meta);
        // THE SETTLED WORLD: a restarted node always carries its
        // selection (retained through every failed shape).
        meta.selection
            .send_replace(Some(instruction("/nonexistent/binary")));
        meta.state.send_replace(State::Alive);
        let tx = grimoire
            .watchdogs
            .lock()
            .get(&ProcessName::new(NAME))
            .expect("the seat")
            .cmd
            .clone();
        meta.state.send_replace(State::Restarting);

        wait_for_async(|| {
            matches!(
                *meta.state.borrow(),
                State::Crashed(CrashReason::SpawnFailed)
            )
        })
        .await;
        assert_eq!(
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "the attempt never lived — the counter counts lived attempts only"
        );
        let _ = tx;
    }

    /// THE GATE'S SELF-SEQUENCING: a dep mid-`restarting` (a rival
    /// walk owns it) is unsatisfied-but-never-terminal — the
    /// dependent's gate WAITS OUT the dep's real verdict instead of
    /// failing fast on the mark, and the walk never flips the dep
    /// (the restart's dep policy: gate current health, never flip).
    #[tokio::test]
    async fn the_gate_waits_a_restarting_dep_s_real_verdict() {
        let mut with_dep = instruction("/usr/bin/true");
        with_dep.depends_on = vec![ProcessName::new("dep")];
        let mut presets = HashMap::new();
        presets.insert(PresetName::new("default"), with_dep);
        let meta = Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let dep_meta = Arc::new(ProcessMetadata::new(
            {
                let mut presets = HashMap::new();
                presets.insert(PresetName::new("default"), instruction("/usr/bin/true"));
                presets
            },
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        // The dep mid-`restarting` — a rival walk's command mark.
        dep_meta.state.send_replace(State::Restarting);
        grimoire
            .metadata
            .write()
            .insert(ProcessName::new("dep"), Arc::clone(&dep_meta));
        grimoire.seat_restart(
            &ProcessName::new(NAME),
            Arc::new(crate::supervisor::grimoire::RestartPlan {
                prior: State::Alive,
                reason: crate::supervisor::spawn::RaiseReason::ManualRestart,
                birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
            }),
        );
        // THE CONSTRUCT LAW: the claim (summoning) precedes the
        // construct — then the settled world the verb classified
        // returns before the mark lands.
        meta.state.send_replace(State::Summoning);
        grimoire.ensure_watchdog(&ProcessName::new(NAME), Arc::clone(&meta));
        // THE KEEP-ALIVE: the test holds the claim's Arc — a dropped
        // strong ref fires `dying` and the weak dies under the walk.
        let _keep_handle = grimoire.ensure_handle(&ProcessName::new(NAME), &meta);
        // THE SETTLED WORLD: a restarted node always carries its
        // selection (retained through every failed shape).
        meta.selection
            .send_replace(Some(instruction("/usr/bin/true")));
        meta.state.send_replace(State::Alive);
        let tx = grimoire
            .watchdogs
            .lock()
            .get(&ProcessName::new(NAME))
            .expect("the seat")
            .cmd
            .clone();
        meta.state.send_replace(State::Restarting);

        // The gate holds while the dep's mark stands (no fail-fast).
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            *meta.state.borrow(),
            State::Restarting,
            "a restarting dep is unsatisfied-but-never-terminal — the gate waits"
        );
        assert!(
            !matches!(*dep_meta.state.borrow(), State::RetryingDeps),
            "the restart's dep policy never flips a dep"
        );

        // THE DEP'S REAL VERDICT: the rival walk lands alive — the
        // gate opens and this walk raises.
        dep_meta.state.send_replace(State::Alive);
        wait_for_async(|| matches!(*meta.state.borrow(), State::Alive)).await;
        assert_eq!(
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            1,
            "the walk raised after the dep's real verdict"
        );
        let _ = tx;
    }

    #[tokio::test]
    async fn the_no_orphan_guard_reaps_an_abandoned_child() {
        // THE NO-ORPHAN LAW: the child lives in a guard whose Drop kills
        // the group and reaps — aborting the task mid-flight (a runtime
        // collapse, a cancelled drive) can never orphan a child.
        let meta = metadata();
        let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
        let name = ProcessName::new(NAME);
        let _token = grimoire.request_raise(&name);
        meta.state.send_replace(State::Summoning);
        grimoire.ensure_watchdog(&name, Arc::clone(&meta));
        let _keep = grimoire.ensure_handle(&name, &meta);
        let tx = grimoire
            .watchdogs
            .lock()
            .get(&name)
            .expect("the seat")
            .cmd
            .clone();
        // Settle the birth raise on THIS task.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline
            && !matches!(*meta.state.borrow(), State::Crashed(_) | State::Alive)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        let (event, pid) = adoptable(&meta, "sleep 30");
        tx.send(event).expect("watchdog alive");
        tokio::time::sleep(Duration::from_millis(200)).await;

        // THE ABORT: the frame drops — the guard fires.
        let seat = grimoire
            .watchdogs
            .lock()
            .remove(&name)
            .expect("the seat for the abort");
        seat.task.abort();
        wait_for_async(|| !crate::util::signal::pid_alive(pid)).await;
    }

    #[tokio::test]
    async fn the_birth_raise_lands_alive_and_announces_its_body() {
        // THE BIRTH LAW: the constructor claims `summoning`; the
        // watchdog's first wake derives the default-pin body, announces
        // it through the selection, and raises — the state IS the
        // outcome, and the handle exists from here on.
        let mut presets = HashMap::new();
        let mut sleeper = instruction("/bin/sh");
        sleeper.args = vec![String::from("-c"), String::from("sleep 30")];
        presets.insert(PresetName::new("default"), sleeper);
        let meta = Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        let registry = Arc::new(grimoire(Arc::clone(&meta)));
        let name = ProcessName::new(NAME);

        assert!(meta.selection.borrow().is_none(), "no body yet");
        let (_keep, _tx) = watcher(&registry, &meta).await; // the claim, held
        let _ = _tx;

        assert_eq!(*meta.state.borrow(), State::Alive, "the first raise");
        let handle = registry
            .handle(&name)
            .expect("the claim constructed the handle");
        assert!(
            handle.pid.load(std::sync::atomic::Ordering::Acquire) > 0,
            "a live child"
        );
        let selection = meta.selection.borrow().clone().expect("announced");
        assert_eq!(selection.preset.as_str(), "default");
        assert_eq!(
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            1,
            "the birth raise was attempt #1"
        );
        assert!(screen_text(&meta).contains("spawn #1 (spawn)"));
        // The keep-alive edge set wires at materialization (none here).
        assert!(meta.deps.lock().is_empty());
    }

    #[tokio::test]
    async fn a_birth_gate_refusal_lands_the_initial_hold() {
        // The raise's gate refuses on a terminal dep: the initial-raise
        // hold — the claim's handle keeps its closure's deps wired
        // (the keep-alive, the failed dep included), the state marks
        // `deps-failed`, and nothing reverts.
        let dep_meta = Arc::new(ProcessMetadata::new(
            HashMap::new(),
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        dep_meta
            .state
            .send_replace(State::Crashed(CrashReason::Exited(Some(1))));
        let dep_handle = Arc::new(ProcessHandle {
            name: ProcessName::new("ghost-dep"),
            state: dep_meta.state.clone(),
            pid: std::sync::atomic::AtomicU32::new(0),
            spawned_at_ms: std::sync::atomic::AtomicU64::new(0),
            master: parking_lot::Mutex::new(None),
            kill_tx: tokio::sync::mpsc::unbounded_channel().0,
            state_lock: parking_lot::Mutex::new(()),
            probe: parking_lot::Mutex::new(None),
        });
        // The birth body declares the dep edge.
        let mut with_dep = instruction("/usr/bin/true");
        with_dep.depends_on = vec![ProcessName::new("ghost-dep")];
        let mut presets = HashMap::new();
        presets.insert(PresetName::new("default"), with_dep);
        let meta = Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ));
        let registry = Arc::new(grimoire(Arc::clone(&meta)));
        registry
            .metadata
            .write()
            .insert(ProcessName::new("ghost-dep"), Arc::clone(&dep_meta));
        registry
            .handles
            .write()
            .insert(ProcessName::new("ghost-dep"), Arc::downgrade(&dep_handle));
        let name = ProcessName::new(NAME);

        // THE REGISTRY LAW'S STAGING: token, mark, seat, construct —
        // the test holds the claim's Arc across the whole drive.
        let _token = registry.request_raise(&name);
        meta.state.send_replace(State::Summoning);
        registry.ensure_watchdog(&name, Arc::clone(&meta));
        let _keep = registry.ensure_handle(&name, &meta);
        wait_for_async(|| matches!(*meta.state.borrow(), State::DepsFailed)).await;

        let handle = registry
            .handle(&name)
            .expect("the hold keeps the claim's handle");
        assert_eq!(
            meta.deps.lock().len(),
            1,
            "the hold keeps its closure — the failed dep included"
        );
        let _ = handle;
        assert!(
            !screen_text(&meta).contains("spawn #1"),
            "no attempt ever executed: {text:?}",
            text = screen_text(&meta)
        );
    }

    #[tokio::test]
    async fn a_resize_command_lands_the_screen_truth_and_broadcast() {
        // The verb writes the geometry fact, then sends the command; the
        // drive applies it — screen first, then the `Resized` broadcast.
        // No live attempt: no PTY to poke.
        let meta = metadata();
        let registry = Arc::new(grimoire(Arc::clone(&meta)));
        let (_keep, tx) = watcher(&registry, &meta).await;
        let mut events = registry.events.subscribe();
        // Drain the birth raise's chatter.
        tokio::time::sleep(Duration::from_millis(50)).await;

        meta.geometry.send_replace(crate::wire::ScreenGeometry {
            rows: 30,
            cols: 100,
            scrollback: 1000,
        });
        tx.send(WatchEvent::Resize).expect("watchdog alive");

        wait_for_async(|| {
            meta.screen.lock().screen().size()
                == (
                    std::num::NonZeroU16::new(30).unwrap(),
                    std::num::NonZeroU16::new(100).unwrap(),
                )
        })
        .await;
        let mut resized = None;
        let deadline = Instant::now() + Duration::from_secs(2);
        while resized.is_none() && Instant::now() < deadline {
            if let Ok(event) = events.try_recv()
                && let LifecycleEvent::Resized { .. } = event
            {
                resized = Some(event);
            } else if events.is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        assert!(
            matches!(
                resized,
                Some(LifecycleEvent::Resized { ref process, rows: 30, cols: 100 })
                    if process == &ProcessName::new(NAME)
            ),
            "the broadcast names the moved process: {resized:?}"
        );
        assert!(
            screen_text(&meta).contains("resized to 30×100"),
            "the boundary speaks on the new grid"
        );

        // THE SILENT NO-OP: the same geometry again — the drive's
        // comparison fires nothing.
        tx.send(WatchEvent::Resize).expect("watchdog alive");
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut spoke = false;
        while let Ok(event) = events.try_recv() {
            if matches!(event, LifecycleEvent::Resized { .. }) {
                spoke = true;
            }
        }
        assert!(
            !spoke,
            "an unchanged write fires nothing — no boundary, no broadcast"
        );
    }
}
