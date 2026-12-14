//! The bare keybinds' confirm glass — the monitor's process verbs
//! (`p`/`r`) and the global batch (`R`) ask their questions before
//! the wire: the key opens the glass (the title carrying the
//! question, the action riding the variant), the firing gesture
//! walks up and Enter, and the dispatch maps each action back to the
//! exact flow its bare key used to build. The config verbs' and the
//! gate's pins live beside the keybinding table's other tests (the
//! file law).

use crossterm::event::KeyCode;

use super::*;

/// `p` ASKS ITS TOGGLE'S DIRECTION: unpinned opens the pin question,
/// pinned opens the unpin question — the name in both, the action
/// riding the variant, the cursor born on cancel.
#[test]
fn p_names_the_toggle_direction() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    let flow = handle_key(
        key(KeyCode::Char('p')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue), "the glass rises quietly");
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

    // The pinned flip: the question reverses with the pin bit.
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
}

/// `r` ASKS AFTER THE PROCESS IT WOULD BOUNCE: the name in the
/// title, the action carrying the target.
#[test]
fn r_names_its_process() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    let flow = handle_key(
        key(KeyCode::Char('r')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    let Some(Kind::Confirm { action, title, .. }) = state.modal.as_ref() else {
        panic!("r opened its confirm glass");
    };
    assert_eq!(*action, ConfirmAction::Restart(ProcessName::new("api")));
    assert!(
        title.contains("restart \"api\"?"),
        "the question: {title:?}"
    );
}

/// NO CHOSEN, NO GLASS: `p` and `r` act on the chosen pane, and the
/// dashboard has none — the keys stay unmapped there (the verbs'
/// screen gate, unchanged by the confirm).
#[test]
fn p_and_r_without_a_chosen_process_stay_unmapped() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    monitor.chosen = None;

    for code in [KeyCode::Char('p'), KeyCode::Char('r')] {
        assert!(matches!(
            handle_key(
                key(code),
                &mut state,
                &mut monitor,
                &mut monitor_driver,
                &mut dashboard_driver,
                &tee
            ),
            Flow::Continue
        ));
        assert!(state.modal.is_none(), "{code:?} opened no glass");
    }
}

/// `R` ASKS BEFORE THE SWEEP: the batch rite's question, the action
/// riding bare — no name, the sweep claims every corpse.
#[test]
fn r_capital_asks_before_the_sweep() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    let flow = handle_key(
        key(KeyCode::Char('R')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    let Some(Kind::Confirm { action, title, .. }) = state.modal.as_ref() else {
        panic!("R opened its confirm glass");
    };
    assert_eq!(*action, ConfirmAction::Revive);
    assert!(
        title.contains("revive every crashed process?"),
        "the question: {title:?}"
    );
}

/// THE DISPATCH PER ACTION: the confirm row fires each action's
/// exact wire — the process verbs as control calls, the batch rite
/// screen-scoped. The future is never polled here — the assertion is
/// the Flow, not the reply.
#[test]
fn the_dispatch_maps_every_action() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    // The process verbs off the key presses: pin, restart (the
    // unpin's dispatch shape rides `p`'s pinned flip — same control
    // wrapper, the Unpinned settle).
    for code in [KeyCode::Char('p'), KeyCode::Char('r')] {
        handle_key(
            key(code),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        let flow = fire_confirm(
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        assert!(
            matches!(flow, Flow::Control(_)),
            "{code:?}'s confirm fires a control call"
        );
        assert!(state.modal.is_none(), "the glass closed behind the verb");
    }

    // The pinned flip's dispatch: unpin rides back as control too.
    monitor.summaries[0].pinned = true;
    handle_key(
        key(KeyCode::Char('p')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(
        fire_confirm(
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Control(_)
    ));

    // The batch rite's dispatch: the loud dialog on the monitor (the
    // dashboard's QUIET half of the law is the global-keys pin).
    handle_key(
        key(KeyCode::Char('R')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(
        fire_confirm(
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Control(_)
    ));
}

/// THE DISPATCH LEARNS THE QUIET LAW: the row verbs' confirms take
/// the `Revive` arm's tab split — on the DASHBOARD they walk QUIETLY
/// (the table is the progress view; no dialog rises over the row
/// throbbing its own walk), on the MONITOR they stay the loud
/// control calls (the pane speaks the stages). The batch rite keeps
/// its own scoping (the dashboard's quiet half is the global pin).
/// The future is never polled here — the assertion is the Flow.
#[test]
fn the_row_verbs_dispatch_quiet_on_the_dashboard() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    dashboard_driver.focus = Half::Table;
    dashboard_driver.table_selected = Some(0);
    monitor.summaries[0].state = State::Alive;

    // Pin, restart, and the pinned flip's unpin — each a Quiet call.
    for code in [KeyCode::Char('p'), KeyCode::Char('r')] {
        handle_key(
            key(code),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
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
            "{code:?}'s confirm walks quiet on the dashboard"
        );
        assert!(state.modal.is_none(), "the glass closed behind the verb");
    }

    monitor.summaries[0].pinned = true;
    handle_key(
        key(KeyCode::Char('p')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(
        fire_confirm(
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Quiet(_)
    ));
}

/// THE KEYS' INERT FLOWS BELOW TWO PRESETS: `space` on a
/// one-preset row is nobody's — the chooser never opens, the modal
/// stays `None`, on BOTH windows (the dashboard's seated row and
/// the monitor's pane; the raise paths no-op through their `if let
/// Some` fallthrough). The satisfied side rides the raise pin
/// above.
#[test]
fn the_space_inerts_below_two_presets_on_both_windows() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    monitor.summaries[0].presets = vec![crate::wire::PresetSummary {
        name: crate::entity::PresetName::new("default"),
        depends_on: Vec::new(),
        deferred: false,
    }];

    // THE DASHBOARD'S SEATED ROW: the gate answers before the glass.
    state.active = Tab::Dashboard;
    dashboard_driver.focus = Half::Table;
    dashboard_driver.table_selected = Some(0);
    dashboard_driver.table_area = ratatui::layout::Rect {
        x: 0,
        y: 4,
        width: 80,
        height: 10,
    };
    handle_key(
        key(KeyCode::Char(' ')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "one preset, no chooser");

    // THE MONITOR'S PANE: the same silence.
    state.active = Tab::Monitor;
    handle_key(
        key(KeyCode::Char(' ')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the pane's space inerts too");
}

/// THE PRESETS CHOOSER'S DISPATCH: the swap takes the same tab
/// split — the chooser raised from the dashboard's seated row walks
/// its pin-with-preset QUIETLY (the row throbs its own swap), the
/// monitor's pane-raised chooser keeps the loud control call. And
/// the dispatch reads the CHOOSER'S OWN name — the raiser's
/// referent, not the monitor's chosen at Enter time.
#[test]
fn the_presets_swap_dispatches_by_the_choosers_own_name_and_tab() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    monitor.summaries[0].state = State::Alive;
    monitor.summaries[0].presets = vec![
        crate::wire::PresetSummary {
            name: crate::entity::PresetName::new("default"),
            depends_on: Vec::new(),
            deferred: false,
        },
        crate::wire::PresetSummary {
            name: crate::entity::PresetName::new("pool"),
            depends_on: Vec::new(),
            deferred: false,
        },
    ];

    // THE DASHBOARD'S ROW: `space` raises the chooser SEATED — bound
    // to the row's name, the anchor riding the table's arithmetic
    // (y 4 + 2 rule/header + the strip 0 = 6); Enter walks Quiet.
    state.active = Tab::Dashboard;
    dashboard_driver.focus = Half::Table;
    dashboard_driver.table_selected = Some(0);
    dashboard_driver.table_area = ratatui::layout::Rect {
        x: 0,
        y: 4,
        width: 80,
        height: 10,
    };
    handle_key(
        key(KeyCode::Char(' ')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    match state.modal.as_ref() {
        Some(Kind::Presets { name, anchor, .. }) => {
            assert_eq!(name.as_str(), "api", "the row's own name binds");
            assert_eq!(
                anchor.as_ref().map(|a| a.row),
                Some(6),
                "the seat rides the table arithmetic"
            );
        }
        _ => panic!("the chooser rises over the seated row"),
    }
    let flow = handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        matches!(flow, Flow::Quiet(_)),
        "the seated row's swap walks quiet on the dashboard"
    );
    assert!(state.modal.is_none(), "the choice closed the glass");

    // THE MONITOR'S PANE: the centered chooser stands (no row to
    // seat on), and Enter walks Control — the loud dialog stays the
    // monitor's face.
    state.active = Tab::Monitor;
    handle_key(
        key(KeyCode::Char(' ')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    match state.modal.as_ref() {
        Some(Kind::Presets { anchor, .. }) => {
            assert_eq!(*anchor, None, "the pane's chooser centers");
        }
        _ => panic!("the pane's chooser rises"),
    }
    let flow = handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        matches!(flow, Flow::Control(_)),
        "the pane's swap stays the loud control call"
    );

    // THE TREE HALF: `space` is nobody's — swallowed whole.
    state.active = Tab::Dashboard;
    dashboard_driver.focus = Half::Tree;
    handle_key(
        key(KeyCode::Char(' ')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the tree's space is nobody's");
}

/// THE CANCEL IS SAFE FOR EVERY ACTION: born on cancel, the bare
/// Enter closes the glass and fires NOTHING — whatever the act
/// would have been.
#[test]
fn the_bare_enter_closes_every_confirm_without_a_wire() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    for code in [KeyCode::Char('p'), KeyCode::Char('r'), KeyCode::Char('R')] {
        handle_key(
            key(code),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        let flow = handle_key(
            key(KeyCode::Enter),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        assert!(
            matches!(flow, Flow::Continue),
            "{code:?}'s cancel closed without a wire"
        );
        assert!(state.modal.is_none());
    }
}
