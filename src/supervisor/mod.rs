//! Per-process lifecycle machinery (§14): `grimoire.rs` (registry/pin-set/
//! prune cascade), `forest.rs` (closure/topo/pin validation), `spawn.rs`
//! (env-resolution call, portable_pty open, separators), `pump.rs`
//! (per-attempt screen writer), `watcher.rs` (`WatchEvent`, kill/cleanup).
//! The core lands in phase 9; pin & forest (two-phase selection → gated
//! topological spawn, preset swap, prune cascade) in phase 10.
