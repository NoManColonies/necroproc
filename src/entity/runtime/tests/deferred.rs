//! [`DeferredGate`] concurrency pins: the ledger arithmetic, the FIFO
//! eviction on concurrent arrival, the never-forget restart, the
//! banish reset isolation, and the `Dying` preemption.

use crate::entity::DeferredGate;
use crate::entity::DeferredPermit;
use crate::entity::DeferredWait;
use crate::entity::instruction::State;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

/// A state channel sitting in `Summoning` — the deferred process's own
/// mark while its drive waits.
fn summoning() -> (watch::Sender<State>, watch::Receiver<State>) {
    watch::channel(State::Summoning)
}

/// The raise mark's predicate: only `Summoning` keeps the wait alive.
fn holds(state: &State) -> bool {
    matches!(state, State::Summoning)
}

/// Park a waiter on `gate` and give back its join handle.
fn spawn_waiter(
    gate: Arc<DeferredGate>,
    mut state_rx: watch::Receiver<State>,
) -> tokio::task::JoinHandle<DeferredWait> {
    tokio::spawn(async move { gate.wait(&mut state_rx, holds).await })
}

/// A claim that completes promptly or fails the test (a claim never
/// parks behind the waiter — that is the eviction law's whole point).
async fn claim_now(gate: &DeferredGate) -> DeferredPermit {
    tokio::time::timeout(Duration::from_secs(2), gate.claim())
        .await
        .expect("a claim never parks behind the waiter")
        .expect("the gate is open")
}

#[tokio::test]
async fn zero_dependees_open_at_once() {
    let gate = Arc::new(DeferredGate::new());
    let (_tx, rx) = summoning();
    let verdict = tokio::time::timeout(Duration::from_millis(200), spawn_waiter(gate, rx))
        .await
        .expect("no dependees means no wait")
        .expect("task");
    assert_eq!(verdict, DeferredWait::Ready, "a direct pin starts at once");
}

#[tokio::test]
async fn one_dependee_holds_until_its_permit_drops() {
    let gate = Arc::new(DeferredGate::new());
    let (_tx, rx) = summoning();
    let waiter = spawn_waiter(Arc::clone(&gate), rx);

    let permit = claim_now(&gate).await;
    assert_eq!(gate.dependees(), 1, "one claim counted");
    assert_eq!(gate.available_permits(), 0, "the claimant holds its permit");
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(!waiter.is_finished(), "the dependee has not resolved");

    drop(permit);
    let verdict = tokio::time::timeout(Duration::from_secs(2), waiter)
        .await
        .expect("the drop opens the gate")
        .expect("task");
    assert_eq!(verdict, DeferredWait::Ready);
    assert_eq!(
        gate.available_permits(),
        gate.dependees() as usize,
        "the waiter returned every permit to the pool (never forgot)"
    );
}

#[tokio::test]
async fn many_dependees_need_every_one_to_drop() {
    let gate = Arc::new(DeferredGate::new());
    let (_tx, rx) = summoning();
    let waiter = spawn_waiter(Arc::clone(&gate), rx);

    let a = claim_now(&gate).await;
    let b = claim_now(&gate).await;
    let c = claim_now(&gate).await;
    assert_eq!(gate.dependees(), 3);

    drop(a);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waiter.is_finished(), "two dependees still unresolved");
    drop(b);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waiter.is_finished(), "one dependee still unresolved");
    drop(c);
    let verdict = tokio::time::timeout(Duration::from_secs(2), waiter)
        .await
        .expect("the last drop opens the gate")
        .expect("task");
    assert_eq!(verdict, DeferredWait::Ready);
    assert_eq!(gate.available_permits(), 3);
}

#[tokio::test]
async fn a_late_dependee_arriving_under_a_parked_waiter_is_counted() {
    // THE FIFO RACE: the waiter parks on `acquire_many(1)` while `a`
    // holds the only permit; then `b` claims. A naive `add_permits(1)`
    // would feed the parked waiter and open the gate with `b` still
    // unresolved. The eviction + re-validation must keep it shut.
    let gate = Arc::new(DeferredGate::new());
    let (_tx, rx) = summoning();
    let a = claim_now(&gate).await;
    let waiter = spawn_waiter(Arc::clone(&gate), rx);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waiter.is_finished(), "parked behind `a`");

    let b = claim_now(&gate).await;
    assert_eq!(gate.dependees(), 2);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        !waiter.is_finished(),
        "the late claimant is counted — the gate stays shut"
    );

    drop(a);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(!waiter.is_finished(), "`b` still holds");
    drop(b);
    let verdict = tokio::time::timeout(Duration::from_secs(2), waiter)
        .await
        .expect("both resolved")
        .expect("task");
    assert_eq!(verdict, DeferredWait::Ready);
}

#[tokio::test]
async fn concurrent_claims_never_deadlock_the_waiter() {
    // Seed one hold before the waiter parks (matching `acquire`'s
    // claim-before-wake law), then eight dependees claim concurrently
    // while the waiter re-arms: the `pending_acquires` window must never
    // wedge either side.
    let gate = Arc::new(DeferredGate::new());
    let (_tx, rx) = summoning();
    let seed = claim_now(&gate).await;
    let waiter = spawn_waiter(Arc::clone(&gate), rx);
    tokio::time::sleep(Duration::from_millis(20)).await;

    let mut claims = tokio::task::JoinSet::new();
    for _ in 0..8 {
        let gate = Arc::clone(&gate);
        claims.spawn(async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            claim_now(&gate).await
        });
    }
    let mut held = vec![seed];
    while let Some(permit) = claims.join_next().await {
        held.push(permit.expect("a claim task never panics"));
    }
    assert_eq!(gate.dependees(), 9);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!waiter.is_finished());

    // A second wave: drop all but one permit while a tenth dependee
    // claims concurrently, then drop the last of the first wave — the
    // tenth must still keep the gate shut until it drops.
    let last_of_wave = held.pop().expect("non-empty");
    let gate2 = Arc::clone(&gate);
    let late = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(10)).await;
        claim_now(&gate2).await
    });
    for permit in held.drain(..) {
        drop(permit);
    }
    let tenth = late.await.expect("task");
    drop(last_of_wave);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        !waiter.is_finished(),
        "the tenth claimant keeps the gate shut"
    );
    drop(tenth);
    let verdict = tokio::time::timeout(Duration::from_secs(2), waiter)
        .await
        .expect("the tenth drop opens the gate")
        .expect("task");
    assert_eq!(verdict, DeferredWait::Ready);
    assert_eq!(gate.available_permits(), 10);
}

#[tokio::test]
async fn the_wait_re_runs_cleanly_after_a_restart_without_banish() {
    // CRASH + RESTART, NO BANISH: the first wait consumed nothing (every
    // permit returned), so the second wait on the SAME gate finds the
    // pool full and opens at once — a `.forget()` would deadlock here.
    let gate = Arc::new(DeferredGate::new());
    let (tx, rx) = summoning();
    let permit = claim_now(&gate).await;
    let waiter = spawn_waiter(Arc::clone(&gate), rx);
    drop(permit);
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), waiter)
            .await
            .expect("first wait")
            .expect("task"),
        DeferredWait::Ready
    );

    // The process crashes and restarts in place — the state returns to
    // the raise mark, the gate was never reset.
    tx.send_replace(State::Crashed(crate::entity::CrashReason::Exited(Some(1))));
    tx.send_replace(State::Summoning);
    let mut rx2 = tx.subscribe();
    let verdict = tokio::time::timeout(Duration::from_millis(500), gate.wait(&mut rx2, holds))
        .await
        .expect("the restart's wait never deadlocks");
    assert_eq!(verdict, DeferredWait::Ready);
    assert_eq!(gate.available_permits(), gate.dependees() as usize);
}

#[tokio::test]
async fn the_banish_reset_isolates_incarnations() {
    // A permit on the OLD gate is worthless after the reset: the new
    // gate counts nothing, opens at once, and the old permit's drop
    // moves nothing on the new ledger.
    let old = Arc::new(DeferredGate::new());
    let stale = claim_now(&old).await;
    assert_eq!(old.dependees(), 1);

    old.close();
    let fresh = Arc::new(DeferredGate::new());
    assert!(
        !stale.belongs_to(&fresh),
        "a pre-reset permit never reads as a hold on the new gate"
    );
    let (_tx, rx) = summoning();
    assert_eq!(
        tokio::time::timeout(Duration::from_millis(200), spawn_waiter(fresh, rx))
            .await
            .expect("the fresh incarnation owes no wait")
            .expect("task"),
        DeferredWait::Ready
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(200), old.claim())
            .await
            .expect("a closed gate answers at once")
            .is_none(),
        "a closed gate refuses further claims"
    );
    drop(stale);
    assert_eq!(old.available_permits(), 1, "the old ledger closed cleanly");
}

#[tokio::test]
async fn a_dying_mark_preempts_the_wait() {
    let gate = Arc::new(DeferredGate::new());
    let (tx, rx) = summoning();
    let _held = claim_now(&gate).await;
    let waiter = spawn_waiter(Arc::clone(&gate), rx);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waiter.is_finished(), "parked behind the dependee");

    tx.send_replace(State::Dying);
    let verdict = tokio::time::timeout(Duration::from_millis(500), waiter)
        .await
        .expect("the kill preempts immediately")
        .expect("task");
    assert_eq!(verdict, DeferredWait::Preempted);

    // Already dead at entry: the wait never parks.
    let mut rx2 = tx.subscribe();
    assert_eq!(
        tokio::time::timeout(Duration::from_millis(200), gate.wait(&mut rx2, holds))
            .await
            .expect("no park"),
        DeferredWait::Preempted
    );
}

#[tokio::test]
async fn a_dying_mark_racing_the_opening_permit_never_reports_ready() {
    // The permit drops and `Dying` lands together: whichever wakes the
    // waiter first, the state check wins — a preempted drive must never
    // read `Ready` and raise over a kill.
    for _ in 0..20 {
        let gate = Arc::new(DeferredGate::new());
        let (tx, rx) = summoning();
        let permit = claim_now(&gate).await;
        let waiter = spawn_waiter(Arc::clone(&gate), rx);
        tokio::time::sleep(Duration::from_millis(5)).await;
        drop(permit);
        tx.send_replace(State::Dying);
        let verdict = tokio::time::timeout(Duration::from_secs(2), waiter)
            .await
            .expect("the race settles")
            .expect("task");
        assert_eq!(verdict, DeferredWait::Preempted, "the kill owns the flow");
    }
}
