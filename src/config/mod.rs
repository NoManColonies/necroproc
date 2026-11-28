//! Raw `necroproc.yaml` DTOs (§10) — serde + schemars derives. The doc
//! comments below become schema descriptions in the emitted JSON Schema, so
//! they are written for config authors, not for this codebase. YAML parsing
//! lands in phase 3 (yaml-serde); validation + normalization
//! (`TryFrom` → `entity::ProcessInstruction`) in phase 4.

use std::collections::BTreeMap;
use std::path::PathBuf;

use schemars::JsonSchema;
use schemars::schema_for;
use serde::Deserialize;
use serde::Serialize;

use crate::util::paths;

/// Emit the JSON Schema for `necroproc.yaml` (§10), pretty-printed with a
/// trailing newline.
pub fn schema_json() -> String {
    let mut json = serde_json::to_string_pretty(&schema_for!(Config))
        .expect("JSON Schema serialization cannot fail");
    json.push('\n');
    json
}

/// Write the schema into the config dir (§10), creating it if needed;
/// returns the written path.
pub fn write_schema() -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(paths::config_dir())?;
    let path = paths::schema_path();
    std::fs::write(&path, schema_json())?;
    Ok(path)
}

/// The grimoire: daemon settings and process definitions.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Flat daemon settings. Overridable via `NECROPROC_*` env vars; CLI flags win last.
    pub server: Option<Server>,
    /// The processes the daemon can raise.
    #[serde(default)]
    pub processes: Vec<Process>,
}

/// Flat daemon settings (the `[server]` section).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Server {
    /// Unix socket path the daemon binds (`~` expands). Defaults to `~/.necroproc/daemon.sock`.
    pub socket: Option<PathBuf>,
    /// PTY rows for every process screen. Defaults to 24.
    pub rows: Option<u16>,
    /// PTY columns for every process screen. Defaults to 80.
    pub cols: Option<u16>,
    /// Scrollback lines kept per process screen. Defaults to 1000.
    pub scrollback: Option<u32>,
}

/// One process definition. Launcher fields directly on the process (`cmd`,
/// `args`, `env`, …) are the implicit `default` preset shorthand; without any
/// explicit `presets`, they are its only spawn variant.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Process {
    /// Unique process identity — clients pin, tail, and dump by it.
    pub name: String,
    /// Program to execute (no shell involved). Part of the implicit `default` preset.
    pub cmd: Option<String>,
    /// Arguments passed to the program. Part of the implicit `default` preset.
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory for the spawn; relative paths resolve against the config file's
    /// directory. Part of the implicit `default` preset.
    pub cwd: Option<PathBuf>,
    /// KEY=VALUE env file layered beneath the `env` map; resolved relative to the config
    /// file's directory and re-read fresh at every spawn attempt. Part of the implicit
    /// `default` preset.
    pub env_file: Option<PathBuf>,
    /// Hardcoded env vars — highest process-level precedence. Part of the implicit
    /// `default` preset.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Process names that must be alive before this process spawns. Part of the implicit
    /// `default` preset; presets carry their own `depends_on` — edges change with preset choice.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Grace window in seconds between SIGTERM and SIGKILL. Part of the implicit `default`
    /// preset.
    pub stop_timeout: Option<u64>,
    /// Preset used when this process is pinned as a root; unset means the first preset in
    /// declaration order.
    pub default_pin_preset: Option<String>,
    /// Preset used when this process is spawned as someone's dependency; unset means the
    /// first preset in declaration order.
    pub default_dep_preset: Option<String>,
    /// Named spawn variants. Without any, the process's own launcher fields form the
    /// implicit `default` preset.
    #[serde(default)]
    pub presets: Vec<Preset>,
}

/// One named way to raise a process: the full spawn instruction, including its
/// own dependencies.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    /// Preset name — selectable via `necroproc pin --preset` and the `default_*_preset` keys.
    pub name: String,
    /// Program to execute (no shell involved).
    pub cmd: String,
    /// Arguments passed to the program.
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory for the spawn; relative paths resolve against the config file's
    /// directory.
    pub cwd: Option<PathBuf>,
    /// KEY=VALUE env file layered beneath the `env` map; resolved relative to the config
    /// file's directory and re-read fresh at every spawn attempt.
    pub env_file: Option<PathBuf>,
    /// Hardcoded env vars — highest precedence of all env layers.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Process names that must be alive before this preset's spawn; edges change with
    /// preset choice.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Grace window in seconds between SIGTERM and SIGKILL.
    pub stop_timeout: Option<u64>,
}
