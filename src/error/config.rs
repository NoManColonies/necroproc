//! Config errors: YAML parse + file read, then the validation
//! failures — all of them raised by the `TryFrom`-shaped DTO conversion
//! (`config::normalize`), per the rule that validation is part of the
//! conversion itself.

use std::path::PathBuf;

use snafu::Snafu;

use crate::entity::PresetName;
use crate::entity::ProcessName;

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
    #[snafu(display("process `{name}` is declared more than once"))]
    DuplicateProcess {
        name: ProcessName,
        backtrace: snafu::Backtrace,
    },

    /// Two presets within one process share a name.
    #[snafu(display("process `{process}`: preset `{preset}` is declared more than once"))]
    DuplicatePreset {
        process: ProcessName,
        preset: PresetName,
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

    /// A `depends_on` edge names a process that is not declared.
    #[snafu(display("process `{process}` depends on `{dep}`, which is not declared"))]
    UnknownDependency {
        process: ProcessName,
        dep: ProcessName,
        backtrace: snafu::Backtrace,
    },

    /// A dependency cycle in the default-resolution graph (the parse-time
    /// sanity pass); the chain ends with the repeated process.
    #[snafu(display(
        "dependency cycle detected: {}",
        chain.iter().map(ProcessName::as_str).collect::<Vec<_>>().join(" → "),
    ))]
    Cycle {
        chain: Vec<ProcessName>,
        backtrace: snafu::Backtrace,
    },

    /// An env_file is missing, unreadable, or unparsable — fails fast on
    /// typos at load instead of failing every later spawn attempt.
    #[snafu(display("could not load env file {}: {source}", path.display()))]
    EnvFile {
        path: PathBuf,
        source: crate::config::EnvFileError,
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
    /// one (PTY rows/cols feed `vt100::Parser`, which demands non-zero).
    #[snafu(display("`server.{field}` must be at least 1, got {value}"))]
    InvalidServerValue {
        field: &'static str,
        value: u64,
        backtrace: snafu::Backtrace,
    },
}
