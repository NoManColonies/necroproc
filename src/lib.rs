//! necroproc — a necromantic process manager.
//!
//! One binary, several roles: client verbs, `tui`, `daemon`, `schema`. The
//! daemon raises processes behind PTYs and shepherds their lifecycle; clients
//! speak to it over a Unix domain socket. The authoritative design lives in
//! the plan file (§14 repo layout, §15 phase list).
//!
//! Layering, bottom-up (no cycles): `util`/`entity` → `error` → `config` (+
//! `schema`, `wire`) → `supervisor` → `server` → `daemon`; client side
//! `wire`/`util` → `rpc` → `cli`/`tui`. `main.rs` dispatches to all roles.

// Crate lint gates (§14): sync locks are `parking_lot` (no poisoning) and
// must never be held across an `.await`.
#![warn(clippy::await_holding_lock)]
#![warn(unsafe_code)]

// Unix-only (§1): the daemon binds a Unix domain socket and drives children
// through PTYs with signals — Windows is out of scope for v1.
#[cfg(not(unix))]
compile_error!(
    "necroproc is unix-only: it depends on Unix domain sockets and PTY signal semantics."
);

pub mod cli;
pub mod config;
pub mod daemon;
pub mod entity;
pub mod error;
pub mod rpc;
pub mod server;
pub mod supervisor;
pub mod tui;
pub mod util;
pub mod wire;
