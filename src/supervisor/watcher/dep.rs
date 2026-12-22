//! The dependency watch: the watchdog's companion task. ONE per
//! live watchdog (born and buried with it — [`super::run`] spawns it
//! and holds the death sender), it owns the subscription HALF of the
//! lost-dependency law while the watchdog task owns every WRITE:
//!
//! 1. **The selection watch** — the ACTIVE edges, never frozen at
//!    subscribe time. A config apply that rewrites the running
//!    process's `depends_on` re-derives the subscription set: dropped
//!    edges release their forwarders, added edges open theirs AND
//!    re-consult once (a newly-attached dep that is ALREADY dead
//!    flips the parent immediately — the landing law's twin), and a
//!    current set with NO dead dep recovers a sitting
//!    `Degraded(Dependency)` mark (a removed dep stops blocking the
//!    flip-back).
//! 2. **The deps' state watches** — one forwarder task per direct
//!    dep of the active selection, each waking only on that dep's
//!    state change and dropping the bare name onto the shared event
//!    line. The companion decides relevance per event (membership in
//!    the CURRENT selection, the dep's CURRENT verdict) and forwards
//!    the RESOLVED command into the watchdog's command channel,
//!    where the flip serializes behind every other drive — the task
//!    is the mutex.
//!
//! THE TRIGGER SET: a direct dep landing `Crashed(_)` or
//! `DepsFailed` — exactly the old relay herald's set (the swap
//! abort's kill included). A dep's own `Degraded(_)` is NOTHING: the
//! stop is STRUCTURAL — each node watches one hop only, so a
//! dependent never reacts to a mere degradation (P2 stays alive
//! because P1 degraded is not P1 dead). The RECOVERY SCAN: an
//! `Alive` event re-checks ALL direct deps of the current selection
//! — every one must read `Alive` to clear a dependency mark. Unlike
//! the spawn gate, recovery waits for degraded siblings too.

use std::collections::BTreeMap;
use std::sync::Arc;

use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::mpsc::unbounded_channel;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::entity::DegradedReason;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::entity::WatchEvent;
use crate::supervisor::grimoire::Grimoire;

/// THE DEPENDENCY WATCH — run until the watchdog dies (the death
/// watch's sender drops when [`super::run`] returns) or the metadata
/// tears down. Decision task only: it WRITES nothing — the resolved
/// commands travel the watchdog's own channel.
pub(super) async fn run(
    name: ProcessName,
    meta: Arc<ProcessMetadata>,
    grimoire: Arc<Grimoire>,
    cmd: UnboundedSender<WatchEvent>,
    mut death: watch::Receiver<()>,
) {
    let mut selection_rx = meta.selection.subscribe();
    // The live forwarders, keyed by dep name — released and opened by
    // the apply law, one per direct dep of the ACTIVE selection.
    let (event_tx, mut event_rx) = unbounded_channel::<ProcessName>();
    let mut subs: BTreeMap<ProcessName, JoinHandle<()>> = BTreeMap::new();
    // THE FIRST DERIVATION: the selection seated before the watchdog
    // (a respawn re-seats over a retained selection) opens its edges
    // now; the birth mark precedes any flip, so a consult here could
    // only no-op — but the subscriptions must exist from t=0.
    derive(
        &name,
        &grimoire,
        &mut subs,
        &event_tx,
        selection_rx.borrow().as_ref().map(|i| &i.depends_on),
    );

    loop {
        tokio::select! {
            // THE WATCHDOG'S DEATH: the sender's drop (its `run`
            // returned — banish, teardown, metadata death) ends this
            // companion — it never outlives its watchdog.
            _ = death.changed() => break,
            // THE APPLY LAW: the active selection moved — re-derive
            // everything from the CURRENT edges.
            _ = selection_rx.changed() => {
                let wanted = selection_rx
                    .borrow_and_update()
                    .as_ref()
                    .map(|i| i.depends_on.clone())
                    .unwrap_or_default();
                derive(
                    &name,
                    &grimoire,
                    &mut subs,
                    &event_tx,
                    Some(&wanted),
                );
                // THE FULL CONSULT over the fresh set: an added edge
                // already dead flips the parent immediately; a set
                // with NO dead dep unblocks a sitting mark (a removed
                // dep stops blocking the flip-back).
                consult(&meta, &grimoire, &cmd, &wanted);
            }
            // A DEP'S STATE MOVED: decide relevance, forward the
            // resolved command.
            event = event_rx.recv() => {
                let Some(dep) = event else { break };
                // THE STALE-EDGE GUARD: membership in the CURRENT
                // selection — an edge removed mid-flight ignores its
                // stale event.
                let wanted = selection_rx
                    .borrow()
                    .as_ref()
                    .map(|i| i.depends_on.clone())
                    .unwrap_or_default();
                if !wanted.contains(&dep) {
                    continue;
                }
                let Some(dep_meta) = grimoire.metadata(&dep) else {
                    continue;
                };
                let dep_state = dep_meta.state.borrow().clone();
                match dep_state {
                    // THE TRIGGER SET: exactly the old herald's. The
                    // watchdog owns the write and its guards (a live
                    // self rides to `Degraded(Dependency)`, command
                    // states untouched, replays idempotent).
                    State::Crashed(_) | State::DepsFailed => {
                        let _ = cmd.send(WatchEvent::DependencyLost { lost: dep });
                    }
                    // THE RECOVERY SCAN: an alive dep re-checks ALL
                    // direct deps — every one alive recovers a sitting
                    // dependency mark (the guard carries the
                    // self-shape: only a sitting mark is ours to
                    // clear). A dep's own degradation is nothing (the
                    // structural one-hop law).
                    State::Alive
                        if matches!(
                            *meta.state.borrow(),
                            State::Degraded(DegradedReason::Dependency)
                        ) && wanted.iter().all(|dep| {
                            grimoire.metadata(dep).is_some_and(|meta| {
                                matches!(*meta.state.borrow(), State::Alive)
                            })
                        }) =>
                    {
                        let _ = cmd.send(WatchEvent::DependencyRecovered);
                    }
                    // Any other dep shape — rising, hold, banished —
                    // is no verdict of ours.
                    _ => {}
                }
            }
        }
    }
    for handle in subs.values() {
        handle.abort();
    }
}

/// THE SUBSCRIPTION SET, re-derived from the active edges: released
/// edges' forwarders abort; kept edges' forwarders stay (no churn on
/// an unchanged edge); added edges open a forwarder each. The `wanted`
/// may be `None` — the selection's own shape at a first derivation
/// (unselected opens nothing).
/// THE FULL CONSULT — the apply law's re-consult, run over the
/// CURRENT set after every re-derivation: a dead dep present (any
/// edge) forwards the flip-down candidate (a newly-attached dep that
/// is ALREADY dead flips the parent immediately — the landing law's
/// twin); NO dead dep present lets a sitting `Degraded(Dependency)`
/// mark recover (a removed dep stops blocking the flip-back). The
/// watchdog owns both writes and their guards — replays idempotent.
fn consult(
    meta: &Arc<ProcessMetadata>,
    grimoire: &Arc<Grimoire>,
    cmd: &UnboundedSender<WatchEvent>,
    wanted: &[ProcessName],
) {
    let dead = wanted.iter().find(|dep| {
        grimoire.metadata(dep).is_some_and(|meta| {
            matches!(*meta.state.borrow(), State::Crashed(_) | State::DepsFailed)
        })
    });
    if let Some(dead) = dead {
        let _ = cmd.send(WatchEvent::DependencyLost { lost: dead.clone() });
        return;
    }
    if matches!(
        *meta.state.borrow(),
        State::Degraded(DegradedReason::Dependency)
    ) {
        let _ = cmd.send(WatchEvent::DependencyRecovered);
    }
}

fn derive(
    name: &ProcessName,
    grimoire: &Arc<Grimoire>,
    subs: &mut BTreeMap<ProcessName, JoinHandle<()>>,
    event_tx: &UnboundedSender<ProcessName>,
    wanted: Option<&Vec<ProcessName>>,
) {
    let Some(wanted) = wanted else {
        // Unselected: every forwarder releases, the set sits empty.
        for handle in subs.values() {
            handle.abort();
        }
        subs.clear();
        return;
    };
    // RELEASE: the dropped edges.
    subs.retain(|dep, handle| {
        if wanted.contains(dep) {
            true
        } else {
            handle.abort();
            tracing::debug!(name = %name.as_str(), dep = %dep.as_str(), "the dep watch released the dropped edge");
            false
        }
    });
    // OPEN: the added edges — one forwarder per new dep.
    for dep in wanted {
        if subs.contains_key(dep) {
            continue;
        }
        let Some(dep_meta) = grimoire.metadata(dep) else {
            // A name the catalog never held: nothing to watch, the
            // gate names the gap on any raise that cares.
            tracing::warn!(
                name = %name.as_str(),
                dep = %dep.as_str(),
                "the dep watch names a dep the catalog does not hold"
            );
            continue;
        };
        let dep_name = dep.clone();
        let tx = event_tx.clone();
        let mut rx = dep_meta.state.subscribe();
        let handle = tokio::spawn(async move {
            loop {
                if rx.changed().await.is_err() {
                    break;
                }
                if tx.send(dep_name.clone()).is_err() {
                    break;
                }
            }
        });
        tracing::debug!(name = %name.as_str(), dep = %dep.as_str(), "the dep watch opened the added edge");
        subs.insert(dep.clone(), handle);
    }
}
