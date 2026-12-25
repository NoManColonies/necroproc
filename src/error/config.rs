//! Config errors: YAML parse + file read, then the validation
//! failures — all of them raised by the `TryFrom`-shaped DTO conversion
//! (`config::normalize`), per the rule that validation is part of the
//! conversion itself.

use std::path::Path;
use std::path::PathBuf;

use snafu::Snafu;

use crate::entity::CategoryName;
use crate::entity::PresetName;
use crate::entity::ProcessName;

/// The cwd teaching the env-file gate's refusal carries (118): the
/// anchor was the process's `cwd`, so the words teach the declaration —
/// `.` keeps the file beside the config.
pub(crate) const ENV_FILE_CWD_CLAUSE: &str =
    "a relative env file anchors against the process's `cwd`; `cwd: .` keeps it beside the config";

/// Everything that can go wrong while loading + validating `necroproc.yaml`.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum ConfigError {
    /// The config file could not be read.
    #[snafu(display("could not read config {}: {source}", path.display()))]
    Read {
        path: PathBuf,
        source: std::io::Error,
        backtrace: snafu::Backtrace,
    },

    /// The config file is not valid YAML or violates the DTO schema
    /// (unknown fields, missing required keys, wrong types).
    #[snafu(display("could not parse config {}: {source}", path.display()))]
    Parse {
        path: PathBuf,
        source: yaml_serde::Error,
        backtrace: snafu::Backtrace,
    },

    /// Two process definitions share a name — identity would be ambiguous.
    /// The verdict names the PRIOR declaring file (same-file: the local
    /// file itself; cross-file: the map's file).
    #[snafu(display("process `{name}` is already defined in {}", file.display()))]
    DuplicateProcess {
        name: ProcessName,
        file: PathBuf,
        backtrace: snafu::Backtrace,
    },

    /// Two presets within one process share a name. Presets are
    /// per-process, per-file vocabulary — no cross-file import. (The
    /// file is a boxed path — three owned paths would bloat the enum
    /// past the large-Err law.)
    #[snafu(display(
        "process `{process}`: preset `{preset}` is already defined in {}",
        file.display()
    ))]
    DuplicatePreset {
        process: ProcessName,
        preset: PresetName,
        file: Box<Path>,
        backtrace: snafu::Backtrace,
    },

    /// A `depends_on` edge names a declared process the declaring file
    /// cannot see: the dependency lives in a file the declaring file
    /// does not include (directly or through nesting). Both absolute
    /// paths named. (The edge's facts box into their own struct — four
    /// paths would otherwise bloat every `Result<_, ConfigError>`
    /// caller past the large-Err law.)
    #[snafu(display(
        "process `{}` depends on `{}`, which is declared in {} — \
         not visible from {} (declare the include, or move the edge)",
        edge.process.as_str(),
        edge.dep.as_str(),
        edge.dep_file.display(),
        edge.file.display(),
    ))]
    HiddenDependency {
        edge: Box<HiddenEdge>,
        backtrace: snafu::Backtrace,
    },

    /// A process's `categories:` membership names a category its OWN
    /// file's registry does not declare — categories are each file's
    /// local vocabulary, no cross-import even through `includes`
    /// (stricter than the dependency visibility law's closure). The
    /// verdict names the process, the category, the process's file —
    /// and, where the category lives in another file, that file too.
    /// (The edge's facts box into their own struct — the enum stays
    /// inside the large-Err law.)
    #[snafu(display(
        "process `{}`: category `{}` is not declared in {}'s own \
         `categories` — each file's registry is its own vocabulary{}",
        edge.process.as_str(),
        edge.category.as_str(),
        edge.file.display(),
        edge.home_display(),
    ))]
    ForeignCategory {
        edge: Box<ForeignCategoryEdge>,
        backtrace: snafu::Backtrace,
    },

    /// An included file declares `[server]` or `[ui]` — root-only
    /// sections. A socket hidden in an include would make the daemon
    /// invisible to the client's discovery peek.
    #[snafu(display(
        "`{section}` is root-only: {} is an included file",
        file.display()
    ))]
    RootOnlySection {
        file: PathBuf,
        section: &'static str,
        backtrace: snafu::Backtrace,
    },

    /// A postmortem hook declares `stdout_piped_to: stdin` — nothing
    /// follows a dead child, so there is no next stdin to pipe to.
    /// Piping is PRE-SPAWN ONLY; the refusal names the hook.
    #[snafu(display(
        "process `{process}`: postmortem hook #{index} `{cmd}` declares \
         `stdout_piped_to: stdin` — nothing follows a dead child; \
         piping is pre-spawn only"
    ))]
    StdinPostmortem {
        process: ProcessName,
        index: usize,
        cmd: String,
        backtrace: snafu::Backtrace,
    },

    /// A secret reference is defective where it stands (132): a
    /// teardown hook (`postmortem` / `post_cleanup`) carrying
    /// `secrets` — the ending loads nothing; an empty `name` or
    /// `env`; an `env` naming a reserved variable (`PWD`,
    /// `DAEMON_PWD`, the `NECROPROC_*` facts — the secrets' stroke
    /// lands LAST and would win them silently). The defect names the
    /// process, the site (the preset's own list, or the hook's list,
    /// index and cmd) and the reason. (The facts box into their own
    /// struct — the enum stays inside the large-Err law, the
    /// [`HiddenEdge`] precedent.)
    #[snafu(display("{defect}"))]
    SecretRef {
        defect: Box<SecretRefDefect>,
        backtrace: snafu::Backtrace,
    },

    /// An `includes:` path contains `$` — includes are literal paths;
    /// no env expansion.
    #[snafu(display(
        "include path `{}` in {} contains `$` — includes are literal paths, \
         no env expansion",
        path.display(),
        file.display(),
    ))]
    IncludeVar {
        file: PathBuf,
        path: PathBuf,
        backtrace: snafu::Backtrace,
    },

    /// An `includes:` target could not be read — the verdict names
    /// includer and included.
    #[snafu(display(
        "could not read include {}, included from {}: {source}",
        path.display(),
        includer.display()
    ))]
    IncludeRead {
        includer: PathBuf,
        path: PathBuf,
        source: std::io::Error,
        backtrace: snafu::Backtrace,
    },

    /// A process-level launcher field collides with explicit presets — the
    /// shorthand only applies when no presets are declared (env/env_file are
    /// exempt: they layer across every preset).
    #[snafu(display(
        "process `{process}`: `{field}` is set alongside explicit `presets` — \
         the launcher shorthand only applies without presets"
    ))]
    ShorthandConflict {
        process: ProcessName,
        field: &'static str,
        backtrace: snafu::Backtrace,
    },

    /// A process has neither launcher fields nor presets — nothing to raise.
    #[snafu(display("process `{process}` has no `cmd` and no `presets` — nothing to start"))]
    NoSpawnInstruction {
        process: ProcessName,
        backtrace: snafu::Backtrace,
    },

    /// `default_pin_preset` / `default_dep_preset` names a preset that is not
    /// declared (implicit `default` included).
    #[snafu(display(
        "process `{process}`: `{field}` names preset `{preset}`, which is not declared"
    ))]
    UnknownDefaultPreset {
        process: ProcessName,
        field: &'static str,
        preset: PresetName,
        backtrace: snafu::Backtrace,
    },

    #[snafu(display("task `{task}` parameter `{parameter}`: {reason}"))]
    TaskParameter {
        task: String,
        parameter: String,
        reason: &'static str,
        backtrace: snafu::Backtrace,
    },

    #[snafu(display("invalid conflict_with: {message}"))]
    Conflict {
        message: String,
        backtrace: snafu::Backtrace,
    },

    /// A `depends_on` edge names a process that is not declared.
    #[snafu(display("process `{process}` depends on `{dep}`, which is not declared"))]
    UnknownDependency {
        process: ProcessName,
        dep: ProcessName,
        backtrace: snafu::Backtrace,
    },

    /// A process declaring `deferred: true` (on any preset) participates
    /// in a dependency cycle — deferred dependencies reverse the startup
    /// order and cannot participate in cycles.
    #[snafu(display(
        "process `{process}` has `deferred: true` and participates in a dependency cycle \
         (via `{cycle_dep}`) — deferred processes cannot be part of a cycle"
    ))]
    DeferredCycle {
        process: ProcessName,
        cycle_dep: ProcessName,
        backtrace: snafu::Backtrace,
    },

    /// An env_file is missing, unreadable, or unparsable — fails fast on
    /// typos at load instead of failing every later spawn attempt.
    /// `cwd_anchored` marks the cwd teaching (118): true — the anchor
    /// was a cwd, so the refusal's words teach the declaration; false
    /// — the entry was sought beside the config (the declaring dir),
    /// the path named teaches alone.
    #[snafu(display(
        "could not load env file {}: {source}{clause}",
        path.display(),
        clause = if *cwd_anchored {
            format!(" ({ENV_FILE_CWD_CLAUSE})")
        } else {
            String::new()
        }
    ))]
    EnvFile {
        path: PathBuf,
        source: crate::config::EnvFileError,
        cwd_anchored: bool,
        backtrace: snafu::Backtrace,
    },

    /// A seed env_file's value references a variable the boot env does
    /// not define. The seed is explicit config: it refuses the BOOT —
    /// no silent empties (dotenvy's way).
    #[snafu(display("seed env file {}: `{pattern}` — {var} is not set", path.display()))]
    SeedVar {
        path: PathBuf,
        pattern: String,
        var: String,
        backtrace: snafu::Backtrace,
    },

    /// A `NECROPROC_*` env override could not be read or parsed (envy
    /// layer): a numeric field holds something non-numeric, for instance.
    #[snafu(display("bad NECROPROC_* env override: {source}"))]
    EnvOverride {
        source: envy::Error,
        backtrace: snafu::Backtrace,
    },

    /// A `[server]` numeric setting is zero where the consumer needs at least
    /// one (the PTY geometry must be a screen: the engine's screen takes a
    /// `u16` pair, and a zero is no screen).
    #[snafu(display("`server.{field}` must be at least 1, got {value}"))]
    InvalidServerValue {
        field: &'static str,
        value: u64,
        backtrace: snafu::Backtrace,
    },

    /// A `[server]` byte budget (`scrollback_capacity`) holds a value
    /// the byte vocabulary refuses, on the env rung —
    /// `NECROPROC_SCROLLBACK_CAPACITY=4.5MiB`. The verdict names the
    /// field and the grammar's words. (The YAML rung refuses inside the
    /// typed parse, serde naming the field the same way.)
    #[snafu(display("`server.{field}`: {reason}"))]
    InvalidByteCount {
        field: &'static str,
        reason: String,
        backtrace: snafu::Backtrace,
    },
}

/// The hidden edge's facts — the visibility refusal's payload, boxed
/// so [`ConfigError`] stays small (four paths would bloat every
/// `Result<_, ConfigError>` caller past the large-Err law).
#[derive(Debug)]
pub struct HiddenEdge {
    /// The process declaring the edge.
    pub process: ProcessName,
    /// The dependency it names.
    pub dep: ProcessName,
    /// The declaring file (canonical absolute).
    pub file: PathBuf,
    /// The dependency's declaring file (canonical absolute).
    pub dep_file: PathBuf,
}

/// The secret reference's defect facts (132) — boxed so
/// [`ConfigError`] stays inside the large-Err law (the
/// [`HiddenEdge`] precedent). The Display is the whole verdict: the
/// process, the site, the reason.
#[derive(Debug)]
pub struct SecretRefDefect {
    /// The process carrying the reference.
    pub process: ProcessName,
    /// Where the reference stands: empty for the process/preset
    /// list; ` ({list} hook #{index} `{cmd}`)` for a hook's.
    pub site: String,
    /// The refusal's own words — the empty field, the reserved env,
    /// or the teardown's verdict, named.
    pub reason: String,
}

impl std::fmt::Display for SecretRefDefect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "process `{}`{}: {}",
            self.process, self.site, self.reason
        )
    }
}

/// The foreign-category refusal's payload — the usage law's boxed
/// sibling of [`HiddenEdge`] (two names and two paths would otherwise
/// bloat every `Result<_, ConfigError>` caller past the large-Err
/// law).
#[derive(Debug)]
pub struct ForeignCategoryEdge {
    /// The process carrying the membership.
    pub process: ProcessName,
    /// The category it names.
    pub category: CategoryName,
    /// The process's OWN file (canonical absolute).
    pub file: PathBuf,
    /// The file whose registry DOES declare the category, when one
    /// does — the helpful pointer in the verdict; `None` where the
    /// category is declared nowhere.
    pub home: Option<PathBuf>,
}

impl ForeignCategoryEdge {
    /// The verdict's suffix: the category's home where one exists,
    /// silence where it is declared nowhere.
    fn home_display(&self) -> String {
        match &self.home {
            Some(home) => format!(" (it is declared in {})", home.display()),
            None => String::new(),
        }
    }
}
