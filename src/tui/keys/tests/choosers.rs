//! The chooser family's vim walk: j/k ride the same cursor the
//! arrows do across ALL FIVE choosers — the dropdown, the picker,
//! the menu, the category dialog, the confirm glass — while the
//! cursorless faces swallow them and the digit jump stays the
//! menu's alone (the dispatch IS the table; the file law's
//! split).

use super::*;

/// THE CHOOSERS OWN j/k — ALL FIVE: the vim walk rides the same
/// cursor the arrows do across the family (the dropdown, the
/// picker, the menu, the category dialog, the confirm glass);
/// the digit jump stays the menu's alone (under every other
/// chooser the digits stay the tab digits' business — swallowed
/// with the modal); the cursorless faces keep swallowing j/k
/// (the diary's seat is the arrows' scroll, not a cursor).
#[test]
fn the_choosers_own_jk_and_the_menu_alone_the_digits() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    // The dropdown walks under j/k now — the same cursor the
    // arrows move, api → web → api.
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
        Some("web"),
        "j walked the dropdown's cursor to the second row"
    );
    handle_key(
        key(KeyCode::Char('k')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("api"),
        "k walked the cursor back"
    );

    // The digits stay swallowed under the dropdown — no tab
    // switch, the glass up.
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('1')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert!(state.modal.is_some(), "the digit never switched tabs");
    assert_eq!(
        cursor_of(&state).as_deref(),
        Some("api"),
        "the digit never jumped the dropdown"
    );
    state.modal = None;

    // The menu: j walks down, k walks back up — as ever.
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

    // The digit jump stays the menu's own: `2` lands on the
    // second row (navigation, never a trigger).
    handle_key(
        key(KeyCode::Char('2')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Kind::Menu { cursor, .. } = state.modal.as_ref().expect("the menu") else {
        panic!("the menu is up");
    };
    assert_eq!(*cursor, 1, "the digit jumped the menu's rows");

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
    state.modal = None;
    state.active = Tab::Monitor;

    // THE CURSORLESS FACES SWALLOW: the diary's j/k never scroll
    // its seat — the arrows keep that monopoly. The seat climbs a
    // row by the real arrow first; j/k must leave it standing
    // (a j that meant Down would drag it back to the live edge).
    let diary_tee = RingTee::new(8);
    state.modal = Some(Kind::logs(diary_tee));
    assert!(matches!(
        handle_key(
            key(KeyCode::Up),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    let Kind::Logs(diary) = state.modal.as_ref().expect("the diary") else {
        panic!("the diary is up");
    };
    assert_eq!(diary.offset(), 1, "the arrow climbed the seat");
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('j')),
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
            key(KeyCode::Char('k')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    let Kind::Logs(diary) = state.modal.as_ref().expect("the diary") else {
        panic!("the diary is up");
    };
    assert_eq!(
        diary.offset(),
        1,
        "the seat never moved under j/k — the arrows keep the diary"
    );
}
