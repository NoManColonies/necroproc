use super::*;

/// THE GHOST-NOTIFY LAW: a refused claim (or a skipped cascade
/// flip) bumps NOTHING. `send_modify` notifies even when its
/// closure changes nothing — and to a receiver the notify IS a
/// transition: an armed attempt's verdict evaluator retires on
/// any transition, so a ghost bump from a rival's refused claim
/// stood down a fresh `rising` attempt's watch and left the
/// THE RESTART SEAT'S SLOT LAW: first-come seating (a rival's seat
/// never overwrites), take-once at consumption, and a retraction
/// that removes the caller's OWN seat only (pointer identity — a
/// stranger's stays for its own drive).
#[test]
fn the_restart_seat_installs_takes_once_and_retracts_by_identity() {
    let grimoire = grimoire_from_yaml(
        "processes:\n  - name: api\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
    );
    let name = ProcessName::new("api");
    let mine = Arc::new(RestartPlan {
        prior: State::Alive,
        reason: RaiseReason::ManualRestart,
        birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
        retiring: None,
        swap_refusal: None,
        hold: Default::default(),
    });
    let seated = grimoire.seat_restart(&name, Arc::clone(&mine));
    assert!(Arc::ptr_eq(&seated, &mine), "first come: ours is seated");
    // A rival's install never overwrites a seated plan.
    let rival = Arc::new(RestartPlan {
        prior: State::Crashed(CrashReason::Exited(None)),
        reason: RaiseReason::Revive,
        birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
        retiring: None,
        swap_refusal: None,
        hold: Default::default(),
    });
    let rival_seat = grimoire.seat_restart(&name, Arc::clone(&rival));
    assert!(
        !Arc::ptr_eq(&rival_seat, &rival),
        "the rival's seat is not in the map — ours stands"
    );
    // Take-once.
    let taken = grimoire.take_restart(&name).expect("the drive takes");
    assert!(Arc::ptr_eq(&taken, &mine), "ours is what the drive got");
    assert!(grimoire.take_restart(&name).is_none(), "take-once");
    // The retraction is by pointer identity: ours (never seated over
    // the empty map now) is a no-op, and a stranger's seat survives.
    let re_seated = grimoire.seat_restart(&name, Arc::clone(&rival));
    assert!(Arc::ptr_eq(&re_seated, &rival));
    grimoire.retract_restart(&name, &mine);
    assert!(
        grimoire.take_restart(&name).is_some(),
        "the stranger's seat survives our retraction"
    );
    grimoire.retract_restart(&name, &rival);
    assert!(grimoire.take_restart(&name).is_none());
}

/// THE VERB'S SERIALIZATION, the losing rows: a rival walk's
/// in-flight mark (`Restarting` — the atomic flip beat this verb)
/// and a killer's claim (`Dying`) both refuse the command honestly,
/// the busy state's word, the seat retracted.
#[tokio::test]
async fn the_restart_flip_refuses_the_busy_states() {
    let _cell = crate::test_resources::server().await;
    let grimoire = Arc::new(grimoire_from_yaml(
        "processes:\n  - name: api\n    cmd: /usr/bin/true\n",
    ));
    let name = ProcessName::new("api");
    let meta = grimoire.metadata(&name).expect("configured");

    // A settled instantiation is the verb's scope: the summon
    // runs its raise on the seated watchdog — the settled corpse
    // names its handle (the summon's own return is the keep-alive).
    let summoned = grimoire
        .summon(&name, meta.default_pin(), RaiseReason::Spawn)
        .await
        .expect("the summon");
    let handle = summoned.handle;
    wait_for(|| matches!(*meta.state.borrow(), State::Crashed(_))).await;

    // THE RIVAL'S WALK OWNS THE NODE: a `restarting` mark (a
    // rival's flip won) refuses this verb, the seat retracted.
    grimoire.seat_restart(
        &name,
        Arc::new(RestartPlan {
            prior: State::Alive,
            reason: RaiseReason::ManualRestart,
            birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
            retiring: None,
            swap_refusal: None,
            hold: Default::default(),
        }),
    );
    meta.state.send_replace(State::Restarting);
    let (emitter, _rx) = crate::supervisor::progress::Emitter::channel();
    let err = grimoire
        .restart(&name, Some(&emitter))
        .expect_err("a restarting node refuses");
    assert!(
        matches!(
            &err,
            ForestError::Gate {
                state: State::Restarting,
                ..
            }
        ),
        "the busy state's honest word: {err:?}"
    );
    // THE SLOT LAW AT THE LOSS: the verb's seat never entered the
    // map (first-come — ours was seated first) and its retraction
    // is a no-op; the pre-seated plan STAYS for its own drive.
    assert!(
        grimoire.take_restart(&name).is_some(),
        "the first-come seat survives the losing verb"
    );
    let _ = handle;

    // THE KILLER'S CLAIM: `dying` refuses too.
    meta.state.send_replace(State::Dying);
    let err = grimoire
        .restart(&name, None)
        .expect_err("a dying node refuses");
    assert!(
        matches!(
            &err,
            ForestError::Gate {
                state: State::Dying,
                ..
            }
        ),
        "{err:?}"
    );
}

/// attempt `Rising` forever (the revive wedge). Every
/// claim speaks through `send_if_modified`.
#[test]
fn a_refused_claim_bumps_nothing_the_notify_is_the_transition() {
    let grimoire = grimoire_from_yaml(
        "processes:\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
    );
    let name = ProcessName::new("sleeper");
    let meta = grimoire.metadata(&name).expect("configured");
    let mut rx = meta.state.subscribe();

    // Idle: every command flip refuses — and each refusal must
    // leave the watch untouched. The restart flip's whitelist
    // (live shapes only) is the rite family's atomic step now.
    assert!(
        !grimoire.claim_retry(&name, &meta, &State::Idle, None),
        "Idle is not a hold"
    );
    assert!(
        !rx.has_changed().expect("the watch is open"),
        "a refused claim_retry bumped the watch"
    );
    let idle_flip = meta.state.send_if_modified(|state| {
        if matches!(state, State::Alive | State::Degraded(_) | State::Crashed(_)) {
            *state = State::Restarting;
            true
        } else {
            false
        }
    });
    assert!(!idle_flip, "Idle is not a restart's shape");
    assert!(
        !rx.has_changed().expect("the watch is open"),
        "a refused restart flip bumped the watch"
    );

    // A landed claim DOES notify — the positive control.
    meta.state.send_replace(State::DepsFailed);
    assert!(
        rx.has_changed().expect("the watch is open"),
        "the hold landed"
    );
    rx.borrow_and_update();
    assert!(
        grimoire.claim_retry(&name, &meta, &State::DepsFailed, None),
        "the hold claims"
    );
    assert!(
        rx.has_changed().expect("the watch is open"),
        "the claim spoke"
    );
}
