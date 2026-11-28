//! Per-process lifecycle machinery (§14): `grimoire.rs` (registry + event
//! hub — phase 8 brings the metadata catalog; handles/pins/gate/cascade
//! complete it in phase 10), `forest.rs` (closure/topo/pin validation),
//! `spawn.rs` (env-resolution call, portable_pty open, separators), `pump.rs`
//! (per-attempt screen writer), `watcher.rs` (kill/cleanup execution). The
//! core lands in phase 9.

pub mod grimoire;

pub use grimoire::Grimoire;
