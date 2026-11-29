//! TUI-layer failures (§14): phase 14 is terminal plumbing only — raw
//! mode, the alternate screen, the draw cycle, the event stream — so the
//! enum is io-with-an-action for now. Connection and rpc failures join
//! in phase 15 (the transport rides [`ClientError`] through, as it does
//! for the verbs).

use snafu::Snafu;

/// Everything the TUI can raise against `main`'s dispatcher.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// The terminal itself refused a step of the vision — raw mode, the
    /// alternate screen, a draw, a poll of the event stream. The action
    /// names the step (one error line after the screen is restored).
    #[snafu(display("the terminal failed {action}: {source}"))]
    Io {
        action: &'static str,
        source: std::io::Error,
        backtrace: snafu::Backtrace,
    },
}
