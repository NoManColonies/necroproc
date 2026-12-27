//! The bare windows' key tables, without a terminal: each mapped
//! key's flow (the tree's scroll, the tabular's walk, the row's
//! quick verbs, the menus), every foreign key swallowed, the
//! modal's shared remap riding whole.

use super::*;

#[test]
fn announced_shutdown_locks_both_bare_tables_except_ctrl_c() {
    for kind in [BareKind::Tree, BareKind::Table] {
        let (mut monitor, mut state, mut pane, mut dashboard) = world();
        crate::tui::shutdown::heard(&mut state, monitor.glyphs, 1);
        let mut press = |event| {
            handle_key(
                event,
                kind,
                &mut state,
                &mut monitor,
                &mut pane,
                &mut dashboard,
            )
        };
        assert!(matches!(press(key(KeyCode::Char('q'))), Flow::Continue));
        let mut interrupt = key(KeyCode::Char('c'));
        interrupt.modifiers = KeyModifiers::CONTROL;
        assert!(matches!(press(interrupt), Flow::Quit));
    }
}

/// THE WIDGET'S OWN TABLE: `q` and ctrl-c quit, the arrows scroll
/// the tree (saturating), `D` raises the diary, `R` raises its
/// confirm, `a`/`d` dispatch their config verbs on the press — and
/// every foreign key is swallowed whole (no
/// pages, no `s`, no monitor keys; nothing rises, nothing moves).
#[test]
fn the_bare_key_table_answers_its_own_and_swallows_the_rest() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();

    // THE EXITS.
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('q')),
            BareKind::Tree,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Quit
    ));
    assert!(matches!(
        handle_key(
            KeyEvent {
                code: KeyCode::Char('c'),
                modifiers: KeyModifiers::CONTROL,
                kind: KeyEventKind::Press,
                state: KeyEventState::NONE,
            },
            BareKind::Tree,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Quit
    ));

    // THE SCROLL: one row per press, saturating at the top.
    dashboard_driver.tree_scroll = 3;
    assert!(matches!(
        handle_key(
            key(KeyCode::Up),
            BareKind::Tree,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));
    assert_eq!(dashboard_driver.tree_scroll, 2);
    assert!(matches!(
        handle_key(
            key(KeyCode::Down),
            BareKind::Tree,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));
    assert_eq!(dashboard_driver.tree_scroll, 3);
    dashboard_driver.tree_scroll = 0;
    handle_key(
        key(KeyCode::Up),
        BareKind::Tree,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.tree_scroll, 0, "the top saturates");

    // THE GLOBAL CHROME: `D` is retired — the log page is the full
    // window's face and the bare window opens nothing — `R` raises
    // its confirm,
    // and `a`/`d` dispatch their config verbs on the press — the
    // bare window never gates, so the wire shape is the plain one.
    handle_key(
        key(KeyCode::Char('D')),
        BareKind::Tree,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(state.modal.is_none(), "`D` raises nothing — it retired");
    handle_key(
        key(KeyCode::Char('R')),
        BareKind::Tree,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    let Some(Kind::Confirm {
        title, action: got, ..
    }) = state.modal.as_ref()
    else {
        panic!("R must raise its confirm");
    };
    assert_eq!(got, &ConfirmAction::Revive, "R's own act");
    assert_eq!(
        &**title,
        &format!(" {} ", "revive every crashed process?"),
        "the question as title"
    );
    state.modal = None;
    for code in [KeyCode::Char('a'), KeyCode::Char('d')] {
        let flow = handle_key(
            key(code),
            BareKind::Tree,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        );
        assert!(
            matches!(flow, Flow::Control(_)),
            "{code:?} dispatches its config verb on the press"
        );
        assert!(state.modal.is_none(), "no glass over the bare window");
    }

    // THE FOREIGN KEYS: swallowed — nothing rises, nothing moves
    // (`?` among them — the keybind catalog is the full window's
    // documentation face; the bare windows stay
    // unmapped-and-unhinted, the keybind-table law's shape).
    dashboard_driver.tree_scroll = 7;
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('r')),
            BareKind::Tree,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver
        ),
        Flow::Control(_)
    ));
    for code in [
        KeyCode::Char('1'),
        KeyCode::Char('2'),
        KeyCode::Char('s'),
        KeyCode::Char('z'),
        KeyCode::Char(' '),
        KeyCode::Char('p'),
        KeyCode::Char('?'),
        KeyCode::Tab,
        KeyCode::Enter,
        KeyCode::Right,
        KeyCode::Left,
    ] {
        let flow = handle_key(
            key(code),
            BareKind::Tree,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        );
        assert!(matches!(flow, Flow::Continue), "{code:?} continues");
        assert!(state.modal.is_none(), "{code:?} raises nothing");
    }
    assert_eq!(
        dashboard_driver.tree_scroll, 7,
        "the foreign keys move nothing"
    );
}

/// THE MODAL'S SHARED REMAP RIDES WHOLE: with a modal up the bare
/// table stands down — the catalog's arrows scroll the catalog (not the
/// tree), Esc closes, and the shared arm's laws answer untouched.
#[test]
fn the_modal_owns_the_bare_keyboard_through_the_shared_remap() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    dashboard_driver.tree_scroll = 4;
    // The catalog stands in (the diary retired): the shared remap's
    // body is the law under test.
    state.modal = Some(Kind::hints(state.active));

    // The arrow scrolls the CATALOG — the tree's offset stands.
    handle_key(
        key(KeyCode::Down),
        BareKind::Tree,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.tree_scroll, 4, "the tree does not move");
    // Esc closes — the modal's own key through the shared arm.
    handle_key(
        key(KeyCode::Esc),
        BareKind::Tree,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(state.modal.is_none(), "Esc closed the catalog");

    // And `q` behind the close quits — the table's own key again.
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('q')),
            BareKind::Tree,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Quit
    ));
}

/// THE TABULAR KEY TABLE WALKS THE CURSOR AND OPENS THE MENU: the
/// first arrow lights row 0, the walk wraps at both edges (19's law),
/// `enter` opens the walked row's verb menu seated by the bare
/// geometry (header above, no rule), an unmapped enter (no cursor)
/// stays swallowed — and `q` quits, the foreign keys move nothing.
#[test]
fn the_tabular_key_table_walks_the_cursor_and_opens_the_menu() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();

    // THE WALK: the first press LIGHTS row 0; the wrap circles both
    // edges (two rows: 0 → 1 → 0 down, 0 → 1 up).
    handle_key(
        key(KeyCode::Down),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(0),
        "the first press lights"
    );
    handle_key(
        key(KeyCode::Down),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(dashboard_driver.table_selected, Some(1));
    handle_key(
        key(KeyCode::Down),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(0),
        "the walk wraps past the last row"
    );
    handle_key(
        key(KeyCode::Up),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        dashboard_driver.table_selected,
        Some(1),
        "the walk wraps past the first row"
    );

    // THE MENU: enter on the walked row opens the row's verb menu —
    // the glass named for the process it seats.
    handle_key(
        key(KeyCode::Enter),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    let Some(Kind::Menu { name, .. }) = state.modal.as_ref() else {
        panic!("enter opens the walked row's menu");
    };
    assert_eq!(name, &ProcessName::new("web"), "the walked row's own menu");
    state.modal = None;

    // THE UNMAPPED ENTER: no cursor, no menu — the gated verb's law.
    dashboard_driver.table_selected = None;
    handle_key(
        key(KeyCode::Enter),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(state.modal.is_none(), "a cursorless enter stays swallowed");

    // THE EXITS AND THE FOREIGN KEYS: `q` quits; the tree's arrows
    // move nothing here (the table's arrows walk the cursor, the
    // tree offset stands); everything foreign continues unmoved.
    dashboard_driver.tree_scroll = 5;
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('q')),
            BareKind::Table,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Quit
    ));
    for code in [KeyCode::Char('1'), KeyCode::Char('s'), KeyCode::Tab] {
        let flow = handle_key(
            key(code),
            BareKind::Table,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        );
        assert!(matches!(flow, Flow::Continue), "{code:?} continues");
        assert!(state.modal.is_none(), "{code:?} raises nothing");
    }
    assert_eq!(dashboard_driver.tree_scroll, 5, "the tree offset stands");
}

/// THE TABULAR'S ROW QUICK VERBS: `p` and `r`, the same pair the
/// dashboard's table half speaks — the selection the gate, the pin
/// bit naming the toggle's question (every state welcome), the
/// restart gate hiding the key from the at-rest states. THE TREE
/// STAYS OUT: no cursor, nothing to act on — the kind gate keeps
/// the tree's table free of the verbs.
#[test]
fn the_tabular_row_verbs_seat_the_confirm_glass() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();

    // `p` over the seated Alive row (row 0): the pin summon, the
    // cursor born on cancel.
    dashboard_driver.table_selected = Some(0);
    handle_key(
        key(KeyCode::Char('p')),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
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
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    let Some(Kind::Confirm { action, title, .. }) = state.modal.as_ref() else {
        panic!("p opened its confirm glass");
    };
    assert_eq!(*action, ConfirmAction::Unpin(ProcessName::new("api")));
    assert!(
        title.contains("unpin \"api\"?"),
        "the reversed question: {title:?}"
    );

    // `r` over a gate state: the bounce question names its row.
    state.modal = None;
    monitor.summaries[0].pinned = false;
    handle_key(
        key(KeyCode::Char('r')),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    let Some(Kind::Confirm { action, title, .. }) = state.modal.as_ref() else {
        panic!("r opened its confirm glass");
    };
    assert_eq!(*action, ConfirmAction::Restart(ProcessName::new("api")));
    assert!(
        title.contains("restart \"api\"?"),
        "the question: {title:?}"
    );

    // `r` over the at-rest row (row 1 is Idle): the gate hides the
    // key — no glass.
    state.modal = None;
    dashboard_driver.table_selected = Some(1);
    handle_key(
        key(KeyCode::Char('r')),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(state.modal.is_none(), "the at-rest row hides the key");

    // THE GATES: no cursor, nothing; the tree kind, nothing — even
    // with a cursor seated, the tree's table knows no verbs.
    for (code, kind, cursor) in [
        (KeyCode::Char('p'), BareKind::Table, None),
        (KeyCode::Char('r'), BareKind::Table, None),
        (KeyCode::Char('p'), BareKind::Tree, Some(0)),
        (KeyCode::Char('r'), BareKind::Tree, Some(0)),
    ] {
        state.modal = None;
        dashboard_driver.table_selected = cursor;
        handle_key(
            key(code),
            kind,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        );
        assert!(
            state.modal.is_none(),
            "{code:?} with {cursor:?} opens no glass on the {}",
            if kind == BareKind::Table {
                "tabular"
            } else {
                "tree"
            }
        );
    }
}

/// THE TABULAR'S PRESETS CHOOSER: `space` on the walked row raises
/// the same glass the monitor's pane and the dashboard's row raise —
/// bound to the ROW's name, SEATED on the row (the bare geometry's
/// own `+ 1` arithmetic: the header above the glass, no rule). The
/// tree kind has no cursor, so its `space` is swallowed whole.
#[test]
fn the_tabular_space_seats_the_presets_chooser_on_the_row() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    dashboard_driver.table_area = Rect {
        x: 0,
        y: 3,
        width: 80,
        height: 12,
    };

    // No cursor yet: the key is unmapped, like every gated verb.
    handle_key(
        key(KeyCode::Char(' ')),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(state.modal.is_none(), "no cursor, no chooser");

    // The walk lights row 0; `space` raises the chooser bound to the
    // row, the seat on the row (y 3 + 1 header + the strip 0 = 4).
    handle_key(
        key(KeyCode::Down),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    handle_key(
        key(KeyCode::Char(' ')),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    match state.modal.as_ref() {
        Some(Kind::Presets { name, anchor, .. }) => {
            assert_eq!(name.as_str(), "api", "the row's own name binds");
            assert_eq!(
                anchor.as_ref().map(|a| a.row),
                Some(4),
                "the seat rides the bare arithmetic"
            );
        }
        _ => panic!("the chooser rises over the walked row"),
    }

    // BELOW TWO PRESETS: the walked row's catalog holds one — the
    // chooser never opens, the key inerts (the gate's hidden face;
    // the satisfied side rode the arms above).
    state.modal = None;
    monitor.summaries[0].presets = vec![crate::wire::PresetSummary {
        name: crate::entity::PresetName::new("default"),
        depends_on: Vec::new(),
        deferred: false,
    }];
    handle_key(
        key(KeyCode::Char(' ')),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(state.modal.is_none(), "one preset, no chooser");

    // The tree kind: no cursor, nothing to act on — swallowed.
    state.modal = None;
    handle_key(
        key(KeyCode::Char(' ')),
        BareKind::Tree,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(state.modal.is_none(), "the tree's space is nobody's");
}

/// THE GOODBYE'S WIRE, BARE: the version dialog's restart routes
/// through the shared modal remap and comes back as the goodbye's
/// flow — and NO PAGE rises in the bare world: the bare loop's
/// install arm takes the wire as a PLAIN control (the full window's
/// rise is its own install arm's to perform).
#[test]
fn the_goodbye_wire_installs_plain_in_the_bare_world() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    let verdict = crate::rpc::version_verdict(env!("CARGO_PKG_VERSION"), Some("0.9.0"));
    state.modal = Some(Kind::version_mismatch(&verdict));
    // THE WALK AND THE CHOICE, through the bare table: the modal up
    // delegates to the shared remap, the cursor born on cancel steps
    // to confirm, and Enter dispatches.
    handle_key(
        key(KeyCode::Up),
        BareKind::Tree,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    let flow = handle_key(
        key(KeyCode::Enter),
        BareKind::Tree,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        matches!(flow, Flow::Shutdown(_)),
        "one wire for both glasses"
    );
    assert!(state.restarting, "the settle's restart route is armed");
    assert!(
        state.shutdown.is_none(),
        "no page rides the bare install — the loop's arm takes it plain"
    );
}
