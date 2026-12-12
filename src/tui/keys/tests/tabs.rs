//! The tab cycle's pins: `H`/`L` walk the strip WRAPPING both ends
//! — the same global chrome the digits speak — and the config gate
//! holds them back with every verb (the gate precedence's own
//! proof). Split beside the other dispatch pins (the house
//! tests-file pattern).

use super::*;

/// THE STRIP'S RING: `H` previous, `L` next, WRAPPING — from the
/// monitor `L` rides home to the dashboard, from the dashboard `H`
/// wraps back to the monitor. `L` is no longer the diary's key: the
/// press raises no glass, the strip carries the motion.
#[test]
fn the_h_and_l_cycle_the_strip_and_wrap() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    let mut press = |code, state: &mut Session, monitor: &mut Monitor| -> Flow {
        handle_key(
            key(code),
            state,
            monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        )
    };

    // The fixture boots on the monitor: L wraps home to the
    // dashboard, H wraps back — both ends proven from the one seat.
    assert_eq!(state.active, Tab::Monitor, "the fixture's landing");
    assert!(matches!(
        press(KeyCode::Char('L'), &mut state, &mut monitor),
        Flow::Continue
    ));
    assert_eq!(state.active, Tab::Dashboard, "L wrapped home");
    assert!(matches!(
        press(KeyCode::Char('H'), &mut state, &mut monitor),
        Flow::Continue
    ));
    assert_eq!(state.active, Tab::Monitor, "H wrapped forward");

    // The forward gear rides twice: monitor → dashboard → monitor.
    for _ in 0..2 {
        press(KeyCode::Char('L'), &mut state, &mut monitor);
    }
    assert_eq!(state.active, Tab::Monitor, "L wrapped the ring whole");

    // No glass rose: the diary's key is `D` — `L` speaks only the
    // strip now.
    assert!(state.modal.is_none(), "L raised no glass");
    assert!(matches!(
        press(KeyCode::Char('D'), &mut state, &mut monitor),
        Flow::Continue
    ));
    assert!(
        state.modal.as_ref().is_some_and(|kind| kind.is_logs()),
        "D raises the diary the cycle left alone"
    );
}

/// THE GATE'S PRECEDENCE OVER THE CYCLE: a pending config change
/// owns the keyboard — `H`/`L` wait with every verb, the strip
/// frozen until the acknowledge lands. `D` waits too (the diary's
/// toggle is a verb like any other under the note).
#[test]
fn the_gate_holds_the_cycle_and_the_diary() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.config_gate = true;

    for code in [KeyCode::Char('H'), KeyCode::Char('L'), KeyCode::Char('D')] {
        assert!(
            matches!(
                handle_key(
                    key(code),
                    &mut state,
                    &mut monitor,
                    &mut monitor_driver,
                    &mut dashboard_driver,
                    &tee
                ),
                Flow::Continue
            ),
            "{code:?} waits under the note"
        );
        assert_eq!(
            state.active,
            Tab::Monitor,
            "the strip never cycled under the gate"
        );
        assert!(state.modal.is_none(), "no glass rose under the gate");
    }

    // The gate lifts; the cycle answers at once.
    state.config_gate = false;
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('L')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert_eq!(
        state.active,
        Tab::Dashboard,
        "the lifted gate hands the strip back"
    );
}
