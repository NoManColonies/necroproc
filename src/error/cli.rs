//! CLI-layer failures: the rpc transport's [`ClientError`] rides
//! through unchanged (transparent — verbs are transport callers first);
//! the terminal side adds its own two — stdout/stderr io and a frame whose
//! payload is not the base64 the wire promises (a version mismatch is a
//! wire bug; fail loud, never render garbage).

use snafu::Snafu;

use crate::error::client::ClientError;
use crate::error::config::ConfigError;
use crate::error::secret::SecretError;

/// Everything a CLI verb can raise against `main`'s dispatcher.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// The transport refused, mid-call or at connect — the message is the
    /// [`ClientError`]'s own (one error line, then exit).
    #[snafu(transparent)]
    Client { source: ClientError },

    /// A config file exists but does not parse — discovery cannot answer,
    /// and no daemon the client could find is really listening on garbage.
    #[snafu(transparent)]
    Config { source: ConfigError },

    /// The secret store refused or could not be reached — the
    /// `secret` verbs' transport is the keychain, and its voice rides
    /// through transparent (one error line, then exit).
    #[snafu(transparent)]
    Secret { source: SecretError },

    /// Writing the render failed (stdout closed under us, the terminal
    /// went away). A broken pipe is not an error — the consumer ended the
    /// stream on purpose (`… | head -1`), and the verb quits quietly.
    #[snafu(display("the terminal failed: {source}"))]
    Io {
        source: std::io::Error,
        backtrace: snafu::Backtrace,
    },

    /// An SSE frame decoded, but its payload is not valid base64 — the
    /// daemon and this client disagree about the wire. The parser
    /// never emits this: only a *decoded* frame can fail here.
    #[snafu(display("the daemon sent a malformed frame: {source}"))]
    Frame {
        source: base64::DecodeError,
        backtrace: snafu::Backtrace,
    },

    /// A failure whose message IS the whole story — the pending
    /// config's verdict (the config family's ERROR face; the same text
    /// the `ConfigChanged` event carried) or the daemon's refusal (the
    /// config verbs' 409s, the daemon's own words). Printed verbatim:
    /// the glyph-prefixed error line carries the words alone, no route
    /// or status prose around them.
    #[snafu(display("{message}"))]
    Verdict {
        message: String,
        backtrace: snafu::Backtrace,
    },
}

/// The shared connect story speaks through this enum's own Config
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
