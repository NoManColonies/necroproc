//! necroproc — a necromantic process manager.
//!
//! One binary, several roles: the bare TUI, client verbs, `daemon`,
//! `schema`. The
//! daemon raises processes behind PTYs and shepherds their lifecycle; clients
//! speak to it over a Unix domain socket. The authoritative design lives in
//! this repository's docs: `README.md` + `docs/` (architecture, laws,
//! protocol, development).
//!
//! Layering, bottom-up (no cycles): `util`/`entity` → `error` (+ `secret`) →
//! `config` (+ `schema`, `wire`) → `supervisor` → `server` → `daemon`; client
//! side `wire`/`util` → `rpc` → `cli`/`tui`. `main.rs` dispatches to all roles.

// Crate lint gates: sync locks are `parking_lot` (no poisoning) and
// must never be held across an `.await`.
#![warn(clippy::await_holding_lock)]
#![warn(unsafe_code)]

// Unix-only: the daemon binds a Unix domain socket and drives children
// through PTYs with signals — Windows is out of scope.
#[cfg(not(unix))]
compile_error!(
    "necroproc is unix-only: it depends on Unix domain sockets and PTY signal semantics."
);

pub mod cli;
pub mod config;
pub mod daemon;
pub mod entity;
pub mod error;
mod owner;
pub mod rpc;
pub mod screen;
pub mod secret;
pub mod server;
pub mod supervisor;
#[cfg(test)]
mod test_resources;
pub mod tui;
pub mod util;
pub mod wire;
