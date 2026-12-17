//! snafu error types, one module per area. Each area fills its enum
//! as errors become real; context selectors travel with their enums, and
//! backtraces are on (snafu `+backtraces`).
//!
//! - `config` — YAML parse, validation (unique names, dep targets, cycles)
//! - `spawn` — PTY open, env-file reads, `SpawnFailed`
//! - `forest` — pin closure validation, gate/action refusals
//! - `secret` — the keychain reads: unavailable, not found, refused, io
//! - `daemon` — UDS bind, config load, shutdown
//! - `client` — connect, HTTP/SSE protocol errors
//! - `connect` — the shared connect story both surfaces ride
//! - `cli` — the verbs' terminal-side failures (transport rides through)
//! - `tui` — the TUI's terminal failures (raw mode, alt screen, draws)

pub mod cli;
pub mod client;
pub mod config;
pub mod connect;
pub mod daemon;
pub mod forest;
pub mod secret;
pub mod spawn;
pub mod tui;
