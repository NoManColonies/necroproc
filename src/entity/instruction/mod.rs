//! The post-parse spawn instruction and lifecycle states — the
//! mapping targets config normalization produces and the runtime
//! structures wrap (`ProcessMetadata` + `ProcessHandle`). Structures
//! only: no registry, no logic beyond the newtypes.

mod body;
mod check;

pub use body::EnvLayers;
pub use body::HookFailureMode;
pub use body::HookScript;
pub use body::LifecycleHook;
pub use body::ProcessInstruction;
pub use body::SecretRef;
pub use body::StdoutPipe;
pub use body::WatchLayers;
pub use check::Check;
pub use check::DEFAULT_CHECK_TIMEOUT;

use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use serde::Serialize;

#[cfg(test)]
mod tests;

/// The grace window between PTY Ctrl-C and SIGKILL when a preset leaves
/// `stop_timeout` unset. 5s matches the config example
/// example's explicit value. Tune here, one place.
pub const DEFAULT_STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// A process's unique identity, as declared in `necroproc.yaml`. serde
/// serializes the newtype transparently as its inner string (wire).
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct ProcessName(String);

/// A preset's name within one process.
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct PresetName(String);

/// A category's name in a config file's registry — the grouping
/// vocabulary (bulk actions select by it). Per-file declared, merged
/// in walk order; a label, not an identity.
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct CategoryName(String);

impl ProcessName {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl PresetName {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl CategoryName {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProcessName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for PresetName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for CategoryName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Lifecycle states: `Idle, Summoning, Rising, Alive, Degraded,
/// Crashed(reason), DepsFailed, RetryingDeps, Restarting,
/// SwappingPreset(preset), Banished, Dying`. (`Perished` dropped;
/// `Restless` deferred with auto-restart.) The state
/// `watch` that stores it arrives with the runtime structures.
/// serde: unit variants serialize as snake_case strings
/// (`"alive"`); `Crashed` as `{"crashed": <reason>}` — the wire `State`
/// IS this enum, not a mirror (the wire sits just above entity).
/// NOT `Copy`: `SwappingPreset` carries a `PresetName` — receivers
/// match by ref (`borrow_and_update` discipline).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// A task exited successfully.
    Done,
    /// Registered, configured, not yet spawned — metadata-only graph slot.
    Idle,
    /// Spawn attempt gated on deps being `Alive`, about to execute.
    Summoning,
    /// Spawn attempt executing (in-place restart passes back through here).
    Rising,
    /// Running.
    Alive,
    /// Running but unwell — NOT a death: the child keeps running
    /// (same pid, the pump keeps feeding, `attempts` unchanged), no
    /// banner speaks, no cascade fires. The cause names WHY:
    /// `Check` is the continuous probe's failing verdict, recovered
    /// by the next passing probe; `Dependency` is a direct dep's
    /// death, recovered by the dep-watchdog when every direct dep
    /// reads alive again. Behaves EXACTLY like `Alive` for every
    /// action.
    Degraded(DegradedReason),
    /// Unexpected death — needs user action.
    Crashed(CrashReason),
    /// The healthy-deps gate refused: the node holds its closure's
    /// deps and its (possibly swapped) preset. Covers a refused birth
    /// (the closure never came up) AND a killed life (a swap or apply
    /// whose walk ended the live attempt under the birth grace and
    /// then found the fresh closure refusing). A retained, retryable
    /// shape — the restart verb's retry cascade (flip to
    /// `RetryingDeps`) is the way out; the deps stay held until unpin,
    /// exactly like a corpse. serde renames to the hyphenated wire
    /// word.
    #[serde(rename = "deps-failed")]
    DepsFailed,
    /// The retry cascade's command state (a `*-ing` state): entered
    /// by the restart verb (or the batch rite, or a dependent's
    /// cascade flip), consumed by the process's own watchdog — flip
    /// unsatisfied deps, await the gate, raise. Transient: it lands
    /// `Alive`, `Crashed`, or back to `DepsFailed`. serde renames to
    /// the hyphenated wire word.
    #[serde(rename = "retrying-deps")]
    RetryingDeps,
    /// The one restart walk's command state: entered by the restart
    /// verb (or the batch sweep, or the file watcher's restart
    /// classification — every commanded voice), consumed by the
    /// process's own watchdog — capture the prior, secure the fresh
    /// body's deps, kill-if-live under the birth grace, gate, raise.
    /// Every outcome lands per the refusal table (`deps-failed`,
    /// `crashed(restart-failed)`, `crashed(spawn-failed)` — nothing
    /// reverts, dead is dead). serde renames to the hyphenated wire
    /// word.
    #[serde(rename = "restarting")]
    Restarting,
    /// The preset-swap walk's command state — the SAME walk body as
    /// `restarting`, the mark carrying the target preset (the swap
    /// voice's announce rides the mark plus the walk's entry rewrite).
    /// Entered by the pin verb's preset change. serde renames to the
    /// hyphenated wire word.
    #[serde(rename = "swapping-preset")]
    SwappingPreset(PresetName),
    /// Intentional death (unpin / stop / prune); pin may re-summon later.
    Banished,
    /// Kill enqueued; transient.
    Dying,
}

impl State {
    /// Whether the state is one of the six in-flight (`*-ing`) states —
    /// a walk or transit in motion (summoning, rising, retrying-deps,
    /// restarting, swapping-preset, dying). The presentation layers
    /// speak one vocabulary over the family: the glyph table throbs
    /// its two frames for exactly these, every other state speaking a
    /// fixed face.
    pub fn is_in_flight(&self) -> bool {
        matches!(
            self,
            State::Summoning
                | State::Rising
                | State::RetryingDeps
                | State::Restarting
                | State::SwappingPreset(_)
                | State::Dying
        )
    }
}

/// Why a process is `Degraded` — degraded is a LIVE mark, and the
/// cause names the watcher that owns its recovery: `Check` recovers
/// through the probe (the next passing probe), `Dependency` through
/// the dep-watchdog (every direct dep alive again). serde mirrors
/// `State`'s conventions: `{"degraded": "check" | "dependency"}` on
/// the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DegradedReason {
    /// The continuous check's probe just failed. The probe keeps
    /// running on this cause; the next passing probe returns the
    /// attempt to `Alive`.
    Check,
    /// A direct dependency died (the dep-watchdog's landing —
    /// transitive dependents stay `Alive`: each node watches one hop
    /// only, and a degradation is not a death). Recovered when every
    /// direct dep reads `Alive` again — no walk runs, the child never
    /// died.
    Dependency,
}

impl DegradedReason {
    /// The degraded STATE's words — THE one vocabulary (the
    /// one-vocabulary law): the full state phrase, spoken identically
    /// by the CLI status tree, the TUI tree rows, the monitor's live
    /// strip, the progress rows, and the dashboard table's cell. Never
    /// a fourth dialect; the crash keeps its own cause words.
    pub fn as_text(&self) -> String {
        match self {
            Self::Check => String::from("degraded health"),
            Self::Dependency => String::from("degraded deps"),
        }
    }
}

/// Why a process is `Crashed`. serde mirrors `State`'s conventions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrashReason {
    /// A manual restart failed.
    RestartFailed,
    /// The spawn attempt itself failed (an unreadable env file, cmd not found,
    /// PTY open failure).
    SpawnFailed,
    /// The daemon ended the attempt: its readiness check never passed
    /// within the check's own timeout. The verdict is the daemon's —
    /// not the child's exit — so it carries its own variant, and the
    /// death banner speaks `healthcheck-failed`. A corpse like any
    /// other: revivable, its deps still held, its dependents degraded
    /// by the dep-watchdog.
    HealthcheckFailed,
    /// A `pre_spawn` hook failed (non-zero exit, the script itself
    /// refusing to spawn, or its timeout group-killing it) — the whole
    /// raise crashed before the command ever exec'd. The corpse is
    /// revivable: a revive re-walks the hooks.
    PreSpawnFailed,
    /// A `before_init` hook failed — the BIRTH GATE refused the raise
    /// before the pre-spawn stage ever ran. The wire word is pinned
    /// hyphenated (`before-init-failed`): the hook separators say
    /// `before-init`, and the corpse's cause speaks the same compound
    /// on every surface — the one-vocabulary law. The corpse is
    /// revivable: a revive re-runs the birth gate.
    #[serde(rename = "before-init-failed")]
    BeforeInitFailed,
    /// The child exited on its own — any exit, no auto-respawn.
    Exited(Option<i32>),
}

impl CrashReason {
    /// The crash's words — the SHARED vocabulary (the one-vocabulary
    /// law): the status tree and the monitor strip have always spoken
    /// these, and the death banner joins them, so a corpse says
    /// the same thing on every surface. Never a fourth dialect.
    pub fn as_text(&self) -> String {
        match self {
            Self::RestartFailed => String::from("restart failed"),
            Self::SpawnFailed => String::from("spawn failed"),
            Self::HealthcheckFailed => String::from("healthcheck-failed"),
            Self::PreSpawnFailed => String::from("pre-spawn failed"),
            Self::BeforeInitFailed => String::from("before-init-failed"),
            Self::Exited(Some(code)) => format!("exited (code {code})"),
            Self::Exited(None) => String::from("killed by signal"),
        }
    }
}

/// The attempt-scoped health fact — the check's verdict for the
/// CURRENT attempt, as the summary reports it and the gate reads it.
/// `None` is the implicit default: no check configured, `Alive` IS
/// healthy — byte-for-byte yesterday's behavior. `Pending` is the
/// live attempt still proving itself; `Healthy` is LATCHED for the
/// attempt's life; `Failed` is reserved for the continuous checks
/// (a latched gate never un-latches, so the log watch never speaks
/// it). Death unhealthies trivially — the state machine owns life
/// and death, and the fact speaks only for a live attempt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    /// No check configured on the attempt's instruction.
    #[default]
    None,
    /// The executing attempt (`Rising`) has not yet proved itself —
    /// its pass is the `rising → alive` transition, and the gates it
    /// feeds stay shut until then.
    Pending,
    /// The check passed: the attempt is ready, and stays ready.
    /// (In CONTINUOUS mode "stays" means until a probe fails — see
    /// `Failed`.)
    Healthy,
    /// A continuous check's failing verdict: the live attempt's
    /// probe failed, the state rode to `degraded` in the same
    /// stroke (the twin-fact law — one writer, two facts), and the
    /// next passing probe returns both to `Healthy`/`alive`. The
    /// spawn gate accepts a degraded attempt even with this fact.
    Failed,
}

impl Health {
    /// The status row's fact word — `None` when there is no news
    /// (no check configured, or healthy): `pending` and `failed` are
    /// the only facts the status tree suffixes.
    pub fn as_fact(&self) -> Option<&'static str> {
        match self {
            Self::None | Self::Healthy => None,
            Self::Pending => Some("pending"),
            Self::Failed => Some("failed"),
        }
    }
}
