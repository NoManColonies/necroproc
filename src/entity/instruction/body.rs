//! The instruction's body: the RAW env and watchs layers, the hook
//! script (the liturgies' unit), and the fully-resolved spawn
//! instruction itself — structures only, the config's vocabulary
//! carried AS WRITTEN.

use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use serde::Serialize;

use super::PresetName;
use super::ProcessName;
use super::check::Check;
use crate::config::EnvMap;

/// The RAW env layers an instruction carries — file paths stay
/// unresolved-on-purpose (config vocabulary, `$VAR` left for spawn
/// time) so every spawn attempt re-reads them fresh AND re-expands
/// them (`crate::config::expand`); [`crate::config::env::resolve_env`]
/// merges them at spawn time. The SAME layers, in THIS order, are the
/// sequential expansion's inputs: each joins the agg as it loads, so a
/// preset's own env feeds its own preset's fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnvLayers {
    /// KEY=VALUE file at process level — AS WRITTEN in the config
    /// (relative and `$VAR` forms intact), re-expanded + re-read fresh
    /// at every spawn. Its path expands against the daemon env only —
    /// the first layer to load.
    pub process_env_file: Option<PathBuf>,
    /// Hardcoded process-level env — the layer that outranks the
    /// process file. Its values expand SEQUENTIALLY in declaration
    /// order as the layer joins the agg.
    pub process_env: EnvMap,
    /// KEY=VALUE file at preset level — AS WRITTEN, re-expanded +
    /// re-read fresh at every spawn. Its path expands against
    /// everything beneath it (daemon + process layers).
    pub preset_env_file: Option<PathBuf>,
    /// Hardcoded preset-level env — highest precedence of all layers,
    /// and the last to join the expansion agg: a preset's own env
    /// feeds that preset's launcher fields. Its values expand
    /// SEQUENTIALLY in declaration order as the layer joins.
    pub preset_env: EnvMap,
}

/// One hook script: a MINI-INSTRUCTION the daemon execs beside the
/// process's own command — the unit of BOTH liturgies, the preset's
/// `pre_spawn` walk (before the command) and its `postmortem` walk
/// (after a witnessed death), run on the process's screen between the
/// daemon's stamped separators. Ad-hoc by ruling: hooks live OUTSIDE
/// the forest — no pinning, no deps, never summary rows. The launcher
/// fields are config vocabulary exactly like the main command's
/// (inline `$VAR` references expand at run time, `$$` escapes;
/// relative paths anchor against the config dir), carried AS WRITTEN
/// on the instruction.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HookScript {
    /// Program to execute — no shell involved (a hook needing shell
    /// context invokes it itself: `{cmd: "zsh", args: ["-c", "…"]}` —
    /// the daemon never wraps and never sources). Inline `$VAR` /
    /// `${VAR}` references expand at run time against the hook's
    /// layered env; `$$` escapes a literal `$`; an undefined variable
    /// fails the raise with the variable named.
    pub cmd: String,
    /// Arguments passed to the program; every element expands the same
    /// inline `$VAR` / `${VAR}` references (`$$` escapes).
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory for this hook; relative paths resolve against
    /// the config file's directory. Absent: the hook runs in the
    /// process's own resolved cwd.
    pub cwd: Option<PathBuf>,
    /// KEY=VALUE env file layered beneath this hook's `env` map —
    /// file then map, map wins (the main command's own convention).
    /// Relative paths resolve against the config file's directory;
    /// the path's inline `$VAR` / `${VAR}` references expand before
    /// the file's contents load. Shapes THIS hook's execution only.
    pub env_file: Option<PathBuf>,
    /// Hardcoded env vars for this hook — its highest-precedence layer,
    /// values expanding SEQUENTIALLY in declaration order (shell-style).
    /// Shapes this hook's execution only; the process's and presets'
    /// env layers are never touched by it.
    #[serde(default)]
    #[schemars(schema_with = "crate::config::schema_env_map")]
    pub env: EnvMap,
    /// Bound on the hook's run — bare seconds (`5`) or humanized
    /// (`"2m"`, `"500ms"`). The deadline lands, the hook's whole
    /// process GROUP is killed (a daemonized pipe-holder dies with it)
    /// and the walk treats it as the hook's FAILURE: pre-spawn crashes
    /// the raise as `pre_spawn_failed`; postmortem warns and continues.
    /// Absent: the hook is unbounded — for pre-spawn, the kill of a
    /// dying process is the manual escape hatch (a postmortem walk is
    /// never aborted mid-hook; its `timeout` is the only bound).
    #[serde(
        default,
        deserialize_with = "crate::entity::duration::deserialize_opt",
        serialize_with = "crate::entity::duration::serialize_opt"
    )]
    #[schemars(schema_with = "crate::entity::duration::schema_opt")]
    pub timeout: Option<Duration>,
    /// Opt-in env capture: the hook's STDOUT is the env bequest —
    /// consumed as protocol (env lines: plain `KEY=VALUE` or
    /// `export KEY=VALUE`), diffed against the env the hook was sent,
    /// and only the DELTAS bequeathed to the walk (later hooks see
    /// them; the main command runs on the daemon env ⊕ accumulated
    /// deltas, displacing the process/preset env layers). The hook's
    /// stderr stays the debugging channel. Default false: a plain
    /// script — BOTH channels echo between its separators and nothing
    /// is parsed.
    #[serde(default)]
    pub stdout_as_env_bequest: bool,
}

/// The RAW watchs layers an instruction carries — file paths AS
/// WRITTEN in the config (relative and `$VAR` forms intact), resolved
/// by the file watcher (`crate::supervisor::file_watch`), never by the
/// spawn path: a watchs path is not an env input. The resolution law
/// is the spawn walk's OWN (one resolution law, two consumers): each
/// layer position expands against the agg as of its position — the
/// process-level paths see the daemon env and the process env layers,
/// the preset-level paths see the preset's too.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WatchLayers {
    /// Process-level watchs paths — AS WRITTEN (the config's
    /// vocabulary).
    pub process: Vec<PathBuf>,
    /// Preset-level watchs paths — AS WRITTEN; they join only while
    /// THIS preset holds the selection (a preset swap re-targets the
    /// watcher).
    pub preset: Vec<PathBuf>,
}

/// One fully-resolved way to raise a process: what the spawn path
/// borrows per attempt. One instruction per (process, preset) — the full
/// catalog lives on the runtime node. The launcher fields (`cmd`,
/// `args`, `cwd`, `env`'s file paths) carry the CONFIG's vocabulary —
/// inline `$VAR` references and relative paths intact — and are
/// expanded + anchored at spawn time; the wire speaks the
/// same raw forms.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProcessInstruction {
    /// The process this instruction raises.
    pub process: ProcessName,
    /// The preset this instruction was built from.
    pub preset: PresetName,
    /// Program to execute — AS WRITTEN in the config (inline `$VAR`
    /// references intact); expanded at spawn time, just before the
    /// exec. The wire (status/summary) speaks this raw form — the
    /// config's vocabulary, not the resolved strings.
    pub cmd: String,
    /// Arguments passed to the program — each element expanded at
    /// spawn time, as above; the raw forms ride the wire.
    pub args: Vec<String>,
    /// Working directory for the spawn — AS WRITTEN (relative and
    /// `$VAR` forms intact). At spawn time: expand, then anchor
    /// relative results against [`ProcessInstruction::config_dir`],
    /// then the existence check.
    pub cwd: Option<PathBuf>,
    /// The config file's directory — the anchor the spawn path applies
    /// to every relative path AFTER expansion (a `$VAR` may hold a
    /// relative path; the config-dir rule spans it).
    pub config_dir: PathBuf,
    /// RAW env layers — resolved fresh at EVERY spawn.
    pub env: EnvLayers,
    /// RAW watchs layers — the files whose settled changes restart the
    /// running attempt. AS WRITTEN; the file watcher
    /// resolves them against the same layered walk the spawn builds.
    /// NOT an execution field: a field edit is a config sync,
    /// never a restart.
    pub watchs: WatchLayers,
    /// Preset-specific dependency graph edges; the gate requires each of
    /// these `Alive` before the spawn attempt.
    pub depends_on: Vec<ProcessName>,
    /// Grace window between SIGTERM and SIGKILL.
    pub stop_timeout: Duration,
    /// The screen-snapshot destination, ABSOLUTE (resolved vs the
    /// config dir at load). A PROCESS-level fact — every preset of the
    /// process carries the same path, however many presets it declares:
    /// the screen is the metadata's, birth to banishment, and the
    /// snapshot is likewise one file per process. `None` = no
    /// snapshot; every existing config keeps its meaning untouched.
    pub snapshot_file: Option<PathBuf>,
    /// The preset's readiness check — the gate predicate beyond
    /// `Alive` for everything this instruction raises. `None` is the
    /// implicit default: the attempt is ready the moment it is `Alive`.
    pub check: Option<Check>,
    /// THIS preset's `pre_spawn` hook scripts, run in order before
    /// EVERY raise (bare summon, restart, revive, preset-swap root
    /// respawn — every raise re-walks the liturgy). Ad-hoc: outside the
    /// forest, no pinning, no deps, never summary rows. A preset swap
    /// swaps the liturgy.
    #[serde(default)]
    pub pre_spawn: Vec<HookScript>,
    /// THIS preset's `postmortem` hook scripts, run in order after
    /// EVERY WITNESSED death (the exact set that gets death banners —
    /// a crash the death poll reaps, a kill ladder's ending, a
    /// healthcheck verdict; never a retire). AFTER the death banner,
    /// with the state already landed — nothing a hook does can move
    /// it. Failure is warn-and-continue: the lifecycle state is
    /// untouched. `NECROPROC_DEATH_REASON` names the ending. Ad-hoc:
    /// outside the forest. A preset swap swaps the liturgy.
    #[serde(default)]
    pub postmortem: Vec<HookScript>,
}
