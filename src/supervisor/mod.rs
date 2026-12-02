//! Per-process lifecycle machinery (docs/architecture.md): `grimoire.rs`
//! (registry + event
//! hub + the summon/pin/restart orchestration), `forest.rs` (closure
//! planning + spawn gates), `spawn.rs` (env-resolution call, portable_pty
//! open, separators), `pump.rs` (per-attempt screen writer), `watcher.rs`
//! (kill/retire/cleanup execution).

pub mod forest;
pub mod grimoire;
pub mod health;
pub mod hooks;
pub mod pump;
pub mod spawn;
pub mod watcher;

pub use forest::GATE_TIMEOUT;
pub use grimoire::Grimoire;
pub use spawn::RaiseReason;
