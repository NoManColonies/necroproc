//! Config errors: YAML parse + file read (this phase), validation failures
//! (unique names, `depends_on` targets, cycles, preset references — phase 4's
//! `TryFrom` normalization).

use std::path::PathBuf;

use snafu::Snafu;

/// Everything that can go wrong while loading `necroproc.yaml`.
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
}
