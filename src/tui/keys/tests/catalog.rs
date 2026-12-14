//! THE KEYBIND CATALOG'S KEYS: `?` opens the active page's listing
//! on both full-window pages — and toggles it: `?` again closes the
//! glass (the modal-toggle family's law), every OTHER key swallowed
//! under it — and the key swallowed under any other modal and under
//! the config gate (the gate law absolute); the glass is read-only
//! — the arrows work its scroll seat, Enter is inert, Esc closes,
//! the outside-click dismisses, a row click is inert (the rows are
//! words, not verbs) — and the wheel rides the same seat.

use crossterm::event::MouseButton;
use ratatui::layout::Rect;

use super::*;

/// The wheel's up notch at an explicit cell.
fn wheel(column: u16, row: u16, up: bool) -> MouseEvent {
    MouseEvent {
        kind: if up {
            MouseEventKind::ScrollUp
        } else {
            MouseEventKind::ScrollDown
        },
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

/// A LEFT press at an explicit cell.
fn click(column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

/// The raised catalog's scroll seat, read out.
fn scroll_of(state: &Session) -> usize {
    match state.modal.as_ref() {
        Some(Kind::Hints { scroll, .. }) => *scroll,
        Some(_) => panic!("the catalog is up — another kind stands"),
        None => panic!("no modal is up"),
    }
}

/// Seed the painted glass — the tests' pre-paint stand-in for a
/// rendered frame (the render is the production writer).
fn seat_glass(state: &mut Session, glass: Rect) {
    state
        .modal
        .as_mut()
        .expect("the catalog is up")
        .modal_glass_slot()
        .expect("the catalog holds a glass")
        .replace(glass);
}

/// `?` OPENS ON BOTH PAGES: the monitor's listing and the
/// dashboard's — the key is GLOBAL chrome, the catalog riding the
/// ACTIVE page's surfaces.
#[test]
fn the_question_mark_opens_the_catalog_on_both_pages() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    let flow = handle_key(
        key(KeyCode::Char('?')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    let Kind::Hints { sections, .. } = state.modal.as_ref().expect("the catalog is up") else {
        panic!("the monitor page raises the catalog");
    };
    assert_eq!(
        sections[0].header, "Monitor",
        "the active page's own listing"
    );

    state.modal = None;
    state.active = Tab::Dashboard;
    let _ = handle_key(
        key(KeyCode::Char('?')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Kind::Hints { sections, .. } = state.modal.as_ref().expect("the catalog is up") else {
        panic!("the dashboard page raises the catalog");
    };
    assert_eq!(
        sections[0].header, "Dashboard",
        "the active page's own listing"
    );
}

/// THE SWALLOWS: a modal up owns the keys (the catalog never stacks
/// — `?` under a confirm is swallowed, the confirm staying), and
/// the config gate owns them before any key (the gate law absolute
/// — `?` under the pending note raises nothing, the gate staying).
#[test]
fn the_catalog_never_stacks_and_the_gate_swallows_the_key() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Some(Kind::confirm("test?", ConfirmAction::Shutdown));
    let _ = handle_key(
        key(KeyCode::Char('?')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        matches!(state.modal, Some(Kind::Confirm { .. })),
        "the confirm stays — the catalog never stacks under a modal"
    );

    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.config_gate = true;
    let flow = handle_key(
        key(KeyCode::Char('?')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(state.config_gate, "the gate stays up");
    assert!(state.modal.is_none(), "no glass rose under the gate");
}

/// THE TOGGLE: `?` a second time closes the glass — the same law
/// the dropdown's Tab, the picker's space, and the logs' `L` ride —
/// and a third press raises it again: the key both opens and closes
/// its own glass, every other key staying swallowed under it.
#[test]
fn the_question_mark_toggles_the_catalog() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    let _ = handle_key(
        key(KeyCode::Char('?')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        state.modal.as_ref().is_some_and(Kind::is_hints),
        "the first `?` raised the catalog"
    );

    let flow = handle_key(
        key(KeyCode::Char('?')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(state.modal.is_none(), "the second `?` closed the glass");

    let _ = handle_key(
        key(KeyCode::Char('?')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        state.modal.as_ref().is_some_and(Kind::is_hints),
        "the third `?` raised it again — the key toggles, both ways"
    );
}

/// THE READ-ONLY GLASS: the arrows work the scroll seat (a row at a
/// time, the zero floor below), Enter is inert (the rows are words,
/// not choices — the glass stays, nothing dispatches), and Esc
/// closes.
#[test]
fn the_arrows_scroll_the_seat_and_enter_stays_inert_and_esc_closes() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    let _ = handle_key(
        key(KeyCode::Char('?')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(scroll_of(&state), 0, "the seat opens at the body's top");
    let _ = handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(scroll_of(&state), 1, "Down advances into the body");
    let _ = handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(scroll_of(&state), 0, "Up returns to the top, floored at 0");
    let _ = handle_key(
        key(KeyCode::Char('j')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(scroll_of(&state), 1, "j advances into the body");
    let _ = handle_key(
        key(KeyCode::Char('k')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(scroll_of(&state), 0, "k returns to the top, floored at 0");

    let flow = handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(state.modal.is_some(), "Enter is inert — the glass stays");

    let flow = handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(state.modal.is_none(), "Esc closes the catalog");
}

/// THE MOUSE: a press off the glass dismisses (the global law), a
/// press on a ROW is inert (the rows are words — nothing seats,
/// nothing dispatches), a press on the corner's `esc` leg fires the
/// keybind through the real dispatch (the glass closes), and the
/// wheel rides the scroll seat.
#[test]
fn the_mouse_dismisses_off_the_glass_and_leaves_the_rows_inert() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    let _ = handle_key(
        key(KeyCode::Char('?')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    // The painted glass: a 40×10 pane standing at (20, 2).
    seat_glass(&mut state, Rect::new(20, 2, 40, 10));

    // Off the glass: the dismiss gesture.
    let flow = handle_mouse(
        click(5, 5),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(state.modal.is_none(), "the outside click dismissed");

    // On a row: inert — the glass stays, nothing seated.
    let _ = handle_key(
        key(KeyCode::Char('?')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    seat_glass(&mut state, Rect::new(20, 2, 40, 10));
    let flow = handle_mouse(
        click(30, 4),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(state.modal.is_some(), "the row click is inert");
    assert_eq!(scroll_of(&state), 0, "the click seated nothing");

    // The wheel: the same scroll seat the arrows work (wheel down
    // advances into the body, wheel up returns to the top).
    let _ = handle_mouse(
        wheel(30, 4, false),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(scroll_of(&state), 3, "wheel down advances the seat");
    let _ = handle_mouse(
        wheel(30, 4, true),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(scroll_of(&state), 0, "wheel up returns the seat");
}

/// THE CORNER'S OWN CLICK: a press on the recorded `esc close` leg
/// fires the keybind through the real dispatch — the glass closes
/// (the modal remap riding free).
#[test]
fn the_corner_leg_fires_its_keybind_through_the_real_dispatch() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    let _ = handle_key(
        key(KeyCode::Char('?')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    seat_glass(&mut state, Rect::new(20, 2, 40, 10));
    // The corner's target, hand-seeded (the render writes them in
    // production — the geometry settles at the render): `esc close`
    // at the glass's bottom border.
    state.hint_hits.push((
        Rect::new(45, 11, 10, 1),
        crate::tui::hint::HintHit {
            surface: crate::tui::hint::HintSurface::HintsHint,
            leg: 0,
            key: KeyCode::Esc,
        },
    ));
    let flow = handle_mouse(
        click(48, 11),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(
        state.modal.is_none(),
        "the corner's esc leg closed the glass"
    );
}
