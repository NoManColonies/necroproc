//! The wheel's walks: the seated table's selection and the open
//! chooser's cursor — three rows a notch, the ends walls, never the
//! keyboard's ring — the confirm glass immune, and the page beneath
//! unreachable while a chooser owns the mouse. The unseated free
//! look's pins live in `dash.rs`; this is the wheel's own file.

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

/// The wheel's world: a nine-row grove (the three-row notch needs
/// rows to step over — the fixture's two would clamp every notch),
/// the session and the drivers — the dispatch's stand-ins.
fn grove() -> (Monitor, Session, RingTee, MonitorDriver, DashboardDriver) {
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
    (
        monitor,
        state,
        RingTee::new(8),
        monitor_driver,
        dashboard_driver,
    )
}

/// A nine-preset summary — the picker's walk needs rows to step over
/// (the fixture's two would clamp the first notch).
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

/// A nine-row category registry — the category dialog's walk over a
/// list long enough for the three-row notch to show.
fn category_catalog() -> Vec<crate::wire::CategorySummary> {
    (1..=9)
        .map(|index| crate::wire::CategorySummary {
            name: crate::entity::CategoryName::new(format!("c{index}")),
            members: Vec::new(),
        })
        .collect()
}

/// The open snapshot chooser's cursor — the index the wheel walks
/// (the dropdown's name cursor reads through [`cursor_of`]).
fn chooser_cursor(state: &Session) -> usize {
    match state.modal.as_ref() {
        Some(Kind::Presets { cursor, .. }) | Some(Kind::Menu { cursor, .. }) => *cursor,
        Some(Kind::Categories { cursor, .. }) => *cursor,
        _ => panic!("the snapshot chooser is up"),
    }
}

/// THE SEATED TABLE OWNS THE WHEEL: a notch over the seated half
/// walks the SELECTION — three rows, clamped at both ends, never
/// wrapping (the keyboard's ring stays the keyboard's) — the focus
/// rides the walk and the hover clears, while the arm leaves
/// `table_scroll` alone (the view follows at the render by the
/// settle law, never here).
#[test]
fn the_seated_table_walks_the_wheel_and_the_focus_rides() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = grove();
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
    // Seated at row 0, a hover seeded, the offset seeded — the arm
    // must leave it alone.
    dashboard_driver.table_selected = Some(0);
    dashboard_driver.hover = Some(1);
    dashboard_driver.table_scroll = 5;

    // One notch down over the table: three rows walked, the focus
    // carried, the hover cleared, the offset untouched.
    handle_mouse(
        wheel(false, 30, 13),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(3),
        "one notch, three rows"
    );
    assert_eq!(dashboard_driver.hover, None, "the walk cleared the hover");
    assert_eq!(
        dashboard_driver.focus,
        Half::Table,
        "the walk carried the focus like a click's seat"
    );
    assert_eq!(
        dashboard_driver.table_scroll, 5,
        "the arm left the offset alone — the settle law owns the view"
    );

    // Two more notches: 6, then the WALL at the last row (nine rows,
    // index 8) — a notch past it never wraps.
    handle_mouse(
        wheel(false, 30, 13),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.table_selected, Some(6));
    handle_mouse(
        wheel(false, 30, 13),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(8),
        "clamped at the last row"
    );
    handle_mouse(
        wheel(false, 30, 13),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(8),
        "the wall holds — never a wrap"
    );

    // Wheel-up walks back three, and the TOP is a wall too.
    handle_mouse(
        wheel(true, 30, 13),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.table_selected, Some(5), "three back up");
    dashboard_driver.table_selected = Some(1);
    handle_mouse(
        wheel(true, 30, 13),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(0),
        "clamped at the first row"
    );
    handle_mouse(
        wheel(true, 30, 13),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(0),
        "the top wall holds"
    );
}

/// UNSEATED, THE FREE LOOK STANDS: no cursor lit, the offset steps,
/// the focus untouched — the wheel's old self, exactly where the
/// seat ends.
#[test]
fn the_unseated_wheel_stays_the_free_look() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = grove();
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
        &tee,
    );
    assert_eq!(
        dashboard_driver.table_scroll, 3,
        "the free look stepped the offset"
    );
    assert_eq!(
        dashboard_driver.table_selected, None,
        "no seat was lit by a look"
    );
    assert_eq!(
        dashboard_driver.focus,
        Half::Tree,
        "the focus untouched — the free look is a pointing gesture"
    );
}

/// EVERY WALKING CHOOSER TAKES THE WHEEL: the dropdown, the picker,
/// the menu and the category dialog move the CURSOR three rows a
/// notch, clamp at both ends, never wrap, and clear a seeded hover —
/// wherever the pointer sits (a modal owns the mouse as it owns the
/// keys). The category dialog's walk SEATS ONLY, like its arrows.
#[test]
fn each_walking_chooser_moves_three_a_notch_and_the_ends_are_walls() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = grove();

    // THE DROPDOWN: the cursor born on the anchored p1, a hover
    // seeded — the walk moves it and clears the sight.
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    state
        .modal
        .as_mut()
        .expect("the dropdown")
        .set_hover(Some(2));
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p4"),
        "one notch walked the dropdown three rows"
    );
    match state.modal.as_ref() {
        Some(Kind::Processes { hover, .. }) => {
            assert_eq!(*hover, None, "the walk cleared the dropdown's hover")
        }
        _ => panic!("the dropdown is up"),
    }
    for expected in ["p7", "p9"] {
        handle_mouse(
            wheel(false, 40, 10),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        assert_eq!(cursor_of(&state).as_deref(), Some(expected));
    }
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p9"),
        "the last row is a wall — never a wrap"
    );
    for _ in 0..3 {
        handle_mouse(
            wheel(true, 40, 10),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
    }
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p1"),
        "three notches back up reach the first row"
    );
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p1"),
        "the first row is a wall too"
    );
    state.modal = None;

    // THE PICKER: nine presets, the same walk and walls.
    let rich = preset_rich("p1");
    state.modal = Kind::presets(&rich.presets, None, &rich.name, None);
    for expected in [3, 6, 8, 8] {
        handle_mouse(
            wheel(false, 40, 10),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        assert_eq!(
            chooser_cursor(&state),
            expected,
            "the picker walked three a notch and clamped at the end"
        );
    }
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(chooser_cursor(&state), 5, "the picker walked back up");
    state.modal = None;

    // THE MENU: the notch walks its snapshot's cursor (three rows:
    // view, pin, presets — the end a wall).
    state.modal = Some(Kind::menu(&monitor.summaries[0], seat(0)));
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        chooser_cursor(&state),
        2,
        "the menu's walk clamped at its last row"
    );
    state.modal = None;

    // THE CATEGORY DIALOG: the walk SEATS ONLY — three a notch, both
    // walls, and nothing dispatched (its verbs are its own keys).
    let catalog = category_catalog();
    state.modal = Kind::categories(&catalog);
    for expected in [3, 6, 8, 8] {
        handle_mouse(
            wheel(false, 40, 10),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        assert_eq!(
            chooser_cursor(&state),
            expected,
            "the dialog walked three a notch and clamped at the end"
        );
    }
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        chooser_cursor(&state),
        5,
        "the dialog's walk back up — seats only, the glass stays"
    );
    assert!(state.modal.is_some(), "the dialog never closed itself");
}

/// THE DROPDOWN'S WHEEL FOLLOWS THE ARROWS' ROUTE IN SEARCH MODE:
/// while the mode edits the arrows walk the cursor over the SEARCHED
/// set — so does the wheel — and the standing query's set is the
/// walk's space too, a notch past its one row never wrapping.
#[test]
fn the_dropdown_walks_the_searched_set_standing_or_editing() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = grove();
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());

    // EDIT MODE: `/` opens, `p` types — every row matches, the wheel
    // walks the searched set while the mode edits.
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Char('p')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        state.modal.as_ref().is_some_and(Kind::search_editing),
        "the mode edits"
    );
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p4"),
        "the wheel walked the searched set in edit mode"
    );

    // SUBMIT: the mode ends, the query stands — the wheel keeps the
    // searched set as its space.
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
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
        &tee,
    );
    assert_eq!(cursor_of(&state).as_deref(), Some("p7"));

    // THE NARROWED SET: the query amends to `p9` — one row — and the
    // wheel walks its one row, holding at both walls (never wrapping
    // past the only match).
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Char('9')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(cursor_of(&state).as_deref(), Some("p9"), "the one match");
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p9"),
        "the one-row set is all wall"
    );
}

/// THE CONFIRM GLASS IS IMMUNE: a notch is swallowed and inert — the
/// cursor born on `cancel` holds through either notch, and the
/// seeded hover holds with it (the glass's rows move by keyboard and
/// click alone).
#[test]
fn the_confirm_holds_cancel_through_either_notch() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = grove();
    state.modal = Some(Kind::confirm(
        "restart \"p1\"?",
        ConfirmAction::Restart(ProcessName::new("p1")),
    ));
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
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        seat_of(&state),
        (1, Some(0)),
        "the notch never budged the seat off cancel"
    );
    handle_mouse(
        wheel(true, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        seat_of(&state),
        (1, Some(0)),
        "either notch, the same immunity"
    );
}

/// A NOTCH OVER A CHOOSER NEVER REACHES THE PAGE BENEATH: the
/// monitor's pane scrollback holds while the dropdown takes the
/// wheel, and the dashboard's halves' offsets and the table's seat
/// hold while the category dialog takes it — the modal owns the
/// mouse as it owns the keys.
#[test]
fn a_notch_over_a_chooser_never_reaches_the_page_beneath() {
    // THE MONITOR TAB: the pane's scrollback seated three deep, the
    // dropdown up — the notch walks the cursor, the pane's seat
    // unmoved.
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = grove();
    monitor.attach_parser(&ProcessName::new("p1"));
    {
        let parser = monitor.chosen_screen().expect("the pane exists");
        let mut guard = parser.lock();
        let verses: Vec<String> = (1..=30).map(|index| format!("verse {index}")).collect();
        guard.process(verses.join("\r\n").as_bytes());
    }
    monitor.scroll_chosen(3);
    let seat_at = |monitor: &Monitor| {
        monitor
            .chosen_screen()
            .expect("the pane exists")
            .lock()
            .screen()
            .scrollback()
    };
    assert_eq!(seat_at(&monitor), 3, "the pane's seat seeded");
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    handle_mouse(
        wheel(false, 40, 10),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("p4"),
        "the dropdown took the wheel"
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
        &tee,
    );
    assert_eq!(
        chooser_cursor(&state),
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
