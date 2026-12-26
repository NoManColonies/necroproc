//! The search mode's dispatch pins — the capture's ownership, the
//! focus gate, the ladder's commit boundary, the reset law, and the
//! dropdown's cut. Split beside the keybinding table's tests (the
//! house tests-file pattern; the file law).

use super::*;

// ---------------------------------------------------------------------
// THE TABLE'S MODE
// ---------------------------------------------------------------------

/// `/` opens the mode on the focused TABLE half alone — the tree
/// half's `/` stays unmapped, and the monitor has its own search.
#[test]
fn slash_opens_on_the_focused_table_half_alone() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;

    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(dashboard_driver.table_search.editing(), "the mode is on");

    // The fresh cancel ends it (nothing typed — the clear is a
    // no-op; the mode is off).
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(!dashboard_driver.table_search.editing());

    // The TREE half's `/` unmapped.
    dashboard_driver.focus = Half::Tree;
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        !dashboard_driver.table_search.editing(),
        "the tree half's / stays unmapped"
    );

    // The monitor has no chosen terminal in this fixture.
    dashboard_driver.table_search = crate::tui::search::Search::new();
    state.active = Tab::Monitor;
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        !dashboard_driver.table_search.editing(),
        "the monitor never opens the table mode"
    );
    assert!(monitor.search.is_none());
    assert!(state.modal.is_none(), "no glass rises");
}

#[test]
fn an_unavailable_continuation_refuses_the_page_then_recovers() {
    let (mut monitor, mut state, mut driver, mut dashboard) = world();
    monitor.attach_parser(&ProcessName::new("api"));
    monitor.feed_chosen(format!("\x1b]2;{}", "a".repeat(70_000)).as_bytes());
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut driver,
        &mut dashboard,
    );
    assert!(monitor.search.is_none());
    assert!(
        state
            .note
            .unwrap()
            .visible(80)
            .contains("scrollback search failed")
    );
    monitor.feed_chosen(b"\x07done");
    assert!(monitor.search_key(KeyCode::Char('/')).unwrap());
    assert!(monitor.search.is_some());
}

#[test]
fn the_monitor_capture_respects_the_gate_modal_and_switch() {
    let (mut monitor, mut state, mut driver, mut dashboard) = world();
    monitor.attach_parser(&ProcessName::new("api"));
    monitor.attach_parser(&ProcessName::new("web"));
    let mut press = |code, state: &mut Session, monitor: &mut Monitor| {
        handle_key(key(code), state, monitor, &mut driver, &mut dashboard)
    };
    state.config_gate = true;
    press(KeyCode::Char('/'), &mut state, &mut monitor);
    assert!(monitor.search.is_none());
    state.config_gate = false;
    press(KeyCode::Char('?'), &mut state, &mut monitor);
    assert!(state.modal.is_some());
    press(KeyCode::Char('/'), &mut state, &mut monitor);
    assert!(monitor.search.is_none());
    press(KeyCode::Esc, &mut state, &mut monitor);
    for c in "/qz".chars() {
        assert!(matches!(
            press(KeyCode::Char(c), &mut state, &mut monitor),
            Flow::Continue
        ));
    }
    press(KeyCode::Enter, &mut state, &mut monitor);
    assert!(
        monitor
            .freeze_page(5, 40)
            .unwrap()
            .contains("search qz · 0 matches")
    );
    press(KeyCode::Right, &mut state, &mut monitor);
    assert!(monitor.search.is_none());
    assert_eq!(monitor.chosen, Some(ProcessName::new("web")));
}

/// THE MODE OWNS THE KEYBOARD: `q` types (never quits), the row
/// verbs type (never pin, restart, presets), Tab and the tab digits
/// wait for the mode to end, and Enter submits — the mode off, the
/// filter standing.
#[test]
fn the_mode_owns_the_keyboard_and_q_types() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );

    // `q` types — the world keeps running.
    let flow = handle_key(
        key(KeyCode::Char('q')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        matches!(flow, Flow::Continue),
        "`q` never quits in the mode"
    );
    assert_eq!(dashboard_driver.table_search.query(), "q");
    assert!(dashboard_driver.table_search.editing());

    // `p`/`r`/`space` type — no confirm glass ever rises.
    for c in ['p', 'r'] {
        handle_key(
            key(KeyCode::Char(c)),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        );
    }
    handle_key(
        key(KeyCode::Char(' ')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_search.query(), "qpr ");
    assert!(state.modal.is_none(), "no confirm glass in the mode");

    // Tab swallows — the halves' focus waits for the mode to end.
    let focus_before = dashboard_driver.focus;
    handle_key(
        key(KeyCode::Tab),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.focus, focus_before, "Tab waited");

    // The tab digits swallow — the screen waits too (`2` TYPES like
    // every other char: the digit never switches the screen).
    handle_key(
        key(KeyCode::Char('2')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(state.active, Tab::Dashboard, "the digits waited");
    assert_eq!(
        dashboard_driver.table_search.query(),
        "qpr 2",
        "the digit typed — no exception table"
    );

    // Enter submits: the mode ends, the filter stands.
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(!dashboard_driver.table_search.editing());
    assert_eq!(
        dashboard_driver.table_search.query(),
        "qpr 2",
        "the submit is the commit boundary — the filter stands"
    );
}

/// THE RESET RIDES THE VALUE: every actual change zeroes the
/// selection and the scroll; the no-op open, the submit, and the
/// empty-Backspace never do.
#[test]
fn the_reset_rides_the_value() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;

    // The view walked: a cursor and a scroll standing.
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    dashboard_driver.table_scroll = 3;
    assert_eq!(dashboard_driver.table_selected, Some(0));

    // THE NO-OP OPEN: the mode opens over the standing view —
    // nothing moves (the value is intact).
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_scroll, 3, "the open never resets");

    // An append: the change zeroes the view to the top.
    handle_key(
        key(KeyCode::Char('w')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_selected, Some(0));
    assert_eq!(
        dashboard_driver.table_scroll, 0,
        "the append reset the view"
    );

    // THE ARROWS BELONG TO THE INPUT while the mode edits: Up/Down
    // swallowed — the selection stands.
    handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(0),
        "the editing arrows never walk"
    );

    // The Backspace that pops: the change resets again (the rows
    // grow back — the stale index would lie).
    handle_key(
        key(KeyCode::Backspace),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_selected, Some(0), "the pop reset");
    assert_eq!(dashboard_driver.table_search.query(), "");

    // THE WALK WAITS FOR THE MODE TO END: submit, then Down walks
    // the full catalog — the mode-off arrow is the walk's own.
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_selected, Some(1), "the walk");

    // Backspace over the empty query IN THE MODE: nothing popped, NO
    // reset — the walked cursor stands (the reopen parked its own
    // caret; the input never touched the value).
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_key(
        key(KeyCode::Backspace),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(1),
        "the empty Backspace never resets"
    );
}

/// THE ESC LADDER'S COMMIT BOUNDARY: the fresh cancel exits AND
/// clears (the view resets), the re-entered mode's esc exits keeping
/// the submitted value (the view untouched), the outside esc over a
/// standing search clears, the empty esc stays the old unmapped key.
#[test]
fn the_esc_ladder_follows_the_commit_boundary() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;

    // A standing search, submitted with the view scrolled (the
    // scroll is the no-reset observable — the walk over a filtered
    // set of one wraps onto itself).
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    for c in ['a', 'p'] {
        handle_key(
            key(KeyCode::Char(c)),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        );
    }
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    dashboard_driver.table_scroll = 5;
    assert_eq!(dashboard_driver.table_search.query(), "ap");

    // THE RE-ENTRY: `/` over the standing value, esc — exit ONLY.
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(dashboard_driver.table_search.editing());
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(!dashboard_driver.table_search.editing());
    assert_eq!(
        dashboard_driver.table_search.query(),
        "ap",
        "the committed value stays standing"
    );
    assert_eq!(
        dashboard_driver.table_scroll, 5,
        "the exit-only esc never resets"
    );

    // The OUTSIDE esc over the standing search: the clear — the
    // rows grow back, the view resets to the top.
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_search.query(), "");
    assert_eq!(dashboard_driver.table_scroll, 0, "the clear reset");

    // The EMPTY esc: the old unmapped key — inert, nothing breaks.
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_search.query(), "");

    // THE FRESH CANCEL: `/`, type, esc — exit AND clear.
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_key(
        key(KeyCode::Char('w')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_search.query(), "w");
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(!dashboard_driver.table_search.editing());
    assert_eq!(
        dashboard_driver.table_search.query(),
        "",
        "the fresh typing goes whole"
    );
}

/// THE INPUT'S OWN ARROWS: Left/Right walk the caret (typing
/// inserts at it, Backspace eats before it, the bounds hold),
/// Up/Down are swallowed — the selection waits for the mode to end
/// (the walk is the standing keys' own); `j`/`k` type like every
/// other char (no exception table).
#[test]
fn the_arrows_belong_to_the_input_and_jk_type() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_key(
        key(KeyCode::Char('w')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );

    // The one index space: the searched set is web's alone.
    let visible = super::super::dash::visible_catalog(&monitor, &dashboard_driver);
    assert_eq!(visible.len(), 1, "the query narrowed the set");
    assert!(
        matches!(visible[0], crate::tui::dashboard::Entry::Process(s) if s.name.as_str()=="web")
    );

    // Up/Down SWALLOWED: the selection stands (the walk waits for
    // the mode to end).
    handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(0),
        "the editing arrows never walk"
    );

    // LEFT to the head (bounded there), a char INSERTED AT THE
    // CARET: the query reads "ew" — the value change reset the view.
    handle_key(
        key(KeyCode::Left),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_search.caret(), 0, "the head bound");
    handle_key(
        key(KeyCode::Left),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_key(
        key(KeyCode::Char('e')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        dashboard_driver.table_search.query(),
        "ew",
        "the insert spoke at the caret"
    );
    assert_eq!(dashboard_driver.table_search.caret(), 1);
    assert_eq!(
        super::super::dash::visible_catalog(&monitor, &dashboard_driver).len(),
        0,
        "ew matches nothing — the empty set's honest face"
    );
    assert_eq!(dashboard_driver.table_selected, Some(0), "the reset");

    // Backspace EATS BEFORE THE CARET: the 'e' goes, "w" stands —
    // web grows back whole.
    handle_key(
        key(KeyCode::Backspace),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_search.query(), "w", "the eat");
    assert_eq!(dashboard_driver.table_search.caret(), 0);

    // RIGHT parks the caret at the tail; `j` INSERTS there — typed,
    // never walked.
    handle_key(
        key(KeyCode::Right),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_search.caret(), 1, "the tail");
    handle_key(
        key(KeyCode::Char('j')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        dashboard_driver.table_search.query(),
        "wj",
        "j typed, never walked"
    );
    assert_eq!(dashboard_driver.table_selected, Some(0));
}

/// THE CONFIG GATE OUTRANKS THE MODE: with the pending note up, `/`
/// is swallowed like every non-`a`/`d` key — no mode ever opens.
#[test]
fn the_config_gate_outranks_the_search() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    state.config_gate = true;
    state.note = Some(Note::new(
        "config change pending (abc) — a apply · d discard".to_string(),
        tokio::time::Instant::now(),
    ));

    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        !dashboard_driver.table_search.editing(),
        "the gate swallowed `/`"
    );
    assert!(state.note.is_some(), "the note never cleared");
}
