//! The runtime structures (docs/architecture.md): the catalog entry that
//! survives handle drops ([`ProcessMetadata`]) and the on-demand entity
//! whose drop IS death ([`ProcessHandle`]). The state & selection
//! `tokio::sync::watch` channels live here; [`WatchEvent`] names what
//! travels the command channel — the watchdog task that *consumes* it is
//! `supervisor/watcher/`. Structures only — the registry
//! (`Grimoire`/`PinnedRoot`) is the supervisor's.

mod deferred;
mod output;
mod watch;

pub use deferred::DeferredClaim;
pub use deferred::DeferredGate;
pub use deferred::DeferredPermit;
pub use deferred::DeferredWait;
pub use output::AttemptPump;
pub use output::OutputChunk;
pub use watch::ProcessHandle;
pub use watch::WatchEvent;

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Weak;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU32;

use parking_lot::Mutex;
use parking_lot::RwLock;
use serde::Deserialize;
use serde::Serialize;
use tokio::sync::broadcast;

use crate::wire::ScreenGeometry;

use crate::entity::instruction::CrashReason;
use crate::entity::instruction::DegradedReason;
use crate::entity::instruction::Health;
use crate::entity::instruction::PresetName;
use crate::entity::instruction::ProcessInstruction;
use crate::entity::instruction::ProcessName;
use crate::entity::instruction::State;

#[cfg(test)]
mod tests;

/// tokio broadcast capacity of one process's output fanout: a slow
/// subscriber hits `RecvError::Lagged` on either output route; the ring
/// pushes what it still holds through the quiet window (the body ends
/// only at 500 ms of quiet — the client's recovery, a fresh
/// subscription, lands with the pump idle), and daemon memory stays
/// bounded.
const OUTPUT_CAPACITY: usize = 1024;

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
    Done,
    Abort,
    /// The watcher's death poll reaped a self-exit.
    Crashed(CrashReason),
    /// The kill ladder owned the ending (unpin drop / pruned dep).
    Unpin,
    /// The walk ended an attempt but its dependency gate refused.
    #[serde(rename = "deps-failed")]
    DepsFailed,
}

impl DeathReason {
    /// The banner body — `crashed #N (exited (code 7))` /
    /// `stopped #N (unpin)`. Pure, so the vocabulary stays unit-tested
    /// beside [`CrashReason::as_text`]'s.
    pub fn body(&self, attempt: u32) -> String {
        match self {
            Self::Crashed(reason) => format!("crashed #{attempt} ({})", reason.as_text()),
            Self::Unpin => format!("stopped #{attempt} (unpin)"),
            Self::Done => format!("done #{attempt}"),
            Self::Abort => format!("stopped #{attempt} (abort)"),
            Self::DepsFailed => format!("stopped #{attempt} (deps-failed)"),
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
            Self::Done => "done".into(),
            Self::Abort => "abort".into(),
            Self::DepsFailed => String::from("deps-failed"),
        }
    }
}

/// The daemon's record of the last ending it WITNESSED: the
/// summary row's `last death` fact. Written exactly where
/// `write_death_banner` speaks (the two are one law — the row can
/// never disagree with the pane's banner). A restart that reaches
/// its raise records nothing; a gate refusal after retirement records
/// the ending. Persists across later attempts: a
/// revived process stays honest about what killed it before.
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
/// re-derives from. A config-apply swaps bodies here IN
/// PLACE, under the metadata's lock; the selection (the birth
/// instruction) is deliberately NOT part of this view.
pub struct ConfigView {
    /// The preset catalog — same shape as [`Config`] declared it, one
    /// entry per configured preset (TUI dropdown, preset swap). For an
    /// implicit-default process this holds the one synthesized
    /// shorthand preset.
    pub presets: HashMap<PresetName, ProcessInstruction>,
    /// Post-resolution: explicit or first-in-list.
    pub default_pin_preset: PresetName,
    /// Preset used when the process is raised as a dependency.
    pub default_dep_preset: PresetName,
    /// Whether this process IS an implicit-default process (the
    /// launcher shorthand — no presets declared). The read surface's
    /// explicitness fact: an implicit-default process serves an EMPTY
    /// preset catalog (its facts speak at top level; the synthesized
    /// `default` is not a choice).
    pub implicit_default: bool,
    /// Direct dependencies of this process that participate in a cycle
    /// in the catalog's UNION dependency graph (top-level shorthand +
    /// every preset's `depends_on`), sorted by name. Computed at
    /// config sync / boot and served verbatim on [`ProcessSummary::cyclic`].
    pub cyclic: Vec<ProcessName>,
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

/// How a dependent holds one dependency handle: a strong `Direct`
/// keep-alive (the forest's tree edges and every non-cyclic DAG edge)
/// or a weak `Cyclic` closing edge (breaks the strong reference cycle
/// so unpinning the last pin collapses the whole component cleanly).
pub enum DependencyEdgeKind {
    Direct(Arc<ProcessHandle>),
    Cyclic(Weak<ProcessHandle>),
}

impl std::fmt::Debug for DependencyEdgeKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Direct(handle) => f.debug_tuple("Direct").field(&handle.name).finish(),
            Self::Cyclic(weak) => match weak.upgrade() {
                Some(handle) => f.debug_tuple("Cyclic").field(&handle.name).finish(),
                None => f.write_str("Cyclic(<dropped>)"),
            },
        }
    }
}

/// One wired dependency entry in [`ProcessMetadata::deps`]: the handle
/// link plus whether the catalog's union-graph cyclic mark flags this
/// edge as in-cycle. `is_cyclic` rides the mark so `solely_held`, the
/// restore pass, and the prune cascade match without re-deriving.
#[derive(Debug)]
pub struct DependencyEdge {
    pub kind: DependencyEdgeKind,
    pub is_cyclic: bool,
}

impl DependencyEdge {
    /// A strong keep-alive edge (`Direct`), carrying its union-graph
    /// cyclic mark.
    pub fn direct(handle: Arc<ProcessHandle>, is_cyclic: bool) -> Self {
        Self {
            kind: DependencyEdgeKind::Direct(handle),
            is_cyclic,
        }
    }

    /// A weak cycle-closing edge (`Cyclic(Weak)` — always cyclic-marked).
    pub fn cyclic(handle: &Arc<ProcessHandle>) -> Self {
        Self {
            kind: DependencyEdgeKind::Cyclic(Arc::downgrade(handle)),
            is_cyclic: true,
        }
    }

    /// Whether this edge holds a strong ref (`Direct`).
    pub fn is_direct(&self) -> bool {
        matches!(self.kind, DependencyEdgeKind::Direct(_))
    }

    /// The strong handle ref if `Direct`; `None` for a weak `Cyclic` edge.
    pub fn direct_handle(&self) -> Option<&Arc<ProcessHandle>> {
        match &self.kind {
            DependencyEdgeKind::Direct(handle) => Some(handle),
            DependencyEdgeKind::Cyclic(_) => None,
        }
    }

    /// The live handle if available: clones `Direct`, upgrades `Cyclic`
    /// (`None` when the weak target has already dropped — dead-dep skip).
    pub fn handle(&self) -> Option<Arc<ProcessHandle>> {
        match &self.kind {
            DependencyEdgeKind::Direct(handle) => Some(Arc::clone(handle)),
            DependencyEdgeKind::Cyclic(weak) => weak.upgrade(),
        }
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
    /// The birth instruction, except for live dependency policy:
    /// apply syncs `deferred` and rewires `depends_on`. Kill grace and
    /// postmortem hooks stay with the attempt until it retires.
    pub selection: watch::Sender<Option<ProcessInstruction>>,
    /// The sync-only half of the catalog: the preset
    /// bodies and role defaults a raise re-derives from, behind one
    /// lock. A config apply swaps bodies IN PLACE here — same
    /// metadata and screens, fresh preset vocabulary.
    pub config_view: RwLock<ConfigView>,
    /// Shared by all screens in this daemon, including idle ones.
    pub(crate) banner_zone: Arc<RwLock<jiff::tz::TimeZone>>,
    /// The authoritative terminal — THE SCREEN MODULE'S
    /// (`crate::screen`): a libghostty-vt terminal owned by one thread
    /// a process, reached through a bounded request channel; the pump's
    /// feed is its writer's voice, and the module's dump seeds the SSE
    /// and stream snapshots. Geometry and the scrollback capacity come
    /// from the layered `[server]` settings (allocated eagerly at config
    /// load, so subscriptions work from t=0).
    pub screen: crate::screen::Screen,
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
    /// The config view's generation: `sync_config` bumps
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
    /// The birth capture of the `before_init` array — the config-apply
    /// gate's baseline. Written at EVERY raise inside the spawner (the
    /// birth law: every raise is a new birth, so the capture always
    /// names the array the CURRENT attempt was born under), never by a
    /// config sync — a live attempt's feet never feel it move. The
    /// gate reads the PREVIOUS birth's array before the write: an
    /// apply/preset-swap raise speaks `before_init` only when its
    /// incoming body differs from what the last birth spoke. Plain
    /// mutex: one writer (the spawner), brief sync holds.
    pub birth_before_init: Mutex<Vec<crate::entity::LifecycleHook>>,
    /// Wired dependencies — the forest's keep-alive (`Direct(Arc)`)
    /// alongside any weak cycle-closing edges (`Cyclic(Weak)`), held by
    /// the catalog entry rather than the handle: the kill is a state
    /// mark (`dying`) the process's own watchdog consumes, and a
    /// handle's Drop must not race it with the prune cascade — the
    /// watchdog takes the deps when it lands the death, so the cascade
    /// fires strictly after the teardown. Mutex because preset swaps,
    /// rewires, and the ownership restore pass update edges on a live
    /// node; brief sync holds only — populated at acquisition, migrated
    /// by the restore pass, drained by the watchdog at banishment. THE
    /// KEEP-ALIVE LAW: a handle lives exactly as long as somebody holds
    /// it strongly — a pin, or a dependent's `Direct` entry here.
    pub deps: Mutex<Vec<DependencyEdge>>,
    /// Whether this metadata instance's `state` and `selection` watch
    /// relay tasks have been spawned onto the lifecycle hub (once per
    /// catalog entry — armed at boot by `relay_state_changes` or on
    /// hot-add by `apply_diff`; a released-then-re-added name gets a
    /// fresh `ProcessMetadata` and fresh relays).
    pub relayed: AtomicBool,
    /// Per-incarnation startup barrier for a `deferred: true` process:
    /// holds its spawn until every dependee raising it resolves. Swapped
    /// to a fresh `Arc<DeferredGate>` (and the old one closed) right
    /// before `banish()` writes `State::Banished`.
    pub deferred_gate: Mutex<Arc<DeferredGate>>,
    /// THE DEPENDEE'S LEDGER — the [`DeferredPermit`]s this process
    /// holds for the deferred deps it raises behind (claimed at `pin`
    /// time or at the drives' Step 0 acquisition), released by its own
    /// watchdog the moment it settles — `Alive`, `Degraded`, `Crashed`,
    /// or `DepsFailed`, regardless of outcome — or strictly after its
    /// banish (a mid-raise unpin must not release a permit while the
    /// teardown still owns the node).
    pub deferred_permits: Mutex<Vec<DeferredClaim>>,
}

/// THE LANDING RULE, shared by every `rising → alive` write: the flip
/// is claim-guarded as always — and the walk's ONE RE-CONSULT of the
/// dep set rides the same stroke. The gate opened on a healthy
/// closure, but the exec and the latch run behind the deps' backs: a
/// direct dep that died mid-raise must mark the FRESH body
/// (`Degraded(Dependency)`) instead of seeding a stuck `alive` over a
/// dead closure. The landing consults the CURRENT wiring (`deps`) —
/// the trigger set is exactly the dep-watchdog's (`Crashed(_)` |
/// `DepsFailed`); a dep's mere degradation is not a death and lands
/// nothing (the structural one-hop law); a dead weak edge skips.
/// Returns whether the write landed (the caller's speak/no-speak
/// discipline).
pub fn land_alive(meta: &ProcessMetadata) -> bool {
    let lost = meta.deps.lock().iter().any(|edge| {
        edge.handle().is_some_and(|handle| {
            matches!(
                *handle.state.borrow(),
                State::Crashed(_) | State::DepsFailed
            )
        })
    });
    let landing = if lost {
        State::Degraded(DegradedReason::Dependency)
    } else {
        State::Alive
    };
    meta.state.send_if_modified(|state| {
        if matches!(state, State::Rising) {
            *state = landing;
            true
        } else {
            false
        }
    })
}

impl ProcessMetadata {
    /// Birth state invariants: `idle` (nothing runs until a verb says
    /// so — the handle is constructed by the `pin` verb or the
    /// cascading deps gate, and THAT construction's `summoning` claim
    /// kick-starts the process's watchdog), unselected, fresh empty
    /// screen (its owning thread rises here, named for the process),
    /// fanout channel open from the start (subscribers may exist
    /// before the first spawn), zero restarts, no deps wired. The
    /// scrollback budget is in bytes (127.2).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        name: &ProcessName,
        presets: HashMap<PresetName, ProcessInstruction>,
        default_pin_preset: PresetName,
        default_dep_preset: PresetName,
        implicit_default: bool,
        rows: std::num::NonZeroU16,
        cols: std::num::NonZeroU16,
        scrollback_capacity: u64,
    ) -> Self {
        let output_tx = broadcast::channel(OUTPUT_CAPACITY).0;
        Self {
            state: watch::channel(State::Idle).0,
            selection: watch::channel(None).0,
            banner_zone: Arc::new(RwLock::new(jiff::tz::TimeZone::UTC)),
            config_view: RwLock::new(ConfigView {
                presets,
                default_pin_preset,
                default_dep_preset,
                implicit_default,
                cyclic: Vec::new(),
            }),
            screen: crate::screen::Screen::spawn(
                name,
                rows.get(),
                cols.get(),
                scrollback_capacity,
                output_tx.clone(),
            ),
            geometry: watch::channel(ScreenGeometry {
                rows: rows.get(),
                cols: cols.get(),
                scrollback_capacity,
            })
            .0,
            output_tx,
            watch_generation: tokio::sync::watch::channel(0).0,
            attempts: AtomicU32::new(0),
            last_death: Mutex::new(None),
            health: watch::channel(Health::None).0,
            birth_before_init: Mutex::new(Vec::new()),
            deps: Mutex::new(Vec::new()),
            relayed: AtomicBool::new(false),
            deferred_gate: Mutex::new(Arc::new(DeferredGate::new())),
            deferred_permits: Mutex::new(Vec::new()),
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

    /// The view's EXPLICIT presets as summaries — name + edges per
    /// preset, sorted (the snapshot's preset rows). An implicit-default
    /// process serves an empty vec: the synthesized shorthand preset is
    /// not a choice, its facts speak at top level.
    pub fn preset_summaries(&self) -> Vec<crate::wire::PresetSummary> {
        let view = self.config_view.read();
        if view.implicit_default {
            return Vec::new();
        }
        let mut summaries: Vec<crate::wire::PresetSummary> = view
            .presets
            .iter()
            .map(|(name, instruction)| crate::wire::PresetSummary {
                name: name.clone(),
                depends_on: instruction.depends_on.clone(),
                deferred: instruction.deferred,
            })
            .collect();
        summaries.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
        summaries
    }

    /// Called under the selection write lock. A walk may have captured
    /// its body before apply; whichever publishes last reads the live
    /// policy. Removed presets await re-derivation by role.
    pub(crate) fn refresh_deferred(&self, body: &mut ProcessInstruction) -> bool {
        if let Some(current) = self.config_view.read().presets.get(&body.preset)
            && body.deferred != current.deferred
        {
            body.deferred = current.deferred;
            return true;
        }
        false
    }

    /// Publish a walk's selection without changing its own captured body.
    pub(crate) fn announce_selection(&self, body: &ProcessInstruction) -> bool {
        self.selection.send_if_modified(|slot| {
            let mut next = body.clone();
            self.refresh_deferred(&mut next);
            if slot.as_ref() == Some(&next) {
                return false;
            }
            *slot = Some(next);
            true
        })
    }

    /// Whether this process is currently configured as a deferred
    /// dependency: reads the active selection's `deferred` flag, falling
    /// back to `default_dep().deferred` while unselected (`false` on a
    /// bare empty-catalog test fixture).
    pub fn is_deferred(&self) -> bool {
        if let Some(instruction) = self.selection.borrow().as_ref() {
            return instruction.deferred;
        }
        let view = self.config_view.read();
        if view.presets.is_empty() {
            return false;
        }
        view.role_instruction(&view.default_dep_preset).deferred
    }

    /// Direct dependencies for the active selection, falling back to
    /// `default_dep().depends_on` while unselected (empty on a bare
    /// empty-catalog test fixture).
    pub(crate) fn active_or_dep_depends_on(&self) -> Vec<ProcessName> {
        if let Some(instruction) = self.selection.borrow().as_ref() {
            return instruction.depends_on.clone();
        }
        let view = self.config_view.read();
        if view.presets.is_empty() {
            return Vec::new();
        }
        view.role_instruction(&view.default_dep_preset).depends_on
    }

    /// Snapshot the active incarnation's [`DeferredGate`].
    pub fn deferred_gate(&self) -> Arc<DeferredGate> {
        Arc::clone(&self.deferred_gate.lock())
    }

    /// Swap the [`DeferredGate`] to a fresh incarnation and return the
    /// retiring gate so the caller can close/notify it right before
    /// writing `State::Banished`.
    pub fn reset_deferred_gate(&self) -> Arc<DeferredGate> {
        let mut slot = self.deferred_gate.lock();
        std::mem::replace(&mut *slot, Arc::new(DeferredGate::new()))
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
    /// preset (a role re-derivation — the new config dropped the name), the
    /// ROOT-role default answers (the default-pin preset, else its
    /// deterministic fallback): a user-driven revive/restart is a root
    /// action. The GRIMOIRE refines this with pin awareness (the
    /// re-derivation's by-role choice: pinned → pin default, unpinned → dep default) —
    /// the metadata alone cannot see the pin set.
    pub fn fresh_instruction(&self, birth: &ProcessInstruction) -> ProcessInstruction {
        self.preset(&birth.preset)
            .unwrap_or_else(|| self.default_pin())
    }

    /// The direct deps of this process that participate in a cycle in
    /// the catalog's union dependency graph (sorted, served verbatim on
    /// [`crate::wire::ProcessSummary::cyclic`]).
    pub fn cyclic(&self) -> Vec<ProcessName> {
        self.config_view.read().cyclic.clone()
    }

    /// Whether `dep` is flagged as a cyclic dependency of this process
    /// in the catalog's union dependency graph.
    pub fn is_cyclic_dep(&self, dep: &ProcessName) -> bool {
        self.config_view.read().cyclic.contains(dep)
    }

    /// Install the catalog's union-graph cyclic marks for this process
    /// (called at boot and when an added process enters the catalog).
    pub fn set_cyclic(&self, cyclic: Vec<ProcessName>) {
        self.config_view.write().cyclic = cyclic;
    }

    /// THE SYNC: a config apply's body swap for one kept
    /// process. The view's presets are REPLACED WHOLESALE by the fresh
    /// config's — presets the new config dropped LEAVE the view, presets
    /// it adds are INSTALLED — and the role defaults store AS WRITTEN
    /// (a dangling one falls back at raise). The diff owns
    /// removals (RELEASED) and additions (INSTALLED) at the PROCESS
    /// level; within a kept process, the view is simply the new config's
    /// vocabulary. Sync the selected preset's gate policy before replying.
    pub fn sync_config(
        &self,
        fresh_presets: &BTreeMap<PresetName, ProcessInstruction>,
        default_pin_preset: &PresetName,
        default_dep_preset: &PresetName,
        implicit_default: bool,
        cyclic: Vec<ProcessName>,
    ) {
        let mut view = self.config_view.write();
        view.presets = fresh_presets
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        view.default_pin_preset = default_pin_preset.clone();
        view.default_dep_preset = default_dep_preset.clone();
        view.implicit_default = implicit_default;
        view.cyclic = cyclic.clone();
        drop(view);
        // Selection writers take the view second, never the reverse.
        self.selection.send_if_modified(|slot| {
            slot.as_mut()
                .is_some_and(|body| self.refresh_deferred(body))
        });
        // Refresh the union-graph cyclic mark on any already-wired edges
        // so an existing live edge that enters or leaves a cycle across a
        // hot-reload never keeps a stale `is_cyclic` bit under restore.
        {
            let mut deps = self.deps.lock();
            for edge in deps.iter_mut() {
                if let Some(target) = edge.handle() {
                    edge.is_cyclic = cyclic.contains(&target.name);
                }
            }
        }
        // THE WATCHER'S TICK: the view's bodies changed —
        // the resolved env_file paths may have moved with them (an env
        // map is an expansion input). The bump rides its own method
        // (122): the config watcher's server-file hot-reload stroke
        // lands through the same door.
        self.bump_watch_generation();
    }

    /// THE WATCHER'S TICK, one method (122): every re-target lands
    /// through here — the apply's `sync_config` stroke and the config
    /// watcher's server-file hot-reload stroke alike. The bump is
    /// unconditional: the per-process watcher re-derives its watch set
    /// on every stroke, and a set that did not move costs one
    /// resolution.
    pub fn bump_watch_generation(&self) {
        self.watch_generation.send_modify(|generation| {
            *generation = generation.wrapping_add(1);
        });
    }

    /// The banner voice (the screen is THIS metadata's, and so
    /// is the speech onto it): the dim
    /// boundary line at the edges of an attempt, spoken through the
    /// screen and the fanout in one message to the screen's owning
    /// thread (`crate::screen`). `attach` and the TUI see it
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
        self.screen.banner(line.clone());
        line
    }

    /// One banner line's raw bytes — the dim boundary with the
    /// timestamp and the bracketed preset in the middle
    /// (`[development]` — the operator's own line), exactly what
    /// [`Self::write_banner`] processes into the screen and fans out.
    fn banner_line(&self, body: &str) -> String {
        // Cloned out of the watch guard — the guard's borrow ends with
        // this statement, and a preset name is a one-string newtype.
        let preset = match self.selection.borrow().as_ref() {
            Some(instruction) => instruction.preset.clone(),
            None => self.default_pin_name(),
        };
        self.banner_line_for(&preset, body)
    }

    pub(crate) fn banner_line_for(&self, preset: &PresetName, body: &str) -> String {
        let zone = self.banner_zone.read().clone();
        format!(
            "\x1b[2m─── {} · [{preset}] · {body} ───\x1b[0m\r\n",
            crate::util::time::banner_stamp(jiff::Timestamp::now(), zone),
        )
    }

    /// The hook walk's voice on the glass: a hook's own bytes land on
    /// the screen and the fanout RAW, between the daemon's stamped
    /// separators — the hook speaks in its own voice, the daemon only
    /// signs the edges. TWO CALLERS: the walk's settles (a consumed
    /// voice's stderr echo, a failed consumed-voice hook's channels)
    /// hand over whole captures; the screen voice's DRAINS call it
    /// per line, straight from their threads, AS THE LINES ARRIVE —
    /// the screen's owning thread takes the drains in queue order, and
    /// the streamed speech rides `output_tx` per line so the SSE
    /// subscribers and the dashboard pane see it during the hook.
    /// The hook's pipes are PLAIN pipes — no tty
    /// driver — so hook line feeds stay bare, and a bare LF on a
    /// terminal moves down KEEPING THE COLUMN: the next separator would
    /// start mid-row and wrap mangled. This voice does the tty
    /// driver's ONLCR work itself: every bare `\n` becomes `\r\n`,
    /// every line commits to column 0, and a trailing line ending is
    /// ensured so a final partial line still lands (the drain's EOF
    /// flush relies on exactly that). Same feed path as
    /// [`Self::write_banner`]: screen + fanout in one message,
    /// zero protocol change.
    pub fn write_output(&self, bytes: &[u8]) {
        let mut echo = Vec::with_capacity(bytes.len() + 2);
        Self::append_hook_output(&mut echo, bytes);
        self.screen.hook_output(echo);
    }

    /// Publish both completed channels and their separators as one screen
    /// operation. The terminal owner parses it without servicing a draw
    /// or another feed, and the client receives it as one output chunk.
    pub(crate) fn write_hook_dump(
        &self,
        preset: &PresetName,
        start: String,
        stdout: &[u8],
        stderr: &[u8],
        end: &str,
    ) {
        let mut dump = start.into_bytes();
        for channel in [stdout, stderr] {
            if !channel.is_empty() {
                Self::append_hook_output(&mut dump, channel);
            }
        }
        dump.extend_from_slice(self.banner_line_for(preset, end).as_bytes());
        self.screen.hook_output(dump);
    }

    fn append_hook_output(echo: &mut Vec<u8>, bytes: &[u8]) {
        let start = echo.len();
        let mut after_cr = false;
        for &b in bytes {
            if b == b'\n' && !after_cr {
                echo.push(b'\r');
            }
            echo.push(b);
            after_cr = b == b'\r';
        }
        if !echo[start..].ends_with(b"\r\n") {
            echo.extend_from_slice(b"\r\n");
        }
    }

    /// The seat's geometry moving: THIS screen resizes and speaks
    /// the boundary. The resize lands first (the engine re-wraps the
    /// old grid's history — its own law), then the separator writes on
    /// the NEW grid —
    /// the first line of the new epoch, `resized to R×C` in the boot
    /// line's own rows×cols order. Every edge the operator sees gets
    /// the same dim grammar: spawn, death, resize — and (via the
    /// continuous watch, the one mid-attempt voice)
    /// `degraded`/`recovered`.
    ///
    /// THE FLOOD'S END: a held resize seat (a terminal-edge drag)
    /// used to append one banner per CHANGED geometry — consecutive
    /// banners stacking, each differing only by timestamp and
    /// numbers. Now the tail speaks first: the screen's last
    /// non-blank row is walked bottom-up
    /// (`crate::screen::tail::tail_row`) and tested against the FULL
    /// daemon-signed grammar
    /// (`crate::screen::tail::is_resize_banner_tail`) — a match,
    /// and the fresh banner OVERWRITES that row in place (absolute
    /// CUP + erase-line + the line, fed exactly as an append would
    /// be, so attach and the TUI see identical bytes; the absolute
    /// position assumes no cursor state — it lands on the banner row
    /// whether or not the line's trailing newline scrolled the
    /// screen); no match, and today's append. The live screen never
    /// shows more than one consecutive resize banner; banners already
    /// rolled into scrollback stay (history honest); real child
    /// output between resizes fails the grammar and both banners
    /// stay.
    ///
    /// THE ONE-HOLD LAW, ONE MESSAGE: the geometry move, the tail
    /// test, the overwrite decision, the write, and the fanout are ONE
    /// message to the screen's owning thread —
    /// [`Self::write_banner`], [`Self::write_output`] and the pump's
    /// feed are messages on the same queue, so a child write lands
    /// before or after the boundary line — never inside the decision.
    /// (A check-then-overwrite split across two holds could read a
    /// stale tail and erase a child's line: silent output loss, worse
    /// than the flood ever was.)
    ///
    /// THE DOCUMENTED EDGE: a pane narrower than the banner (~50
    /// cols) wraps it, and the tail row is the wrap tail — it
    /// honestly fails the grammar and the banner appends. The
    /// flood's narrow-pane remnant is accepted: a wrap-aware
    /// reconstruction is a bigger machine than the ask. Returns
    /// whether the geometry moved — `false` is the silent unchanged
    /// write.
    pub fn resize_screen(&self, rows: std::num::NonZeroU16, cols: std::num::NonZeroU16) -> bool {
        let line = self.banner_line(&format!("resized to {}×{}", rows, cols));
        self.screen.resize(rows.get(), cols.get(), line)
    }

    /// A snapshot file's bytes into the screen — no fan-out: the
    /// restore is the daemon's own replay at boot, before any
    /// subscriber is born. (The tests seed a screen through the same
    /// voice.)
    pub(crate) fn restore_screen(&self, bytes: &[u8]) {
        self.screen.restore(bytes.to_vec());
    }

    /// THE DUMP — the screen module's byte law (`crate::screen`): the
    /// whole screen with `history` (scrollback + viewport in one
    /// replay-safe stream), the viewport alone without. A sync query —
    /// the async handlers call it through `spawn_blocking`.
    pub(crate) fn screen_dump(&self, history: bool) -> String {
        self.screen.dump(history)
    }

    /// The tests' `contents()`: the visible screen's text.
    #[cfg(test)]
    pub(crate) fn screen_text(&self) -> String {
        self.screen.text()
    }

    /// The tests' `rows(0, cols)`: the visible screen's rows.
    #[cfg(test)]
    pub(crate) fn screen_rows(&self) -> Vec<String> {
        self.screen.text_rows()
    }

    /// The tests' `size()`: (rows, cols).
    #[cfg(test)]
    pub(crate) fn screen_size(&self) -> (u16, u16) {
        self.screen.size()
    }

    /// The tests' `cursor_position()`: (row, col) in the viewport.
    #[cfg(test)]
    pub(crate) fn screen_cursor(&self) -> (u16, u16) {
        self.screen.cursor()
    }
}
