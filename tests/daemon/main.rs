//! Black-box suite (docs/development.md's conventions): the real daemon
//! binary against a
//! scrubbed env (`env_clear` + minimal PATH/HOME/TMPDIR), probed with raw
//! HTTP over its Unix socket. The suites walk up the whole surface: the
//! barebone boot + the
//! `NECROPROC_*` env layering; the read surface; the
//! supervisor under the temporary dev trigger; the REAL
//! verb surface: `POST /pin` walks the dependency closure (gated topo
//! spawn), unpin latches and cascades, preset swaps respawn the root and
//! prune abandoned deps, restart revives, a killed dep degrades its
//! dependents (and the sweep's revival recovers them) — all through the
//! wire, with poltergeist children on
//! real PTYs and the no-input guarantee re-proved. Then the
//! REAL client (`rpc::Client`): JSON round-trips + `ApiError` mapping,
//! the lifecycle SSE stream parsed into wire events, the connect
//! ritual's retry window, and auto-summon raising a daemon from nothing
//! (cleaned up via the pid file it publishes). The CLI suite drives the
//! REAL CLI verbs (`status`/`tail`/`dump`/`attach`) as child processes
//! with scrubbed HOME — the same path resolution a user hits — asserting
//! rendered trees, streamed bytes, alt-screen discipline, and the
//! summon-from-nothing chain through the XDG fallback config. The daemon
//! under test gets its own process group, so the harness can lay it to
//! rest gracefully (SIGINT — children pruned) with a SIGKILL fallback.

#[path = "../common/mod.rs"]
mod common;

mod apply;
mod bookends;
mod cascade;
mod categories;
mod checks;
mod cli;
mod config;
mod conflicts;
mod cyclic;
mod deferred;
mod degraded;
mod env;
mod env_files;
mod env_whitelist;
mod gate;
mod helpers;
mod hooks;
mod includes;
mod ledger;
mod operations;
mod output_stream;
mod rederive;
mod retry;
mod screen;
mod seals;
mod seats;
#[cfg(target_os = "linux")]
mod secret;
#[cfg(target_os = "linux")]
mod secrets;
mod server_env;
mod shutdown;
mod snapshots;
mod stats;
mod streams;
mod strip_env_prefixes;
mod summon;
mod swarm;
mod tasks;
mod tree;
mod unpin;
mod version;
mod walks;
mod watches;
mod wires;
mod workspace;
mod workspace_cli;

// The child binds after the parent releases its reservation. All TCP
// fixtures share this gap, including ports chosen from the process id.
fn tcp_permit() -> tokio::sync::SemaphorePermit<'static> {
    static TCP: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    helpers::block_on(TCP.acquire()).unwrap()
}
