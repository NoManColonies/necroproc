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
    // BELOW THE GATE, deterministic: the two-stop toggle's law (the
    // sidebar's width gate never holds here).
    state.cols = 80;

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

/// THE MONITOR'S VERBS HOLD STILL ON THE DASHBOARD: the monitor's
/// own verbs answer none of the dashboard's bare presses — `z` never
/// freezes (the pane verbs stay monitor-scoped; the footer
/// advertises none of it). `p` and `r` ANSWER the table half's
/// seated row now (the row quick verbs — their own pins below);
/// with the gates closed — no cursor seated, the tree half focused —
/// they hold still here too.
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
    // The config acknowledge: the dispatch is the press itself (no
    // glass) — the control call rides the flow directly, global.
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('a')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Control(_)
    ));
    assert!(state.modal.is_none(), "no glass over the acknowledge");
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

/// THE ROW'S QUICK VERBS: `p` and `r` on the dashboard's table half —
/// the monitor's chosen-row pair brought to the selection, scoped
/// like Enter. `p` asks the pin bit's own question (the cursor born
/// on cancel), every state welcome; `r` asks only where the daemon's
/// gate would take the call — an Idle row hides the key. The gates:
/// no cursor, nothing; the tree half's focus, nothing (its keys stay
/// its scroll).
#[test]
fn the_row_quick_verbs_seat_the_confirm_glass() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    dashboard_driver.focus = Half::Table;
    dashboard_driver.table_selected = Some(0);

    // `p` over the pinless at-rest row: the pin summon, the cursor
    // born on cancel.
    handle_key(
        key(KeyCode::Char('p')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Some(Kind::Confirm {
        action,
        title,
        cursor,
        ..
    }) = state.modal.as_ref()
    else {
        panic!("p opened its confirm glass");
    };
    assert_eq!(*action, ConfirmAction::Pin(ProcessName::new("api")));
    assert!(title.contains("pin \"api\"?"), "the question: {title:?}");
    assert_eq!(*cursor, 1, "born on cancel");

    // The pinned flip speaks the release.
    state.modal = None;
    monitor.summaries[0].pinned = true;
    handle_key(
        key(KeyCode::Char('p')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Some(Kind::Confirm { action, title, .. }) = state.modal.as_ref() else {
        panic!("p opened its confirm glass");
    };
    assert_eq!(*action, ConfirmAction::Unpin(ProcessName::new("api")));
    assert!(
        title.contains("unpin \"api\"?"),
        "the reversed question: {title:?}"
    );

    // `r` over an Idle row: the gate hides the key — no glass.
    state.modal = None;
    monitor.summaries[0].pinned = false;
    monitor.summaries[0].state = State::Idle;
    handle_key(
        key(KeyCode::Char('r')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the at-rest row hides the key");

    // `r` over a gate state: the bounce question names its row.
    monitor.summaries[0].state = State::Alive;
    handle_key(
        key(KeyCode::Char('r')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Some(Kind::Confirm { action, title, .. }) = state.modal.as_ref() else {
        panic!("r opened its confirm glass");
    };
    assert_eq!(*action, ConfirmAction::Restart(ProcessName::new("api")));
    assert!(
        title.contains("restart \"api\"?"),
        "the question: {title:?}"
    );

    // THE GATES CLOSED: no cursor, nothing; the tree half focused,
    // nothing — its keys stay its scroll.
    state.modal = None;
    dashboard_driver.table_selected = None;
    for code in [KeyCode::Char('p'), KeyCode::Char('r')] {
        handle_key(
            key(code),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        assert!(state.modal.is_none(), "{code:?} opened no glass");
    }
    dashboard_driver.table_selected = Some(0);
    dashboard_driver.focus = Half::Tree;
    for code in [KeyCode::Char('p'), KeyCode::Char('r')] {
        handle_key(
            key(code),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        assert!(
            state.modal.is_none(),
            "the tree half keeps its scroll: {code:?} opened no glass"
        );
    }
}

/// THE THREE-STOP CYCLE: where the sidebar renders (cols past the
/// width gate), Tab cycles Tree → Table → Categories → Tree; below
/// the gate it degrades to today's two-stop toggle — the cycle never
/// lands on the invisible column.
#[test]
fn the_tab_cycles_three_stops_where_the_sidebar_renders() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    dashboard_driver.categories = vec![crate::wire::CategorySummary {
        name: crate::entity::CategoryName::new("web"),
        members: vec![ProcessName::new("api")],
    }];

    // PAST THE GATE: the full cycle, wrapping back to the tree.
    state.cols = super::super::super::dashboard::SIDEBAR_MIN_COLS;
    handle_key(
        key(KeyCode::Tab),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.focus, Half::Table);
    handle_key(
        key(KeyCode::Tab),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.focus, Half::Categories);
    handle_key(
        key(KeyCode::Tab),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.focus, Half::Tree, "the cycle wraps home");

    // BELOW THE GATE: Table's Tab falls back to the tree — the
    // two-stop toggle as it always was.
    state.cols = 80;
    dashboard_driver.focus = Half::Table;
    handle_key(
        key(KeyCode::Tab),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.focus, Half::Tree, "no invisible stop");
}

/// THE CYCLE'S TWO PAIRS: Right rides Tab's forward sequence and
/// Left rides shift-tab's reverse — the arrows opposite each other
/// exactly as the tab pair is. Past the width gate the three stops,
/// below it the two-stop toggle (whose reverse is itself, both gears
/// the same walk); the monitor page keeps its own arrows (the
/// chosen-pane cycle) and its BackTab unmapped — the gears are
/// dashboard chrome.
#[test]
fn the_arrows_ride_opposite_gears_and_backtab_reverses() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    dashboard_driver.categories = vec![crate::wire::CategorySummary {
        name: crate::entity::CategoryName::new("web"),
        members: vec![ProcessName::new("api")],
    }];
    state.cols = super::super::super::dashboard::SIDEBAR_MIN_COLS;

    // THE FORWARD GEAR: from the tree, Tab and Right walk the same
    // stops, wrapping home.
    for (code, expected, note) in [
        (KeyCode::Tab, Half::Table, "Tab walks to the table"),
        (
            KeyCode::Right,
            Half::Categories,
            "Right walks to the column",
        ),
        (KeyCode::Right, Half::Tree, "Right wraps home"),
        (KeyCode::Tab, Half::Table, "Tab rides again"),
        (KeyCode::Tab, Half::Categories, "Tab reaches the column"),
    ] {
        handle_key(
            key(code),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        assert_eq!(dashboard_driver.focus, expected, "{}", note);
    }

    // THE REVERSE GEAR: Left and BackTab walk the same inverse —
    // from the column back through the table to the tree.
    for (code, expected, note) in [
        (KeyCode::BackTab, Half::Table, "BackTab steps back"),
        (KeyCode::Left, Half::Tree, "Left steps back too"),
        (KeyCode::BackTab, Half::Categories, "BackTab wraps the ring"),
        (KeyCode::Left, Half::Table, "Left rides the inverse again"),
    ] {
        handle_key(
            key(code),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        assert_eq!(dashboard_driver.focus, expected, "{}", note);
    }

    // THE CROSSING: the two directions genuinely oppose — back to
    // the column first (two reverse steps from the table), then one
    // Left lands the TABLE (the reverse's first stop), one Right
    // climbs back to the column (the forward's last). A
    // same-direction pair would strand the walk at the tree.
    for _ in 0..2 {
        handle_key(
            key(KeyCode::BackTab),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
    }
    assert_eq!(
        dashboard_driver.focus,
        Half::Categories,
        "the reverse wraps home to the column"
    );
    handle_key(
        key(KeyCode::Left),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.focus,
        Half::Table,
        "Left's first reverse stop is the table"
    );
    handle_key(
        key(KeyCode::Right),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.focus,
        Half::Categories,
        "Right climbs the forward ring back to the column"
    );

    // BELOW THE GATE: the two-stop toggle for every key — the
    // reverse of a two-cycle is itself, both gears the same walk.
    state.cols = 80;
    dashboard_driver.focus = Half::Tree;
    for (code, expected, note) in [
        (KeyCode::Right, Half::Table, "Right's narrow face"),
        (KeyCode::Right, Half::Tree, "Right's narrow wrap"),
        (KeyCode::Left, Half::Table, "Left's narrow face"),
        (KeyCode::Left, Half::Tree, "Left's narrow wrap"),
        (KeyCode::BackTab, Half::Table, "BackTab's narrow face"),
        (KeyCode::BackTab, Half::Tree, "BackTab's narrow wrap"),
    ] {
        handle_key(
            key(code),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        assert_eq!(dashboard_driver.focus, expected, "{}", note);
    }

    // THE MONITOR KEEPS ITS OWN ARROWS: ←/→ cycle the chosen pane
    // there (the monitor's own law, untouched — the gears live in
    // the dashboard's dispatch alone); the monitor page's BackTab
    // stays unmapped (the reverse gear is dashboard chrome).
    state.active = Tab::Monitor;
    let flow = handle_key(
        key(KeyCode::BackTab),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        matches!(flow, Flow::Continue),
        "BackTab is unmapped on the monitor"
    );
    assert_eq!(
        monitor.chosen,
        Some(ProcessName::new("api")),
        "BackTab answers nothing on the monitor"
    );
    assert!(state.modal.is_none(), "BackTab raises nothing");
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
