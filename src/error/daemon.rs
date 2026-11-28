//! Daemon errors: the boot pipeline (env seeding, config load, server
//! resolution), the UDS listener lifecycle (§15 phase 7), and the pid
//! file (phase 11). The CLI's auto-summon re-exec failures live in
//! `error::client` — they are the client's ritual, not the daemon's boot.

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

    /// The pid file (`~/.necroproc/daemon.pid`, §3) could not be written
    /// after the socket bound. Fatal: clients and operators read it to
    /// find the daemon; a daemon that cannot publish its pid is a daemon
    /// that cannot be found.
    #[snafu(display("could not write the pid file {}: {source}", path.display()))]
    PidFile {
        path: PathBuf,
        source: std::io::Error,
        backtrace: snafu::Backtrace,
    },
}
