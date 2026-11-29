//! CLI-layer failures (§14): the rpc transport's [`ClientError`] rides
//! through unchanged (transparent — verbs are transport callers first);
//! the terminal side adds its own two — stdout/stderr io and a frame whose
//! payload is not the base64 the wire promises (a version mismatch is a
//! wire bug; fail loud, never render garbage).

use snafu::Snafu;

use crate::error::client::ClientError;
use crate::error::config::ConfigError;

/// Everything a CLI verb can raise against `main`'s dispatcher.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// The transport refused, mid-call or at connect — the message is the
    /// [`ClientError`]'s own (§12: one error line, then exit).
    #[snafu(transparent)]
    Client { source: ClientError },

    /// A config file exists but does not parse — discovery cannot answer,
    /// and no daemon the client could find is really listening on garbage.
    #[snafu(transparent)]
    Config { source: ConfigError },

    /// Writing the render failed (stdout closed under us, the terminal
    /// went away). A broken pipe is not an error — the consumer ended the
    /// stream on purpose (`… | head -1`), and the verb quits quietly.
    #[snafu(display("the terminal failed: {source}"))]
    Io {
        source: std::io::Error,
        backtrace: snafu::Backtrace,
    },

    /// An SSE frame decoded, but its payload is not valid base64 — the
    /// daemon and this client disagree about the wire (§11). The parser
    /// never emits this: only a *decoded* frame can fail here.
    #[snafu(display("the daemon sent a malformed frame: {source}"))]
    Frame {
        source: base64::DecodeError,
        backtrace: snafu::Backtrace,
    },
}

/// The shared connect story (§12) speaks through this enum's own Config
/// and Client variants — a bare `?` at the one call site, no per-surface
/// wording drift.
impl From<crate::error::connect::ConnectError> for Error {
    fn from(source: crate::error::connect::ConnectError) -> Self {
        match source {
            crate::error::connect::ConnectError::Config { source } => Self::Config { source },
            crate::error::connect::ConnectError::Client { source } => Self::Client { source },
        }
    }
}
