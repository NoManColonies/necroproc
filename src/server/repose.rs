use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use super::Farewell;
use super::Shared;
use crate::entity::ProcessName;
use crate::supervisor::Grimoire;
use crate::wire::LifecycleEvent;
use crate::wire::ShutdownResponse;
use axum::Json;
use axum::extract::State;
use tokio::sync::OnceCell;

/// The ONE shutdown path: `POST /shutdown` and the daemon's own ctrl-c
/// both arrive here, and whoever comes first runs the cascade while any
/// later arrival reuses its settle — two triggers, one path, no parallel
/// teardown. The routine is the endpoint's original cascade: release
/// every pin (the structural latches — the last release of each chain
/// fires Drop → kill → the prune cascade), then wait for the grimoire to
/// settle at rest. The stored count is the first (only) run's
/// released-pin total, so a second goodbye reports the same truth
/// without re-walking.
#[derive(Clone)]
pub struct Repose {
    once: Arc<OnceCell<usize>>,
}

impl Repose {
    /// An unarmed path — nothing has walked it yet.
    pub fn new() -> Self {
        Self {
            once: Arc::new(OnceCell::new()),
        }
    }

    /// Lay the crypt to rest — once. Returns the released-pin count of
    /// the run that actually walked; a concurrent or later caller waits
    /// on the same settle and reads the same truth. The FAREWELL is the
    /// caller's, never this routine's: the endpoint fires it from the
    /// settle task's tail into its reply, the daemon fires it into its
    /// exit — both only after this resolves, so the goodbye never
    /// outruns the kill ladders. The
    /// ritual's TAIL is the snapshot dump — after the grimoire rests
    /// (children reaped, screens quiet, captures final), before the
    /// farewell ends the streams and serve's epilogue unlinks the
    /// runtime files: both goodbye triggers walk this one path, so
    /// exactly one dump happens either way.
    pub async fn run(&self, grimoire: &Grimoire) -> usize {
        *self
            .once
            .get_or_init(|| async {
                let unpinned = grimoire.pins.read().len();
                let _ = grimoire
                    .events
                    .send(LifecycleEvent::ShuttingDown { unpinned });
                lay_to_rest(grimoire);
                await_settled(grimoire).await;
                grimoire.dump_snapshots();
                unpinned
            })
            .await
    }
}

impl Default for Repose {
    fn default() -> Self {
        Self::new()
    }
}

/// `POST /shutdown` — lay the whole crypt to rest through the
/// once-guarded [`Repose`] path (release every pin → kill → the prune
/// cascade, wait for the grimoire to settle) — the SAME path the
/// daemon's own ctrl-c walks, whoever arrives first, no parallel
/// teardown — then fire the daemon's [`Farewell`]. The reply leaves
/// only after the children are actually dead and reaped, so the
/// client's finish line is true the moment it prints. Unpinning every
/// root with nothing running is a valid goodbye — the count is simply 0.
pub(super) async fn shutdown_endpoint(
    State(grimoire): State<Shared>,
    State(farewell): State<Farewell>,
    State(repose): State<Repose>,
) -> Json<ShutdownResponse> {
    // THE DETACHED SETTLE: the cascade runs in a task the daemon owns,
    // never in this request. A client dying mid-shutdown (the TUI killed
    // between the request and the reply) drops THIS future — the reply's
    // pipe rips — while the settle task finishes the once-guarded cascade
    // and fires the farewell from its own tail: the goodbye is true even
    // when nobody stays to read the reply. An inline settle would die
    // with the request and strand the daemon — farewell unsent, the
    // graceful shutdown never engaged, the daemon serving past its own
    // goodbye with its listener still answering.
    let settle = tokio::spawn({
        let grimoire = Arc::clone(&grimoire);
        let farewell = farewell.clone();
        async move {
            let unpinned = repose.run(&grimoire).await;
            // The goodbye fires only AFTER the settle (never racing live
            // children): every SSE body ends itself on this watch — a
            // body that never completes would hold the graceful shutdown
            // open forever.
            let _ = farewell.send(true);
            unpinned
        }
    });
    // The belt over the braces: a settle that PANICKED before its tail
    // (a bug, never a client) still fires the farewell from here — the
    // daemon exits rather than hanging past a broken goodbye.
    let unpinned = settle.await.unwrap_or_else(|_| {
        let _ = farewell.send(true);
        0
    });
    Json(ShutdownResponse { unpinned })
}

/// Lay the running horde to rest. Only LIVE nodes flip their `dying`
/// mark — the watchdogs (whose lifetime is their handles') walk the
/// ladders, the banners, the walks, and the cascades. `Idle` nodes
/// never lived: no handle, no watchdog, already at rest — a `dying`
/// mark on one would sit unconsumed and hold the settle open. Corpses
/// (`crashed`/`deps-failed`, seat alive under their pin) get the clean
/// banish. `await_settled` waits for the rest. The pin entries leave
/// (bookkeeping; the marks already command every death). The reply
/// uses the count announced before the first mark.
fn lay_to_rest(grimoire: &Grimoire) {
    grimoire.tasks.stop_all();
    let all: Vec<ProcessName> = grimoire.metadata.read().keys().cloned().collect();
    for name in &all {
        if let Some(meta) = grimoire.metadata(name) {
            meta.state.send_if_modified(|state| {
                if matches!(
                    state,
                    crate::entity::State::Idle
                        | crate::entity::State::Dying
                        | crate::entity::State::Banished
                ) {
                    false
                } else {
                    *state = crate::entity::State::Dying;
                    true
                }
            });
        }
    }
    grimoire.pins.write().clear();
}

/// The cascade's settle window. Kill ladders run in watcher threads
/// (signals → `stop_timeout` grace → SIGKILL → reap), one rung per
/// cascade link — [`crate::supervisor::GATE_TIMEOUT`] is the established generous bound for
/// a full rite. The deadline is a safety valve, not a policy: the daemon
/// is committed to exiting either way, and a child that outlives even
/// this is wedged past SIGKILL's reach.
const REPOSE: Duration = Duration::from_secs(30);
const REPOSE_POLL: Duration = Duration::from_millis(100);

/// Poll [`Grimoire::at_rest`] until the cascade has settled. Async sleep
/// — this runs on a serve-loop worker, never a blocking hold.
async fn await_settled(grimoire: &Grimoire) {
    let deadline = Instant::now() + REPOSE;
    while !grimoire.at_rest() {
        if Instant::now() >= deadline {
            tracing::warn!("the shutdown cascade did not settle in 30s; exiting anyway");
            return;
        }
        tokio::time::sleep(REPOSE_POLL).await;
    }
}
