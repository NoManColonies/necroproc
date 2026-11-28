//! Per-process lifecycle machinery (§14): `grimoire.rs` (registry + event
//! hub + the summon path), `spawn.rs` (env-resolution call, portable_pty
//! open, separators), `pump.rs` (per-attempt screen writer), `watcher.rs`
//! (kill/cleanup execution). Phase 9 lands the core; `forest.rs` (closure/
//! topo/pin validation) and the pin registry complete the grimoire in
//! phase 10.

pub mod grimoire;
pub mod pump;
pub mod spawn;
pub mod watcher;

pub use grimoire::Grimoire;
pub use spawn::RaiseReason;
