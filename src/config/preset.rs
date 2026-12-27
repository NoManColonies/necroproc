use super::*;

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
    /// Working directory for the spawn. A relative path resolves against the
    /// workspace `cwd` of the declaring file when set, else the config file's
    /// directory; `$VAR` references expand first and an absolute result stands.
    /// Inline `$VAR` / `${VAR}` references expand at spawn time (the layered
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
