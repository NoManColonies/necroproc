//! The dashboard's sidebar keys and pointer routing: the grown
//! column's answers at its retired seam's cell (the hover's carets,
//! the click's seat), the Categories focus's own arrows (the seat's
//! walk, the filter following, Enter inert), and the column's quick
//! verbs (the pin glass asked, the walk quiet). Split beside the
//! dashboard's other dispatch pins (the house tests-file pattern;
//! the file law).

use super::*;

/// THE GROWN COLUMN'S ROUTING: the sidebar's recorded rect covers
/// its retired seam's cell — the pointer there answers the column
/// (the hover's carets, the click's seat), the tree's band beside it
/// unchanged (the tree keeps paying the cell).
#[test]
fn the_grown_column_answers_at_its_retired_seams_cell() {
    use crossterm::event::MouseButton;

    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    // The render-written geometry: the column grown across the
    // former seam's cell, the tree beside it (paying the cell).
    dashboard_driver.sidebar_area = ratatui::layout::Rect {
        x: 0,
        y: 5,
        width: 19,
        height: 5,
    };
    dashboard_driver.tree_area = ratatui::layout::Rect {
        x: 19,
        y: 5,
        width: 61,
        height: 5,
    };

    // Motion at the former seam cell over the first body row: the
    // column answers — the hover's carets.
    let over_seam = MouseEvent {
        kind: MouseEventKind::Moved,
        column: 18,
        row: 6,
        modifiers: KeyModifiers::NONE,
    };
    handle_mouse(
        over_seam,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.sidebar_hover,
        Some(0),
        "the retired seam's cell answers the column"
    );

    // The click seats through the same band.
    let seat_it = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 18,
        row: 6,
        modifiers: KeyModifiers::NONE,
    };
    handle_mouse(
        seat_it,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.seat, 0, "the seat rides the grown band");

    // Motion one cell right — the tree's band: the column lets go.
    let over_tree = MouseEvent {
        kind: MouseEventKind::Moved,
        column: 19,
        row: 6,
        modifiers: KeyModifiers::NONE,
    };
    handle_mouse(
        over_tree,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.sidebar_hover, None,
        "the tree's band is the tree's — the column answers nothing there"
    );
}

/// THE SIDEBAR'S OWN ARROWS: under the Categories focus, Up/Down walk
/// the seat (the filter following, the ring wrapping over `<no
/// filter>` included), the tree keeps its scroll, the table its
/// cursor — and ENTER OWNS NO arm there (the seat is the
/// application).
#[test]
fn the_sidebar_arrows_walk_the_seat_and_enter_is_inert() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    state.cols = super::super::super::dashboard::SIDEBAR_MIN_COLS;
    dashboard_driver.categories = vec![
        crate::wire::CategorySummary {
            name: crate::entity::CategoryName::new("data"),
            members: vec![ProcessName::new("api")],
        },
        crate::wire::CategorySummary {
            name: crate::entity::CategoryName::new("web"),
            members: vec![ProcessName::new("web")],
        },
    ];
    dashboard_driver.focus = Half::Categories;
    dashboard_driver.table_selected = Some(0);

    // THE FIRST WALK lights nothing — the seat EXISTS from the boot
    // (0 = `<no filter>`) — Down moves it and the filter follows.
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.seat, 1, "the seat walked to `data`");
    assert!(
        dashboard_driver.filter_set().is_some(),
        "the filter follows the seat"
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(0),
        "the table's cursor held"
    );
    assert_eq!(dashboard_driver.tree_scroll, 0, "the tree held");

    // THE WRAP: two more Downs pass `web` back to `<no filter>`; Up
    // wraps the other way, to the last row.
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.filter_set(),
        None,
        "the ring turned over to <no filter>"
    );
    handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.seat, 2,
        "the top wraps back to the last row"
    );

    // ENTER OWNS NO ARM under the sidebar: the key answers nothing,
    // opens nothing.
    let flow = handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(state.modal.is_none(), "no glass under the sidebar's Enter");
}

/// THE CATEGORY'S QUICK VERBS: under the sidebar's focus, `p` asks
/// its confirm glass (`pin "cat"?` — the cursor born on cancel) and
/// `P` asks `unpin "cat"?`; the confirms dispatch the QUIET walk (no
/// progress dialog — the dashboard is the quiet law's page); over
/// `<no filter>` both keys are unmapped (the gated-verb law —
/// nothing moves, no glass rises); and the TABLE's `p` keeps its row
/// meaning — the pin toggle's confirm — the focus repointing the
/// key, `P` unmapped there as everywhere else.
#[test]
fn the_sidebar_quick_verbs_ask_the_glass_and_walk_quietly() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    state.cols = super::super::super::dashboard::SIDEBAR_MIN_COLS;
    dashboard_driver.categories = vec![crate::wire::CategorySummary {
        name: crate::entity::CategoryName::new("web"),
        members: vec![ProcessName::new("beta"), ProcessName::new("solo")],
    }];
    dashboard_driver.focus = Half::Categories;
    dashboard_driver.seat = 1;

    // THE PIN'S GLASS: the key raises the question naming the seated
    // category; the confirm dispatches the quiet walk.
    let flow = handle_key(
        key(KeyCode::Char('p')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        matches!(flow, Flow::Continue),
        "the glass rises, no walk yet"
    );
    let Some(Kind::Confirm { action, title, .. }) = state.modal.as_ref() else {
        panic!("the quick verb asks like every control verb");
    };
    assert_eq!(
        title.as_str(),
        " pin \"web\"? ",
        "the question names the seated category (the glass's own air)"
    );
    assert_eq!(
        *action,
        ConfirmAction::PinCategory(crate::entity::CategoryName::new("web")),
        "the payload aims the seated category"
    );
    let flow = fire_confirm(
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        matches!(flow, Flow::Quiet(_)),
        "the confirm walks the category pin quietly"
    );
    assert!(state.modal.is_none(), "the glass closed with the dispatch");

    // THE UNPIN'S GLASS: `P` asks the release question; the same
    // quiet law rides the confirm.
    let flow = handle_key(
        key(KeyCode::Char('P')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(state.modal.is_some(), "the release asks its own question");
    let flow = fire_confirm(
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        matches!(flow, Flow::Quiet(_)),
        "the confirm walks the category unpin quietly"
    );
    assert!(state.modal.is_none());

    // THE GATE: over `<no filter>` (seat 0) both keys are unmapped —
    // the flow answers nothing, no glass rises.
    dashboard_driver.seat = 0;
    for code in [KeyCode::Char('p'), KeyCode::Char('P')] {
        let flow = handle_key(
            key(code),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        assert!(
            matches!(flow, Flow::Continue),
            "{code:?} over <no filter> is unmapped"
        );
        assert!(state.modal.is_none(), "{code:?} over <no filter> no-ops");
    }

    // THE FOCUS SPLIT: under the TABLE's focus `p` keeps the row
    // toggle's confirm — its own glass, the row's question — and `P`
    // stays unmapped there.
    dashboard_driver.focus = Half::Table;
    dashboard_driver.table_selected = Some(0);
    let flow = handle_key(
        key(KeyCode::Char('p')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(
        state.modal.is_some(),
        "the table's p asks its row toggle's question"
    );
    state.modal = None;
    let flow = handle_key(
        key(KeyCode::Char('P')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        matches!(flow, Flow::Continue),
        "P is the column's own — unmapped on the table half"
    );
    assert!(state.modal.is_none());
}
