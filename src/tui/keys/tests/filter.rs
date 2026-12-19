//! The log filter's mouse — the boxes' hover and click. The hover is
//! pure sight (the hugging teeth speak the working cyan at the
//! render; here the session field's law); the click IS the space on
//! the box it chose — the cursor walks there and the box flips, the
//! scroll seat untouched. Both arms route through the render-written
//! rects (the strip_hits law), so the tests seed them by hand — the
//! pre-paint stand-in, the choosers' own fixture move.

use crossterm::event::KeyModifiers;
use crossterm::event::MouseEvent;
use crossterm::event::MouseEventKind;
use ratatui::layout::Rect;

use super::*;

fn press(column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

fn motion(column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind: MouseEventKind::Moved,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

/// The log page's world with the render-written rects stood in by
/// hand: two boxes at known cells (the walk's born seat on Debug,
/// Info beside it), the page active.
fn filter_world() -> (Monitor, Session, MonitorDriver, DashboardDriver) {
    let (monitor, mut state, monitor_driver, dashboard_driver) = world();
    state.active = Tab::Logs;
    state.filter_hits = vec![
        (
            Rect {
                x: 2,
                y: 2,
                width: 13,
                height: 1,
            },
            0,
        ),
        (
            Rect {
                x: 17,
                y: 2,
                width: 10,
                height: 1,
            },
            1,
        ),
    ];
    (monitor, state, monitor_driver, dashboard_driver)
}

/// THE CLICK IS THE SPACE ON THE BOX IT CHOSE: a press inside a
/// box's rect walks the cursor there and flips the box — the next
/// space answers the same box — and the scroll seat never hears it.
/// A press off the boxes (the rules, the body, the chrome) routes
/// nothing.
#[test]
fn the_click_walks_to_the_box_and_flips_it() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = filter_world();
    state.logs.scroll_up(4);

    let flow = handle_mouse(
        press(20, 2), // inside Info's rect
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(matches!(flow, Flow::Continue), "the click is a page verb");
    assert_eq!(state.logs.cursor(), 1, "the cursor walked to the box");
    assert_eq!(
        state.logs.boxes(),
        [true, false, true, true],
        "the clicked box flipped"
    );
    assert_eq!(state.logs.offset(), 4, "the scroll seat untouched");

    // A press off the boxes: nothing moves.
    handle_mouse(
        press(20, 10), // below the strip
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(state.logs.cursor(), 1, "the chrome routes nothing");
    assert_eq!(state.logs.boxes(), [true, false, true, true]);
}

/// THE HOVER IS PURE SIGHT: motion onto a box seats the filter's
/// hover at its index (the render speaks the cyan teeth there) and
/// motion off the boxes clears it; the click's laws are the arm
/// above's — the hover itself seats nothing and flips nothing.
#[test]
fn the_hover_tracks_the_boxes_and_clears_off_them() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = filter_world();

    let flow = handle_mouse(
        motion(20, 2), // inside Info's rect
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(matches!(flow, Flow::Continue), "the hover is pure sight");
    assert_eq!(state.filter_hover, Some(1), "the pointed box hovered");
    assert_eq!(state.logs.cursor(), 0, "the hover never seats the cursor");
    assert_eq!(state.logs.boxes(), [true, true, true, true], "no flip");

    // Motion off the boxes: the hover clears.
    handle_mouse(
        motion(20, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(state.filter_hover, None, "off the boxes clears");
}
