//! Bottom-layer helpers: logging, paths, socket plumbing, terminal probes.
//!
//! Rule (§14): `util` never imports `entity` or `config` upward — a helper
//! that needs domain types belongs in the domain folder instead.

pub mod ipc;
pub mod logging;
pub mod paths;
pub mod signal;
pub mod term;
pub mod time;
