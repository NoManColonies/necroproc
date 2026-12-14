//! The deferred-dependency gate (item 104): a `deferred: true` process
//! starts only AFTER every dependee raising it has resolved — the
//! reverse of the normal dep gate, whose parents wait for the dep.
//!
//! [`DeferredGate`] is one [`tokio::sync::Semaphore`] paired with one
//! [`tokio::sync::Notify`] and two counters, living on
//! [`super::ProcessMetadata`] as `deferred_gate: Mutex<Arc<DeferredGate>>`
//! — swapped to a fresh gate at `banish()` so incarnations never share
//! permits.
//!
//! THE LEDGER. Every dependee that begins a raise while the deferred
//! process is still pre-spawn CLAIMS one slot: `dependees` grows by one
//! and the pool gains one permit, which the claimant immediately takes
//! back out and holds as a [`DeferredPermit`] (the "I am not resolved
//! yet" mark). So at rest, with `k` unresolved dependees:
//! `dependees == k + settled`, `available == settled`, `held == k`. The
//! deferred process opens when it can take ALL `dependees` permits at
//! once — exactly when nobody holds any — and it drops them straight
//! back (never `.forget()`s), so `available == dependees` again: a later
//! `restart` of the deferred process without a `banish()` re-runs the
//! wait, finds the pool full, and never deadlocks.
//!
//! THE FIFO RACE. tokio's semaphore serves waiters in arrival order: a
//! watchdog already parked on `acquire_many(N)` would eat the one
//! permit a newly arriving dependee adds (before `N` was re-read as
//! `N + 1`). [`DeferredGate::claim`] therefore raises
//! `pending_acquires` and calls `notify_waiters()` first — evicting the
//! watchdog from the semaphore queue — and the watchdog stays OUT of
//! that queue while `pending_acquires > 0`, re-validating
//! `pending_acquires == 0 && dependees == N` on every wake before it
//! believes an acquisition.

use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;

use tokio::sync::Notify;
use tokio::sync::OwnedSemaphorePermit;
use tokio::sync::Semaphore;
use tokio::sync::watch;

use super::ProcessMetadata;
use crate::entity::instruction::ProcessName;
use crate::entity::instruction::State;

/// One dependee's unresolved hold on a deferred dependency's gate. The
/// permit is returned to the pool on drop — the "this dependee settled"
/// signal. Lives on the DEPENDEE's metadata
/// ([`ProcessMetadata::deferred_permits`]) from the claim until the
/// dependee settles or is banished.
pub struct DeferredPermit {
    permit: OwnedSemaphorePermit,
}

impl DeferredPermit {
    /// Whether this permit was claimed on `gate` — a permit on a gate
    /// that `banish()` has since retired is worthless and gets dropped.
    pub fn belongs_to(&self, gate: &DeferredGate) -> bool {
        Arc::ptr_eq(self.permit.semaphore(), &gate.sem)
    }
}

impl std::fmt::Debug for DeferredPermit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DeferredPermit")
    }
}

/// One held permit plus the deferred dep it waits on — the dependee's
/// ledger entry.
#[derive(Debug)]
pub struct DeferredClaim {
    /// The deferred dependency whose gate the permit was claimed on.
    pub dep: ProcessName,
    /// The permit itself.
    pub permit: DeferredPermit,
}

/// The deferred wait's verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeferredWait {
    /// Every dependee has resolved (or none ever claimed — a direct
    /// pin): the deferred process may raise.
    Ready,
    /// The wait was preempted (a kill claimed the node, or the gate was
    /// retired by a banish) — the caller stands down.
    Preempted,
}

/// The per-incarnation barrier: one semaphore (the permit pool), one
/// notify (the queue eviction), and the ledger's two counters.
pub struct DeferredGate {
    sem: Arc<Semaphore>,
    notify: Notify,
    dependees: AtomicU32,
    pending_acquires: AtomicU32,
}

impl std::fmt::Debug for DeferredGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeferredGate")
            .field("dependees", &self.dependees.load(Ordering::SeqCst))
            .field(
                "pending_acquires",
                &self.pending_acquires.load(Ordering::SeqCst),
            )
            .field("available", &self.sem.available_permits())
            .finish()
    }
}

impl DeferredGate {
    /// A fresh gate: zero dependees, zero permits, nobody waiting.
    pub fn new() -> Self {
        Self {
            sem: Arc::new(Semaphore::new(0)),
            notify: Notify::new(),
            dependees: AtomicU32::new(0),
            pending_acquires: AtomicU32::new(0),
        }
    }

    /// Claim one dependee slot and take the permit whose drop signals
    /// this dependee's resolution. `None` when the gate is closed (the
    /// `banish()` reset retired this incarnation) — nothing to hold on.
    ///
    /// The order is the law: raise `pending_acquires` and `dependees`,
    /// add the permit, EVICT the waiter (`notify_waiters`), then take
    /// the permit, and only then lower `pending_acquires` and notify
    /// again. A dropped future (the acquiring task cancelled mid-claim)
    /// still lowers the counter through its guard, so the waiter never
    /// parks forever behind a phantom claimant.
    pub async fn claim(&self) -> Option<DeferredPermit> {
        if self.sem.is_closed() {
            return None;
        }
        self.pending_acquires.fetch_add(1, Ordering::SeqCst);
        let claimant = std::mem::DropGuard::new((), |_| {
            self.pending_acquires.fetch_sub(1, Ordering::SeqCst);
            self.notify.notify_waiters();
        });
        self.dependees.fetch_add(1, Ordering::SeqCst);
        self.sem.add_permits(1);
        self.notify.notify_waiters();
        let permit = Arc::clone(&self.sem).acquire_owned().await.ok()?;
        drop(claimant);
        Some(DeferredPermit { permit })
    }

    /// Wait until every claimed dependee has dropped its permit — with
    /// NO timeout (a deferred process waits as long as its dependees
    /// legitimately take). `holds` is the caller's own command mark: the
    /// moment the state stops carrying it (a kill's `dying`), the wait
    /// preempts. `Ready` at once when nobody ever claimed.
    pub async fn wait(
        &self,
        state_rx: &mut watch::Receiver<State>,
        mut holds: impl FnMut(&State) -> bool,
    ) -> DeferredWait {
        loop {
            if self.sem.is_closed() || !holds(&state_rx.borrow_and_update()) {
                return DeferredWait::Preempted;
            }
            // Register on the notify BEFORE reading the counters, so a
            // claim landing between the read and the park still wakes
            // this task (`enable` makes the registration immediate).
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();

            if self.pending_acquires.load(Ordering::SeqCst) > 0 {
                // A claimant is mid-claim: stay out of the semaphore's
                // queue (its permit is not ours to take) until it lands.
                tokio::select! {
                    biased;
                    changed = state_rx.changed() => {
                        if changed.is_err() || !holds(&state_rx.borrow_and_update()) {
                            return DeferredWait::Preempted;
                        }
                    }
                    _ = &mut notified => {}
                }
                continue;
            }
            let wanted = self.dependees.load(Ordering::SeqCst);
            if wanted == 0 {
                // `claim()` raises `pending_acquires` BEFORE
                // `dependees`: a zero read here could race an in-flight
                // claim that has not counted itself yet.
                if self.pending_acquires.load(Ordering::SeqCst) == 0 {
                    return DeferredWait::Ready;
                }
                continue;
            }

            let acquire = self.sem.acquire_many(wanted);
            tokio::select! {
                biased;
                changed = state_rx.changed() => {
                    if changed.is_err() || !holds(&state_rx.borrow_and_update()) {
                        return DeferredWait::Preempted;
                    }
                }
                _ = &mut notified => {
                    // EVICTED: dropping `acquire` leaves the semaphore's
                    // queue and returns any permits it was granted, so
                    // the arriving claimant is never stuck behind us.
                }
                acquired = acquire => match acquired {
                    Ok(permits) => {
                        // Believable only if the world held still while
                        // we waited: a claim in flight or a changed
                        // count means these permits are not the whole
                        // ledger — hand them back and look again.
                        let clean = self.pending_acquires.load(Ordering::SeqCst) == 0
                            && self.dependees.load(Ordering::SeqCst) == wanted;
                        // Never `.forget()`: the permits return to the
                        // pool, so `available == dependees` holds and a
                        // later restart of this process proceeds at once.
                        drop(permits);
                        if clean {
                            return DeferredWait::Ready;
                        }
                    }
                    Err(_) => return DeferredWait::Preempted,
                },
            }
        }
    }

    /// Retire this gate: no further claim succeeds and every waiter wakes
    /// preempted. The `banish()` reset calls it on the OLD gate, right
    /// before `State::Banished` lands.
    pub fn close(&self) {
        self.sem.close();
        self.notify.notify_waiters();
    }

    /// The ledger's dependee count — the unit pins' inspection window.
    pub fn dependees(&self) -> u32 {
        self.dependees.load(Ordering::SeqCst)
    }

    /// The pool's free permits — the unit pins' inspection window.
    pub fn available_permits(&self) -> usize {
        self.sem.available_permits()
    }
}

impl Default for DeferredGate {
    fn default() -> Self {
        Self::new()
    }
}

/// THE DEPENDEE'S LEDGER — the holds this process carries for the
/// deferred deps it is raising behind. One home for the whole permit
/// life: `pin`/`run_pin` pre-claim onto it, [`super::Grimoire::acquire`]
/// (the drives' Step 0) claims onto it, and the dependee's own watchdog
/// releases everything the moment it settles — or strictly after its
/// banish.
impl ProcessMetadata {
    /// Whether this process already holds a CURRENT permit on `dep`'s
    /// gate (a stale one, from before the dep's banish reset, does not
    /// count — the caller re-claims).
    pub fn holds_deferred(&self, dep: &ProcessName, gate: &DeferredGate) -> bool {
        self.deferred_permits
            .lock()
            .iter()
            .any(|claim| &claim.dep == dep && claim.permit.belongs_to(gate))
    }

    /// Seat one claimed permit on this process's ledger.
    pub fn hold_deferred(&self, dep: ProcessName, permit: DeferredPermit) {
        self.deferred_permits
            .lock()
            .push(DeferredClaim { dep, permit });
    }

    /// Release every held permit — the settle/banish stroke. The vec is
    /// handed back so the caller drops it OUTSIDE the lock (a drop
    /// wakes the deferred dep's watchdog).
    pub fn release_deferred_holds(&self) -> Vec<DeferredClaim> {
        std::mem::take(&mut *self.deferred_permits.lock())
    }

    /// THE DEFERRED WAIT — a `deferred: true` body's own gate: park
    /// until every dependee raising this process has resolved, preempting
    /// the moment `holds` stops matching this process's command mark.
    pub async fn wait_deferred(&self, holds: impl FnMut(&State) -> bool) -> DeferredWait {
        let gate = self.deferred_gate();
        let mut state_rx = self.state.subscribe();
        gate.wait(&mut state_rx, holds).await
    }
}
