//! Client errors: transport failures over the daemon's UDS, HTTP
//! status mapping, SSE protocol breaks, and the auto-summon's re-exec.
//! The connect ritual's retry/backoff collapses every transient transport
//! error into [`ClientError::Connect`] — the LAST failure rides along as
//! the cause; per-call failures after a live connection surface as
//! [`ClientError::Request`].

use std::path::PathBuf;

use snafu::Snafu;

use crate::error::config::ConfigError;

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
    /// error is 404 (unknown process); the write verbs add 409.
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

    /// A frame lied about the wire — it decoded, but its payload is
    /// not the encoding the face promised (the old route's base64,
    /// against a version-skewed daemon). Fatal to the stream: no
    /// resubscribe fixes a wire disagreement. Distinct from
    /// [`ClientError::Stream`] (the transport died) — the frames
    /// arrived; their contents are the lie.
    #[snafu(display("{route}: a frame lied about the wire: {source}"))]
    Wire {
        route: String,
        source: base64::DecodeError,
        backtrace: snafu::Backtrace,
    },

    /// The SSE stream ENDED — the body finished cleanly. The server's
    /// streams never end on purpose, so a clean EOF is the daemon closing
    /// its side: shutdown, crash, or a socket ripped away under a live
    /// connection. Distinct from [`ClientError::Stream`] (the transport
    /// died mid-frame); both mean the same thing to a follower.
    #[snafu(display("stream to {route} ended — the daemon shut down"))]
    StreamEnded {
        route: String,
        backtrace: snafu::Backtrace,
    },

    /// The auto-summon's detached re-exec of `necroproc daemon` failed to
    /// spawn at all (missing binary, fork limits).
    #[snafu(display("could not start the daemon: {source}"))]
    Summon {
        source: std::io::Error,
        backtrace: snafu::Backtrace,
    },

    /// The summon pre-flight's verdict: the config file would kill the
    /// daemon's boot (a catalog fault, a server setting at zero) — raised
    /// BEFORE the exec, so nothing was started. Transparent: the verdict
    /// rides verbatim, the very words `config verify`'s ERROR face shows.
    #[snafu(transparent)]
    SummonConfig { source: ConfigError },

    /// The summon pre-flight's NEVER-FOUND verdict: the config search
    /// ran empty (no `--config`, no `./necroproc.yaml`, no XDG slot),
    /// and the daemon's boot must-reads the fallback slot — a missing
    /// file kills the boot before any socket exists. Raised BEFORE the
    /// exec: nothing started, nothing to clean, and the message names
    /// the exact slot and teaches the seed. [`Self::SummonConfig`]'s
    /// sibling — the found file's faults ride that verdict, the absent
    /// file rides this one.
    #[snafu(display(
        "the config search found nothing, and the daemon's boot must read {slot}: a missing file kills the boot. Seed the slot — `processes: []` alone is a valid grimoire — or pass --config; examples/necroproc.yaml and necroproc.schema.json (`necroproc schema`) are the worked examples",
        slot = slot.display()
    ))]
    SummonUnseeded {
        slot: PathBuf,
        backtrace: snafu::Backtrace,
    },

    /// The summoned daemon exited before serving its first probe — a
    /// boot fault (a bind refusal, a crash in the async half). The real
    /// verdict is in the daemon log; the connect window is not burned on
    /// a socket that will never answer. (A rival-bind race is ruled out
    /// first: the caller probes once before raising this.)
    #[snafu(display(
        "the daemon exited during boot — see {}",
        log.display()
    ))]
    BootDeath {
        log: PathBuf,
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
