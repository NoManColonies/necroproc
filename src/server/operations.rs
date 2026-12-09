//! The global operations registry: every progress face registers here
//! after its verb's initial validation passes, and the registry becomes
//! the progress's second witness — the issuer's stream keeps its face,
//! and every client, issuer or not, reads the same story from
//! `/sse/operations`. The registry drives nothing new: it TAPS the
//! operation's own progress channel (a second receiver the verb hands
//! in at registration) and forwards every stage into its own broadcast —
//! the walk, the drive, and the issuer's stream are untouched.
//!
//! THE MEMBERSHIP LAW: the registry is exclusive to the progress driver
//! — a face registers iff it broadcasts `WalkProgress` (today: restart,
//! revive, pin). Every other verb (unpin, apply, discard,
//! rescan, shutdown) replies directly, exactly as ever; a verb that
//! gains a progress face later joins by the same law.
//!
//! THE REGISTRY LAW: the entry is inserted only AFTER the verb's initial
//! validation passed (today's refusal paths — unknown names, zero
//! candidates) — the registry only ever receives a valid task; a
//! validation error replies to the issuer directly and the registry
//! never hears of it. The entry: an id (a daemon-lifetime counter), the
//! kind, the affected set, the latest stage, the registered stamp. The
//! conclusion broadcasts ONCE — the walk's terminal frame, the payload
//! IS the reply DTO — and the entry leaves the snapshot at that stroke;
//! late subscribers see what is still running, the settled truth reads
//! from `GET /processes`.
//!
//! THE NO-GAPS INVARIANT (the output stream's idiom composed): every
//! mutation broadcasts under the registry's single lock, and a
//! subscriber is attached under the same lock BEFORE the snapshot
//! renders — so an event either predates the lock (its fact is already
//! in the snapshot, and the subscription buffer holding it is drained)
//! or follows it. Exact, the same way the screen streams are.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;

use tokio::sync::broadcast;

use crate::entity::ProcessName;
use crate::util::time::iso8601_utc;
use crate::wire::OperationEvent;
use crate::wire::OperationKind;
use crate::wire::OperationView;
use crate::wire::ValidatedTarget;
use crate::wire::WalkProgress;

/// The feed's ring capacity. One operation speaks a handful of frames (a
/// stage per seam, one conclusion); even a storm of concurrent rites
/// stays far below this — and a subscriber that falls behind is told so
/// and re-syncs from a fresh subscription's snapshot.
const FEED_CAPACITY: usize = 128;

/// The registry: the in-flight entries and the feed they broadcast on.
/// The sender lives here for the daemon's whole life, so the feed's
/// channel never closes — a body ends on the goodbye, never on silence.
pub struct Operations {
    inner: Arc<Mutex<Registry>>,
}

impl Default for Operations {
    fn default() -> Self {
        Self::new()
    }
}

/// The locked half: the entries, the id counter, the feed. Every
/// mutation takes the lock across mutate+send — the no-gaps invariant's
/// one-acquisition contract.
struct Registry {
    entries: BTreeMap<u64, OperationView>,
    next_id: u64,
    feed: broadcast::Sender<OperationEvent>,
}

impl Operations {
    /// An empty registry, the id counter at its first value.
    pub fn new() -> Self {
        let (feed, _quiet) = broadcast::channel(FEED_CAPACITY);
        Self {
            inner: Arc::new(Mutex::new(Registry {
                entries: BTreeMap::new(),
                next_id: 1,
                feed,
            })),
        }
    }

    /// Enter one operation — the verb's validation has PASSED (the
    /// registry only ever receives a valid task), the caller holds the
    /// operation's emitter, and `tap` is the second receiver on its
    /// channel. Inserts the entry, speaks `registered`, and spawns the
    /// forwarding task: every stage the walk speaks updates the entry
    /// and lands on the feed; the terminal concludes — broadcast once,
    /// the entry removed. Runs on the runtime (the pump is a task).
    pub fn register(
        &self,
        kind: OperationKind,
        targets: Vec<ValidatedTarget>,
        tap: broadcast::Receiver<WalkProgress>,
    ) -> u64 {
        let id;
        {
            let mut registry = self.inner.lock().expect("the registry's lock");
            id = registry.next_id;
            registry.next_id += 1;
            let view = OperationView {
                id,
                kind,
                targets,
                stage: None,
                registered_at: iso8601_utc(jiff::Timestamp::now()),
            };
            registry.entries.insert(id, view);
            // Closed cannot happen (the registry holds a sender for
            // life); no subscribers is a quiet drop — the snapshot is
            // the latecomer's face.
            let _ = registry.feed.send(OperationEvent::Registered {
                operation: registry.entries[&id].clone(),
            });
        }
        tokio::spawn(forward(id, Arc::clone(&self.inner), tap));
        id
    }

    /// The no-gaps subscription: the feed's receiver attaches under the
    /// lock, the snapshot (the in-flight list, each with its latest
    /// stage) renders under the same hold, and the receiver's buffer
    /// drains — every drained event predates the snapshot render, its
    /// fact is already in it.
    pub fn subscribe_and_snapshot(
        &self,
    ) -> (broadcast::Receiver<OperationEvent>, Vec<OperationView>) {
        let registry = self.inner.lock().expect("the registry's lock");
        let mut rx = registry.feed.subscribe();
        let snapshot = registry.entries.values().cloned().collect::<Vec<_>>();
        while rx.try_recv().is_ok() {}
        (rx, snapshot)
    }
}

/// The forwarding task — the tap's pump. Every frame the walk speaks:
/// a stage updates the entry and lands on the feed; the terminal
/// concludes (broadcast once, the entry gone, the task done). A lagged
/// tap skips forward — the next frame re-truths the stage. A channel
/// closed WITHOUT a terminal is a walk that cannot happen (the terminal
/// is the walk task's last word), but a vanished operation beats a
/// lingering one: the entry concludes on the synthetic verdict.
async fn forward(id: u64, inner: Arc<Mutex<Registry>>, mut tap: broadcast::Receiver<WalkProgress>) {
    loop {
        match tap.recv().await {
            Ok(frame) if frame.is_terminal() => {
                conclude(&inner, id, frame);
                return;
            }
            Ok(frame) => {
                let mut registry = inner.lock().expect("the registry's lock");
                if let Some(view) = registry.entries.get_mut(&id) {
                    view.stage = Some(frame.clone());
                }
                // Same quiet drop as `registered`: zero subscribers is
                // the snapshot's job, not the feed's problem.
                let _ = registry
                    .feed
                    .send(OperationEvent::Progress { id, stage: frame });
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => {
                conclude(
                    &inner,
                    id,
                    WalkProgress::Failure {
                        node: ProcessName::new(""),
                        reason: "the walk's channel closed without a terminal".to_owned(),
                    },
                );
                return;
            }
        }
    }
}

/// The conclusion — once. The entry leaves the snapshot at this stroke;
/// the guard keeps the once literal (only the conclusion removes).
fn conclude(inner: &Mutex<Registry>, id: u64, terminal: WalkProgress) {
    let mut registry = inner.lock().expect("the registry's lock");
    if registry.entries.remove(&id).is_some() {
        let _ = registry
            .feed
            .send(OperationEvent::Concluded { id, terminal });
    }
}
