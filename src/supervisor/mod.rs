//! Per-process lifecycle machinery (docs/architecture.md): `grimoire/`
//! (registry + event
//! hub + the summon/pin/restart orchestration — `mod.rs` with the
//! `snapshot`/`summon`/`pin`/`restart`/`relay` categories beside it),
//! `forest.rs` (closure
//! planning + spawn gates), `spawn.rs` (env-resolution call, portable_pty
//! open, separators), `pump.rs` (per-attempt screen writer), `watcher.rs`
//! (kill/retire/cleanup execution), `file_watch.rs` (the per-process
//! watchable-files watcher).

pub mod file_watch;
pub mod forest;
pub mod grimoire;
pub mod health;
pub mod hooks;
pub mod progress;
pub mod pump;
pub mod spawn;
pub mod watcher;

pub use forest::GATE_TIMEOUT;
pub use grimoire::Grimoire;
pub use spawn::RaiseReason;
