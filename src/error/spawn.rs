//! Spawn errors: the per-attempt failure surface — every variant here
//! lands as `Crashed(SpawnFailed)` on the state watch (the spawn attempt
//! itself failed), except [`SpawnError::Gate`], which reports an action
//! rejected by the state whitelist, [`SpawnError::PreSpawn`] and
//! [`SpawnError::BeforeInit`], which land as `Crashed(PreSpawnFailed)`
//! and `Crashed(BeforeInitFailed)` (the hooks' own reason family), and
//! [`SpawnError::Abandoned`], which lands as NOTHING — the killer
//! already owns the ending.

use std::path::PathBuf;

use snafu::Snafu;

use crate::entity::ProcessName;
use crate::entity::State;

/// Everything that can go wrong while raising one spawn attempt.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum SpawnError {
    /// A configured env file was unreadable or unparseable at attempt
    /// time — env files are re-read fresh on every attempt, so a
    /// file that broke after daemon start fails HERE. Also the file
    /// VALUES' expansion failures (their values expand in line order,
    /// like the env maps') — the missing variable is named in the
    /// source.
    #[snafu(display("env file {} failed: {source}", path.display()))]
    EnvFile {
        path: PathBuf,
        source: crate::config::EnvFileError,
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

    /// An inline `$VAR` reference in a launcher field named a variable
    /// the expansion env (daemon env + process-level `env`) does not
    /// define. Refused with the variable NAMED — a half-resolved `cwd`
    /// spawning in the wrong directory silently is the worst outcome,
    /// so there are no empty expansions and no literal pass-throughs.
    /// The attempt dies like any spawn failure; a restart re-runs the
    /// expansion.
    #[snafu(display("{field}: `{pattern}` — {var} is not set"))]
    MissingVar {
        field: &'static str,
        pattern: String,
        var: String,
        backtrace: snafu::Backtrace,
    },

    /// A declared secret could not be read from the keychain — the
    /// validation read (presence, before the birth gate) or the
    /// spawn's last stroke (the value, right before the exec) asked
    /// and the store refused: a name the keychain does not hold, a
    /// store that cannot be reached. The attempt dies like any spawn
    /// failure; the verdict names the secret and never a value.
    /// (The name and the voice box — the enum stays inside the
    /// large-Err law.)
    #[snafu(display("secret {name}: {source}"))]
    Secret {
        name: Box<str>,
        #[snafu(source(from(crate::error::secret::SecretError, Box::new)))]
        source: Box<crate::error::secret::SecretError>,
        backtrace: snafu::Backtrace,
    },

    /// `openpty` failed — no terminal could be allocated for the attempt.
    #[snafu(display("could not allocate a pty: {source}"))]
    PtyOpen {
        source: anyhow::Error,
        backtrace: snafu::Backtrace,
    },

    /// Taking the pty master writer failed — the stdin bequest's
    /// injection could not arm (portable-pty allows exactly one
    /// writer per master, and the tty refused the take or the feed's
    /// fd duplicate).
    #[snafu(display("could not arm the stdin injection: {source}"))]
    Writer {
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

    /// The state whitelist rejected the action: the process's state does not
    /// allow spawning (e.g. it is already `Alive`, or mid-teardown in
    /// `Dying`). Not a crash — a refused claim.
    #[snafu(display("{name} cannot be spawned from the {state:?} state"))]
    Gate {
        name: ProcessName,
        state: State,
        backtrace: snafu::Backtrace,
    },

    /// A `pre_spawn` hook failed — non-zero exit, the script itself
    /// refusing to spawn, or its `timeout` group-killing it. The whole
    /// raise crashes as `Crashed(PreSpawnFailed)` (never the plain
    /// `SpawnFailed`): the hooks' liturgy is its own reason family, and
    /// the corpse is revivable — a revive re-walks the hooks.
    #[snafu(display("pre-spawn hook #{index} `{cmd}` failed: {detail}"))]
    PreSpawn {
        index: usize,
        cmd: String,
        detail: String,
        backtrace: snafu::Backtrace,
    },

    /// A `before_init` hook failed — the birth gate refused the raise
    /// (non-zero exit, the script refusing to spawn, its `timeout`
    /// group-killing it, or a field's expansion naming a missing
    /// variable). The whole birth crashes as
    /// `Crashed(BeforeInitFailed)` (the hooks' own reason family,
    /// beside `PreSpawn`): the corpse is revivable — a revive re-runs
    /// the gate.
    #[snafu(display("before-init hook #{index} `{cmd}` failed: {detail}"))]
    BeforeInit {
        index: usize,
        cmd: String,
        detail: String,
        backtrace: snafu::Backtrace,
    },

    /// The raise was abandoned mid-flight — the process's state left
    /// `Rising` underneath the attempt (a kill landed while the
    /// pre-spawn walk ran). The killer owns the ending and the state:
    /// nothing here speaks a crash over it, and the abandoned hook's
    /// whole process group dies with the walk.
    #[snafu(display("the raise was abandoned — {detail}"))]
    Abandoned {
        detail: String,
        backtrace: snafu::Backtrace,
    },

    /// The name is not in the grimoire at all — a caller bug, but typed
    /// rather than panicked (the API refuses; the config validates first).
    #[snafu(display("no such process: {name}"))]
    Unknown {
        name: ProcessName,
        backtrace: snafu::Backtrace,
    },

    /// The raise landed a corpse — the state vocabulary carries the
    /// verdict (`Crashed(SpawnFailed)` / `Crashed(PreSpawnFailed)`);
    /// this is the flip-and-await faces' `Err` shape, whose detailed
    /// spawn error rode the raising task's log. The corpse is
    /// revivable, its selection kept.
    #[snafu(display("{name} failed to rise — landed {reason:?}"))]
    Landed {
        name: ProcessName,
        reason: crate::entity::CrashReason,
        backtrace: snafu::Backtrace,
    },
}
