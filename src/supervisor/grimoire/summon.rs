use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Weak;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use snafu::IntoError;

use super::Acquired;
use super::Grimoire;
use super::LANDING_LIMIT;
use super::Summoned;
use crate::entity::Check;
use crate::entity::CrashReason;
use crate::entity::ProcessHandle;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::entity::WatchEvent;
use crate::error::forest::ForestError;
use crate::error::forest::GateSnafu as ForestGateSnafu;
use crate::error::forest::SpawnSnafu;
use crate::error::forest::UnknownSnafu as ForestUnknownSnafu;
use crate::error::spawn::GateSnafu as SpawnGateSnafu;
use crate::error::spawn::LandedSnafu as SpawnLandedSnafu;
use crate::error::spawn::SpawnError;
use crate::error::spawn::UnknownSnafu as SpawnUnknownSnafu;
use crate::supervisor::file_watch;
use crate::supervisor::health::land_ready;
use crate::supervisor::hooks::HealthyHooks;
use crate::supervisor::progress::Emitter;
use crate::supervisor::spawn::RaiseReason;

impl Grimoire {
    /// Raise ONE process with the given instruction — the lifecycle
    /// under the lazy law: nothing exists until this call, whose claim
    /// (`Idle`/`Banished` → `Summoning`, atomically — concurrent summons
    /// see the other's `Summoning` and are refused) kick-starts the
    /// process's own watchdog. This call is the registry law's face:
    /// seat the watchdog, seat the birth token, flip the claim,
    /// CONSTRUCT the handle (the caller's Arc is the walk's life
    /// support — create, insert, THEN subscribe), and AWAIT the landing.
    /// An already-raising node (the birth mark's drive, or a rival's
    /// claim) is simply awaited; anything landed refuses.
    ///
    /// `Ok` hands back the handle ALWAYS: alive or corpse, the caller
    /// holds the strong Arc a pin keeps. Whether the attempt actually
    /// ran is [`Summoned::outcome`] (`Err` = the landing is a
    /// spawn-failed corpse; the state vocabulary carries the verdict).
    pub async fn summon(
        self: &Arc<Self>,
        name: &ProcessName,
        instruction: ProcessInstruction,
        _reason: RaiseReason,
    ) -> Result<Summoned, SpawnError> {
        let meta = self
            .metadata(name)
            .ok_or_else(|| SpawnUnknownSnafu { name: name.clone() }.build())?;
        // Bound OUTSIDE the match: an edition-2024 match scrutinee's
        // temporaries (the watch's read guard among them) live until the
        // match ends, and the claim arm writes this very watch — the
        // guard must be gone by then.
        let prior_state = meta.state.borrow().clone();
        match prior_state {
            State::Idle | State::Banished => {
                // THE BIRTH TOKEN seats strictly before the flip (the
                // waking drive's license), the selection strictly before
                // any spawning begins; the claim's flip is the whole
                // command — the watchdog does the rest. A lost claim
                // (a rival's flip won) retracts OUR token only.
                let token = self.request_raise(name);
                meta.selection.send_replace(Some(instruction.clone()));
                if let Err(err) = claim_spawn(&meta, name) {
                    self.retract_raise(name, &token);
                    return Err(err);
                }
                self.ensure_watchdog(name, Arc::clone(&meta));
            }
            State::Summoning | State::Rising => {
                // A raise already in flight — the birth mark's drive or a
                // rival's. Await its landing; the announced selection
                // stands (the drive reads it). The seat must EXIST for
                // the mark to ever be consumed — a birth-claimed node in
                // a hand-built grimoire has none until this call.
                meta.selection.send_replace(Some(instruction.clone()));
                self.ensure_watchdog(name, Arc::clone(&meta));
            }
            state => {
                return SpawnGateSnafu {
                    name: name.clone(),
                    state,
                }
                .fail();
            }
        }
        let handle = self.ensure_handle(name, &meta);
        self.await_landing(name, &meta).await.map_err(|state| {
            SpawnGateSnafu {
                name: name.clone(),
                state,
            }
            .build()
        })?;
        let outcome = match meta.state.borrow().clone() {
            State::Alive | State::Degraded(_) | State::DepsFailed => Ok(()),
            State::Crashed(reason) => Err(SpawnLandedSnafu {
                name: name.clone(),
                reason,
            }
            .build()),
            state => {
                return SpawnGateSnafu {
                    name: name.clone(),
                    state,
                }
                .fail();
            }
        };
        Ok(Summoned { handle, outcome })
    }

    /// Await a raise's landing on the state watch — the shared flip-and-
    /// await tail for every callsite that claimed `summoning` (direct or
    /// by birth). Terminal-ish landings break; `Rising`/transient states
    /// keep waiting (a checked attempt sits `Rising` until its verdict).
    /// `Err` names a state that can never become a raise's landing (the
    /// watch's sender dropped, or the mark was consumed by a kill). The
    /// CALLER holds the handle (construct-at-claim) — nothing is fetched
    /// here; the state is the whole answer.
    async fn await_landing(
        &self,
        name: &ProcessName,
        meta: &Arc<ProcessMetadata>,
    ) -> Result<(), State> {
        let mut rx = meta.state.subscribe();
        let deadline = std::time::Instant::now() + LANDING_LIMIT;
        loop {
            let state = rx.borrow_and_update().clone();
            match state {
                State::Alive | State::Degraded(_) | State::DepsFailed | State::Crashed(_) => {
                    return Ok(());
                }
                State::Banished => {
                    // Killed mid-raise: the landing is the banish — no
                    // verdict comes back.
                    return Err(state);
                }
                _ => {}
            }
            if std::time::Instant::now() >= deadline {
                tracing::error!(name = %name.as_str(), "the raise's landing never came");
                return Err(state);
            }
            if rx.changed().await.is_err() {
                return Err(rx.borrow().clone());
            }
        }
    }

    /// The swap mark's landing wait: the mark consumed and the walk's
    /// own transients (`summoning`/`rising`) settled — the state IS the
    /// outcome, whatever word it landed (alive/degraded stands, the
    /// refusal table's word holds, a kill's `dying`/`banished`
    /// preempted, the same-preset reject's restored prior). Bounded
    /// generously: every drive stage is bounded (the gate's window,
    /// the kill ladder's grace, the raise) — expiry just stops the
    /// wait, the walk speaking its own landing on the hub.
    pub(super) async fn await_walk_landing(&self, meta: &ProcessMetadata) {
        let mut rx = meta.state.subscribe();
        let deadline = std::time::Instant::now() + LANDING_LIMIT;
        loop {
            let state = rx.borrow_and_update().clone();
            if !matches!(
                state,
                State::SwappingPreset(_) | State::Summoning | State::Rising
            ) {
                return;
            }
            if std::time::Instant::now() >= deadline {
                tracing::warn!(
                    "the swap's landing wait expired — the walk keeps speaking on the hub"
                );
                return;
            }
            if rx.changed().await.is_err() {
                return;
            }
        }
    }

    /// The weak-map entry prune + insert for a freshly constructed
    /// handle. Called by [`Self::ensure_handle`] inside its write guard
    /// (stale banished-husk entries swept, the new weak seated).
    fn record_handle_locked(
        handles: &mut HashMap<ProcessName, Weak<ProcessHandle>>,
        name: &ProcessName,
        handle: &Arc<ProcessHandle>,
    ) {
        handles.retain(|_, weak| weak.upgrade().is_some());
        handles.insert(name.clone(), Arc::downgrade(handle));
    }

    /// THE DEP FLOW, watchdog-side — the registry's second construction
    /// path. Upgrade the weak map: a live instantiation is REUSED as-is
    /// (`constructed: false`, never re-claimed); nothing living under the
    /// name means CONSTRUCT (`constructed: true`) — the full claim in one
    /// immediate stroke: seat the watchdog, seat the birth token, flip
    /// `idle`/`banished` → `summoning`, construct the handle. THE
    /// CONSTRUCT MARKS THE STATE: a claimed edge never shows `idle` — the
    /// flip and the construct are one stroke, and the dep's own drive
    /// raises it and recursively acquires ITS closure. When `name` is a
    /// deferred dependency still in `Idle | Banished | Summoning` (and
    /// `caller` does not already hold a pre-claimed permit on its gate),
    /// a [`crate::entity::DeferredPermit`] is claimed STRICTLY BEFORE
    /// `claim_spawn` wakes the dep's watchdog and seated on `caller`'s
    /// metadata ledger so `name` waits until `caller` resolves. When a
    /// rival's claim just flipped `Summoning`/`Rising` and is microseconds
    /// from inserting its handle (`ensure_handle`), wait briefly for that
    /// handle so cycle closing edges are never dropped in the
    /// claim→construct gap. `None`: nothing to kick and no handle exists
    /// (missing from catalog, or a non-kickable state with no handle).
    pub(crate) async fn acquire(
        self: &Arc<Self>,
        caller: &ProcessName,
        name: &ProcessName,
    ) -> Option<Acquired> {
        let caller_meta = self.metadata(caller);
        let meta = self.metadata(name)?;
        if let Some(live) = self.handle(name) {
            if let Some(caller_meta) = caller_meta.as_deref()
                && let Some(permit) = self
                    .claim_deferred_if_needed(caller_meta, name, &meta)
                    .await
            {
                caller_meta.hold_deferred(name.clone(), permit);
            }
            return Some(Acquired {
                handle: live,
                constructed: false,
            });
        }
        // THE MID-TEARDOWN HUSK: a kill walk is in flight — the old
        // shape's prune, its ladder still walking the grace. THIS
        // walk's selection wants the dep back (a parent initializing a
        // dep never inherits the old shape's prune), so the banish is
        // AWAITED (bounded) and the construct below restarts the dep
        // fresh — the banished-dep law: a parent's initialization
        // never refuses on a dep it can re-raise. A release that
        // removed the catalog entry ends the wait early (the name is
        // the gate's discovery).
        let deadline = std::time::Instant::now() + LANDING_LIMIT;
        while matches!(*meta.state.borrow(), State::Dying) {
            if self.metadata(name).is_none() || std::time::Instant::now() >= deadline {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let birth_state = meta.state.borrow().clone();
        if !matches!(birth_state, State::Idle | State::Banished) {
            // A rival's claim may have just flipped `Summoning`/`Rising`
            // and be microseconds away from `ensure_handle`: wait briefly
            // so the caller still gets the handle for edge registration.
            if matches!(birth_state, State::Summoning | State::Rising) {
                let permit = match caller_meta.as_deref() {
                    Some(cm) => self.claim_deferred_if_needed(cm, name, &meta).await,
                    None => None,
                };
                let acquired = self.wait_in_flight_handle(name, &meta).await?;
                if let (Some(cm), Some(permit)) = (caller_meta.as_deref(), permit) {
                    cm.hold_deferred(name.clone(), permit);
                }
                return Some(acquired);
            }
            // A corpse or a hold (the gate judges it) without a handle —
            // nothing to kick.
            return None;
        }
        // DEFERRED CLAIM: strictly AFTER awaiting any `State::Dying`
        // husk (so `banish()` has already swapped `deferred_gate`) and
        // strictly BEFORE `claim_spawn` wakes the dep's watchdog.
        let permit = match caller_meta.as_deref() {
            Some(cm) => self.claim_deferred_if_needed(cm, name, &meta).await,
            None => None,
        };
        self.ensure_watchdog(name, Arc::clone(&meta));
        let token = self.request_raise(name);
        if claim_spawn(&meta, name).is_err() {
            // A rival's flip won — its claim owns the raise. OUR token
            // never consumed theirs; retract ours by identity and reuse
            // the rival's handle once its construct lands.
            self.retract_raise(name, &token);
            let acquired = self.wait_in_flight_handle(name, &meta).await?;
            if let (Some(cm), Some(permit)) = (caller_meta.as_deref(), permit) {
                cm.hold_deferred(name.clone(), permit);
            }
            return Some(acquired);
        }
        // THE DEP ROLE'S BODY: a dep raised without a walk's plan
        // announces its default-dep body (a walk's populate wins — this
        // write fires only on an unselected node, and it lands BEFORE
        // the drive's first wake reads the selection).
        meta.selection.send_if_modified(|slot| {
            if slot.is_none() {
                *slot = Some(meta.default_dep());
                true
            } else {
                false
            }
        });
        if let (Some(cm), Some(permit)) = (caller_meta.as_deref(), permit) {
            cm.hold_deferred(name.clone(), permit);
        }
        Some(Acquired {
            handle: self.ensure_handle(name, &meta),
            constructed: true,
        })
    }

    /// Bounded wait for a rival claim's handle construction (the
    /// microseconds between `claim_spawn` and `ensure_handle`). Returns
    /// `Some(Acquired { constructed: false })` as soon as the handle
    /// appears, or `None` if the state leaves `Summoning`/`Rising` or
    /// the short settle window expires.
    async fn wait_in_flight_handle(
        &self,
        name: &ProcessName,
        meta: &ProcessMetadata,
    ) -> Option<Acquired> {
        let deadline = std::time::Instant::now() + Duration::from_millis(500);
        loop {
            if let Some(live) = self.handle(name) {
                return Some(Acquired {
                    handle: live,
                    constructed: false,
                });
            }
            if !matches!(*meta.state.borrow(), State::Summoning | State::Rising)
                || std::time::Instant::now() >= deadline
            {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// THE REGISTRY'S CONSTRUCT-OR-UPGRADE ENTRY — the only handle
    /// birth site. The claim's act, in the registry law's order:
    /// upgrade the weak map's entry when one still lives (a rival's
    /// construct, a corpse still held by a pin or a dependent's deps
    /// vec — reuse it, never a second instantiation), else CONSTRUCT
    /// the handle and enter its weak ref. THE CALLER KEEPS the
    /// returned Arc: the claim's own holder, the walk's life support
    /// across the awaited landing (a pin's entry, a dependent's deps
    /// vec, or a verb's transient grip — the watchdog holds none). The
    /// deps vec is wired SEPARATELY, at the gate's verdict (the drive
    /// wires the survivors; the walks rewire on reuse/swap) —
    /// construction wires nothing. The double-check runs under the
    /// write guard, so two racing claims yield ONE handle. The seat
    /// precedes this call (the handle's `kill_tx` is the seat's
    /// sender — the claim ensures the watchdog first).
    pub(crate) fn ensure_handle(
        self: &Arc<Self>,
        name: &ProcessName,
        meta: &Arc<ProcessMetadata>,
    ) -> Arc<ProcessHandle> {
        if let Some(existing) = self.handle(name) {
            return existing;
        }
        let kill_tx = self
            .cmd_tx(name)
            .expect("the seat precedes the construct — the handle's kill_tx is the seat's sender");
        let mut handles = self.handles.write();
        // THE RIVAL RACE, closed: a construct that slipped in between
        // the upgrade above and this guard wins — reuse its handle.
        if let Some(weak) = handles.get(name)
            && let Some(existing) = weak.upgrade()
        {
            return existing;
        }
        let handle = Arc::new(ProcessHandle {
            name: name.clone(),
            state: meta.state.clone(),
            pid: AtomicU32::new(0),
            spawned_at_ms: AtomicU64::new(0),
            master: parking_lot::Mutex::new(None),
            writer: parking_lot::Mutex::new(None),
            kill_tx,
            state_lock: parking_lot::Mutex::new(()),
            probe: parking_lot::Mutex::new(None),
        });
        // THE CONSTRUCT SEATS THE REGISTRY: the handle is the seat
        // (the kill_tx, the watchers' grip), not a state claim. The
        // live-entry rival race is resolved above (reuse wins); a dead
        // entry constructs under ANY state — the `Summoning | Rising`
        // arm's in-flight raise can land and burn its whole retry
        // ladder between the arm's state read and this stroke (the
        // container's wider scheduling windows exposed exactly that),
        // and the caller still needs its seat. The seat itself is the
        // caller's discipline — `cmd_tx` above refuses without it.
        Self::record_handle_locked(&mut handles, name, &handle);
        drop(handles);
        // THE FILE WATCHER is born HERE, with the handle —
        // the supervision family's shape (the watchdog is a task,
        // the healthcheck probes are tasks, the file watcher is
        // a task; all one-per-node, all retired by the same ending).
        // It holds the metadata and the registry exactly like the
        // watchdog task, and retires ITSELF on `Banished` —
        // every death path lands there (the kill drive is the only
        // banisher) — so no abort lever exists to forget.
        // A hand-built fixture outside a runtime gets no watcher:
        // watching is robustness, not liveness. Spawned OUTSIDE the
        // write guard — the task never re-enters the map at birth.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(file_watch::run(
                Arc::clone(self),
                name.clone(),
                Arc::clone(meta),
            ));
        }
        handle
    }

    /// One GATED raise — the spawn walk's fresh-node step, under the
    /// birth law: the process's own watchdog is the only raiser, so the
    /// walk CLAIMS (`Idle`/`Banished` → `Summoning`, atomically —
    /// concurrent summons see the other's mark and are refused), seats
    /// the stream, populates the selection, and AWAITS the landing; the
    /// watchdog's drive does the gate and the raise. THE RETENTION LAW
    /// lives in the drive's refusal landing: a gate refusal does NOT
    /// revert the claim — the node keeps its selection, holds its
    /// closure's deps, and marks `deps-failed` (the restart verb's retry
    /// cascade is the way out). The handle comes back EITHER WAY — the
    /// state vocabulary IS the outcome; a spawn-failed corpse still
    /// fails the WALK (the caller's rollback drops it), only the
    /// race-guard refusals (a rival's claim, a missing dep name) refuse
    /// before any mark.
    pub(super) async fn raise_gated(
        self: &Arc<Self>,
        name: &ProcessName,
        instruction: &ProcessInstruction,
        _gate: Duration,
        progress: Option<&Emitter>,
    ) -> Result<Arc<ProcessHandle>, ForestError> {
        let meta = self
            .metadata(name)
            .ok_or_else(|| ForestUnknownSnafu { name: name.clone() }.build())?;
        // THE STREAM'S SLOT, seated before the flip — the waking drive
        // consumes it and speaks this raise's stages into it.
        if let Some(emitter) = progress {
            self.install_progress(name, emitter.clone());
        }
        // THE SEAT precedes the claim: the construct's `kill_tx` is the
        // seat's sender, and the seated task is what consumes the mark
        // (idempotent — a live seat is kept).
        self.ensure_watchdog(name, Arc::clone(&meta));
        // THE ANNOUNCE precedes the flip: the waking drive reads the
        // selection at its very first wake — the body must stand before
        // the mark it raises under. Clients see what this node WILL run
        // while it is gated; the banner and the death edge speak the
        // right preset.
        meta.selection.send_replace(Some(instruction.clone()));
        // THE BIRTH TOKEN, seated strictly before the flip — the waking
        // drive's license (a rite's claim seats none; the drive stands
        // down). Retracted on a lost race, OUR token only.
        let token = self.request_raise(name);
        match claim_spawn(&meta, name) {
            Ok(_prior) => {}
            // claim_spawn refuses with `Gate` only; anything else would be
            // a spawn-machinery error surfacing early.
            Err(SpawnError::Gate {
                name: refused,
                state,
                ..
            }) => {
                // A raise already in flight (the birth mark's drive, or a
                // rival's claim) is awaited, not refused: the landing is
                // this step's outcome whichever body won the mark — the
                // announced selection above (or the birth default) stands.
                self.retract_raise(name, &token);
                if matches!(state, State::Summoning | State::Rising) {
                    if let Some(emitter) = progress {
                        self.retract_progress(name, emitter);
                    }
                } else {
                    if let Some(emitter) = progress {
                        self.retract_progress(name, emitter);
                    }
                    return ForestGateSnafu {
                        name: refused,
                        state,
                    }
                    .fail();
                }
            }
            Err(other) => {
                self.retract_raise(name, &token);
                if let Some(emitter) = progress {
                    self.retract_progress(name, emitter);
                }
                return Err(SpawnSnafu { name: name.clone() }.into_error(other));
            }
        }

        // CONSTRUCT AT CLAIM — adjacent to the flip, the registry law's
        // order: the handle exists the beat after the state moved, and
        // THIS walk's Arc is the life support across the awaited landing
        // ("create, insert, THEN subscribe" — the walk can never lose
        // the raise to a dropped handle). The watchdog's drive upgrades
        // the same handle transiently; it keeps nothing.
        let handle = self.ensure_handle(name, &meta);

        // THE LANDING: the state this walk commanded, and EVERY stable
        // landing is an outcome — `alive`/`degraded` (happy), `crashed`
        // (the gate passed, the spawn failed), `deps-failed` (the gate
        // refused; the hold keeps its closure). NOTHING reverts and no
        // landing fails the walk (the pin law: successful beside
        // validation failure); only a mid-raise kill (`Banished`) or a
        // rival's race refusal refuses honestly.
        self.await_landing(name, &meta).await.map_err(|state| {
            ForestGateSnafu {
                name: name.clone(),
                state,
            }
            .build()
        })?;
        let state = meta.state.borrow().clone();
        match state {
            State::Alive | State::Degraded(_) | State::DepsFailed | State::Crashed(_) => Ok(handle),
            state => ForestGateSnafu {
                name: name.clone(),
                state,
            }
            .fail(),
        }
    }
}

/// The spawn-family claim: `Idle`/`Banished` → `Summoning`, as ONE atomic
/// step under the watch's internal lock (read old + place — concurrent
/// summons see the other's `Summoning` and are refused). Returns the
/// prior state: the raise-reason discriminator and the gate-failure
/// revert target.
fn claim_spawn(meta: &ProcessMetadata, name: &ProcessName) -> Result<State, SpawnError> {
    let mut prior = State::Idle;
    // send_if_modified, never send_modify: a refused claim must not
    // bump the watch's version — the notify IS a transition to every
    // receiver, and an armed attempt evaluator retires on any
    // transition (the ghost-notify wedge: a skipped claim that still
    // announced a change stood down a fresh `rising` attempt's verdict
    // watch, leaving the attempt `Rising` forever).
    let claimed = meta.state.send_if_modified(|state| {
        if matches!(state, State::Idle | State::Banished) {
            prior = state.clone();
            *state = State::Summoning;
            true
        } else {
            false
        }
    });
    if !claimed {
        return SpawnGateSnafu {
            name: name.clone(),
            state: meta.state.borrow().clone(),
        }
        .fail();
    }
    Ok(prior)
}

/// Arm one attempt's check evaluator — the raise path's dispatch and
/// the continuous turnover's shared vocabulary. The method's own watcher
/// is spawned (log against the feed, survival against the clock, the
/// three probes against their endpoints); the CONTINUOUS watches
/// (a `frequency` on http/port/uds) return their task handles so the
/// probe slot can hold them — a config apply's continuous turnover aborts
/// that task and starts the new check's watch without touching the
/// attempt. Latch-only evaluators are detached (`None`): they retire
/// themselves at the attempt's end, and the slot clearing alongside
/// them is just hygiene.
fn spawn_evaluator(
    handle: &Arc<ProcessHandle>,
    meta: &Arc<ProcessMetadata>,
    check: Option<Check>,
    feed: Option<tokio::sync::broadcast::Receiver<crate::entity::OutputChunk>>,
    on_healthy: Option<HealthyHooks>,
) -> Option<tokio::task::JoinHandle<()>> {
    let check = check?;
    match check {
        Check::Log { .. } => {
            let feed = feed.expect("armed with a feed only for a checked attempt");
            tokio::spawn(crate::supervisor::health::watch_log(
                feed,
                meta.state.subscribe(),
                meta.clone(),
                on_healthy,
                handle.kill_tx.clone(),
                check,
            ));
            None
        }
        // The survival proxy needs neither the feed (there
        // is no line to watch) nor the kill channel (the
        // pass fires at the deadline; a death before it is
        // the crash path's ending). The raise-path
        // subscription drops unused — the pump fans on
        // regardless.
        Check::Timeout(_) => {
            drop(feed);
            tokio::spawn(crate::supervisor::health::watch_survival(
                meta.state.subscribe(),
                meta.clone(),
                on_healthy,
                check,
            ));
            None
        }
        // The three endpoint probes: no feed, kill channel rides the
        // latch phase; with a `frequency` the probe never stops —
        // the metadata's banner writer rides along, so each landed
        // degrade/recovery speaks its separator line on the screen
        // and the fan-out. THE HANDLE is the turnover's lever.
        Check::Http { .. } => {
            drop(feed);
            let banner = meta.clone();
            Some(tokio::spawn(crate::supervisor::health::probe_http(
                meta.state.subscribe(),
                meta.clone(),
                on_healthy,
                handle.kill_tx.clone(),
                check,
                move |body| {
                    banner.write_banner(body);
                },
            )))
        }
        Check::Port { .. } => {
            drop(feed);
            let banner = meta.clone();
            Some(tokio::spawn(crate::supervisor::health::probe_port(
                meta.state.subscribe(),
                meta.clone(),
                on_healthy,
                handle.kill_tx.clone(),
                check,
                move |body| {
                    banner.write_banner(body);
                },
            )))
        }
        Check::Uds { .. } => {
            drop(feed);
            let banner = meta.clone();
            Some(tokio::spawn(crate::supervisor::health::probe_uds(
                meta.state.subscribe(),
                meta.clone(),
                on_healthy,
                handle.kill_tx.clone(),
                check,
                move |body| {
                    banner.write_banner(body);
                },
            )))
        }
    }
}

/// Execute one attempt: `Rising` while the spawner works, then `Alive`
/// with the attempt's facts on the handle — or the `fail_reason` corpse
/// (spawn-family failures land `SpawnFailed`, restart-family
/// `RestartFailed`). Returns the attempt number that started (the
/// summary's `restarts` + 1 — every attempt beyond the first bumps it).
/// `pub(crate)`: the retry cascade's watchdog raises through the same
/// machinery (the state vocabulary IS its outcome).
pub(crate) fn raise_attempt(
    handle: &Arc<ProcessHandle>,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    reason: RaiseReason,
    fail_reason: CrashReason,
    progress: Option<&Emitter>,
) -> Result<u32, SpawnError> {
    let name = &handle.name;

    // Attempt numbering: restarts counts completed attempts beyond the
    // first.
    let attempt = meta.attempts.load(Ordering::Relaxed) + 1;
    // The check's feed subscribes BEFORE the raise: the broadcast race
    // lesson — a receiver only sees sends from its creation, and the
    // magic line can land within the pump's first milliseconds. The
    // verdict arms here too: a checked attempt opens pending, a
    // check-less one stays none (byte-for-byte yesterday's world).
    let feed = instruction
        .check
        .is_some()
        .then(|| meta.output_tx.subscribe());
    // The attempt's own claim: `Summoning` → `Rising`, guarded — a
    // killer's `dying` (or a banish) landing between the caller's claim
    // and this write owns the flow: the raise abandons without writing
    // (no child exists yet — nothing to kill).
    let mut abandoned = false;
    meta.health.send_replace(match &instruction.check {
        Some(_) => crate::entity::Health::Pending,
        None => crate::entity::Health::None,
    });
    meta.state.send_if_modified(|state| {
        if matches!(state, State::Summoning | State::RetryingDeps) {
            *state = State::Rising;
            true
        } else {
            abandoned = true;
            false
        }
    });
    if abandoned {
        return Err(SpawnError::Abandoned {
            detail: String::from("the kill claimed the node before the attempt rose"),
            backtrace: snafu::Backtrace::capture(),
        });
    }

    match crate::supervisor::spawn::raise(name, meta, instruction, attempt, reason, progress) {
        Ok(raised) => {
            // THE ABANDON CHECK: a kill that landed mid-exec owns the
            // ending — the fresh child dies HERE (group SIGKILL, reaped),
            // no verdict, no adopt: the state never leaves what the
            // killer wrote.
            if matches!(*meta.state.borrow(), State::Dying | State::Banished) {
                let mut raised = raised;
                let pid = raised.pid;
                crate::util::signal::signal_group(pid, libc::SIGKILL);
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                while std::time::Instant::now() < deadline {
                    match raised.child.try_wait() {
                        Ok(Some(_)) => break, // reaped
                        Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
                        Err(_) => break,
                    }
                }
                meta.health.send_replace(crate::entity::Health::None);
                tracing::warn!(%name, "the raise abandoned — the fresh child is reaped");
                return Err(SpawnError::Abandoned {
                    detail: String::from("the kill claimed the node mid-exec"),
                    backtrace: snafu::Backtrace::capture(),
                });
            }
            // The fresh pty replaces the old one in place — the old
            // master's drop (SIGHUP to a session that is already gone
            // after the retire ladder) is part of the assignment; the
            // old writer's drop (the synthetic `\n` + VEOF) lands in
            // the same already-gone session.
            *handle.master.lock() = Some(raised.master);
            *handle.writer.lock() = raised.writer;
            handle.pid.store(raised.pid, Ordering::Release);
            handle.spawned_at_ms.store(
                crate::util::time::epoch_ms(jiff::Timestamp::now()).unwrap_or(0),
                Ordering::Release,
            );
            meta.attempts.fetch_add(1, Ordering::Relaxed);
            // The watcher owns the attempt before the world hears Alive.
            let _ = handle.kill_tx.send(WatchEvent::Adopt {
                child: raised.child,
                pump: raised.pump,
            });
            // The evaluator rides the attempt: it scans the feed from
            // its subscribed t=0, latches the verdict once, and ends
            // the attempt through the kill channel if the verdict
            // window burns out first. The CONTINUOUS watch's handle
            // lands in the probe slot — the continuous turnover's lever.
            // A check-less attempt is ready the moment it executes:
            // the flip here, no evaluator at all.
            if let Some(check) = instruction.check.clone() {
                *handle.probe.lock() =
                    spawn_evaluator(handle, meta, Some(check), feed, raised.on_healthy);
            } else {
                // THE CHECK-LESS LANDING: ready the moment it executes
                // — and the landing rule applies (the walk's one dep
                // re-consult: a direct dep that died mid-raise marks
                // the fresh body instead of seeding a stuck alive).
                land_ready(meta, false, raised.on_healthy);
            }
            tracing::info!(%name, pid = raised.pid, attempt, "{} started", name);
            Ok(attempt)
        }
        Err(err) => {
            // The corpse stays: handle + parked watcher + selection on
            // record — exactly what a revive needs; the caller keeps the
            // strong ref. The attempt never lived, so neither does its
            // health fact — none, whatever a previous attempt latched.
            meta.health.send_replace(crate::entity::Health::None);
            match err {
                // The walk's `Dying` abort: the state left `Rising`
                // underneath the attempt — the killer already owns the
                // ending and the state. Speak no crash over it, count
                // no corpse.
                SpawnError::Abandoned { .. } => {}
                _ => {
                    // The hooks' liturgy is its own reason family: a
                    // `PreSpawn` failure lands as `PreSpawnFailed`,
                    // a `BeforeInit` failure as `BeforeInitFailed`
                    // (the birth gate refused even earlier) — never
                    // the plain spawn failure: the screen's hook
                    // separators and the wire word must
                    // agree about what died.
                    let fail_reason = match err {
                        SpawnError::PreSpawn { .. } => CrashReason::PreSpawnFailed,
                        SpawnError::BeforeInit { .. } => CrashReason::BeforeInitFailed,
                        _ => fail_reason,
                    };
                    verdict(meta, State::Crashed(fail_reason));
                    tracing::warn!(%name, error = %err, "spawn failed");
                }
            }
            Err(err)
        }
    }
}

/// THE VERDICT WRITE, claim-guarded: the attempt's landing (`Alive` or
/// the `Crashed` corpse) is written ONLY while the state still speaks
/// `Rising` — the attempt's own claim. A rival that moved the state
/// underneath the raising attempt (a kill's `dying`, the poll's crash,
/// a retry mark) owns the flow; the stale verdict writes NOTHING and
/// bumps nothing (the ghost-notify law). The raise runs off-thread, so
/// this guard is what keeps its late landing from clobbering the flow
/// that beat it.
fn verdict(meta: &ProcessMetadata, landing: State) {
    meta.state.send_if_modified(|state| {
        if matches!(state, State::Rising) {
            *state = landing;
            true
        } else {
            false
        }
    });
}
