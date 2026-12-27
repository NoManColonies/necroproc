//! The choosers' hover — the mouse's `Moved` arm. The hover is pure
//! sight: it seats no cursor, fires no verb, closes no glass; it
//! clears the moment the cursor leaves the rows, and with no modal
//! up the motion is inert.

use crossterm::event::KeyModifiers;
use crossterm::event::MouseEvent;
use crossterm::event::MouseEventKind;
use ratatui::layout::Rect;

use super::*;
use crate::entity::PresetName;

fn motion(column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind: MouseEventKind::Moved,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

#[test]
fn search_rule_hover_turns_dim_to_bold_cyan_and_only_left_press_expands() {
    use crossterm::event::MouseButton;
    use ratatui::buffer::Buffer;
    use ratatui::style::Modifier;
    use ratatui::style::Style;
    let (mut monitor, mut state, mut driver, mut dashboard) = world();
    monitor.attach_parser(&ProcessName::new("api"));
    monitor.feed_chosen(b"0\r\n1\r\n2\r\n3\r\n4\r\n5\r\nhit");
    for c in "/hit".chars() {
        monitor.search_key(KeyCode::Char(c)).unwrap();
    }
    let body = Rect::new(2, 3, 20, 14);
    let mut plain = Buffer::empty(Rect::new(0, 0, 24, 20));
    let rule = Rect::new(2, 3, 20, 1);
    plain.set_style(rule, Style::new().add_modifier(Modifier::DIM));
    let paint = |monitor: &mut Monitor| {
        let mut buf = plain.clone();
        let page = monitor.search.as_mut().unwrap();
        page.window(body.height, body.width);
        page.paint_hover(body, &mut buf, false);
        buf
    };
    assert_eq!(paint(&mut monitor), plain);
    let copy = monitor.freeze_page(14, 20);
    let mut send = |event, monitor: &mut Monitor, state: &mut Session| {
        handle_mouse(event, state, monitor, &mut driver, &mut dashboard);
    };
    let pos = motion(21, 3);
    send(pos, &mut monitor, &mut state);
    let mut bold = plain.clone();
    bold.set_style(
        rule,
        Style::new()
            .fg(crate::tui::theme::working())
            .add_modifier(Modifier::BOLD)
            .remove_modifier(Modifier::DIM),
    );
    assert_eq!(paint(&mut monitor), bold);
    assert_eq!(monitor.freeze_page(14, 20), copy);
    send(motion(2, 4), &mut monitor, &mut state);
    assert_eq!(paint(&mut monitor), plain);
    let click = |button| MouseEvent {
        kind: MouseEventKind::Down(button),
        ..pos
    };
    send(click(MouseButton::Right), &mut monitor, &mut state);
    state.modal = Some(Kind::hints(Tab::Monitor));
    send(click(MouseButton::Left), &mut monitor, &mut state);
    assert_eq!(monitor.freeze_page(14, 20), copy);
    state.modal = None;
    send(click(MouseButton::Left), &mut monitor, &mut state);
    assert!(monitor.freeze_page(14, 20).unwrap().contains("@@@ end"));
    send(pos, &mut monitor, &mut state);
    assert_eq!(paint(&mut monitor), plain);
}

/// The test's pre-paint stand-in for the render-written glass (the
/// render is the production writer; the arm hit-tests through the
/// glass, so a stand-in must stand).
fn paint_glass(state: &mut Session, height: u16) {
    if let Some(glass) = state
        .modal
        .as_mut()
        .and_then(|kind| kind.modal_glass_slot())
    {
        *glass = Some(Rect {
            x: 30,
            y: 5,
            width: 20,
            height,
        });
    }
}

fn hover_of(state: &Session) -> Option<usize> {
    match state.modal.as_ref() {
        Some(Kind::Processes { hover, .. })
        | Some(Kind::Presets { hover, .. })
        | Some(Kind::Menu { hover, .. }) => *hover,
        _ => None,
    }
}

/// THE MOVED SET AND CLEAR: motion onto a row seats the hover at
/// that row's index and nothing else — the flow a bare redraw, the
/// glass stays up, the cursor keeps its own seat — and motion off
/// the rows (the below-the-rows glass, the chrome, the pages
/// beyond) clears it again.
#[test]
fn the_hover_tracks_the_rows_and_clears_off_them() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Kind::presets(
        &[
            crate::wire::PresetSummary {
                name: PresetName::new("chant"),
                depends_on: Vec::new(),
                deferred: false,
            },
            crate::wire::PresetSummary {
                name: PresetName::new("hum"),
                depends_on: Vec::new(),
                deferred: false,
            },
        ],
        None,
        &ProcessName::new("web"),
        None,
    );
    paint_glass(&mut state, 4); // the borders plus the two rows

    // Motion onto the second row (the glass's first content row is
    // y 6, the second y 7 — the title border spends y 5).
    let flow = handle_mouse(
        motion(35, 7),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(matches!(flow, Flow::Continue), "the hover is pure sight");
    assert_eq!(hover_of(&state), Some(1), "the second row hovered");
    assert!(state.modal.is_some(), "the glass stays up");
    let cursor = match state.modal.as_ref() {
        Some(Kind::Presets { cursor, .. }) => Some(*cursor),
        _ => None,
    };
    assert_eq!(cursor, Some(0), "the hover never seats the cursor");

    // Motion onto the floor border (the below-the-rows glass — the
    // border line is not a row): the hover clears.
    handle_mouse(
        motion(35, 8),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(hover_of(&state), None, "the chrome is no row");

    // Motion off the glass entirely: still clear.
    handle_mouse(
        motion(2, 2),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(hover_of(&state), None);
}

/// THE HOVER FIRES NOTHING: motion across a verb menu's rows —
/// hover rides them one after another — and the menu stands, its
/// cursor and payloads exactly as they opened. The dispatch is
/// Enter's and the row click's alone.
#[test]
fn the_hover_across_a_menu_dispatches_nothing() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    monitor.summaries[0].state = State::Alive;
    state.modal = Some(Kind::menu(
        &monitor.summaries[0],
        crate::tui::modal::Anchor {
            row: 0,
            band: ratatui::layout::Rect::default(),
        },
    )); // api alive: view, pin, restart
    paint_glass(&mut state, 5); // the borders plus the three rows

    let payload_before = state
        .modal
        .as_ref()
        .and_then(|kind| kind.selected(&monitor.summaries))
        .expect("the menu stands");
    for row in [6, 7, 8, 7] {
        handle_mouse(
            motion(35, row),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        );
    }
    assert_eq!(hover_of(&state), Some(1), "the last motion held");
    assert!(state.modal.is_some(), "the menu stands under the hover");
    assert_eq!(
        state
            .modal
            .as_ref()
            .and_then(|kind| kind.selected(&monitor.summaries)),
        Some(payload_before),
        "no verb fired, no selection moved"
    );
}

/// NO MODAL, NO HOVER: motion over the pages with nothing up is
/// inert — a bare redraw, nothing to hold, nothing to move.
#[test]
fn the_motion_without_a_modal_is_inert() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    let flow = handle_mouse(
        motion(35, 7),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(state.modal.is_none());
}
