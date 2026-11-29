//! The post-parse spawn instruction (§7) and lifecycle states (§8) — the
//! mapping targets config normalization produces (phase 4) and the runtime
//! structures wrap (phase 6: `ProcessMetadata` + `ProcessHandle`). Structures
//! only: no registry, no logic beyond the newtypes.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use serde::Serialize;

/// The grace window between SIGTERM and SIGKILL when a preset leaves
/// `stop_timeout` unset. The plan leaves the default open; 5s matches the §10
/// example's explicit value. Tune here, one place.
pub const DEFAULT_STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// A process's unique identity, as declared in `necroproc.yaml`. serde
/// serializes the newtype transparently as its inner string (wire).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ProcessName(String);

/// A preset's name within one process.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PresetName(String);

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

/// Lifecycle states (§7, v4 list): `Idle, Summoning, Rising, Alive,
/// Crashed(reason), Banished, Dying`. (`Perished` dropped; `Restless` deferred
/// with auto-restart, §17.) Born in phase 4 as the mapping target; the state
/// `watch` that stores it arrives with the runtime structures (phase 6).
/// serde (phase 8): unit variants serialize as snake_case strings
/// (`"alive"`); `Crashed` as `{"crashed": <reason>}` — the wire `State`
/// IS this enum, not a mirror (§14: wire sits just above entity).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Registered, configured, not yet spawned — metadata-only graph slot.
    Idle,
    /// Spawn attempt gated on deps being `Alive`, about to execute.
    Summoning,
    /// Spawn attempt executing (in-place restart passes back through here).
    Rising,
    /// Running.
    Alive,
    /// Unexpected death — needs user action.
    Crashed(CrashReason),
    /// Intentional death (unpin / stop / prune); pin may re-summon later.
    Banished,
    /// Kill enqueued; transient.
    Dying,
}

/// Why a process is `Crashed` (§8). serde mirrors `State`'s conventions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrashReason {
    /// A direct dependency died (transitive dependents stay `Alive`).
    LostDependency,
    /// A manual restart failed.
    RestartFailed,
    /// The spawn attempt itself failed (unreadable env_file, cmd not found,
    /// PTY open failure).
    SpawnFailed,
    /// The child exited on its own — any exit, no auto-respawn in v1.
    Exited(Option<i32>),
}

impl CrashReason {
    /// The crash's words — the SHARED vocabulary (§16's one-vocabulary
    /// law): the status tree and the monitor strip have always spoken
    /// these, and 21.1's §4 death banner joins them, so a corpse says
    /// the same thing on every surface. Never a fourth dialect.
    pub fn as_text(&self) -> String {
        match self {
            Self::LostDependency => String::from("dependency died"),
            Self::RestartFailed => String::from("restart failed"),
            Self::SpawnFailed => String::from("spawn failed"),
            Self::Exited(Some(code)) => format!("exited (code {code})"),
            Self::Exited(None) => String::from("killed by signal"),
        }
    }
}

/// The RAW env layers an instruction carries (§7) — file paths stay
/// unresolved-on-purpose so every spawn attempt re-reads them fresh (§10);
/// [`crate::config::env::resolve_env`] merges them at spawn time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnvLayers {
    /// KEY=VALUE file at process level — absolute (resolved vs the config
    /// dir at load), re-read fresh at every spawn.
    pub process_env_file: Option<PathBuf>,
    /// Hardcoded process-level env.
    pub process_env: BTreeMap<String, String>,
    /// KEY=VALUE file at preset level — absolute, re-read fresh at every spawn.
    pub preset_env_file: Option<PathBuf>,
    /// Hardcoded preset-level env — highest precedence of all layers.
    pub preset_env: BTreeMap<String, String>,
}

/// One fully-resolved way to raise a process (§7): what the spawn path
/// borrows per attempt. One instruction per (process, preset) — the full
/// catalog lives on the runtime node (phase 6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProcessInstruction {
    /// The process this instruction raises.
    pub process: ProcessName,
    /// The preset this instruction was built from.
    pub preset: PresetName,
    /// Program to execute — no shell involved.
    pub cmd: String,
    /// Arguments passed to the program.
    pub args: Vec<String>,
    /// Working directory for the spawn — absolute (resolved vs the config
    /// dir at load).
    pub cwd: Option<PathBuf>,
    /// RAW env layers — resolved fresh at EVERY spawn (§10).
    pub env: EnvLayers,
    /// Preset-specific dependency graph edges; the gate requires each of
    /// these `Alive` before the spawn attempt.
    pub depends_on: Vec<ProcessName>,
    /// Grace window between SIGTERM and SIGKILL.
    pub stop_timeout: Duration,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newtypes_display_and_compare_by_their_inner_string() {
        let name = ProcessName::new("api");
        assert_eq!(name.as_str(), "api");
        assert_eq!(name.to_string(), "api");
        assert_eq!(name, ProcessName::new("api"));
        assert!(PresetName::new("production").as_str().starts_with("prod"));
    }

    #[test]
    fn states_carry_their_reason_and_compare_structurally() {
        assert_eq!(State::Alive, State::Alive);
        assert_eq!(
            State::Crashed(CrashReason::Exited(Some(3))),
            State::Crashed(CrashReason::Exited(Some(3)))
        );
        assert_ne!(
            State::Crashed(CrashReason::Exited(Some(3))),
            State::Crashed(CrashReason::Exited(None))
        );
        assert_ne!(
            State::Crashed(CrashReason::SpawnFailed),
            State::Crashed(CrashReason::LostDependency)
        );
    }

    #[test]
    fn the_default_stop_timeout_is_five_seconds() {
        assert_eq!(DEFAULT_STOP_TIMEOUT, Duration::from_secs(5));
    }
}
