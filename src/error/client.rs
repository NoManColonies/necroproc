//! Client errors (§14): transport failures over the daemon's UDS, HTTP
//! status mapping, SSE protocol breaks, and the auto-summon's re-exec.
//! The connect ritual's retry/backoff collapses every transient transport
//! error into [`ClientError::Connect`] — the LAST failure rides along as
//! the cause; per-call failures after a live connection surface as
//! [`ClientError::Request`].

use std::path::PathBuf;

use snafu::Snafu;

/// Everything the rpc transport can raise against a caller (CLI verb,
/// TUI, the E2E suite).
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum ClientError {
    /// The reqwest client could not be built (a malformed socket path is
    /// the only realistic cause — it must be valid UTF-8 for the URI).
    #[snafu(display("could not build the rpc client for {socket}: {source}", socket = socket.display()))]
    Build {
        socket: PathBuf,
        #[snafu(source(from(reqwest::Error, Box::new)))]
        source: Box<reqwest::Error>,
        backtrace: snafu::Backtrace,
    },

    /// The connect ritual's window closed with the daemon still absent.
    /// The final probe's failure rides along as the cause; with
    /// auto-summon configured, the daemon was raised and still never
    /// opened its socket in time.
    #[snafu(display(
        "the daemon never answered on {socket} within {window_secs}s: {source}",
        socket = socket.display()
    ))]
    Connect {
        socket: PathBuf,
        window_secs: u64,
        #[snafu(source(from(ProbeFailure, Box::new)))]
        source: Box<ProbeFailure>,
        backtrace: snafu::Backtrace,
    },

    /// A transport failure mid-call on a connection that was live (the
    /// daemon died under us, the socket was unlinked mid-request).
    #[snafu(display("the call to {route} failed: {source}"))]
    Request {
        route: String,
        #[snafu(source(from(reqwest::Error, Box::new)))]
        source: Box<reqwest::Error>,
        backtrace: snafu::Backtrace,
    },

    /// A call ran past its deadline without finishing — the daemon hung
    /// or the route wedged. JSON calls and the SSE handshake each carry
    /// their own limit; a live SSE stream's body is exempt (it never
    /// ends by design).
    #[snafu(display("{route} exceeded its {limit_secs}s deadline"))]
    CallTimeout {
        route: String,
        limit_secs: u64,
        backtrace: snafu::Backtrace,
    },

    /// The daemon answered with a non-2xx status. The read surface's only
    /// error is 404 (unknown process); the write verbs add 409 (§11).
    /// `message` carries the `ApiError` body's `error` field, falling back
    /// to the raw body when it does not parse.
    #[snafu(display("the daemon refused {route} ({status}): {message}"))]
    Api {
        status: u16,
        route: String,
        message: String,
        backtrace: snafu::Backtrace,
    },

    /// The body was not the JSON the route promises (a DTO mismatch is a
    /// wire bug — the daemon and client versions diverged).
    #[snafu(display("{route} returned malformed JSON: {source}"))]
    Decode {
        route: String,
        source: serde_json::Error,
        backtrace: snafu::Backtrace,
    },

    /// A request body could not be serialized (a `Serialize` impl that
    /// fails mid-write — effectively unreachable for the wire DTOs).
    #[snafu(display("the body for {route} could not be serialized: {source}"))]
    Encode {
        route: String,
        source: serde_json::Error,
        backtrace: snafu::Backtrace,
    },

    /// An SSE stream broke mid-flight (transport death — the parser never
    /// emits errors; malformed frames are skipped per the SSE spec).
    #[snafu(display("the SSE stream for {route} broke: {source}"))]
    Stream {
        route: String,
        #[snafu(source(from(reqwest::Error, Box::new)))]
        source: Box<reqwest::Error>,
        backtrace: snafu::Backtrace,
    },

    /// The SSE stream ENDED — the body finished cleanly. The server's
    /// streams never end on purpose, so a clean EOF is the daemon closing
    /// its side: shutdown, crash, or a socket ripped away under a live
    /// connection. Distinct from [`ClientError::Stream`] (the transport
    /// died mid-frame); both mean the same thing to a follower.
    #[snafu(display("the stream for {route} ended — the daemon went dark"))]
    StreamEnded {
        route: String,
        backtrace: snafu::Backtrace,
    },

    /// The auto-summon's detached re-exec of `necroproc daemon` failed to
    /// spawn at all (missing binary, fork limits).
    #[snafu(display("could not summon the daemon: {source}"))]
    Summon {
        source: std::io::Error,
        backtrace: snafu::Backtrace,
    },
}

/// Why one `/health` probe did not answer success — the connect
/// ritual's retry fuel. A probe timeout is its own kind (the request may
/// still be in flight somewhere); anything else is a reqwest transport
/// failure.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum ProbeFailure {
    #[snafu(display("the probe timed out"))]
    Timeout,

    #[snafu(display("transport: {source}"))]
    Transport { source: reqwest::Error },
}
