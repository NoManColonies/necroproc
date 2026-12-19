//! The theme keys' tests: the mode flip (`0` — the dispatch's own
//! move, the palette re-resolved, no wire, no note) and the theme
//! dialog (`t` — the glass raised mode-scoped, `t` again the
//! toggle, Enter the commit) — the dispatch without a terminal,
//! the world fixture's own laws.

use super::*;

/// THE FLIP KEY ON THE DASHBOARD: the same flip — the landing tab
/// must not matter (global chrome); no wire verb, no note.
#[test]
fn the_zero_key_flips_on_the_dashboard_without_a_wire() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Dashboard;
    crate::tui::theme::set_active(crate::tui::theme::Palette::DRACULA);
    let flow = handle_key(
        key(KeyCode::Char('0')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        matches!(flow, Flow::Continue),
        "the dashboard's flip redraws, never a control"
    );
    assert_eq!(state.theme_mode, crate::tui::theme::Mode::Light);
    assert!(state.note.is_none(), "no refusal — no wire spoke");
}

/// THE FLIP KEY: `0` flips the mode and re-resolves the palette —
/// session-only: no wire verb, no note, no modal; the flip
/// round-trip lands where it began.
#[test]
fn the_zero_key_flips_the_mode_without_a_wire() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    crate::tui::theme::set_active(crate::tui::theme::Palette::DRACULA);
    assert_eq!(state.theme_mode, crate::tui::theme::Mode::Dark);

    let flow = handle_key(
        key(KeyCode::Char('0')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue), "the flip redraws");
    assert_eq!(
        state.theme_mode,
        crate::tui::theme::Mode::Light,
        "the flip moved the mode"
    );
    assert_eq!(
        crate::tui::theme::active(),
        crate::tui::theme::Palette::DRACULAR_LIGHT,
        "the light cut serves"
    );
    assert!(state.note.is_none(), "no refusal — no wire spoke");
    assert!(state.modal.is_none(), "no glass rose");

    // The round trip: the dark seat back.
    let _ = handle_key(
        key(KeyCode::Char('0')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(state.theme_mode, crate::tui::theme::Mode::Dark);
    assert_eq!(
        crate::tui::theme::active(),
        crate::tui::theme::Palette::DRACULA
    );
}

/// THE THEME DIALOG'S KEYS: `t` raises the glass (mode-scoped, the
/// cursor on the active row), `t` again closes it (the toggle law),
/// Enter commits the caret's theme (the session's pick recorded,
/// the palette re-resolved, the glass closed behind it), and the
/// flip keys stay swallowed while the glass owns the keyboard.
#[test]
fn the_t_key_raises_walks_and_commits_the_glass() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    crate::tui::theme::set_active(crate::tui::theme::Palette::DRACULA);

    // The raise.
    let flow = handle_key(
        key(KeyCode::Char('t')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(matches!(flow, Flow::Continue));
    assert!(
        state.modal.as_ref().is_some_and(|kind| kind.is_themes()),
        "the glass rose"
    );

    // The toggle's second press closes.
    let _ = handle_key(
        key(KeyCode::Char('t')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the toggle closed the glass");

    // The raise again, then Enter: the commit — the pick recorded,
    // the palette re-resolved, the glass closed.
    let _ = handle_key(
        key(KeyCode::Char('t')),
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
    assert!(matches!(flow, Flow::Continue));
    assert!(state.modal.is_none(), "the commit closed the glass");
    assert_eq!(
        state.theme_pick[crate::tui::theme::Mode::Dark.index()],
        Some("dracula"),
        "the session's own pick for the dark mode"
    );
    assert_eq!(
        crate::tui::theme::active(),
        crate::tui::theme::Palette::DRACULA,
        "the idempotent commit keeps the face"
    );

    // THE FLIP SWALLOWED: `0` under the glass answers nothing —
    // the mode stands, the palette stands.
    let _ = handle_key(
        key(KeyCode::Char('t')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let _ = handle_key(
        key(KeyCode::Char('0')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        state.modal.as_ref().is_some_and(|kind| kind.is_themes()),
        "the glass still owns the keys"
    );
    assert_eq!(
        state.theme_mode,
        crate::tui::theme::Mode::Dark,
        "the flip never moved under the glass"
    );
}

/// THE ESC'S ROLLBACK: the glass opened, the caret walked (the
/// preview's breath is the render's own business — the session's
/// resolution untouched), Esc closes — the mode, the picks, the
/// palette exactly as the open left them.
#[test]
fn the_esc_closes_without_a_trace() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    crate::tui::theme::set_active(crate::tui::theme::Palette::DRACULA);
    let _ = handle_key(
        key(KeyCode::Char('t')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let _ = handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let _ = handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "the glass closed");
    assert_eq!(state.theme_mode, crate::tui::theme::Mode::Dark);
    assert_eq!(
        state.theme_pick,
        [None, None],
        "no pick recorded — the walk was sight"
    );
    assert_eq!(
        crate::tui::theme::active(),
        crate::tui::theme::Palette::DRACULA,
        "the palette never moved"
    );
}
