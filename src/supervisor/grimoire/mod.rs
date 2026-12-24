//! The entity maps — the grimoire (docs/architecture.md): every
//! configured process's catalog entry, the daemon-wide lifecycle event
//! hub, the on-demand handle map, and the pin registry with the two-phase
//! pin flow: the forest
//! walk plans the closure (`forest::plan_closure`), populates every
//! selection watch, then executes (reuse / fresh raise / the swap mark
//! for a divergent root choice). Unpin releases the strong ref; the
//! Drop machinery runs the prune cascade. Restart and preset swap are
//! MARKS (`restarting` / `swapping-preset`) — the process's own
//! watchdog walks the shared body; no callsite touches a PTY.
//!
//! Every process's PTY work belongs to its own watchdog task
//! (`supervisor/watcher/`): the walks claim states and await the
//! landings; the watchdog raises, kills, retires, resizes, and reaps.

mod deferred;
mod ownership;
mod pin;
mod relay;
mod restart;
mod rewire;
mod snapshot;
mod summon;
pub(crate) mod tasks;

pub(crate) use deferred::DeferredShield;
pub(crate) use ownership::Acquired;
pub(crate) use ownership::register_edge;
pub(crate) use pin::check_flight;
pub use restart::BatchClaims;
pub(crate) use summon::raise_attempt;

use std::collections::HashMap;
use std::num::NonZeroU16;
use std::sync::Arc;
use std::sync::Weak;
use std::time::Duration;

use parking_lot::Mutex;
use parking_lot::RwLock;
use tokio::sync::broadcast;

use crate::config::EffectiveServer;
use crate::config::ResolvedConfig;
use crate::entity::ProcessHandle;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::entity::WatchEvent;
use crate::error::spawn::SpawnError;
use crate::supervisor::progress;
use crate::supervisor::spawn::RaiseReason;
use crate::supervisor::watcher;
use crate::wire::LifecycleEvent;
use crate::wire::ScreenGeometry;

/// tokio broadcast capacity of the daemon-wide lifecycle stream (the
/// bounded-memory rule, same spirit as the per-process output capacity).
/// A lagged subscriber misses events; the resync path is `GET /processes`.
const EVENT_CAPACITY: usize = 1024;

/// How long a flip-and-await callsite waits for its raise's landing —
/// the gate inside the drive is [`GATE_TIMEOUT`], and the raise itself
/// (hooks + exec + a checked attempt's verdict) rides on top, so the
/// await is bounded by both, generously.
pub(super) const LANDING_LIMIT: Duration = Duration::from_secs(60);

/// One summon's result: the handle (alive or corpse — the caller keeps it)
/// plus whether the attempt actually executed. `outcome: Err` means the
/// process is `Crashed(SpawnFailed)` with the wreckage on record.
/// The restart verb's two shapes, told apart for the caller: the
/// rite CONCLUDED (the receipt speaks at once — the attempt it
/// landed), the command was ACCEPTED (the hold's own watchdog is
/// doing the work detached — the streamed face follows it on the
/// state watch, the emitter riding the flip through the progress
/// slot). The plain face maps both to the same reply.
/// The one restart walk's seated plan — the callside classification's
/// verdict, carried to the consuming drive. The mark (`restarting`, or
/// the swap's `swapping-preset` carrying its own preset) is
/// payload-less in its DETAILS (the wire law); the specifics ride the
/// grimoire's slot, installed strictly BEFORE the flip (the
/// emitter-slot law: seat before flip, take first thing) and taken once
/// at consumption. `prior` names the refusal table's landing row;
/// `reason` is the fresh raise's separator voice (`manual-restart` /
/// `revive` / `file-change` / `config-apply` / `preset-swap`);
/// `birth_grace` is the retiring attempt's death boundary — the grace
/// its attempt was born under, captured at the seat (the apply voice's
/// callside announce precedes the flip, so the selection at consumption
/// is no longer the birth truth for it; the announce rides the
/// decision, the grace rides the kill). `retiring` holds the old
/// instruction when apply or a swap can announce the new selection
/// before replacing it. A refused restart restores the old selection.
/// On a successful swap it also supplies the old `post_cleanup` hooks.
#[derive(Debug, Clone)]
pub struct RestartPlan {
    pub prior: State,
    pub reason: RaiseReason,
    pub birth_grace: Duration,
    pub retiring: Option<crate::entity::ProcessInstruction>,
    /// Shared only by the pin and its own swap drive, including plain POSTs.
    pub swap_refusal: Option<Arc<std::sync::OnceLock<String>>>,
    /// Named peers this request releases before the first fresh raise.
    pub(crate) hold: crate::supervisor::admission::Hold,
}

pub struct Summoned {
    pub handle: Arc<ProcessHandle>,
    pub outcome: Result<(), SpawnError>,
}

/// One pin: a forest root with the preset it was pinned with and the
/// strong `Arc<ProcessHandle>` that keeps it alive — only pins and
/// dependents' deps vecs hold strong refs. The slot fills at the pin
/// walk's DECLARATION when an instantiation already exists (the swap
/// shape's root, a corpse, a hold — the structural claim
/// `is_pinned` makes must be physically true the same instant, or a
/// co-holder's mid-walk release drops the last Arc and the Arc's drop
/// IS the kill), and at the walk's landing for a handle the walk
/// CONSTRUCTED (the fresh raise has nothing to take earlier). A failed
/// walk's entry simply waits for the next one: an idle, crashed, or
/// banished root needs no keep-alive.
pub struct PinnedRoot {
    pub name: ProcessName,
    pub preset: crate::entity::PresetName,
    pub handle: Option<Arc<ProcessHandle>>,
}

/// The daemon's entity maps. `metadata` is the catalog: EVERY configured
/// process, present regardless of run state, `Arc`-shared with SSE handlers
/// (and pump & watcher threads). Metadata never holds handle Arcs — no
/// reference cycles; aliveness is a weak-ref upgrade.
pub struct Grimoire {
    pub(crate) tasks: tasks::Registry,
    /// Catalog keyed by name; iteration feeds `/processes` (stable
    /// client-visible ordering comes from the handler's sort). Behind
    /// a lock: the apply MUTATES the catalog
    /// (additions installed, removals released) while handlers,
    /// walkers, and the watcher read it — every access takes the lock,
    /// holds it for the synchronous stretch only, and NEVER across an
    /// `.await` (the walks run on cloned Arcs; the map itself is only
    /// ever touched between awaits).
    pub metadata: RwLock<HashMap<ProcessName, Arc<ProcessMetadata>>>,
    /// Summoned entities: entries created ON DEMAND at the first spawn
    /// attempt — the handle means "has been started" (success or not,
    /// pinned or as a dependency). Weak refs only: no strong Arc ⇒ dead or
    /// dying); the pins vec (and dependents' deps vecs) hold the
    /// strong refs. `pub`: the server's in-process tests build bare
    /// grimoires.
    pub handles: RwLock<HashMap<ProcessName, Weak<ProcessHandle>>>,
    /// The forest roots, in pin order. One entry per pinned process name —
    /// a re-pin of an already-pinned root is either a no-op (same preset)
    /// or updates the entry in place (preset swap). The entry DECLARES at
    /// the pin walk's population stroke — validation passed, the walk
    /// accepted — so the glyph (`is_pinned` reads this vec) and the
    /// `Pinned` event speak while the closure still raises; the handle
    /// fills when the walk settles a live root. The declaration is NOT a
    /// transaction: the entry stays through a failed walk (the pin
    /// decision stands — the user unpins explicitly).
    pub pins: RwLock<Vec<PinnedRoot>>,
    /// The lifecycle hub every `/sse/events` subscriber fans out from.
    /// Daemon-lifetime constant — like a process's output channel, it never
    /// resets.
    pub events: broadcast::Sender<LifecycleEvent>,
    /// The layered `[server]` geometry the catalog was BUILT with —
    /// `/screen`'s unnamed answer (what every screen STARTS at). Stored
    /// once here so the route exists even for an empty catalog. It never
    /// moves after boot: each process's own geometry watchable starts
    /// here and diverges on its own seat holder's resizes — mixed
    /// geometries are representable, so no single world size exists to
    /// store.
    pub boot_geometry: ScreenGeometry,
    pub(crate) banner_zone: Arc<RwLock<jiff::tz::TimeZone>>,
    /// The per-process watchdog seats, by name: the command channel's
    /// sender plus the task handle. A seat is born at the CLAIM — the
    /// construct-or-upgrade that starts a handle's life (the pin walk's
    /// raise, the cascading deps gate, a retry flip's re-raise) — never
    /// at boot and never for an idle catalog entry; a respawn over a
    /// banished node seats a fresh one at the next construct. The
    /// sender is every fire-and-forget issuer's route into the task
    /// (the resize verb's, when no handle exists yet), and the entry
    /// leaves the map with the task's own exit (the banish; channel
    /// identity — never a successor's seat).
    pub watchdogs: Mutex<HashMap<ProcessName, WatchdogSeat>>,
    /// The progress stream's emitter slot, by name: a streamed retry
    /// command installs its emitter HERE before flipping the hold to
    /// `retrying-deps`, and the hold's own watchdog consumes it when it
    /// wakes — the emitter travels with the command even though the
    /// command itself (a bare state mark) carries no payload. One slot
    /// per process, take-once: the cascade's own dep flips install
    /// nothing, so the failed deps' raises stay merged into the
    /// target's single dep stage. Two installers: `revive`'s
    /// batch walk and the single `restart` verb's streamed face (the
    /// plain face installs nothing — its reply is the flip, no stream
    /// follows its detached cascade).
    pub progress: Mutex<HashMap<ProcessName, progress::Emitter>>,
    /// The birth claims' tokens, by name: every `claim_spawn` caller
    /// seats its own token strictly before flipping
    /// `idle`/`banished` → `summoning`, and the waking watchdog consumes
    /// the slot as its license to drive the raise. Keeping one token per
    /// active claimant ensures a loser that loses `claim_spawn` retracts
    /// ONLY its own token and never strips a concurrent winner's license.
    pub pending_raises: Mutex<HashMap<ProcessName, Vec<Arc<()>>>>,
    /// The `restarting` marks' seated plans ([`RestartPlan`]) — the
    /// same slot law: the verb seats the callside classification's
    /// verdict strictly before the flip, the drive takes it once at
    /// consumption, a flip that lost its race retracts by pointer
    /// identity. A `restarting` mark without a seat is a wedged walk —
    /// the drive lands the refusal table's conservative row rather
    /// than leave the state wedged.
    pub pending_restarts: Mutex<HashMap<ProcessName, Arc<RestartPlan>>>,
    /// Active `pin` / `run_pin` pre-claim shields: tracks planned
    /// dependees whose `ProcessMetadata::deferred_permits` were
    /// pre-claimed before roots kicked, protecting them from premature
    /// sweep until the `pin` / `run_pin` exits.
    pub(crate) deferred_shields: Mutex<DeferredShield>,
    /// The telemetry stream's hub — the sampler's latest
    /// [`StatsFrame`], marked per tick, every `/sse/stats` subscriber
    /// fanning out from it (latest-value: a slow reader skips to now).
    /// Daemon-lifetime constant, like the lifecycle hub; the frame in
    /// it before the first tick is [`StatsFrame::unsampled`].
    pub stats: tokio::sync::watch::Sender<crate::wire::StatsFrame>,
}

/// One process's watchdog seat: the command channel's sender (the
/// fire-and-forget route) and the task handle (liveness — a finished
/// task's seat is replaced at the next re-materialization).
pub struct WatchdogSeat {
    pub cmd: tokio::sync::mpsc::UnboundedSender<WatchEvent>,
    pub task: tokio::task::JoinHandle<()>,
}

impl Grimoire {
    /// Build the catalog from a validated config (eager allocation) and
    /// open the lifecycle hub. Screens take the layered `[server]` geometry.
    /// The construction's tail is the RESTORE: every snapshot-configured
    /// process with an existing snapshot file gets its fresh screen
    /// seeded from the dump — before the daemon answers anything, so the
    /// first `status` / dump / TUI pane already includes the previous
    /// life.
    pub fn from_resolved(resolved: &ResolvedConfig, server: &EffectiveServer) -> Self {
        let mut marks = crate::config::cyclic_marks(&resolved.processes);
        let banner_zone = Arc::new(RwLock::new(resolved.banner_zone()));
        let mut metadata = HashMap::new();
        for (name, node) in &resolved.processes {
            let mut meta = ProcessMetadata::new(
                name,
                node.presets.clone().into_iter().collect(),
                node.default_pin_preset.clone(),
                node.default_dep_preset.clone(),
                node.implicit_default,
                server.rows,
                server.cols,
                server.scrollback_capacity,
            );
            meta.banner_zone = banner_zone.clone();
            meta.set_cyclic(marks.remove(name).unwrap_or_default());
            metadata.insert(name.clone(), Arc::new(meta));
        }
        let grimoire = Self {
            tasks: tasks::Registry::new(resolved),
            banner_zone,
            metadata: parking_lot::RwLock::new(metadata),
            handles: RwLock::new(HashMap::new()),
            pins: RwLock::new(Vec::new()),
            events: broadcast::channel(EVENT_CAPACITY).0,
            boot_geometry: ScreenGeometry {
                rows: server.rows.get(),
                cols: server.cols.get(),
                scrollback_capacity: server.scrollback_capacity,
            },
            watchdogs: Mutex::new(HashMap::new()),
            progress: Mutex::new(HashMap::new()),
            pending_raises: Mutex::new(HashMap::new()),
            pending_restarts: Mutex::new(HashMap::new()),
            deferred_shields: Mutex::new(DeferredShield::default()),
            stats: tokio::sync::watch::channel(crate::wire::StatsFrame::unsampled()).0,
        };
        grimoire.restore_snapshots();
        grimoire
    }

    /// Install a streamed retry command's emitter for `name` — the
    /// batch walk's preparation for the flip that wakes the hold's
    /// watchdog. The caller uninstalls on a lost flip (`retract_progress`),
    /// and the watchdog consumes the slot when it wakes
    /// ([`Grimoire::take_progress`]).
    pub fn install_progress(&self, name: &ProcessName, emitter: progress::Emitter) {
        self.progress.lock().insert(name.clone(), emitter);
    }

    /// Undo an install whose flip lost its race (a rival claimed the
    /// node first) — the walk's OWN emitter is removed (channel
    /// identity: the clone it seated matches, a stranger's seat never
    /// does), a rival walk's install stays seated.
    pub fn retract_progress(&self, name: &ProcessName, emitter: &progress::Emitter) {
        let mut slots = self.progress.lock();
        if slots
            .get(name)
            .is_some_and(|seated| seated.same_channel(emitter))
        {
            slots.remove(name);
        }
    }

    /// The watchdog's consumption stroke: the slot taken when a
    /// `retrying-deps` mark is executed. Take-once — the emitter's
    /// command is spent, whoever installed it owns the stream now.
    pub fn take_progress(&self, name: &ProcessName) -> Option<progress::Emitter> {
        self.progress.lock().remove(name)
    }

    /// Seat one birth claim's token — strictly BEFORE the claim's flip
    /// (`claim_spawn`), so the waking drive finds its license in place.
    /// Every concurrent claimant seats its OWN token so a loser that
    /// retracts after losing `claim_spawn` never strips the winner's
    /// license.
    pub fn request_raise(&self, name: &ProcessName) -> Arc<()> {
        let token = Arc::new(());
        self.pending_raises
            .lock()
            .entry(name.clone())
            .or_default()
            .push(Arc::clone(&token));
        token
    }

    /// Undo an install whose claim lost its race — ONLY the caller's
    /// OWN token is removed by pointer identity; any concurrent rival's
    /// token stays seated for its winning drive.
    pub fn retract_raise(&self, name: &ProcessName, token: &Arc<()>) {
        let mut slots = self.pending_raises.lock();
        if let Some(tokens) = slots.get_mut(name) {
            tokens.retain(|seated| !Arc::ptr_eq(seated, token));
            if tokens.is_empty() {
                slots.remove(name);
            }
        }
    }

    /// The drive's license check: a birth/respawn claim's token, taken
    /// once. `false` = a rite's claim (an in-place walk seats no birth
    /// token) — the drive stands down; the walk raises itself.
    pub fn take_raise_request(&self, name: &ProcessName) -> bool {
        self.pending_raises
            .lock()
            .remove(name)
            .is_some_and(|tokens| !tokens.is_empty())
    }

    /// Install the plan and progress stream in the state transition
    /// that claims the command. A concurrent loser cannot leave a seat
    /// behind or replace the winner's progress stream.
    fn claim_restart_mark(
        &self,
        name: &ProcessName,
        meta: &ProcessMetadata,
        plan: RestartPlan,
        mark: State,
        progress: Option<&progress::Emitter>,
    ) -> bool {
        let mut plans = self.pending_restarts.lock();
        meta.state.send_if_modified(|state| {
            if *state != plan.prior || plans.contains_key(name) {
                return false;
            }
            plans.insert(name.clone(), Arc::new(plan));
            if let Some(emitter) = progress {
                self.install_progress(name, emitter.clone());
            }
            *state = mark;
            true
        })
    }

    /// Seat the `restarting` mark's plan — strictly BEFORE the flip, so
    /// the waking drive finds its verdict in place. FIRST-COME like the
    /// birth tokens: a rival restart's seat never overwrites a seated
    /// plan. The returned seat is the caller's OWN for a lost-race
    /// retraction ([`Grimoire::retract_restart`]); over a stranger's
    /// seated plan the seat is not in the map and the retraction is a
    /// no-op by pointer identity.
    #[cfg(test)]
    pub fn seat_restart(&self, name: &ProcessName, plan: Arc<RestartPlan>) -> Arc<RestartPlan> {
        self.pending_restarts
            .lock()
            .entry(name.clone())
            .or_insert(plan)
            .clone()
    }

    /// Undo an install whose flip lost its race — the caller's OWN seat
    /// is removed (pointer identity; a stranger's plan stays seated for
    /// its own drive).
    #[cfg(test)]
    pub fn retract_restart(&self, name: &ProcessName, seat: &Arc<RestartPlan>) {
        let mut slots = self.pending_restarts.lock();
        if slots
            .get(name)
            .is_some_and(|seated| Arc::ptr_eq(seated, seat))
        {
            slots.remove(name);
        }
    }

    /// The drive's plan, taken once at consumption.
    pub fn take_restart(&self, name: &ProcessName) -> Option<Arc<RestartPlan>> {
        self.pending_restarts.lock().remove(name)
    }

    /// Look up a catalog entry by name — the SSE/output handlers' 404 line.
    pub fn metadata(&self, name: &ProcessName) -> Option<Arc<ProcessMetadata>> {
        self.metadata.read().get(name).cloned()
    }

    /// The resize verb's whole body: write the named process's geometry
    /// watchable, then send the `Resize` command into its watchdog — the
    /// drive does the rest: the screen truth (the engine's resize + the
    /// boundary banner through both mouths), the live PTY re-winsize +
    /// SIGWINCH, and the `Resized` broadcast. The verb reads the stored
    /// value to answer the receipt's truth: `true` iff the stored
    /// geometry actually changed — an unchanged write answers an empty
    /// `resized` and the drive's own comparison (the separator's dedup
    /// rule) fires nothing at all. The scrollback capacity rides
    /// untouched: a resize moves the geometry, never the budget.
    pub fn resize_one(&self, name: &ProcessName, rows: NonZeroU16, cols: NonZeroU16) -> bool {
        let Some(meta) = self.metadata.read().get(name).cloned() else {
            return false;
        };
        let stored = meta.geometry.borrow().clone();
        let changed = stored.rows != rows.get() || stored.cols != cols.get();
        meta.geometry.send_replace(ScreenGeometry {
            rows: rows.get(),
            cols: cols.get(),
            scrollback_capacity: stored.scrollback_capacity,
        });
        // The command: fire-and-forget — the drive serializes behind
        // whatever raise/kill it is walking and applies the fact after.
        if let Some(cmd) = self.cmd_tx(name) {
            let _ = cmd.send(WatchEvent::Resize);
        } else {
            // THE UNBORN: no watchdog — no handle, no pty, nothing to
            // serialize behind. The fact is stored (the raise creates
            // the pty at it) and the SCREEN takes the size now; the
            // broadcast rides so clients' parsers follow.
            watcher::apply_geometry(self, name, &meta, &meta.geometry.borrow());
        }
        changed
    }

    /// One process's watchdog seat — the CLAIM's unit (the `pin` verb,
    /// the cascading deps gate, the retry flip's re-raise): a seat is
    /// born when a handle's construction is claimed. The task holds NO
    /// strong handle ref — it parks on the metadata's watches and its
    /// command receiver, so "all strong refs dropped" is exactly its
    /// rx disconnect; the banish drive ends it and its seat entry
    /// leaves the map with it. A live seat is kept; an ended one (a
    /// finished task from an earlier life) is replaced. Must run on the
    /// runtime. `pub(crate)`: the tests' fixtures seat their watchdogs
    /// the same way the production claims do.
    pub(crate) fn ensure_watchdog(
        self: &Arc<Self>,
        name: &ProcessName,
        meta: Arc<ProcessMetadata>,
    ) {
        let mut seats = self.watchdogs.lock();
        if seats.get(name).is_some_and(|seat| !seat.task.is_finished()) {
            return;
        }
        let (cmd, rx) = tokio::sync::mpsc::unbounded_channel();
        let task = {
            let grimoire = Arc::clone(self);
            let name = name.clone();
            let cmd = cmd.clone();
            tokio::spawn(async move {
                watcher::run(name.clone(), meta, rx, cmd.clone(), Arc::clone(&grimoire)).await;
                // THE LIFETIME LAW: the watchdog's seat leaves the map
                // with the banish that ended its handle. A respawn has
                // seated a fresh channel by then — only THIS seat's
                // entry goes (channel identity, never a rival's).
                grimoire
                    .watchdogs
                    .lock()
                    .retain(|seat_name, seat| !(seat_name == &name && seat.cmd.same_channel(&cmd)));
            })
        };
        seats.insert(name.clone(), WatchdogSeat { cmd, task });
    }

    /// The command channel's sender for a name — every fire-and-forget
    /// issuer's route into the watchdog (the resize verb's, when no
    /// handle exists yet to carry a `kill_tx`).
    pub fn cmd_tx(
        &self,
        name: &ProcessName,
    ) -> Option<tokio::sync::mpsc::UnboundedSender<WatchEvent>> {
        self.watchdogs.lock().get(name).map(|seat| seat.cmd.clone())
    }

    /// Whether a pin holds this process (the forest root set).
    pub fn is_pinned(&self, name: &ProcessName) -> bool {
        self.pins.read().iter().any(|pin| &pin.name == name)
    }

    /// The pinned entry's armed preset — the arming sweep's keep law
    /// reads it (a name already pinned arms its own preset, never a
    /// fresh resolution).
    pub fn armed_preset(&self, name: &ProcessName) -> Option<crate::entity::PresetName> {
        self.pins
            .read()
            .iter()
            .find(|pin| &pin.name == name)
            .map(|pin| pin.preset.clone())
    }

    /// The authoritative holder query: will `dep` die when `released_by`
    /// lets its ref go? TRUE iff no pin or task holds it and no OTHER process's
    /// live deps vec holds it. This is the structural answer — the graph
    /// the grimoire owns — never an `Arc::strong_count` read (Drop is
    /// the control flow, not ref-count polling; a transient upgrade from a
    /// concurrent reader would also pollute a count-based verdict).
    ///
    /// The verdict is taken at release time and acted on right after, so a
    /// pin racing in between could survive a `Pruned` announcement — the
    /// same benign window any release-time observation has; `State`
    /// events remain the authoritative record either way.
    pub fn solely_held(&self, dep: &ProcessName, released_by: &ProcessName) -> bool {
        if self.is_pinned(dep) || self.tasks.holds(dep) {
            return false;
        }
        // Only strong `Direct` edges keep a handle alive; `Cyclic(Weak)`
        // edges never count as holds (breaking strong-ref immortality).
        !self.metadata.read().iter().any(|(other, meta)| {
            other != released_by
                && meta
                    .deps
                    .lock()
                    .iter()
                    .any(|edge| edge.direct_handle().is_some_and(|held| &held.name == dep))
        })
    }

    /// Whether every process sits in a terminal state — nothing
    /// `Summoning`, `Rising`, `Alive`, `Degraded`, or `Dying`
    /// anywhere. The `/shutdown` endpoint's settle-verdict: pins
    /// released, kill ladders walked to their end, children reaped.
    /// `Crashed` counts as rest (a corpse needs no teardown; its
    /// watcher only parks). `Degraded` rests nothing: a degraded
    /// child is still a live child — the settle waits it out like
    /// any other run.
    pub fn at_rest(&self) -> bool {
        self.tasks.at_rest()
            && self.metadata.read().values().all(|meta| {
                !matches!(
                    *meta.state.borrow(),
                    State::Summoning
                    | State::Rising
                    | State::Alive
                    | State::Degraded(_)
                    | State::Dying
                    // The retry cascade's command state is a `*-ing`
                    // state: a shutdown racing a retry waits it out
                    // (the flip settles within the gate's window or
                    // the kill claims first).
                    | State::RetryingDeps
                )
            })
    }

    /// The live instantiation of a process, if one exists — the weak-ref
    /// upgrade. `None` ⇒ `Idle`/`Banished`: metadata-only, no threads.
    pub fn handle(&self, name: &ProcessName) -> Option<Arc<ProcessHandle>> {
        let weak = self.handles.read().get(name).cloned()?;
        weak.upgrade()
    }
}

#[cfg(test)]
mod tests;
