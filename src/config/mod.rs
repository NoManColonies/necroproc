//! Raw `necroproc.yaml` DTOs — serde + schemars derives. The doc
//! comments on the DTOs become schema descriptions in the emitted JSON
//! Schema, so they are written for config authors, not for this codebase.
//! Submodules: `env` (process env resolution), `expand` (the inline
//! `$VAR` resolver), and `normalize` (validation + mapping →
//! `entity::ProcessInstruction`).

mod compose;
mod env;
mod expand;
mod normalize;
mod server_env;

pub use compose::Loaded;
pub use compose::load;
pub use compose::parse_loaded;
pub use env::EnvFileError;
pub use env::EnvMap;
pub use env::ParsedEnvLayers;
pub(crate) use env::decode_value;
pub use env::parse_env_file;
pub use env::read_env_file;
pub use env::resolve_env;
pub use env::schema_env_map;
pub use expand::MissingVar;
pub use expand::expand;
pub use normalize::ResolvedConfig;
pub use normalize::ResolvedProcess;
pub use normalize::normalize;
pub(crate) use normalize::resolve_path as anchor_path;
pub use server_env::EffectiveServer;
pub use server_env::apply_env_seed;
pub use server_env::plan_env_seed;
pub use server_env::resolve_server;

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use schemars::JsonSchema;
use schemars::schema_for;
use serde::Deserialize;
use serde::Serialize;
use snafu::prelude::*;

use crate::entity::Check;
use crate::error::config::ConfigError;
use crate::error::config::ReadSnafu;
use crate::util::paths;

/// The `NECROPROC_CONFIG` env var — the resolution's middle rung. An
/// explicit `--config` flag beats it; it beats the file search. The
/// demo tapes' own trick: the var points at the example grimoire and
/// no path ever paints the recording.
pub const CONFIG_ENV: &str = "NECROPROC_CONFIG";

/// Resolve the config file location per the search order — the layer
/// law flag > env > file: explicit `--config` path → `NECROPROC_CONFIG`
/// → `./necroproc.yaml` → the XDG fallback.
pub fn resolve_path(explicit: Option<&Path>) -> PathBuf {
    resolve_layered(explicit, std::env::var_os(CONFIG_ENV).as_deref())
}

/// The layered core — the env value passed in, so the precedence pin
/// judges it without touching the process env (parallel tests stay
/// honest).
fn resolve_layered(explicit: Option<&Path>, env: Option<&std::ffi::OsStr>) -> PathBuf {
    if let Some(path) = explicit {
        return path.to_path_buf();
    }
    // The env rung: set and non-empty is a pointing, taken as named —
    // a missing file surfaces its path in the load error (honest
    // refusal, no silent fall-through). The empty string reads as
    // unset, the XDG rung's own convention.
    if let Some(value) = env
        && !value.is_empty()
    {
        return PathBuf::from(value);
    }
    let local = PathBuf::from("necroproc.yaml");
    if local.exists() {
        return local;
    }
    paths::config_path()
}

pub mod client;
pub mod reload;

pub use client::ClientTarget;
pub use client::read_ui_glyphs;
pub use client::read_ui_ring_capacity;
pub use client::resolve_client_target;

/// The absolute directory a config path resolves against: the
/// file's parent — `.` when the path is bare — lexically absolutized.
/// The anchor for every relative path in the config (`socket`, `cwd`,
/// `env_file`) AND for the client's socket layering, so both sides
/// anchor identically.
pub(crate) fn config_anchor(path: &Path) -> Result<PathBuf, ConfigError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::path::absolute(parent).context(ReadSnafu {
        path: path.to_path_buf(),
    })
}

/// The boot pipeline over a found config file — `load → normalize →
/// resolve_server` with the geometry ladder's floor `(None, None)` —
/// exactly the strokes a daemon boot's sync pass runs in `prepare`
/// (minus the env seed, the log init, and the catalog build: the
/// client's concerns stop at the verdict). A passing verdict here is a
/// config a daemon can boot by. The client's two judges of a file —
/// `config verify`'s no-daemon fallback and the summon pre-flight
/// ([`crate::rpc::summon`]) — speak this ONE pipeline, so neither can
/// drift from what a boot actually accepts.
pub fn boot_pipeline(path: &Path) -> Result<(), ConfigError> {
    let home = paths::home_dir();
    let loaded = load(path)?;
    let dir = loaded.dir.clone();
    let resolved = normalize(loaded, &home)?;
    resolve_server(resolved.server.as_ref(), &dir, &home, (None, None))?;
    Ok(())
}

/// Emit the JSON Schema for `necroproc.yaml`, pretty-printed with a
/// trailing newline. The wire's config-verb family (the pending status,
/// the apply/discard receipts, the pending KIND) rides in
/// `$defs` beside the config vocabulary: the daemon's hot-reload
/// surface documented where every client reads the protocol's shapes.
pub fn schema_json() -> String {
    use crate::wire::ApplyConfigResponse;
    use crate::wire::CategoriesResponse;
    use crate::wire::CategorySummary;
    use crate::wire::ConfigDiff;
    use crate::wire::ConfigPendingKind;
    use crate::wire::DiscardConfigResponse;
    use crate::wire::HealthFrame;
    use crate::wire::OperationEvent;
    use crate::wire::OperationKind;
    use crate::wire::OperationView;
    use crate::wire::PendingConfig;
    use crate::wire::PendingConfigResponse;
    use crate::wire::PinOutcome;
    use crate::wire::PinResponse;
    use crate::wire::ProcessStats;
    use crate::wire::RestartResponse;
    use crate::wire::ReviveResponse;
    use crate::wire::StatsFrame;
    use crate::wire::WalkProgress;
    use crate::wire::WalkReceipt;

    let mut root = schema_for!(Config);
    {
        let object = root.ensure_object();
        let defs = object
            .entry("$defs")
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        let defs = defs
            .as_object_mut()
            .expect("the schema's $defs is an object");
        for (name, schema) in [
            (
                "PendingConfig",
                serde_json::to_value(schema_for!(PendingConfig))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "ConfigPendingKind",
                serde_json::to_value(schema_for!(ConfigPendingKind))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "PendingConfigResponse",
                serde_json::to_value(schema_for!(PendingConfigResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "HealthFrame",
                serde_json::to_value(schema_for!(HealthFrame))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "ApplyConfigResponse",
                serde_json::to_value(schema_for!(ApplyConfigResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "ConfigDiff",
                serde_json::to_value(schema_for!(ConfigDiff))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "DiscardConfigResponse",
                serde_json::to_value(schema_for!(DiscardConfigResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "PinResponse",
                serde_json::to_value(schema_for!(PinResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "CategoriesResponse",
                serde_json::to_value(schema_for!(CategoriesResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "CategorySummary",
                serde_json::to_value(schema_for!(CategorySummary))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "PinOutcome",
                serde_json::to_value(schema_for!(PinOutcome))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "RestartResponse",
                serde_json::to_value(schema_for!(RestartResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "ReviveResponse",
                serde_json::to_value(schema_for!(ReviveResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "WalkReceipt",
                serde_json::to_value(schema_for!(WalkReceipt))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "WalkProgress",
                serde_json::to_value(schema_for!(WalkProgress))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "OperationKind",
                serde_json::to_value(schema_for!(OperationKind))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "OperationView",
                serde_json::to_value(schema_for!(OperationView))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "OperationEvent",
                serde_json::to_value(schema_for!(OperationEvent))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "StatsFrame",
                serde_json::to_value(schema_for!(StatsFrame))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "ProcessStats",
                serde_json::to_value(schema_for!(ProcessStats))
                    .expect("schema serialization cannot fail"),
            ),
        ] {
            // Each def sheds its own dialect key — the root declares it.
            let mut value = schema;
            if let Some(object) = value.as_object_mut() {
                object.remove("$schema");
            }
            // THE RE-ANCHOR: schemars emitted each DTO as its OWN
            // document — every `#/...` ref inside it was root-relative
            // FOR THAT ROOT. After the splice the refs must point
            // through the HOST document: `#/$defs/ProcessName` under
            // `ConfigDiff` is `#/$defs/ConfigDiff/$defs/ProcessName`.
            // Without this pass the spliced refs dangle — every YAML
            // LSP refuses them (`cannot resolve $ref`).
            anchor_refs(&mut value, name);
            defs.insert(name.to_string(), value);
        }

        // THE DEPRECATED ALIAS, DOCUMENTED: `stdout_as_env_bequest`
        // still reads (translated to `stdout_piped_to`), so the schema
        // must still list it — deprecated-in-favor, the description
        // pointing at the new key — or every editor flags an honest
        // old key as unknown.
        if let Some(hook) = defs
            .get_mut("HookScript")
            .and_then(|hook| hook.as_object_mut())
            && let Some(props) = hook
                .get_mut("properties")
                .and_then(|props| props.as_object_mut())
        {
            props.insert(
                String::from("stdout_as_env_bequest"),
                serde_json::json!({
                    "deprecated": true,
                    "description": "Deprecated alias: reads exactly as `stdout_piped_to: env_bequest` (false as `screen`). Write the new key — the old key beside it refuses the config.",
                }),
            );
        }
    }
    let mut json =
        serde_json::to_string_pretty(&root).expect("JSON Schema serialization cannot fail");
    json.push('\n');
    json
}

/// Rewrite every in-document ref of a spliced def to point through the
/// host document: fragment `#/a/b` under host `Name` becomes
/// `#/$defs/Name/a/b` (the spliced root now lives at the host's
/// `$defs.Name`). Plain fragments (`#`) anchor at the def itself.
fn anchor_refs(value: &mut serde_json::Value, host: &str) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if key == "$ref" {
                    if let Some(fragment) = child.as_str() {
                        if let Some(rest) = fragment.strip_prefix("#/") {
                            *child = serde_json::Value::String(format!("#/$defs/{host}/{rest}"));
                        } else if fragment == "#" {
                            *child = serde_json::Value::String(format!("#/$defs/{host}"));
                        }
                    }
                } else {
                    anchor_refs(child, host);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                anchor_refs(item, host);
            }
        }
        _ => {}
    }
}

/// Write the schema into the config dir, creating it if needed;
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
    /// Other config files composed beneath this one — each path names a
    /// config file whose `processes` join the catalog, recursively.
    /// Relative paths anchor against THIS file's own directory; `~`
    /// expands; `$` refuses (literal paths, no env expansion). Each
    /// file composes once, so cycles break free silently. `server` and
    /// `ui` are root-only sections — an included file declaring either
    /// refuses. A process's `depends_on` may only name processes
    /// declared in its own file or in a file that file includes.
    #[serde(default)]
    pub includes: Vec<PathBuf>,
    /// THIS FILE's category registry, in declaration order — the
    /// grouping vocabulary its own processes may join (bulk actions
    /// select by it). Each file's registry is its own: a process may
    /// only name categories declared in its OWN file — no
    /// cross-import, not even through `includes`. At composition the
    /// per-file registries union in walk order, a repeated category
    /// IGNORED (the first declaration keeps its seat — categories are
    /// labels: twice declared is once declared).
    #[serde(default)]
    pub categories: Vec<String>,
    /// Client presentation preferences. The daemon validates this section but
    /// never renders with it — CLI clients read it.
    pub ui: Option<Ui>,
}

/// Which glyph set CLI clients decorate their lines with. A
/// client-only presentation vocabulary: the daemon validates the value but
/// never renders with it. Clients layer it per the crate's chain —
/// `--nerd-font` flag > `NECROPROC_GLYPHS` env > this setting > `ascii`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum GlyphTheme {
    /// ASCII characters — stable width in any terminal.
    #[default]
    Ascii,
    /// Nerd Font glyphs — single-width only in a Nerd Font terminal.
    NerdFont,
}

/// Client presentation preferences (the `[ui]` section).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ui {
    /// Glyph set for CLI client lines: `ascii` (the default) or
    /// `nerd-font`. The `NECROPROC_GLYPHS` env var and the `--nerd-font`
    /// flag both override this.
    pub glyphs: Option<GlyphTheme>,
    /// How many recent log lines the TUI's logging window keeps before
    /// the oldest fall off the far end. Defaults to 1000. Valid range is
    /// 1–1,000,000; out-of-range or unparsable values in this or the
    /// `NECROPROC_RING_CAPACITY` env var skip the layer (a cosmetic
    /// preference never fails a client) — the `--ring-capacity` flag
    /// wins over both.
    pub ring_capacity: Option<usize>,
}

/// Flat daemon settings (the `[server]` section).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Server {
    /// Unix socket path the daemon binds (`~` expands). Defaults to `~/.necroproc/daemon.sock`.
    pub socket: Option<PathBuf>,
    /// PTY rows for every process screen. Unconfigured, it falls to the
    /// launcher's `--default-parser-row` (the auto-summon passes its own
    /// terminal's height minus the window chrome) — or 24 with neither.
    pub rows: Option<u16>,
    /// PTY columns for every process screen. Unconfigured, it falls to
    /// the launcher's `--default-parser-col` (the auto-summon passes its
    /// terminal's width) — or 80 with neither.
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
    /// Program to execute (no shell involved). Inline `$VAR` /
    /// `${VAR}` references expand at spawn time against the layered
    /// env — the daemon's env, then each env layer (files, then
    /// hardcoded maps, process level before preset level) joining as
    /// it loads, so this field sees the very env the child receives;
    /// `$$` escapes a literal `$`, and an undefined variable fails the
    /// attempt with the variable named. Part of the implicit `default`
    /// preset.
    pub cmd: Option<String>,
    /// Arguments passed to the program; every element expands the same
    /// inline `$VAR` / `${VAR}` references (`$$` escapes). Part of the
    /// implicit `default` preset.
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory for the spawn; relative paths resolve against the config file's
    /// directory. Inline `$VAR` / `${VAR}` references expand at spawn time (the layered
    /// env) BEFORE the relative-path anchoring. Part of the implicit `default` preset.
    pub cwd: Option<PathBuf>,
    /// KEY=VALUE env file layered beneath the `env` map. Relative paths resolve against
    /// the config file's directory; the path's own inline `$VAR` / `${VAR}` references
    /// expand BEFORE the file's contents load — a file cannot feed its own path. The
    /// file's VALUES expand too, in LINE order against the layers above it (the same
    /// layer's `env` map joins after, so a file value referencing a map entry refuses —
    /// named, never silently empty). Re-read fresh at every spawn attempt. Part of the
    /// implicit `default` preset.
    pub env_file: Option<PathBuf>,
    /// Hardcoded env vars — highest process-level precedence; they join
    /// the expansion env before the preset layers load, expanding
    /// SEQUENTIALLY in declaration order (a later value may reference
    /// an earlier one — shell-style). Part of the implicit
    /// `default` preset.
    #[serde(default)]
    #[schemars(schema_with = "crate::config::env::schema_env_map")]
    pub env: EnvMap,
    /// File paths whose settled changes RESTART this process's running
    /// attempt in place — the dev loop's declaration ("watch my app's
    /// config; the app restarts when it changes"). The effective set is
    /// THIS list ⊕ the SELECTED preset's `watchs`; an unselected
    /// preset's list watches nothing. Paths are env-resolvable (inline
    /// `$VAR` / `${VAR}` references expand against the daemon env and
    /// the process's own env layers at watch time) and relative paths
    /// anchor against the config file's directory. Changes ride the
    /// `file-change` voice — no death banner, no `last_death` record.
    /// Watching is robustness, not liveness: a missing path never
    /// fails the boot or a spawn — the watcher watches what exists
    /// (each path's parent directory too, so a file created later
    /// joins the watch). Editing this field is a CONFIG SYNC:
    /// no restart; the watcher re-targets onto the fresh set.
    /// Part of the implicit `default` preset.
    #[serde(default)]
    pub watchs: Vec<PathBuf>,
    /// Process names that must be alive before this process spawns. Part of the implicit
    /// `default` preset; presets carry their own `depends_on` — edges change with preset choice.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// The categories THIS process belongs to — labels for grouping
    /// (bulk actions select by them). Each name must be declared in
    /// THIS process's OWN file's `categories` registry — no
    /// cross-import, not even from a file this file includes
    /// (categories are each file's local vocabulary). Metadata only:
    /// nothing here changes a spawn, a watch, or a restart.
    #[serde(default)]
    pub categories: Vec<String>,
    /// Grace window between SIGTERM and SIGKILL — bare seconds (`5`)
    /// or humanized (`"2m"`, `"500ms"`). Part of the implicit
    /// `default` preset.
    #[serde(
        default,
        deserialize_with = "crate::entity::duration::deserialize_opt",
        serialize_with = "crate::entity::duration::serialize_opt"
    )]
    #[schemars(schema_with = "crate::entity::duration::schema_opt")]
    pub stop_timeout: Option<Duration>,
    /// Readiness check gating this process's dependents: the spawn gate holds until
    /// the check passes. A check only holds gates — it never stops the process. Part
    /// of the implicit `default` preset. Absent: `alive` is ready.
    pub check: Option<Check>,
    /// Screen-snapshot destination for this process: on shutdown, the
    /// process's screen history is dumped here atomically. Relative
    /// paths resolve against the config file's directory. A
    /// PROCESS-level setting — one file per process regardless of how
    /// many presets it declares. Absent: no snapshot is written.
    pub snapshot_file: Option<PathBuf>,
    /// Preset used when this process is pinned as a root; unset means the first preset in
    /// declaration order.
    pub default_pin_preset: Option<String>,
    /// Preset used when this process is spawned as someone's dependency; unset means the
    /// first preset in declaration order.
    pub default_dep_preset: Option<String>,
    /// Hook scripts run in order before EVERY raise of this process (summon, restart,
    /// revive, preset-swap respawn — the walk re-runs each time). Ad-hoc: hooks live
    /// outside the forest — no pinning, no deps, never summary rows. Each hook execs
    /// exactly its `{cmd, args}` (expand + anchor rules as everywhere), on the process's
    /// screen between the daemon's stamped separators; a hook with
    /// `stdout_piped_to: env_bequest` has its stdout parsed as env lines and only the
    /// deltas bequeathed to the walk (the old `stdout_as_env_bequest: true` key still
    /// reads as the alias). Any hook failure crashes the whole raise
    /// (`pre_spawn_failed`). THE IMPLICIT-DEFAULT SHORTHAND: without
    /// explicit `presets` these are the implicit default preset's
    /// hooks; beside explicit `presets` the field is the same
    /// shorthand conflict every preset-owned field speaks.
    #[serde(default)]
    pub pre_spawn: Vec<crate::entity::HookScript>,
    /// Hook scripts run in order after EVERY witnessed death of this
    /// process (a crash, a kill, a healthcheck verdict — never a
    /// retire). Failure is warn-and-continue: the lifecycle state is
    /// untouched. `NECROPROC_DEATH_REASON` names the ending. THE
    /// IMPLICIT-DEFAULT SHORTHAND: without explicit `presets` these
    /// are the implicit default preset's hooks; beside explicit
    /// `presets` the field is the same shorthand conflict every
    /// preset-owned field speaks.
    #[serde(default)]
    pub postmortem: Vec<crate::entity::HookScript>,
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
    /// Program to execute (no shell involved). Inline `$VAR` /
    /// `${VAR}` references expand at spawn time against the layered
    /// env — the daemon's env, then each env layer (files, then
    /// hardcoded maps, process level before preset level) joining as
    /// it loads, so THIS preset's own `env` and `env_file` feed its
    /// own fields; `$$` escapes a literal `$`; an undefined variable
    /// fails the attempt with the variable named.
    pub cmd: String,
    /// Arguments passed to the program; every element expands the same
    /// inline `$VAR` / `${VAR}` references (`$$` escapes).
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory for the spawn; relative paths resolve against the config file's
    /// directory. Inline `$VAR` / `${VAR}` references expand at spawn time (the layered
    /// env) BEFORE the relative-path anchoring.
    pub cwd: Option<PathBuf>,
    /// KEY=VALUE env file layered beneath the `env` map. Relative paths resolve against
    /// the config file's directory; the path's own inline `$VAR` / `${VAR}` references
    /// expand BEFORE the file's contents load — a file cannot feed its own path. The
    /// file's VALUES expand too, in LINE order against the layers above it (the same
    /// layer's `env` map joins after, so a file value referencing a map entry refuses —
    /// named, never silently empty). Re-read fresh at every spawn attempt.
    pub env_file: Option<PathBuf>,
    /// Hardcoded env vars — highest precedence of all env layers, and
    /// the last to join the expansion env: this preset's own launcher
    /// fields resolve against them, and the map's own values expand
    /// SEQUENTIALLY in declaration order (a later value may reference
    /// an earlier one — shell-style).
    #[serde(default)]
    #[schemars(schema_with = "crate::config::env::schema_env_map")]
    pub env: EnvMap,
    /// THIS preset's watchs paths — they join the process-level
    /// `watchs` while THIS preset holds the selection (a preset swap
    /// re-targets the watcher; an unselected preset's list watches
    /// nothing). Same law as the process-level field: env-resolvable
    /// paths (this preset's own env feeds the expansion — its layers
    /// sit beneath the preset fields), config-dir anchoring, the
    /// `file-change` voice on a settled change, and a field edit is a
    /// config sync, never a restart.
    #[serde(default)]
    pub watchs: Vec<PathBuf>,
    /// Process names that must be alive before this preset's spawn; edges change with
    /// preset choice.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Grace window between SIGTERM and SIGKILL — bare seconds (`5`)
    /// or humanized (`"2m"`, `"500ms"`).
    #[serde(
        default,
        deserialize_with = "crate::entity::duration::deserialize_opt",
        serialize_with = "crate::entity::duration::serialize_opt"
    )]
    #[schemars(schema_with = "crate::entity::duration::schema_opt")]
    pub stop_timeout: Option<Duration>,
    /// Readiness check gating this preset's dependents: the spawn gate holds until
    /// the check passes. A check only holds gates — it never stops the process.
    /// Absent: `alive` is ready.
    pub check: Option<Check>,
    /// THIS preset's hook scripts, run in order before EVERY raise of this
    /// preset (summon, restart, revive, preset-swap respawn — the walk re-runs
    /// each time). Ad-hoc: hooks live outside the forest — no pinning, no deps,
    /// never summary rows. Each hook execs exactly its `{cmd, args}` (expand +
    /// anchor rules as everywhere), on the process's screen between the daemon's
    /// stamped separators; a hook with `stdout_piped_to: env_bequest` has its
    /// stdout parsed as env lines and only the deltas bequeathed to the walk
    /// (they overlay the expanded, agg'ed env maps; the old
    /// `stdout_as_env_bequest: true` key still reads as the alias). Any hook
    /// failure crashes the whole raise (`pre_spawn_failed`). A preset swap
    /// swaps the liturgy.
    #[serde(default)]
    pub pre_spawn: Vec<crate::entity::HookScript>,
    /// THIS preset's postmortem hook scripts, run in order after every
    /// WITNESSED death while this preset held the slot (a crash, a
    /// kill, a healthcheck verdict — never a retire). Failure is
    /// warn-and-continue: the lifecycle state is untouched.
    /// `NECROPROC_DEATH_REASON` names the ending. A preset swap swaps
    /// the liturgy.
    #[serde(default)]
    pub postmortem: Vec<crate::entity::HookScript>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// THE PRECEDENCE PIN — the search order is the layer law flag >
    /// env > file: an explicit `--config` beats `NECROPROC_CONFIG`,
    /// the env beats the file search, and the empty string reads as
    /// unset (the file search answers, exactly as when the var never
    /// existed). The env value rides in as a parameter — the process
    /// env is never touched, so parallel tests stay honest.
    #[test]
    fn the_config_search_order_is_flag_then_env_then_the_file_defaults() {
        let env = std::ffi::OsStr::new("/env/pointed.yaml");
        assert_eq!(
            resolve_layered(Some(Path::new("/flag/set.yaml")), Some(env)),
            PathBuf::from("/flag/set.yaml"),
            "the flag beats the env"
        );
        assert_eq!(
            resolve_layered(None, Some(env)),
            PathBuf::from("/env/pointed.yaml"),
            "the env beats the file search"
        );
        assert_eq!(
            resolve_layered(None, Some(std::ffi::OsStr::new(""))),
            resolve_layered(None, None),
            "an empty env is unset — the file search answers"
        );
    }

    /// The config example, essentially verbatim.
    const EXAMPLE: &str = r#"
server:
  socket: ~/.necroproc/daemon.sock
  rows: 24
  cols: 80
  scrollback: 1000

processes:
  # Shorthand: no explicit presets => implicit "default" preset.
  - name: redis
    cmd: redis-server
    env_file: ./common.env
    env: { REDIS_ARGS: "--save 60 1000" }

  - name: api
    default_pin_preset: production
    default_dep_preset: debug
    env_file: ./api.env
    presets:
      - name: production
        cmd: node
        args: [server.js]
        cwd: ./apps/api
        env_file: ./apps/api/prod.env
        env: { PORT: "6666" }
        depends_on: [postgres, redis]
        stop_timeout: 5
        check:
          log:
            pattern: "listening on"
      - name: debug
        cmd: node
        args: [server.js, --verbose]
        depends_on: [postgres, redis]
"#;

    #[test]
    fn parses_the_shape_from_the_plan() {
        let config: Config = yaml_serde::from_str(EXAMPLE).expect("the plan's example must parse");

        let server = config.server.expect("a [server] section");
        assert_eq!(
            server.socket.as_deref(),
            Some(Path::new("~/.necroproc/daemon.sock"))
        );
        assert_eq!(server.rows, Some(24));
        assert_eq!(server.cols, Some(80));
        assert_eq!(server.scrollback, Some(1000));

        let [redis, api] = config.processes.as_slice() else {
            panic!("expected exactly two processes");
        };
        assert_eq!(redis.name, "redis");
        assert_eq!(redis.cmd.as_deref(), Some("redis-server"));
        assert_eq!(
            redis.env.get("REDIS_ARGS").map(String::as_str),
            Some("--save 60 1000")
        );

        assert_eq!(api.name, "api");
        assert_eq!(api.default_pin_preset.as_deref(), Some("production"));
        assert_eq!(api.default_dep_preset.as_deref(), Some("debug"));
        assert_eq!(api.cmd, None, "api uses explicit presets, no shorthand");

        let [production, debug] = api.presets.as_slice() else {
            panic!("expected exactly two presets");
        };
        assert_eq!(production.cwd.as_deref(), Some(Path::new("./apps/api")));
        assert_eq!(production.env.get("PORT").map(String::as_str), Some("6666"));
        assert_eq!(production.depends_on, ["postgres", "redis"]);
        assert_eq!(
            production.stop_timeout,
            Some(Duration::from_secs(5)),
            "the bare number is SECONDS — the non-breaking form"
        );
        assert_eq!(debug.args, ["server.js", "--verbose"]);
        assert_eq!(debug.stop_timeout, None, "unset stop_timeout stays unset");
        // The check union: the preset's readiness check parses into
        // its method key; the variant without one stays None.
        assert_eq!(
            production.check,
            Some(crate::entity::Check::Log {
                pattern: "listening on".to_string(),
                timeout: None,
            }),
            "the log watch is the union's first variant"
        );
        assert_eq!(debug.check, None, "the implicit default: alive is ready");
    }

    #[test]
    fn a_humanized_stop_timeout_parses_and_emits_humanized() {
        // The vocabulary's BOTH forms on one field: the humanized
        // string parses to the Duration, and the EMISSION is always
        // the humanized form — even for a bare-seconds input (the
        // wire speaks one form; the bare number stays input-only).
        let config: Config = yaml_serde::from_str(
            "processes:\n  - name: api\n    cmd: api\n    stop_timeout: \"2m\"\n",
        )
        .expect("the humanized form parses");
        let process = &config.processes[0];
        assert_eq!(process.stop_timeout, Some(Duration::from_secs(120)));

        let config: Config =
            yaml_serde::from_str("processes:\n  - name: api\n    cmd: api\n    stop_timeout: 5\n")
                .expect("the bare form parses");
        assert_eq!(
            serde_json::to_value(&config.processes[0]).expect("the config serializes")["stop_timeout"],
            serde_json::json!("5s"),
            "the emission is the humanized string"
        );
    }

    #[test]
    fn a_hook_timeout_speaks_bare_and_humanized_as_one_value() {
        // The hook's own `timeout` rides the same duration vocabulary:
        // bare seconds and the humanized string parse to ONE value,
        // and the emission is the humanized form either way.
        let bare: Config = yaml_serde::from_str(
            "processes:\n  - name: api\n    cmd: api\n    pre_spawn:\n      - cmd: x\n        timeout: 2\n",
        )
        .expect("the bare form parses");
        let humanized: Config = yaml_serde::from_str(
            "processes:\n  - name: api\n    cmd: api\n    pre_spawn:\n      - cmd: x\n        timeout: \"2s\"\n",
        )
        .expect("the humanized form parses");
        assert_eq!(
            bare.processes[0].pre_spawn[0].timeout, humanized.processes[0].pre_spawn[0].timeout,
            "both forms parse to the same Duration"
        );
        assert_eq!(
            serde_json::to_value(&bare.processes[0].pre_spawn[0]).expect("the hook serializes")["timeout"],
            serde_json::json!("2s"),
            "the emission is the humanized string"
        );
    }

    #[test]
    fn rejects_unknown_fields() {
        let result = yaml_serde::from_str::<Config>("proceses: []");
        assert!(result.is_err(), "typo'd keys must not parse silently");
    }

    /// The check union is externally tagged: one method key under
    /// `check:` — a typo'd METHOD or an unknown field inside the
    /// method must refuse, not parse into silence.
    #[test]
    fn rejects_an_unknown_check_method_or_field() {
        let bad_method = "processes:\n  - name: api\n    cmd: top\n    check:\n      grep: x\n";
        assert!(
            yaml_serde::from_str::<Config>(bad_method).is_err(),
            "no such method key"
        );
        let bad_field =
            "processes:\n  - name: api\n    cmd: top\n    check:\n      log:\n        regex: x\n";
        assert!(
            yaml_serde::from_str::<Config>(bad_field).is_err(),
            "the log watch takes a pattern, not a regex"
        );
        // The edge-triggered refusal: `log` is a line said once — a
        // `frequency` on it means nothing, and the payload struct's
        // deny_unknown_fields refuses it (the probe variants join
        // the continuous club; log never does).
        let frequency_on_log = "processes:\n  - name: api\n    cmd: top\n    check:\n      log:\n        pattern: ready\n        frequency: \"1s\"\n";
        assert!(
            yaml_serde::from_str::<Config>(frequency_on_log).is_err(),
            "a frequency on an edge-triggered check is config that means nothing"
        );
        // THE NESTED SURVIVAL PAYLOAD REFUSES, CLEANLY AND FAST: the
        // survival method's payload is the window ITSELF (a scalar —
        // `timeout: "3s"`), not a map; the schema's first cut
        // double-wrapped the arm and nudged authors into
        // `timeout: {timeout: "3s"}` — config that means nothing,
        // refused with the duration expectation named (the parser
        // never hangs — the error is immediate).
        let nested_survival = "processes:\n  - name: api\n    cmd: top\n    check:\n      timeout:\n        timeout: \"3s\"\n";
        let err = yaml_serde::from_str::<Config>(nested_survival)
            .expect_err("the nested survival payload must refuse");
        assert!(
            err.to_string().contains("a duration"),
            "the refusal names the duration expectation: {err}"
        );
    }

    #[test]
    fn rejects_a_process_without_a_name() {
        let result = yaml_serde::from_str::<Config>("processes:\n  - cmd: top\n");
        assert!(result.is_err(), "name is the process identity");
    }

    #[test]
    fn rejects_a_preset_without_a_cmd() {
        let result = yaml_serde::from_str::<Config>(
            "processes:\n  - name: api\n    presets:\n      - name: only\n",
        );
        assert!(result.is_err(), "a preset owns its spawn instruction");
    }

    #[test]
    fn an_empty_config_is_valid() {
        let config: Config = yaml_serde::from_str("{}").expect("an empty config parses");
        assert!(config.server.is_none());
        assert!(config.processes.is_empty());
    }

    #[test]
    fn load_reports_a_missing_file_as_a_read_error() {
        let err = load(Path::new("/nonexistent/necroproc.yaml")).unwrap_err();
        assert!(matches!(err, ConfigError::Read { .. }));
    }

    #[test]
    fn load_round_trips_a_file() {
        let path =
            std::env::temp_dir().join(format!("necroproc-config-{}.yaml", std::process::id()));
        std::fs::write(&path, EXAMPLE).expect("write the temp config");
        let loaded = load(&path).expect("load the temp config");
        assert_eq!(loaded.config.processes.len(), 2);
        assert_eq!(loaded.dir, path.parent().expect("temp file has a parent"));
        std::fs::remove_file(&path).ok();
    }

    /// The pre-flight's law, both directions: a bootable file passes,
    /// and every catalog fault a boot would die on is the verdict —
    /// the same pipeline, the same refusals.
    #[test]
    fn the_boot_pipeline_passes_a_bootable_file_and_judges_the_faults() {
        let dir = std::env::temp_dir().join(format!("necroproc-bootpipe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");

        let good = dir.join("good.yaml");
        std::fs::write(
            &good,
            "server:\n  rows: 24\n  cols: 80\n\nprocesses:\n  - name: web\n    cmd: /bin/true\n",
        )
        .expect("write the good config");
        boot_pipeline(&good).expect("a bootable file passes the pipeline");

        let duplicate = dir.join("duplicate.yaml");
        std::fs::write(
            &duplicate,
            "processes:\n  - name: web\n    cmd: /bin/true\n  - name: web\n    cmd: /bin/true\n",
        )
        .expect("write the duplicate catalog");
        let err = boot_pipeline(&duplicate).expect_err("a duplicate name is a boot fault");
        assert!(
            err.to_string().contains("is already defined in"),
            "the verdict names the prior file: {err}"
        );

        let zero = dir.join("zero.yaml");
        std::fs::write(
            &zero,
            "server:\n  rows: 0\n  cols: 80\n\nprocesses:\n  - name: web\n    cmd: /bin/true\n",
        )
        .expect("write the zero geometry");
        let err = boot_pipeline(&zero).expect_err("a zero setting is a boot fault");
        assert!(
            err.to_string().contains("`server.rows` must be at least 1"),
            "the verdict names the setting: {err}"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    /// The seed the summon's never-found verdict teaches is REAL: the
    /// one-line `processes: []` file passes the boot pipeline — the
    /// message's copy-pasteable instruction boots a daemon, defaults
    /// and all (no `[server]` section is the home-anchored default
    /// socket, the same one the client probed).
    #[test]
    fn the_seed_the_summon_teaches_boots() {
        let dir = std::env::temp_dir().join(format!("necroproc-seed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let seed = dir.join("necroproc.yaml");
        std::fs::write(&seed, "processes: []\n").expect("write the seed");
        boot_pipeline(&seed).expect("the taught seed boots");
        std::fs::remove_dir_all(&dir).ok();
    }
}
