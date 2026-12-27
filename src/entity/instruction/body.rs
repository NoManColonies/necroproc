//! The instruction's body: the RAW env and watches layers, the hook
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

/// Where a hook's captured stdout goes. The hook's stderr is always
/// the debugging channel — this names the stdout's fate alone.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum StdoutPipe {
    /// The screen (the default): both channels echo between the
    /// hook's separators and nothing is parsed — today's plain
    /// script, byte-for-byte.
    #[default]
    Screen,
    /// The next process's stdin: the hook's captured stdout pipes to
    /// the NEXT pre-spawn hook — or, when the hook is the walk's
    /// last, to the MAIN COMMAND as the whole of its stdin: a pipe
    /// closed behind the bytes (a real EOF, nothing echoed). A
    /// successful piping hook's stdout is
    /// CONSUMED, not echoed; a failed hook echoes both channels
    /// regardless (failures are self-debugging, and the raise crashes
    /// before any next process could read). PRE-SPAWN ONLY: a
    /// postmortem hook with `stdin` refuses the config at load —
    /// nothing follows a dead child.
    Stdin,
    /// The env bequest: the hook's stdout is consumed as protocol
    /// (env lines: plain `KEY=VALUE` or `export KEY=VALUE`), diffed
    /// against the env the hook was sent, and only the DELTAS
    /// bequeathed to the walk.
    EnvBequest,
}

/// What one hook's failure does to the walk it rides — the shared
/// vocabulary of BOTH hook structs ([`HookScript`] and
/// [`LifecycleHook`]), consulted only in the postmortem and
/// post_cleanup walks (the walks that continue past a failure).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum HookFailureMode {
    /// The failure banner lands and the walk continues to the next
    /// hook — today's law, byte-for-byte.
    #[default]
    Ignored,
    /// The failure banner lands (failures stay self-debugging), then
    /// ONE walk-abort separator speaks and the remaining hooks never
    /// do — their separators never appear. PER WALK: an aborted
    /// postmortem leaves the post_cleanup walk fully intact; an
    /// aborted post_cleanup stops only the hook list — the ending
    /// itself (the selection clear, the `Banished` write, the deps
    /// release) proceeds unconditionally, the ending cannot be
    /// blocked by its own cleanup. PER HOOK: the mode is per-hook
    /// configuration; each failure consults only the FAILED hook's
    /// mode.
    Abort,
}

/// The RAW env layers an instruction carries — file paths stay
/// unresolved-on-purpose (config vocabulary, `$VAR` left for spawn
/// time) so every spawn attempt re-reads them fresh AND re-expands
/// them (`crate::config::expand`); [`crate::config::env::resolve_env`]
/// merges them at spawn time. The env-resolving law (120) walks them
/// THE SHAPE'S OWN ORDER — the shorthand (Law 1): the `cwd` expands
/// FIRST, against the daemon env alone; then these layers in
/// `process_env_files`, `process_env` order, each joining the agg as
/// it loads. Under explicit presets (Law 3): the process `env` map
/// opens the walk, the `cwd` expands against it, and the process
/// files/map slots stand EMPTY (the shorthand's alone — a top-level
/// `env_files` beside presets is refused; the shared file is the
/// first entry of each preset's list) — then the preset layers load
/// in `preset_env_files`, `preset_env` order, the preset's own env
/// feeding its own preset's fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnvLayers {
    /// KEY=VALUE files at process level — AS WRITTEN in the config
    /// (relative and `$VAR` forms intact), re-expanded + re-read fresh
    /// at every spawn. BOTH SHAPES CARRY IT (122, rule 4 fallen): the
    /// list loads IN ORDER at its layer's head — the shorthand's right
    /// after the `cwd` step, the preset shape's BEFORE the process
    /// `env` map (files before maps, rule 2's letter) — each entry's
    /// PATH expanding against the agg at its own position, each file's
    /// values joining as it loads (a later file's value stands over an
    /// earlier's for one key). THE ANCHOR, one law for both shapes: a
    /// relative entry resolves against the `PWD` the chain holds at
    /// its position — the `cwd` step's resolution under the
    /// shorthand; under presets (no `cwd` of the process's own) the
    /// second stroke's `PWD`, the DECLARING file's directory. Each
    /// entry carries its own `optional` posture (119).
    pub process_env_files: Vec<crate::config::EnvFile>,
    /// Hardcoded process-level env. THE SHAPE SEATS IT: the
    /// shorthand's layer — it joins right after the process files, its
    /// values expanding SEQUENTIALLY in declaration order; under
    /// explicit presets it follows the process files (the map after
    /// them, before the `cwd` step, so the preset's `cwd` may name its
    /// variables).
    pub process_env: EnvMap,
    /// KEY=VALUE files at preset level — AS WRITTEN, re-expanded +
    /// re-read fresh at every spawn. Each entry's path expands against
    /// everything beneath it (daemon + process layers), the list
    /// loading IN ORDER at its own position. Each entry carries its
    /// own `optional` posture (119).
    pub preset_env_files: Vec<crate::config::EnvFile>,
    /// Hardcoded preset-level env — highest precedence of all layers,
    /// and the last to join the expansion agg: a preset's own env
    /// feeds that preset's launcher fields. Its values expand
    /// SEQUENTIALLY in declaration order as the layer joins.
    pub preset_env: EnvMap,
    /// THE DELIVERY GATE (134) at process level — the config's
    /// `env_whitelist` list, its patterns ALREADY COMPILED (the compile
    /// rides the DTO: done as the config read; nothing compiles at a
    /// delivery). Rides BOTH shapes: every preset's instruction
    /// carries the process-level list. THE GATE SITS BETWEEN THE
    /// FILES AND THE MAPS (ruled): the `env` maps' own names — this
    /// struct's `process_env` and `preset_env` — stand beside the
    /// bequeathed names, never filtered; the inherited env, the
    /// server layer and every FILE are under the list. A
    /// delivery-gate fact only — the plan, every field's expansion
    /// and the watcher read the whole env.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_env_whitelist: Option<crate::config::EnvFilters>,
    /// The gate at preset level — THIS preset's own list; the union
    /// with the process-level list governs (a name matching either
    /// arrives). The implicit `default`'s slot is empty (the
    /// `env_files` law).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset_env_whitelist: Option<crate::config::EnvFilters>,
    /// THE CUT (135) at process level — the config's
    /// `strip_env_prefixes` list, literal prefixes, nothing compiled.
    /// Rides BOTH shapes: every preset's instruction carries the
    /// process-level list. THE ORDER: the cut rides right behind the
    /// gate — the gate reads the ORIGINAL name — and before the
    /// bequest and the secrets, which ride past it uncut (the
    /// bequeathed names stand) — AND THE `env` MAPS' OWN NAMES STAND
    /// WHOLE (ruled: the cut sits between the files and the map, the
    /// gate's own seat — it never touches this struct's `process_env`
    /// and `preset_env`, and a cut pair cut toward one of their names
    /// is dropped). A delivery-gate fact only — the plan,
    /// every field's expansion and the watcher read the whole env
    /// under the ORIGINAL names.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub process_strip_env_prefixes: Vec<String>,
    /// The cut at preset level — THIS preset's own list; the union
    /// with the process-level list governs (a prefix either names is
    /// cut). The implicit `default`'s slot is empty (the `env_files`
    /// law).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub preset_strip_env_prefixes: Vec<String>,
}

/// A secret reference: the keychain name to load and the env var to
/// inject the value as — both required, carried AS WRITTEN. The VALUE
/// is never config vocabulary: it is read from the OS keychain at
/// raise time (the spawn's last stroke) and nowhere earlier, entering
/// no map of ours — never an expansion base, never a log line, never
/// the wire, never cached between reads. Carried by the process and
/// preset `secrets` lists and by the hooks' own (`pre_spawn` /
/// `before_init` only — a teardown hook declaring the field refuses
/// the config at load).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SecretRef {
    /// Vault namespace. Omit for `default`; an empty namespace is invalid.
    #[serde(default = "crate::secret::default_namespace")]
    pub namespace: String,
    /// The secret's name in the OS keychain, under necroproc's one
    /// service name — what `necroproc secret create` stores and
    /// `necroproc secret list` enumerates. Required; empty refuses
    /// the config at load, and a name the keychain does not hold
    /// refuses the raise.
    pub name: String,
    /// The env var the value is injected as. THE LAST ENV STROKE: it
    /// wins a duplicate silently and is never an expansion base (a
    /// field naming it refuses `MissingVar`, the variable named — the
    /// variable joins no agg). The reserved names (`PWD`,
    /// `DAEMON_PWD`, the `NECROPROC_*` facts) refuse at load. Empty
    /// refuses the config at load.
    pub env: String,
}

/// A hook script for task `before_init`, process `pre_spawn`, or
/// process `postmortem`. It runs on the command's screen between the
/// daemon's stamped separators. Ad-hoc by ruling: hooks live OUTSIDE
/// the forest — no pinning, no deps, never summary rows. The launcher
/// fields are config vocabulary exactly like the main command's
/// (inline `$VAR` references expand at run time, `$$` escapes;
/// relative paths anchor against the config dir), carried AS WRITTEN
/// on the instruction.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, schemars::JsonSchema)]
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
    /// Working directory for this hook; a RELATIVE result anchors at
    /// the `PWD` the hook INHERITS — the process's effective directory
    /// — never the config dir. THE HOOK LAYER'S FIRST STEP: this
    /// `cwd` expands at the layer's head — against the spawn-time base,
    /// the deltas and the context vars, never against this hook's own
    /// `env_files` or `env` (naming a variable only they define refuses,
    /// the variable named) — and, when declared, rewrites `PWD` so the
    /// hook's own `$PWD` reads THIS directory. Absent: the hook runs
    /// where the chain's `PWD` points — the process's effective cwd.
    /// A RELATIVE `env_files` entry of this hook resolves against the
    /// hook's EFFECTIVE cwd — this resolved directory, else the
    /// process's (the chain's `PWD`).
    pub cwd: Option<PathBuf>,
    /// KEY=VALUE env files layered beneath this hook's `env` map —
    /// file then map, map wins (the main command's own convention),
    /// the list loading IN ORDER (a later file's value stands over an
    /// earlier's for one key). Each entry is a path or a
    /// `{path, optional, prefix}` table; `optional: true` excuses a file that
    /// does not exist (nothing else). An entry's `prefix` renames at
    /// load: every variable the file defines joins under prefix + its
    /// own name, and under no other — the prefix is literal. A
    /// RELATIVE path resolves against
    /// the hook's effective `cwd` (its declared one, else the
    /// process's — the chain's `PWD`); an
    /// absolute or `~` path resolves as written. The path's inline
    /// `$VAR` / `${VAR}` references expand before the file's contents
    /// load. Shapes THIS hook's execution only. THE DEPRECATED ALIAS:
    /// the old `env_file` key still reads — exactly as `env_files`
    /// with that path as its one REQUIRED item — but the old key
    /// beside the new one refuses the config; write the new key.
    #[serde(
        default,
        alias = "env_file",
        deserialize_with = "crate::config::env::one_or_many"
    )]
    pub env_files: Vec<crate::config::EnvFile>,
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
    /// Where this hook's captured STDOUT goes — `screen` (the
    /// default), `stdin` (piped to the next process's stdin), or
    /// `env_bequest` (parsed as the env protocol). On the walk's LAST
    /// hook, `stdin` makes the bytes the main command's whole stdin: a
    /// pipe closed behind them, with a real EOF. The hook's stderr
    /// stays the debugging channel in every voice. THE DEPRECATED
    /// ALIAS: the old `stdout_as_env_bequest: true` key still reads —
    /// exactly as `stdout_piped_to: env_bequest` — but the old key
    /// beside the new one refuses the config (the new key subsumes
    /// it); write the new key.
    #[serde(default)]
    pub stdout_piped_to: StdoutPipe,
    /// What THIS hook's own failure does to the walk it rides —
    /// consulted only in the postmortem and post_cleanup walks (the
    /// walks that continue past a failure). `ignored` (the default)
    /// is today's law: the failure banner lands and the walk goes on;
    /// `abort` lands the failure banner (failures stay
    /// self-debugging), speaks one walk-abort separator
    /// (`postmortem aborted (#N)`), and the remaining hooks never
    /// speak. INERT on the pre-spawn walk: its failure law is
    /// crash-the-raise — nothing continues past it, so there is
    /// nothing here to govern. An ok exit never consults; a build
    /// failure (the hook never ran) never consults.
    #[serde(default)]
    pub failure_mode: HookFailureMode,
    /// The secrets THIS hook loads itself — a list of [`SecretRef`]
    /// tables (`name` in the keychain, `env` the var to inject the
    /// value as). Read fresh at the hook's own spawn and handed
    /// straight to its env, the value dropped at once: nothing
    /// cached, no value in any map of ours. ISOLATED AT ITS SITE: the
    /// process's secrets never reach a hook, and this hook's never
    /// reach another. TEARDOWN REFUSES: a `postmortem` entry carrying
    /// any refuses the config at load.
    #[serde(default)]
    pub secrets: Vec<SecretRef>,
    /// THIS hook's own delivery gate — the process-level list's law
    /// verbatim (absent is everything, `[]` is nothing, the patterns
    /// compile as the config reads), ITS OWN LIST: the process's
    /// never reaches a hook. THE GATE SITS BETWEEN THE FILES AND THE
    /// MAP (ruled): the hook's own `env` map's names ride past its
    /// list — the process's maps (riding the hook's base) stay under
    /// it. The gate rides at the hook's build end —
    /// the hook is diffed against the env it was SENT, so only names
    /// this list allowed (or its map declared) can be bequeathed. A
    /// hook under a list loses
    /// `NECROPROC_*` unless it names them (its `args` still expand
    /// against them — the gate is a delivery fact, never an expansion
    /// one). A hook's list edit is a config SYNC, never a restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "crate::config::schema_env_whitelist")]
    pub env_whitelist: Option<crate::config::EnvFilters>,
    /// THIS hook's own cut (135) — the process-level list's law
    /// verbatim (literal prefixes, the longest of several matches,
    /// the remainder never re-tested, a cut leaving nothing leaving
    /// the name standing), ITS OWN LIST: the process's never reaches
    /// a hook. THE CUT SITS BETWEEN THE FILES AND THE MAP (ruled):
    /// THIS hook's own `env` map's names stand WHOLE whatever the
    /// list says — its own FILE's names take the cut. The cut rides
    /// at the hook's build end, right behind
    /// its gate — the gate reading the ORIGINAL name — and before
    /// the bequest diff: the hook is diffed against the env it was
    /// SENT under the CUT names, so a hook echoing its own cut env
    /// bequeaths nothing, while what a hook bequeaths is never cut
    /// (the walk's deltas stand). A hook's list edit is a config
    /// SYNC, never a restart.
    #[serde(default)]
    pub strip_env_prefixes: Vec<String>,
}

/// The hook script's raw YAML face: every key optional-flagged so the
/// deprecated alias's PRESENCE is observable (`Option<bool>`
/// distinguishes absent from `false` — the co-existence law needs
/// both), then translated through [`HookScript`]'s manual
/// [`Deserialize`]. Wire-compatible: the mirror's fields are exactly
/// today's vocabulary, old peers still speak.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HookScriptRaw {
    cmd: String,
    #[serde(default)]
    args: Vec<String>,
    cwd: Option<PathBuf>,
    #[serde(
        default,
        alias = "env_file",
        deserialize_with = "crate::config::env::one_or_many"
    )]
    env_files: Vec<crate::config::EnvFile>,
    #[serde(default)]
    env: EnvMap,
    #[serde(default, deserialize_with = "crate::entity::duration::deserialize_opt")]
    timeout: Option<Duration>,
    #[serde(default)]
    stdout_piped_to: Option<StdoutPipe>,
    #[serde(default)]
    stdout_as_env_bequest: Option<bool>,
    #[serde(default)]
    failure_mode: HookFailureMode,
    #[serde(default)]
    secrets: Vec<SecretRef>,
    #[serde(default, alias = "env_filters")]
    env_whitelist: Option<crate::config::EnvFilters>,
    #[serde(default)]
    strip_env_prefixes: Vec<String>,
}

impl<'de> Deserialize<'de> for HookScript {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = HookScriptRaw::deserialize(deserializer)?;
        let stdout_piped_to = match (raw.stdout_piped_to, raw.stdout_as_env_bequest) {
            // CO-EXISTENCE REFUSES: the old key (EITHER value) beside
            // the new one is one key written twice — the new key
            // subsumes the old, so only it may stand.
            (Some(_), Some(_)) => {
                return Err(serde::de::Error::custom(
                    "`stdout_as_env_bequest` and `stdout_piped_to` are the same \
                     setting — write only `stdout_piped_to`",
                ));
            }
            (Some(pipe), None) => pipe,
            // THE ALIAS: the old key reads, translated exactly. THE
            // TEACHING VOICE is the deprecation registry's
            // (`config::deprecate` lints the raw tree — the daemon's
            // boot warns once per sighting, `config verify` renders),
            // never a warn at deserialize time: a reload re-warns with
            // no surface, and a registry row is one line, not scattered
            // warns.
            (None, Some(flag)) => {
                if flag {
                    StdoutPipe::EnvBequest
                } else {
                    StdoutPipe::Screen
                }
            }
            (None, None) => StdoutPipe::Screen,
        };
        Ok(HookScript {
            cmd: raw.cmd,
            args: raw.args,
            cwd: raw.cwd,
            env_files: raw.env_files,
            env: raw.env,
            timeout: raw.timeout,
            stdout_piped_to,
            failure_mode: raw.failure_mode,
            secrets: raw.secrets,
            env_whitelist: raw.env_whitelist,
            strip_env_prefixes: raw.strip_env_prefixes,
        })
    }
}

/// A plain lifecycle hook for process `before_init`, `post_cleanup`,
/// `on_restart`, or `on_healthy`. Its output goes to the screen.
/// The struct carries no `stdout_piped_to`, and `deny_unknown_fields`
/// makes a stray stdout key (new or deprecated alias) a parse error
/// naming the key. Everything else — the expansion law, the env
/// layering, the process-group discipline, the timeout group-kill —
/// is the main hook's own law ([`HookScript`]), shared verbatim.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LifecycleHook {
    /// Program to execute — no shell involved (a hook needing shell
    /// context invokes it itself: `{cmd: "zsh", args: ["-c", "…"]}` —
    /// the daemon never wraps and never sources). Inline `$VAR` /
    /// `${VAR}` references expand at run time against the hook's
    /// layered env; `$$` escapes a literal `$`; an undefined variable
    /// fails the walk with the variable named.
    pub cmd: String,
    /// Arguments passed to the program; every element expands the same
    /// inline `$VAR` / `${VAR}` references (`$$` escapes).
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory for this hook; a RELATIVE result anchors at
    /// the `PWD` the hook INHERITS — the process's effective directory
    /// — never the config dir. THE HOOK LAYER'S FIRST STEP: this
    /// `cwd` expands at the layer's head — against the spawn-time base,
    /// the deltas and the context vars, never against this hook's own
    /// `env_files` or `env` (naming a variable only they define refuses,
    /// the variable named) — and, when declared, rewrites `PWD` so the
    /// hook's own `$PWD` reads THIS directory. Absent: the hook runs
    /// where the chain's `PWD` points — the process's effective cwd.
    /// A RELATIVE `env_files` entry of this hook resolves against the
    /// hook's EFFECTIVE cwd — this resolved directory, else the
    /// process's (the chain's `PWD`).
    pub cwd: Option<PathBuf>,
    /// KEY=VALUE env files layered beneath this hook's `env` map —
    /// file then map, map wins (the main command's own convention),
    /// the list loading IN ORDER (a later file's value stands over an
    /// earlier's for one key). Each entry is a path or a
    /// `{path, optional, prefix}` table; `optional: true` excuses a file that
    /// does not exist (nothing else). An entry's `prefix` renames at
    /// load: every variable the file defines joins under prefix + its
    /// own name, and under no other — the prefix is literal. A
    /// RELATIVE path resolves against
    /// the hook's effective `cwd` (its declared one, else the
    /// process's — the chain's `PWD`); an
    /// absolute or `~` path resolves as written. The path's inline
    /// `$VAR` / `${VAR}` references expand before the file's contents
    /// load. Shapes THIS hook's execution only. THE DEPRECATED ALIAS:
    /// the old `env_file` key still reads — exactly as `env_files`
    /// with that path as its one REQUIRED item — but the old key
    /// beside the new one refuses the config; write the new key.
    #[serde(
        default,
        alias = "env_file",
        deserialize_with = "crate::config::env::one_or_many"
    )]
    pub env_files: Vec<crate::config::EnvFile>,
    /// Hardcoded env vars for this hook — its highest-precedence layer,
    /// values expanding SEQUENTIALLY in declaration order (shell-style).
    /// Shapes this hook's execution only; the process's and presets'
    /// env layers are never touched by it.
    #[serde(default)]
    #[schemars(schema_with = "crate::config::schema_env_map")]
    pub env: EnvMap,
    /// Bound on the hook's run — bare seconds (`5`) or humanized
    /// (`"2m"`, `"500ms"`). The deadline kills the hook's process
    /// group and counts as failure. A birth or restart gate can also
    /// be preempted by a stop. Without a timeout, the hook has no
    /// deadline of its own.
    #[serde(
        default,
        deserialize_with = "crate::entity::duration::deserialize_opt",
        serialize_with = "crate::entity::duration::serialize_opt"
    )]
    #[schemars(schema_with = "crate::entity::duration::schema_opt")]
    pub timeout: Option<Duration>,
    /// For `post_cleanup` and `on_healthy`, `ignored` reports the
    /// failure and continues, while `abort` skips the remaining
    /// hooks. The process lifecycle is unaffected. `before_init`
    /// and `on_restart` always stop at a failure.
    #[serde(default)]
    pub failure_mode: HookFailureMode,
    /// Only `before_init` may load its own secrets at hook spawn.
    /// A nonempty list on `on_restart`, `on_healthy` or `post_cleanup`
    /// rejects the config at load.
    #[serde(default)]
    pub secrets: Vec<SecretRef>,
    /// THIS hook's own delivery gate — the [`HookScript`] list's law
    /// verbatim, ITS OWN LIST (the process's never reaches a hook;
    /// the hook's own `env` map rides past it — the gate sits between
    /// the files and the map); the gate rides at the hook's build
    /// end, so the walk sees the
    /// env this list allowed.
    #[serde(
        default,
        alias = "env_filters",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(schema_with = "crate::config::schema_env_whitelist")]
    pub env_whitelist: Option<crate::config::EnvFilters>,
    /// THIS hook's own cut — the [`HookScript`] list's law verbatim,
    /// ITS OWN LIST (the process's never reaches a hook); the cut
    /// sits between the files and the map (ruled) — this hook's own
    /// `env` map riding past its own cut, its own file's names taking
    /// it — and rides at the hook's build end right behind its gate,
    /// the deltas so far standing (the bequest is never cut).
    #[serde(default)]
    pub strip_env_prefixes: Vec<String>,
}

/// The RAW watches layers an instruction carries — file paths AS
/// WRITTEN in the config (relative and `$VAR` forms intact), resolved
/// by the file watcher (`crate::supervisor::file_watch`), never by the
/// spawn path: a watches path is not an env input. The resolution law
/// is the spawn walk's OWN (one resolution law, two consumers): the
/// walk opens with the chain's variables and the `cwd` step (the
/// law's first step of its layer),
/// each layer position expands against the agg as of its position —
/// the process-level paths see the daemon env and the process env
/// layers, the preset-level paths see the preset's too — and every
/// relative path, file or directory alike, anchors against the
/// process's effective cwd (the declared resolution, else the
/// chain's `PWD` — the config dir unless a layer wrote it), a path
/// that IS a directory watched whole (every file under it, at any
/// depth).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WatchLayers {
    /// Process-level watches paths — AS WRITTEN (the config's
    /// vocabulary).
    pub process: Vec<PathBuf>,
    /// Preset-level watches paths — AS WRITTEN; they join only while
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
    /// THE SHAPE (120's law): TRUE when the instruction wears the
    /// launcher shorthand — the process declared NO explicit presets,
    /// so its process-level fields ARE the implicit `default` preset's
    /// and the walk is Law 1's (`cwd` first, then the process layers).
    /// FALSE under explicit presets — Law 3's walk (the process `env`
    /// map first, then the `cwd`, then the preset's layers). The
    /// GATE'S OWN TRUTH (`process.presets.is_empty()` — never the
    /// preset name), set at normalize; nothing rides the wire
    /// (`serde(skip)`). The env-resolving laws order the same slots
    /// differently — the shorthand's `cwd` precedes its process-level
    /// layers, a preset's follows the process-level map — and the
    /// slots cannot tell the shapes apart (an explicit preset with no
    /// env of its own wears the shorthand's empty preset slots), so
    /// the walk keys on this flag.
    #[serde(skip)]
    pub implicit_default: bool,
    /// THIS preset's one-line summary — the describe surface's short
    /// answer, carried AS WRITTEN (the config author's prose: no
    /// escaping, no validation). The shorthand route: the process-level
    /// field rides the implicit default preset's instruction.
    pub summary: Option<String>,
    /// THIS preset's longer description — the describe surface's
    /// paragraph, carried AS WRITTEN (the summary's own law).
    pub description: Option<String>,
    /// Program to execute — AS WRITTEN in the config (inline `$VAR`
    /// references intact); expanded at spawn time, just before the
    /// exec. The wire (status/summary) speaks this raw form — the
    /// config's vocabulary, not the resolved strings.
    pub cmd: String,
    /// Arguments passed to the program — each element expanded at
    /// spawn time, as above; the raw forms ride the wire.
    pub args: Vec<String>,
    /// Working directory for the spawn — AS WRITTEN (relative and
    /// `$VAR` forms intact). THE LAW'S FIRST STEP OF ITS LAYER (120):
    /// it expands at the HEAD of the walk — against the daemon env and
    /// the chain's opening (`PWD` at the config dir, `DAEMON_PWD` at
    /// the daemon's) under the shorthand, with the process `env` map
    /// joined under explicit presets — NEVER against this preset's
    /// own `env_files` or `env` (a `cwd` naming a variable only they
    /// define refuses, the variable named — the cutoff). A relative
    /// result anchors against [`ProcessInstruction::config_dir`]; the
    /// resolved directory is the anchor every relative `env_files`
    /// entry of the walk resolves against, and (when declared) the
    /// `PWD` every later layer and field reads. UNDECLARED, the layer
    /// runs where the chain's `PWD` points — the config dir unless a
    /// layer above wrote the variable (121's fallback).
    pub cwd: Option<PathBuf>,
    /// The member's anchor: the declaring file's workspace `cwd` where one
    /// is set, else the config file's directory. The spawn path applies it
    /// to every relative path AFTER expansion (a `$VAR` may hold a relative
    /// path, which resolves against it, or an absolute one, which stands).
    pub config_dir: PathBuf,
    /// RAW env layers — resolved fresh at EVERY spawn.
    pub env: EnvLayers,
    /// RAW watches layers — the files whose settled changes restart the
    /// running attempt. AS WRITTEN; the file watcher
    /// resolves them against the same layered walk the spawn builds.
    /// NOT an execution field: a field edit is a config sync,
    /// never a restart.
    pub watches: WatchLayers,
    /// Process-level approval paths, resolved separately for every preset.
    pub seals: Vec<PathBuf>,
    /// Preset-specific dependency graph edges; the gate requires each of
    /// these `Alive` before the spawn attempt (deferred deps are skipped
    /// in the parent's gate and wait on the parent instead).
    pub depends_on: Vec<ProcessName>,
    /// Symmetric start guard; never an execution change or a dependency.
    pub conflict_with: Vec<ProcessName>,
    /// Whether this preset is a DEFERRED dependency: parents skip it in
    /// their dep gate, and this process waits on its [`DeferredGate`]
    /// until every dependee raising it resolves (regardless of outcome).
    /// CONFIG SYNC: apply updates the live selection for the next gate
    /// decision without restarting the process.
    #[serde(default)]
    pub deferred: bool,
    /// Grace window between PTY Ctrl-C and SIGKILL.
    pub stop_timeout: Duration,
    /// Clear the visible screen immediately before this attempt's spawn banner.
    pub clear_on_start: bool,
    /// Preserve primary-screen history on child clears for this attempt.
    pub preserve_scrollback: bool,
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
    /// healthcheck verdict, or a refused dependency gate after
    /// retirement). AFTER the death banner,
    /// with the state already landed — nothing a hook does can move
    /// it. Failure is warn-and-continue: the lifecycle state is
    /// untouched. `NECROPROC_DEATH_REASON` names the ending. Ad-hoc:
    /// outside the forest. A preset swap swaps the liturgy.
    #[serde(default)]
    pub postmortem: Vec<HookScript>,
    /// THIS preset's `before_init` hook scripts — THE BIRTH GATE. The
    /// walk runs inside the raise, after the plan build and before the
    /// `pre_spawn` stage, on exactly the birth voices: `Spawn` (the
    /// `Idle → Summoning` pin) and `Respawn` (the `Banished →
    /// Summoning` re-summon) always; `PresetSwap` always too — the
    /// swap IS an era boundary (the same-preset reject upstream means
    /// only a real change reaches the raise, and the swap drive has
    /// already walked the retiring body's `post_cleanup`);
    /// `ConfigApply` only when the incoming body's array DIFFERS from
    /// the birth capture's (a `PartialEq` compare — the capture lives
    /// on the metadata, written at every raise, never under a live
    /// attempt's feet), so an unchanged body re-rises silent. A
    /// restart, a revive, a deps-retry, a file-change NEVER speak it.
    /// The env is
    /// the pre-spawn agg (daemon ⊕ the plan's four layers) plus
    /// `NECROPROC_PROCESS` and `NECROPROC_ATTEMPT` — no death reason;
    /// a failure crashes the whole birth (`before-init-failed`, the
    /// summon's Err outcome like `pre_spawn_failed`), the `Dying`
    /// abort stays `Abandoned`.
    #[serde(default)]
    pub before_init: Vec<LifecycleHook>,
    /// THIS preset's `post_cleanup` hook scripts — THE ENDING'S WALK.
    /// It rides the `banish()` site UNCONDITIONALLY — not nested in the
    /// postmortem walk — so it speaks on every entry into `Banished`:
    /// after the postmortem on a witnessed unpin-kill, ALONE on a quiet
    /// corpse-banish; covering unpin, stop, the prune cascade, and the
    /// config sync's REMOVAL face (an apply that drops a process
    /// banishes it — the walk speaks; the sync's in-place restart never
    /// reaches here). Never on crashes (a corpse holds, no banish) and
    /// never during restarts (the kill leg skips `banish()`). The env
    /// is the postmortem law — daemon ⊕ the ended attempt's four
    /// layers, read BEFORE the selection clear; `NECROPROC_ATTEMPT`
    /// names the ended attempt, no death reason. Failure is
    /// warn-and-continue: the banish completes regardless.
    #[serde(default)]
    pub post_cleanup: Vec<LifecycleHook>,
    /// Hooks that gate a commanded restart before the current attempt
    /// is stopped. A failure refuses the restart.
    /// A refused swap keeps the running preset; pinning the target again retries the hooks.
    pub on_restart: Vec<LifecycleHook>,
    /// Hooks dispatched once when an attempt first becomes ready.
    /// Their output is buffered and their failure leaves the attempt alone.
    pub on_healthy: Vec<LifecycleHook>,
    /// THIS preset's secret references — AS WRITTEN (the names and
    /// env names, never a value; [`SecretRef`]'s law). Read fresh at
    /// the raise's last stroke; the birth snapshot carries the list,
    /// so an edited `secrets` restarts a running attempt in place.
    #[serde(default)]
    pub secrets: Vec<SecretRef>,
}

impl ProcessInstruction {
    /// Whether the LAST startup hook pipes its stdout into the main
    /// command's stdin — the feed the walk carries past its final
    /// hook. The command receives it as the whole of its stdin, closed
    /// behind, a process and a task alike.
    pub fn pipes_stdin(&self) -> bool {
        self.pre_spawn
            .last()
            .is_some_and(|hook| matches!(hook.stdout_piped_to, StdoutPipe::Stdin))
    }
}
