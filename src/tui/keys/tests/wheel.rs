//! The wheel moves the CONTENT, the keys own the cursor (item 109):
//! the table's offset steps seated or not — one law — and the open
//! chooser's STORED window steps under a steady cursor, clamped at
//! both ends by the glass's own budget. The confirm glass has no
//! window: its notch swallowed, 108's immunity standing. The keys
//! park a drifted window back on the cursor (the settle law at key
//! time); the render clamps only. The unseated free look's raw-step
//! pins live in `dash.rs`; this is the wheel's own file.

use ratatui::layout::Rect;

use super::*;

/// One wheel notch at a cell — the chooser arms route wherever the
/// pointer sits (a modal owns the mouse as it owns the keys), the
/// dashboard's halves by the surface under the cursor.
fn wheel(up: bool, column: u16, row: u16) -> MouseEvent {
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

#[test]
fn workspace_wheel_and_click_count_markers_and_skip_folded_members() {
    let (mut monitor, mut state, mut driver, mut dashboard) = world();
    state.active = Tab::Dashboard;
    dashboard.focus = Half::Table;
    dashboard.table_area = Rect::new(0, 4, 80, 5);
    dashboard.table_budget = 2;
    monitor.summaries = ["a/a", "a/b", "b/a", "b/b", "c/a", "c/b"]
        .map(|name| summary(name, State::Alive))
        .to_vec();
    let mut press = wheel(false, 30, 6);
    handle_mouse(press, &mut state, &mut monitor, &mut driver, &mut dashboard);
    assert_eq!((dashboard.table_scroll, dashboard.hover), (3, Some(3)));
    press.kind = MouseEventKind::Down(crossterm::event::MouseButton::Left);
    handle_mouse(press, &mut state, &mut monitor, &mut driver, &mut dashboard);
    assert!(dashboard.folded.contains("b"));
    assert_eq!(dashboard.table_selected, Some(3));
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut driver,
        &mut dashboard,
    );
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut driver,
        &mut dashboard,
    );
    assert!(dashboard.folded.contains("c"));
    assert!(state.modal.is_none());
}

/// The wheel's world: a nine-row grove (the glass ceilings need rows
/// to step over — the fixture's two would fit whole), the session
/// and the drivers — the dispatch's stand-ins.
fn grove() -> (Monitor, Session, MonitorDriver, DashboardDriver) {
    let names: Vec<String> = (1..=9).map(|index| format!("p{index}")).collect();
    let summaries: Vec<ProcessSummary> = names
        .iter()
        .map(|name| summary(name, State::Idle))
        .collect();
    let monitor = Monitor::fixture(summaries, Some(ProcessName::new("p1")));
    let seat: SeatToken = Arc::new(parking_lot::Mutex::new(None));
    let mut state = Session::new(seat, Tab::Monitor);
    state.active = Tab::Monitor;
    let monitor_driver = MonitorDriver::new(tee_redraw(), &monitor.summaries, 0);
    let dashboard_driver = DashboardDriver::new(
        Box::pin(tokio_stream::pending()),
        &monitor.summaries,
        0,
        Vec::new(),
    );
    (monitor, state, monitor_driver, dashboard_driver)
}

/// A nine-preset summary — the picker's wheel needs rows to step
/// over (the fixture's two would fit whole).
fn preset_rich(name: &str) -> ProcessSummary {
    let mut rich = summary(name, State::Idle);
    rich.presets = (1..=9)
        .map(|index| crate::wire::PresetSummary {
            name: crate::entity::PresetName::new(format!("{name}-p{index}")),
            depends_on: Vec::new(),
            deferred: false,
        })
        .collect();
    rich
}

/// A nine-row category registry — the category dialog's window over
/// a list long enough for the ceiling to show.
fn category_catalog() -> Vec<crate::wire::CategorySummary> {
    (1..=9)
        .map(|index| crate::wire::CategorySummary {
            name: crate::entity::CategoryName::new(format!("c{index}")),
            members: Vec::new(),
        })
        .collect()
}

/// The open snapshot chooser's cursor — the index the keys own (the
/// dropdown's name cursor reads through [`cursor_of`]).
fn chooser_cursor(state: &Session) -> usize {
    match state.modal.as_ref() {
        Some(Kind::Presets { cursor, .. }) | Some(Kind::Menu { cursor, .. }) => *cursor,
        Some(Kind::Categories { cursor, .. }) => *cursor,
        _ => panic!("the snapshot chooser is up"),
    }
}

/// The open chooser's STORED window — the wheel's own referent.
fn window_of(state: &Session) -> usize {
    match state.modal.as_ref() {
        Some(Kind::Processes { window, .. })
        | Some(Kind::Presets { window, .. })
        | Some(Kind::Menu { window, .. })
        | Some(Kind::Categories { window, .. }) => {
            window.expect("a painted glass has a parked window")
        }
        _ => panic!("a chooser is up"),
    }
}

/// A painted glass slot for the unit world — six rows tall, four
/// data rows: the ceiling sits at `len − 4`.
fn seed_glass(state: &mut Session) {
    *state
        .modal
        .as_mut()
        .expect("the chooser is up")
        .modal_glass_slot()
        .expect("the chooser owns a glass slot") = Some(Rect {
        x: 20,
        y: 5,
        width: 40,
        height: 6,
    });
}

/// THE TABLE'S WHEEL IS ONE LAW — SEATED OR NOT, THE OFFSET STEPS
/// AND ONLY THE HOVER FOLLOWS: the cursor and the focus hold through
/// a seated notch (the old walk retired), the hover re-hit-testing
/// at the wheel's own cell (the rows moved under the pointer). The
/// unseated free look's raw-step pins live in `dash.rs`; this is the
/// wheel's own file.
#[test]
fn the_table_wheels_the_offset_and_nothing_else_moves() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = grove();
    state.active = Tab::Dashboard;
    // The render-written geometry: the tree on the upper half, the
    // table on the lower (dash.rs's own stand-in).
    dashboard_driver.tree_area = Rect {
        x: 0,
        y: 5,
        width: 80,
        height: 5,
    };
    dashboard_driver.table_area = Rect {
        x: 0,
        y: 12,
        width: 80,
        height: 5,
    };
    // Seated at row 0, a hover seeded, the focus on the tree, the
    // offset seeded — none of it moves but the offset and the hover's
    // follow.
    dashboard_driver.table_selected = Some(0);
    dashboard_driver.hover = Some(1);
    dashboard_driver.focus = Half::Tree;
    dashboard_driver.table_scroll = 5;

    handle_mouse(
        wheel(false, 30, 15),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        dashboard_driver.table_scroll, 8,
        "the seated wheel stepped the offset — the content moved"
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(0),
        "the seat holds — the wheel never walks the cursor"
    );
    assert_eq!(
        dashboard_driver.hover,
        Some(8),
        "the hover followed the wheel — row 15's strip now paints index 8"
    );
    assert_eq!(
        dashboard_driver.focus,
        Half::Tree,
        "the focus untouched — the wheel is not a walk"
    );

    // UNSEATED, THE SAME LAW: a fresh world, the same notch, the
    // same step — no branch on the seat.
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = grove();
    state.active = Tab::Dashboard;
    dashboard_driver.tree_area = Rect {
        x: 0,
        y: 5,
        width: 80,
        height: 5,
    };
    dashboard_driver.table_area = Rect {
        x: 0,
        y: 12,
        width: 80,
        height: 5,
    };
    dashboard_driver.focus = Half::Tree;
    handle_mouse(
        wheel(false, 30, 13),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_scroll, 3, "the free look stepped");
    assert_eq!(dashboard_driver.table_selected, None, "no seat was lit");
    assert_eq!(dashboard_driver.focus, Half::Tree, "the focus untouched");

    // THE RENDER CLAMPS ONLY: a drifted offset comes back legal
    // (the ceiling) and never dragged onto the cursor — the keys'
    // settle is the drag's one seat.
    let mut scroll = 20;
    crate::tui::driver::settle_table_view(&mut scroll, 5, 9, None);
    assert_eq!(scroll, 5, "the render clamped the drift to the ceiling");
    crate::tui::driver::settle_table_view(&mut scroll, 5, 9, Some(0));
    assert_eq!(scroll, 0, "the keys' settle dragged it home");
}

/// EVERY WALKING CHOOSER WHEELS ITS WINDOW, THE CURSOR HOLDS: the
/// dropdown, the picker and the category dialog step the STORED
/// window three rows a notch — clamped at 0 and the glass's own
/// ceiling (`len − budget`), wherever the pointer sits. The menu's
/// three rows fit whole: its window never moves (a short glass
/// never scrolls). The cursor never moves by wheel.
#[test]
fn each_chooser_wheels_its_window_and_the_cursor_holds() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = grove();

    // THE DROPDOWN: the window walks, the cursor born on the
    // anchored p1 holds through every notch.
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    seed_glass(&mut state);
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(window_of(&state), 3, "one notch stepped the window three");
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p1"),
        "the cursor held — the wheel moves the content"
    );
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        window_of(&state),
        5,
        "the ceiling clamped the second notch (9 − 4)"
    );
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(window_of(&state), 5, "the ceiling is a wall");
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(window_of(&state), 2, "one notch back up");
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(window_of(&state), 0, "the floor is a wall too");
    state.modal = None;

    // THE PICKER: nine presets, the same window and walls.
    let rich = preset_rich("p1");
    state.modal = Kind::presets(&rich.presets, None, &rich.name, None);
    seed_glass(&mut state);
    for expected in [3, 5, 5] {
        handle_mouse(
            wheel(false, 40, 10),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        );
        assert_eq!(
            window_of(&state),
            expected,
            "the picker's window stepped and clamped at the ceiling"
        );
    }
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(window_of(&state), 2, "the picker's window walked back up");
    assert_eq!(chooser_cursor(&state), 0, "the picker's cursor held");
    state.modal = None;

    // THE MENU: three rows fit whole — the wheel answers, the window
    // never moves (a short glass never scrolls), the cursor holds.
    state.modal = Some(Kind::menu(&monitor.summaries[0], seat(0)));
    seed_glass(&mut state);
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(window_of(&state), 0, "the fitting glass never scrolls");
    assert_eq!(chooser_cursor(&state), 0, "the menu's cursor held");
    state.modal = None;

    // THE CATEGORY DIALOG: nine rows, the same window and walls —
    // and nothing dispatched (its verbs are its own keys).
    let catalog = category_catalog();
    state.modal = Kind::categories(&catalog);
    seed_glass(&mut state);
    for expected in [3, 5, 5] {
        handle_mouse(
            wheel(false, 40, 10),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        );
        assert_eq!(
            window_of(&state),
            expected,
            "the dialog's window stepped and clamped at the ceiling"
        );
    }
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(window_of(&state), 2, "the dialog's window walked back up");
    assert!(state.modal.is_some(), "the dialog never closed itself");
}

/// THE DROPDOWN'S WHEEL RIDES THE SEARCHED SET — STANDING OR
/// EDITING: while the mode edits the arrows walk the cursor over
/// the SEARCHED set, and the wheel steps the STORED window over the
/// same space; the typing's reseat re-parks the window (the settle
/// rides the value change), and a one-row set has nowhere to go.
#[test]
fn the_dropdown_wheels_the_searched_set_standing_or_editing() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = grove();
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    seed_glass(&mut state);

    // EDIT MODE: `/` opens, `p` types — every row matches, the
    // reseat's settle parks the window on the anchored cursor.
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_key(
        key(KeyCode::Char('p')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        state.modal.as_ref().is_some_and(Kind::search_editing),
        "the mode edits"
    );
    assert_eq!(window_of(&state), 0, "the typing parked the window");
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        window_of(&state),
        3,
        "the wheel stepped the searched set's window in edit mode"
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p1"),
        "the cursor held through the edit-mode notch"
    );

    // SUBMIT: the mode ends, the query stands — the wheel keeps the
    // searched set as its space, the ceiling still the glass's own.
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        state.modal.as_ref().is_some_and(Kind::search_standing),
        "the query stands"
    );
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(window_of(&state), 5, "the standing query's ceiling");

    // THE NARROWED SET: the query amends to `p9` — one row — the
    // reseat's settle parking the window at the one row's ceiling
    // (0), and the wheel holds there both ways.
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_key(
        key(KeyCode::Char('9')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(cursor_of(&state).as_deref(), Some("p9"), "the one match");
    assert_eq!(window_of(&state), 0, "the one-row set parks at 0");
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        window_of(&state),
        0,
        "the one-row set is all wall — the cursor never moved"
    );
    assert_eq!(cursor_of(&state).as_deref(), Some("p9"));
}

/// THE DRIFTED ROW COMES TO THE VIEWPORT — THE VIEW HOLDS: two
/// notches scroll the content past the steady cursor (it drifts out
/// of the glass), and the first Arrow HOPS THE CURSOR onto the
/// nearest in-view row (the margin's air included) — the window
/// standing where the wheel left it (the old rescue rewound the
/// whole scroll to where it began: the operator's catch). The next
/// arrow walks from the visible row, the interior settle quiet. The
/// un-parked window derives on the first key too: a deep cursor
/// before any paint parks the window at its ceiling.
#[test]
fn the_drifted_row_comes_to_the_viewport_and_the_view_holds() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = grove();
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    seed_glass(&mut state);

    // THE DRIFT: two notches, the window at the ceiling (5), the
    // cursor's row scrolled away.
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(window_of(&state), 5, "the window drifted to the ceiling");
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p1"),
        "the cursor held through the drift"
    );

    // THE HOP: one Arrow — the cursor comes to the viewport's top
    // edge (offset 5, the margin's one rung of air at budget 4:
    // row 6 = p7), the WINDOW HOLDS at the ceiling.
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p7"),
        "the arrow hopped the cursor into the viewport"
    );
    assert_eq!(
        window_of(&state),
        5,
        "the view held — the scroll never rewound"
    );

    // THE WALK RESUMES: the next arrow steps from the visible row,
    // the settle quiet (the interior holds the window).
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p8"),
        "the walk resumed from the visible row"
    );
    assert_eq!(window_of(&state), 5, "the interior settle left the window");

    // THE HOP FROM BELOW: a fresh glass, the cursor walked deep (the
    // settles parking the window at the ceiling), then the wheel UP
    // drifts it out — the cursor below the view — and one Arrow hops
    // it to the viewport's bottom edge, the view holding at the top.
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    seed_glass(&mut state);
    for _ in 0..8 {
        handle_key(
            key(KeyCode::Down),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        );
    }
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p9"),
        "the walk landed on the last row"
    );
    assert_eq!(
        window_of(&state),
        5,
        "the deep walk parked the window at the ceiling"
    );
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(window_of(&state), 0, "the wheel drifted the window home");
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p9"),
        "the cursor held through the drift"
    );
    handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p3"),
        "the arrow hopped the cursor to the viewport's bottom edge"
    );
    assert_eq!(window_of(&state), 0, "the view held through the hop too");
}

/// THE HOVER FOLLOWS THE WHEEL: a notch moves the rows under the
/// pointer, and the wheel's arm re-hit-tests at the wheel's own
/// cell — the cyan carets track whichever row now rests there. A
/// pointer on the chrome clears the hover, as motion does. Every
/// surface: the open chooser, the dashboard's table, the sidebar's
/// column. The cursor never moves by wheel.
#[test]
fn the_hover_follows_the_wheel_on_every_surface() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = grove();

    // THE CHOOSER: the hover seeded on p1's row, one notch with the
    // pointer on the glass's first body row — the window stepped 3,
    // so that strip now paints index 3; the hover re-seats onto it.
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    seed_glass(&mut state);
    state
        .modal
        .as_mut()
        .expect("the dropdown is up")
        .set_hover(Some(0));
    handle_mouse(
        wheel(false, 30, 6),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    let hover_of = |state: &Session| match state.modal.as_ref() {
        Some(Kind::Processes { hover, .. }) => *hover,
        _ => panic!("the dropdown is up"),
    };
    assert_eq!(
        hover_of(&state),
        Some(3),
        "the hover followed the wheel to the row under the pointer"
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p1"),
        "the cursor held through the notch"
    );
    // THE CHROME CLEARS: a notch with the pointer on the glass's
    // title border — no row answers, the hover clears.
    handle_mouse(
        wheel(false, 30, 5),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        hover_of(&state),
        None,
        "the pointer on the chrome cleared the hover"
    );
    state.modal = None;

    // THE TABLE: the geometry seeded, a hover seeded, a notch with
    // the pointer on a body row — the offset stepped and the hover
    // re-seated onto the row now under the pointer.
    state.active = Tab::Dashboard;
    dashboard_driver.tree_area = Rect {
        x: 0,
        y: 5,
        width: 80,
        height: 5,
    };
    dashboard_driver.table_area = Rect {
        x: 0,
        y: 12,
        width: 80,
        height: 5,
    };
    dashboard_driver.table_selected = Some(0);
    dashboard_driver.hover = Some(0);
    handle_mouse(
        wheel(false, 30, 15),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_scroll, 3, "the notch stepped");
    assert_eq!(
        dashboard_driver.hover,
        Some(4),
        "the table's hover followed the wheel"
    );

    // THE SIDEBAR: the column's rect seeded, the pointer on its
    // first body row — the follow runs there too (the one-row
    // registry clamping the hit to `<no filter>`).
    dashboard_driver.sidebar_area = Rect {
        x: 0,
        y: 0,
        width: 20,
        height: 10,
    };
    handle_mouse(
        wheel(false, 5, 1),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        dashboard_driver.sidebar_scroll, 3,
        "the column's wheel stepped"
    );
    assert_eq!(
        dashboard_driver.sidebar_hover,
        Some(0),
        "the sidebar's hover followed the wheel"
    );
}

/// THE CONFIRM GLASS IS IMMUNE — THE CURSOR, THAT IS: a notch is
/// swallowed and inert (no window to step), the cursor born on
/// `cancel` holding through either notch. THE HOVER FOLLOWS, as on
/// every chooser: the wheel re-hit-tests at its own cell, so the
/// pointer's row speaks the cyan while it rests there.
#[test]
fn the_confirm_holds_cancel_through_either_notch() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = grove();
    state.modal = Some(Kind::confirm(
        "restart \"p1\"?",
        ConfirmAction::Restart(ProcessName::new("p1")),
    ));
    // The painted glass (production always has one before a wheel
    // can arrive) and the pointer resting on the first row.
    seed_glass(&mut state);
    state
        .modal
        .as_mut()
        .expect("the confirm")
        .set_hover(Some(0));
    let seat_of = |state: &Session| match state.modal.as_ref() {
        Some(Kind::Confirm { cursor, hover, .. }) => (*cursor, *hover),
        _ => panic!("the confirm is up"),
    };
    assert_eq!(
        seat_of(&state),
        (1, Some(0)),
        "born on cancel, hover seeded"
    );

    handle_mouse(
        wheel(false, 40, 6),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        seat_of(&state),
        (1, Some(0)),
        "the notch never budged the seat off cancel (the pointer rests on row 0)"
    );
    handle_mouse(
        wheel(true, 40, 7),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        seat_of(&state),
        (1, Some(1)),
        "either notch, the cursor immune — the hover following the pointer's row"
    );
}

#[test]
fn search_owns_the_wheel_and_preserves_the_scrolled_pane() {
    let (mut monitor, mut state, mut driver, mut dashboard) = grove();
    monitor.attach_parser(&ProcessName::new("p1"));
    monitor.feed_chosen(&b"verse\r\n".repeat(50));
    monitor.scroll_chosen(5);
    for c in "/v".chars() {
        monitor.search_key(KeyCode::Char(c)).unwrap();
    }
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut driver,
        &mut dashboard,
    );
    assert_eq!(
        monitor.search.as_ref().unwrap().word().unwrap(),
        "50 matches ↑ 3"
    );
    monitor.search_key(KeyCode::Enter).unwrap();
    monitor.tail_chosen();
    monitor.search_key(KeyCode::Esc).unwrap();
    assert_eq!(monitor.chosen_offset(), 5);
}

/// A NOTCH OVER A CHOOSER NEVER REACHES THE PAGE BENEATH: the
/// monitor's pane scrollback holds while the dropdown takes the
/// wheel (the notch moving the glass's WINDOW, not the pane's seat),
/// and the dashboard's halves' offsets and the table's seat hold
/// while the category dialog takes it — the modal owns the mouse as
/// it owns the keys.
#[test]
fn a_notch_over_a_chooser_never_reaches_the_page_beneath() {
    // THE MONITOR TAB: the pane's scrollback seated three deep, the
    // dropdown up — the notch steps the window, the pane's seat
    // unmoved.
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = grove();
    monitor.attach_parser(&ProcessName::new("p1"));
    let verses: Vec<String> = (1..=30).map(|index| format!("verse {index}")).collect();
    monitor.feed_chosen(verses.join("\r\n").as_bytes());
    monitor.scroll_chosen(3);
    let seat_at = |monitor: &Monitor| monitor.chosen_offset();
    assert_eq!(seat_at(&monitor), 3, "the pane's seat seeded");
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        window_of(&state),
        3,
        "the dropdown took the wheel — its window stepped"
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p1"),
        "the dropdown's cursor held"
    );
    assert_eq!(
        seat_at(&monitor),
        3,
        "the pane's scrollback never moved under the chooser"
    );

    // THE DASHBOARD TAB: the halves' offsets and the table's seat
    // hold while the category dialog takes the notch.
    state.modal = None;
    state.active = Tab::Dashboard;
    dashboard_driver.tree_area = Rect {
        x: 0,
        y: 5,
        width: 80,
        height: 5,
    };
    dashboard_driver.table_area = Rect {
        x: 0,
        y: 12,
        width: 80,
        height: 5,
    };
    dashboard_driver.tree_scroll = 4;
    dashboard_driver.table_scroll = 2;
    dashboard_driver.sidebar_scroll = 1;
    dashboard_driver.table_selected = Some(2);
    let catalog = category_catalog();
    state.modal = Kind::categories(&catalog);
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        window_of(&state),
        3,
        "the dialog took the wheel on the dashboard too"
    );
    assert_eq!(dashboard_driver.tree_scroll, 4, "the tree held");
    assert_eq!(dashboard_driver.table_scroll, 2, "the table's look held");
    assert_eq!(dashboard_driver.sidebar_scroll, 1, "the sidebar held");
    assert_eq!(
        dashboard_driver.table_selected,
        Some(2),
        "the table's seat held — the dialog owns the wheel whole"
    );
}
