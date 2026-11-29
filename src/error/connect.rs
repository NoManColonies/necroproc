//! The connect story's failures (§12): the ONE sequence every surface
//! rides — config discovery (where the daemon listens) and the transport
//! ritual (probe, retry/backoff, auto-summon). Neither display nor
//! wording lives here: the verbs map it onto [`cli::Error`], the TUI
//! onto [`tui::Error`] (§14 — per-area enums keep their own voices), so
//! each `From` impl lives beside the surface's enum and the call sites
//! stay a bare `?`.

use snafu::Snafu;

use crate::error::client::ClientError;
use crate::error::config::ConfigError;

/// What standing up a connection can raise — the two layers beneath the
/// story, transparent so each surface's own variants word the line.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub(crate)))]
pub enum ConnectError {
    /// A config file exists but does not parse — discovery cannot
    /// answer, and no daemon the client could find is really listening
    /// on garbage.
    #[snafu(transparent)]
    Config { source: ConfigError },

    /// The transport refused, mid-ritual or at the first probe —
    /// including the auto-summon failing to re-exec.
    #[snafu(transparent)]
    Client { source: ClientError },
}
