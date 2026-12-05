use super::*;

/// The seat law, in units, per process: exactly one holder PER
/// process (two processes' holders coexist); the token echo gates on
/// token AND process (one process's grant never authorizes
/// another's resize); the release broadcasts freed — naming the dead
/// lease's process — on the lifecycle hub, and no OTHER process's
/// seat moves; a stale lease dropping after the seat changed hands
/// lets nothing go; the freed seat re-grants instantly.
#[test]
fn the_seat_holds_one_window_per_process_and_the_release_speaks_freed() {
    let (grimoire, _meta) = shared();
    let seat = super::ResizeSeat::new();

    // First claims win; the two processes' holders COEXIST.
    let api = seat
        .claim(grimoire.clone(), ProcessName::new("api"))
        .expect("api's claim wins");
    let web = seat
        .claim(grimoire.clone(), ProcessName::new("web"))
        .expect("web's claim wins beside api's");
    assert!(seat.holds(&ProcessName::new("api"), &api.token));
    assert!(seat.holds(&ProcessName::new("web"), &web.token));

    // A simultaneous second for a HELD process arrives at its seat.
    assert!(
        seat.claim(grimoire.clone(), ProcessName::new("api"))
            .is_none(),
        "a held seat refuses — one window drives the process's geometry"
    );

    // The echo gates on token AND process: api's grant does not
    // authorize web's resize.
    assert!(
        !seat.holds(&ProcessName::new("web"), &api.token),
        "one process's grant is no other process's key"
    );

    // A wrong token neither releases nor speaks.
    seat.release("a-forged-token", &ProcessName::new("api"), &grimoire);
    assert!(seat.holds(&ProcessName::new("api"), &api.token));
    let mut events = grimoire.events.subscribe();
    assert!(
        events.try_recv().is_err(),
        "no broadcast without a real release"
    );

    // The real release: api's token lets api's seat go, freed lands
    // on the hub NAMING api — and web's seat stands untouched.
    seat.release(&api.token, &ProcessName::new("api"), &grimoire);
    assert!(!seat.holds(&ProcessName::new("api"), &api.token));
    assert!(seat.holds(&ProcessName::new("web"), &web.token));
    assert!(
        matches!(
            events.try_recv(),
            Ok(LifecycleEvent::ResizeSeatFreed { process }) if process == ProcessName::new("api")
        ),
        "the release broadcasts freed, naming the dead lease's process"
    );
    assert!(
        events.try_recv().is_err(),
        "no freed for web — the release is scoped to its process"
    );

    // The freed seat re-grants instantly — the next window's
    // pickup. And the STALE lease dropping now (the seat belongs to
    // the new holder) is a no-op: the seat does not move.
    let next = seat
        .claim(grimoire.clone(), ProcessName::new("api"))
        .expect("the freed seat re-grants");
    drop(api);
    assert!(
        seat.holds(&ProcessName::new("api"), &next.token),
        "a stale lease's drop never steals the seat"
    );
    assert!(
        events.try_recv().is_err(),
        "a stale lease's drop broadcast nothing — the seat stands"
    );
    let next_token = next.token.clone();
    drop(next);
    assert!(!seat.holds(&ProcessName::new("api"), &next_token));
    assert!(
        matches!(
            events.try_recv(),
            Ok(LifecycleEvent::ResizeSeatFreed { process }) if process == ProcessName::new("api")
        ),
        "the real drop speaks freed again"
    );
    drop(web);
}
