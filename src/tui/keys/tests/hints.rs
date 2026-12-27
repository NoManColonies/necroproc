//! THE HINTS ANSWER THE MOUSE: a click on a recorded hint target
//! fires the leg's keybind through the REAL dispatch — the
//! synthesized key event rides every law (the modal remap, the
//! confirm glasses, the quiet laws) — and the motion's hover is pure
//! sight (it bolds, seats nothing, dispatches nothing). The targets
//! here are hand-seeded (the render writes them; [`handle_mouse`]
//! routes them); the recording's own arithmetic is
//! [`crate::tui::hint`]'s pins.

use crossterm::event::KeyCode;
use crossterm::event::KeyModifiers;
use crossterm::event::MouseEvent;
use crossterm::event::MouseEventKind;
use ratatui::layout::Rect;

use super::*;
use crate::tui::hint::HintHit;
use crate::tui::hint::HintSurface;

/// A LEFT press at an explicit cell.
fn click(column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

/// A RIGHT press at an explicit cell — the context gesture.
fn right_click(column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Right),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

/// The mouse's motion at an explicit cell.
fn motion(column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind: MouseEventKind::Moved,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

#[test]
fn catalog_drag_keeps_the_grab_row_until_release_or_replacement() {
    use MouseEventKind::Down;
    use MouseEventKind::Drag;
    use MouseEventKind::Up;
    use crossterm::event::MouseButton::Left;
    use crossterm::event::MouseButton::Right;

    let (mut monitor, mut state, mut driver, mut dashboard) = world();
    let catalog = || {
        let mut kind = Kind::hints(Tab::Dashboard);
        *kind.modal_glass_slot().unwrap() = Some(Rect::new(10, 5, 20, 20));
        kind
    };
    state.modal = Some(catalog());
    let mut send = |state: &mut Session, kind, row| {
        let event = MouseEvent {
            kind,
            ..click(29, row)
        };
        handle_mouse(event, state, &mut monitor, &mut driver, &mut dashboard);
        let Some(Kind::Hints { scroll, .. }) = &state.modal else {
            panic!("catalog closed")
        };
        *scroll
    };
    assert_eq!(send(&mut state, Drag(Left), 40), 0);
    assert_eq!(send(&mut state, Down(Left), 9), 0);
    assert_eq!(send(&mut state, Drag(Left), 12), 4);
    assert_eq!(send(&mut state, Drag(Left), 40), 7);
    assert_eq!(send(&mut state, Up(Left), 40), 7);
    assert_eq!(send(&mut state, Drag(Left), 0), 7);
    assert_eq!(send(&mut state, Down(Left), 24), 7);
    assert_eq!(send(&mut state, Drag(Left), 0), 0);
    send(&mut state, Down(Right), 24);
    assert_eq!(send(&mut state, Drag(Left), 40), 0);
    assert_eq!(send(&mut state, Down(Left), 24), 7);
    assert_eq!(send(&mut state, Down(Left), 5), 0);
    send(&mut state, Down(Left), 5);
    state.modal = Some(catalog());
    assert_eq!(send(&mut state, Drag(Left), 40), 0);
}

/// Seeds one hint target: the footer leg `q quit` at row 23, cells
/// 1..7 (the padded row's own arithmetic).
fn seed_footer_quit(state: &mut Session) {
    state.hint_hits.push((
        Rect {
            x: 1,
            y: 23,
            width: 6,
            height: 1,
        },
        HintHit {
            surface: HintSurface::MonitorFooter,
            leg: 0,
            key: KeyCode::Char('q'),
        },
    ));
}

/// THE REAL DISPATCH: a click on the recorded `q quit` target quits
/// — the synthesized key event rides [`handle_key`]'s own arm, no
/// mouse-specific verb table anywhere.
#[test]
fn the_hint_click_fires_its_keybind_through_the_real_dispatch() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    seed_footer_quit(&mut state);
    let flow = handle_mouse(
        click(3, 23),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(matches!(flow, Flow::Quit), "the leg's keybind spoke");
}

/// THE GROUP'S SPLIT: the `↑/↓ select` label is inert — a click on
/// the words fires nothing (the arm falls through; the flow is the
/// ordinary redraw).
#[test]
fn the_grouped_legs_label_is_inert() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.hint_hits.push((
        Rect {
            x: 3,
            y: 11,
            width: 2,
            height: 1,
        },
        HintHit {
            surface: HintSurface::TableRule,
            leg: 0,
            key: KeyCode::Up,
        },
    ));
    let flow = handle_mouse(
        click(8, 11),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        matches!(flow, Flow::Continue),
        "the label speaks for no key"
    );
    // And the key cells fire.
    let flow = handle_mouse(
        click(4, 11),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        matches!(flow, Flow::Continue),
        "Down dispatches (the dashboard's Down walks nothing at rest)"
    );
}

/// THE BUDGET-DROPPED LEG: nothing recorded, no target — the click
/// falls through to the ordinary arms.
#[test]
fn the_dropped_leg_records_no_hit() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    // Empty sink — the row's budget cut every leg.
    let flow = handle_mouse(
        click(3, 23),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(matches!(flow, Flow::Continue), "no target, no dispatch");
    assert!(state.modal.is_none() && !matches!(flow, Flow::Quit));
}

/// THE RIGHT BUTTON STAYS INERT ON HINTS: the context gesture never
/// fires a keybind (its work is the context menu on the rows).
#[test]
fn the_right_click_stays_inert_on_hints() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    seed_footer_quit(&mut state);
    let flow = handle_mouse(
        right_click(3, 23),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(matches!(flow, Flow::Continue), "right never dispatches");
}

/// THE SYNTHETIC `tab` FLIPS THE DASHBOARD'S FOCUS: the footer leg
/// THE FOCUS LEG'S `tab` CELL FLIPS THE FOCUS: the grouped
/// `tab/←/→ focus` leg's word clicked lands on the dispatch's own
/// arm — the halves' focus flip, exactly the keyboard's gesture (the
/// monitor's `tab procs` opens the dropdown through the same
/// synthesized event; the dispatch IS the table).
#[test]
fn the_tab_leg_flips_the_focus() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    state.hint_hits.push((
        Rect {
            x: 10,
            y: 23,
            width: 10,
            height: 1,
        },
        HintHit {
            surface: HintSurface::DashboardFooter,
            leg: 1,
            key: KeyCode::Tab,
        },
    ));
    handle_mouse(
        click(12, 23),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        dashboard_driver.focus,
        Half::Tree,
        "the leg spoke `tab` and the focus answered"
    );
}

/// THE MONITOR'S `tab procs` LEG OPENS THE DROPDOWN: the same
/// synthesized dispatch — the chooser rises as the key's press
/// would rise it.
#[test]
fn the_tab_procs_leg_opens_the_dropdown() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.hint_hits.push((
        Rect {
            x: 10,
            y: 23,
            width: 9,
            height: 1,
        },
        HintHit {
            surface: HintSurface::MonitorFooter,
            leg: 1,
            key: KeyCode::Tab,
        },
    ));
    handle_mouse(
        click(12, 23),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        matches!(state.modal, Some(Kind::Processes { .. })),
        "the leg spoke `tab` and the dropdown answered"
    );
}

/// THE SYNTHETIC `R` OPENS THE CONFIRM: the batch rite's glass is
/// the deliberate step between the click and the wire — exactly the
/// keyboard's own law.
#[test]
fn the_batch_leg_opens_its_confirm() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.hint_hits.push((
        Rect {
            x: 1,
            y: 23,
            width: 18,
            height: 1,
        },
        HintHit {
            surface: HintSurface::MonitorFooter,
            leg: 3,
            key: KeyCode::Char('R'),
        },
    ));
    handle_mouse(
        click(5, 23),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        matches!(state.modal, Some(Kind::Confirm { .. })),
        "the click met the same glass the key meets"
    );
}

/// THE SYNTHETIC `z` FREEZES: clicking the monitor footer's
/// `z freeze` leg returns the freeze flow — the page framed exactly
/// as the key's press frames it (the loop performs the same
/// handover for both arms; the click is the rite, replayed).
#[test]
fn the_freeze_leg_returns_the_freeze_flow() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Monitor;
    // The pane behind the aim: the freeze frames the chosen parser's
    // screen (the bare fixture's stand-in — the view dispatch's own).
    monitor.attach_parser(&ProcessName::new("api"));
    state.hint_hits.push((
        Rect {
            x: 38,
            y: 23,
            width: 8,
            height: 1,
        },
        HintHit {
            surface: HintSurface::MonitorFooter,
            leg: 3,
            key: KeyCode::Char('z'),
        },
    ));
    let flow = handle_mouse(
        click(40, 23),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        matches!(flow, Flow::Freeze(_)),
        "the leg spoke `z` and the freeze answered"
    );
}

/// THE CORNER'S DISPATCH CLOSES ITS MODAL: a click on the chooser
/// glass's recorded `esc close` fires Esc through the real dispatch
/// — the glass closes. The click rides INSIDE the glass, so the
/// dismissal never sees it: the hint arm's own work.
#[test]
fn the_corner_leg_closes_its_modal() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Some(Kind::hints(state.active));
    // The glass stands (the render writes it; the test stands it in).
    if let Some(glass) = state.modal.as_mut().and_then(Kind::modal_glass_slot) {
        *glass = Some(Rect {
            x: 4,
            y: 1,
            width: 72,
            height: 21,
        });
    }
    // The corner's recorded target: `esc close` right-aligned in the
    // bottom border — its exact cells are the recorder's pins; here
    // the dispatch is the law under test.
    state.hint_hits.push((
        Rect {
            x: 64,
            y: 21,
            width: 9,
            height: 1,
        },
        HintHit {
            surface: HintSurface::HintsHint,
            leg: 1,
            key: KeyCode::Esc,
        },
    ));
    handle_mouse(
        click(68, 21),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        state.modal.is_none(),
        "the corner spoke `esc` and the glass answered"
    );
}

/// THE TOGGLE LEG CLOSES ITS MODAL: the footer leg under a
/// toggleable modal clicked closes it — the dismissal and the
/// toggle's own dispatch agree on the outcome, and the click is
/// consumed either way (it seats nothing, opens nothing).
#[test]
fn the_toggle_leg_closes_its_modal() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Some(Kind::hints(state.active));
    if let Some(glass) = state.modal.as_mut().and_then(Kind::modal_glass_slot) {
        *glass = Some(Rect {
            x: 4,
            y: 1,
            width: 72,
            height: 21,
        });
    }
    state.hint_hits.push((
        Rect {
            x: 1,
            y: 23,
            width: 7,
            height: 1,
        },
        HintHit {
            surface: HintSurface::ModalFooter,
            leg: 0,
            key: KeyCode::Char('D'),
        },
    ));
    handle_mouse(
        click(3, 23),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        state.modal.is_none(),
        "the lone leg spoke and the modal answered"
    );
}

/// THE HOVER SETS AND CLEARS: motion onto a recorded target
/// addresses its (surface, leg); motion off clears. Pure sight —
/// no seating, no dispatch, no modal movement.
#[test]
fn the_hover_sets_and_clears_on_the_recorded_targets() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    seed_footer_quit(&mut state);
    handle_mouse(
        motion(2, 23),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        state.hint_hover,
        Some((HintSurface::MonitorFooter, 0)),
        "the leg under the pointer is the hover's address"
    );
    handle_mouse(
        motion(40, 23),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(state.hint_hover, None, "off the targets the hover clears");
    // The hover moved nothing else: no seat, no verb, no glass.
    assert!(state.modal.is_none());
}

/// A CELL IS ROW OR HINT, NEVER BOTH: motion over an up chooser's
/// rows clears the hint hover even where a target stands — the rows
/// win their own cells.
#[test]
fn the_rows_win_their_cells_over_the_hints() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    if let Some(glass) = state.modal.as_mut().and_then(Kind::modal_glass_slot) {
        *glass = Some(Rect {
            x: 30,
            y: 5,
            width: 20,
            height: 8,
        });
    }
    state.hint_hits.push((
        Rect {
            x: 1,
            y: 23,
            width: 6,
            height: 1,
        },
        HintHit {
            surface: HintSurface::MonitorFooter,
            leg: 0,
            key: KeyCode::Char('q'),
        },
    ));
    state.hint_hover = Some((HintSurface::MonitorFooter, 0));
    handle_mouse(
        motion(35, 6),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        state.hint_hover, None,
        "the row's cell is the row's — the hint hover yields"
    );
}

/// THE STALE TARGET BETWEEN FRAMES: a click on last frame's rect
/// still routes — the render is the one site that always runs, and
/// between frames the recorded geometry is the truth the mouse
/// answers (the strip_hits law's own exposure).
#[test]
fn the_targets_live_between_frames_until_the_render_clears_them() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    seed_footer_quit(&mut state);
    // Motion first: the hover reads the same recorded geometry.
    handle_mouse(
        motion(3, 23),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(state.hint_hover.is_some(), "the records speak");
    // And the click dispatches through them.
    let flow = handle_mouse(
        click(3, 23),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(matches!(flow, Flow::Quit));
}

/// THE HINTS' OWN TOGGLE LEG: the keybind glass joins the toggle-leg
/// family — the footer leg under it speaks `? hint` (the closing key
/// it already answers), and clicking that leg closes the glass
/// through the real dispatch, the toggle law every toggleable modal
/// obeys.
#[test]
fn the_hints_toggle_leg_closes_its_glass() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Some(Kind::hints(Tab::Dashboard));
    if let Some(glass) = state.modal.as_mut().and_then(Kind::modal_glass_slot) {
        *glass = Some(Rect {
            x: 4,
            y: 1,
            width: 72,
            height: 21,
        });
    }
    state.hint_hits.push((
        Rect {
            x: 1,
            y: 23,
            width: 7,
            height: 1,
        },
        HintHit {
            surface: HintSurface::ModalFooter,
            leg: 0,
            key: KeyCode::Char('?'),
        },
    ));
    // THE LEG'S WORDS: the kind itself answers with the toggle's own
    // leg — the footer's row under the glass reads exactly it.
    assert_eq!(
        state.modal.as_ref().and_then(|kind| kind.toggle_leg()),
        Some(("?", "hint")),
        "the hints kind keeps its own closing key's leg"
    );
    handle_mouse(
        click(3, 23),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        state.modal.is_none(),
        "the `? hint` leg spoke and the glass answered"
    );
}
