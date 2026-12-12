use super::*;

pub use tokio::sync::watch::Receiver;
pub use tokio::sync::watch::channel;

#[test]
fn dropping_a_live_handle_claims_dying_and_sends_nothing() {
    let (handle, mut kill_rx, state_rx) = test_handle("api", State::Alive);
    let name = handle.name.clone();
    drop(handle);

    assert_eq!(*state_rx.borrow(), State::Dying, "the claim is atomic");
    assert_eq!(name.as_str(), "api");
    // THE COMMAND CHANNEL CARRIES NO KILL: the mark is the whole
    // command — the watchdog consumes it from the state watch.
    assert!(
        kill_rx.try_recv().is_err(),
        "the drop sends nothing — the kill rides the state mark"
    );
}

#[test]
fn dropping_a_corpse_handle_claims_dying_the_same_way() {
    // Dead is dead: the distinction (ladder vs quiet pass) belongs to
    // the watchdog's own frame — it knows whether a child exists.
    // The Drop speaks one mark either way.
    let (handle, mut kill_rx, state_rx) =
        test_handle("api", State::Crashed(CrashReason::Exited(Some(1))));
    drop(handle);

    assert_eq!(*state_rx.borrow(), State::Dying);
    assert!(
        kill_rx.try_recv().is_err(),
        "no cleanup event — the watchdog reads its own frame"
    );
}

#[test]
fn a_dying_claim_is_idempotent_the_second_drop_bumps_nothing() {
    // Two handles sharing ONE state watch (the metadata's channel,
    // cloned): the first drop claims `Dying`; the second drop's
    // predicate sees the claim and bumps nothing — no ghost notify
    // on an already-owned kill.
    let (first, _rx, mut state_rx) = test_handle("api", State::Alive);
    // A sender held past both drops: the watch must stay open for
    // the has_changed probe below.
    let _keeper = first.state.clone();
    let shared = first.state.clone();
    let second = ProcessHandle {
        name: ProcessName::new("api"),
        state: shared,
        pid: AtomicU32::new(0),
        spawned_at_ms: AtomicU64::new(0),
        master: Mutex::new(Some(test_master())),
        writer: Mutex::new(None),
        kill_tx: tokio::sync::mpsc::unbounded_channel().0,
        state_lock: Mutex::new(()),
        probe: Mutex::new(None),
    };
    state_rx.borrow_and_update();

    drop(first);
    assert_eq!(
        *state_rx.borrow_and_update(),
        State::Dying,
        "the first claim spoke"
    );

    drop(second);
    assert!(
        !state_rx.has_changed().expect("the watch is open"),
        "the second drop bumped nothing — the predicate refused the \
             already-claimed kill"
    );
}
