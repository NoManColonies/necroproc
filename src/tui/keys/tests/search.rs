//! The search mode's dispatch pins — the capture's ownership, the
//! focus gate, the ladder's commit boundary, the reset law, and the
//! dropdown's cut. Split beside the keybinding table's tests (the
//! house tests-file pattern; the file law).

use super::*;

// ---------------------------------------------------------------------
// THE TABLE'S MODE
// ---------------------------------------------------------------------

/// `/` opens the mode on the focused TABLE half alone — the tree
/// half's `/` stays unmapped (the focus-gated-verb law), the monitor
/// page's `/` with the glass down stays unmapped (the mode lives
/// inside the two surfaces).
#[test]
fn slash_opens_on_the_focused_table_half_alone() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;

    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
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
        &tee,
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
        &tee,
    );
    assert!(
        !dashboard_driver.table_search.editing(),
        "the tree half's / stays unmapped"
    );

    // The MONITOR page's `/` with the glass down unmapped — no
    // mode, no modal.
    dashboard_driver.table_search = crate::tui::search::Search::new();
    state.active = Tab::Monitor;
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        !dashboard_driver.table_search.editing(),
        "the monitor's bare / never opens the mode"
    );
    assert!(state.modal.is_none(), "no glass rises");
}

/// THE MODE OWNS THE KEYBOARD: `q` types (never quits), the row
/// verbs type (never pin, restart, presets), Tab and the tab digits
/// wait for the mode to end, and Enter submits — the mode off, the
/// filter standing.
#[test]
fn the_mode_owns_the_keyboard_and_q_types() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );

    // `q` types — the world keeps running.
    let flow = handle_key(
        key(KeyCode::Char('q')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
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
            &tee,
        );
    }
    handle_key(
        key(KeyCode::Char(' ')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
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
        &tee,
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
        &tee,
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
        &tee,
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
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;

    // The view walked: a cursor and a scroll standing.
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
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
        &tee,
    );
    assert_eq!(dashboard_driver.table_scroll, 3, "the open never resets");

    // An append: the change zeroes the view to the top.
    handle_key(
        key(KeyCode::Char('w')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.table_selected, Some(0));
    assert_eq!(
        dashboard_driver.table_scroll, 0,
        "the append reset the view"
    );

    // The walk now reads the FILTERED set — "w" keeps one row, the
    // wrap walks onto itself.
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(0),
        "one filtered row: the wrap walks onto itself"
    );

    // The Backspace that pops: the change resets again (the rows
    // grow back — the stale index would lie).
    handle_key(
        key(KeyCode::Backspace),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.table_selected, Some(0), "the pop reset");
    assert_eq!(dashboard_driver.table_search.query(), "");

    // Backspace over the empty query: nothing popped, NO reset —
    // the walked cursor stands.
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Backspace),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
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
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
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
        &tee,
    );
    for c in ['a', 'p'] {
        handle_key(
            key(KeyCode::Char(c)),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
    }
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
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
        &tee,
    );
    assert!(dashboard_driver.table_search.editing());
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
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
        &tee,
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
        &tee,
    );
    assert_eq!(dashboard_driver.table_search.query(), "");

    // THE FRESH CANCEL: `/`, type, esc — exit AND clear.
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Char('w')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.table_search.query(), "w");
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(!dashboard_driver.table_search.editing());
    assert_eq!(
        dashboard_driver.table_search.query(),
        "",
        "the fresh typing goes whole"
    );
}

/// THE WALK IN THE MODE: the arrows walk the FILTERED set; `j`/`k`
/// type like every other char (no exception table).
#[test]
fn the_arrows_walk_the_filtered_set_and_jk_type() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    for c in ['w', 'e'] {
        handle_key(
            key(KeyCode::Char(c)),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
    }

    // The one index space: the walk's catalog is the searched set.
    let visible = super::super::dash::visible_catalog(&monitor, &dashboard_driver);
    assert_eq!(visible.len(), 1, "the query narrowed the set");
    assert_eq!(visible[0].name.as_str(), "web");

    // `j`/`k` TYPE — the query grows, the set empties, the cursor
    // unseats (the empty set's honest face).
    handle_key(
        key(KeyCode::Char('j')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.table_search.query(),
        "wej",
        "j typed, never walked"
    );
    // The reset's zero stands until the render's clamp runs — the
    // empty set's unseat is the render's own law (the pty pin's).
    assert_eq!(dashboard_driver.table_selected, Some(0));

    // Backspace back to a match; the arrows walk the set again.
    handle_key(
        key(KeyCode::Backspace),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.table_selected, Some(0), "the reseat");
    handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(0),
        "one filtered row: the wrap walks onto itself"
    );
}

/// THE CONFIG GATE OUTRANKS THE MODE: with the pending note up, `/`
/// is swallowed like every non-`a`/`d` key — no mode ever opens.
#[test]
fn the_config_gate_outranks_the_search() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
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
        &tee,
    );
    assert!(
        !dashboard_driver.table_search.editing(),
        "the gate swallowed `/`"
    );
    assert!(state.note.is_some(), "the note never cleared");
}

// ---------------------------------------------------------------------
// THE DROPDOWN'S MODE
// ---------------------------------------------------------------------

/// THE DROPDOWN'S MODE: `/` opens on the glass, the typing filters
/// and RESEATS the name cursor onto the first match, `q` types, the
/// submit commits, and Enter (mode off) dispatches the seated name.
#[test]
fn the_dropdown_search_filters_and_reseats_the_cursor() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());

    // `/` opens — the glass is up, the mode is on.
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        state.modal.as_ref().is_some_and(Kind::search_editing),
        "the mode opened over the glass"
    );

    // `w` narrows to web — the cursor RESEATS onto the first (only)
    // visible row.
    handle_key(
        key(KeyCode::Char('w')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(cursor_of(&state).as_deref(), Some("web"), "the reseat");

    // `q` types, never quits; the query "wq" matches nothing — the
    // cursor is unseated (kept; `selected` answers None).
    let flow = handle_key(
        key(KeyCode::Char('q')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(state.modal.is_some(), "the glass stays under a typed q");
    let kind = state.modal.as_ref().expect("the glass stands");
    assert!(
        kind.selected(&monitor.summaries).is_none(),
        "the filtered-empty set answers None — Enter stays inert"
    );

    // Backspace back to "w"; the cursor reseats onto web.
    handle_key(
        key(KeyCode::Backspace),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(cursor_of(&state).as_deref(), Some("web"), "the reseat");

    // Enter submits: the mode ends, the filter stands, the glass
    // stays.
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_some(), "the submit never closed the glass");
    assert!(
        !state
            .modal
            .as_ref()
            .expect("the glass stands")
            .search_editing(),
        "the mode ended"
    );

    // Enter (mode off) dispatches the seated name — web's pane (the
    // fixture's parser attached: `switch_to` moves the aim only
    // where a parser speaks).
    monitor.attach_parser(&crate::entity::ProcessName::new("web"));
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the dispatch closed the glass");
    assert_eq!(
        monitor.chosen.as_ref().map(|name| name.as_str()),
        Some("web"),
        "the seated name dispatched"
    );
}

/// THE DIALOG'S ESC LADDER: the standing search takes clear-then-
/// close, the fresh search cancel-then-close — and the re-entered
/// mode over a standing value takes three (exit-keep, clear, close).
#[test]
fn the_dialogs_esc_ladder() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    // THE STANDING SEARCH LEFT ALONE: clear, then close.
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Char('w')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_some(), "esc 1 cleared, the glass stays");
    assert_eq!(
        state.modal.as_ref().map(Kind::search_query),
        Some(""),
        "the clear"
    );
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "esc 2 closed the glass");

    // THE FRESH SEARCH: cancel (exit + clear), then close.
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Char('w')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_some(), "esc 1 cancelled, the glass stays");
    assert_eq!(state.modal.as_ref().map(Kind::search_query), Some(""));
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "esc 2 closed the glass");

    // THE RE-ENTERED MODE: exit-keep, clear, close — three escs.
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Char('w')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_some(), "esc 1 exited only");
    assert_eq!(
        state.modal.as_ref().map(Kind::search_query),
        Some("w"),
        "the committed value kept"
    );
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        state.modal.as_ref().map(Kind::search_query),
        Some(""),
        "esc 2 cleared"
    );
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "esc 3 closed the glass");
}

/// TAB WAITS FOR THE MODE TO END — the glass's toggle swallowed
/// while the caret stands, answering the moment the mode is off.
#[test]
fn tab_waits_for_the_mode_to_end() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Tab),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_some(), "Tab waited — the glass stays");
    assert!(
        state.modal.as_ref().is_some_and(Kind::search_editing),
        "the mode still owns the keys"
    );

    // The fresh cancel ends the mode; NOW Tab toggles the glass.
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Tab),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "Tab toggled the glass shut");
}

// ---------------------------------------------------------------------
// THE MOUSE'S TWIN
// ---------------------------------------------------------------------

/// The click's event — a Left press at the given cell.
fn down_at(column: u16, row: u16) -> crossterm::event::MouseEvent {
    crossterm::event::MouseEvent {
        kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

/// The test's pre-paint stand-in for the render-written glass (the
/// arm hit-tests through the glass, so a stand-in must stand).
fn paint_glass(state: &mut Session) {
    if let Some(glass) = state
        .modal
        .as_mut()
        .and_then(|kind| kind.modal_glass_slot())
    {
        *glass = Some(ratatui::layout::Rect {
            x: 30,
            y: 5,
            width: 20,
            height: 8,
        });
    }
}

/// THE OUTSIDE CLICK IS ESC'S MOUSE TWIN — the search ladder's own
/// semantics: the bare glass dismisses whole (the old law), a
/// standing search's click CLEARS it (the glass stays), and the
/// mode's click exits exactly as the esc would.
#[test]
fn the_outside_click_rides_the_esc_ladder() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;

    // The bare glass: the click off it dismisses (the old law).
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    paint_glass(&mut state);
    handle_mouse(
        down_at(5, 5),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the bare glass dismissed");

    // The standing search: the click clears it — the glass STAYS.
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    handle_key(
        key(KeyCode::Char('/')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Char('w')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    paint_glass(&mut state);
    handle_mouse(
        down_at(5, 5),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_some(), "the twin cleared, never dismissed");
    assert_eq!(
        state.modal.as_ref().map(Kind::search_query),
        Some(""),
        "the standing search cleared"
    );

    // The ladder's next step answers: esc closes the bare glass.
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the clear's esc closed the glass");
}
