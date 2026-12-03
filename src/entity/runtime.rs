//! The runtime structures (docs/architecture.md): the catalog entry that
//! survives handle drops ([`ProcessMetadata`]) and the on-demand entity
//! whose drop IS death ([`ProcessHandle`]). The state & selection
//! `tokio::sync::watch` channels live here; [`WatchEvent`] names what
//! travels the handle's kill channel — the watcher thread that *consumes*
//! it is `supervisor/watcher.rs`. Structures only — the registry
//! (`Grimoire`/`PinnedRoot`) is the supervisor's.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;
use std::time::Instant;

use crate::wire::ScreenGeometry;
use parking_lot::Mutex;
use parking_lot::RwLock;
use portable_pty::Child;
use portable_pty::MasterPty;
use serde::Deserialize;
use serde::Serialize;
use tokio::sync::broadcast;
use tokio::sync::watch;

use crate::entity::instruction::CrashReason;
use crate::entity::instruction::Health;
use crate::entity::instruction::PresetName;
use crate::entity::instruction::ProcessInstruction;
use crate::entity::instruction::ProcessName;
use crate::entity::instruction::State;

/// tokio broadcast capacity of one process's output fanout: a slow SSE
/// client hits `RecvError::Lagged`, resyncs from a fresh screen snapshot, and
/// daemon memory stays bounded.
const OUTPUT_CAPACITY: usize = 1024;

/// Raw PTY bytes as pumped from a live attempt — the payload of a
/// process's output broadcast. Base64 encoding is the wire layer's concern;
/// this carries bytes, verbatim, forever.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputChunk(Vec<u8>);

impl OutputChunk {
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for OutputChunk {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl From<OutputChunk> for Vec<u8> {
    fn from(chunk: OutputChunk) -> Self {
        chunk.0
    }
}

/// Why an attempt ENDED — the death banner's closing edge.
/// The daemon witnesses every ending and speaks the FAMILY, not the
/// syscall: a self-exit carries its crash verdict in the shared
/// [`CrashReason`] vocabulary (the same words the status tree and the
/// monitor strip speak); a kill-owned ending is the unpin family —
/// the last holder's drop AND the prune cascade's released deps arrive
/// at the watcher as the same `Kill` event, so one token speaks for
/// both (an unpin is what took the closure down either way). The same
/// vocabulary is the summary row's
/// `last death` fact, riding the wire verbatim — one death language,
/// spoken at the banner and on the read surface alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeathReason {
    /// The watcher's death poll reaped a self-exit.
    Crashed(CrashReason),
    /// The kill ladder owned the ending (unpin drop / pruned dep).
    Unpin,
}

impl DeathReason {
    /// The banner body — `crashed #N (exited (code 7))` /
    /// `stopped #N (unpin)`. Pure, so the vocabulary stays unit-tested
    /// beside [`CrashReason::as_text`]'s.
    pub fn body(&self, attempt: u32) -> String {
        match self {
            Self::Crashed(reason) => format!("crashed #{attempt} ({})", reason.as_text()),
            Self::Unpin => format!("stopped #{attempt} (unpin)"),
        }
    }

    /// The reason's own words, without the banner's frame — the
    /// `NECROPROC_DEATH_REASON` context var's value for a postmortem
    /// hook. The same words `body` names inside its parentheses: one
    /// death language, spoken at the banner and in the hook's env
    /// alike.
    pub fn as_words(&self) -> String {
        match self {
            Self::Crashed(reason) => reason.as_text(),
            Self::Unpin => String::from("unpin"),
        }
    }
}

/// The daemon's record of the last ending it WITNESSED: the
/// summary row's `last death` fact. Written exactly where
/// `write_death_banner` speaks (the two are one law — the row can
/// never disagree with the pane's banner), so a `Retire`
/// (restart/preset-swap) records NOTHING — the fresh attempt's raise
/// banner owns that boundary — and a failed raise, silent today,
/// records nothing either. Persists across later attempts: a revived
/// process stays honest about what killed it before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LastDeath {
    /// The attempt number that ended (the strip's
    /// `attempt #N` while it lived).
    pub attempt: u32,
    pub reason: DeathReason,
}

impl LastDeath {
    /// The banner's own words — `stopped #3 (unpin)`.
    pub fn as_text(&self) -> String {
        self.reason.body(self.attempt)
    }
}

/// The sync-only half of one process's catalog — what a raise
/// re-derives from (Phase 11.1). A config-apply swaps bodies here IN
/// PLACE, under the metadata's lock; the selection (the birth
/// instruction) is deliberately NOT part of this view.
pub struct ConfigView {
    /// The preset catalog — same shape as [`Config`] declared it, one
    /// entry per configured preset (TUI dropdown, preset swap).
    pub presets: HashMap<PresetName, ProcessInstruction>,
    /// Post-resolution: explicit or first-in-list.
    pub default_pin_preset: PresetName,
    /// Preset used when the process is raised as a dependency.
    pub default_dep_preset: PresetName,
}

impl ConfigView {
    /// The role-default preset's instruction — the named default if
    /// the view still holds it, else the view's first (sorted) preset.
    /// The fallback exists for the post-apply world: a sync stores a
    /// role default AS WRITTEN, and a default naming an added-only
    /// preset (dropped from a shape-stable view) falls back by role at
    /// raise instead of panicking on the old "normalize guarantees"
    /// assumption.
    fn role_instruction(&self, default: &PresetName) -> ProcessInstruction {
        self.presets
            .get(default)
            .cloned()
            .or_else(|| {
                // Deterministic fallback: the alphabetically first preset
                // the view holds (HashMap iteration order is arbitrary).
                let mut names: Vec<PresetName> = self.presets.keys().cloned().collect();
                names.sort();
                names.first().map(|name| self.presets[name].clone())
            })
            .expect("a config view is never empty (normalize guarantees at least one preset)")
    }
}

/// The catalog entry for one configured process — present for EVERY process
/// in the grimoire, regardless of run state, and `Arc`-shared with pump &
/// watcher threads and SSE handlers. Owns everything that must survive
/// handle drops (the persistence rule): the authoritative screen (never
/// reset across restarts) and the output fanout channel (constant for the
/// daemon's lifetime — a restart never touches subscribers).
pub struct ProcessMetadata {
    /// Watchable state lives HERE — one channel per process, birth to
    /// banishment.
    pub state: watch::Sender<State>,
    /// The chosen preset's instruction — `None` while unselected
    /// (`Idle`-but-selected is valid; `None` means unselected, not
    /// not-running). Retained through `Crashed` (the restart target).
    /// THE BIRTH INSTRUCTION: resolved once at raise, never rewritten
    /// under a live attempt's feet — a config-apply sync updates the
    /// view below but skips this, so the death edge (kill grace,
    /// postmortem walk) keeps speaking what the attempt was born
    /// under until it retires. Every raise is a new birth.
    pub selection: watch::Sender<Option<ProcessInstruction>>,
    /// The sync-only half of the catalog (Phase 11.1): the preset
    /// bodies and role defaults a raise re-derives from, behind one
    /// lock. A config apply swaps bodies IN PLACE here — same
    /// metadata, same screens, same selections — while the selection
    /// above stays the birth capture. Shape-stable by law: a sync
    /// keeps every preset the view already holds (a preset the new
    /// config dropped is carried as-is), updates only the bodies the
    /// new config still declares, and never installs an added one.
    pub config_view: RwLock<ConfigView>,
    /// The authoritative terminal — the pump thread is its SOLE writer;
    /// snapshots (`contents_formatted()`) seed SSE and dumps. Geometry comes
    /// from the layered `[server]` settings (allocated eagerly at config
    /// load, so subscriptions work from t=0).
    pub screen: Arc<Mutex<vt100::Parser>>,
    /// The stored size, watchable: the ONE geometry fact — the resize
    /// verb writes it, the per-process apply task follows it (screen
    /// set_size + boundary, the live PTY, the `Resized` broadcast), and
    /// the spawner reads it when raising (the summon-time inheritance).
    /// Seeded from the layered `[server]` settings at construction so
    /// subscribers work from t=0, exactly like the screen parser's
    /// eager allocation. One channel per process, birth to banishment.
    pub geometry: watch::Sender<ScreenGeometry>,
    /// SSE fanout to clients.
    pub output_tx: broadcast::Sender<OutputChunk>,
    /// The config view's generation (Phase 11.4): `sync_config` bumps
    /// it on every apply. The per-process file watcher parks on it — a
    /// bump means the view's bodies changed, so the RESOLVED watch set
    /// (env_file paths re-expand against the fresh env maps) may have
    /// moved and must be re-derived. A counter, not the set: the
    /// watcher re-resolves cheaply on the tick.
    pub watch_generation: tokio::sync::watch::Sender<u64>,
    /// Completed spawn attempts, INCLUDING the first (the summary's
    /// `restarts` is this minus one — derived on the wire).
    /// Touched by the spawner via the atomic — metadata is `Arc`-shared,
    /// no lock needed for a counter.
    pub attempts: AtomicU32,
    /// The last ending the daemon WITNESSED ([`LastDeath`]) —
    /// written by the same stroke that speaks the death banner,
    /// so the summary row and the pane's banner can never disagree.
    /// `None` until a first death; never reset after.
    pub last_death: Mutex<Option<LastDeath>>,
    /// The CURRENT attempt's health fact ([`Health`]) — the check's
    /// verdict, watchable so the spawn gates poll it beside the state.
    /// Reset at every attempt's start (pending when a check is
    /// configured, none otherwise), latched healthy by the evaluator
    /// task, and returned to none whenever the attempt ends — the
    /// fact speaks only for a live attempt. One channel per process,
    /// birth to banishment.
    pub health: watch::Sender<Health>,
}

impl ProcessMetadata {
    /// Birth state invariants: `Idle`, unselected, fresh empty
    /// screen, fanout channel open from the start (subscribers may exist
    /// before the first spawn), zero restarts.
    pub fn new(
        presets: HashMap<PresetName, ProcessInstruction>,
        default_pin_preset: PresetName,
        default_dep_preset: PresetName,
        rows: std::num::NonZeroU16,
        cols: std::num::NonZeroU16,
        scrollback: usize,
    ) -> Self {
        Self {
            state: watch::channel(State::Idle).0,
            selection: watch::channel(None).0,
            config_view: RwLock::new(ConfigView {
                presets,
                default_pin_preset,
                default_dep_preset,
            }),
            screen: Arc::new(Mutex::new(vt100::Parser::new(rows, cols, scrollback))),
            geometry: watch::channel(ScreenGeometry {
                rows: rows.get(),
                cols: cols.get(),
                scrollback: u32::try_from(scrollback)
                    .expect("a screen scrollback fits u32 on every target"),
            })
            .0,
            output_tx: broadcast::channel(OUTPUT_CAPACITY).0,
            watch_generation: tokio::sync::watch::channel(0).0,
            attempts: AtomicU32::new(0),
            last_death: Mutex::new(None),
            health: watch::channel(Health::None).0,
        }
    }

    /// The role-default preset NAMES — the summary row's vocabulary.
    pub fn default_names(&self) -> (PresetName, PresetName) {
        let view = self.config_view.read();
        (
            view.default_pin_preset.clone(),
            view.default_dep_preset.clone(),
        )
    }

    /// The default-PIN preset's instruction (the named default, or the
    /// deterministic fallback — see [`ConfigView::role_instruction`]).
    pub fn default_pin(&self) -> ProcessInstruction {
        let view = self.config_view.read();
        view.role_instruction(&view.default_pin_preset)
    }

    /// The default-DEP preset's instruction (a dependency-role spawn's
    /// body).
    pub fn default_dep(&self) -> ProcessInstruction {
        let view = self.config_view.read();
        view.role_instruction(&view.default_dep_preset)
    }

    /// The default-pin preset's name, verbatim — even when the view no
    /// longer holds it (a post-apply dangling default falls back at
    /// raise, not here).
    pub fn default_pin_name(&self) -> PresetName {
        self.config_view.read().default_pin_preset.clone()
    }

    /// Does the view hold this preset? (A pin's explicit choice
    /// resolves against the synced view.)
    pub fn contains_preset(&self, name: &PresetName) -> bool {
        self.config_view.read().presets.contains_key(name)
    }

    /// The preset's body — `None` when the view doesn't hold it.
    pub fn preset(&self, name: &PresetName) -> Option<ProcessInstruction> {
        self.config_view.read().presets.get(name).cloned()
    }

    /// The view's preset names, sorted (the summary row's list).
    pub fn preset_names(&self) -> Vec<PresetName> {
        let mut names: Vec<PresetName> = self.config_view.read().presets.keys().cloned().collect();
        names.sort();
        names
    }

    /// The PROCESS-level snapshot destination — every preset's
    /// instruction carries the same path; the first sorted preset
    /// answers.
    pub fn snapshot_file(&self) -> Option<PathBuf> {
        self.preset_names().into_iter().find_map(|name| {
            self.preset(&name)
                .and_then(|instruction| instruction.snapshot_file)
        })
    }

    /// THE RAISE HALF of the tempo: the fresh body a restart/revive
    /// raises with — the birth preset's CURRENT view body, not the
    /// birth capture itself. The birth's preset names the slot; the
    /// view's body speaks new. When the view no longer holds the birth
    /// preset (a rule-5 rename — the new config dropped the name), the
    /// ROOT-role default answers (the default-pin preset, else its
    /// deterministic fallback): a user-driven revive/restart is a root
    /// action. The GRIMOIRE refines this with pin awareness (rule 5's
    /// by-role choice: pinned → pin default, unpinned → dep default) —
    /// the metadata alone cannot see the pin set.
    pub fn fresh_instruction(&self, birth: &ProcessInstruction) -> ProcessInstruction {
        self.preset(&birth.preset)
            .unwrap_or_else(|| self.default_pin())
    }

    /// THE SYNC (Phase 11.2): a config apply's body swap for one kept
    /// process. The view's presets are REPLACED WHOLESALE by the fresh
    /// config's — presets the new config dropped LEAVE the view, presets
    /// it adds are INSTALLED — and the role defaults store AS WRITTEN
    /// (a dangling one falls back at raise). The 11.1 shape-stable law
    /// (merge-back + additions-drop) is RETIRED: 11.2's diff owns
    /// removals (RELEASED) and additions (INSTALLED) at the PROCESS
    /// level; within a kept process, the view is simply the new config's
    /// vocabulary. The selection is untouched — the birth law: a live
    /// attempt keeps its birth instruction until it retires.
    pub fn sync_config(
        &self,
        fresh_presets: &BTreeMap<PresetName, ProcessInstruction>,
        default_pin_preset: &PresetName,
        default_dep_preset: &PresetName,
    ) {
        let mut view = self.config_view.write();
        view.presets = fresh_presets
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        view.default_pin_preset = default_pin_preset.clone();
        view.default_dep_preset = default_dep_preset.clone();
        // THE WATCHER'S TICK (Phase 11.4): the view's bodies changed —
        // the resolved env_file paths may have moved with them (an env
        // map is an expansion input). The bump is unconditional: the
        // per-process watcher re-derives its watch set on every apply,
        // and a set that did not move costs one resolution.
        self.watch_generation.send_modify(|generation| {
            *generation = generation.wrapping_add(1);
        });
    }

    /// The banner voice (the screen is THIS metadata's, and so
    /// is the speech onto it): the dim
    /// boundary line at the edges of an attempt, spoken through the
    /// screen + fanout under one lock hold. `attach` and the TUI see it
    /// with zero protocol change. Returns the line's exact bytes — the
    /// same words the screen received — so a caller that must PERSIST
    /// the banner (the settle ritual's snapshot stamp) speaks and keeps
    /// the bytes in one stroke, never re-building (and re-timestamping)
    /// a second copy.
    ///
    /// The line's middle token speaks the attempt's PRESET — the same
    /// selection watchable every other consumer reads, so the line
    /// cannot disagree with the summary row's preset: the raise
    /// separator reads the NEW attempt (selection is populated strictly
    /// before the spawner writes the separator), a death banner reads
    /// the dying attempt (the selection is stable across a non-swap
    /// death, and a swap's retire writes no banner — an old preset's
    /// name can never leak onto a new attempt's edge), and the
    /// unselected edge (a resize boundary on an idle process) speaks
    /// the default-pin preset. The daemon still signs its tracing logs;
    /// this is the SCREEN's voice, and the screen speaks the process's
    /// preset world.
    pub fn write_banner(&self, body: &str) -> String {
        let line = self.banner_line(body);
        let mut screen = self.screen.lock();
        screen.process(line.as_bytes());
        let _ = self
            .output_tx
            .send(crate::entity::OutputChunk::from(line.as_bytes().to_vec()));
        line
    }

    /// One banner line's raw bytes — the dim boundary with the
    /// timestamp and the preset in the middle, exactly what
    /// [`Self::write_banner`] processes into the screen and fans out.
    fn banner_line(&self, body: &str) -> String {
        // Cloned out of the watch guard — the guard's borrow ends with
        // this statement, and a preset name is a one-string newtype.
        let preset = match self.selection.borrow().as_ref() {
            Some(instruction) => instruction.preset.clone(),
            None => self.default_pin_name(),
        };
        format!(
            "\x1b[2m─── {} · {preset} · {body} ───\x1b[0m\r\n",
            crate::util::time::iso8601_utc(jiff::Timestamp::now()),
        )
    }

    /// The hook walk's echo: a hook's own captured bytes (its stderr —
    /// and its stdout too when the hook is unflagged) land on the
    /// screen and the fanout RAW, between the daemon's stamped
    /// separators — the hook speaks in its own voice, the daemon only
    /// signs the edges. The hook's pipes are PLAIN pipes — no tty
    /// driver — so its line feeds stay bare, and a bare LF on a vt100
    /// moves down KEEPING THE COLUMN: the next separator would start
    /// mid-row and wrap mangled. This echo does the tty driver's
    /// ONLCR work itself: every bare `\n` becomes `\r\n`, every line
    /// commits to column 0, and a trailing line ending is ensured so a
    /// final partial line still lands. Same feed path as
    /// [`Self::write_banner`]: screen + broadcast under one lock
    /// hold, zero protocol change.
    pub fn write_output(&self, bytes: &[u8]) {
        let mut echo = Vec::with_capacity(bytes.len() + 2);
        let mut after_cr = false;
        for &b in bytes {
            if b == b'\n' && !after_cr {
                echo.push(b'\r');
            }
            echo.push(b);
            after_cr = b == b'\r';
        }
        if !echo.ends_with(b"\r\n") {
            echo.extend_from_slice(b"\r\n");
        }
        let mut screen = self.screen.lock();
        screen.process(&echo);
        let _ = self.output_tx.send(crate::entity::OutputChunk::from(echo));
    }

    /// The seat's geometry moving: THIS screen resizes and speaks
    /// the boundary. The resize lands first (vt100 re-wraps the old
    /// grid's history), then the separator writes on the NEW grid — the
    /// first line of the new epoch, `resized to R×C` in the boot line's
    /// own rows×cols order. Every edge the operator sees gets the same
    /// dim grammar: spawn, death, resize — and (via the continuous
    /// watch, the one mid-attempt voice) `degraded`/`recovered`.
    pub fn resize_screen(&self, rows: std::num::NonZeroU16, cols: std::num::NonZeroU16) {
        self.screen.lock().set_size(rows, cols);
        self.write_banner(&format!("resized to {}×{}", rows, cols));
    }
}

/// Termination ticket for one attempt's pump thread. The thread flips
/// [`AttemptPump::done`] as its very last act, which lets the watcher
/// BOUND its wait: a child that daemonized (double-forked into a new
/// session) can hold the pty slave open forever, wedging the pump's read —
/// the watcher detaches such a pump rather than stalling the whole
/// teardown cascade behind a `JoinHandle::join` that std gives no timeout
/// for. Entity-owned so [`WatchEvent::Adopt`] can carry it (supervisor
/// constructs it; this layer never imports upward).
pub struct AttemptPump {
    pub handle: JoinHandle<()>,
    done: Arc<AtomicBool>,
}

impl AttemptPump {
    pub fn new(handle: JoinHandle<()>, done: Arc<AtomicBool>) -> Self {
        Self { handle, done }
    }

    /// Whether the feed has ended (the thread may not be fully reaped yet).
    pub fn finished(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }

    /// Wait up to `limit` for the feed to end, then drop the ticket:
    /// joining a finished thread reaps it; a wedged one detaches.
    pub fn join_bounded(self, limit: Duration) {
        let deadline = Instant::now() + limit;
        while !self.finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// What travels a handle's kill channel into its watcher thread —
/// the events serialize every death; `Adopt` swaps in a fresh attempt on a
/// restart. Definition lives here, beside [`ProcessHandle::kill_tx`] (the
/// bottom layer must never import `supervisor` upward); the consuming
/// thread is `supervisor/watcher.rs`.
pub enum WatchEvent {
    /// Per attempt, from the spawner: the watcher takes ownership of the new
    /// child + the pump thread (joined at teardown). Restart = Kill the old
    /// attempt → Adopt the new one on the SAME watcher. Death itself is NOT
    /// an event: the watcher polls `try_wait` between commands (std
    /// threads cannot select over a blocking `wait` and a command channel,
    /// so the watcher owns the child outright and never signals a reaped
    /// pid).
    Adopt {
        child: Box<dyn Child + Send>,
        pump: AttemptPump,
    },
    /// From `Drop` on a LIVE handle: SIGTERM → grace → SIGKILL → reap →
    /// close master → join pump → the death banner `stopped #N
    /// (unpin)` (the kill owns the ending and speaks it; one token
    /// for the whole unpin family, the prune cascade's released deps
    /// included) → `Banished` → prune deps.
    Kill { deps: Vec<Arc<ProcessHandle>> },
    /// From `Drop` when the state check saw `Crashed`: teardown without the
    /// signal phase (nothing alive to signal). Silent: the death
    /// poll's `crashed #N` banner already spoke this ending — exactly one
    /// banner per death.
    Cleanup { deps: Vec<Arc<ProcessHandle>> },
    /// The attempt-scoped teardown: run the signal
    /// ladder + reap + join the pump, then resolve the reply and return to
    /// parked-awaiting-`Adopt`. This is NOT the banishing `Kill`: no
    /// `Banished`, no selection clear, no deps release — the handle (and
    /// its dependents' Arc refs) stay intact while the grimoire swaps the
    /// attempt underneath them. Restart and preset swap both ride it, and
    /// write NO death banner: the fresh attempt's raise banner is
    /// the boundary.
    ///
    /// `grace` is THE BIRTH GRACE, captured by the caller before any
    /// selection rewrite (Phase 11.3's early announce: the swap
    /// announces its preset right after the decision — the ladder must
    /// never read that rewritten selection for the retiring attempt).
    /// `None` keeps the old source: the ladder reads the selection
    /// (still the birth capture on every other rite).
    Retire {
        reply: tokio::sync::oneshot::Sender<()>,
        grace: Option<Duration>,
    },
    /// From the health evaluator: the attempt's readiness check never
    /// passed within the check's own timeout. The signal ladder ends
    /// the attempt, the death banner speaks the daemon's verdict —
    /// `crashed #N (healthcheck-failed)` — and the state lands
    /// `Crashed(HealthcheckFailed)`: a corpse like any self-exit,
    /// revivable, its deps still held, its dependents heralded. NO
    /// banish, NO selection clear. The arm only owns a LIVE attempt —
    /// if the poll already reaped a self-exit (or a kill claimed
    /// `Dying`), the ending is spoken and this verdict retires
    /// silently (exactly one banner per death).
    Healthcheck,
}

/// The runtime handle — the `Arc`'d entity whose drop = death. Created ON
/// DEMAND at the first spawn attempt (`Idle`/`Banished` are metadata-only:
/// no handle, no threads). Lives across restarts until a kill completes
/// (`Banished`). The last strong `Arc` dropped fires [`Drop`].
pub struct ProcessHandle {
    /// For logging & watcher wiring.
    pub name: ProcessName,
    /// CLONE of the metadata channel — one shared state broadcast, many
    /// writers, atomic claims.
    pub state: watch::Sender<State>,
    /// Child pid of the CURRENT attempt; `0` = no live attempt. Set
    /// by the spawner right after the exec succeeds; overwritten by the
    /// next attempt. Never cleared on death — readers gate on `Alive`.
    pub pid: AtomicU32,
    /// Epoch millis of the current attempt's spawn instant (the summary's
    /// `uptime_ms`); `0` = none. Same lifecycle as [`ProcessHandle::pid`].
    pub spawned_at_ms: AtomicU64,
    /// Resize (API) + master close at teardown; restart swaps in a fresh
    /// PTY per attempt via `std::mem::replace`. The writer is NEVER taken:
    /// portable-pty's `UnixMasterWriter::drop` injects `\n` + VEOF into
    /// the tty, so the no-input law holds by construction. `None` for an
    /// attempt that failed before the pty was allocated (`SpawnFailed`
    /// corpse — there is nothing to resize). NOT `RefCell` — `!Sync` in a
    /// multithreaded daemon. Never held across `.await`.
    pub master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    /// Drop/actions → watcher (SYNC send on an unbounded channel —
    /// Drop-safe).
    pub kill_tx: mpsc::Sender<WatchEvent>,
    /// Kill/death thread — ONE per handle, for its whole life; parks only
    /// while `Crashed` (awaiting user action).
    pub watcher: JoinHandle<()>,
    /// Strong refs to DIRECT dependencies — the forest's keep-alive: while
    /// any pinned dependent holds these, the dep stays alive even unpinned
    /// (the unpin latch). Mutex because the preset swap rewires a LIVE
    /// handle's edges (a plain `Vec` is unassignable through the shared
    /// `Arc`); brief sync holds only — populated at construction, replaced
    /// only by a swap, drained by `Drop`.
    pub deps: Mutex<Vec<Arc<ProcessHandle>>>,
    /// Serializes action claims — sync section ONLY, never across `.await`.
    pub state_lock: Mutex<()>,
    /// The live attempt's CONTINUOUS evaluator (a probe with a
    /// `frequency` — http/port/uds): its task handle, so a config
    /// apply's rule-7 turnover can ABORT it and start the new rule's
    /// watch without touching the attempt (pid, screen, followers).
    /// `None`: no continuous watch (a latch-only evaluator retires
    /// itself; a stale finished handle aborts as a no-op). Stored by
    /// the spawner at raise; swapped by the turnover.
    pub probe: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// The daemon's tokio runtime handle, captured at materialize
    /// (always on-runtime). The retry cascade's raise needs it: the
    /// watchdog is a std thread, and the raise arms evaluator tasks —
    /// a `tokio::spawn` that panics without a runtime context. The
    /// raise dispatches through this handle (`spawn_blocking`) so the
    /// evaluators land on the runtime. `None` only in hand-built test
    /// fixtures.
    pub rt: Option<tokio::runtime::Handle>,
}

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // The dead-check and the `Dying` claim are ONE atomic step under the
        // watch's internal lock: other writers (the watcher's `SelfExited`)
        // block for the duration and readers see either the old state or
        // `Dying` — nothing slips between check and claim.
        let mut was_dead = false;
        self.state.send_modify(|state| {
            // A corpse, a deps-failed hold, and a retrying-deps command
            // all mean NO live attempt: the teardown skips the signal
            // phase (Cleanup). The retrying-deps window is childless by
            // construction — the retry's raise flips the state to
            // `Rising` before the child exec's — so a Cleanup here can
            // only precede a raise; the watcher's Cleanup arm still
            // escalates defensively should the race close anyway.
            was_dead = matches!(
                *state,
                State::Crashed(_) | State::DepsFailed | State::RetryingDeps
            );
            *state = State::Dying;
        });
        // Prune AFTER teardown: the deps leave only once the claim is made,
        // so cascading drops see `Dying`, not a half-state.
        let deps = std::mem::take(&mut *self.deps.lock());
        let event = if was_dead {
            WatchEvent::Cleanup { deps } // already dead: NO signals
        } else {
            WatchEvent::Kill { deps }
        };
        // SYNC send — Drop-safe. An `Err` would mean the watcher is already
        // gone (it cannot outlive the handle that owns its JoinHandle); a
        // Drop must never panic, so the result is deliberately dropped.
        let _ = self.kill_tx.send(event);
    }
}

#[cfg(test)]
mod tests {
    use portable_pty::PtySize;

    use super::DeathReason;
    use super::LastDeath;
    use super::OutputChunk;
    use super::ProcessHandle;
    use super::ProcessMetadata;
    use super::WatchEvent;
    use crate::entity::instruction::CrashReason;
    use crate::entity::instruction::EnvLayers;
    use crate::entity::instruction::PresetName;
    use crate::entity::instruction::ProcessInstruction;
    use crate::entity::instruction::ProcessName;
    use crate::entity::instruction::State;
    use parking_lot::Mutex;
    use portable_pty::MasterPty;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU32;
    use std::sync::atomic::AtomicU64;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;
    use tokio::sync::watch;

    /// A real PTY master for the `master` field — a cheap, real effect (no
    /// seams); the full PTY dance is integration territory.
    fn test_master() -> Box<dyn MasterPty + Send> {
        portable_pty::native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty in unit test")
            .master
    }

    /// A handle in the given state, plus the two receivers a test asserts
    /// against: the kill channel (Drop's verdict) and the state watch.
    fn test_handle(
        name: &str,
        state: State,
        deps: Vec<Arc<ProcessHandle>>,
    ) -> (
        ProcessHandle,
        mpsc::Receiver<WatchEvent>,
        watch::Receiver<State>,
    ) {
        let (kill_tx, kill_rx) = mpsc::channel();
        let (state_tx, state_rx) = watch::channel(State::Idle);
        state_tx.send_replace(state);
        let handle = ProcessHandle {
            name: ProcessName::new(name),
            state: state_tx,
            pid: AtomicU32::new(0),
            spawned_at_ms: AtomicU64::new(0),
            master: Mutex::new(Some(test_master())),
            kill_tx,
            // A completed thread is a valid JoinHandle; the REAL watcher
            // thread is supervisor machinery (tested there).
            watcher: thread::spawn(|| {}),
            deps: Mutex::new(deps),
            state_lock: Mutex::new(()),
            probe: Mutex::new(None),
            rt: None,
        };
        (handle, kill_rx, state_rx)
    }

    fn sample_instruction(process: &str, preset: &str) -> ProcessInstruction {
        ProcessInstruction {
            process: ProcessName::new(process),
            preset: PresetName::new(preset),
            cmd: "/bin/true".to_string(),
            args: Vec::new(),
            cwd: None,
            config_dir: PathBuf::new(),
            env: EnvLayers {
                process_env_file: None,
                process_env: HashMap::new().into_iter().collect(),
                preset_env_file: None,
                preset_env: HashMap::new().into_iter().collect(),
            },
            watchs: crate::entity::WatchLayers::default(),
            depends_on: Vec::new(),
            stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
            snapshot_file: None,
            pre_spawn: Vec::new(),
            postmortem: Vec::new(),
            check: None,
        }
    }

    /// Default test geometry — 24×80×1000, the daemon defaults.
    fn test_geometry() -> (std::num::NonZeroU16, std::num::NonZeroU16, usize) {
        (
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        )
    }

    fn sample_metadata() -> ProcessMetadata {
        let mut presets = HashMap::new();
        presets.insert(PresetName::new("prod"), sample_instruction("api", "prod"));
        let (rows, cols, scrollback) = test_geometry();
        ProcessMetadata::new(
            presets,
            PresetName::new("prod"),
            PresetName::new("prod"),
            rows,
            cols,
            scrollback,
        )
    }

    #[test]
    fn metadata_starts_idle_unselected_with_open_fanout() {
        let metadata = sample_metadata();

        assert_eq!(*metadata.state.borrow(), State::Idle);
        assert!(metadata.selection.borrow().is_none());
        assert!(metadata.screen.lock().screen().contents().is_empty());
        assert_eq!(
            metadata.attempts.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "no attempts at birth"
        );

        // The fanout channel is open from birth: subscribe before the first
        // spawn ever happens (subscribers may exist pre-spawn).
        let mut rx = metadata.output_tx.subscribe();
        metadata
            .output_tx
            .send(OutputChunk::from(b"haunt".to_vec()))
            .expect("one subscriber, capacity far from full");
        assert_eq!(rx.try_recv().expect("just sent").as_slice(), b"haunt");
    }

    #[test]
    fn selection_watch_carries_the_instruction_through_swaps() {
        let metadata = sample_metadata();
        let first = sample_instruction("api", "prod");
        let second = sample_instruction("api", "debug");

        // Populated strictly before any spawning begins; a node can be
        // state-Idle while already selected.
        metadata.selection.send_replace(Some(first.clone()));
        assert_eq!(metadata.selection.borrow().as_ref(), Some(&first));

        // Preset swap: send_replace, in place.
        metadata.selection.send_replace(Some(second.clone()));
        assert_eq!(metadata.selection.borrow().as_ref(), Some(&second));

        // Intentional death clears it (the watcher does this at `Banished`).
        metadata.selection.send_replace(None);
        assert!(metadata.selection.borrow().is_none());
    }

    #[test]
    fn dropping_a_live_handle_claims_dying_and_sends_kill() {
        let (handle, kill_rx, state_rx) = test_handle("api", State::Alive, Vec::new());
        let name = handle.name.clone();
        drop(handle);

        assert_eq!(*state_rx.borrow(), State::Dying, "the claim is atomic");
        assert_eq!(name.as_str(), "api");
        assert!(
            matches!(kill_rx.recv(), Ok(WatchEvent::Kill { deps }) if deps.is_empty()),
            "a live drop kills"
        );
    }

    #[test]
    fn dropping_a_crashed_handle_sends_cleanup_without_signals() {
        let (handle, kill_rx, state_rx) = test_handle(
            "api",
            State::Crashed(CrashReason::Exited(Some(1))),
            Vec::new(),
        );
        drop(handle);

        assert_eq!(*state_rx.borrow(), State::Dying);
        assert!(
            matches!(kill_rx.recv(), Ok(WatchEvent::Cleanup { deps }) if deps.is_empty()),
            "an already-dead drop skips the signal phase"
        );
    }

    #[test]
    fn deps_leave_with_the_watcher_event_not_before() {
        // A pinned dependent keeps its dep alive via the deps vec (the
        // unpin latch):
        // the dep Arc must travel INSIDE the event, proving the take happens
        // after the claim and the dep is not dropped alongside the parent.
        let (_, dep_kill_rx, dep_state_rx) = test_handle("postgres", State::Alive, Vec::new());
        let dep = Arc::new({
            let (handle, _, _) = test_handle("postgres", State::Alive, Vec::new());
            handle
        });
        drop(dep_kill_rx);
        drop(dep_state_rx);

        let (handle, kill_rx, _) = test_handle("api", State::Alive, vec![dep]);
        drop(handle);

        match kill_rx.recv() {
            Ok(WatchEvent::Kill { deps }) => {
                assert_eq!(deps.len(), 1);
                assert_eq!(deps[0].name.as_str(), "postgres");
                assert_eq!(
                    *deps[0].state.borrow(),
                    State::Alive,
                    "the dep was NOT dropped"
                );
            }
            Ok(_) => panic!("expected Kill, got a Cleanup variant"),
            Err(err) => panic!("kill channel closed before the event: {err}"),
        }
    }

    #[test]
    fn death_banners_speak_the_ending_in_the_shared_vocabulary() {
        // The self-exit's verdict is the SAME words the status tree and
        // the strip speak (`CrashReason::as_text`) — one vocabulary,
        // three surfaces now (banner, wire, summary row).
        assert_eq!(
            DeathReason::Crashed(CrashReason::Exited(Some(7))).body(3),
            "crashed #3 (exited (code 7))"
        );
        assert_eq!(
            DeathReason::Crashed(CrashReason::Exited(None)).body(2),
            "crashed #2 (killed by signal)"
        );
        // The daemon's own verdict: the check never passed within its
        // window — the ending is the daemon's, and it speaks the
        // operator's words.
        assert_eq!(
            DeathReason::Crashed(CrashReason::HealthcheckFailed).body(4),
            "crashed #4 (healthcheck-failed)"
        );
        // The kill-owned ending is one token for the whole unpin
        // family — the last holder's drop and the prune cascade's
        // released deps arrive as the same `Kill` event.
        assert_eq!(DeathReason::Unpin.body(1), "stopped #1 (unpin)");
        // The record composes the same words — the summary row rides
        // the banner's text verbatim.
        let death = LastDeath {
            attempt: 3,
            reason: DeathReason::Unpin,
        };
        assert_eq!(death.as_text(), "stopped #3 (unpin)");
    }

    #[test]
    fn the_death_record_round_trips_the_wire() {
        // The wire fact: the record travels as structured JSON — the
        // clients rebuild the text client-side (the wire law: facts over
        // the wire, words are the client's business). Both reason shapes.
        let crashed = LastDeath {
            attempt: 2,
            reason: DeathReason::Crashed(CrashReason::Exited(Some(1))),
        };
        let stopped = LastDeath {
            attempt: 5,
            reason: DeathReason::Unpin,
        };
        for death in [crashed, stopped] {
            let json = serde_json::to_value(death).expect("the record serializes");
            let back: LastDeath = serde_json::from_value(json).expect("the record parses");
            assert_eq!(back, death, "the round trip preserves the fact");
        }
    }

    /// The split ownership: the resize is the METADATA's — its own
    /// parser takes the new grid and its own voice speaks the boundary
    /// (the dim grammar, `resized to R×C` in the boot line's
    /// rows×cols order), through BOTH mouths at once: the screen (the
    /// dump's source) and the fan-out (the subscribers' feed).
    #[test]
    fn resize_screen_resizes_and_speaks_the_boundary() {
        let metadata = ProcessMetadata::new(
            HashMap::new(),
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            100,
        );
        let mut fanout = metadata.output_tx.subscribe();

        metadata.resize_screen(
            std::num::NonZeroU16::new(30).unwrap(),
            std::num::NonZeroU16::new(100).unwrap(),
        );

        let (rows, cols) = metadata.screen.lock().screen().size();
        assert_eq!(
            (rows.get(), cols.get()),
            (30, 100),
            "the parser took the new grid"
        );
        let screen = metadata.screen.lock().screen().contents_formatted();
        assert!(
            screen.contains("resized to 30×100"),
            "the boundary speaks on the new grid: {screen:?}"
        );
        assert!(
            screen.contains("· default ·"),
            "the unselected edge speaks the DEFAULT-PIN preset — no \
             selection was ever set on this metadata, so the boundary \
             cannot name a last selection: {screen:?}"
        );
        let fed = fanout.try_recv().expect("the fan-out heard the boundary");
        assert!(
            String::from_utf8_lossy(fed.as_slice()).contains("resized to 30×100"),
            "the subscribers' feed carries the same line"
        );
    }

    /// A preset instruction — only the fields the view laws read.
    fn view_instruction(preset: &str, cmd: &str) -> ProcessInstruction {
        ProcessInstruction {
            process: ProcessName::new("svc"),
            preset: PresetName::new(preset),
            cmd: cmd.to_string(),
            args: Vec::new(),
            cwd: None,
            config_dir: PathBuf::new(),
            env: EnvLayers {
                process_env_file: None,
                process_env: Default::default(),
                preset_env_file: None,
                preset_env: Default::default(),
            },
            watchs: crate::entity::WatchLayers::default(),
            depends_on: Vec::new(),
            stop_timeout: Duration::from_secs(5),
            snapshot_file: None,
            pre_spawn: Vec::new(),
            postmortem: Vec::new(),
            check: None,
        }
    }

    fn view_metadata(presets: Vec<(&str, &str)>, pin: &str, dep: &str) -> ProcessMetadata {
        let map = presets
            .into_iter()
            .map(|(preset, cmd)| (PresetName::new(preset), view_instruction(preset, cmd)))
            .collect::<HashMap<_, _>>();
        ProcessMetadata::new(
            map,
            PresetName::new(pin),
            PresetName::new(dep),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        )
    }

    /// THE SYNC LAW (11.2): the view is REPLACED WHOLESALE — the
    /// fresh config's presets are the view's presets (dropped names
    /// LEAVE, added names are INSTALLED), the role defaults store AS
    /// WRITTEN. The 11.1 shape-stable law is retired: the diff owns
    /// removals and additions at the PROCESS level; within a kept
    /// process the view simply speaks the new config's vocabulary.
    #[test]
    fn the_sync_replaces_the_view_wholesale() {
        let meta = view_metadata(
            vec![("default", "old-default"), ("debug", "old-debug")],
            "default",
            "default",
        );

        meta.sync_config(
            &[
                (
                    PresetName::new("default"),
                    view_instruction("default", "new-default"),
                ),
                // added: INSTALLED (11.1 dropped it from the view).
                (PresetName::new("tuned"), view_instruction("tuned", "tuned")),
            ]
            .into_iter()
            .collect(),
            &PresetName::new("debug"),
            &PresetName::new("debug"),
        );

        let names = meta.preset_names();
        assert_eq!(
            names,
            vec![PresetName::new("default"), PresetName::new("tuned")],
            "the view IS the fresh vocabulary: debug left it, tuned joined it"
        );
        assert_eq!(
            meta.preset(&PresetName::new("default")).expect("kept").cmd,
            "new-default",
            "the kept preset's body speaks the new config"
        );
        assert!(
            meta.preset(&PresetName::new("gone")).is_none(),
            "a preset the new config dropped LEAVES the view (no merge-back)"
        );
        let (pin, dep) = meta.default_names();
        assert_eq!(pin.as_str(), "debug", "role defaults store as written");
        assert_eq!(dep.as_str(), "debug");
    }

    /// A dangling role default (naming an added-only preset the sync
    /// dropped) falls back at raise — deterministically, to the
    /// alphabetically first preset — instead of panicking on the old
    /// "normalize guarantees" assumption.
    #[test]
    fn a_dangling_role_default_falls_back_at_raise() {
        let meta = view_metadata(
            vec![("zeta", "zeta"), ("alpha", "alpha")],
            "tuned", // added-only: not in the view.
            "tuned",
        );

        let raised = meta.default_pin();
        assert_eq!(
            raised.preset.as_str(),
            "alpha",
            "the fallback is the alphabetically first preset"
        );
        assert_eq!(meta.default_dep().cmd, "alpha");
    }

    /// THE TEMPO's raise half: `fresh_instruction` re-derives the
    /// birth preset's CURRENT view body — the birth capture itself
    /// is never re-raised. And the sync never touches the selection:
    /// the birth law holds mechanically.
    #[test]
    fn fresh_instruction_speaks_the_view_and_the_selection_stays_birth() {
        let meta = view_metadata(vec![("default", "old-body")], "default", "default");
        let birth = view_instruction("default", "old-body");
        meta.selection.send_replace(Some(birth.clone()));

        meta.sync_config(
            &[(
                PresetName::new("default"),
                view_instruction("default", "new-body"),
            )]
            .into_iter()
            .collect(),
            &PresetName::new("default"),
            &PresetName::new("default"),
        );

        let fresh = meta.fresh_instruction(&birth);
        assert_eq!(fresh.cmd, "new-body", "the raise speaks the synced view");
        assert_eq!(
            meta.selection.borrow().as_ref().expect("birth").cmd,
            "old-body",
            "the selection is the birth capture — untouched by the sync"
        );
    }
}
