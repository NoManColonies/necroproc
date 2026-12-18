//! Raw `necroproc.yaml` DTOs — serde + schemars derives. The doc
//! comments on the DTOs become schema descriptions in the emitted JSON
//! Schema, so they are written for config authors, not for this codebase.
//! Submodules: `env` (process env resolution), `expand` (the inline
//! `$VAR` resolver), and `normalize` (validation + mapping →
//! `entity::ProcessInstruction`).

mod compose;
mod deprecate;
// `pub(crate)`: the serde attribute paths on `entity::instruction`'s
// hook structs (`crate::config::env::one_or_many`) resolve through it.
pub(crate) mod env;
mod expand;
mod normalize;
mod server_env;

pub use compose::Loaded;
pub use compose::load;
pub use compose::parse_loaded;
pub use deprecate::Deprecation;
pub use env::EnvFile;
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
pub(crate) use normalize::cyclic_marks;
pub use normalize::normalize;
pub(crate) use normalize::resolve_path as anchor_path;
pub use server_env::DEFAULT_SCROLLBACK_CAPACITY;
pub use server_env::EffectiveServer;
pub use server_env::ServerLayer;
pub use server_env::apply_env_seed;
pub use server_env::current_server_layer;
pub use server_env::install_server_layer;
pub use server_env::plan_env_seed;
pub use server_env::resolve_server;
pub use server_env::resolve_server_layer;
pub use server_env::server_layer_watch_paths;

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
pub use client::read_ui_skip_intro;
pub use client::resolve_client_target;

/// The absolute directory a config path resolves against: the
/// file's parent — `.` when the path is bare — lexically absolutized.
/// The anchor for every relative path in the config (`socket`, `cwd`,
/// `env_files`) AND for the client's socket layering, so both sides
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
///
/// THE DEPRECATIONS ride the verdict: a passing pipeline returns the
/// registry's sightings beside it (`config verify` renders them, exit
/// 0); a failing one returns only its error — a broken config's fix is
/// its error, not its lint. The summon pre-flight ignores the return:
/// the exec is the message there.
pub fn boot_pipeline(path: &Path) -> Result<Vec<Deprecation>, ConfigError> {
    let home = paths::home_dir();
    let mut loaded = load(path)?;
    let deprecations = std::mem::take(&mut loaded.deprecations);
    let dir = loaded.dir.clone();
    let resolved = normalize(loaded, &home)?;
    resolve_server(resolved.server.as_ref(), &dir, &home, (None, None))?;
    Ok(deprecations)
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
    use crate::wire::DescribeResponse;
    use crate::wire::DiscardConfigResponse;
    use crate::wire::HealthFrame;
    use crate::wire::OperationEvent;
    use crate::wire::OperationKind;
    use crate::wire::OperationView;
    use crate::wire::PendingConfig;
    use crate::wire::PendingConfigResponse;
    use crate::wire::PinOutcome;
    use crate::wire::PinResponse;
    use crate::wire::PresetDescription;
    use crate::wire::ProcessDescription;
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
                "DescribeResponse",
                serde_json::to_value(schema_for!(DescribeResponse))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "ProcessDescription",
                serde_json::to_value(schema_for!(ProcessDescription))
                    .expect("schema serialization cannot fail"),
            ),
            (
                "PresetDescription",
                serde_json::to_value(schema_for!(PresetDescription))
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

        // THE DEPRECATED ALIASES, DOCUMENTED: the old keys still read
        // (translated to their new spellings), so the schema must
        // still list them — deprecated-in-favor, the descriptions
        // pointing at the new keys — or every editor flags an honest
        // old key as unknown. `stdout_as_env_bequest` is HookScript's
        // own; `env_file` is the alias on all five structs that carry
        // `env_files` — one loop, the precedent generalized (122 put
        // the list on `[server]` too).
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
        for name in ["Process", "Preset", "HookScript", "LifecycleHook", "Server"] {
            if let Some(def) = defs.get_mut(name).and_then(|def| def.as_object_mut())
                && let Some(props) = def
                    .get_mut("properties")
                    .and_then(|props| props.as_object_mut())
            {
                props.insert(
                    String::from("env_file"),
                    serde_json::json!({
                        "deprecated": true,
                        "description": "Deprecated alias: reads exactly as `env_files` with the path as its one item (a REQUIRED entry). Write the new key — the old key beside it refuses the config.",
                    }),
                );
            }
        }
        // THE TOMBSTONE (127.2): `scrollback` — a line count the engine
        // cannot promise — still parses on `[server]` and sets nothing.
        // The schema marks it deprecated with the registry row's own
        // words (`deprecate::row`), so an editor flags an honest old
        // key as deprecated, never as unknown, and the two surfaces
        // cannot drift.
        if let Some(def) = defs.get_mut("Server").and_then(|def| def.as_object_mut())
            && let Some(props) = def
                .get_mut("properties")
                .and_then(|props| props.as_object_mut())
        {
            props.insert(
                String::from("scrollback"),
                serde_json::json!({
                    "deprecated": true,
                    "description": deprecate::row("scrollback")
                        .expect("the scrollback tombstone carries its registry row"),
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
    /// Skip the terminal's boot splash — the dashboard's, `tree`'s and
    /// `tabular`'s alike. Defaults to false. The `--skip-intro` flag
    /// overrides this.
    pub skip_intro: Option<bool>,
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
    /// Scrollback history each process screen keeps — a BYTE budget.
    /// Defaults to 2 MiB. A bare number is bytes (`2097152`); the
    /// humanized spellings are `B`, `KiB`, `MiB`, `GiB`, exact case, no
    /// spaces (`"2MiB"`, `"512KiB"`); zero keeps no scrollback at all.
    /// A BUDGET, NOT A COUNT: the engine prunes history a whole page
    /// at a time (about 400 KiB) and re-wraps it at every resize, so
    /// the lines a budget holds move with the content and the width —
    /// 2 MiB is a few thousand lines on an 80-column screen and about
    /// a thousand on a 400-column one. A budget under two pages is
    /// raised to two (800 KiB of plain output) — accepted, never
    /// warned. A value that refuses fails the load, the field named.
    #[serde(
        default,
        deserialize_with = "crate::entity::bytes::deserialize_opt",
        serialize_with = "crate::entity::bytes::serialize_opt"
    )]
    #[schemars(schema_with = "crate::entity::bytes::schema_opt")]
    pub scrollback_capacity: Option<u64>,
    /// THE TOMBSTONE (127.2): the old `scrollback` key — a line count
    /// the engine cannot promise — parses here and SETS NOTHING. The
    /// section refuses unknown keys, so the field stays that an honest
    /// old file still loads; the deprecation registry teaches the new
    /// key at every sighting (the daemon's boot log, `config verify`).
    /// `NECROPROC_SCROLLBACK` reads nothing either.
    pub scrollback: Option<u32>,
    /// THE SERVER LAYER (122) — the daemon-wide env files, the rung
    /// between the daemon's inherited environment and every process's
    /// own layers. Each entry is a path or a `{path, optional, prefix}`
    /// spec, the process vocabulary's own shapes; the files are re-read
    /// FRESH at every spawn attempt, every ending walk and every
    /// watcher re-resolution (never cached). The values expand
    /// sequentially, and a value's `$PWD` reads the ROOT config file's
    /// directory — the same directory for every process, whatever file
    /// declared it; a RELATIVE path anchors there too (the section is
    /// root-only, so the anchor is always the root config's own
    /// directory). A missing REQUIRED entry or a malformed one fails
    /// the load (the boot, `config verify`, a pending parse) and,
    /// broken later, fails the walk where it stands — the attempt, the
    /// ending, the watcher's re-resolution — never the daemon;
    /// `optional: true` excuses a MISSING file alone. A settled edit
    /// to a server file is watched and HOT-RELOADS: every process's
    /// watcher re-targets, nothing restarts, the next walk reads the
    /// new bytes. THE DEPRECATED ALIAS: the old `env_file` key still
    /// reads — exactly as `env_files` with that path as its one
    /// REQUIRED item — but the old key beside the new one refuses the
    /// config; write the new key.
    #[serde(
        default,
        alias = "env_file",
        deserialize_with = "crate::config::env::one_or_many"
    )]
    pub env_files: Vec<EnvFile>,
    /// The server layer's hardcoded env vars — the map after the
    /// files, values expanding SEQUENTIALLY in declaration order
    /// against everything beneath them (the inherited environment,
    /// then each file as it loads), so a later value may reference an
    /// earlier one, and the section's values OVERWRITE inherited ones
    /// (what `[server]` names, the children receive; what it does not
    /// name survives from the daemon's own environment). A value's
    /// `$PWD` reads the root config file's directory, the section's
    /// own anchor.
    #[serde(default)]
    #[schemars(schema_with = "crate::config::env::schema_env_map")]
    pub env: EnvMap,
}

/// One process definition. Launcher fields directly on the process (`cmd`,
/// `args`, `env`, …) are the implicit `default` preset shorthand; without any
/// explicit `presets`, they are its only spawn variant.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Process {
    /// Unique process identity — clients pin, tail, and dump by it.
    pub name: String,
    /// The process's one-line summary — the describe surface's short
    /// answer to "what is this?". Prose rides verbatim: the config
    /// author's words, no escaping, no length law. THE IMPLICIT-DEFAULT
    /// SHORTHAND: without explicit `presets` this IS the implicit
    /// `default` preset's summary; beside explicit `presets` the field
    /// is the same shorthand conflict every preset-owned field speaks.
    pub summary: Option<String>,
    /// The process's longer description — the describe surface's
    /// paragraph. Prose rides verbatim, the summary's own law. THE
    /// IMPLICIT-DEFAULT SHORTHAND: without explicit `presets` this IS
    /// the implicit `default` preset's description; beside explicit
    /// `presets` the field is the same shorthand conflict every
    /// preset-owned field speaks.
    pub description: Option<String>,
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
    /// env) BEFORE the relative-path anchoring. THE LAW'S FIRST STEP OF ITS LAYER: the
    /// `cwd` expands FIRST in its layer — against the daemon env, the chain's opening
    /// (`PWD` at this config's directory, `DAEMON_PWD` at the daemon's) and, under
    /// explicit presets, the process `env` map; NEVER against this preset's own
    /// `env_files` or `env` (a `cwd` naming a variable only they define refuses the
    /// attempt, the variable named); it is the anchor every relative `env_files` entry
    /// resolves against. Every relative path in `watchs` — file or directory — resolves
    /// against this directory (undeclared, against the chain's `PWD`: the config's own
    /// directory, unless a layer above rewrote it). A `~` here expands
    /// against the home directory, written QUOTED (`cwd: "~"` — a bare `~` is YAML's
    /// null). Part of the implicit `default` preset.
    pub cwd: Option<PathBuf>,
    /// KEY=VALUE env files layered beneath the `env` map, IN ORDER —
    /// the list loads at its layer position, each file's contents
    /// joining the expansion agg as it loads (a later file's value
    /// stands over an earlier's for one key). Each entry is a path or
    /// a `{path, optional, prefix}` table; `optional: true` excuses a file
    /// that DOES NOT EXIST — the walk skips to the next entry and the
    /// attempt stands — and NOTHING ELSE: a file present but
    /// unreadable, or a malformed one, fails whatever `optional` says.
    /// An entry's `prefix` renames at load: every variable the file
    /// defines joins under prefix + its own name, and under no other
    /// — the prefix is literal.
    /// A RELATIVE path resolves against the `PWD` the chain holds at
    /// the entry's position — the `cwd` step's resolution when
    /// declared (it expands FIRST in its layer); undeclared, the
    /// chain's opening `PWD` — the config's own directory, unless a
    /// layer above wrote the variable; an absolute
    /// or `~` path resolves as written. The path's own inline `$VAR` /
    /// `${VAR}` references expand BEFORE the file's contents load — a
    /// file cannot feed its own path — and the anchor is already at
    /// hand: a relative file needs the `cwd` the step resolved, so
    /// a variable the file itself defines refuses (named). The files'
    /// VALUES expand too, in LINE order against the layers above it
    /// (the same layer's `env` map joins after, so a file value
    /// referencing a map entry refuses — named, never silently empty).
    /// Re-read fresh at every spawn attempt. THE DEPRECATED ALIAS: the
    /// old `env_file` key still reads — exactly as `env_files` with
    /// that path as its one REQUIRED item — but the old key beside the
    /// new one refuses the config; write the new key. Part of the
    /// implicit `default` preset.
    #[serde(
        default,
        alias = "env_file",
        deserialize_with = "crate::config::env::one_or_many"
    )]
    pub env_files: Vec<EnvFile>,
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
    /// config; the app restarts when it changes"). A path that IS A
    /// DIRECTORY is watched whole: every file under it, at any depth,
    /// joins the watch, and a change anywhere under it — an edit, a
    /// child's coming or going — restarts, while a no-op rewrite and
    /// an empty directory restart nothing; nothing is excluded, so a
    /// process writing into its own watched tree restart-loops. Every
    /// relative path — file or directory — anchors against the
    /// process's effective `cwd` (the declared one as the spawn
    /// resolves it; undeclared, the chain's `PWD` — the config's own
    /// directory unless a layer above wrote it). The effective set is
    /// THIS list ⊕ the SELECTED preset's `watchs`; an unselected
    /// preset's list watches nothing. Paths are env-resolvable (inline
    /// `$VAR` / `${VAR}` references expand against the daemon env and
    /// the process's own env layers at watch time). Changes ride the
    /// `file-change` voice — no death banner, no `last_death` record.
    /// Watching is robustness, not liveness: a missing path never
    /// fails the boot or a spawn — the watcher watches what exists
    /// (each path's parent directory too, so a file created later
    /// joins the watch; a tree takes one kernel watch per directory
    /// under it). Editing this field is a CONFIG SYNC:
    /// no restart; the watcher re-targets onto the fresh set.
    /// Part of the implicit `default` preset.
    #[serde(default)]
    pub watchs: Vec<PathBuf>,
    /// Process names that must be alive before this process spawns. Part of the implicit
    /// `default` preset; presets carry their own `depends_on` — edges change with preset choice.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Whether this process is a DEFERRED dependency: when another process
    /// lists it in `depends_on`, the parent does not wait for this process
    /// before starting; instead, this process starts only AFTER every
    /// dependee currently raising it resolves (regardless of outcome).
    /// Pinned directly, it starts immediately. A process with `deferred:
    /// true` cannot participate in a dependency cycle. THE
    /// IMPLICIT-DEFAULT SHORTHAND: without explicit `presets` this sets
    /// the implicit `default` preset's `deferred` flag; beside explicit
    /// `presets` the field is the same shorthand conflict every
    /// preset-owned field speaks.
    pub deferred: Option<bool>,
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
    /// Hook scripts run in order before this process's FIRST speech of
    /// a body — the birth gate (`Spawn`/`Respawn` always; an apply or
    /// preset-swap restart only when the array changed). A failure
    /// crashes the birth (`before-init-failed`). THE IMPLICIT-DEFAULT
    /// SHORTHAND: without explicit `presets` these are the implicit
    /// default preset's hooks; beside explicit `presets` the field is
    /// the same shorthand conflict every preset-owned field speaks.
    /// Plain scripts only — a stdout voice here refuses the config
    /// (the book-end hooks have no next process and no bequest).
    #[serde(default)]
    pub before_init: Vec<crate::entity::LifecycleHook>,
    /// Hook scripts run in order at this process's every banish (the
    /// ending's walk — unpin, stop, prune, the sync's removal face).
    /// Failure is warn-and-continue: the banish completes regardless.
    /// THE IMPLICIT-DEFAULT SHORTHAND: without explicit `presets`
    /// these are the implicit default preset's hooks; beside explicit
    /// `presets` the field is the same shorthand conflict every
    /// preset-owned field speaks. Plain scripts only — a stdout voice
    /// here refuses the config.
    #[serde(default)]
    pub post_cleanup: Vec<crate::entity::LifecycleHook>,
    /// Secrets injected into THIS process's env at raise time — a
    /// list of `{name, env}` tables (`crate::entity::SecretRef`):
    /// `name` selects the value in the OS keychain (`necroproc
    /// secret create` stores it), `env` names the variable it
    /// arrives as. THE LAST STROKE: read fresh at every raise, after
    /// every layer and the hooks' env bequests, right before the
    /// exec — a value wins a duplicate silently and is never an
    /// expansion base (a field naming its variable refuses the
    /// attempt, the variable named). A name the keychain does not
    /// hold refuses the raise. Never cached: a rotated value is
    /// picked up by the next raise. ISOLATED AT ITS SITE: the hooks'
    /// secrets are their own — a hook sees only what IT declares.
    /// THE IMPLICIT-DEFAULT SHORTHAND: without explicit `presets`
    /// this is the implicit default preset's list; beside explicit
    /// `presets` the field is the same shorthand conflict every
    /// preset-owned field speaks. Part of the implicit `default`
    /// preset.
    #[serde(default)]
    pub secrets: Vec<crate::entity::SecretRef>,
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
    /// THIS preset's one-line summary — the describe surface's short
    /// answer for this variant. Prose rides verbatim: the config
    /// author's words, no escaping, no length law. Absent: the variant
    /// speaks through its launcher alone.
    pub summary: Option<String>,
    /// THIS preset's longer description — the describe surface's
    /// paragraph for this variant. Prose rides verbatim, the summary's
    /// own law.
    pub description: Option<String>,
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
    /// env) BEFORE the relative-path anchoring. THE LAW'S FIRST STEP OF ITS LAYER: the
    /// preset's `cwd` expands AFTER the process `env` map (against the daemon env, the
    /// chain's opening and that map), NEVER against this preset's own `env_files` or
    /// `env` (a `cwd` naming a variable only they define refuses the attempt, the
    /// variable named); it is the anchor every relative `env_files` entry of the walk
    /// resolves against. Every relative path in `watchs` — file or directory — resolves
    /// against this directory (undeclared, against the chain's `PWD`: the config's own
    /// directory unless a layer above wrote it). A `~` here expands against the home
    /// directory, written QUOTED (`cwd: "~"` — a bare `~` is YAML's null).
    pub cwd: Option<PathBuf>,
    /// KEY=VALUE env files layered beneath the `env` map, IN ORDER —
    /// the list loads at its layer position, each file's contents
    /// joining the expansion agg as it loads (a later file's value
    /// stands over an earlier's for one key). Each entry is a path or
    /// a `{path, optional, prefix}` table; `optional: true` excuses a file
    /// that DOES NOT EXIST — the walk skips to the next entry and the
    /// attempt stands — and NOTHING ELSE: a file present but
    /// unreadable, or a malformed one, fails whatever `optional` says.
    /// An entry's `prefix` renames at load: every variable the file
    /// defines joins under prefix + its own name, and under no other
    /// — the prefix is literal.
    /// A RELATIVE path resolves against the `PWD` the chain holds at
    /// the entry's position — THIS preset's resolution when its
    /// `cwd` is declared (the step expands after the process `env`
    /// map); undeclared, the chain's `PWD` — the config's own
    /// directory unless a layer above wrote the variable; an
    /// absolute or `~` path resolves as written. The path's own inline
    /// `$VAR` / `${VAR}` references expand BEFORE the file's contents
    /// load — a file cannot feed its own path — and the anchor is
    /// already at hand: a relative file needs the `cwd` the step
    /// resolved, so a variable the file itself defines refuses
    /// (named). The files'
    /// VALUES expand too, in LINE order against the layers above it
    /// (the same layer's `env` map joins after, so a file value
    /// referencing a map entry refuses — named, never silently empty).
    /// Re-read fresh at every spawn attempt. THE DEPRECATED ALIAS: the
    /// old `env_file` key still reads — exactly as `env_files` with
    /// that path as its one REQUIRED item — but the old key beside the
    /// new one refuses the config; write the new key.
    #[serde(
        default,
        alias = "env_file",
        deserialize_with = "crate::config::env::one_or_many"
    )]
    pub env_files: Vec<EnvFile>,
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
    /// sit beneath the preset fields), cwd anchoring for every
    /// relative path — file or directory (a directory is watched
    /// whole — every file under it, any depth, a child's coming or
    /// going restarts), the `file-change` voice on a settled change,
    /// and a field edit is a config sync, never a restart.
    #[serde(default)]
    pub watchs: Vec<PathBuf>,
    /// Process names that must be alive before this preset's spawn; edges change with
    /// preset choice.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Whether this preset is a DEFERRED dependency: when another process
    /// lists this process in `depends_on`, the parent does not wait for it
    /// before starting; instead, this preset starts only AFTER every
    /// dependee currently raising it resolves (regardless of outcome).
    /// Pinned directly, it starts immediately. A process with any preset
    /// declaring `deferred: true` cannot participate in a dependency cycle.
    #[serde(default)]
    pub deferred: bool,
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
    /// THIS preset's `before_init` hooks — the birth gate: the body's
    /// init speech inside the raise, before the `pre_spawn` stage, on
    /// the birth voices (a `Spawn`/`Respawn` always; an apply or
    /// preset-swap restart only when this array differs from the
    /// birth capture's). A failure crashes the whole birth
    /// (`before-init-failed`). Plain scripts only — the screen voice
    /// is a book-end hook's only voice, and a stdout key here refuses
    /// the config (nothing follows a book-end to pipe to).
    #[serde(default)]
    pub before_init: Vec<crate::entity::LifecycleHook>,
    /// THIS preset's `post_cleanup` hooks — the ending's walk, riding
    /// every banish of this preset's attempts (after the postmortem
    /// on a witnessed kill, alone on a quiet corpse-banish; the sync's
    /// in-place restart never reaches it). Failure is warn-and-
    /// continue: the banish completes regardless. Plain scripts only —
    /// a stdout key here refuses the config.
    #[serde(default)]
    pub post_cleanup: Vec<crate::entity::LifecycleHook>,
    /// THIS preset's secrets — the process-level field's law at this
    /// site: read fresh at raise time, the last env stroke (a value
    /// wins a duplicate silently, never an expansion base), a
    /// missing name refusing the raise, nothing cached. ISOLATED AT
    /// ITS SITE: the process-level list — the shorthand's — never
    /// merges into a preset's; only THIS list reaches THIS preset's
    /// command. A preset swap swaps the list; an edit restarts the
    /// running attempt in place.
    #[serde(default)]
    pub secrets: Vec<crate::entity::SecretRef>,
}

#[cfg(test)]
mod tests;
