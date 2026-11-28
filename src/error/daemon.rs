//! Daemon errors: the boot pipeline (env seeding, config load, server
//! resolution) and the UDS listener lifecycle, per §15 phase 7. Auto-summon
//! re-exec failures join later (phase 11).

use std::path::PathBuf;

use snafu::Snafu;

use crate::error::config::ConfigError;

/// Everything that can go wrong between `necroproc daemon` and a serving
/// listener.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum DaemonError {
    /// Config load, validation, or the envy layer rejected the settings —
    /// the daemon refuses to rise on a malformed grimoire (fail-fast, §10).
    /// The source is boxed: `ConfigError` is the fat enum of the codebase
    /// and nesting it kept every `Result<_, DaemonError>` over clippy's
    /// large-err threshold.
    #[snafu(display("the grimoire could not be loaded: {source}"))]
    Config {
        #[snafu(source(from(ConfigError, Box::new)))]
        source: Box<ConfigError>,
        backtrace: snafu::Backtrace,
    },

    /// The socket's parent directory (`~/.necroproc` by default) could not
    /// be created.
    #[snafu(display("could not create the socket directory {}: {source}", path.display()))]
    SocketParent {
        path: PathBuf,
        source: std::io::Error,
        backtrace: snafu::Backtrace,
    },

    /// The socket path holds something that is not a Unix socket, or the
    /// bind itself failed.
    #[snafu(display("could not bind the socket {}: {source}", path.display()))]
    SocketBind {
        path: PathBuf,
        source: std::io::Error,
        backtrace: snafu::Backtrace,
    },

    /// The socket path answers connections — another daemon is already
    /// serving there.
    #[snafu(display(
        "a daemon is already listening on {} — lay it to rest first (`necroproc shutdown`)",
        path.display()
    ))]
    AlreadyRunning {
        path: PathBuf,
        backtrace: snafu::Backtrace,
    },

    /// The async runtime could not be built.
    #[snafu(display("could not start the async runtime: {source}"))]
    Runtime {
        source: std::io::Error,
        backtrace: snafu::Backtrace,
    },
}
