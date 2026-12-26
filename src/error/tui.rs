//! TUI-layer failures: the window's terminal plumbing — raw mode,
//! the alternate screen, the draw cycle, the event stream — is
//! io-with-an-action, and the connection rides through:
//! the window opens only on a live daemon, so the connect story's
//! failures (discovery, the transport ritual) surface here worded as the
//! transport's own, exactly as they do for the verbs.

use snafu::Snafu;

use crate::error::client::ClientError;
use crate::error::config::ConfigError;
use crate::error::connect::ConnectError;

/// Everything the TUI can raise against `main`'s dispatcher.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// The transport refused, mid-call or at connect — the window opens
    /// only on a live daemon, so the ritual's failures arrive here
    /// (one error line, then exit).
    #[snafu(transparent)]
    Client { source: ClientError },

    /// A config file exists but does not parse — discovery cannot
    /// answer, and no daemon the client could find is really listening
    /// on garbage.
    #[snafu(transparent)]
    Config { source: ConfigError },

    /// The terminal itself refused a step of the vision — raw mode, the
    /// alternate screen, a draw, a poll of the event stream. The action
    /// names the step (one error line after the screen is restored).
    #[snafu(display("the terminal failed {action}: {source}"))]
    Io {
        action: &'static str,
        source: std::io::Error,
        backtrace: snafu::Backtrace,
    },

    /// `--process` named a process the daemon's catalog does not hold.
    /// The window opens only on a real target, and it fails on the
    /// ordinary terminal — the attach rule, one name deeper.
    #[snafu(display("no process named {name} is configured"))]
    UnknownProcess { name: String },

    #[snafu(display("{message}"))]
    Workspace { message: String },
}

/// The shared connect story speaks through this enum's own Client
/// and Config variants — the TUI rides `cli::connect` bare and the `?`
/// words the line.
impl From<ConnectError> for Error {
    fn from(source: ConnectError) -> Self {
        match source {
            ConnectError::Config { source } => Self::Config { source },
            ConnectError::Client { source } => Self::Client { source },
        }
    }
}
