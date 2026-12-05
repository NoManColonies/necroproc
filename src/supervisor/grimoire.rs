//! The entity maps — the grimoire (docs/architecture.md): every
//! configured process's catalog entry, the daemon-wide lifecycle event
//! hub, the on-demand handle map, and the pin registry with the two-phase
//! pin flow: the forest
//! walk plans the closure (`forest::plan_closure`), populates every
//! selection watch, then executes the gated topological spawn (reuse /
//! fresh raise / root preset-swap). Unpin releases the strong ref; the
//! Drop machinery runs the prune cascade. Restart and preset swap retire
//! the current attempt on the SAME watchdog (`WatchEvent::Retire`) and
//! adopt a fresh one — never through the banishing kill.
//!
//! Every process's PTY work belongs to its own watchdog task
//! (`supervisor/watcher.rs`): the walks claim states and await the
//! landings; the watchdog raises, kills, retires, resizes, and reaps.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::VecDeque;
use std::num::NonZeroU16;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Weak;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use parking_lot::Mutex;
use parking_lot::RwLock;
use snafu::IntoError;
use tokio::sync::broadcast;
use tokio::sync::oneshot;

use crate::config::EffectiveServer;
use crate::config::ResolvedConfig;
use crate::entity::Check;
use crate::entity::CrashReason;
use crate::entity::PresetName;
use crate::entity::ProcessHandle;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::entity::WatchEvent;
use crate::error::forest::ForestError;
use crate::error::forest::GateSnafu as ForestGateSnafu;
use crate::error::forest::GateTimeoutSnafu;
use crate::error::forest::MissingDepSnafu;
use crate::error::forest::NotPinnedSnafu;
use crate::error::forest::NotSummonedSnafu;
use crate::error::forest::NothingCrashedSnafu;
use crate::error::forest::SpawnSnafu;
use crate::error::forest::UnknownPresetSnafu;
use crate::error::forest::UnknownSnafu as ForestUnknownSnafu;
use crate::error::spawn::GateSnafu as SpawnGateSnafu;
use crate::error::spawn::LandedSnafu as SpawnLandedSnafu;
use crate::error::spawn::SpawnError;
use crate::error::spawn::UnknownSnafu as SpawnUnknownSnafu;
use crate::supervisor::file_watch;
use crate::supervisor::forest;
use crate::supervisor::progress;
use crate::supervisor::progress::Emitter;
use crate::supervisor::spawn::RaiseReason;
use crate::supervisor::watcher;
use crate::wire::ConfigDiff;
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
const LANDING_LIMIT: Duration = Duration::from_secs(60);

/// One summon's result: the handle (alive or corpse — the caller keeps it)
/// plus whether the attempt actually executed. `outcome: Err` means the
/// process is `Crashed(SpawnFailed)` with the wreckage on record.
/// The restart verb's two shapes, told apart for the caller: the
/// rite CONCLUDED (the receipt speaks at once — the attempt it
/// landed), the command was ACCEPTED (the hold's own watchdog is
/// doing the work detached — the streamed face follows it on the
/// state watch, the emitter riding the flip through the progress
/// slot). The plain face maps both to the same reply.
#[derive(Debug, PartialEq, Eq)]
pub enum RestartOutcome {
    /// The in-place rite walked to its end — the attempt it landed.
    Rite(u32),
    /// The retry command landed — the hold's cascade is the work, the
    /// number the attempt it is expected to start.
    Commanded(u32),
}

impl RestartOutcome {
    /// The reply's attempt number — the rite's landed attempt, or the
    /// number the cascade is expected to start.
    pub fn attempt(&self) -> u32 {
        match self {
            Self::Rite(attempt) | Self::Commanded(attempt) => *attempt,
        }
    }
}

pub struct Summoned {
    pub handle: Arc<ProcessHandle>,
    pub outcome: Result<(), SpawnError>,
}

/// One pin: a forest root with the preset it was pinned with and the
/// strong `Arc<ProcessHandle>` that keeps it alive — only pins and
/// dependents' deps vecs hold strong refs.
pub struct PinnedRoot {
    pub name: ProcessName,
    pub preset: crate::entity::PresetName,
    pub handle: Arc<ProcessHandle>,
}

/// The daemon's entity maps. `metadata` is the catalog: EVERY configured
/// process, present regardless of run state, `Arc`-shared with SSE handlers
/// (and pump & watcher threads). Metadata never holds handle Arcs — no
/// reference cycles; aliveness is a weak-ref upgrade.
pub struct Grimoire {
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
    /// or updates the entry in place (preset swap).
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
    /// target's single dep stage. Two installers: `restart-crashed`'s
    /// batch walk and the single `restart` verb's streamed face (the
    /// plain face installs nothing — its reply is the flip, no stream
    /// follows its detached cascade).
    pub progress: Mutex<HashMap<ProcessName, progress::Emitter>>,
    /// The birth claims' tokens, by name: a `claim_spawn` caller seats
    /// ONE strictly before flipping `idle`/`banished` → `summoning`,
    /// and the waking watchdog consumes it as its license to drive the
    /// raise. THE DISCRIMINATOR, construct-at-claim edition: a
    /// `summoning` state with a token seated is a birth/respawn claim
    /// (the drive raises); one without is an in-place rite's claim —
    /// `claim_repose`/`claim_revive` seat nothing — and the rite raises
    /// callside (`claimed_rite`/`swap_root`). The emitter-slot law:
    /// install-then-flip, consume-on-drive, retract-on-lost-race
    /// (pointer identity — a stranger's token is never removed).
    pub pending_raises: Mutex<HashMap<ProcessName, Arc<()>>>,
}

/// One process's watchdog seat: the command channel's sender (the
/// fire-and-forget route) and the task handle (liveness — a finished
/// task's seat is replaced at the next re-materialization).
pub struct WatchdogSeat {
    pub cmd: tokio::sync::mpsc::UnboundedSender<WatchEvent>,
    pub task: tokio::task::JoinHandle<()>,
}

/// The atomic snapshot write: a hidden tmp SIBLING of the target, then
/// the rename. The rename is the only visible step — a reader (and the
/// next boot's restore) sees either the previous good snapshot or the
/// new one, never a half-written file; a crash between the tmp write
/// and the rename leaves the previous snapshot intact and one orphaned
/// tmp, which the next dump overwrites anyway.
fn write_snapshot_file(path: &Path, content: &str) -> std::io::Result<()> {
    let tmp = tmp_sibling(path);
    std::fs::write(&tmp, content)?;
    std::fs::rename(&tmp, path)
}

/// Wrap the stamp row inside a screen capture so it carries the full
/// banner style. `body` is the stamp's glyph run (the banner line minus
/// its SGR wrap and row separator) — unique within the capture by its
/// timestamp. Two shapes, by the diff-capture's own law (SGR only at
/// attribute transitions):
/// - the row already starts with `\x1b[2m` (it transitioned from a
///   normal-attr row): the header stands, only the RESET is added;
/// - the row has no SGR of its own (it followed a banner and
///   inherited the dim wordlessly): the whole row is wrapped
///   `\x1b[2m…\x1b[0m`.
///
/// A row terminated by no separator (the capture's last row on a full
/// screen) is repaired without one. `None` — leave the capture as-is —
/// when the glyphs match nothing contiguous (a stamp that WRAPPED on a
/// narrow screen): the grid's truth is dim either way, so the loss is
/// cosmetic and bounded.
fn wrap_stamp_row(capture: &str, body: &str) -> Option<String> {
    if body.is_empty() {
        return None;
    }
    let with_separator = format!("{body}\r\n");
    // The row's seat: separator-terminated, or the capture's bare last
    // row (a full screen).
    let (at, separator) = capture
        .rfind(&with_separator)
        .map(|at| (at, "\r\n"))
        .or_else(|| capture.rfind(body).map(|at| (at, "")))?;
    let glyphs_len = body.len();
    let head = &capture[..at];
    let glyphs = &capture[at..at + glyphs_len];
    let styled = if head.ends_with("\x1b[2m") {
        format!("{glyphs}\x1b[0m{separator}")
    } else {
        format!("\x1b[2m{glyphs}\x1b[0m{separator}")
    };
    Some(format!("{head}{styled}{}", &capture[at + glyphs_len..]))
}

/// The sacrificial half's path: a dotted sibling of the target
/// (`postgres.snapshot` → `.postgres.snapshot.tmp`) — same directory,
/// same filesystem, so the rename is atomic; hidden, so a directory
/// listing of the operator's snapshots shows only the real files.
fn tmp_sibling(path: &Path) -> PathBuf {
    path.with_file_name(format!(
        ".{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("snapshot")
    ))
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
        let mut metadata = HashMap::new();
        for (name, node) in &resolved.processes {
            metadata.insert(
                name.clone(),
                Arc::new(ProcessMetadata::new(
                    node.presets.clone().into_iter().collect(),
                    node.default_pin_preset.clone(),
                    node.default_dep_preset.clone(),
                    server.rows,
                    server.cols,
                    usize::try_from(server.scrollback)
                        .expect("u32 scrollback fits usize on every unix target"),
                )),
            );
        }
        let grimoire = Self {
            metadata: parking_lot::RwLock::new(metadata),
            handles: RwLock::new(HashMap::new()),
            pins: RwLock::new(Vec::new()),
            events: broadcast::channel(EVENT_CAPACITY).0,
            boot_geometry: ScreenGeometry {
                rows: server.rows.get(),
                cols: server.cols.get(),
                scrollback: server.scrollback,
            },
            watchdogs: Mutex::new(HashMap::new()),
            progress: Mutex::new(HashMap::new()),
            pending_raises: Mutex::new(HashMap::new()),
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

    /// Seat the birth claim's token — strictly BEFORE the claim's flip
    /// (`claim_spawn`), so the waking drive finds its license in place.
    /// THE SEAT IS FIRST-COME: a rival birth claim's install never
    /// overwrites a seated token (the drive may not have consumed it
    /// yet — an overwrite would leave the map empty and the mark
    /// unlicensed). The returned token is the caller's OWN for a
    /// lost-race retraction ([`Grimoire::retract_raise`]); when a
    /// rival's token was already seated, the returned token is not in
    /// the map and the retraction is a no-op by pointer identity.
    pub fn request_raise(&self, name: &ProcessName) -> Arc<()> {
        let token = Arc::new(());
        self.pending_raises
            .lock()
            .entry(name.clone())
            .or_insert_with(|| Arc::clone(&token));
        token
    }

    /// Undo an install whose claim lost its race — the walk's OWN token
    /// is removed (pointer identity: the clone it seated matches, a
    /// stranger's seat never does). A rival birth claim's license stays
    /// seated for its own drive.
    pub fn retract_raise(&self, name: &ProcessName, token: &Arc<()>) {
        let mut slots = self.pending_raises.lock();
        if slots
            .get(name)
            .is_some_and(|seated| Arc::ptr_eq(seated, token))
        {
            slots.remove(name);
        }
    }

    /// The drive's license check: a birth/respawn claim's token, taken
    /// once. `false` = a rite's claim (`claim_repose`/`claim_revive`
    /// seat nothing) — the drive stands down; the rite raises callside.
    pub fn take_raise_request(&self, name: &ProcessName) -> bool {
        self.pending_raises.lock().remove(name).is_some()
    }

    /// The construction's tail, the dump's mirror: seed every
    /// snapshot-configured process's fresh screen from its file. The
    /// screen-persistence rule (never reset across attempts) spans daemon
    /// restarts for snapshot processes; a restore brings back SCREEN
    /// CONTENT only —
    /// the attempt counter and `last_death` stay fresh, the restored
    /// history visibly the previous life, the summary's `restarts`
    /// counting THIS daemon's attempts.
    ///
    /// The rules, one per line:
    /// - A process without `snapshot_file` restores nothing — every
    ///   existing config keeps its meaning untouched.
    /// - A MISSING file is the everyday no-op (first boot, fresh
    ///   world): the fresh screen as today, silently.
    /// - An unreadable file (permissions, vanished parent) is warned
    ///   and skipped — never worth failing a boot over.
    /// - A file that does not carry the dump separator — the
    ///   snapshot's SIGNATURE — is not ours (corrupt, truncated by
    ///   foreign hands, a user's stray file at the path): warned and
    ///   skipped, the screen boots fresh. A snapshot is runtime data,
    ///   not config; the fail-fast law stays with explicit config,
    ///   this is the daemon's own checkpoint.
    /// - A recognized file replays BYTE-FAITHFULLY: the dump is a
    ///   replay-safe capture (SGR runs and row separators, one
    ///   trailing cursor-restore), so processing it into the fresh
    ///   parser rebuilds the visible grid AND seats the cursor exactly
    ///   where the previous daemon's sat — the previous life reads as
    ///   everything-before-the-line.
    /// - The restore edge SPEAKS: `restored from snapshot` rides the
    ///   banner voice AFTER the restored content, timestamped at the
    ///   boot. Across one restart cycle the seam reads stamped on BOTH
    ///   sides: `dumped to snapshot` at T1, `restored from snapshot`
    ///   at T2, stacking honestly across further cycles.
    pub fn restore_snapshots(&self) {
        // Name-sorted: the walk order is deterministic even though the
        // catalog's iteration is not.
        let metadata = self.metadata.read();
        let mut names: Vec<&ProcessName> = metadata.keys().collect();
        names.sort();
        for name in names {
            let meta = &metadata[name];
            // Every preset's instruction carries the same PROCESS-level
            // path; any of them answers it.
            let Some(path) = meta.snapshot_file() else {
                continue;
            };
            let raw = match std::fs::read(&path) {
                Ok(raw) => raw,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    // The everyday no-op: first boot, fresh world.
                    continue;
                }
                Err(error) => {
                    tracing::warn!(
                        process = %name.as_str(),
                        snapshot = %path.display(),
                        error = %error,
                        "the screen snapshot exists but could not be read; booting fresh"
                    );
                    continue;
                }
            };
            // THE SIGNATURE: only our own dumps restore.
            let text = String::from_utf8_lossy(&raw);
            if !text.contains("dumped to snapshot") {
                tracing::warn!(
                    process = %name.as_str(),
                    snapshot = %path.display(),
                    "the file at snapshot_file carries no dump separator — not \
                     a necroproc snapshot; booting fresh"
                );
                continue;
            }
            // Byte-faithful replay: the dump's capture seats the fresh
            // parser exactly where the previous daemon's screen stood.
            meta.screen.lock().process(&raw);
            // THE EDGE: after the content — the previous life reads as
            // everything-before-the-line. Idle process, no selection:
            // the default-pin preset speaks (the default-pin ruling).
            meta.write_banner("restored from snapshot");
        }
    }

    /// Look up a catalog entry by name — the SSE/output handlers' 404 line.
    pub fn metadata(&self, name: &ProcessName) -> Option<Arc<ProcessMetadata>> {
        self.metadata.read().get(name).cloned()
    }

    /// The resize verb's whole body: write the named process's geometry
    /// watchable, then send the `Resize` command into its watchdog — the
    /// drive does the rest: the screen truth (`set_size` + the boundary
    /// banner through both mouths), the live PTY re-winsize + SIGWINCH,
    /// and the `Resized` broadcast. The verb reads the stored value to
    /// answer the receipt's truth: `true` iff the stored geometry
    /// actually changed — an unchanged write answers an empty `resized`
    /// and the drive's own comparison (the separator's dedup rule) fires
    /// nothing at all.
    pub fn resize_one(&self, name: &ProcessName, rows: NonZeroU16, cols: NonZeroU16) -> bool {
        let Some(meta) = self.metadata.read().get(name).cloned() else {
            return false;
        };
        let stored = meta.geometry.borrow().clone();
        let changed = stored.rows != rows.get() || stored.cols != cols.get();
        meta.geometry.send_replace(ScreenGeometry {
            rows: rows.get(),
            cols: cols.get(),
            scrollback: stored.scrollback,
        });
        // The command: fire-and-forget — the drive serializes behind
        // whatever raise/kill it is walking and applies the fact after.
        if let Some(cmd) = self.cmd_tx(name) {
            let _ = cmd.send(WatchEvent::Resize);
        } else {
            // THE UNBORN: no watchdog — no handle, no pty, nothing to
            // serialize behind. The fact is stored (the raise creates
            // the pty at it) and the PARSER takes the size now; the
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
                watcher::run(name.clone(), meta, rx, Arc::clone(&grimoire)).await;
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

    /// The authoritative holder query: will `dep` die when `released_by`
    /// lets its ref go? TRUE iff no pin holds it and no OTHER process's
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
        if self.is_pinned(dep) {
            return false;
        }
        !self.metadata.read().iter().any(|(other, meta)| {
            other != released_by && meta.deps.lock().iter().any(|held| &held.name == dep)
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
        self.metadata.read().values().all(|meta| {
            !matches!(
                *meta.state.borrow(),
                State::Summoning
                    | State::Rising
                    | State::Alive
                    | State::Degraded
                    | State::Dying
                    // The retry cascade's command state is a `*-ing`
                    // state: a shutdown racing a retry waits it out
                    // (the flip settles within the gate's window or
                    // the kill claims first).
                    | State::RetryingDeps
            )
        })
    }

    /// The settle ritual's tail: dump every snapshot-configured
    /// process's screen to its file. Called once, inside the
    /// once-guarded shutdown cascade after the grimoire rests —
    /// children reaped, pump threads finished, so the screen is quiet
    /// and the capture is final; and before the farewell ends the SSE
    /// bodies and serve's epilogue unlinks the runtime files, so both
    /// goodbye triggers (ctrl-c and `POST /shutdown`) dump exactly
    /// once, into streams still attached.
    ///
    /// The rules, one per line:
    /// - A process without `snapshot_file` writes nothing.
    /// - A never-summoned process writes nothing — the screen is
    ///   pristine (the attempts counter is the birth certificate);
    ///   dumping an empty history would fabricate one.
    /// - The dump edge SPEAKS like any banner: the stamp rides
    ///   [`ProcessMetadata::write_banner`] — screen + fan-out, the
    ///   streams still attached — landing IN THE FLOW (the row right
    ///   after the screen's last content, the viewport's emptiness
    ///   trailing it), and the call hands back the exact bytes spoken,
    ///   the file's copy repaired against them.
    /// - The file's stamp is SELF-STYLED: the diff-based capture only
    ///   emits SGR at attribute transitions, so a stamp following a
    ///   banner would inherit its dim wordlessly and the file's stamp
    ///   row would carry no dim header of its own (a tail or suffix
    ///   replay would read the boundary bright). The capture's copy of
    ///   the stamp row — its text is verbatim the spoken line's glyphs
    ///   (one build, one speak, one timestamp) — is given the line's
    ///   own SGR wrap. A stamp that WRAPPED on a narrow screen has no
    ///   contiguous row to match: the capture stands as-is and the
    ///   stamp rides continuity-dim, cosmetic only — the grid's truth
    ///   (what the TUI renders) is dim either way.
    /// - The write is atomic (tmp + rename): a crash mid-write leaves
    ///   the previous good snapshot intact; the tmp is the sacrificial
    ///   half, the rename the only visible step.
    /// - A failure (unwritable path, vanished parent) is warned and
    ///   skipped — a snapshot is the daemon's own checkpoint, runtime
    ///   data, never worth failing a goodbye over.
    pub fn dump_snapshots(&self) {
        // Name-sorted: the walk order is deterministic even though the
        // catalog's iteration is not.
        let metadata = self.metadata.read();
        let mut names: Vec<&ProcessName> = metadata.keys().collect();
        names.sort();
        for name in names {
            let meta = &metadata[name];
            // Every preset's instruction carries the same PROCESS-level
            // path; any of them answers it.
            let Some(path) = meta.snapshot_file() else {
                continue;
            };
            if meta.attempts.load(std::sync::atomic::Ordering::Relaxed) == 0 {
                continue;
            }
            // THE STAMP, spoken like any banner — ONE call builds,
            // speaks, and hands back the exact bytes the screen
            // received, so the file's copy can be repaired against
            // them without re-building (and re-timestamping) a second
            // line.
            let line = meta.write_banner("dumped to snapshot");
            // The capture: the stamp is IN THE FLOW, the row right
            // after the screen's last content.
            let capture = {
                let screen = meta.screen.lock();
                super::super::server::screen_dump(screen.screen())
            };
            // THE REPAIR: the capture's copy of the stamp row must
            // carry the line's own dim bytes. The diff-based capture
            // emits SGR only at attribute transitions, so the row
            // either already has the header (transitioning from a
            // normal row — add the reset) or inherited the dim
            // wordlessly (following a banner — wrap the row whole).
            // The glyphs match by construction — the row was this very
            // line — and the timestamp makes the match unique.
            let body = line
                .strip_prefix("\x1b[2m")
                .and_then(|rest| rest.strip_suffix("\x1b[0m\r\n"))
                .unwrap_or_default();
            let content = wrap_stamp_row(&capture, body).unwrap_or(capture);
            if let Err(error) = write_snapshot_file(&path, &content) {
                tracing::warn!(
                    process = %name.as_str(),
                    snapshot = %path.display(),
                    error = %error,
                    "the screen snapshot could not be written; continuing the goodbye"
                );
            }
        }
    }

    /// The live instantiation of a process, if one exists — the weak-ref
    /// upgrade. `None` ⇒ `Idle`/`Banished`: metadata-only, no threads.
    pub fn handle(&self, name: &ProcessName) -> Option<Arc<ProcessHandle>> {
        let weak = self.handles.read().get(name).cloned()?;
        weak.upgrade()
    }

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
        let prior_state = *meta.state.borrow();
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
        let outcome = match *meta.state.borrow() {
            State::Alive | State::Degraded | State::DepsFailed => Ok(()),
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
            let state = *rx.borrow_and_update();
            match state {
                State::Alive | State::Degraded | State::DepsFailed | State::Crashed(_) => {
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
                return Err(*rx.borrow());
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
            kill_tx,
            state_lock: parking_lot::Mutex::new(()),
            probe: parking_lot::Mutex::new(None),
        });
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

    /// Wire the strong dep refs for one raised node (the forest's
    /// keep-alive). Only ever called after the node's gate opened — every
    /// dep is `Alive` and instantiated, so the upgrades cannot fail; a
    /// breach is a walk bug and panics loudly rather than silently
    /// dropping a keep-alive edge.
    fn upgrade_deps(
        &self,
        node: &ProcessName,
        instruction: &ProcessInstruction,
    ) -> Vec<Arc<ProcessHandle>> {
        instruction
            .depends_on
            .iter()
            .map(|dep| {
                self.handle(dep).unwrap_or_else(|| {
                    panic!("walk invariant breached: dep {dep} of {node} is not instantiated")
                })
            })
            .collect()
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
    async fn raise_gated(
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
        // THE BIRTH TOKEN, seated strictly before the flip — the waking
        // drive's license (a rite's claim seats none; the drive stands
        // down). Retracted on a lost race, OUR token only.
        let token = self.request_raise(name);
        match claim_spawn(&meta, name) {
            Ok(_prior) => {
                // Selection strictly before anything waits or spawns —
                // clients see what this node WILL run while it is gated,
                // the banner and the death edge speak the right preset.
                meta.selection.send_replace(Some(instruction.clone()));
            }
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
                    meta.selection.send_replace(Some(instruction.clone()));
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

        // CONSTRUCT AT CLAIM — the registry law's order: the handle
        // exists BEFORE the wait, and THIS walk's Arc is the life
        // support across the awaited landing ("create, insert, THEN
        // subscribe" — the walk can never lose the raise to a dropped
        // handle). The watchdog's drive upgrades the same handle
        // transiently; it keeps nothing.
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
        let state = *meta.state.borrow();
        match state {
            State::Alive | State::Degraded | State::DepsFailed | State::Crashed(_) => Ok(handle),
            state => ForestGateSnafu {
                name: name.clone(),
                state,
            }
            .fail(),
        }
    }

    /// THE preset-selection verb: pin `name` and auto-start its
    /// transitive closure. Two phases — the forest plans the whole
    /// closure first (validation errors fire before anything spawns), every
    /// selection watch is populated while all nodes are still `Idle`, then
    /// the gated topological spawn runs: already-`Alive` nodes are reused
    /// (one instantiation per name), fresh ones raise behind their gates,
    /// and a divergent root choice executes the preset-swap recipe on the
    /// SAME handle. Idempotent: re-pinning with the resolved preset is a
    /// no-op.
    ///
    /// Returns the preset the pin resolved to (explicit or the default-pin
    /// preset).
    pub async fn pin(
        self: &Arc<Self>,
        name: &ProcessName,
        choice: Option<&crate::entity::PresetName>,
        gate: Duration,
        progress: Option<&Emitter>,
    ) -> Result<crate::entity::PresetName, ForestError> {
        let meta = self
            .metadata(name)
            .ok_or_else(|| ForestUnknownSnafu { name: name.clone() }.build())?;
        let resolved = match choice {
            Some(preset) => {
                if !meta.contains_preset(preset) {
                    return UnknownPresetSnafu {
                        name: name.clone(),
                        preset: preset.clone(),
                    }
                    .fail();
                }
                preset.clone()
            }
            None => meta.default_pin_name(),
        };

        // Idempotent re-pin: same root, same resolved preset — nothing to
        // do (the closure it raised is already up or already awaiting its
        // rite).
        if self
            .pins
            .read()
            .iter()
            .find(|pin| &pin.name == name)
            .is_some_and(|existing| existing.preset == resolved)
        {
            return Ok(resolved);
        }

        // Phase ONE — selection: the full closure, validated (missing
        // deps, cycles with the chain) before anything spawns.
        let plan = forest::plan_closure(&self.metadata.read(), name, Some(&resolved))?;

        // The root's ACTIVE preset is captured BEFORE any population: it
        // decides reuse-vs-swap in the execution loop (the populated
        // selection must never influence that verdict) — and its whole
        // BIRTH instruction rides along: THE BIRTH GRACE the swap's
        // kills walk. THE EARLY ANNOUNCE (user ruling): the preset
        // announcement lands right after the validation — this
        // population IS that announce for the pin voice — so the user
        // sees the chosen preset immediately; the swap's kills then
        // walk the captured grace (carried by the Retire event), never
        // the rewritten selection.
        let root_birth = meta.selection.borrow().clone();
        // THE STREAM'S STAGE NAME, chosen upfront: a divergent root
        // swap runs the swap recipe later in the loop (kill, postmortem,
        // the NEW preset's closure already proven before it), so its
        // closure stage is `waiting-new-deps`; every other walk's
        // closure stage is `waiting-healthy-deps`. The closure itself
        // walks identically either way — only the name differs.
        // THE ENTRY-TIME ACTIVE PRESET — the retry-protection guard's
        // truth: a `retrying-deps` root holds an IN-FLIGHT retry whose
        // raise target is the selection, read before any rewrite.
        let root_active_at_entry = meta
            .selection
            .borrow()
            .as_ref()
            .map(|selected| selected.preset.clone());
        // THE STREAM'S STAGE NAME, chosen upfront: a divergent root swap
        // runs the swap recipe later in the loop (kill, postmortem, the
        // NEW preset's closure proven before it), so its closure stage is
        // `waiting-new-deps`; every other walk's is `waiting-healthy-deps`.
        let swap_ahead =
            root_active_at_entry.is_some() && root_active_at_entry.as_ref() != Some(&resolved);
        // THE RETRY-PROTECTION SKIP: a `retrying-deps` root holds an
        // IN-FLIGHT retry whose raise target is the selection — a
        // different-preset pin would rewrite that target under the
        // running cascade (the execution loop refuses the pin, but the
        // rewrite would already have landed). Every other swapping
        // root — live, corpse, hold — is populated RIGHT HERE: the
        // announce, straight after the validation.
        let root_swap_pending = {
            let state = *meta.state.borrow();
            matches!(state, State::RetryingDeps) && root_active_at_entry.as_ref() != Some(&resolved)
        };
        // Populate every closure selection watch NOW, while all nodes are
        // still Idle — clients see what each node WILL run. `touched`
        // records the watches this walk actually changed (a reused node
        // with an identical selection fires nothing and is not ours to
        // clear on rollback).
        let mut touched: Vec<ProcessName> = Vec::new();
        for node in &plan.order {
            if root_swap_pending && node == name {
                continue;
            }
            let instruction = &plan.instructions[node];
            let changed = self.metadata.read()[node]
                .selection
                .send_if_modified(|slot| {
                    if slot.as_ref() != Some(instruction) {
                        *slot = Some(instruction.clone());
                        true
                    } else {
                        false
                    }
                });
            if changed {
                touched.push(node.clone());
            }
        }

        // Phase TWO — gated topological spawn. `keep` holds every freshly
        // raised Arc until its dependent's deps vec (or the pins entry)
        // takes over: between raise and wiring nothing else holds it, and
        // dropping the set on failure runs the prune cascade over exactly
        // what this walk spawned.
        let mut keep: Vec<Arc<ProcessHandle>> = Vec::new();
        let mut root_handle: Option<Arc<ProcessHandle>> = None;
        // The closure's stage speaks ONCE per walk, at the walk's
        // ENTRY into the closure — the first closure node about to
        // raise — not at the root's own gate: the stage names the
        // wait, and the wait is the closure's rising, however long it
        // runs (a client detaching at the walk's first move must catch
        // the whole of it).
        let mut closure_stage_spoken = false;
        let execution = async {
            for node in &plan.order {
                let instruction = plan.instructions[node].clone();
                let node_meta = Arc::clone(&self.metadata.read()[node]);
                let is_root = node == name;
                // A raise in flight (the birth mark's drive — the handle
                // may already exist while the exec still runs): await its
                // landing, then re-evaluate this node against the landed
                // state. One node, possibly several beats. THE ACTIVE
                // PRESET reads AFTER the landing: under the birth law the
                // birth drive announces the body into the selection — the
                // landing-time selection IS what the current attempt was
                // born under, and the reuse-vs-swap verdict reads it,
                // never a pre-birth capture.
                let existing = {
                    let state = *node_meta.state.borrow();
                    if matches!(state, State::Summoning | State::Rising) {
                        // The seat must exist for the in-flight mark to
                        // ever be consumed — a birth-claimed node in a
                        // hand-built grimoire has none until this call.
                        self.ensure_watchdog(node, Arc::clone(&node_meta));
                        let mut rx = node_meta.state.subscribe();
                        let deadline = std::time::Instant::now() + LANDING_LIMIT;
                        loop {
                            let seen = *rx.borrow_and_update();
                            if !matches!(seen, State::Summoning | State::Rising) {
                                break self.handle(node).filter(|_| {
                                    !matches!(
                                        *node_meta.state.borrow(),
                                        State::Banished | State::Dying
                                    )
                                });
                            }
                            if std::time::Instant::now() >= deadline {
                                return ForestGateSnafu {
                                    name: node.clone(),
                                    state: seen,
                                }
                                .fail();
                            }
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                    } else if matches!(state, State::Banished | State::Dying) {
                        None // stale husk (or mid-teardown): spawn-family
                    } else {
                        self.handle(node)
                    }
                };
                match existing {
                    Some(handle) => {
                        let state = *node_meta.state.borrow();
                        match state {
                            State::Alive
                            | State::Degraded
                            | State::Crashed(_)
                            | State::DepsFailed
                                if is_root
                                    && root_active_at_entry.is_some()
                                    && root_active_at_entry.as_ref() != Some(&resolved) =>
                            {
                                // THE PRESET-SWAP RECIPE — all four
                                // start shapes, one walk: two live
                                // states, a corpse, a deps-failed
                                // hold (the latter two have no child
                                // to kill; the retire's teardown
                                // finds nothing). The claim first
                                // (rival rites serialize); the recipe
                                // gates, aborts-retention or raises.
                                // The claim rode only — the recipe
                                // owns both outcome paths.
                                let _prior = claim_repose(&node_meta, node)?;
                                let secured = self.upgrade_deps(node, &instruction);
                                self.swap_root(Swap {
                                    handle: &handle,
                                    meta: &node_meta,
                                    root: node,
                                    instruction: &instruction,
                                    secured,
                                    birth_grace: root_birth
                                        .as_ref()
                                        .map(|birth| birth.stop_timeout)
                                        .unwrap_or(crate::entity::DEFAULT_STOP_TIMEOUT),
                                    reason: RaiseReason::PresetSwap,
                                    gate,
                                    move_record: false,
                                    progress,
                                    was_live: matches!(state, State::Alive | State::Degraded),
                                })
                                .await?;
                                root_handle = Some(handle);
                            }
                            State::Alive | State::Degraded => {
                                // Reuse — the instantiation stays. The
                                // root's Arc is kept for the pins entry;
                                // a reused dep's holder is its dependent.
                                if is_root {
                                    root_handle = Some(handle);
                                }
                            }
                            State::Crashed(_) | State::DepsFailed => {
                                // A corpse or a hold in the closure is
                                // LEFT AS IT STANDS — the pin never
                                // revives one (restart is the retry
                                // verb); the dependent's gate reads
                                // the terminal state and marks the
                                // DEPENDENT deps-failed (retention,
                                // downward). THE ROOT TOO — the pin
                                // law: successful beside validation
                                // failure, so pinning a crashed or
                                // deps-failed process DOES NOTHING:
                                // same preset, the entry installs, the
                                // state is the outcome. A different
                                // preset never reaches this arm (the
                                // swap recipe above took it — the
                                // corpse swap, no pty to kill).
                                if is_root {
                                    root_handle = Some(handle);
                                }
                            }
                            State::RetryingDeps => {
                                // An in-flight retry owns the node: its
                                // raise target is the selection, read
                                // before any rewrite. Same preset — the
                                // member settles on its own (the gate
                                // waits it out) and the root's entry
                                // installs. A DIFFERENT-preset root
                                // would swap the record while the
                                // retry lands the old body — the one
                                // non-validation refusal left, spoken
                                // honestly.
                                if is_root && root_active_at_entry.as_ref() != Some(&resolved) {
                                    return ForestGateSnafu {
                                        name: node.clone(),
                                        state,
                                    }
                                    .fail();
                                }
                                if is_root {
                                    root_handle = Some(handle);
                                }
                            }
                            _ => {
                                // Transient busy (`Summoning`/`Rising`/
                                // `Dying`) — the state whitelist
                                // refuses (a rival walk's race guard).
                                return ForestGateSnafu {
                                    name: node.clone(),
                                    state,
                                }
                                .fail();
                            }
                        }
                    }
                    None => {
                        // THE DEP STAGE: spoken when the walk ENTERS
                        // the closure — the first closure node about
                        // to raise — once per walk (the emitter's
                        // dedupe would collapse repeats anyway), no
                        // matter how deep the closure runs, and the
                        // closure nodes' own spawns stay silent (their
                        // truth rides the lifecycle stream; only the
                        // TARGET's raise reports pre-spawn/spawn — the
                        // emitter passes to the root's raise alone).
                        // A walk whose closure raises nothing (every
                        // member reused or left as it stands) sat in
                        // no wait — no stage.
                        if let Some(emitter) = progress
                            && !is_root
                            && !closure_stage_spoken
                        {
                            closure_stage_spoken = true;
                            if swap_ahead {
                                emitter.waiting_new_deps();
                            } else {
                                emitter.waiting_healthy_deps();
                            }
                        }
                        let handle = self
                            .raise_gated(
                                node,
                                &instruction,
                                gate,
                                if is_root { progress } else { None },
                            )
                            .await?;
                        if is_root {
                            // The fresh root's keep-alive until the pins
                            // entry takes over at the end of the walk.
                            root_handle = Some(handle);
                        } else {
                            // A fresh dep is kept until its dependent's
                            // deps vec takes over (later in topo order).
                            keep.push(handle);
                        }
                    }
                }
            }
            Ok(())
        };

        match execution.await {
            Ok(()) => {
                let root = root_handle.expect("the walk always settles the root");
                // The root's edges, (re)wired onto the catalog entry:
                // identical content for a reuse (a refresh, nothing
                // cascades), the new closure for a swap — the swap's old
                // vec was already released there.
                *self
                    .metadata(name)
                    .expect("the pinned root is cataloged")
                    .deps
                    .lock() = self.upgrade_deps(name, &plan.instructions[name]);
                let mut pins = self.pins.write();
                match pins.iter_mut().find(|pin| &pin.name == name) {
                    Some(entry) => entry.preset = resolved.clone(),
                    None => pins.push(PinnedRoot {
                        name: name.clone(),
                        preset: resolved.clone(),
                        handle: Arc::clone(&root),
                    }),
                }
                let _ = self.events.send(LifecycleEvent::Pinned {
                    name: name.clone(),
                    preset: resolved.clone(),
                });
                Ok(resolved)
            }
            Err(err) => {
                // Rollback: spawned nodes die via the cascade when `keep`
                // drops at scope end (their banishes clear their own
                // selections); a swap root is intentionally left with its
                // NEW selection (restart targets the new preset). Fresh
                // selections on never-raised nodes clear here.
                for node in touched {
                    if let Some(meta) = self.metadata(&node).filter(|meta| {
                        matches!(*meta.state.borrow(), State::Idle | State::Banished)
                    }) {
                        meta.selection.send_replace(None);
                    }
                }
                Err(err)
            }
        }
    }

    /// Release a pin: the process stops ONLY when nothing else holds
    /// it — pinned dependents' deps vecs keep it alive (Alive-but-unpinned
    /// is valid); the last release flips the `dying` mark and AWAITS the
    /// banish, the kill ladder walked to its end before the reply. The
    /// watchdog owns the whole death path: ladder, banner, postmortem
    /// walk, `Banished`, and the prune cascade over the catalog entry's
    /// keep-alive vec.
    pub async fn unpin(&self, name: &ProcessName) -> Result<(), ForestError> {
        self.metadata(name)
            .ok_or_else(|| ForestUnknownSnafu { name: name.clone() }.build())?;
        {
            let mut pins = self.pins.write();
            let index = pins
                .iter()
                .position(|pin| &pin.name == name)
                .ok_or_else(|| NotPinnedSnafu { name: name.clone() }.build())?;
            let _released = pins.remove(index);
            let _ = self
                .events
                .send(LifecycleEvent::Unpinned { name: name.clone() });
        }

        // THE UNPIN LATCH, structurally: another holder (a pinned
        // dependent's keep-alive vec) means this release stops nothing —
        // the node stays alive, merely unpinned. Sole-held, the flip is
        // the whole kill command: the watchdog walks the ladder and
        // lands `Banished`; the released Arc (dropped at scope end)
        // re-speaks the mark idempotently — nothing else.
        if let Some(meta) = self.metadata(name)
            && self.solely_held(name, name)
        {
            meta.state.send_if_modified(|state| {
                if matches!(state, State::Dying | State::Banished) {
                    false
                } else {
                    *state = State::Dying;
                    true
                }
            });
            // THE AWAIT: the reply lands at rest — the ladder walked,
            // the child reaped, the cascade's first drops fired.
            let mut rx = meta.state.subscribe();
            let deadline = std::time::Instant::now() + LANDING_LIMIT;
            loop {
                let current = *rx.borrow_and_update();
                if matches!(current, State::Banished) {
                    break;
                }
                if std::time::Instant::now() >= deadline {
                    tracing::warn!(name = %name.as_str(), "the unpin's banish never landed in time");
                    break;
                }
                if rx.changed().await.is_err() {
                    break;
                }
            }
        }
        Ok(())
    }

    /// The retry's affected closure: `root` plus every `Crashed |
    /// DepsFailed` node reachable over the selections' dep edges —
    /// satisfied middles are traversed, never collected (a healthy or
    /// idle middle can still gate a crashed leaf). The selections ARE
    /// the cascade's own truth — the flips and the gate read each
    /// node's fresh body from its selection — so this walk reaches
    /// exactly the set the cascade will put to work. Read BEFORE the
    /// flip, it is the streamed dialog's cast. BFS order: the root
    /// first, each depth beneath it.
    pub fn retry_closure(&self, root: &ProcessName) -> Vec<ProcessName> {
        let mut closure = vec![root.clone()];
        let mut seen: HashSet<ProcessName> = HashSet::from([root.clone()]);
        let mut queue = VecDeque::from([root.clone()]);
        while let Some(name) = queue.pop_front() {
            let Some(meta) = self.metadata(&name) else {
                continue;
            };
            let deps = meta
                .selection
                .borrow()
                .as_ref()
                .map(|instruction| instruction.depends_on.clone())
                .unwrap_or_default();
            for dep in deps {
                if seen.insert(dep.clone()) {
                    if let Some(dep_meta) = self.metadata(&dep)
                        && matches!(
                            *dep_meta.state.borrow(),
                            State::Crashed(_) | State::DepsFailed
                        )
                    {
                        closure.push(dep.clone());
                    }
                    queue.push_back(dep);
                }
            }
        }
        closure
    }

    /// The corrective rite: revive a `Crashed` process, bounce an
    /// `Alive` one, or RETRY a `deps-failed` one — IN PLACE (same
    /// handle, same Arc slot; dependents unaffected). Two behaviors,
    /// told apart for the caller ([`RestartOutcome`]): on
    /// `deps-failed` the verb is the retry cascade's COMMAND — an
    /// atomic flip to `retrying-deps` (the process's own watchdog
    /// flips the unsatisfied deps, awaits the gate, raises; the reply
    /// is immediate and detached, the attempt number the cascade is
    /// expected to start) and a streamed face's emitter rides the
    /// flip through the progress slot, the watchdog speaking the
    /// cascade's stages into it. On `crashed`/`alive` the regular
    /// rite: re-gate on the current selection's deps; a gate failure
    /// leaves a `Crashed` corpse as `Crashed(RestartFailed)` and an
    /// untouched live attempt as `Alive`. The attempt number that
    /// just started (or is about to).
    pub async fn restart(
        &self,
        name: &ProcessName,
        gate: Duration,
        progress: Option<&Emitter>,
    ) -> Result<RestartOutcome, ForestError> {
        let meta = self
            .metadata(name)
            .ok_or_else(|| ForestUnknownSnafu { name: name.clone() }.build())?;
        let handle = self
            .handle(name)
            .ok_or_else(|| NotSummonedSnafu { name: name.clone() }.build())?;
        // THE STREAM'S SLOT, seated before the flip: the waking
        // watchdog consumes the slot when it drives the cascade, so
        // the emitter must be in place before the mark it follows. A
        // flip that loses its race retracts the seat (channel
        // identity — a rival walk's install stays).
        if let Some(emitter) = progress {
            self.install_progress(name, emitter.clone());
        }
        // THE RETRY COMMAND: a deps-failed hold restarts
        // through the cascade — the atomic flip is the whole verb; the
        // watchdog does the rest detached. A rival that claimed first
        // loses the flip (`send_modify`'s condition) and the regular
        // path below refuses on the busy state.
        // send_if_modified: a lost flip bumps nothing (the ghost-notify
        // wedge — see claim_spawn).
        let commanded = meta.state.send_if_modified(|state| {
            if matches!(state, State::DepsFailed) {
                *state = State::RetryingDeps;
                true
            } else {
                false
            }
        });
        if commanded {
            tracing::info!(name = %name.as_str(), "the retry command landed — the cascade is running");
            return Ok(RestartOutcome::Commanded(
                meta.attempts.load(Ordering::Relaxed) + 1,
            ));
        }
        // THE FLIP LOST: a rival's claim owned the state — the slot
        // must not hold this walk's emitter for some later command's
        // cascade. The rite below streams through its own parameter.
        if let Some(emitter) = progress {
            self.retract_progress(name, emitter);
        }
        // The birth capture: the kill half and the dep re-gate speak
        // it — the attempt dies under the grace it was born under.
        let birth = meta.selection.borrow().clone().ok_or_else(|| {
            ForestGateSnafu {
                name: name.clone(),
                state: *meta.state.borrow(),
            }
            .build()
        })?;
        // THE TEMPO's raise half: the fresh body re-derives from the
        // synced view — "restart it manually" is how a post-apply
        // config takes effect.
        let fresh = meta.fresh_instruction(&birth);
        let prior = claim_repose(&meta, name)?;
        let reason = match prior {
            State::Crashed(_) => RaiseReason::Revive,
            _ => RaiseReason::ManualRestart,
        };
        self.claimed_rite(
            Rite {
                handle: Arc::clone(&handle),
                meta: Arc::clone(&meta),
                fresh: fresh.clone(),
                prior,
                reason,
            },
            gate,
            progress,
        )
        .await
        .map(RestartOutcome::Rite)
    }

    /// THE FILE-CHANGE RESTART: the per-process file
    /// watcher's restart classification landed — a watched `env_file`
    /// feeding the SELECTED preset of a RUNNING process changed. The
    /// same in-place rite the restart verb walks, under the
    /// `file-change` voice: the fresh body re-derives from the synced
    /// view, the retiring attempt dies under the grace it was born
    /// under (the TEMPO — the ladder reads the selection, still the
    /// birth capture when the retire fires), writes no death banner,
    /// records nothing in `LastDeath` — and the fresh attempt
    /// RE-READS the file at raise (env resolution is spawn-time), so
    /// the new values flow with no further machinery.
    ///
    /// The classification already proved the process live (the
    /// restart classification's
    /// scope) — but rites serialize on the claim: a rival rite that
    /// won the race owns the walk, this one refuses honestly, and the
    /// winner's raise re-reads the file anyway.
    pub async fn restart_for_file(&self, name: &ProcessName) -> Result<u32, ForestError> {
        let meta = self
            .metadata(name)
            .ok_or_else(|| ForestUnknownSnafu { name: name.clone() }.build())?;
        let handle = self
            .handle(name)
            .ok_or_else(|| NotSummonedSnafu { name: name.clone() }.build())?;
        let birth = meta.selection.borrow().clone().ok_or_else(|| {
            ForestGateSnafu {
                name: name.clone(),
                state: *meta.state.borrow(),
            }
            .build()
        })?;
        // THE TEMPO's raise half: the fresh body re-derives from the
        // synced view — the same rule the restart verb speaks (a
        // post-apply file-change restart raises the newest catalog).
        let fresh = meta.fresh_instruction(&birth);
        let prior = claim_repose(&meta, name)?;
        self.claimed_rite(
            Rite {
                handle: Arc::clone(&handle),
                meta: Arc::clone(&meta),
                fresh: fresh.clone(),
                prior,
                reason: RaiseReason::FileChange,
            },
            crate::supervisor::GATE_TIMEOUT,
            None,
        )
        .await
    }

    /// The claimed half of the restart-family rites: the dep re-gate on
    /// the FRESH body's deps (the body about to raise — the raise's own
    /// preconditions), then the in-place retire + raise in
    /// TWO TEMPOS — the retiring attempt dies under the grace it was
    /// born under (the ladder reads the selection, still the birth
    /// capture when the retire fires), and the fresh attempt raises
    /// from the synced view's body (a post-apply restart speaks the
    /// new catalog). The fresh selection is announced between the two
    /// halves — after the death, before the birth — so clients see the
    /// new body exactly when the new attempt exists.
    ///
    /// The gate speaks FRESH — not birth — because the two can now
    /// DISAGREE: a config apply moves the arcs to the next body's
    /// edges before the rite fires (an execution-change edge move, a
    /// role re-derivation), and a birth dep the new body dropped may
    /// be dying under the sole-holder latch at gate time — gating on
    /// it would fail a restart the new deps are perfectly ready for.
    /// For the unchanged-config verbs the two lists are identical, so
    /// the gate is byte-for-byte yesterday's; a corpse whose view-edges
    /// name an un-raised dep refuses honestly (the body it would run
    /// needs that dep alive — the graph law, at the raise).
    /// The claim (`Alive`/`Crashed` → `Summoning`) already happened —
    /// the caller owns its refusal path, this owns the rite and its
    /// failure paths: a gate failure leaves a `Crashed` corpse as
    /// `Crashed(RestartFailed)` and an untouched live attempt as
    /// `Alive`.
    pub async fn claimed_rite(
        &self,
        rite: Rite,
        gate: Duration,
        progress: Option<&Emitter>,
    ) -> Result<u32, ForestError> {
        let Rite {
            handle,
            meta,
            fresh,
            prior,
            reason,
        } = rite;

        // Re-gate on the FRESH body's deps — the raise's preconditions
        // (see the doc: the arcs stand where the apply's rewire put
        // them, at the next body's edges). The gate is the walk's own
        // precondition check — deliberately UNREPORTED: the deps of a
        // restart are already up (the gate opens in a breath), the
        // stream's stages name the waits a client actually sits in,
        // and a gate that refuses surfaces as the walk's failure.
        let deps = self.closure_gates(&fresh.depends_on);
        if let Err(block) = forest::await_gates(deps, gate).await {
            meta.state.send_replace(match prior {
                State::Alive => State::Alive, // the untouched attempt survives
                State::DepsFailed => State::DepsFailed, // the hold stands (defensive: the retry verb intercepts before this rite)
                _ => State::Crashed(CrashReason::RestartFailed),
            });
            return match block {
                forest::GateBlock::Timeout { pending } => GateTimeoutSnafu {
                    name: handle.name.clone(),
                    detail: gate_detail(pending),
                }
                .fail(),
                forest::GateBlock::Never { state } => ForestGateSnafu {
                    name: handle.name.clone(),
                    state,
                }
                .fail(),
            };
        }

        // THE TEMPO: retire under the birth grace (the ladder reads
        // the selection — still the birth capture on this rite: the
        // fresh body announces only between the death and the birth),
        // announce the fresh body, raise it. The kill/postmortem
        // stages fire only when a LIVE attempt dies — a corpse's rite
        // has nothing to take down, and its stream runs
        // pre-spawn/spawn directly.
        let was_live = matches!(prior, State::Alive | State::Degraded);
        if was_live && let Some(emitter) = progress {
            emitter.waiting_kill();
        }
        retire(&handle, &meta, CrashReason::RestartFailed, None).await?;
        if was_live && let Some(emitter) = progress {
            emitter.waiting_postmortem();
        }
        meta.selection.send_if_modified(|slot| {
            if slot.as_ref() != Some(&fresh) {
                *slot = Some(fresh.clone());
                true
            } else {
                false
            }
        });
        // THE RAISE off-thread: the pre-spawn liturgy and the exec
        // never block the walking task's worker (the hooks run on a
        // blocking thread; this task stays free).
        let rite_name = handle.name.clone();
        let attempt = {
            let handle = Arc::clone(&handle);
            let meta = Arc::clone(&meta);
            let fresh = fresh.clone();
            let progress = progress.cloned();
            tokio::task::spawn_blocking(move || {
                raise_attempt(
                    &handle,
                    &meta,
                    &fresh,
                    reason,
                    CrashReason::RestartFailed,
                    progress.as_ref(),
                )
            })
            .await
            .expect("the raise task never panics")
            .map_err(|err| SpawnSnafu { name: rite_name }.into_error(err))?
        };
        Ok(attempt)
    }

    /// The batch rite: claim EVERY `Crashed` corpse AND every
    /// `deps-failed` hold in one sweep and kick each as its own
    /// detached walk — corpses through the rite, holds through the
    /// retry command (the atomic flip; the holds' own watchdogs run
    /// the cascades). `Alive`, `Idle` and `Banished` are untouched;
    /// the in-flight states skip themselves (the claims' atomic steps
    /// match their states only — a rival rite's `Summoning` is
    /// invisible to them). The walks are detached: each speaks its own
    /// death banners and lifecycle events, and a walk that loses its
    /// gate leaves the corpse `Crashed(RestartFailed)` / the hold
    /// `deps-failed` — exactly what the single rites leave, still
    /// retryable. Returns the claimed names in catalog order (sorted —
    /// the reply is stable); zero targets refuses (the server's 409
    /// feeds the TUI's footer note).
    pub fn restart_crashed(
        self: &Arc<Self>,
        gate: Duration,
    ) -> Result<Vec<ProcessName>, ForestError> {
        let claims = self.restart_crashed_claims(None)?;
        for corpse in claims.corpses {
            // The kick: the rite runs outside the caller's request —
            // the daemon answers with the receipt, the walks answer
            // with their banners.
            let grimoire = self.clone();
            let rite = corpse.rite;
            let name = rite.handle.name.clone();
            tokio::spawn(async move {
                if let Err(err) = grimoire.claimed_rite(rite, gate, None).await {
                    tracing::warn!(name = %name.as_str(), error = %err, "the batch walk failed");
                }
            });
        }
        Ok(claims.kicked)
    }

    /// The batch sweep's DRY half: the candidate names, claimed by
    /// nothing — the pre-flight refusal surface for both faces (zero
    /// candidates refuses plainly, nothing streamed, no flip moved).
    pub fn restart_crashed_candidates(&self) -> Vec<ProcessName> {
        let mut names: Vec<ProcessName> = self.metadata.read().keys().cloned().collect();
        names.sort();
        names
            .into_iter()
            .filter(|name| {
                self.metadata(name).is_some_and(|meta| {
                    matches!(*meta.state.borrow(), State::Crashed(_) | State::DepsFailed)
                        && self.handle(name).is_some()
                        && meta.selection.borrow().is_some()
                })
            })
            .collect()
    }

    /// The batch sweep's CLAIM half — shared verbatim by both faces:
    /// the plain POST kicks the claimed walks detached
    /// ([`Grimoire::restart_crashed`]), the streamed face runs them
    /// tracked so its frames follow the walks to their conclusion.
    /// The claims are atomic per process (the flip or the revive
    /// claim IS the kick); `holds` names the flipped holds (their
    /// cascades run in their own watchdogs), `corpses` carries the
    /// claimed rites ready to run. Zero claims refuses.
    ///
    /// `pre_seat` — the streamed face's emitter, seated into the
    /// progress slot BEFORE each hold's flip: the waking drive consumes
    /// the slot on the mark's very notify, so the seat must precede the
    /// claim (a seat after the flip races the drive and loses — the
    /// cascade runs emitter-less). A claim that is NOT a hold retracts
    /// the seat (channel identity).
    pub fn restart_crashed_claims(
        self: &Arc<Self>,
        pre_seat: Option<&Emitter>,
    ) -> Result<BatchClaims, ForestError> {
        // The catalog is boot-frozen, so the sweep reads a stable map;
        // the STATES are the only moving part and only the claim moves
        // one — atomically, per process, last thing before the kick.
        let mut names: Vec<ProcessName> = self.metadata.read().keys().cloned().collect();
        names.sort();
        let mut claims = BatchClaims::default();
        for name in names {
            // A corpse or a hold always carries its handle, selection,
            // and deps (all retained through the failed shapes), so the
            // lookups below only ever skip what a claim would have
            // refused anyway; they stand before the claims so a skip
            // never leaves a claimed state stranded in `Summoning`.
            let Some(meta) = self.metadata(&name) else {
                continue;
            };
            let Some(handle) = self.handle(&name) else {
                continue;
            };
            let Some(instruction) = meta.selection.borrow().clone() else {
                continue;
            };
            // THE HOLD FIRST: deps-failed joins the sweep through the
            // retry command — the flip IS the kick; the hold's own
            // watchdog runs the cascade (flip unsatisfied deps, gate,
            // raise), fully detached, nothing to spawn here. The
            // streamed face's seat goes down BEFORE the flip (the
            // waking drive consumes the slot on the notify).
            if let Some(emitter) = pre_seat {
                self.install_progress(&name, emitter.clone());
            }
            if claim_retry(&meta) {
                claims.kicked.push(name.clone());
                claims.holds.push(name);
                continue;
            }
            if pre_seat.is_some() {
                // Not a hold — the seat would linger for a name whose
                // walk takes the emitter as a parameter instead.
                let seat = self.progress.lock().get(&name).cloned();
                if let Some(seated) = seat {
                    self.retract_progress(&name, &seated);
                }
            }
            // The corpse's selection is the revive TARGET — its preset
            // names the slot; the raise re-derives the body from the
            // synced view (a post-apply revive speaks new). The rite's
            // kill half is a no-op on a corpse; the birth capture still
            // gates the deps.
            let fresh = meta.fresh_instruction(&instruction);
            let Some(prior) = claim_revive(&meta) else {
                continue;
            };
            claims.kicked.push(name.clone());
            let reason = match prior {
                State::Crashed(_) => RaiseReason::Revive,
                _ => RaiseReason::ManualRestart,
            };
            claims.corpses.push(CorpseClaim {
                rite: Rite {
                    handle,
                    meta,
                    fresh,
                    prior,
                    reason,
                },
            });
        }
        if claims.kicked.is_empty() {
            NothingCrashedSnafu.fail()
        } else {
            Ok(claims)
        }
    }

    /// THE APPLY — the diffing algorithm over the catalog, keyed
    /// by process NAME. The diff owns removals and additions whole —
    /// the early shape-stable guards (the merge-back
    /// of removals, the additions-drop) are GONE:
    ///
    /// - **Removed** (a name the new config drops): RELEASED — unpin,
    ///   kill ladder, metadata gone; the session rules finally bite
    ///   (the tail's stream ends, the TUI drops the subscription).
    /// - **Added** (a name the new config brings): INSTALLED as fresh
    ///   `Idle` metadata — never auto-pinned, never started by the
    ///   apply itself. A kept dependent's added dep raises it through
    ///   the standard gated machinery when the arc moves.
    /// - **Kept**: the view syncs WHOLESALE (the new config's
    ///   vocabulary), then the classification runs — execution changes
    ///   (`cmd`/`cwd`/`args`/`env`/`env_file`) in the
    ///   selected-and-running preset RESTART IN-PLACE under the
    ///   `config-apply` voice (the restart classification); a vanished
    ///   running preset
    ///   re-derives by role and restarts (the role re-derivation); a
    ///   continuous-check
    ///   change TURNS THE WATCH OVER (the continuous turnover); the
    ///   sync-only family
    ///   (`stop_timeout`, `snapshot_file`, the latch check,
    ///   `pre_spawn`, `postmortem`, `default_*_preset`) swaps
    ///   silently (config sync); `depends_on` arcs move under the
    ///   sole-holder latch (a solely-held dropped dep dies; a co-held
    ///   one survives; an added dep is claimed or raised gated).
    ///
    /// The TEMPO governs every kill these rules cause: the retiring
    /// attempt dies under the grace it was BORN under (the kill ladder
    /// reads the birth capture), and only the START half reads the new
    /// config. The birth law stands: a sync never touches a live
    /// attempt's selection.
    ///
    /// THE REPLY DOES NOT WAIT THE WALKS (the batch rite's law): the
    /// classification, the installs, and the releases are synchronous —
    /// the diff DTO is complete when this returns — and the kept walks
    /// KICK DETACHED, one task per process. The caller answers its
    /// client immediately; the walks answer with their own banners and
    /// lifecycle events. A walk's failure is warned and skipped (the
    /// config IS applied — the pointer moved before any walk fired; a
    /// failed restart leaves a revivable `Crashed(RestartFailed)`
    /// corpse, exactly the restart family's refusal path). The map
    /// itself is only ever touched in the brief synchronous stretches —
    /// never across an `.await`.
    pub fn apply_diff(self: &Arc<Self>, fresh: &ResolvedConfig, gate: Duration) -> ConfigDiff {
        let mut diff = ConfigDiff::default();

        // ---- the kept processes: views sync, walks classified ----
        let mut walks = Vec::new();
        {
            let metadata = self.metadata.read();
            for (name, meta) in metadata.iter() {
                if let Some(node) = fresh.processes.get(name) {
                    meta.sync_config(
                        &node.presets,
                        &node.default_pin_preset,
                        &node.default_dep_preset,
                    );
                    // THE DIFF'S FACTS ARE DECIDED HERE — before any
                    // walk fires (the walks are about to go detached;
                    // nothing reports back). The classifier is the
                    // walk's own decision function, so the DTO and the
                    // walks can never disagree.
                    if restarts_by_diff(meta, &node.presets) {
                        diff.restarted.push(name.clone());
                    }
                    walks.push((
                        name.clone(),
                        Arc::clone(meta),
                        node.presets.clone(),
                        node.default_pin_preset.clone(),
                        node.default_dep_preset.clone(),
                    ));
                }
            }
        }

        // ---- the added processes: fresh Idle metadata ----
        for (name, node) in &fresh.processes {
            // A kept name's metadata is the LIVE one — its state,
            // screen, pins, and streams survive; the view sync above
            // already spoke the new vocabulary into it. Only a name
            // the catalog has never heard gets a fresh entity.
            if self.metadata.read().contains_key(name) {
                continue;
            }
            let fresh_meta = Arc::new(ProcessMetadata::new(
                node.presets.clone().into_iter().collect(),
                node.default_pin_preset.clone(),
                node.default_dep_preset.clone(),
                std::num::NonZeroU16::new(self.boot_geometry.rows)
                    .expect("the boot geometry's rows are non-zero"),
                std::num::NonZeroU16::new(self.boot_geometry.cols)
                    .expect("the boot geometry's cols are non-zero"),
                usize::try_from(self.boot_geometry.scrollback)
                    .expect("u32 scrollback fits usize on every unix target"),
            ));
            let raced = self
                .metadata
                .write()
                .insert(name.clone(), Arc::clone(&fresh_meta))
                .is_some();
            if raced {
                // A name the read-lock stretch saw as absent now has a
                // live entity (a rival apply) — keep it, install
                // nothing.
                tracing::warn!(name = %name.as_str(), "an added name raced the catalog — the live entity stays");
                continue;
            }
            // The added process stays IDLE — the config is the
            // catalog's truth, not a command: it rises when a verb
            // claims it (the `pin` verb or a dependent's gate), the
            // same lazy law as every boot-time node. The file watcher
            // is materialization-born: it rises at the added process's
            // first raise, with the supervision family.
            tracing::info!(name = %name.as_str(), "config apply installed an added process (summoning — its watchdog will raise it)");
            diff.added.push(name.clone());
        }

        // ---- the kept walks: restarts, turnovers, + the dep arcs ----
        // DETACHED — the batch rite's law: the apply REPLIES with the
        // diff (the acknowledge must not wait a walk's gates and
        // ladders), and the walks answer with their own banners and
        // lifecycle events. A walk that loses its gate leaves a
        // revivable `Crashed(RestartFailed)` corpse (or an untouched
        // live attempt), exactly the restart family's refusal paths.
        for (name, meta, presets, pin_default, dep_default) in walks {
            let grimoire = Arc::clone(self);
            tokio::spawn(async move {
                if let Err(err) = grimoire
                    .walk_kept(&name, &meta, &presets, &pin_default, &dep_default, gate)
                    .await
                {
                    tracing::warn!(name = %name.as_str(), error = %err, "an apply walk failed");
                }
            });
        }

        // ---- the removed processes: RELEASED ----
        // The walks are detached (the release here is synchronous, so
        // it can race a kept dependent's rewire): a removed process a
        // kept dependent still holds dies when THAT rewire lands and
        // releases the ref — it converges, a breath later; one nobody
        // holds dies right here, the ladder walking via the pin's
        // dropped ref.
        let removed: Vec<ProcessName> = self
            .metadata
            .read()
            .keys()
            .filter(|name| !fresh.processes.contains_key(name))
            .cloned()
            .collect();
        for name in &removed {
            self.release(name);
            tracing::info!(name = %name.as_str(), "config apply released a removed process");
        }
        diff.released = removed;
        diff
    }

    /// One kept process's apply walk — the classification and its
    /// runtime actions. Everything is judged against the BIRTH
    /// selection (the attempt's own instruction): the sync already
    /// spoke the new vocabulary into the view. Returns the restarted
    /// names (this walk restarts at most one process: itself).
    ///
    /// The classification in fire order:
    /// 1. A RESTART covers the restart classification (an execution
    ///    change) and the role re-derivation
    ///    (the running preset's name vanished — re-derived BY ROLE:
    ///    the pin default for a pinned root, the dep default for an
    ///    unpinned one). It walks THE PIN --PRESET RECIPE with the
    ///    `config-apply` voice: claim → the closure's fresh deps come
    ///    up (claimed or raised gated) → the gate →
    ///    [`Self::swap_root`] (birth-grace retire → announce → raise
    ///    → the arc swap with prune attribution). The fresh raise
    ///    spawns the new check's evaluator — no turnover on this path.
    /// 2. Otherwise an edge-only change rewires the arcs (no retire).
    /// 3. Otherwise the continuous turnover: a continuous-check change
    ///    turns the watch
    ///    over (attempt, pid, screen, followers untouched).
    /// 4. Everything else is the sync-only family — the view speaks,
    ///    nothing runs.
    async fn walk_kept(
        self: &Arc<Self>,
        name: &ProcessName,
        meta: &Arc<ProcessMetadata>,
        presets: &BTreeMap<PresetName, ProcessInstruction>,
        _pin_default: &PresetName,
        _dep_default: &PresetName,
        gate: Duration,
    ) -> Result<(), ForestError> {
        let Some(birth) = meta.selection.borrow().clone() else {
            // Unselected: the layers synced; nothing runs — the next
            // summon re-derives (the stale-Idle clause: no
            // runtime action).
            return Ok(());
        };
        // RUNNING means an attempt EXISTS (`Alive`/`Degraded`). An
        // in-flight walk (`Summoning`/`Rising`/`Dying`) is neither:
        // the layers sync under it, and the walk in flight completes
        // on its own birth — the race window is the raise's
        // milliseconds, and the next raise speaks new.
        let running = matches!(*meta.state.borrow(), State::Alive | State::Degraded);
        let fresh = presets.get(&birth.preset).cloned();

        // THE SHARED DECISION: the same function that classified the
        // diff DTO's `restarted` fact — the walk and the fact cannot
        // disagree. NOT running (or not restarting) is the quiet half:
        // an edge-only arc move and the continuous turnover are all that
        // may remain.
        if !running || !restarts_by_diff(meta, presets) {
            return self.walk_quiet(name, meta, birth, fresh, gate).await;
        }

        // THE NEXT BODY — what the next attempt will run: an execution
        // change keeps
        // the birth preset's slot (the view's current body); a vanished
        // slot (the slot's name is gone from the config) re-derives BY ROLE
        // — the pin default for a pinned root, the dep default for an
        // unpinned one. A view is never empty (normalize guarantees a
        // preset), so the role always answers.
        let vanished = fresh.is_none();
        let next_body = match &fresh {
            Some(fresh) => fresh.clone(),
            None => {
                if self.is_pinned(name) {
                    meta.default_pin()
                } else {
                    meta.default_dep()
                }
            }
        };

        let handle = self
            .handle(name)
            .ok_or_else(|| NotSummonedSnafu { name: name.clone() }.build())?;
        // THE PRESET-SWAP RECIPE, config-apply voice — the same walk
        // every swap voice speaks, a different separator. The claim
        // first (rival rites serialize), then the closure's fresh deps
        // COME UP (live ones claimed, missing ones raised gated — the
        // KEEP: their strong refs ride this binding until the recipe's
        // deps vec takes them over) and the recipe gates them HEALTHY.
        // On a refusal the recipe's retention abort fires: the preset
        // is kept, the old attempt killed, the node marked deps-failed
        // — the restart verb's retry cascade completes the arc later.
        let prior = claim_repose(meta, name)?;
        let secured = match self.secure_deps(name, &next_body.depends_on, gate).await {
            Ok(secured) => secured,
            Err(err) => {
                // THE ROLLBACK: the closure failed to come up (a fresh
                // dep's raise landed a corpse — the walk law fails the
                // walk). The claim reverts: the old attempt stands, the
                // world is exactly as the failed command found it.
                meta.state.send_replace(prior);
                return Err(err);
            }
        };
        self.swap_root(Swap {
            handle: &handle,
            meta,
            root: name,
            instruction: &next_body,
            secured,
            // THE BIRTH GRACE: captured at the walk's top — before the
            // recipe's early announce rewrites the selection. The kill
            // walks the grace the attempt was born under.
            birth_grace: birth.stop_timeout,
            reason: RaiseReason::ConfigApply,
            gate,
            move_record: vanished,
            // The apply diff has no verb progress stream (its receipt is
            // the ConfigApplied event); the kill stages stay silent.
            progress: None,
            was_live: matches!(prior, State::Alive | State::Degraded),
        })
        .await?;
        // The swap's deps vec holds the new edges now — the secured
        // refs' ownership moved into it (or into the hold, on the
        // abort path). `prior` rode the claim only.
        let _ = prior;
        tracing::info!(
            name = %name.as_str(),
            preset = %next_body.preset.as_str(),
            "config apply restarted the process in-place (the preset-swap recipe)"
        );
        Ok(())
    }

    /// The QUIET half of a kept walk — everything a walk may do when
    /// the shared classifier said NO restart: an edge-only arc move
    /// (a `depends_on` change without an execution change — the
    /// dependent itself never restarts) and the continuous
    /// watch turnover (the attempt, pid, screen, followers untouched).
    /// Everything else is the sync-only family — the view speaks,
    /// nothing runs.
    async fn walk_quiet(
        self: &Arc<Self>,
        name: &ProcessName,
        meta: &Arc<ProcessMetadata>,
        birth: ProcessInstruction,
        fresh: Option<ProcessInstruction>,
        gate: Duration,
    ) -> Result<(), ForestError> {
        let next_body = match &fresh {
            Some(fresh) => fresh.clone(),
            None => {
                if self.is_pinned(name) {
                    meta.default_pin()
                } else {
                    meta.default_dep()
                }
            }
        };

        // The selected edges still move under the live attempt (no
        // retire — the dependent itself does not restart).
        if next_body.depends_on != birth.depends_on {
            self.rewire_deps(
                name,
                birth.depends_on.clone(),
                next_body.depends_on.clone(),
                gate,
            )
            .await?;
        }

        // THE CONTINUOUS TURNOVER: the continuous watch turns over (only when NOT
        // restarting — a restart's fresh raise arms the new evaluator
        // anyway).
        let old_continuous = birth.check.as_ref().is_some_and(Check::is_continuous);
        let new_continuous = fresh
            .as_ref()
            .and_then(|fresh| fresh.check.as_ref())
            .is_some_and(Check::is_continuous);
        let watch_changed = old_continuous != new_continuous
            || (old_continuous
                && fresh.as_ref().and_then(|fresh| fresh.check.as_ref()) != birth.check.as_ref());
        if watch_changed {
            let handle = self
                .handle(name)
                .ok_or_else(|| NotSummonedSnafu { name: name.clone() }.build())?;
            turn_watch_over(
                &handle,
                meta,
                fresh.as_ref().and_then(|fresh| fresh.check.clone()),
            );
        }

        // ---- the sync-only family: the view speaks, nothing runs ----
        Ok(())
    }

    /// Secure one next body's dep handles — the pin walk's
    /// topological-spawn step, alone: a LIVE dep's handle is taken (a
    /// second holder, no second raise), a banished one is RAISED (the
    /// standard gated machinery), and one still materializing (its birth
    /// raise in flight) is AWAITED — under the birth law every catalog
    /// node's handle is born at the claim (construct-at-claim), so a
    /// missing handle means the raise has not landed yet. Returns the
    /// upgraded refs —
    /// the swap's precondition (one instantiation per name; a
    /// vanished-preset re-derivation's new edges come UP with it).
    async fn secure_deps(
        self: &Arc<Self>,
        root: &ProcessName,
        edges: &[ProcessName],
        gate: Duration,
    ) -> Result<Vec<Arc<ProcessHandle>>, ForestError> {
        let mut secured = Vec::new();
        for dep in edges {
            let handle = match self.handle(dep) {
                Some(live) => live,
                None => {
                    let dep_meta = self.metadata(dep).ok_or_else(|| {
                        MissingDepSnafu {
                            node: root.clone(),
                            dep: dep.clone(),
                        }
                        .build()
                    })?;
                    let birth_state = *dep_meta.state.borrow();
                    match birth_state {
                        State::Summoning | State::Rising => {
                            // The birth raise is in flight: the handle
                            // lands with its verdict (alive, corpse, or
                            // hold — every landing keeps the claim's
                            // construct). Await
                            // it, bounded by the gate. The seat must
                            // exist for the mark to ever be consumed.
                            self.ensure_watchdog(dep, Arc::clone(&dep_meta));
                            let mut rx = dep_meta.state.subscribe();
                            let deadline = std::time::Instant::now() + LANDING_LIMIT;
                            loop {
                                if let Some(live) = self.handle(dep) {
                                    break live;
                                }
                                let seen = *rx.borrow_and_update();
                                if matches!(seen, State::Banished | State::Idle) {
                                    return ForestGateSnafu {
                                        name: dep.clone(),
                                        state: seen,
                                    }
                                    .fail();
                                }
                                if std::time::Instant::now() >= deadline {
                                    return GateTimeoutSnafu {
                                        name: dep.clone(),
                                        detail: String::from("its birth raise never landed"),
                                    }
                                    .fail();
                                }
                                tokio::time::sleep(Duration::from_millis(50)).await;
                            }
                        }
                        State::Banished | State::Idle => {
                            // No live instantiation: claim + await like
                            // any fresh raise (the lazy law — a config
                            // node is a fact, not a command; the walk
                            // that needs it is the command).
                            let instruction = dep_meta.default_dep();
                            self.raise_gated(dep, &instruction, gate, None).await?
                        }
                        state => {
                            return ForestGateSnafu {
                                name: dep.clone(),
                                state,
                            }
                            .fail();
                        }
                    }
                }
            };
            secured.push(handle);
        }
        Ok(secured)
    }

    /// The closure gate — every named dep must be `Alive` (and past
    /// its check) within `gate`: the pin walk's precondition at the
    /// swap, spoken by the apply's re-derivation too (a claimed dep
    /// may still be rising elsewhere; the swap waits it out).
    fn closure_gates(&self, edges: &[ProcessName]) -> Vec<forest::GateDep> {
        edges
            .iter()
            .filter_map(|dep| {
                self.metadata(dep).map(|dep_meta| forest::GateDep {
                    waiting_for: waiting_for(dep, &dep_meta),
                    state: dep_meta.state.subscribe(),
                    health: dep_meta.health.subscribe(),
                })
            })
            .collect()
    }

    /// The arc move for a NON-restarting change (the selected edges
    /// moved under a live attempt that itself stays): secure the new
    /// refs, swap the vecs under one lock hold — the abandoned refs
    /// die at block end; solely-held ones are announced (`Pruned`) on
    /// the hub, attributed via the structural holder query (symmetric
    /// with the watchdog's banish). THE RESTARTING path's arc move
    /// lives inside [`Self::swap_root`] — the pin-swap recipe, where
    /// the old deps survive until the fresh attempt exists.
    async fn rewire_deps(
        self: &Arc<Self>,
        root: &ProcessName,
        old_edges: Vec<ProcessName>,
        new_edges: Vec<ProcessName>,
        gate: Duration,
    ) -> Result<(), ForestError> {
        let meta = self
            .metadata(root)
            .ok_or_else(|| NotSummonedSnafu { name: root.clone() }.build())?;
        let new_deps = self.secure_deps(root, &new_edges, gate).await?;
        let old = {
            let mut deps = meta.deps.lock();
            std::mem::replace(&mut *deps, new_deps)
        };
        for dep in &old {
            if !new_edges.contains(&dep.name) && old_edges.contains(&dep.name) {
                self.release_mark(dep, root);
            }
        }
        drop(old);
        Ok(())
    }

    /// RELEASE one removed process — the surgical unpin: the pin's
    /// record leaves (its strong ref with it), the watchdog seat's
    /// entry leaves, the catalog entry and the weak-map husk leave.
    /// THE MARK, before the catalog entry goes: a mid-first-raise node
    /// (the birth raise still in flight) must be preempted — a kill
    /// that never lands would leave a live child for a process the
    /// config no longer holds. The last strong ref's drop re-speaks
    /// the mark idempotently; the watchdog (still holding its own
    /// metadata Arc until the drive ends) walks the ladder, lands
    /// `Banished`, and releases the deps — the prune cascade. The
    /// output channel dies with the metadata, so a follower's stream
    /// ends — the session rules bite.
    fn release(&self, name: &ProcessName) {
        self.pins.write().retain(|pin| &pin.name != name);
        if let Some(meta) = self.metadata(name) {
            meta.state.send_if_modified(|state| {
                if matches!(state, State::Dying | State::Banished) {
                    false
                } else {
                    *state = State::Dying;
                    true
                }
            });
        }
        self.watchdogs.lock().remove(name);
        self.metadata.write().remove(name);
        self.handles.write().remove(name);
    }

    /// THE EXPLICIT CASCADE: the catalog's birth-ref keeps every handle
    /// alive, so a released holder's ref cannot kill by Drop — the
    /// STRUCTURAL sole-holder verdict drives the death instead: the
    /// `Pruned` attribution on the hub, then the `dying` mark whose
    /// consumption walks the dep's whole death path on its own
    /// watchdog. A co-held dep is only announced-worthy, never marked.
    pub(super) fn release_mark(&self, dep: &ProcessHandle, released_by: &ProcessName) {
        let sole = self.solely_held(&dep.name, released_by);
        if sole {
            let _ = self.events.send(LifecycleEvent::Pruned {
                name: dep.name.clone(),
            });
            dep.state.send_if_modified(|state| {
                if matches!(state, State::Dying | State::Banished) {
                    false
                } else {
                    *state = State::Dying;
                    true
                }
            });
        }
    }

    /// THE PRESET-SWAP RECIPE — one walk for EVERY swap
    /// voice: `pin <name> --preset`, the config apply's re-derivation,
    /// the corpse swap, the deps-failed-hold swap. The unpin-and-re-pin
    /// shape, done in place; the preset is KEPT REGARDLESS OF OUTCOME.
    /// Stage 1 is the caller's pickup (`secured` — the new deps' refs,
    /// one instantiation per name); this method owns stages 2–5:
    ///
    /// 0. **THE ANNOUNCE, at the entry** (user ruling — the preset
    ///    announcement lands right after the validation, before any
    ///    kill, so the user sees the chosen preset immediately; the
    ///    separator banner still waits for the raise attempt): the
    ///    selection is rewritten HERE, and the caller's `birth_grace`
    ///    — captured before that rewrite — is what every kill below
    ///    walks. THE ANNOUNCE RIDES THE DECISION; THE GRACE RIDES THE
    ///    DEATH BOUNDARY (carried by the `Retire` event — the ladder
    ///    never reads the rewritten selection for a swap).
    /// 2. **The gate** — the deps must be `Alive`+healthy. Nothing dies
    ///    before its dependencies are ready.
    /// 3. **Gate failed — the retention abort**: the new deps are KEPT
    ///    (the deps vec is the keep-alive — the hold), the previous
    ///    attempt is killed under the CAPTURED birth grace, the node
    ///    marks `deps-failed` (the selection already announced), and
    ///    the old deps drop (sole-holder cascade, `Pruned`
    ///    attribution) once the mark is down (the dying deps' herald
    ///    must not strike the not-yet-dead node). The walk SUCCEEDS —
    ///    the outcome is the state, spoken on the hub.
    /// 4. **Gate passed** — kill the previous attempt under the birth
    ///    grace, drop the previous deps
    ///    (the teardown completes before the build).
    /// 5. **Raise** the fresh attempt — a raise failure leaves the
    ///    preset kept and the node `crashed` ([`raise_attempt`]'s own
    ///    marking).
    async fn swap_root(&self, swap: Swap<'_>) -> Result<(), ForestError> {
        let Swap {
            handle,
            meta,
            root,
            instruction,
            secured,
            birth_grace,
            reason,
            gate,
            move_record,
            progress,
            was_live,
        } = swap;

        // STAGE 0 — THE EARLY ANNOUNCE (the decision spoken the moment
        // it is made; `send_if_modified` so the pin voice — whose Phase
        // One already populated this selection — fires no duplicate
        // event).
        meta.selection.send_if_modified(|slot| {
            if slot.as_ref() != Some(instruction) {
                *slot = Some(instruction.clone());
                true
            } else {
                false
            }
        });

        // STAGE 2 — the gate. The secured refs hold the closure alive
        // while it proves itself. THE STAGE: this gate IS the swap's
        // closure wait — the new preset's deps proving themselves, the
        // merged `waiting-new-deps` named once (the closure members'
        // own raises beneath it are the loop's, silent).
        if let (Some(emitter), false) = (progress, instruction.depends_on.is_empty()) {
            emitter.waiting_new_deps();
        }
        if let Err(block) =
            forest::await_gates(self.closure_gates(&instruction.depends_on), gate).await
        {
            // STAGE 3 — the retention abort. KEEP the new deps (the vec
            // swap below is the keep-alive) and take the old refs out;
            // kill previous under the CAPTURED birth grace (the
            // selection already names the new preset — the announce
            // rode the decision); mark the hold; THEN drop the old
            // refs — their cascade (and its LostDependency herald)
            // must not strike a node still marked live.
            let old = {
                let mut deps = meta.deps.lock();
                std::mem::replace(&mut *deps, secured)
            };
            if was_live && let Some(emitter) = progress {
                emitter.waiting_kill();
            }
            retire(handle, meta, CrashReason::RestartFailed, Some(birth_grace)).await?;
            if was_live && let Some(emitter) = progress {
                emitter.waiting_postmortem();
            }
            // THE MARK: the retire's teardown deliberately leaves the
            // state to the raise that normally follows — the abort has
            // no raise, so the hold is marked here.
            meta.state.send_replace(State::DepsFailed);
            for dep in &old {
                self.release_mark(dep, root);
            }
            drop(old);
            // HERALD PARITY: the previous attempt's death is a
            // dependency loss for every live dependent — the same
            // verdict any witnessed death speaks (deterministic here;
            // the relay's DepsFailed arm is the idempotent safety net).
            self.herald_lost_dependency(root);
            if move_record {
                let mut pins = self.pins.write();
                if let Some(pin) = pins.iter_mut().find(|pin| &pin.name == root) {
                    pin.preset = instruction.preset.clone();
                }
            }
            tracing::warn!(
                name = %root.as_str(),
                preset = %instruction.preset.as_str(),
                block = %match &block {
                    forest::GateBlock::Timeout { pending } => gate_detail(pending.clone()),
                    forest::GateBlock::Never { state } => format!("{state:?}"),
                },
                "the preset swap holds — its deps never came healthy (deps-failed)"
            );
            return Ok(());
        }

        // STAGE 4 — the birth-grace kill (the captured grace — the
        // selection already announced at the entry), THEN the previous
        // deps drop between the death and the build — the abandoned
        // deps die before the fresh attempt exists (sole-held ones
        // attributed on the hub; the new vec already holds its share,
        // so a shared dep is never "sole").
        if was_live && let Some(emitter) = progress {
            emitter.waiting_kill();
        }
        retire(handle, meta, CrashReason::RestartFailed, Some(birth_grace)).await?;
        if was_live && let Some(emitter) = progress {
            emitter.waiting_postmortem();
        }
        // The previous deps drop between the death and the build —
        // the abandoned deps die before the fresh attempt exists
        // (sole-held ones attributed on the hub; the new vec already
        // holds its share, so a shared dep is never "sole").
        let old = {
            let mut deps = meta.deps.lock();
            std::mem::replace(&mut *deps, secured)
        };
        for dep in &old {
            self.release_mark(dep, root);
        }
        drop(old);
        // STAGE 5 — the fresh attempt, same watchdog, same handle; the
        // VOICE names the cause: `preset-swap` for the pin verb's
        // swap, `config-apply` for the config diff's re-derivation.
        // THE RAISE off-thread: the pre-spawn liturgy and the exec
        // never block the walking task's worker.
        let swap_name = handle.name.clone();
        {
            let handle = Arc::clone(handle);
            let meta = Arc::clone(meta);
            let instruction = instruction.clone();
            let progress = progress.cloned();
            tokio::task::spawn_blocking(move || {
                raise_attempt(
                    &handle,
                    &meta,
                    &instruction,
                    reason,
                    CrashReason::RestartFailed,
                    progress.as_ref(),
                )
            })
            .await
            .expect("the raise task never panics")
            .map_err(|err| SpawnSnafu { name: swap_name }.into_error(err))?;
        }
        if move_record {
            let mut pins = self.pins.write();
            if let Some(pin) = pins.iter_mut().find(|pin| &pin.name == root) {
                pin.preset = instruction.preset.clone();
            }
        }
        Ok(())
    }

    /// Spawn the per-process tasks that relay watch changes into the
    /// lifecycle hub — BOTH watches (state + selection; selection
    /// changes fan out as SSE events). The state relay also carries the
    /// lost-dependency verdict: when a process crashes (for any reason
    /// other than an already-lost dependency), every ALIVE direct
    /// dependent lands `Crashed(LostDependency)`; transitive dependents
    /// stay `Alive`. Called once at boot (async context — the tasks need
    /// the runtime). Sender-dropped (`Closed`) means the daemon is dying
    /// and the task winds down.
    pub fn relay_state_changes(self: &Arc<Self>) {
        for (name, meta) in self.metadata.read().iter() {
            let mut state_rx = meta.state.subscribe();
            let events = self.events.clone();
            let grimoire = Arc::clone(self);
            let state_name = name.clone();
            tokio::spawn(async move {
                loop {
                    if state_rx.changed().await.is_err() {
                        break;
                    }
                    let state = *state_rx.borrow_and_update();
                    let _ = events.send(LifecycleEvent::State {
                        name: state_name.clone(),
                        state,
                    });
                    // THE HERALD: a crash (any cause but an already-lost
                    // dependency) — and, since the retention law, a
                    // deps-failed hold too (the swap abort's kill is a
                    // dependency loss for every live dependent). The
                    // LostDependency exclusion stops the cascade from
                    // propagating transitively.
                    let herald = match &state {
                        State::Crashed(reason) => !matches!(reason, CrashReason::LostDependency),
                        State::DepsFailed => true,
                        _ => false,
                    };
                    if herald {
                        grimoire.herald_lost_dependency(&state_name);
                    }
                }
            });

            let mut selection_rx = meta.selection.subscribe();
            let events = self.events.clone();
            let selection_name = name.clone();
            tokio::spawn(async move {
                loop {
                    if selection_rx.changed().await.is_err() {
                        break;
                    }
                    let preset = selection_rx
                        .borrow_and_update()
                        .as_ref()
                        .map(|i| i.preset.clone());
                    let _ = events.send(LifecycleEvent::Selection {
                        name: selection_name.clone(),
                        preset,
                    });
                }
            });
        }
    }

    /// Mark every LIVE direct dependent (per the ACTIVE selections'
    /// edges) of a just-crashed — or just-held (`deps-failed`, the
    /// swap abort's kill) — process as `Crashed(LostDependency)`.
    /// Live means `Alive` OR `Degraded` — a degraded dependent is
    /// still a running child, and the dependency's death is its
    /// ending too. Idempotent under replays (only live nodes are
    /// touched), and the LostDependency exclusion in the relay stops
    /// the cascade from propagating transitively.
    fn herald_lost_dependency(&self, lost: &ProcessName) {
        for (dependent_name, dependent) in self.metadata.read().iter() {
            if dependent_name == lost {
                continue;
            }
            if !matches!(*dependent.state.borrow(), State::Alive | State::Degraded) {
                continue;
            }
            let depends = dependent
                .selection
                .borrow()
                .as_ref()
                .is_some_and(|instruction| instruction.depends_on.contains(lost));
            if depends {
                dependent
                    .state
                    .send_replace(State::Crashed(CrashReason::LostDependency));
                tracing::warn!(
                    name = %dependent_name,
                    lost = %lost,
                    "crashed — the dependency died"
                );
            }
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
            prior = *state;
            *state = State::Summoning;
            true
        } else {
            false
        }
    });
    if !claimed {
        return SpawnGateSnafu {
            name: name.clone(),
            state: *meta.state.borrow(),
        }
        .fail();
    }
    Ok(prior)
}

/// The restart-family claim: `Alive`/`Degraded`/`Crashed`/`DepsFailed`
/// → `Summoning` (the state machine's restart path passes back through
/// Summoning → Rising; a degraded process restarts exactly like a
/// healthy one — the whitelist law). The deps-failed hold claims too:
/// the swap voices re-ride it (a hold swapped onto a different preset
/// is the same walk, minus the child to kill). The retry VERB never
/// gets here — `restart` intercepts deps-failed into the atomic
/// `retrying-deps` flip first. Same atomic-step semantics as
/// [`claim_spawn`].
fn claim_repose(meta: &ProcessMetadata, name: &ProcessName) -> Result<State, ForestError> {
    let mut prior = State::Alive;
    // send_if_modified: a refused claim bumps nothing (the ghost-notify
    // wedge — see claim_spawn).
    let claimed = meta.state.send_if_modified(|state| {
        if matches!(
            state,
            State::Alive | State::Degraded | State::Crashed(_) | State::DepsFailed
        ) {
            prior = *state;
            *state = State::Summoning;
            true
        } else {
            false
        }
    });
    if !claimed {
        return ForestGateSnafu {
            name: name.clone(),
            state: *meta.state.borrow(),
        }
        .fail();
    }
    Ok(prior)
}

/// The retry-cascade claim: `DepsFailed → RetryingDeps`, the atomic
/// command flip — the restart verb's second behavior and the batch
/// rite's deps-failed leg both speak through it. The process's own
/// watchdog consumes the mark. `false` = lost (a rival claimed, a kill
/// intervened): the caller's refusal path applies.
fn claim_retry(meta: &ProcessMetadata) -> bool {
    // send_if_modified: a lost claim bumps nothing (the ghost-notify
    // wedge — see claim_spawn).
    meta.state.send_if_modified(|state| {
        if matches!(state, State::DepsFailed) {
            *state = State::RetryingDeps;
            true
        } else {
            false
        }
    })
}

/// The batch's corpse-only claim: `Crashed → Summoning`, the
/// same atomic step as [`claim_repose`] narrowed to `Crashed` — the
/// single rite's whitelist, applied per process with nobody to name a
/// refusal to. `None` = not claimed: every non-corpse state (a rival
/// rite's `Summoning` included) passes untouched.
fn claim_revive(meta: &ProcessMetadata) -> Option<State> {
    let mut prior = None;
    // send_if_modified: a refused claim bumps nothing (the ghost-notify
    // wedge — see claim_spawn).
    meta.state.send_if_modified(|state| {
        if let State::Crashed(reason) = *state {
            prior = Some(State::Crashed(reason));
            *state = State::Summoning;
            true
        } else {
            false
        }
    });
    prior
}

/// Attempt-scoped retire + fresh raise — the manual-restart machinery
/// shared by `restart` and the preset swap. The OLD attempt runs the
/// signal ladder and joins its pump on the SAME watcher (via
/// [`WatchEvent::Retire`]); only then does the fresh attempt rise, so the
/// two never interleave on the screen. Never banishes: handle identity,
/// selection, and dependents' Arc refs all survive.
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
) -> Option<tokio::task::JoinHandle<()>> {
    let check = check?;
    match check {
        Check::Log { .. } => {
            let feed = feed.expect("armed with a feed only for a checked attempt");
            tokio::spawn(crate::supervisor::health::watch_log(
                feed,
                meta.state.subscribe(),
                meta.state.clone(),
                meta.health.clone(),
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
                meta.state.clone(),
                meta.health.clone(),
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
                meta.state.clone(),
                meta.health.clone(),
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
                meta.state.clone(),
                meta.health.clone(),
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
                meta.state.clone(),
                meta.health.clone(),
                handle.kill_tx.clone(),
                check,
                move |body| {
                    banner.write_banner(body);
                },
            )))
        }
    }
}

/// THE CONTINUOUS TURNOVER — a config apply changed the continuous check
/// under a live attempt. The attempt is untouched (pid, screen,
/// followers): the WATCH is what turns over. The old evaluator is
/// aborted mid-poll; the evaluation starts FRESH — a Degraded latch
/// clears to `Alive` (the old check's verdict retired with it; the new
/// check never made it), the health fact resets to the new check's
/// neutral; and the turnover SPEAKS: a daemon-stamped separator line
/// naming the new check, the screen's continuous history marking the
/// seam. A continuous new rule starts its watch immediately — no
/// latch phase (the attempt is past its latch; the burn verdict
/// belongs to a rising attempt) — via the watch-only entry. A
/// non-continuous new rule leaves NO watch: the check is
/// sync-only from here, the next raise speaks it as a latch.
fn turn_watch_over(
    handle: &Arc<ProcessHandle>,
    meta: &Arc<ProcessMetadata>,
    new_check: Option<Check>,
) {
    // 1. The old evaluator stops mid-poll.
    if let Some(old) = handle.probe.lock().take() {
        old.abort();
    }
    // 2. Fresh evaluation: the Degraded latch clears (the old check's
    //    verdict retired with it; the new check never made it), and the
    //    health fact resets: a check still armed (continuous, or
    //    demoted to latch-only — the attempt's latched verdict stands)
    //    speaks healthy; a check REMOVED leaves no verdict at all.
    if matches!(*meta.state.borrow(), State::Degraded) {
        meta.state.send_replace(State::Alive);
    }
    meta.health.send_replace(match new_check.as_ref() {
        Some(_) => crate::entity::Health::Healthy,
        None => crate::entity::Health::None,
    });
    // 3. The turnover SPEAKS — the separator voice names the new rule
    //    (or the watch's removal: any non-continuous new check means
    //    the continuous watch is gone).
    let body = match new_check.as_ref() {
        Some(check) if check.is_continuous() => {
            format!("healthcheck turned over · {}", check.describe())
        }
        _ => String::from("healthcheck turned over · watch removed"),
    };
    meta.write_banner(&body);
    // 4. The new rule's watch starts immediately — no latch phase.
    if let Some(check) = new_check.filter(Check::is_continuous) {
        let banner = meta.clone();
        *handle.probe.lock() = Some(tokio::spawn(crate::supervisor::health::watch_continuous(
            meta.state.subscribe(),
            meta.state.clone(),
            meta.health.clone(),
            check,
            move |line| {
                banner.write_banner(line);
            },
        )));
    }
}

/// THE DIFF'S DECISION FUNCTION (pure over the metadata's watches —
/// no runtime action): will this kept process RESTART under the
/// apply's classification? The role re-derivation (the running preset's
/// name is gone from the
/// fresh vocabulary) or a restart-classified execution change (`cmd`, `cwd`,
/// `args`, `env`) on a RUNNING attempt. Shared by the diff DTO's
/// `restarted` classification and the walk itself, so the fact the
/// apply SPEAKS and the action the walks TAKE can never disagree.
fn restarts_by_diff(
    meta: &ProcessMetadata,
    presets: &BTreeMap<PresetName, ProcessInstruction>,
) -> bool {
    let Some(birth) = meta.selection.borrow().clone() else {
        return false; // unselected: nothing runs
    };
    if !matches!(*meta.state.borrow(), State::Alive | State::Degraded) {
        return false; // an in-flight walk completes on its own birth
    }
    match presets.get(&birth.preset) {
        Some(fresh) => {
            fresh.cmd != birth.cmd
                || fresh.cwd != birth.cwd
                || fresh.args != birth.args
                || fresh.env != birth.env
        }
        None => true, // the body it would keep running is gone
    }
}

/// The restart-family rite's bundle — the handles and facts one
/// in-place retire-and-raise needs (the param-struct style; the rite
/// takes more than seven words to say). The KILL half needs no
/// instruction: the ladder reads the selection (still the birth
/// capture when the retire fires). OWNED — the batch rite's streamed
/// face hands each claimed rite to its own spawned task, and a task
/// needs `'static`. `pub` (with `claimed_rite`): the server's streamed
/// batch face runs the claimed rites itself.
pub struct Rite {
    pub handle: Arc<ProcessHandle>,
    pub meta: Arc<ProcessMetadata>,
    /// The fresh body — its deps gate the rite, its words announce
    /// between the death and the birth.
    pub fresh: ProcessInstruction,
    pub prior: State,
    pub reason: RaiseReason,
}

/// One claimed corpse of the batch sweep: the rite ready to run —
/// detached (the plain POST face) or tracked (the streamed face).
pub struct CorpseClaim {
    /// The claimed rite, owned — a spawned task takes it whole.
    pub rite: Rite,
}

/// The batch sweep's claims: the kicked receipt (`kicked`, catalog
/// order), the claimed corpse rites, and the flipped holds (their
/// names — the cascades run in the holds' own watchdogs; the streamed
/// face settles on their state watches).
#[derive(Default)]
pub struct BatchClaims {
    pub kicked: Vec<ProcessName>,
    pub corpses: Vec<CorpseClaim>,
    pub holds: Vec<ProcessName>,
}

/// THE PRESET-SWAP RECIPE's bundle ([`Grimoire::swap_root`]): the
/// caller's stage-1 pickup (`secured` — the new deps' refs, one
/// instantiation per name) plus everything stages 2–5 read. More than
/// seven words to say — the param-struct style, same as [`Rite`].
struct Swap<'a> {
    handle: &'a Arc<ProcessHandle>,
    meta: &'a Arc<ProcessMetadata>,
    root: &'a ProcessName,
    /// The body about to be chosen — its deps gate (stage 2), its
    /// selection announces at the recipe's entry (the early announce).
    instruction: &'a ProcessInstruction,
    secured: Vec<Arc<ProcessHandle>>,
    /// THE BIRTH GRACE, captured by the caller BEFORE any selection
    /// rewrite — the retiring attempt dies under the grace it was
    /// born under, though the selection it reads now names the new
    /// preset (the announce rides the decision; the grace rides the
    /// death boundary).
    birth_grace: Duration,
    reason: RaiseReason,
    gate: Duration,
    /// Role re-derivations move the pin RECORD with the selection —
    /// on the abort path too (the record's truth is what is CHOSEN,
    /// not what runs). The pin verb passes `false`: its own Ok path
    /// writes the record for every outcome.
    move_record: bool,
    /// The streamed operation's emitter (`None`: the plain POST face,
    /// or a walk without a verb — the apply's re-derivations).
    progress: Option<&'a Emitter>,
    /// Whether the retiring attempt holds a LIVE child — only then do
    /// the kill/postmortem stages fire (a corpse's or a hold's swap
    /// has nothing to take down, and its stream skips both stages).
    was_live: bool,
}

async fn retire(
    handle: &Arc<ProcessHandle>,
    meta: &Arc<ProcessMetadata>,
    fail_reason: CrashReason,
    grace: Option<Duration>,
) -> Result<(), ForestError> {
    let name = &handle.name;
    let (reply_tx, reply_rx) = oneshot::channel();
    if handle
        .kill_tx
        .send(WatchEvent::Retire {
            reply: reply_tx,
            grace,
        })
        .is_err()
    {
        // The watcher is gone — the handle is a husk (only reachable by
        // racing a teardown's last strong refs). Mark the wreckage, refuse.
        meta.state.send_replace(State::Crashed(fail_reason));
        return ForestGateSnafu {
            name: name.clone(),
            state: State::Dying,
        }
        .fail();
    }
    if reply_rx.await.is_err() {
        meta.state.send_replace(State::Crashed(fail_reason));
        return ForestGateSnafu {
            name: name.clone(),
            state: State::Dying,
        }
        .fail();
    }
    Ok(())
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
            // after the retire ladder) is part of the assignment.
            *handle.master.lock() = Some(raised.master);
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
                *handle.probe.lock() = spawn_evaluator(handle, meta, Some(check), feed);
            } else {
                verdict(meta, State::Alive);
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
                    // never the plain spawn failure — the screen's
                    // pre-spawn separators and the wire word must
                    // agree about what died.
                    let fail_reason = match err {
                        SpawnError::PreSpawn { .. } => CrashReason::PreSpawnFailed,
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

/// The pending-check phrase a gate names in its timeout refusal: the
/// dep's ACTIVE selection carries its check (the same instruction it
/// was raised with — the reuse rule); an unselected dep resolves its
/// default-dep preset. The check-less phrase never surfaces (a
/// check-less dep reports none, never pending) — the placeholder only
/// keeps `GateDep` total.
fn waiting_for(dep: &ProcessName, dep_meta: &Arc<ProcessMetadata>) -> String {
    let check = match dep_meta.selection.borrow().as_ref() {
        Some(instruction) => instruction.check.clone(),
        None => dep_meta.default_dep().check,
    };
    match check {
        Some(check) => format!("{dep}: {}", check.describe()),
        None => format!("{dep}: to be Alive"),
    }
}

/// The timeout refusal's second half: the pending checks' phrases when
/// the blockers were alive-but-unready, or the old sentence verbatim
/// when they never reached `Alive` at all — the check-less world's
/// refusal is byte-for-byte yesterday's.
fn gate_detail(pending: Vec<String>) -> String {
    if pending.is_empty() {
        String::from("its deps were not all Alive in time")
    } else {
        pending.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::num::NonZeroU16;
    use std::path::Path;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;
    use std::time::Instant;

    use super::Grimoire;
    use super::RestartOutcome;
    use super::claim_repose;
    use super::claim_retry;
    use super::claim_revive;
    use crate::config::EffectiveServer;
    use crate::config::normalize;
    use crate::entity::CrashReason;
    use crate::entity::PresetName;
    use crate::entity::ProcessInstruction;
    use crate::entity::ProcessMetadata;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::error::forest::ForestError;
    use crate::error::spawn::SpawnError;
    use crate::supervisor::spawn::RaiseReason;
    use crate::wire::LifecycleEvent;

    const TWO_PROCESSES: &str = "
processes:
  - name: postgres
    cmd: postgres
  - name: api
    presets:
      - name: production
        cmd: node
        args: [server.js]
        depends_on: [postgres]
      - name: debug
        cmd: node
        args: [--verbose]
        depends_on: [postgres]
";

    fn grimoire_from_yaml(yaml: &str) -> Grimoire {
        let loaded = crate::config::load(&write_temp(yaml)).expect("load");
        let resolved = normalize(loaded, &crate::util::paths::home_dir()).expect("normalize");
        let server = EffectiveServer {
            socket: Path::new("/tmp/unused.sock").to_path_buf(),
            rows: NonZeroU16::new(24).unwrap(),
            cols: NonZeroU16::new(80).unwrap(),
            scrollback: 1000,
        };
        Grimoire::from_resolved(&resolved, &server)
    }

    /// Unique temp config per call: a fixed name truncates under a
    /// concurrent reader (empty file → empty grimoire → mysterious
    /// assertion).
    fn write_temp(yaml: &str) -> std::path::PathBuf {
        static FILE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = FILE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "necroproc-grimoire-{}-{seq}.yaml",
            std::process::id()
        ));
        std::fs::write(&path, yaml).expect("write the temp config");
        path
    }

    /// The apply's payload, built the way the ledger builds it: the
    /// same loaders, a fresh yaml text.
    fn resolved_from_yaml(yaml: &str) -> crate::config::ResolvedConfig {
        let loaded = crate::config::load(&write_temp(yaml)).expect("load");
        normalize(loaded, &crate::util::paths::home_dir()).expect("normalize")
    }

    /// THE APPLY's law: the diff runs over the catalog
    /// keyed by NAME. A kept process's view syncs wholesale; a
    /// dropped process is RELEASED (the catalog entry gone); an added
    /// name is INSTALLED fresh `Idle`. The diff DTO names all three.
    #[tokio::test]
    async fn the_apply_diff_runs_over_the_catalog() {
        let grimoire = Arc::new(grimoire_from_yaml(TWO_PROCESSES));
        let fresh = resolved_from_yaml(
            "
processes:
  - name: postgres
    cmd: postgres-16
  - name: added
    cmd: newcomer
",
        );

        let diff = grimoire.apply_diff(&fresh, Duration::from_secs(1));

        // The name-level facts: api released, added installed, nothing
        // running so nothing restarted.
        let released: Vec<_> = diff.released.iter().map(|n| n.as_str()).collect();
        let added: Vec<_> = diff.added.iter().map(|n| n.as_str()).collect();
        assert_eq!(released, vec!["api"], "the removed name is released");
        assert_eq!(added, vec!["added"], "the added name is installed");
        assert!(diff.restarted.is_empty(), "nothing was running");

        // The removed process left the catalog entirely.
        assert!(
            !grimoire
                .metadata
                .read()
                .contains_key(&ProcessName::new("api")),
            "released: the catalog no longer speaks the name"
        );

        // The kept process's view speaks new.
        let postgres = grimoire
            .metadata
            .read()
            .get(&ProcessName::new("postgres"))
            .expect("kept")
            .clone();
        assert_eq!(
            postgres.default_pin().cmd,
            "postgres-16",
            "the view synced to the new body"
        );

        // The added process is INSTALLED but stays IDLE — the config is
        // the catalog's truth, not a command: it rises when a verb
        // claims it, the same lazy law as every boot-time node.
        let newcomer = grimoire
            .metadata
            .read()
            .get(&ProcessName::new("added"))
            .expect("installed")
            .clone();
        assert_eq!(
            newcomer.default_pin().cmd,
            "newcomer",
            "its body is the new config's"
        );
        assert_eq!(
            *newcomer.state.borrow(),
            State::Idle,
            "installed idle — no verb has claimed it"
        );
        assert!(
            grimoire.handle(&ProcessName::new("added")).is_none(),
            "no handle: nothing raised it"
        );
    }

    /// The async wait — the only one: the watchdog drives are runtime
    /// tasks now, so a std sleep here would starve the current-thread
    /// executor and the predicate could never be observed.
    async fn wait_for_named(what: &str, mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if predicate() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{what}: predicate never held within 3s");
    }

    #[allow(dead_code, unused_mut)]
    async fn wait_for(mut predicate: impl FnMut() -> bool) {
        wait_for_named("a wait", predicate).await;
    }

    /// The default-pin instruction for a process, cloned off its catalog.
    fn pin_instruction(grimoire: &Grimoire, name: &str) -> crate::entity::ProcessInstruction {
        let meta = grimoire
            .metadata(&ProcessName::new(name))
            .expect("configured");
        meta.preset(&meta.default_pin_name())
            .expect("catalog complete")
    }

    /// THE GHOST-NOTIFY LAW: a refused claim (or a skipped cascade
    /// flip) bumps NOTHING. `send_modify` notifies even when its
    /// closure changes nothing — and to a receiver the notify IS a
    /// transition: an armed attempt's verdict evaluator retires on
    /// any transition, so a ghost bump from a rival's refused claim
    /// stood down a fresh `rising` attempt's watch and left the
    /// attempt `Rising` forever (the restart-crashed wedge). Every
    /// claim speaks through `send_if_modified`.
    #[test]
    fn a_refused_claim_bumps_nothing_the_notify_is_the_transition() {
        let grimoire = grimoire_from_yaml(
            "processes:\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
        );
        let meta = grimoire
            .metadata(&ProcessName::new("sleeper"))
            .expect("configured");
        let mut rx = meta.state.subscribe();

        // Idle: every claim but claim_spawn refuses — and each refusal
        // must leave the watch untouched.
        assert!(!claim_retry(&meta), "Idle is not a hold");
        assert!(
            !rx.has_changed().expect("the watch is open"),
            "a refused claim_retry bumped the watch"
        );
        assert!(claim_revive(&meta).is_none(), "Idle is not a corpse");
        assert!(
            !rx.has_changed().expect("the watch is open"),
            "a refused claim_revive bumped the watch"
        );
        assert!(claim_repose(&meta, &ProcessName::new("sleeper")).is_err());
        assert!(
            !rx.has_changed().expect("the watch is open"),
            "a refused claim_repose bumped the watch"
        );

        // A landed claim DOES notify — the positive control.
        meta.state.send_replace(State::DepsFailed);
        assert!(
            rx.has_changed().expect("the watch is open"),
            "the hold landed"
        );
        rx.borrow_and_update();
        assert!(claim_retry(&meta), "the hold claims");
        assert!(
            rx.has_changed().expect("the watch is open"),
            "the claim spoke"
        );
    }

    #[test]
    fn the_catalog_is_built_eagerly_from_the_resolved_config() {
        let grimoire = grimoire_from_yaml(TWO_PROCESSES);

        assert_eq!(
            grimoire.metadata.read().len(),
            2,
            "every configured process, spawned or not"
        );
        let api = grimoire
            .metadata
            .read()
            .get(&ProcessName::new("api"))
            .expect("api cataloged")
            .clone();
        assert_eq!(*api.state.borrow(), State::Idle, "born idle — the lazy law");
        assert_eq!(
            api.preset_names().len(),
            2,
            "full preset catalog on the node"
        );
        let (pin, dep) = api.default_names();
        assert_eq!(pin.as_str(), "production", "first-in-list default");
        assert_eq!(dep.as_str(), "production");
        assert_eq!(
            api.screen.lock().screen().size(),
            (NonZeroU16::new(24).unwrap(), NonZeroU16::new(80).unwrap()),
            "screen geometry from the layered [server]"
        );
        assert!(
            grimoire.handle(&ProcessName::new("api")).is_none(),
            "no handle before the first attempt"
        );
    }

    #[tokio::test]
    async fn the_geometry_write_lands_its_process_and_speaks_resized() {
        // The resize verb's write, landed by the process's own watchdog
        // drive: the NAMED process's screen truth (set_size + the
        // boundary), the `Resized` broadcast naming it, the OTHER
        // process's screen untouched (mixed geometries are
        // representable), and the SILENT no-op — an unchanged write
        // answers `false` and fires nothing at all. With no live attempt
        // there is no PTY to touch (the daemon E2E proves the
        // live-child layer for real). The seats also raise both
        // processes (the birth law) — the boot chatter is drained and
        // the asserts filter for the Resized event.
        let grimoire = Arc::new(grimoire_from_yaml(TWO_PROCESSES));
        let mut events = grimoire.events.subscribe();
        let api = grimoire
            .metadata
            .read()
            .get(&ProcessName::new("api"))
            .expect("api cataloged")
            .clone();
        let postgres = grimoire
            .metadata
            .read()
            .get(&ProcessName::new("postgres"))
            .expect("postgres cataloged")
            .clone();
        // Let the boot raises speak before the write under test.
        tokio::time::sleep(Duration::from_millis(100)).await;

        // The write (the verb's whole body): api → 30×100.
        let changed = grimoire.resize_one(
            &ProcessName::new("api"),
            NonZeroU16::new(30).unwrap(),
            NonZeroU16::new(100).unwrap(),
        );
        assert!(changed, "a first move is a change");

        // The drive lands the apply — the broadcast is the IT-LANDED
        // signal, and it names whose geometry moved (other events may
        // interleave; this wait filters for the Resized fact).
        let landed = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                match events.recv().await {
                    Ok(event @ LifecycleEvent::Resized { .. }) => break event,
                    Ok(_) => continue,
                    Err(err) => panic!("the hub lives: {err}"),
                }
            }
        })
        .await
        .expect("the apply lands");
        assert!(
            matches!(
                landed,
                LifecycleEvent::Resized { ref process, rows: 30, cols: 100 }
                    if process == &ProcessName::new("api")
            ),
            "the broadcast names the moved process: {landed:?}"
        );

        // api's screen followed; postgres's kept its own stored truth.
        assert_eq!(
            api.screen.lock().screen().size(),
            (NonZeroU16::new(30).unwrap(), NonZeroU16::new(100).unwrap()),
            "api's parser followed its own geometry"
        );
        assert_eq!(
            postgres.screen.lock().screen().size(),
            (NonZeroU16::new(24).unwrap(), NonZeroU16::new(80).unwrap()),
            "postgres's screen is untouched — no world resize exists anymore"
        );
        assert_eq!(
            api.geometry.borrow().clone(),
            crate::wire::ScreenGeometry {
                rows: 30,
                cols: 100,
                scrollback: 1000
            },
            "the watchable is the stored truth"
        );

        // The SILENT no-op: the same geometry again — the receipt says
        // unchanged and the drive fires nothing (the dedup, proven by
        // the quiet hub: no further Resized for api).
        let changed = grimoire.resize_one(
            &ProcessName::new("api"),
            NonZeroU16::new(30).unwrap(),
            NonZeroU16::new(100).unwrap(),
        );
        assert!(!changed, "an unchanged write is no change");
        tokio::time::timeout(Duration::from_millis(300), async {
            loop {
                match events.recv().await {
                    Ok(LifecycleEvent::Resized { process, .. })
                        if process == ProcessName::new("api") =>
                    {
                        panic!("the unchanged write must stay silent: {process}")
                    }
                    Ok(_) => continue,
                    Err(_) => std::future::pending::<()>().await,
                }
            }
        })
        .await
        .expect_err("the unchanged write stayed silent — no broadcast");
        assert_eq!(
            postgres.screen.lock().screen().size(),
            (NonZeroU16::new(24).unwrap(), NonZeroU16::new(80).unwrap()),
            "silence everywhere: postgres never moved"
        );
    }

    #[tokio::test]
    async fn summon_walks_the_lifecycle_and_lands_alive() {
        // A real child that outlives the test body until its keeper drops
        // it — the summon's returned Arc is the keep-alive.
        let grimoire = Arc::new(grimoire_from_yaml(
            "processes:\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
        ));
        let mut events = grimoire.events.subscribe();
        grimoire.relay_state_changes();
        // Let the relay tasks reach their first poll — a summon runs
        // synchronously and would otherwise collapse the whole walk into
        // one watch value before any relay is watching (watch keeps only
        // the latest value).
        tokio::time::sleep(Duration::from_millis(50)).await;

        let name = ProcessName::new("sleeper");
        let summoned = grimoire
            .summon(
                &name,
                pin_instruction(&grimoire, "sleeper"),
                RaiseReason::Spawn,
            )
            .await
            .expect("the summon succeeds");
        let handle = summoned.handle;
        summoned.outcome.expect("the attempt ran");

        assert_eq!(*handle.state.borrow(), State::Alive);
        assert!(
            handle.pid.load(std::sync::atomic::Ordering::Acquire) > 0,
            "pid recorded"
        );
        assert!(
            handle
                .spawned_at_ms
                .load(std::sync::atomic::Ordering::Acquire)
                > 0,
            "spawn instant recorded"
        );
        assert!(
            grimoire.handle(&name).is_some(),
            "the weak upgrade now lands"
        );
        assert!(
            handle.master.lock().is_some(),
            "the live attempt owns its pty"
        );
        assert_eq!(
            meta_state(&grimoire, &name),
            State::Alive,
            "the handle's channel IS the metadata channel"
        );

        // The selection watch carries the instruction.
        let meta = grimoire.metadata(&name).expect("configured");
        assert!(
            meta.selection.borrow().is_some(),
            "selected before spawning"
        );

        // The SSE fan-out saw the walk's OUTCOME. Note what watch CAN
        // guarantee: latest-value semantics — a synchronous Idle→Summoning
        // →Rising→Alive walk collapses into one version bump, so the relay
        // (even mid-poll) reports the final state plus the selection, and
        // intermediate states may legitimately coalesce away. Clients
        // resync on gaps via GET /processes (the notification-stream
        // contract; these asserts pin the guaranteed floor, not the best
        // case). The relay tasks live on the tokio runtime, so the wait
        // must be async (std sleeps would starve the executor).
        let mut seen = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        let saw_alive = |seen: &Vec<LifecycleEvent>| {
            seen.iter().any(|event| {
                matches!(
                    event,
                    LifecycleEvent::State {
                        state: State::Alive,
                        ..
                    }
                )
            })
        };
        let saw_selection = |seen: &Vec<LifecycleEvent>| {
            seen.iter().any(|event| {
                matches!(
                    event,
                    LifecycleEvent::Selection {
                        preset: Some(_),
                        ..
                    }
                )
            })
        };
        while Instant::now() < deadline && !(saw_alive(&seen) && saw_selection(&seen)) {
            if let Ok(event) = events.try_recv() {
                seen.push(event);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let states: Vec<_> = seen
            .iter()
            .filter_map(|event| match event {
                LifecycleEvent::State { state, .. } => Some(*state),
                _ => None,
            })
            .collect();
        assert!(
            states.contains(&State::Alive),
            "the final state is always delivered: {states:?}"
        );
        assert!(
            seen.iter().any(|event| matches!(
                event,
                LifecycleEvent::Selection {
                    preset: Some(_),
                    ..
                }
            )),
            "selection fan-out carries the preset: {seen:?}"
        );
    }

    fn meta_state(grimoire: &Grimoire, name: &ProcessName) -> State {
        *grimoire.metadata(name).expect("configured").state.borrow()
    }

    /// The str-keyed variant the forest tests use.
    fn state_of(grimoire: &Grimoire, name: &str) -> State {
        meta_state(grimoire, &ProcessName::new(name))
    }

    #[tokio::test]
    async fn the_dying_mark_runs_the_whole_death_path() {
        // THE KILL IS THE MARK: the catalog's birth handle keeps the
        // node alive (the birth law), so the death is COMMANDED, not
        // dropped — the mark is the whole verb, and the watchdog walks
        // the ladder to the reap.
        let grimoire = Arc::new(grimoire_from_yaml(
            "processes:\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
        ));
        grimoire.relay_state_changes();
        let name = ProcessName::new("sleeper");
        let handle = grimoire
            .summon(
                &name,
                pin_instruction(&grimoire, "sleeper"),
                RaiseReason::Spawn,
            )
            .await
            .expect("the summon succeeds");
        wait_for(|| meta_state(&grimoire, &name) == State::Alive).await;

        // THE COMMAND: the dying claim; the watchdog ladder → Banished →
        // the child reaped.
        let pid = handle.handle.pid.load(std::sync::atomic::Ordering::Acquire);
        grimoire
            .metadata(&name)
            .expect("cataloged")
            .state
            .send_replace(State::Dying);
        wait_for(|| meta_state(&grimoire, &name) == State::Banished).await;

        // The child really died AND was reaped: kill(pid, 0) answers ESRCH
        // only once the watcher's reap removed the zombie (macOS has no
        // /proc to probe).
        wait_for(|| !crate::util::signal::pid_alive(pid)).await;

        // The kill owned the ending, and the death banner speaks it
        // BELOW the attempt's raise banner — one continuous history.
        wait_for(|| {
            let text = grimoire
                .metadata(&name)
                .expect("cataloged")
                .screen
                .lock()
                .screen()
                .contents();
            match (
                text.find("spawn #1 (spawn)"),
                text.find("stopped #1 (unpin)"),
            ) {
                (Some(raise), Some(stopped)) => raise < stopped,
                _ => false,
            }
        })
        .await;
    }

    #[tokio::test]
    async fn a_second_summon_while_alive_is_refused_by_the_gate() {
        let grimoire = Arc::new(grimoire_from_yaml(
            "processes:\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
        ));
        let name = ProcessName::new("sleeper");
        let keeper = grimoire
            .summon(
                &name,
                pin_instruction(&grimoire, "sleeper"),
                RaiseReason::Spawn,
            )
            .await
            .expect("first summon");
        keeper.outcome.expect("the attempt ran");
        wait_for(|| meta_state(&grimoire, &name) == State::Alive).await;

        let err = match grimoire
            .summon(
                &name,
                pin_instruction(&grimoire, "sleeper"),
                RaiseReason::Spawn,
            )
            .await
        {
            Err(err) => err,
            Ok(_) => panic!("the gate must refuse a second summon"),
        };
        assert!(matches!(err, SpawnError::Gate { .. }), "{err:?}");
        assert!(err.to_string().contains("Alive"), "{err}");
    }

    #[tokio::test]
    async fn a_failed_spawn_leaves_a_crashed_corpse_and_a_gate_blocked_state() {
        let grimoire = Arc::new(grimoire_from_yaml(
            "processes:\n  - name: ghost\n    cmd: /definitely/not/executable\n",
        ));
        let name = ProcessName::new("ghost");
        let summoned = grimoire
            .summon(
                &name,
                pin_instruction(&grimoire, "ghost"),
                RaiseReason::Spawn,
            )
            .await
            .expect("the corpse handle still comes back");
        let err = summoned
            .outcome
            .expect_err("exec of a nonexistent binary must fail");
        assert!(
            matches!(err, SpawnError::Landed { .. }),
            "the flip-and-await face carries the landing, not the detail: {err:?}"
        );
        let _keeper = summoned.handle;

        assert_eq!(
            meta_state(&grimoire, &name),
            State::Crashed(crate::entity::CrashReason::SpawnFailed),
            "the wreckage is marked for action"
        );
        assert!(
            grimoire.handle(&name).is_some(),
            "the corpse handle stays for a revive"
        );
        let meta = grimoire.metadata(&name).expect("configured");
        assert!(
            meta.selection.borrow().is_some(),
            "the restart target is retained"
        );
    }

    #[tokio::test]
    async fn an_unknown_process_cannot_be_summoned() {
        let grimoire = Arc::new(grimoire_from_yaml(TWO_PROCESSES));
        let err = match grimoire
            .summon(
                &ProcessName::new("ghost"),
                pin_instruction(&grimoire, "postgres"),
                RaiseReason::Spawn,
            )
            .await
        {
            Err(err) => err,
            Ok(_) => panic!("unknown names are refused"),
        };
        assert!(matches!(err, SpawnError::Unknown { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn the_relay_broadcasts_state_changes_and_only_changes() {
        let grimoire = Arc::new(grimoire_from_yaml(TWO_PROCESSES));
        let mut events = grimoire.events.subscribe();
        grimoire.relay_state_changes();

        let api = grimoire
            .metadata
            .read()
            .get(&ProcessName::new("api"))
            .expect("api cataloged")
            .clone();

        // No initial event: states arrive via GET /processes; the relay
        // forwards changes only.
        // (The relay task races its first poll; give it a beat to start.)
        tokio::time::sleep(Duration::from_millis(10)).await;
        api.state.send_replace(State::Summoning);
        tokio::time::sleep(Duration::from_millis(10)).await;
        let first = events.try_recv().expect("state change relayed");
        assert_eq!(
            first,
            LifecycleEvent::State {
                name: ProcessName::new("api"),
                state: State::Summoning,
            }
        );

        api.state.send_replace(State::Alive);
        tokio::time::sleep(Duration::from_millis(10)).await;
        let second = events.try_recv().expect("second change relayed");
        assert_eq!(
            second,
            LifecycleEvent::State {
                name: ProcessName::new("api"),
                state: State::Alive,
            }
        );
        assert!(
            events.try_recv().is_err(),
            "no phantom events — one broadcast per change"
        );
    }

    // ---- Pin & forest ----

    /// The pin-flow config: api's production preset needs postgres; its
    /// debug preset needs redis instead. All children are real /bin/sh
    /// sleepers (real PTYs, real watchers — the no-fakes rule of
    /// docs/development.md).
    const FOREST: &str = "
processes:
  - name: postgres
    cmd: /bin/sh
    args: [-c, 'sleep 30']
  - name: redis
    cmd: /bin/sh
    args: [-c, 'sleep 30']
  - name: api
    presets:
      - name: production
        cmd: /bin/sh
        args: [-c, 'sleep 30']
        depends_on: [postgres]
      - name: debug
        cmd: /bin/sh
        args: [-c, 'sleep 30']
        depends_on: [redis]
";

    const GATE: Duration = Duration::from_secs(3);

    fn spawn_at(grimoire: &Grimoire, name: &str) -> u64 {
        grimoire
            .handle(&ProcessName::new(name))
            .expect("handle exists")
            .spawned_at_ms
            .load(std::sync::atomic::Ordering::Acquire)
    }

    fn pid_of(grimoire: &Grimoire, name: &str) -> u32 {
        grimoire
            .handle(&ProcessName::new(name))
            .expect("handle exists")
            .pid
            .load(std::sync::atomic::Ordering::Acquire)
    }

    #[tokio::test]
    async fn pin_walks_the_closure_gated_and_lands_the_whole_subtree_alive() {
        let grimoire = Arc::new(grimoire_from_yaml(FOREST));
        grimoire.relay_state_changes();

        let resolved = grimoire
            .pin(&ProcessName::new("api"), None, GATE, None)
            .await
            .expect("the pin succeeds");
        assert_eq!(resolved.as_str(), "production", "the default-pin preset");

        wait_for_named("postgres alive", || {
            state_of(&grimoire, "postgres") == State::Alive
        })
        .await;
        wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
        // The gate honored the topo order: postgres rose first.
        assert!(
            spawn_at(&grimoire, "postgres") <= spawn_at(&grimoire, "api"),
            "deps before dependents"
        );
        assert!(grimoire.is_pinned(&ProcessName::new("api")));
        assert!(
            !grimoire.is_pinned(&ProcessName::new("postgres")),
            "the auto-raised dep is NOT pinned — the keep-alive is api's deps vec"
        );

        // The walk's own refs are gone: the pins entry + api's deps vec
        // (on the catalog entry) are the ONLY strong refs now (the
        // structural latch).
        let api_meta = grimoire
            .metadata(&ProcessName::new("api"))
            .expect("api is cataloged");
        assert_eq!(api_meta.deps.lock().len(), 1, "one direct dep wired");
    }

    #[tokio::test]
    async fn a_repin_with_the_resolved_preset_is_a_no_op() {
        let grimoire = Arc::new(grimoire_from_yaml(FOREST));
        let mut events = grimoire.events.subscribe();
        grimoire.relay_state_changes();
        tokio::time::sleep(Duration::from_millis(50)).await;

        grimoire
            .pin(&ProcessName::new("api"), None, GATE, None)
            .await
            .expect("first pin");
        wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
        let pid = pid_of(&grimoire, "api");
        // Drain the first pin's announcements before judging the re-pin.
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline {
            if events.try_recv().is_err() {
                tokio::time::sleep(Duration::from_millis(20)).await;
                if events.try_recv().is_err() {
                    break;
                }
            }
        }

        // Second pin, same resolved preset: no respawn, no new Pinned
        // event (watch fires on change; the pin vec is untouched).
        grimoire
            .pin(&ProcessName::new("api"), None, GATE, None)
            .await
            .expect("idempotent re-pin");
        assert_eq!(pid_of(&grimoire, "api"), pid, "the attempt was reused");
        // Give any phantom event a beat, then require silence on Pinned.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            !events
                .try_recv()
                .is_ok_and(|event| matches!(event, LifecycleEvent::Pinned { .. })),
            "an idempotent re-pin must not re-announce"
        );
    }

    #[tokio::test]
    async fn pin_promotes_a_live_dependency_without_respawning_it() {
        let grimoire = Arc::new(grimoire_from_yaml(FOREST));
        grimoire.relay_state_changes();

        grimoire
            .pin(&ProcessName::new("api"), None, GATE, None)
            .await
            .expect("api pin raises the closure");
        wait_for_named("postgres alive", || {
            state_of(&grimoire, "postgres") == State::Alive
        })
        .await;
        let postgres_pid = pid_of(&grimoire, "postgres");

        // Promotion: pinning the dep directly reuses the instantiation.
        grimoire
            .pin(&ProcessName::new("postgres"), None, GATE, None)
            .await
            .expect("the promotion");
        assert!(
            grimoire.is_pinned(&ProcessName::new("postgres")),
            "now a root"
        );
        assert_eq!(
            pid_of(&grimoire, "postgres"),
            postgres_pid,
            "one instantiation per name — no respawn"
        );
        assert_eq!(state_of(&grimoire, "postgres"), State::Alive);
    }

    #[tokio::test]
    async fn unpin_latches_while_another_holder_remains() {
        let grimoire = Arc::new(grimoire_from_yaml(FOREST));
        grimoire.relay_state_changes();

        grimoire
            .pin(&ProcessName::new("api"), None, GATE, None)
            .await
            .expect("api pin");
        grimoire
            .pin(&ProcessName::new("postgres"), None, GATE, None)
            .await
            .expect("postgres pin");
        wait_for_named("postgres alive", || {
            state_of(&grimoire, "postgres") == State::Alive
        })
        .await;

        // Unpin the dep: api's deps vec still holds it — Alive-but-unpinned.
        grimoire
            .unpin(&ProcessName::new("postgres"))
            .await
            .expect("the release");
        assert!(!grimoire.is_pinned(&ProcessName::new("postgres")));
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(
            state_of(&grimoire, "postgres"),
            State::Alive,
            "the latch holds: a dependent keeps it alive"
        );

        // Unpin api: the LAST ref chain releases — the cascade takes the
        // dep down with the root. The unpin's await already landed api's
        // banish; the cascade's dep follows on its own watchdog.
        grimoire
            .unpin(&ProcessName::new("api"))
            .await
            .expect("the release");
        wait_for(|| state_of(&grimoire, "api") == State::Banished).await;
        wait_for_named("postgres banished", || {
            eprintln!("POLL postgres {:?}", state_of(&grimoire, "postgres"));
            state_of(&grimoire, "postgres") == State::Banished
        })
        .await;
        assert!(
            grimoire.handle(&ProcessName::new("api")).is_none(),
            "no strong ref survives the cascade"
        );
    }

    #[tokio::test]
    async fn unpin_cascades_the_auto_raised_closure() {
        let grimoire = Arc::new(grimoire_from_yaml(FOREST));
        grimoire.relay_state_changes();
        let mut events = grimoire.events.subscribe();
        tokio::time::sleep(Duration::from_millis(50)).await;

        grimoire
            .pin(&ProcessName::new("api"), None, GATE, None)
            .await
            .expect("the pin");
        wait_for_named("postgres alive", || {
            state_of(&grimoire, "postgres") == State::Alive
        })
        .await;
        let postgres_pid = pid_of(&grimoire, "postgres");

        grimoire
            .unpin(&ProcessName::new("api"))
            .await
            .expect("the release");
        wait_for(|| state_of(&grimoire, "api") == State::Banished).await;
        wait_for_named("postgres banished", || {
            eprintln!("POLL postgres {:?}", state_of(&grimoire, "postgres"));
            state_of(&grimoire, "postgres") == State::Banished
        })
        .await;
        wait_for(|| !crate::util::signal::pid_alive(postgres_pid)).await;

        // The cascade's attribution: the auto-raised dep was Pruned (the
        // Pinned announcement from the walk is drained on the way).
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut pruned = None;
        while Instant::now() < deadline {
            match events.try_recv() {
                Ok(LifecycleEvent::Pruned { name }) if name.as_str() == "postgres" => {
                    pruned = Some(name);
                    break;
                }
                Ok(_) => continue,
                Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        }
        assert!(
            pruned.is_some(),
            "the sole-held dep is attributed to the cascade"
        );
    }

    #[tokio::test]
    async fn a_preset_swap_prunes_the_abandoned_dep_and_rises_with_the_new_one() {
        let grimoire = Arc::new(grimoire_from_yaml(FOREST));
        grimoire.relay_state_changes();
        let mut events = grimoire.events.subscribe();
        tokio::time::sleep(Duration::from_millis(50)).await;

        grimoire
            .pin(&ProcessName::new("api"), None, GATE, None)
            .await
            .expect("production pin");
        wait_for_named("postgres alive", || {
            state_of(&grimoire, "postgres") == State::Alive
        })
        .await;
        let api_pid = pid_of(&grimoire, "api");

        // The swap: same handle, fresh attempt, postgres abandoned (sole
        // holder = api's old deps vec), redis raised in its place.
        let resolved = grimoire
            .pin(
                &ProcessName::new("api"),
                Some(&crate::entity::PresetName::new("debug")),
                GATE,
                None,
            )
            .await
            .expect("the swap");
        assert_eq!(resolved.as_str(), "debug");

        wait_for_named("redis alive", || {
            state_of(&grimoire, "redis") == State::Alive
        })
        .await;
        wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
        wait_for_named("postgres banished", || {
            eprintln!("POLL postgres {:?}", state_of(&grimoire, "postgres"));
            state_of(&grimoire, "postgres") == State::Banished
        })
        .await;
        assert_ne!(
            pid_of(&grimoire, "api"),
            api_pid,
            "a fresh attempt on the SAME handle"
        );
        let selection = grimoire
            .metadata(&ProcessName::new("api"))
            .expect("cataloged")
            .selection
            .borrow()
            .clone()
            .expect("the swap target is on record");
        assert_eq!(selection.preset.as_str(), "debug");
        assert_eq!(
            grimoire
                .metadata(&ProcessName::new("api"))
                .expect("cataloged")
                .attempts
                .load(std::sync::atomic::Ordering::Relaxed),
            2,
            "the swap was the second attempt"
        );

        // Hub story: the swap re-announced Pinned with the new preset, and
        // the abandoned dep was attributed to the prune.
        let mut saw_pinned_debug = false;
        let mut saw_pruned_postgres = false;
        let deadline = Instant::now() + Duration::from_secs(2);
        while !(saw_pinned_debug && saw_pruned_postgres) && Instant::now() < deadline {
            match events.try_recv() {
                Ok(LifecycleEvent::Pinned { name, preset }) => {
                    saw_pinned_debug = name.as_str() == "api" && preset.as_str() == "debug";
                }
                Ok(LifecycleEvent::Pruned { name }) => {
                    saw_pruned_postgres = name.as_str() == "postgres";
                }
                _ => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        }
        assert!(saw_pinned_debug, "the swap re-announces the pin");
        assert!(saw_pruned_postgres, "the abandoned dep was pruned");
    }

    #[tokio::test]
    async fn restart_bounces_a_live_process_in_place() {
        let grimoire = Arc::new(grimoire_from_yaml(FOREST));
        grimoire.relay_state_changes();

        grimoire
            .pin(&ProcessName::new("api"), None, GATE, None)
            .await
            .expect("the pin");
        wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
        let api_pid = pid_of(&grimoire, "api");
        let postgres_pid = pid_of(&grimoire, "postgres");

        let attempt = grimoire
            .restart(&ProcessName::new("api"), GATE, None)
            .await
            .expect("the bounce");
        assert_eq!(attempt, RestartOutcome::Rite(2), "the second attempt");

        wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
        assert_ne!(pid_of(&grimoire, "api"), api_pid, "a fresh child");
        assert_eq!(
            pid_of(&grimoire, "postgres"),
            postgres_pid,
            "dependents' deps are untouched — postgres never bounced"
        );
        assert_eq!(
            grimoire
                .metadata(&ProcessName::new("api"))
                .expect("cataloged")
                .attempts
                .load(std::sync::atomic::Ordering::Relaxed),
            2
        );
        // The screen marks the rite.
        wait_for(|| {
            grimoire
                .metadata(&ProcessName::new("api"))
                .expect("cataloged")
                .screen
                .lock()
                .screen()
                .contents()
                .contains("(manual-restart)")
        })
        .await;
        // The retire ruling: the raise banner IS the boundary — the
        // retire writes NO death banner, so the two attempts' banners are
        // the only daemon lines in the history.
        let text = grimoire
            .metadata(&ProcessName::new("api"))
            .expect("cataloged")
            .screen
            .lock()
            .screen()
            .contents();
        assert!(
            !text.contains("stopped #") && !text.contains("crashed #"),
            "the retire writes no death banner: {text:?}"
        );
        assert_eq!(
            text.matches("· production ·").count(),
            2,
            "two attempts, two raise banners, nothing between — both \
             speak the selection's preset: {text:?}"
        );
    }

    #[tokio::test]
    async fn restart_revives_a_crashed_process() {
        let grimoire = Arc::new(grimoire_from_yaml(
            "processes:\n  - name: doomed\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
        ));
        grimoire.relay_state_changes();
        let name = ProcessName::new("doomed");

        grimoire
            .pin(&name, None, GATE, None)
            .await
            .expect("the pin");
        wait_for(|| state_of(&grimoire, "doomed") == State::Alive).await;

        // The child dies on its own: the corpse awaits user action.
        let pid = pid_of(&grimoire, "doomed");
        crate::util::signal::signal_group(pid, libc::SIGKILL);
        wait_for(|| matches!(state_of(&grimoire, "doomed"), State::Crashed(_))).await;
        // The death poll speaks the ending.
        wait_for(|| {
            grimoire
                .metadata(&name)
                .expect("cataloged")
                .screen
                .lock()
                .screen()
                .contents()
                .contains("crashed #1 (killed by signal)")
        })
        .await;

        let attempt = grimoire
            .restart(&name, GATE, None)
            .await
            .expect("the revive");
        assert_eq!(attempt, RestartOutcome::Rite(2));
        wait_for(|| state_of(&grimoire, "doomed") == State::Alive).await;
        assert_ne!(pid_of(&grimoire, "doomed"), pid);
        wait_for(|| {
            grimoire
                .metadata(&name)
                .expect("cataloged")
                .screen
                .lock()
                .screen()
                .contents()
                .contains("(revive)")
        })
        .await;
        // One continuous history, daemon-spoken at both edges of attempt
        // #1 and the raise edge of #2 — in that order, nothing wiped.
        let text = grimoire
            .metadata(&name)
            .expect("cataloged")
            .screen
            .lock()
            .screen()
            .contents();
        let ordered = |needle: &str| text.find(needle);
        match (
            ordered("spawn #1 (spawn)"),
            ordered("crashed #1 (killed by signal)"),
            ordered("(revive)"),
        ) {
            (Some(a), Some(b), Some(c)) => assert!(
                a < b && b < c,
                "raise, death, revive — in history order: {text:?}"
            ),
            (a, b, c) => panic!("a daemon line is missing: {a:?} {b:?} {c:?} — {text:?}"),
        }
    }

    /// The batch rite: ONE sweep claims every corpse and kicks
    /// each rite as its own detached walk. The receipt names the corpse
    /// ALONE — the alive sleeper keeps its pid (the claim's atomic step
    /// matches corpses only), the never-summoned idler keeps its idle —
    /// and the kicked walk LANDS: the fresh attempt rises on the same
    /// slot. A settled world refuses.
    #[tokio::test]
    async fn restart_crashed_claims_only_corpses_and_kicks_landing_walks() {
        let grimoire = Arc::new(grimoire_from_yaml(
            "processes:\n  - name: doomed\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n  - name: never\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
        ));
        let doomed = ProcessName::new("doomed");
        let sleeper = ProcessName::new("sleeper");

        // The untouched pair: one real alive summon (strong ref kept —
        // a dropped handle reaps its child), one never-summoned idler.
        let _keeper = grimoire
            .summon(
                &sleeper,
                pin_instruction(&grimoire, "sleeper"),
                RaiseReason::Spawn,
            )
            .await
            .expect("the sleeper rises")
            .handle;
        wait_for(|| state_of(&grimoire, "sleeper") == State::Alive).await;
        let sleeper_pid = pid_of(&grimoire, "sleeper");

        grimoire
            .pin(&doomed, None, GATE, None)
            .await
            .expect("the pin");
        wait_for(|| state_of(&grimoire, "doomed") == State::Alive).await;

        // The crash: the child dies on its own — the corpse awaits
        // user action.
        let corpse_pid = pid_of(&grimoire, "doomed");
        crate::util::signal::signal_group(corpse_pid, libc::SIGKILL);
        wait_for(|| matches!(state_of(&grimoire, "doomed"), State::Crashed(_))).await;

        // THE SWEEP: one pass, the corpse alone claimed.
        let kicked = grimoire.restart_crashed(GATE).expect("the corpse kickable");
        assert_eq!(
            kicked,
            vec![doomed.clone()],
            "the receipt names the corpse alone, in catalog order"
        );

        // The untouched hold their ground: the sleeper's attempt is
        // exactly the one it was, the idler stays idle (the lazy law —
        // it never rose because no verb ever claimed it).
        assert_eq!(state_of(&grimoire, "sleeper"), State::Alive);
        assert_eq!(pid_of(&grimoire, "sleeper"), sleeper_pid);
        assert_eq!(
            state_of(&grimoire, "never"),
            State::Idle,
            "never driven, never risen — idle stands"
        );

        // The kicked walk LANDS: the detached rite revives the corpse
        // on its own time — a fresh attempt, a fresh pid, same slot.
        // The walk lives on the tokio runtime; the async wait is the
        // only way a current-thread executor can ever observe it.
        wait_for(|| state_of(&grimoire, "doomed") == State::Alive).await;
        assert_ne!(pid_of(&grimoire, "doomed"), corpse_pid);

        // A settled world refuses: zero corpses, nothing to kick.
        let err = grimoire
            .restart_crashed(GATE)
            .expect_err("nothing is crashed anymore");
        assert!(matches!(err, ForestError::NothingCrashed { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn a_dep_crash_heralds_lost_dependency_and_restart_then_fails_clean() {
        let grimoire = Arc::new(grimoire_from_yaml(FOREST));
        grimoire.relay_state_changes();
        let mut events = grimoire.events.subscribe();
        tokio::time::sleep(Duration::from_millis(50)).await;

        grimoire
            .pin(&ProcessName::new("api"), None, GATE, None)
            .await
            .expect("the pin");
        wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;

        // Postgres dies: the DIRECT dependent lands
        // Crashed(LostDependency) via the relay's herald. Both waits need
        // relay/executor beats — async polling, not std sleeps.
        crate::util::signal::signal_group(pid_of(&grimoire, "postgres"), libc::SIGKILL);
        wait_for(|| {
            matches!(
                state_of(&grimoire, "postgres"),
                State::Crashed(CrashReason::Exited(None))
            )
        })
        .await;
        wait_for(|| {
            matches!(
                state_of(&grimoire, "api"),
                State::Crashed(CrashReason::LostDependency)
            )
        })
        .await;

        // Restarting api now re-gates on a dead dep — the gate refuses
        // fast and the corpse stays Crashed(RestartFailed).
        let err = match grimoire.restart(&ProcessName::new("api"), GATE, None).await {
            Err(err) => err,
            Ok(_) => panic!("the gate must refuse a restart over a dead dep"),
        };
        assert!(
            matches!(err, ForestError::Gate { .. }),
            "the blocking dep is reported: {err}"
        );
        assert_eq!(
            state_of(&grimoire, "api"),
            State::Crashed(CrashReason::RestartFailed),
            "the failed rite is on record"
        );
        let _ = &mut events;
    }

    #[tokio::test]
    async fn a_pin_over_a_crashed_dependency_holds_and_marks_deps_failed() {
        // A third root that also needs postgres: pinning it while
        // postgres is a HELD corpse does NOT refuse — the pin always
        // succeeds, and the retention law lands web `deps-failed`
        // holding the crashed dep (restart is the retry verb).
        let yaml = format!(
            "{FOREST}\n  - name: web\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n    depends_on: [postgres]\n"
        );
        let grimoire = Arc::new(grimoire_from_yaml(&yaml));
        grimoire.relay_state_changes();

        // postgres: pinned directly, then crashed — a held corpse.
        grimoire
            .pin(&ProcessName::new("postgres"), None, GATE, None)
            .await
            .expect("postgres pin");
        wait_for_named("postgres alive", || {
            state_of(&grimoire, "postgres") == State::Alive
        })
        .await;
        crate::util::signal::signal_group(pid_of(&grimoire, "postgres"), libc::SIGKILL);
        wait_for_named("postgres crashed", || {
            matches!(state_of(&grimoire, "postgres"), State::Crashed(_))
        })
        .await;

        // THE PIN OVER THE CORPSE LANDS THE HOLD — the retention law:
        // the gate refuses on the corpse and web keeps its selection,
        // holding the crashed dep (restart is the retry verb).
        grimoire
            .pin(&ProcessName::new("web"), None, GATE, None)
            .await
            .expect("the hold lands");
        let web_handle = grimoire
            .handle(&ProcessName::new("web"))
            .expect("the hold materialized the handle");
        assert_eq!(
            *web_handle.state.borrow(),
            State::DepsFailed,
            "the failed gate is a hold, not a revert"
        );
        // The selection is kept (the retry's raise target) and the
        // crashed dep is HELD (the deps vec is the keep-alive — no
        // cascade touched the corpse).
        let web_meta = grimoire
            .metadata(&ProcessName::new("web"))
            .expect("cataloged");
        assert!(
            web_meta.selection.borrow().is_some(),
            "the hold keeps its raise target"
        );
        assert_eq!(web_meta.deps.lock().len(), 1, "the hold keeps its closure");
        assert_eq!(*web_handle.state.borrow(), State::DepsFailed);
        assert!(matches!(state_of(&grimoire, "postgres"), State::Crashed(_)));
    }

    #[tokio::test]
    async fn a_failed_dep_raise_leaves_nothing_half_spawned() {
        // The dep cannot exec: its raise lands the spawn-failed corpse,
        // api's gate refuses into the hold — AND THE PIN SUCCEEDS (the
        // pin law: successful beside validation failure; the state is
        // the outcome). The wreckage is KEPT: the corpse held by the
        // hold's deps vec, the hold held by the pins entry — nothing
        // half-spawned, nothing reverted.
        let yaml = "
processes:
  - name: broken
    cmd: /definitely/not/executable
  - name: api
    presets:
      - name: default
        cmd: /bin/sh
        args: [-c, 'sleep 30']
        depends_on: [broken]
";
        let grimoire = Arc::new(grimoire_from_yaml(yaml));
        grimoire.relay_state_changes();

        let resolved = grimoire
            .pin(&ProcessName::new("api"), None, GATE, None)
            .await
            .expect("the pin succeeds — the state is the outcome");
        assert_eq!(resolved.as_str(), "default");
        wait_for(|| matches!(state_of(&grimoire, "broken"), State::Crashed(_))).await;
        wait_for(|| state_of(&grimoire, "api") == State::DepsFailed).await;

        // THE PINS ENTRY INSTALLED for the hold — the hold is held, and
        // the retry cascade is the way out.
        assert!(
            grimoire
                .pins
                .read()
                .iter()
                .any(|pin| pin.name == ProcessName::new("api")),
            "the hold landed pinned"
        );
        let api = grimoire
            .metadata(&ProcessName::new("api"))
            .expect("cataloged");
        assert_eq!(
            *api.state.borrow(),
            State::DepsFailed,
            "the gate refusal is the hold, not a revert"
        );
        assert_eq!(api.deps.lock().len(), 1, "the hold keeps its closure");

        // The dep: a spawn-failed CORPSE, on record and STAYING.
        assert!(
            grimoire.handle(&ProcessName::new("broken")).is_some(),
            "the corpse's handle stays for the revive"
        );
    }

    #[tokio::test]
    async fn a_banished_process_can_be_re_pinned_as_a_fresh_spawn() {
        let grimoire = Arc::new(grimoire_from_yaml(
            "processes:\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
        ));
        grimoire.relay_state_changes();
        let name = ProcessName::new("sleeper");

        grimoire
            .pin(&name, None, GATE, None)
            .await
            .expect("first pin");
        wait_for(|| state_of(&grimoire, "sleeper") == State::Alive).await;
        let first_pid = pid_of(&grimoire, "sleeper");
        grimoire.unpin(&name).await.expect("release");
        wait_for(|| state_of(&grimoire, "sleeper") == State::Banished).await;

        grimoire.pin(&name, None, GATE, None).await.expect("re-pin");
        wait_for(|| state_of(&grimoire, "sleeper") == State::Alive).await;
        assert_ne!(pid_of(&grimoire, "sleeper"), first_pid, "a fresh entity");
        assert_eq!(
            grimoire
                .metadata(&name)
                .expect("cataloged")
                .attempts
                .load(std::sync::atomic::Ordering::Relaxed),
            2,
            "the re-pin was the second attempt"
        );
    }

    #[tokio::test]
    async fn unpin_refuses_unknown_and_unpinned_names() {
        let grimoire = grimoire_from_yaml(FOREST);
        let err = match grimoire.unpin(&ProcessName::new("ghost")).await {
            Err(err) => err,
            Ok(_) => panic!("unknown names are 404s"),
        };
        assert!(matches!(err, ForestError::Unknown { .. }), "{err:?}");
        let err = match grimoire.unpin(&ProcessName::new("api")).await {
            Err(err) => err,
            Ok(_) => panic!("unpinned names are refused"),
        };
        assert!(matches!(err, ForestError::NotPinned { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn restart_refuses_a_never_summoned_slot() {
        let grimoire = grimoire_from_yaml(FOREST);
        let err = match grimoire.restart(&ProcessName::new("api"), GATE, None).await {
            Err(err) => err,
            Ok(_) => panic!("an Idle slot has nothing to restart"),
        };
        assert!(matches!(err, ForestError::NotSummoned { .. }), "{err:?}");
    }

    /// The restart verb's two shapes and the stream's seat: a crashed
    /// target walks the rite (`Rite` — the slot never seated, the
    /// stages riding the emitter parameter), a hold's flip is the
    /// whole verb (`Commanded`) and seats the streamed emitter for
    /// the hold's own watchdog to consume, and a flip that loses its
    /// race (a rival's claim owns the state) retracts the seat — the
    /// busy state refusing, the slot empty.
    #[tokio::test]
    async fn restart_tells_the_rite_from_the_command_and_seats_the_stream() {
        let grimoire = Arc::new(grimoire_from_yaml(FOREST));
        let postgres = ProcessName::new("postgres");
        let api = ProcessName::new("api");

        // THE STAGING: postgres rises and dies (the corpse), and api's
        // pin holds over it — api never rose, and postgres stays a
        // corpse for now. The pin summons api's own parked watcher,
        // so the flip's assertions below run in microseconds against
        // a 150ms poll.
        grimoire
            .pin(&postgres, None, GATE, None)
            .await
            .expect("the pin");
        wait_for_named("postgres alive", || {
            state_of(&grimoire, "postgres") == State::Alive
        })
        .await;
        crate::util::signal::signal_group(pid_of(&grimoire, "postgres"), libc::SIGKILL);
        wait_for_named("postgres crashed", || {
            matches!(state_of(&grimoire, "postgres"), State::Crashed(_))
        })
        .await;
        // THE HOLD: api's pin walks and its gate refuses on the corpse
        // — the hold lands (the pin verb adds nothing to a hold
        // afterwards; the walk itself carried the claim).
        grimoire
            .pin(&api, None, GATE, None)
            .await
            .expect("the hold lands");
        wait_for_named("api hold", || {
            state_of(&grimoire, "api") == State::DepsFailed
        })
        .await;

        // THE RITE SHAPE: the corpse revives in place — `Rite`, and
        // no slot ever seated (the stages ride the emitter parameter;
        // a corpse drives no retry cascade to consume one).
        let (emitter, _rx) = crate::supervisor::progress::Emitter::channel();
        let outcome = grimoire
            .restart(&postgres, GATE, Some(&emitter))
            .await
            .expect("the revive");
        assert_eq!(outcome, RestartOutcome::Rite(2), "the rite's shape");
        assert!(
            grimoire.take_progress(&postgres).is_none(),
            "the rite seats no slot"
        );

        // THE COMMAND SHAPE: the streamed flip lands (`Commanded` —
        // the attempt the cascade is expected to start). The seat is
        // consumed by the waking watchdog the instant the mark lands —
        // that is the design, so the assertion is on the STREAM: the
        // cascade's dep stage speaks into this walk's channel (a
        // stranger's emitter would never carry these frames).
        let (stream, mut stream_rx) = crate::supervisor::progress::Emitter::channel();
        let outcome = grimoire
            .restart(&api, GATE, Some(&stream))
            .await
            .expect("the flip");
        assert_eq!(
            outcome,
            RestartOutcome::Commanded(1),
            "the attempt the cascade is expected to start"
        );
        // THE MARK WAS THE COMMAND: the cascade runs (postgres is alive
        // again — the gate opens in a breath) and lands the hold's raise.
        wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
        let mut saw_dep_stage = false;
        while let Ok(frame) = stream_rx.try_recv() {
            if matches!(frame, crate::wire::WalkProgress::WaitingHealthyDeps) {
                saw_dep_stage = true;
                break;
            }
        }
        assert!(
            saw_dep_stage,
            "the cascade spoke its dep stage into the seated stream"
        );
        assert!(
            grimoire.take_progress(&api).is_none(),
            "the seat was consumed by the drive — take-once"
        );

        // THE LOST FLIP: a rival's rite owns the state (`Summoning` —
        // the atomic claim no flip can beat) — the verb refuses on
        // the busy state and the slot stays empty (the retract's
        // channel identity took this walk's seat back; a stranger's
        // would have stayed).
        grimoire
            .metadata(&api)
            .expect("configured")
            .state
            .send_replace(State::Summoning);
        let outcome = grimoire.restart(&api, GATE, Some(&emitter)).await;
        assert!(
            outcome.is_err(),
            "a busy hold refuses the rite path: {outcome:?}"
        );
        assert!(
            grimoire.take_progress(&api).is_none(),
            "the lost flip retracts its seat"
        );
    }

    /// The affected closure: the chain's crashed leaf joins its
    /// dependents' cast transitively (each hold carries its selection
    /// — the same edges the cascade's flips themselves read), and a
    /// satisfied middle is traversed — never collected — so the
    /// revived world's cast shrinks to the root alone.
    #[tokio::test]
    async fn the_retry_closure_names_the_affected_cast() {
        let grimoire = Arc::new(grimoire_from_yaml(
            "processes:\n  - name: leaf\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n  - name: middle\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n    depends_on: [leaf]\n  - name: root\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n    depends_on: [middle]\n",
        ));
        let leaf = ProcessName::new("leaf");
        let middle = ProcessName::new("middle");
        let root = ProcessName::new("root");

        // The corpse and the holds: leaf rises and dies, middle holds
        // over it, root holds over middle — each hold selected (the
        // pin populated it) and never risen.
        grimoire
            .pin(&leaf, None, GATE, None)
            .await
            .expect("the leaf rises");
        wait_for_named("leaf alive", || state_of(&grimoire, "leaf") == State::Alive).await;
        crate::util::signal::signal_group(pid_of(&grimoire, "leaf"), libc::SIGKILL);
        wait_for_named("leaf crashed", || {
            matches!(state_of(&grimoire, "leaf"), State::Crashed(_))
        })
        .await;
        // THE HOLDS come from real walks now: pin middle — its gate
        // refuses on the leaf's corpse and lands the hold — then pin
        // root, whose gate refuses on middle's hold.
        grimoire
            .pin(&middle, None, GATE, None)
            .await
            .expect("middle's hold lands");
        wait_for_named("middle hold", || {
            state_of(&grimoire, "middle") == State::DepsFailed
        })
        .await;
        grimoire
            .pin(&root, None, GATE, None)
            .await
            .expect("root's hold lands");
        wait_for_named("root hold", || {
            state_of(&grimoire, "root") == State::DepsFailed
        })
        .await;

        assert_eq!(
            grimoire.retry_closure(&root),
            vec![root.clone(), middle.clone(), leaf.clone()],
            "BFS: the root, its hold, the corpse beneath — the full affected cast"
        );

        // THE SATISFIED MIDDLE: the leaf revives (the rite), the
        // middle's flip cascade raises it (its own parked watchdog) —
        // and root's cast shrinks to itself: the alive middle is
        // traversed for its edges, collected by nobody.
        grimoire
            .restart(&leaf, GATE, None)
            .await
            .expect("the leaf's revive");
        wait_for_named("leaf alive", || state_of(&grimoire, "leaf") == State::Alive).await;
        grimoire
            .restart(&middle, GATE, None)
            .await
            .expect("the middle's flip");
        wait_for_named("middle alive", || {
            state_of(&grimoire, "middle") == State::Alive
        })
        .await;
        assert_eq!(
            grimoire.retry_closure(&root),
            vec![root.clone()],
            "a satisfied world is a cast of one"
        );
    }

    /// One bare grimoire with ONE process whose instruction carries the
    /// given snapshot path — built directly (the prod path is
    /// `from_resolved`, whose config-dir resolution the E2Es pin) so the
    /// test drives the metadata like the runtime would.
    fn snapshot_grimoire(snapshot: Option<PathBuf>) -> (Grimoire, Arc<ProcessMetadata>) {
        let mut presets = HashMap::new();
        presets.insert(
            PresetName::new("default"),
            ProcessInstruction {
                process: ProcessName::new("postgres"),
                preset: PresetName::new("default"),
                cmd: "postgres".into(),
                args: Vec::new(),
                cwd: None,
                config_dir: PathBuf::new(),
                env: crate::entity::EnvLayers {
                    process_env_file: None,
                    process_env: Default::default(),
                    preset_env_file: None,
                    preset_env: Default::default(),
                },
                depends_on: Vec::new(),
                stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
                snapshot_file: snapshot,
                pre_spawn: Vec::new(),
                postmortem: Vec::new(),
                check: None,
                watchs: crate::entity::WatchLayers::default(),
            },
        );
        let meta = Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            NonZeroU16::new(24).unwrap(),
            NonZeroU16::new(80).unwrap(),
            1000,
        ));
        let mut metadata = HashMap::new();
        metadata.insert(ProcessName::new("postgres"), meta.clone());
        let grimoire = Grimoire {
            metadata: parking_lot::RwLock::new(metadata),
            handles: parking_lot::RwLock::new(HashMap::new()),
            pins: parking_lot::RwLock::new(Vec::new()),
            events: tokio::sync::broadcast::channel(1024).0,
            boot_geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            watchdogs: parking_lot::Mutex::new(HashMap::new()),
            progress: parking_lot::Mutex::new(HashMap::new()),
            pending_raises: parking_lot::Mutex::new(HashMap::new()),
        };
        (grimoire, meta)
    }

    /// THE DUMP, unit-level: a summoned process (the attempts counter is
    /// the birth certificate) with a `snapshot_file` writes its file at
    /// the settle ritual's tail — atomically complete (the whole printed
    /// history is in it), the stamp IN THE FLOW (the row right after
    /// the screen's last content, the viewport's emptiness trailing
    /// it), and SELF-STYLED (the stamp row carries its own dim bytes —
    /// header and reset — not a diff-continuation of the banner before
    /// it).
    #[test]
    fn the_dump_writes_a_stamped_complete_screen_for_a_summoned_process() {
        let dir =
            std::env::temp_dir().join(format!("necroproc-snapshot-dump-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the temp dir");
        let snapshot = dir.join("postgres.snapshot");
        let _ = std::fs::remove_file(&snapshot);
        let (grimoire, meta) = snapshot_grimoire(Some(snapshot.clone()));
        // The life: summoned once, printed two lines. The screen is the
        // pump's — fed directly here, CRLF like a real child (the
        // cursor must sit at col 0, or the stamp would wrap mid-row).
        meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
        meta.screen
            .lock()
            .process(b"checkpoint complete\r\nready to accept\r\n");

        grimoire.dump_snapshots();

        let content = std::fs::read_to_string(&snapshot).expect("the snapshot exists");
        assert!(
            content.contains("checkpoint complete"),
            "the whole history is in the file: {content:?}"
        );
        assert!(
            content.contains("ready to accept"),
            "the viewport's tail is in the file too: {content:?}"
        );
        // IN THE FLOW: the stamp is the row RIGHT AFTER the screen's
        // last content — no viewport padding runs before it.
        assert!(
            content.contains("ready to accept\r\n\x1b[2m─── "),
            "the stamp rides the parser's flow, directly after the last \
             content row: {content:?}"
        );
        // SELF-STYLED: the stamp row carries its own dim header AND
        // reset — the diff-based capture would otherwise leave the row
        // bare (SGR only at attribute transitions) and a tail or
        // suffix replay would read the boundary bright.
        let stamp_at = content
            .rfind("\x1b[2m─── ")
            .expect("the stamp carries its own dim header");
        let stamp = &content[stamp_at..];
        assert!(
            stamp.contains("· default · dumped to snapshot ───\x1b[0m"),
            "the stamp names the act and closes its own style: {stamp:?}"
        );
        // THE TRAILING SHAPE: the viewport's emptiness trails the
        // stamp, and the capture's cursor-restore follows — seating
        // where the daemon's cursor ended (the row after the stamp).
        assert!(
            stamp.contains("\r\n\r\n"),
            "the padding trails the stamp: {stamp:?}"
        );
        let restore = content
            .rfind("\x1b[1G")
            .expect("the capture carries its cursor restore");
        assert!(
            restore > stamp_at,
            "the restore seats AFTER the stamp — the replay lands on the \
             daemon's final state"
        );
        // THE SCREEN TOO: the stamp rode the parser like any banner —
        // the screen's own last spoken line names where the screen
        // went.
        assert!(
            !super::tmp_sibling(&snapshot).exists(),
            "the rename consumed the sacrificial tmp"
        );
        std::fs::remove_dir_all(&dir).expect("clean the temp dir");
    }

    /// THE REPAIR'S TWO SHAPES, pinned at the helper: a stamp row the
    /// diff already gave a header (transition from a normal row) gains
    /// only the reset; a stamp row that inherited the dim wordlessly
    /// (following a banner) is wrapped whole; and a stamp that WRAPPED
    /// on a narrow screen has no contiguous row — the capture stands
    /// as-is.
    #[test]
    fn the_stamp_repair_knows_both_capture_shapes() {
        let body = "\u{2500}\u{2500}\u{2500} 2026-12-01T17:11:40Z \u{b7} default \u{b7} dumped to snapshot \u{2500}\u{2500}\u{2500}";

        // HEADER PRESENT (transition from a normal row): reset added,
        // header NOT duplicated. The capture's trailing padding is
        // preserved — the row gains only its reset.
        let capture = format!("ready to accept\r\n\x1b[2m{body}\r\n\r\n\r\n");
        let repaired = super::wrap_stamp_row(&capture, body).expect("the contiguous row repairs");
        assert_eq!(
            repaired,
            format!("ready to accept\r\n\x1b[2m{body}\x1b[0m\r\n\r\n\r\n\r\n"),
            "one header, one reset"
        );
        assert_eq!(repaired.matches("\x1b[2m").count(), 1, "no double header");

        // CONTINUITY (followed a dim banner, no SGR of its own): the
        // whole row wrapped.
        let capture = format!("─── earlier · banner ───\r\n{body}\r\n\r\n");
        let repaired = super::wrap_stamp_row(&capture, body).expect("the contiguous row repairs");
        assert_eq!(
            repaired,
            format!("─── earlier · banner ───\r\n\x1b[2m{body}\x1b[0m\r\n\r\n\r\n"),
            "the inherited dim becomes the row's own bytes"
        );

        // THE CAPTURE'S LAST ROW (full screen, no trailing separator):
        // repaired bare.
        let capture = format!("ready to accept\r\n\x1b[2m{body}");
        let repaired = super::wrap_stamp_row(&capture, body).expect("the last row repairs");
        assert_eq!(repaired, format!("ready to accept\r\n\x1b[2m{body}\x1b[0m"));

        // DEGENERATE (the stamp wrapped mid-row — no contiguous run):
        // None, the capture stands.
        let (head_part, tail_part) = body.split_at(20);
        let capture = format!("content\r\n{head_part}\r\n{tail_part}\r\n");
        assert_eq!(super::wrap_stamp_row(&capture, body), None);
    }

    /// THE ROUND TRIP — the format law proved at the unit level: what
    /// 8.1 dumped is what the restore rebuilds, byte-faithfully. Dump a
    /// known screen; a FRESH parser processing the file lands on the
    /// original grid AND cursor exactly; then a fresh grimoire's
    /// construction-tail restore seeds its screen, speaks the edge
    /// AFTER the content, and keeps the counters fresh (a restore brings
    /// back SCREEN CONTENT only).
    #[test]
    fn the_restore_rebuilds_the_dumped_screen_byte_faithfully() {
        let dir =
            std::env::temp_dir().join(format!("necroproc-restore-trip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the temp dir");
        let snapshot = dir.join("postgres.snapshot");
        let _ = std::fs::remove_file(&snapshot);

        // LIFE 1: a known screen, dumped at the settle tail.
        let (grimoire, meta) = snapshot_grimoire(Some(snapshot.clone()));
        meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
        meta.screen
            .lock()
            .process(b"checkpoint complete\r\nready to accept\r\n");
        grimoire.dump_snapshots();
        let a_dump = {
            let screen = meta.screen.lock();
            crate::server::screen_dump(screen.screen())
        };
        let a_cursor = meta.screen.lock().screen().cursor_position();

        // THE FAITHFUL REPLAY: a bare parser processing the file
        // lands on the same WHOLE-SCREEN state — every original row
        // present, in order, and the cursor seated where the dump left
        // it. (A full-screen capture replays as NEW lines: the
        // previous life scrolls into history and the viewport-only
        // picture shifts — but the whole-screen truth, what every dump
        // and pane shows, is what must rebuild. The replay's own
        // scroll contributes ONE scrollback row to the capture; the
        // visible-row sequence is the law.)
        let raw = std::fs::read(&snapshot).expect("the dump exists");
        let mut bare = vt100::Parser::new(
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            100,
        );
        bare.process(&raw);
        let bare_dump = crate::server::screen_dump(bare.screen());
        let rows_of = |dump: &str| -> Vec<String> {
            dump.split("\r\n")
                .filter_map(|row| {
                    // The visible text of one row: escapes stripped.
                    let mut text = String::new();
                    let mut chars = row.chars().peekable();
                    while let Some(c) = chars.next() {
                        if c == '\u{1b}' {
                            if chars.peek() == Some(&'[') {
                                chars.next();
                            }
                            for next in chars.by_ref() {
                                if ('\u{40}'..='\u{7e}').contains(&next) {
                                    break;
                                }
                            }
                        } else {
                            text.push(c);
                        }
                    }
                    let trimmed = text.trim_end().to_string();
                    if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed)
                    }
                })
                .collect()
        };
        assert_eq!(
            rows_of(&bare_dump),
            rows_of(&a_dump),
            "every original row lands in the fresh parser, in order: {bare_dump:?}"
        );
        assert_eq!(
            bare.screen().cursor_position(),
            a_cursor,
            "the cursor seats where the dump left it, so the next content continues below"
        );

        // THE CONSTRUCTION-TAIL RESTORE: a fresh grimoire over the same
        // path seeds its screen and speaks the edge.
        let (restored, rmeta) = snapshot_grimoire(Some(snapshot.clone()));
        restored.restore_snapshots();
        let dump = {
            let screen = rmeta.screen.lock();
            crate::server::screen_dump(screen.screen())
        };
        assert!(
            dump.contains("checkpoint complete") && dump.contains("ready to accept"),
            "the previous life is in the fresh screen: {dump:?}"
        );
        let dumped_at = dump
            .find("· dumped to snapshot ───")
            .expect("the dump stamp rode the file");
        let restored_at = dump
            .rfind("· restored from snapshot ───")
            .expect("the restore edge speaks the banner grammar");
        assert!(
            dumped_at < restored_at,
            "the previous life reads as everything-before-the-line: {dump:?}"
        );
        assert!(
            dump.contains("· default · restored from snapshot ───"),
            "the unselected edge speaks the default-pin preset: {dump:?}"
        );
        // SCREEN ONLY: the counters stay fresh — the restored history
        // is visibly the previous life.
        assert_eq!(
            rmeta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "a restore brings back the SCREEN only — the attempt counter stays fresh"
        );
        assert!(
            rmeta.last_death.lock().is_none(),
            "no last_death crosses the restart"
        );
        std::fs::remove_dir_all(&dir).expect("clean the temp dir");
    }

    /// THE NO-OPS: a MISSING file (the everyday first boot) and an
    /// ABSENT field both restore nothing — the fresh screen as today,
    /// byte-for-byte, silently. A process without `snapshot_file` never
    /// touches the disk at all.
    #[test]
    fn a_missing_file_and_an_absent_field_restore_nothing() {
        let dir =
            std::env::temp_dir().join(format!("necroproc-restore-noop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the temp dir");

        // MISSING (configured, no file): silent no-op.
        let (grimoire, meta) = snapshot_grimoire(Some(dir.join("never-dumped.snapshot")));
        grimoire.restore_snapshots();
        let dump = {
            let screen = meta.screen.lock();
            crate::server::screen_dump(screen.screen())
        };
        assert!(
            !dump.contains("restored from snapshot"),
            "a missing file speaks no restore edge: {dump:?}"
        );
        assert!(
            !dump.contains('\u{2500}'),
            "a missing file leaves the pristine capture — no banner anywhere: \
             {dump:?}"
        );

        // ABSENT field: nothing to read, nothing spoken, no panic.
        let (grimoire, meta) = snapshot_grimoire(None);
        grimoire.restore_snapshots();
        let dump = {
            let screen = meta.screen.lock();
            crate::server::screen_dump(screen.screen())
        };
        assert!(
            !dump.contains('\u{2500}'),
            "no field, no restore, no banner: {dump:?}"
        );
        std::fs::remove_dir_all(&dir).expect("clean the temp dir");
    }

    /// THE FAILURE POSTURE: a file at `snapshot_file` that carries no
    /// dump separator is NOT ours — corrupt, truncated, a stray — and
    /// never bricks the boot: warned and skipped, the screen boots
    /// fresh, no garbage renders, no restore edge speaks.
    #[test]
    fn a_foreign_file_at_snapshot_file_boots_fresh() {
        let dir =
            std::env::temp_dir().join(format!("necroproc-restore-corrupt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the temp dir");
        let snapshot = dir.join("postgres.snapshot");
        std::fs::write(&snapshot, b"hello world, not a snapshot at all")
            .expect("plant the foreign file");
        let (grimoire, meta) = snapshot_grimoire(Some(snapshot.clone()));
        grimoire.restore_snapshots();
        let dump = {
            let screen = meta.screen.lock();
            crate::server::screen_dump(screen.screen())
        };
        assert!(
            !dump.contains("restored from snapshot"),
            "a foreign file speaks no restore edge: {dump:?}"
        );
        assert!(
            !dump.contains("hello world"),
            "the foreign bytes never render: {dump:?}"
        );
        std::fs::remove_dir_all(&dir).expect("clean the temp dir");
    }

    /// AT CONSTRUCTION: the restore is the grimoire's own tail — a
    /// config loaded through the REAL path (`from_resolved`, the
    /// config-dir resolution included) comes up with its previous life
    /// already on the screen, before the daemon answers anything.
    #[test]
    fn the_restore_happens_at_grimoire_construction() {
        let dir =
            std::env::temp_dir().join(format!("necroproc-restore-boot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the temp dir");
        let snapshot = dir.join("postgres.snapshot");
        // The previous life's dump, planted where the config points.
        let (grimoire, meta) = snapshot_grimoire(Some(snapshot.clone()));
        meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
        meta.screen.lock().process(b"the first life\r\n");
        grimoire.dump_snapshots();

        // The REAL construction path — a config naming the snapshot,
        // normalized, from_resolved: the screen is already seeded.
        let yaml = format!(
            "processes:\n  - name: postgres\n    cmd: postgres\n    snapshot_file: {}\n",
            snapshot.display()
        );
        let restored = grimoire_from_yaml(&yaml);
        let rmeta = restored
            .metadata
            .read()
            .get(&ProcessName::new("postgres"))
            .expect("the catalog entry")
            .clone();
        let dump = {
            let screen = rmeta.screen.lock();
            crate::server::screen_dump(screen.screen())
        };
        assert!(
            dump.contains("the first life"),
            "the construction-tail restore seeded the screen: {dump:?}"
        );
        assert!(
            dump.contains("· restored from snapshot ───"),
            "the edge spoke at construction: {dump:?}"
        );
        std::fs::remove_dir_all(&dir).expect("clean the temp dir");
    }

    /// THE SKIPS: a never-summoned process (pristine screen — the
    /// attempts counter never moved) writes nothing even with the field
    /// configured, and an absent field writes nothing even for a
    /// summoned one. Dumping an empty history would fabricate one;
    /// every existing config keeps its meaning untouched.
    #[test]
    fn a_never_summoned_process_and_an_absent_field_write_nothing() {
        let dir =
            std::env::temp_dir().join(format!("necroproc-snapshot-skips-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the temp dir");
        let configured = dir.join("configured.snapshot");
        let _ = std::fs::remove_file(&configured);

        // Never summoned, field configured: no file.
        let (grimoire, _meta) = snapshot_grimoire(Some(configured.clone()));
        grimoire.dump_snapshots();
        assert!(
            !configured.exists(),
            "a pristine screen never dumps — no fabricated history"
        );

        // Summoned, field absent: still no file (there is nowhere to
        // write one — and no panic either).
        let (grimoire, meta) = snapshot_grimoire(None);
        meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
        grimoire.dump_snapshots();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// THE TMP+RENAME PROOF: the rename is the only visible step. A
    /// crash in the window between the tmp write and the rename —
    /// simulated by planting a partial tmp — leaves the previous good
    /// snapshot intact, byte-identical; the orphaned tmp is disposable
    /// and the next dump overwrites it.
    #[test]
    fn a_mid_write_crash_leaves_the_previous_snapshot_intact() {
        let dir =
            std::env::temp_dir().join(format!("necroproc-snapshot-crash-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the temp dir");
        let snapshot = dir.join("postgres.snapshot");
        let _ = std::fs::remove_file(&snapshot);
        let (grimoire, meta) = snapshot_grimoire(Some(snapshot.clone()));
        meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
        meta.screen.lock().process(b"the good life\n");

        // Snapshot v1 — complete, stamped.
        grimoire.dump_snapshots();
        let good = std::fs::read(&snapshot).expect("v1 exists");

        // THE CRASH WINDOW: a partial tmp written, the rename never
        // ran. Whatever the crash left at the tmp path, the snapshot
        // never saw it.
        std::fs::write(super::tmp_sibling(&snapshot), b"the screen is ab")
            .expect("plant the partial tmp");
        assert_eq!(
            std::fs::read(&snapshot).expect("v1 survives"),
            good,
            "the previous snapshot is byte-identical through the crash"
        );

        // The next dump recovers: the tmp is replaced whole, the
        // rename lands v2, no partial byte ever visible at the target.
        meta.screen.lock().process(b"the second life\n");
        grimoire.dump_snapshots();
        let v2 = std::fs::read_to_string(&snapshot).expect("v2 exists");
        assert!(
            v2.contains("the second life") && v2.contains("the good life"),
            "v2 accumulates the screen's whole history: {v2:?}"
        );
        assert!(
            !super::tmp_sibling(&snapshot).exists(),
            "the rename consumed the replacement tmp"
        );
        std::fs::remove_dir_all(&dir).expect("clean the temp dir");
    }

    /// The shutdown endpoint's settle-verdict: terminal
    /// states rest, live states don't — one live process anywhere spoils
    /// the whole grimoire's rest.
    #[test]
    fn at_rest_demands_terminal_states_everywhere() {
        let grimoire = grimoire_from_yaml(TWO_PROCESSES);
        // The lazy law: an untouched grimoire IS at rest — idle nodes
        // hold no handles and no watchdogs; there is nothing pending.
        assert!(grimoire.at_rest(), "an idle world is at rest");

        let meta = grimoire
            .metadata
            .read()
            .get(&ProcessName::new("postgres"))
            .expect("the catalog entry")
            .clone();
        meta.state.send_replace(State::Alive);
        assert!(!grimoire.at_rest(), "one live process spoils the rest");
        meta.state.send_replace(State::Dying);
        assert!(!grimoire.at_rest(), "mid-teardown is not rest");

        meta.state.send_replace(State::Banished);
        // The OTHER node's birth claim settles too — every entry must be
        // terminal before the grimoire rests.
        grimoire
            .metadata
            .read()
            .get(&ProcessName::new("api"))
            .expect("the catalog entry")
            .state
            .send_replace(State::Banished);
        assert!(grimoire.at_rest(), "banished is terminal");
        meta.state
            .send_replace(State::Crashed(CrashReason::LostDependency));
        assert!(grimoire.at_rest(), "a corpse needs no teardown");
    }
}
