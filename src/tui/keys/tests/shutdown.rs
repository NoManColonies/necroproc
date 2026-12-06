//! The shutdown's confirm glass — `s` opens it, the dispatch maps
//! the choice (the confirm row fires the wire, the cancel row and
//! Esc close without one), and the config gate swallows the key like
//! every key that isn't the acknowledge.

use crossterm::event::KeyCode;

use super::*;

/// `s` OPENS THE CONFIRM, CURSOR BORN ON CANCEL: the safe default —
/// the bare Enter is always the close, firing takes the walk plus
/// the Enter. The action rides the variant; the title carries the
/// question.
#[test]
fn s_opens_the_confirm_born_on_cancel() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    let flow = handle_key(
        key(KeyCode::Char('s')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue), "the glass rises quietly");
    let Some(Kind::Confirm {
        action,
        cursor,
        title,
        ..
    }) = state.modal.as_ref()
    else {
        panic!("s opened the confirm glass");
    };
    assert_eq!(*cursor, 1, "the cursor is born on cancel");
    assert_eq!(*action, ConfirmAction::Shutdown);
    assert!(
        title.contains("shut down the daemon?"),
        "the question: {title:?}"
    );
}

/// THE DISPATCH PER CHOICE: Enter on the born cursor (cancel) closes
/// the glass and fires NOTHING; the walk up plus Enter fires the
/// shutdown wire — the future joining the select as a control verb.
#[test]
fn the_dispatch_maps_the_choice() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    handle_key(
        key(KeyCode::Char('s')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );

    // Enter on CANCEL: the glass closes, no wire.
    let flow = handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue), "the cancel closes quietly");
    assert!(state.modal.is_none(), "the glass is gone");

    // Again, the walk up to CONFIRM: the wire goes out.
    handle_key(
        key(KeyCode::Char('s')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let flow = handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        matches!(flow, Flow::Control(_)),
        "the confirm row fires the shutdown verb"
    );
    assert!(state.modal.is_none(), "the glass closed behind the verb");
}

/// ESC CLOSES: the confirm has no toggle key of its own — Esc (and
/// the cancel row) are its closers.
#[test]
fn esc_closes_the_confirm() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    handle_key(
        key(KeyCode::Char('s')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_some());
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none());
}

/// THE GATE SWALLOWS `s`: a pending change's footer note owns the
/// keyboard — the shutdown waits for the acknowledge like every verb
/// that isn't one.
#[test]
fn the_config_gate_swallows_s() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.config_gate = true;
    let flow = handle_key(
        key(KeyCode::Char('s')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(state.modal.is_none(), "no glass rose under the gate");
}
