//! Raw `necroproc.yaml` DTOs — serde + schemars derives. The doc
//! comments on the DTOs become schema descriptions in the emitted JSON
//! Schema, so they are written for config authors, not for this codebase.
//! Submodules: `env` (process env resolution — the layers, the
//! `env_whitelist` gate, the `strip_env_prefixes` cut), `expand` (the
//! inline `$VAR` resolver), `normalize` (validation + mapping →
//! `entity::ProcessInstruction`), and `schema` (the emitted JSON
//! Schema).

mod compose;
mod deprecate;
pub mod task;
// `pub(crate)`: the serde attribute paths on `entity::instruction`'s
// hook structs (`crate::config::env::one_or_many`) resolve through it.
pub(crate) mod env;
mod expand;
mod normalize;
pub(crate) mod schema;
mod server_env;

pub use compose::Loaded;
pub use compose::load;
pub use compose::parse_loaded;
pub use deprecate::Deprecation;
pub use env::EnvFile;
pub use env::EnvFileError;
pub use env::EnvFilters;
pub use env::EnvMap;
pub use env::ParsedEnvLayers;
pub use env::cut_env_prefix;
pub(crate) use env::decode_value;
pub use env::parse_env_file;
pub use env::read_env_file;
pub use env::resolve_env;
pub use env::schema_env_map;
pub use env::schema_env_whitelist;
pub use env::strip_delivered_env;
pub use expand::MissingVar;
pub use expand::expand;
pub use normalize::ResolvedConfig;
pub use normalize::ResolvedProcess;
pub(crate) use normalize::cyclic_marks;
pub use normalize::normalize;
pub(crate) use normalize::resolve_path as anchor_path;
pub use schema::schema_json;
pub use schema::write_schema;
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
pub mod setting;

pub use client::ClientTarget;
pub use client::read_client_glyphs;
pub use client::read_client_ring_capacity;
pub use client::read_client_skip_intro;
pub use client::read_client_theme;
pub use client::read_integration_herdr_app_enabled;
pub use client::read_integration_herdr_enabled;
pub use client::read_ui_glyphs;
pub use client::read_ui_ring_capacity;
pub use client::read_ui_skip_intro;
pub use client::read_ui_theme;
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

/// The grimoire: daemon settings and process definitions.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Flat daemon settings. Overridable via `NECROPROC_*` env vars; CLI flags win last.
    pub server: Option<Server>,
    /// The processes the daemon can raise.
    #[serde(default)]
    pub processes: Vec<Process>,
    /// Short-lived commands run on demand with `necroproc exec`.
    #[serde(default)]
    pub tasks: Vec<task::Task>,
    /// Other config files composed beneath this one — each path names a
    /// config file whose `processes` join the catalog, recursively.
    /// Relative paths anchor against THIS file's own directory; `~`
    /// expands; `$` refuses (literal paths, no env expansion). Each
    /// file composes once, so cycles break free silently. `server`,
    /// `ui` and `integration` are root-only sections — an included
    /// file declaring any of them refuses. A process's `depends_on`
    /// may only name processes declared in its own file or in a file
    /// that file includes.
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
    /// Client integration settings. The daemon validates this section
    /// but never acts on it — the clients that opt in read it
    /// themselves.
    pub integration: Option<Integration>,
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

/// Where the TUI's boot mode comes from — the `[ui.theme]` section's
/// source leaf. A client-only presentation vocabulary: the daemon
/// validates the value but never renders with it. The layer chain —
/// `NECROPROC_THEME_DEFAULT` env > this setting > the dark default —
/// and `system` asks the operating system's appearance once at boot
/// (unreadable machine or unspecified answer reads dark; detection
/// never fails a boot).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum DefaultMode {
    /// Derive the boot mode from the operating system's appearance.
    System,
    /// Boot into the light mode.
    Light,
    /// Boot into the dark mode — the whole chain's fallback.
    #[default]
    Dark,
}

/// Client presentation preferences (the `[ui]` section).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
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
    /// The per-mode theme names (the `[ui.theme]` sub-section): the
    /// boot's mode source (`default` — `system`, `light` or `dark`)
    /// and the light and dark modes' theme names each. The TUI reads
    /// the section at boot, and the setting file's live ear re-applies
    /// it mid-session; a name off the theme roster reads the mode's
    /// default (a cosmetic preference never fails a client). The
    /// daemon validates the structure but never renders with it.
    pub theme: Option<UiTheme>,
}

/// The per-mode theme selections (the `[ui.theme]` sub-section).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UiTheme {
    /// Where the boot's mode comes from: `system` derives it from the
    /// operating system's appearance (asked at boot and re-asked by
    /// the setting file's ear — an unreadable machine boots dark),
    /// `light` and `dark` pin it. The `NECROPROC_THEME_DEFAULT` env
    /// var overrides this. Absent reads the dark default.
    pub default: Option<DefaultMode>,
    /// The light mode's theme: a theme name from the TUI's light
    /// roster. Unknown or absent reads the light mode's default.
    pub light: Option<String>,
    /// The dark mode's theme: a theme name from the TUI's dark
    /// roster. Unknown or absent reads the dark mode's default (the
    /// boot's own face).
    pub dark: Option<String>,
}

/// Client integration settings (the `[integration]` section).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Integration {
    /// The Herdr integration: the TUI reports itself an agent into
    /// the Herdr pane it runs inside, so a Herdr sidebar row breathes
    /// with the process forest — working while anything lives,
    /// blocked while anything needs a hand, idle at rest. Defaults to
    /// false (absent reads disabled). Read fresh at every poll — a
    /// config apply flips it without restarting anything; outside a
    /// Herdr pane the integration is a silent no-op.
    pub herdr: Option<Herdr>,
}

/// The Herdr pane integration (the `[integration.herdr]` sub-section).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Herdr {
    /// Report the TUI's process forest to Herdr as an agent: the
    /// rolled-up state (`idle` / `working` / `blocked`) rides the
    /// pane's agent slot, a short summary phrase rides the pane's
    /// metadata, and quitting releases both. Defaults to false
    /// (absent reads disabled). The pane environment Herdr hands the
    /// TUI must be present too — enabled outside a pane, nothing
    /// reports.
    pub enabled: Option<bool>,
    /// The Herdr App door: the same forest spoken as OSC 7501 (the
    /// Program Status Protocol) into the terminal, for herdr-core's
    /// App. Independent of `enabled` — either door opens alone, or
    /// both together (a nested terminal fans out to both). Defaults
    /// to false (absent reads disabled). The `HC_TERMINAL_ID`
    /// environment herdr-core hands the terminal must be present too
    /// — enabled outside a core terminal, nothing reports.
    pub app: Option<HerdrApp>,
}

/// The Herdr App integration (the `[integration.herdr.app]`
/// sub-section).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HerdrApp {
    /// Speak the forest's state as OSC 7501 into the terminal: the
    /// rolled-up word rides the protocol's states (`error` on a
    /// crash — the protocol's honest failure word), a share of the
    /// forest in motion rides `progress` while working, the summary
    /// phrase rides `msg` on the stuck reports, and the door closing
    /// mid-session says `clear` once. Defaults to false (absent
    /// reads disabled). The `HC_TERMINAL_ID` environment herdr-core
    /// hands the terminal must be present too — enabled outside a
    /// core terminal, nothing reports.
    pub enabled: Option<bool>,
}

/// Flat daemon settings (the `[server]` section).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Server {
    /// IANA time zone for daemon screen banners, e.g. `Asia/Bangkok`. Defaults to UTC.
    #[serde(
        default,
        deserialize_with = "server_env::timezone",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "String")]
    pub timezone: Option<server_env::BannerZone>,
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

/// Display policy for the daemon's process screen.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Screen {
    /// Move visible output into scrollback and home the cursor before
    /// each spawn banner. Defaults to false.
    #[serde(
        default,
        deserialize_with = "screen_flag",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "bool")]
    pub clear_on_start: Option<bool>,
    /// Preserve scrollback when the child clears the primary screen.
    /// Defaults to false, independently of clear_on_start.
    #[serde(
        default,
        deserialize_with = "screen_flag",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "bool")]
    pub preserve_scrollback: Option<bool>,
}

// Omission inherits; an explicit value (including null) must be boolean.
fn screen_flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    bool::deserialize(d).map(Some)
}

/// One process definition. Launcher fields directly on the process (`cmd`,
/// `args`, `env`, …) are the implicit `default` preset shorthand; without any
/// explicit `presets`, they are its only spawn variant.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Process {
    /// Unique process identity — clients pin, tail, and dump by it.
    pub name: String,
    /// Screen defaults for all presets, including the implicit default.
    #[serde(default)]
    pub screen: Screen,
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
    /// resolves against. Every relative path in `watches` — file or directory — resolves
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
    /// THE DELIVERY GATE (134): a list of regular expressions a
    /// delivered name must match — a name the WHOLE of which matches
    /// any pattern reaches the child's env, every other dropped.
    /// ABSENT IS EVERYTHING (a bare `env_whitelist:` is YAML's null):
    /// no gate, the map byte-for-byte what the layers resolved; `[]`
    /// is a gate admitting nothing. THE GATE SITS BETWEEN THE FILES
    /// AND THE MAPS: the inherited env, the server layer and every
    /// FILE are under the list; the `env` maps' own names, the
    /// bequeathed names and the secrets ride past it, never filtered.
    /// THE RIDE: the process-level list
    /// rides BOTH shapes — legal beside explicit presets, every
    /// preset's instruction carries it — and the union with the
    /// preset's own list governs (a name matching either arrives).
    /// The patterns compile AS THE CONFIG READS; an apply's fresh
    /// parse compiles again. The gate is a DELIVERY fact, never an
    /// expansion one: the plan, every field's expansion and the
    /// watcher read the whole env — a filtered name still feeds a
    /// `$VAR` reference, and no field refuses over a dropped one.
    /// The list sees the PREFIXED names (an
    /// `env_files` entry's `prefix` renames at load; this gate
    /// decides at delivery). Editing it is an execution change: the
    /// running attempt restarts in place.
    #[serde(
        default,
        alias = "env_filters",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(schema_with = "crate::config::schema_env_whitelist")]
    pub env_whitelist: Option<EnvFilters>,
    /// THE CUT (135): a list of literal prefixes a delivered name
    /// sheds — a name BEGINNING with a listed prefix is delivered as
    /// the REMAINDER, cut once (several listed prefixes matching one
    /// name: the longest; the list's order never matters), the
    /// remainder never re-tested, a cut leaving nothing leaving the
    /// name standing. THE ORDER: the cut rides right behind the
    /// `env_whitelist` gate — the gate reads the ORIGINAL name — and
    /// THE CUT SITS BETWEEN THE FILES AND THE MAP (ruled, like the
    /// gate): the `env` maps' own names — the process-level one and
    /// the preset's own — STAND WHOLE whatever the list says (a
    /// listed prefix is inert on them, and a cut never lands on
    /// them: a pair cut toward a declared name is dropped, the
    /// map's value standing), beside the bequest and the secrets
    /// which ride past it (the bequeathed names stand, a secret's
    /// env name stands, a born UNDECLARED name of some remainder is
    /// overwritten — the cut wins, silently). Absent and `[]` are
    /// ONE fact — no cut. THE UNION with the preset-level list
    /// governs (a prefix either names is cut). The cut is a DELIVERY
    /// fact, never an expansion one: the plan, every field's
    /// expansion and the watcher read the whole env under the
    /// ORIGINAL names (`$APP_X` in `cmd` resolves as written). The
    /// list sees the PREFIXED names (an `env_files` entry's `prefix`
    /// renames at load; this cut decides at delivery). Editing it is
    /// an execution change: the running attempt restarts in place.
    #[serde(default)]
    pub strip_env_prefixes: Vec<String>,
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
    /// THIS list ⊕ the SELECTED preset's `watches`; an unselected
    /// preset's list watches nothing. Paths are env-resolvable (inline
    /// `$VAR` / `${VAR}` references expand against the daemon env and
    /// the process's own env layers at watch time). Changes ride the
    /// `file-change` voice — reaching the raise writes no death
    /// banner or `last_death` record.
    /// Watching is robustness, not liveness: a missing path never
    /// fails the boot or a spawn — the watcher watches what exists
    /// (each path's parent directory too, so a file created later
    /// joins the watch; a tree takes one kernel watch per directory
    /// under it). Editing this field is a CONFIG SYNC:
    /// no restart; the watcher re-targets onto the fresh set.
    /// Part of the implicit `default` preset.
    #[serde(default, alias = "watchs")]
    pub watches: Vec<PathBuf>,
    /// Files and directories covered by `config seal` on macOS. Process only:
    /// every preset resolves this list like process-level `watches`, under its
    /// effective cwd. A change breaks approval without triggering a restart.
    /// A nonempty list requires owner approval like `secrets`.
    #[serde(default)]
    pub seals: Vec<PathBuf>,
    /// Process names that must be alive before this process spawns. Part of the implicit
    /// `default` preset; presets carry their own `depends_on` — edges change with preset choice.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Processes mutually exclusive with the implicit default. One declaration blocks both start orders.
    #[serde(default)]
    pub conflict_with: Vec<String>,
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
    /// Grace window between PTY Ctrl-C and SIGKILL — bare seconds (`5`)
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
    /// process (a crash, a kill, a healthcheck verdict, or a refused
    /// dependency gate after retirement). Failure is warn-and-continue:
    /// the lifecycle state is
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
    /// Plain hooks that stream output and gate a commanded restart
    /// before any stop or spawn. A failure refuses the restart.
    /// With explicit presets, declare these on the preset instead.
    #[serde(default)]
    pub on_restart: Vec<crate::entity::LifecycleHook>,
    /// Plain hooks that run when the attempt first passes its healthcheck,
    /// or immediately after spawn if there is no check. Output is buffered
    /// until the hook finishes. Failure leaves the process running.
    /// With explicit presets, declare these on the preset instead.
    #[serde(default)]
    pub on_healthy: Vec<crate::entity::LifecycleHook>,
    /// Secrets injected into THIS process's env at raise time — a
    /// list of `{name, env}` tables with optional `namespace` (default: `default`):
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
    /// Overrides the process screen settings. Omitted fields inherit.
    #[serde(default)]
    pub screen: Screen,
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
    /// resolves against. Every relative path in `watches` — file or directory — resolves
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
    /// THIS preset's own delivery gate — the process-level list's law
    /// verbatim (absent is everything, `[]` is nothing, the patterns
    /// compile as the config reads, a filtered name still feeds a
    /// `$VAR` reference, the gate sitting between the files and the
    /// maps — this preset's own `env` map rides past it), ITS
    /// OWN LIST beside the process's: THE
    /// UNION governs — a name matching either arrives, an empty list
    /// at either layer empties the union. Editing it is an execution
    /// change for the attempt running THIS preset (in place, the
    /// `config-apply` banner); another preset's raise carries its
    /// own.
    #[serde(
        default,
        alias = "env_filters",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(schema_with = "crate::config::schema_env_whitelist")]
    pub env_whitelist: Option<EnvFilters>,
    /// THIS preset's own cut — the process-level list's law verbatim
    /// (literal prefixes, the cut riding right behind the gate with
    /// the gate reading the ORIGINAL name, THE CUT SITTING BETWEEN
    /// THE FILES AND THE MAP — the `env` maps' own names standing
    /// whole, this preset's own included, a cut never landing on a
    /// declared or bequeathed name, the bequest and the secrets
    /// riding past, the longest of several matches, the remainder
    /// never re-tested, a cut leaving nothing leaving the name
    /// standing, the cut winning a born UNDECLARED name silently, a
    /// delivery fact never an expansion one), ITS OWN LIST beside the
    /// process's: THE UNION governs — a prefix either names is cut,
    /// an empty at both layers cutting nothing. Editing it is an
    /// execution change for the attempt running THIS preset (in
    /// place, the `config-apply` banner); another preset's raise
    /// carries its own.
    #[serde(default)]
    pub strip_env_prefixes: Vec<String>,
    /// THIS preset's watches paths — they join the process-level
    /// `watches` while THIS preset holds the selection (a preset swap
    /// re-targets the watcher; an unselected preset's list watches
    /// nothing). Same law as the process-level field: env-resolvable
    /// paths (this preset's own env feeds the expansion — its layers
    /// sit beneath the preset fields), cwd anchoring for every
    /// relative path — file or directory (a directory is watched
    /// whole — every file under it, any depth, a child's coming or
    /// going restarts), the `file-change` voice on a settled change,
    /// and a field edit is a config sync, never a restart.
    #[serde(default, alias = "watchs")]
    pub watches: Vec<PathBuf>,
    /// Process names that must be alive before this preset's spawn; edges change with
    /// preset choice.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Processes mutually exclusive with this preset. One declaration blocks both start orders.
    #[serde(default)]
    pub conflict_with: Vec<String>,
    /// Whether this preset is a DEFERRED dependency: when another process
    /// lists this process in `depends_on`, the parent does not wait for it
    /// before starting; instead, this preset starts only AFTER every
    /// dependee currently raising it resolves (regardless of outcome).
    /// Pinned directly, it starts immediately. A process with any preset
    /// declaring `deferred: true` cannot participate in a dependency cycle.
    #[serde(default)]
    pub deferred: bool,
    /// Grace window between PTY Ctrl-C and SIGKILL — bare seconds (`5`)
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
    /// WITNESSED death while this preset is selected (a crash, a
    /// kill, a healthcheck verdict, or a refused dependency gate
    /// after retirement). A refused swap runs the new preset's hooks. Failure is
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
    /// This preset's plain restart hooks. They stream output before
    /// any stop or spawn, and a failure refuses the commanded restart.
    #[serde(default)]
    pub on_restart: Vec<crate::entity::LifecycleHook>,
    /// This preset's plain readiness hooks. They run at the initial
    /// healthcheck pass, or immediately after spawn with no check.
    /// Output is buffered until the hook finishes. A failure leaves
    /// the process running; `failure_mode: abort` stops the hook list.
    #[serde(default)]
    pub on_healthy: Vec<crate::entity::LifecycleHook>,
    /// THIS preset's secrets — the process-level field's law at this
    /// site: `namespace` defaults to `default`. Read fresh at raise time, the last env stroke (a value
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
