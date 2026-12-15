//! The search capture's dropdown half: the mode's dispatch pins —
//! the glass's ownership, the input's own arrows, the dialog's esc
//! ladder, and the outside click riding it — split beside the key
//! table's tests (the house tests-file pattern; the file law).

use super::*;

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

/// THE INPUT'S OWN ARROWS ON THE GLASS: Up/Down swallowed (the name
/// cursor stands), Left/Right walk the caret — typing inserts at it,
/// Backspace eats before it.
#[test]
fn the_dropdown_arrows_belong_to_the_input() {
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
        key(KeyCode::Char('w')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(cursor_of(&state).as_deref(), Some("web"), "the reseat");

    // Up/Down SWALLOWED: the name cursor stands.
    handle_key(
        key(KeyCode::Up),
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
        cursor_of(&state).as_deref(),
        Some("web"),
        "the editing arrows never walk"
    );

    // LEFT to the head, the insert AT THE CARET: "ew" matches
    // nothing — the cursor keeps its name (selected None).
    handle_key(
        key(KeyCode::Left),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_key(
        key(KeyCode::Char('e')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let kind = state.modal.as_ref().expect("the glass stands");
    let Kind::Processes { search, .. } = kind else {
        panic!("the dropdown is the Processes kind");
    };
    assert_eq!(search.query(), "ew", "the insert spoke at the caret");
    assert_eq!(search.caret(), 1);
    assert!(
        kind.selected(&monitor.summaries).is_none(),
        "the empty set answers None"
    );

    // Backspace EATS BEFORE THE CARET: the 'e' goes, the reseat
    // walks the cursor back onto web.
    handle_key(
        key(KeyCode::Backspace),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(cursor_of(&state).as_deref(), Some("web"), "the reseat");

    // RIGHT parks the caret at the tail; the next char inserts there.
    handle_key(
        key(KeyCode::Right),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let kind = state.modal.as_ref().expect("the glass stands");
    let Kind::Processes { search, .. } = kind else {
        panic!("the dropdown is the Processes kind");
    };
    assert_eq!(search.caret(), 1, "the tail");
    handle_key(
        key(KeyCode::Char('q')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let kind = state.modal.as_ref().expect("the glass stands");
    let Kind::Processes { search, .. } = kind else {
        panic!("the dropdown is the Processes kind");
    };
    assert_eq!(search.query(), "wq", "the insert spoke at the tail");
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
