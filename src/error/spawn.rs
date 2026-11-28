//! Spawn errors: the per-attempt failure surface (§8) — every variant here
//! lands as `Crashed(SpawnFailed)` on the state watch (the spawn attempt
//! itself failed), except [`SpawnError::Gate`], which reports an action
//! rejected by the §7 whitelist.

use std::path::PathBuf;

use snafu::Snafu;

use crate::entity::ProcessName;
use crate::entity::State;

/// Everything that can go wrong while raising one spawn attempt.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum SpawnError {
    /// A configured `env_file` was unreadable or unparseable at attempt
    /// time — env files are re-read fresh on every attempt (§10), so a
    /// file that broke after daemon start fails HERE.
    #[snafu(display("env file {} could not be read: {source}", path.display()))]
    EnvFile {
        path: PathBuf,
        source: dotenvy::Error,
        backtrace: snafu::Backtrace,
    },

    /// The working directory does not exist (or is not a directory).
    /// Checked at attempt time, not load time: a directory may legitimately
    /// appear after the daemon boots.
    #[snafu(display("working directory {} does not exist", path.display()))]
    WorkingDir {
        path: PathBuf,
        backtrace: snafu::Backtrace,
    },

    /// `openpty` failed — no terminal could be allocated for the attempt.
    #[snafu(display("could not allocate a pty: {source}"))]
    PtyOpen {
        source: anyhow::Error,
        backtrace: snafu::Backtrace,
    },

    /// The exec itself failed — command not found, cwd vanished between
    /// check and spawn, binary not executable.
    #[snafu(display("could not exec `{cmd}`: {source}"))]
    Exec {
        cmd: String,
        source: anyhow::Error,
        backtrace: snafu::Backtrace,
    },

    /// The §7 whitelist rejected the action: the process's state does not
    /// allow spawning (e.g. it is already `Alive`, or mid-teardown in
    /// `Dying`). Not a crash — a refused claim.
    #[snafu(display("{name} cannot be spawned from the {state:?} state"))]
    Gate {
        name: ProcessName,
        state: State,
        backtrace: snafu::Backtrace,
    },

    /// The name is not in the grimoire at all — a caller bug, but typed
    /// rather than panicked (the API refuses; the config validates first).
    #[snafu(display("no such process: {name}"))]
    Unknown {
        name: ProcessName,
        backtrace: snafu::Backtrace,
    },
}
