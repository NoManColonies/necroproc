//! The verb menu's and the selection's dispatch pins — the
//! dashboard's walk, the menu's verdicts in flight, and the keys
//! that answer only there. Split beside the rest of the keybinding
//! table's tests (the house tests-file pattern; the file law).

use super::*;

use crate::entity::PresetName;

/// THE DASHBOARD'S SELECTION + MENU: Down/Up walk the table half's
/// cursor (WRAPPING — the ends hand to each other), Enter opens the
/// row's verb menu (the title is the row's name), Esc closes, and
/// Enter with no selection is unmapped.
/// The test's seat: the row the glass rides (the band is the raise's
/// own arithmetic — the key-path tests pin the row alone; the two
/// raise pins below assert the band against the driver's area).
fn seat(row: u16) -> crate::tui::modal::Anchor {
    crate::tui::modal::Anchor {
        row,
        band: ratatui::layout::Rect::default(),
    }
}

#[test]
fn the_dashboard_walks_its_selection_and_opens_the_menu() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    dashboard_driver.focus = Half::Table;

    // Enter with no cursor yet: unmapped — no menu rises.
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
    assert!(state.modal.is_none(), "no selection, no menu");

    // Down lights row 0, Down again walks to row 1 (the catalog is
    // api + web), a third Down WRAPS back to row 0.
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
        "the bottom wraps to the top"
    );

    // Up wraps back — past the top to the bottom, then walks home.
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
        Some(1),
        "the top wraps to the bottom"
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
        dashboard_driver.table_selected,
        Some(0),
        "and the walk comes home"
    );

    // Enter opens the row's menu; Esc closes it.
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
    let Kind::Menu { name, .. } = state.modal.as_ref().expect("the menu rose") else {
        panic!("Enter opened the verb menu");
    };
    assert_eq!(name.as_str(), "api");

    assert!(matches!(
        handle_key(
            key(KeyCode::Esc),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert!(state.modal.is_none(), "Esc closed the menu");

    // THE TREE'S LAW STANDS: focus on the tree half, Up/Down stay
    // the scroll they always were — the selection never moves.
    dashboard_driver.focus = Half::Tree;
    dashboard_driver.tree_scroll = 3;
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
        "the tree's scroll is not the table's cursor"
    );
    assert_eq!(dashboard_driver.tree_scroll, 2, "the tree half scrolled");
}

/// THE MENU'S DISPATCH: `view output` is the procs modal's Enter
/// path (the pane selects and opens), `restart` hands the loop a
/// control future, and the digits jump before Enter fires.
#[test]
fn the_menu_dispatches_the_rows_verbs() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    monitor.attach_parser(&ProcessName::new("web"));

    // The menu on WEB (row 1): Enter at open is the view — the aim
    // moves to web, the MONITOR SCREEN rises (the menu lives on the
    // dashboard; the pane opening carries the tab switch), the glass
    // closes.
    dashboard_driver.table_selected = Some(1);
    state.modal = Some(Kind::menu(&monitor.summaries[1], seat(0)));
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
    assert!(state.modal.is_none(), "the dispatch closed the glass");
    assert_eq!(
        monitor.chosen.as_ref().map(|name| name.as_str()),
        Some("web"),
        "the pane selected and opened"
    );
    assert_eq!(state.active, Tab::Monitor, "the pane's screen rose");

    // `restart` (the fourth row — the digit jumps, Enter fires): a
    // control future rides back to the loop, QUIETLY — no dialog
    // rises on its walk (the tree above speaks it). API IS ALIVE —
    // the restart row exists (a bounce for the running child).
    monitor.summaries[0].state = State::Alive;
    state.active = Tab::Dashboard;
    dashboard_driver.table_selected = Some(0);
    state.modal = Some(Kind::menu(&monitor.summaries[0], seat(0)));
    handle_key(
        key(KeyCode::Char('4')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(
        handle_key(
            key(KeyCode::Enter),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Quiet(_)
    ));
    assert!(state.modal.is_none(), "the walk's glass closes behind it");

    // The presets row (the THIRD row — every state's verb): Enter
    // RE-RAISES the chooser — the menu closes behind it, the glass
    // seating on the SAME row (the menu's own anchor carried over),
    // bound to the menu's own name.
    state.active = Tab::Dashboard;
    state.modal = Some(Kind::menu(&monitor.summaries[0], seat(0)));
    handle_key(
        key(KeyCode::Char('3')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    // The digit JUMPS the cursor; Enter dispatches the row.
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    match state.modal.as_ref() {
        Some(Kind::Presets { name, anchor, .. }) => {
            assert_eq!(name.as_str(), "api", "the menu's own name binds");
            assert_eq!(
                anchor.as_ref().map(|a| a.row),
                Some(0),
                "the menu's own anchor carries over"
            );
        }
        _ => panic!("the presets row re-raises the chooser"),
    }

    // The GLOBAL batch rite (the corpse's fifth row): the sweep
    // claims every crashed corpse in one call — no name rides it,
    // the same quiet face.
    monitor.summaries[1].state = State::Crashed(crate::entity::CrashReason::Exited(Some(1)));
    state.modal = Some(Kind::menu(&monitor.summaries[1], seat(0)));
    handle_key(
        key(KeyCode::Char('5')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(
        handle_key(
            key(KeyCode::Enter),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Quiet(_)
    ));

    // `unpin` (the pinned flip): the release rides back as control,
    // quiet like its siblings.
    monitor.summaries[1].pinned = true;
    state.modal = Some(Kind::menu(&monitor.summaries[1], seat(0)));
    handle_key(
        key(KeyCode::Char('2')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(
        handle_key(
            key(KeyCode::Enter),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Quiet(_)
    ));

    // THE LOUD PATH IS THE VIEW ALONE: the monitor's own verb keys
    // keep the dialog-bearing Control — the pane is the point there,
    // the walk's dialog its story. The quiet law is the MENU's. The
    // bare `r` pauses at its confirm, and the confirm's dispatch
    // keeps the loud Control there.
    monitor.summaries[1].pinned = false;
    monitor.chosen = Some(ProcessName::new("web"));
    state.active = Tab::Monitor;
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
        "the monitor's restart keeps the loud walk behind its confirm"
    );
}

/// THE MENU OWNS ITS KEYS: j/k ride the same cursor the arrows do —
/// but only under the menu (the dropdown's cursor ignores them, and
/// `1`/`2` stay the tab digits everywhere else).
#[test]
fn the_menu_owns_jk_and_the_digits() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    // The dropdown ignores j/k: the cursor stays put.
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    handle_key(
        key(KeyCode::Char('j')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("api"),
        "the dropdown's cursor never moved"
    );

    // The menu: j walks down, k walks back up.
    state.modal = Some(Kind::menu(&monitor.summaries[0], seat(0)));
    handle_key(
        key(KeyCode::Char('j')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Kind::Menu { cursor, .. } = state.modal.as_ref().expect("the menu") else {
        panic!("the menu is up");
    };
    assert_eq!(*cursor, 1, "j walked to the second row");
    handle_key(
        key(KeyCode::Char('k')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Kind::Menu { cursor, .. } = state.modal.as_ref().expect("the menu") else {
        panic!("the menu is up");
    };
    assert_eq!(*cursor, 0, "k walked back to the first row");

    // A verb key stays swallowed under the menu (the modal law):
    // `q` never quits, `r` never restarts, Tab never toggles focus.
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('q')),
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
    state.active = Tab::Dashboard;
    dashboard_driver.focus = Half::Tree;
    handle_key(
        key(KeyCode::Tab),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.focus,
        Half::Tree,
        "Tab is swallowed under the menu"
    );
    assert!(state.modal.is_some(), "the menu stayed up");
}

/// THE MOUSE'S HALF: a left click inside the catalog's glass seats
/// the cursor (and the half's focus — the keys answer the row the
/// click chose), the right click seats AND opens the verb menu on
/// the clicked row; a modal owns the clicks as it owns the keys, the
/// tree half is click-inert, and the monitor screen's stale geometry
/// answers nothing.
#[test]
fn the_mouse_seats_the_cursor_and_the_right_button_opens_the_menu() {
    use crossterm::event::MouseButton;

    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    monitor.summaries[0].state = State::Alive;
    // The render-written geometry: the tree on the upper half, the
    // table on the lower — rule at 12, header at 13, the data rows
    // from 14.
    dashboard_driver.tree_area = ratatui::layout::Rect {
        x: 0,
        y: 0,
        width: 80,
        height: 12,
    };
    dashboard_driver.table_area = ratatui::layout::Rect {
        x: 0,
        y: 12,
        width: 80,
        height: 12,
    };
    let mouse = |kind, row| MouseEvent {
        kind,
        column: 8,
        row,
        modifiers: KeyModifiers::NONE,
    };

    // THE LEFT CLICK SEATS ONLY: the strip under the pointer is the
    // second data row (index 1) — the cursor lands there, the focus
    // follows, and no glass rises.
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Left), 15),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.table_selected, Some(1));
    assert_eq!(
        dashboard_driver.focus,
        Half::Table,
        "the keys follow the click"
    );
    assert!(
        state.modal.is_none(),
        "the left button never opens the glass"
    );

    // THE RIGHT CLICK OPENS: the same seat plus the verb menu on the
    // clicked row (web — the title is the name).
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Right), 16),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.table_selected, Some(1));
    let Some(Kind::Menu {
        title,
        anchor,
        glass,
        ..
    }) = state.modal.as_ref()
    else {
        panic!("the right click opens the menu");
    };
    assert_eq!(title, " web ", "the menu on the clicked row");
    assert_eq!(anchor.row, 16, "the glass seats at the clicked strip");
    assert_eq!(
        anchor.band, dashboard_driver.table_area,
        "the band rides the pane"
    );
    assert!(glass.is_none(), "the rect waits for the render");

    // A MODAL OWNS THE CLICKS: with the glass up, a right click on
    // the tree's glass and a left click on a table row answer
    // nothing — the menu holds, the seat holds.
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Right), 3),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Left), 14),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.table_selected, Some(1), "the seat held");
    let Some(Kind::Menu { title, .. }) = state.modal.as_ref() else {
        panic!("the modal owns the clicks — the menu held");
    };
    assert_eq!(title, " web ", "the same menu held");

    // ESC CLOSES (the keys' own law), then THE TREE IS CLICK-INERT:
    // a left press in the tree's glass seats nothing and opens
    // nothing.
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none());
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Left), 5),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(1),
        "the tree click left the seat alone"
    );
    assert!(state.modal.is_none(), "the tree click opens nothing");

    // THE MONITOR SCREEN'S STALE GEOMETRY: the areas are the
    // dashboard's last render — the same coordinates answer nothing
    // once the monitor is up (no seat, no glass).
    state.active = Tab::Monitor;
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Right), 16),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "no glass on the monitor screen");
    assert_eq!(
        dashboard_driver.table_selected,
        Some(1),
        "the seat untouched"
    );
}

/// THE KEYBOARD SEAT: Enter's glass anchors at the selected row's own
/// strip — the same strip arithmetic the hit-test reads forward (the
/// rule and header spent, the scroll window between).
#[test]
fn the_keyboard_menu_seats_at_the_selected_row() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    dashboard_driver.focus = Half::Table;
    monitor.summaries[0].state = State::Alive;
    dashboard_driver.table_area = ratatui::layout::Rect {
        x: 0,
        y: 12,
        width: 80,
        height: 12,
    };
    // The window parked one row deep: the cursor on the second row
    // rides the strip the scroll spent — the anchor is the strip the
    // row actually paints on.
    dashboard_driver.table_scroll = 1;
    dashboard_driver.table_selected = Some(1);
    handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Some(Kind::Menu { anchor, glass, .. }) = state.modal.as_ref() else {
        panic!("Enter opens the menu");
    };
    assert_eq!(anchor.row, 14, "the rule and header spent, the scroll too");
    assert_eq!(
        anchor.band, dashboard_driver.table_area,
        "the band rides the pane"
    );
    assert!(glass.is_none(), "the rect waits for the render");
}

/// THE OUTSIDE CLICK DISMISSES — THE GLOBAL RULE: a press off any
/// modal's glass is Esc's mouse twin — consumed (it seats nothing,
/// opens nothing); a press on the glass's chrome is inert; the
/// pre-paint glass (no rect yet) stays inert; and the scope is every
/// modal — the choosers, the diary, the progress dialog alike.
#[test]
fn the_outside_click_dismisses_every_modal() {
    use crossterm::event::MouseButton;

    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    monitor.summaries[0].state = State::Alive;
    dashboard_driver.table_area = ratatui::layout::Rect {
        x: 0,
        y: 12,
        width: 80,
        height: 12,
    };
    let mouse = |kind, column, row| MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    };
    let paint_glass = |state: &mut Session| {
        if let Some(glass) = state
            .modal
            .as_mut()
            .and_then(|kind| kind.modal_glass_slot())
        {
            *glass = Some(ratatui::layout::Rect {
                x: 30,
                y: 16,
                width: 20,
                height: 6,
            });
        }
    };

    // The menu up (the mouse path's own open), the glass painted.
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Right), 30, 16),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_some(), "the right click opened");
    paint_glass(&mut state);

    // THE OUTSIDE PRESS: the tree's glass — the menu closes, and the
    // click is CONSUMED: no cursor seat (the table's geometry never
    // hears it).
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Left), 4, 5),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the outside click dismisses");
    assert_eq!(
        dashboard_driver.table_selected,
        Some(1),
        "the dismiss consumed the click — no seat"
    );

    // Reopened: A PRESS ON THE GLASS'S CHROME (the title border) is
    // inert — the menu holds (the rows answer the click with their
    // own law: the row press chooses, pinned below).
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Right), 30, 16),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    paint_glass(&mut state);
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Left), 35, 16),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_some(), "the glass's chrome is inert");

    // THE PRE-PAINT GLASS: rect still None (the menu just opened,
    // no frame painted yet) — the click stays inert, no dismissal.
    if let Some(Kind::Menu { glass, .. }) = state.modal.as_mut() {
        *glass = None;
    }
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Left), 4, 5),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_some(), "no rect, no judgment");

    // THE GLOBAL RULE'S WHOLE SCOPE: the picker, the diary, and the
    // progress dialog dismiss on the same outside press — the
    // dialog closing aborting nothing (exactly Esc's semantics), the
    // diary's seat simply gone.
    state.modal = Some(Kind::Presets {
        title: " preset ".into(),
        name: ProcessName::new("web"),
        payloads: Vec::new(),
        rows: Vec::new(),
        cursor: 0,
        hover: None,
        anchor: None,
        glass: Some(ratatui::layout::Rect {
            x: 30,
            y: 16,
            width: 20,
            height: 6,
        }),
    });
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Right), 4, 5),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the picker dismisses too");

    state.modal = Some(Kind::logs(RingTee::new(8)));
    paint_glass(&mut state);
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Right), 4, 5),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the diary dismisses too");

    let seed = crate::tui::progress::ProgressSeed {
        verb: "restart".into(),
        roots: vec![ProcessName::new("web")],
        concluded: tokio::sync::watch::channel(None).1,
    };
    state.modal = Some(Kind::Progress(crate::tui::progress::Dialog::new(
        seed,
        &crate::cli::glyphs::Glyphs::ASCII,
    )));
    paint_glass(&mut state);
    handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Right), 4, 5),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the progress dialog dismisses too");
}

/// THE CHOOSERS' ROW CLICKS: a LEFT press on a chooser's row is that
/// row's choice — the cursor seats at the clicked row and Enter's
/// dispatch fires. The dropdown's pane switches; the picker's pin
/// rides back as a control future; the menu's verb walks quietly.
/// The glass chrome (title, borders) and the below-the-rows glass
/// are not rows: a press there is inert.
#[test]
fn the_choosers_rows_answer_the_click() {
    use crossterm::event::MouseButton;

    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Monitor;
    monitor.summaries[0].state = State::Alive;
    // The pane behind web: `switch_to` moves only where a parser
    // speaks (the fixture's law) — the dropdown's click must land.
    monitor.attach_parser(&ProcessName::new("web"));
    let mouse = |column, row| MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    };
    let paint_glass = |state: &mut Session| {
        if let Some(kind) = state.modal.as_mut()
            && let Some(glass) = kind.modal_glass_slot()
        {
            *glass = Some(ratatui::layout::Rect {
                x: 10,
                y: 5,
                width: 20,
                height: 6,
            });
        }
    };

    // THE DROPDOWN: two processes (api the cursor, web the second
    // row) — a press on web's row seats the cursor by NAME and
    // fires the pane switch (the dropdown's whole Enter path).
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    paint_glass(&mut state);
    handle_mouse(
        mouse(15, 7), // the glass's second interior row (y 5 title, y 6 api, y 7 web)
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the choice closed the glass");
    assert_eq!(
        monitor.chosen.as_ref().map(|name| name.as_str()),
        Some("web"),
        "the click chose the clicked row"
    );

    // THE PICKER: two presets — a press on the second fires the pin
    // (the control future the dialog-bearing Enter path produces).
    state.modal = Kind::presets(
        &[PresetName::new("chant"), PresetName::new("hum")],
        None,
        &ProcessName::new("web"),
        None,
    );
    paint_glass(&mut state);
    let flow = {
        handle_mouse(
            mouse(15, 7),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        )
    };
    assert!(state.modal.is_none(), "the choice closed the glass");
    assert!(
        matches!(flow, Flow::Control(_)),
        "the picker's pin rode back as control"
    );

    // THE MENU: the verb under the click walks quietly (the mouse
    // row-click and Enter share the dispatch).
    state.active = Tab::Dashboard;
    state.modal = Some(Kind::menu(&monitor.summaries[0], seat(0))); // api alive: view, pin, restart
    paint_glass(&mut state);
    handle_mouse(
        mouse(15, 9), // the fourth interior row — `4 restart`
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the choice closed the glass");

    // THE CHROME IS NOT A ROW: the title border and the below-the-
    // rows glass answer nothing — the menu stays up, nothing fires.
    state.modal = Some(Kind::menu(&monitor.summaries[0], seat(0)));
    paint_glass(&mut state);
    handle_mouse(
        mouse(15, 5), // the title border
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    handle_mouse(
        mouse(15, 10), // the bottom border (rows 6, 7, 8 only)
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_some(), "the chrome is inert");
}
