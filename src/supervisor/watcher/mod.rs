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
//! kill-owned endings, and `Resize` stays silent (the boundary's own
//! line already spoke; a transition — restart, preset swap — is owned
//! by its drive and speaks no death banner at all: the fresh attempt's
//! raise banner is the boundary).
//!
//! And each witnessed death is WALKED: the dead attempt's `postmortem`
//! hooks run right after the banner they belong to (the
//! same sites, the same once-per-death partition; a transition speaks
//! no banner AND walks nothing). The kill drive's walk runs BEFORE
//! `banish` — the selection is still the dead attempt's, and the
//! settle (which waits for `Banished` everywhere) therefore waits for
//! the walk: hooks are inside the settle, so shutdown snapshots carry
//! their lines. A walk's failure warns and continues — it never moves
//! the state.

mod death;
mod dep;
mod kill;
mod raise;
mod resize;
mod retry;
mod walk;

pub(crate) use resize::apply_geometry;

use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use portable_pty::Child;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::watch;

use crate::entity::AttemptPump;
use crate::entity::CrashReason;
use crate::entity::DeathReason;
use crate::entity::DegradedReason;
use crate::entity::Health;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::entity::WatchEvent;
use crate::supervisor::grimoire::Grimoire;
use crate::supervisor::hooks::run_postmortem;
use crate::supervisor::spawn::write_death_banner;
use crate::util::signal::signal_group;

use death::detect_death;
use kill::drive_kill;
use kill::teardown;
use raise::drive_raise;
use resize::drive_resize;
use retry::drive_retry;
use walk::drive_restart;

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
///
/// THE DEPENDENCY WATCH rides this frame: a companion task (born
/// here, buried here — the death watch's sender drops when the body
/// below returns) holds the dep subscriptions and forwards resolved
/// `DependencyLost`/`DependencyRecovered` commands into the same
/// channel the body drains — every dependency verdict writes IN this
/// task's frame, serialized behind every other drive (the task is
/// the mutex).
pub async fn run(
    name: ProcessName,
    meta: Arc<ProcessMetadata>,
    mut cmd_rx: UnboundedReceiver<WatchEvent>,
    cmd_tx: UnboundedSender<WatchEvent>,
    grimoire: Arc<Grimoire>,
) {
    let (death_tx, death_rx) = watch::channel(());
    let dep_watch = tokio::spawn(dep::run(
        name.clone(),
        Arc::clone(&meta),
        Arc::clone(&grimoire),
        cmd_tx,
        death_rx,
    ));
    drive(name, meta, &mut cmd_rx, grimoire).await;
    drop(death_tx);
    let _ = dep_watch.await;
}

/// The watchdog's body — every drive, every gate verdict. Wrapped by
/// [`run`] so the dependency watch's lifetime is exactly this body's.
async fn drive(
    name: ProcessName,
    meta: Arc<ProcessMetadata>,
    cmd_rx: &mut UnboundedReceiver<WatchEvent>,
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
        cmd_rx,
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
                        if !grimoire.is_swap_shielded(&name) {
                            drop(meta.release_deferred_holds());
                        }
                        tracing::warn!(
                            %name,
                            "the readiness check never passed — the attempt is a corpse"
                        );
                        // The walk: after the banner, after the state has
                        // landed — nothing a hook does can move the verdict.
                        // THE BASE (122): the daemon env (inherited, then
                        // the server layer) resolved fresh for this walk;
                        // a failed layer speaks the walk's own ending —
                        // the walk is skipped, warned, and the corpse
                        // stands as any self-exit's (revivable).
                        match crate::supervisor::spawn::daemon_env() {
                            Ok(daemon_env) => {
                                let daemon_cwd = std::env::current_dir().ok();
                                run_postmortem(
                                    &name,
                                    &meta,
                                    meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
                                    DeathReason::Crashed(CrashReason::HealthcheckFailed),
                                    &daemon_env,
                                    daemon_cwd.as_deref(),
                                );
                            }
                            Err(error) => {
                                meta.write_banner(&format!("postmortem failed ({error})"));
                                tracing::warn!(
                                    %name,
                                    "the daemon env layer failed to resolve — \
                                     the postmortem walk is skipped: {error}"
                                );
                            }
                        }
                        // NO banish, NO selection clear: a corpse like any
                        // self-exit — revivable, its deps held, its
                        // dependents degraded by their own dependency
                        // watches. The loop parks, awaiting a revive or
                        // the final drop.
                    }
                    WatchEvent::Resize => {
                        // The geometry fact landed (the verb wrote it):
                        // screen truth first, the live PTY + SIGWINCH when
                        // an attempt is live, the `Resized` broadcast.
                        // Fire-and-forget — no state change, no banner
                        // beyond the resize boundary itself.
                        drive_resize(&grimoire, &name, &meta);
                    }
                    WatchEvent::DependencyLost { lost } => {
                        // THE DEPENDENCY WATCH'S LANDING (the old relay
                        // herald, rehomed into this frame): a direct dep
                        // of the active selection died. A LIVE self rides
                        // `Degraded(Dependency)` — the check-degraded
                        // cause OVERWRITES to Dependency (exactly the old
                        // crash did); every command state is untouched
                        // (the gate owns those); a replay of the
                        // already-Dependency mark bumps nothing
                        // (send_if_modified + the strict guard — the
                        // ghost-notify law). No banner speaks: degraded
                        // is not death. The SSE relay picks the landing
                        // off the same state watch.
                        let landed = meta.state.send_if_modified(|state| {
                            if matches!(
                                state,
                                State::Alive | State::Degraded(DegradedReason::Check)
                            ) {
                                *state = State::Degraded(DegradedReason::Dependency);
                                true
                            } else {
                                false
                            }
                        });
                        if landed {
                            tracing::warn!(
                                %name,
                                lost = %lost.as_str(),
                                "degraded deps"
                            );
                        }
                    }
                    WatchEvent::DependencyRecovered => {
                        // THE DEPENDENCY WATCH'S RECOVERY: every direct
                        // dep of the active selection reads `Alive`
                        // again — the mark follows reality, flipping
                        // back with NO walk (the child never died; the
                        // no-auto-recovery rejection forbids
                        // resurrecting CORPSES, not un-marking the
                        // living). The landing reads the attempt's
                        // CURRENT health fact: a continuous check still
                        // failed lands `Degraded(Check)` (no flicker —
                        // the probe would only re-mark within one
                        // interval), anything else `Alive`. A replay
                        // against any other shape bumps nothing.
                        let landed = meta.state.send_if_modified(|state| {
                            if matches!(state, State::Degraded(DegradedReason::Dependency)) {
                                *state = if matches!(*meta.health.borrow(), Health::Failed) {
                                    State::Degraded(DegradedReason::Check)
                                } else {
                                    State::Alive
                                };
                                true
                            } else {
                                false
                            }
                        });
                        if landed {
                            tracing::info!(%name, "recovered — every dependency lives again");
                        }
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
                    cmd_rx,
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
                if matches!(*meta.state.borrow(), State::Crashed(_))
                    && !grimoire.is_swap_shielded(&name)
                {
                    drop(meta.release_deferred_holds());
                }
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
        grimoire.take_restart(name);
        grimoire.take_progress(name);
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
        // Release this node's own deferred-dep permits STRICTLY AFTER
        // `banish()` has flipped any solely-held deferred deps to
        // `Dying` (preventing mid-raise unpin from spuriously spawning a
        // solely-held deferred dep) while still unblocking any co-held
        // deferred dep shared with surviving pins.
        drop(meta.release_deferred_holds());
        grimoire.sweep_orphaned_deferred_holds();
        return true; // banished — the task's work is done
    }
    // SETTLED OUTCOME: as soon as this node lands Alive, Degraded,
    // Crashed, or DepsFailed (regardless of outcome), release every
    // deferred-dep permit it held so deferred deps waiting on it can
    // start. Guarded against the brief pre-flip swap shield.
    if matches!(
        state,
        State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed
    ) && !grimoire.is_swap_shielded(name)
    {
        drop(meta.release_deferred_holds());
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
        drive_retry(
            name,
            meta,
            grimoire,
            raise_in_flight,
            birth_preset,
            child,
            pump,
        )
        .await;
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

#[cfg(test)]
mod tests;
