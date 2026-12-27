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
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    let flow = handle_key(
        key(KeyCode::Char('s')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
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
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    handle_key(
        key(KeyCode::Char('s')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );

    // Enter on CANCEL: the glass closes, no wire.
    let flow = handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(matches!(flow, Flow::Continue), "the cancel closes quietly");
    assert!(state.modal.is_none(), "the glass is gone");

    // Again, the walk up to CONFIRM: the wire goes out — as THE
    // GOODBYE'S FLOW, the page's own (the loop's install arms hand
    // it to [`shutdown::rise`]; the bare windows take it plain).
    handle_key(
        key(KeyCode::Char('s')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    let flow = handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        matches!(flow, Flow::Shutdown(_)),
        "the confirm row fires the goodbye's flow"
    );
    assert!(state.modal.is_none(), "the glass closed behind the verb");
}

/// THE RESTART CHOICE FIRES THE SAME FLOW: the version dialog's
/// restart arms the session's mark AND returns the goodbye's flow —
/// one wire, one page (the bare window's plain install is the
/// loop's own arm; the full window's rise rides [`shutdown::rise`]).
#[test]
fn the_restart_choice_fires_the_same_flow_and_marks_the_session() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    let verdict = crate::rpc::version_verdict(env!("CARGO_PKG_VERSION"), Some("0.9.0"));
    state.modal = Some(Kind::version_mismatch(&verdict));
    let flow = fire_confirm(
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        matches!(flow, Flow::Shutdown(_)),
        "one wire for both glasses"
    );
    assert!(state.restarting, "the settle's restart route is armed");
}

/// THE RISE: the goodbye's flow installed by the loop's arm — the
/// wire in the control slot (a LOUD verb), the page built (the face
/// rolled, the sentence on its opening breath), the footer's note
/// and its wake dropped with them (the page replaces the whole
/// frame), and the pulse arming the loop.
#[test]
fn the_rise_installs_the_wire_and_builds_the_page() {
    let (monitor, mut state, _monitor_driver, _dashboard_driver) = world();
    state.note = Some(Note::new(
        String::from("a refusal"),
        tokio::time::Instant::now(),
    ));
    state.rearm_note();
    crate::tui::shutdown::rise(monitor.shutdown_daemon(), &mut state, monitor.glyphs);
    assert!(state.shutdown.is_some(), "the page stands");
    assert!(!state.control_quiet, "the goodbye is a LOUD verb");
    assert!(
        state.note.is_none() && state.advance_at.is_none(),
        "the footer's voice dropped with its wake"
    );
    assert!(
        state.carousel_wake().is_some(),
        "the pulse arms the carousel's third tenant"
    );
}

/// THE LOCKDOWN: while the page stands every key is swallowed — no
/// verb, no modal, no tab, no acknowledge — ctrl-c alone keeping its
/// reflex (the panicking operator's law under every state).
#[test]
fn every_key_is_dead_under_the_page_but_ctrl_c() {
    check_lockdown(false);
}

#[test]
fn announced_shutdown_locks_keys_except_ctrl_c() {
    check_lockdown(true);
}

fn check_lockdown(announced: bool) {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    if announced {
        crate::tui::shutdown::heard(&mut state, monitor.glyphs, 1);
    } else {
        crate::tui::shutdown::rise(monitor.shutdown_daemon(), &mut state, monitor.glyphs);
    }
    for code in [
        KeyCode::Char('q'),
        KeyCode::Char('s'),
        KeyCode::Char('1'),
        KeyCode::Char('a'),
        KeyCode::Char('D'),
        KeyCode::Tab,
        KeyCode::Enter,
        KeyCode::Esc,
        KeyCode::Up,
    ] {
        let flow = handle_key(
            key(code),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        );
        assert!(matches!(flow, Flow::Continue), "{code:?} is swallowed");
        assert!(state.modal.is_none(), "no glass rises under the page");
    }
    let mut reflex = key(KeyCode::Char('c'));
    reflex.modifiers = KeyModifiers::CONTROL;
    assert!(
        matches!(
            handle_key(
                reflex,
                &mut state,
                &mut monitor,
                &mut monitor_driver,
                &mut dashboard_driver,
            ),
            Flow::Quit
        ),
        "ctrl-c keeps its reflex"
    );
}

/// THE MOUSE IS INERT: wheel, motion, click — the page answers none
/// of it, and stands untouched.
#[test]
fn the_mouse_is_inert_under_the_page() {
    check_mouse(false);
}

#[test]
fn announced_shutdown_locks_the_mouse() {
    check_mouse(true);
}

fn check_mouse(announced: bool) {
    use crossterm::event::MouseButton;
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    if announced {
        crate::tui::shutdown::heard(&mut state, monitor.glyphs, 1);
    } else {
        crate::tui::shutdown::rise(monitor.shutdown_daemon(), &mut state, monitor.glyphs);
    }
    for kind in [
        MouseEventKind::ScrollUp,
        MouseEventKind::ScrollDown,
        MouseEventKind::Moved,
        MouseEventKind::Down(MouseButton::Left),
    ] {
        let flow = handle_mouse(
            MouseEvent {
                kind,
                column: 10,
                row: 5,
                modifiers: KeyModifiers::NONE,
            },
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        );
        assert!(matches!(flow, Flow::Continue), "{kind:?} is consumed");
    }
    assert!(state.shutdown.is_some(), "the page stands untouched");
}

/// ESC CLOSES: the confirm has no toggle key of its own — Esc (and
/// the cancel row) are its closers.
#[test]
fn esc_closes_the_confirm() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    handle_key(
        key(KeyCode::Char('s')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(state.modal.is_some());
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(state.modal.is_none());
}

/// THE GATE SWALLOWS `s`: a pending change's footer note owns the
/// keyboard — the shutdown waits for the acknowledge like every verb
/// that isn't one.
#[test]
fn the_config_gate_swallows_s() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.config_gate = true;
    let flow = handle_key(
        key(KeyCode::Char('s')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(state.modal.is_none(), "no glass rose under the gate");
}
