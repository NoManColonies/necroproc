//! snafu error types, one module per area (§14). Each phase fills its enum
//! as errors become real; context selectors travel with their enums, and
//! backtraces are on (§14 crate list: snafu `+backtraces`).
//!
//! - `config` — YAML parse, validation (unique names, dep targets, cycles): phase 4
//! - `spawn` — PTY open, env-file reads, `SpawnFailed`: phase 9
//! - `forest` — pin closure validation, gate/action refusals: phase 10
//! - `daemon` — UDS bind, config load, shutdown: phase 7
//! - `client` — connect, HTTP/SSE protocol errors: phase 11
//! - `connect` — the shared connect story both surfaces ride: phase 15
//! - `cli` — the verbs' terminal-side failures (transport rides through): phase 12
//! - `tui` — the TUI's terminal failures (raw mode, alt screen, draws): phase 14

pub mod cli;
pub mod client;
pub mod config;
pub mod connect;
pub mod daemon;
pub mod forest;
pub mod spawn;
pub mod tui;
