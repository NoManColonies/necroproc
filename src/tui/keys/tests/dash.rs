//! The dashboard's own dispatch pins — the halves' focus and
//! arrows, the monitor verbs' screen gate, the global keys' quiet
//! law, the Enter table-half gate, and the wheel's routing. Split
//! beside the rest of the keybinding table's tests (the house
//! tests-file pattern; the file law).

use super::*;

/// THE DASHBOARD'S OWN KEYS: Tab toggles the halves' focus (the
/// dropdown is monitor-scoped — no modal rises here); on the table
/// half Up/Down walk the selection cursor, on the tree half they
/// stay the scroll — and the other half holds throughout.
#[test]
fn the_dashboard_tab_toggles_focus_and_the_arrows_follow_the_half() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;

    // Tab toggles focus — the dropdown never rises.
    handle_key(
        key(KeyCode::Tab),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the dropdown is monitor-scoped");
    assert_eq!(dashboard_driver.focus, Half::Table);

    // Down WALKS the focused (table) half's cursor now — the view
    // follows at the render; the tree holds.
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.table_selected, Some(0), "the cursor lit");
    assert_eq!(dashboard_driver.table_scroll, 0);
    assert_eq!(dashboard_driver.tree_scroll, 0);

    // Tab back to the tree; Down now scrolls the tree — and the
    // selection holds its row.
    handle_key(
        key(KeyCode::Tab),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.focus, Half::Tree);
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.tree_scroll, 1);
    assert_eq!(dashboard_driver.table_selected, Some(0), "the table held");

    // Up steps back; the bottom saturates at the top.
    handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.tree_scroll, 0);
    handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.tree_scroll, 0, "the top saturates");
}

/// THE MONITOR'S VERBS HOLD STILL ON THE DASHBOARD: the read-only
/// screen answers none of them — `p` never pins, `r` never
/// restarts, `z` never freezes (and the footer advertises none of
/// it; the keybind-table law).
#[test]
fn the_monitor_verbs_hold_still_on_the_dashboard() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;

    assert!(matches!(
        handle_key(
            key(KeyCode::Char('p')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('r')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('z')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert!(matches!(
        handle_key(
            key(KeyCode::Char(' ')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert!(state.modal.is_none(), "no modal ever rose");
}

/// The GLOBAL keys keep working on the dashboard: `L` opens the
/// diary over either screen, and `R`/`a` pause at their confirms —
/// whose dispatch keeps the old flows: the batch rite's screen
/// scoping (loud on the monitor, QUIET on the dashboard) and the
/// config acknowledge's global control call.
#[test]
fn the_global_keys_keep_working_on_the_dashboard() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    // The batch rite asks first; the dispatch keeps the LOUD
    // dialog on the monitor (the whole walk spelled out there).
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('R')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert!(
        matches!(
            fire_confirm(
                &mut state,
                &mut monitor,
                &mut monitor_driver,
                &mut dashboard_driver,
                &tee
            ),
            Flow::Control(_)
        ),
        "the monitor's batch rite rises the dialog"
    );
    state.control = Box::pin(std::future::pending());

    state.active = Tab::Dashboard;

    handle_key(
        key(KeyCode::Char('L')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        state.modal.as_ref().is_some_and(|kind| kind.is_logs()),
        "the diary floats over the dashboard too"
    );
    state.modal = None;
    // THE QUIET LAW, through the confirm: on the dashboard the tree
    // half IS the progress view — the same walk, no dialog. The
    // glass asks; the dispatch answers quietly.
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('R')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert!(
        matches!(
            fire_confirm(
                &mut state,
                &mut monitor,
                &mut monitor_driver,
                &mut dashboard_driver,
                &tee
            ),
            Flow::Quiet(_)
        ),
        "the dashboard's batch rite walks quietly"
    );
    state.control = Box::pin(std::future::pending());
    // The config acknowledge: the glass asks, the dispatch keeps
    // the global control call.
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('a')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert!(
        matches!(
            fire_confirm(
                &mut state,
                &mut monitor,
                &mut monitor_driver,
                &mut dashboard_driver,
                &tee
            ),
            Flow::Control(_)
        ),
        "the config acknowledge is global"
    );
}

/// ENTER MENU NEEDS THE TABLE HALF: the verb menu opens from the
/// table half only — the tree half's Enter is unmapped (the tree is
/// click-inert; its arrows scroll), so a tree-focus Enter leaves the
/// modal None even over a living cursor.
#[test]
fn enter_menu_needs_the_table_half() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    dashboard_driver.table_selected = Some(0);

    // Tree focus (the dashboard's landing): the key is dead.
    assert!(matches!(
        handle_key(
            key(KeyCode::Enter),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert!(state.modal.is_none(), "the tree half owes no menu");

    // The table half: the glass rises on the selected row.
    dashboard_driver.focus = Half::Table;
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        state.modal.as_ref().is_some_and(|kind| kind.is_menu()),
        "the table half opens the row's menu"
    );
}

/// THE WHEEL ON THE DASHBOARD follows the cursor: the half under
/// it scrolls, the other holds — and the sign flips (the halves
/// are top-anchored: wheel-up steps the offset DOWN, toward the
/// first rows). A MouseDown on a strip label selects the tab.
#[test]
fn the_wheel_routes_to_the_half_under_the_cursor_and_the_strip_clicks() {
    use crossterm::event::MouseButton;

    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    // The render-written geometry: the tree on the upper half,
    // the table on the lower.
    dashboard_driver.tree_area = ratatui::layout::Rect {
        x: 0,
        y: 5,
        width: 80,
        height: 5,
    };
    dashboard_driver.table_area = ratatui::layout::Rect {
        x: 0,
        y: 12,
        width: 80,
        height: 5,
    };

    // Wheel-down over the tree: the offset steps toward the later
    // rows (the sign flip — wheel_delta's +3 becomes -3).
    let wheel_down = MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 3,
        row: 6,
        modifiers: KeyModifiers::NONE,
    };
    handle_mouse(
        wheel_down,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.tree_scroll, 3);
    assert_eq!(dashboard_driver.table_scroll, 0, "the table held");

    // Wheel-down over the table: it scrolls too.
    let over_table = MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 30,
        row: 13,
        modifiers: KeyModifiers::NONE,
    };
    handle_mouse(
        over_table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.table_scroll, 3);
    assert_eq!(dashboard_driver.tree_scroll, 3, "the tree held");

    // Wheel-up over the table walks it back: direction proven
    // both ways (the sign flip — the +3 becomes -3, and the top
    // saturates).
    let wheel_up = MouseEvent {
        kind: MouseEventKind::ScrollUp,
        column: 30,
        row: 13,
        modifiers: KeyModifiers::NONE,
    };
    handle_mouse(
        wheel_up,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.table_scroll, 0);
    assert_eq!(dashboard_driver.tree_scroll, 3, "the tree held");

    // THE STRIP CLICK: a press inside label 2's rect selects the
    // monitor (the strip hits are the render's write-back; the
    // test writes them like the draw does).
    let labels = dashboard::strip(
        Tab::Dashboard,
        Some(&ProcessName::new("api")),
        ratatui::layout::Rect {
            x: 0,
            y: 0,
            width: 80,
            height: 1,
        },
    );
    state.strip_hits = labels.1.clone();
    let click = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: labels.1[1].0.x + 2,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    handle_mouse(
        click,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        state.active,
        Tab::Monitor,
        "the label's click selected the tab"
    );

    // A click off the labels routes nowhere.
    state.active = Tab::Dashboard;
    let stray = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 70,
        row: 1,
        modifiers: KeyModifiers::NONE,
    };
    handle_mouse(
        stray,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        state.active,
        Tab::Dashboard,
        "a click off the labels routes nowhere"
    );
}
