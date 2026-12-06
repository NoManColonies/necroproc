//! The keybinding table's tests: the dispatch without a terminal —
//! the world fixture (a raised-looking monitor, the session, the two
//! screen drivers), the key/mouse events, and every swallow law the
//! loop relies on.

use std::sync::Arc;

use crossterm::event::KeyCode;
use crossterm::event::KeyEvent;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyEventState;
use crossterm::event::KeyModifiers;
use crossterm::event::MouseEvent;
use crossterm::event::MouseEventKind;

use crate::entity::ProcessName;
use crate::entity::State;
use crate::tui::SeatToken;
use crate::tui::dashboard;
use crate::tui::driver::DashboardDriver;
use crate::tui::driver::Half;
use crate::tui::driver::MonitorDriver;
use crate::tui::driver::Tab;
use crate::tui::modal::Kind;
use crate::tui::monitor::Monitor;
use crate::tui::note::Note;
use crate::tui::session::Session;
use crate::util::logging::RingTee;
use crate::wire::ProcessSummary;

use super::Flow;
use super::handle_key;
use super::handle_mouse;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }
}

fn summary(name: &str, state: State) -> ProcessSummary {
    ProcessSummary {
        name: ProcessName::new(name),
        state,
        health: crate::entity::Health::None,
        geometry: crate::wire::ScreenGeometry {
            rows: 24,
            cols: 80,
            scrollback: 1000,
        },
        pid: None,
        uptime_ms: None,
        restarts: 0,
        last_death: None,
        pinned: false,
        active_preset: None,
        default_pin_preset: crate::entity::PresetName::new("default"),
        default_dep_preset: crate::entity::PresetName::new("default"),
        presets: vec![crate::entity::PresetName::new("default")],
        depends_on: Vec::new(),
        cwd: None,
    }
}

/// A raised-looking monitor (no daemon behind it), the session
/// that would ride the loop — landed on the MONITOR (the aimed
/// landing; the verbs answer) — and the two screen drivers, the
/// dispatch's stand-ins.
fn world() -> (Monitor, Session, RingTee, MonitorDriver, DashboardDriver) {
    let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
    let monitor = Monitor::fixture(summaries, Some(ProcessName::new("api")));
    let seat: SeatToken = Arc::new(parking_lot::Mutex::new(None));
    let mut state = Session::new(seat, Tab::Monitor);
    state.active = Tab::Monitor;
    let monitor_driver = MonitorDriver::new(tee_redraw(), &monitor.summaries);
    let dashboard_driver =
        DashboardDriver::new(Box::pin(tokio_stream::pending()), &monitor.summaries);
    (
        monitor,
        state,
        RingTee::new(8),
        monitor_driver,
        dashboard_driver,
    )
}

/// A redraw watch no sender ever bumps — the driver fixture's
/// quiet arm (the senders cannot drop here either; the receiver
/// outlives the test).
fn tee_redraw() -> tokio::sync::watch::Receiver<u64> {
    let (_tx, rx) = tokio::sync::watch::channel(0u64);
    rx
}

fn cursor_of(state: &Session) -> Option<String> {
    match state.modal.as_ref() {
        Some(Kind::Processes { cursor, .. }) => Some(cursor.as_str().to_string()),
        _ => None,
    }
}

/// `q` quits the open world; under a modal it is swallowed — a
/// stray quit from inside a list being browsed is how windows
/// lose work.
#[test]
fn q_quits_the_open_world_and_waits_behind_a_modal() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    assert!(matches!(
        handle_key(
            key(KeyCode::Char('q')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Quit
    ));

    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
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
    assert!(state.modal.is_some(), "the modal stays up behind `q`");
}

/// Ctrl-c is the reflex exit everywhere — raw mode swallows the
/// terminal's own SIGINT, and a modal up is no reason to trap a
/// panicking operator.
#[test]
fn ctrl_c_quits_even_under_a_modal() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());

    let ctrl_c = KeyEvent {
        code: KeyCode::Char('c'),
        modifiers: KeyModifiers::CONTROL,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    };
    assert!(matches!(
        handle_key(
            ctrl_c,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Quit
    ));
}

/// The acknowledge law: any keypress clears the last refusal and
/// disarms the carousel's ADVANCE GATE — acknowledgement, not a
/// timer.
#[test]
fn a_fresh_keypress_acknowledges_the_refusal() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.note = Some(crate::tui::note::Note::new(
        "the gate refused".to_owned(),
        tokio::time::Instant::now(),
    ));
    state.advance_at = Some(tokio::time::Instant::now());

    handle_key(
        key(KeyCode::Char('x')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.note.is_none(), "the note is a flag, not a timer");
    assert!(state.advance_at.is_none(), "the advance gate disarms");
}

/// The toggles: each modal closes on its own key's second press,
/// and the OTHER toggle keys are swallowed while a modal is up —
/// a modal owns the keyboard. Esc closes any.
#[test]
fn the_toggles_close_only_their_own_modal() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    let picker = || {
        Kind::presets(
            &[crate::entity::PresetName::new("chant")],
            None,
            Some(&ProcessName::new("api")),
        )
        .expect("the catalog opens")
    };

    // Tab closes the dropdown (its own key's second press)…
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
    assert!(matches!(
        handle_key(
            key(KeyCode::Tab),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert!(state.modal.is_none(), "Tab toggled the dropdown shut");

    // …but over the picker Tab is swallowed: the picker stays.
    state.modal = Some(picker());
    handle_key(
        key(KeyCode::Tab),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_some(), "a modal owns the keyboard");

    // Esc closes any.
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
    assert!(state.modal.is_none());
}

/// Every verb key is swallowed inside a modal — `p` inside a
/// modal is swallowed, never a pin.
#[test]
fn a_verb_key_inside_a_modal_is_swallowed() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());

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
    assert!(state.modal.is_some(), "the modal stays up");
}

/// The arrows walk the LIVE dropdown (the cursor anchored by
/// name) and are swallowed when no modal holds them.
#[test]
fn the_arrows_walk_the_dropdown_and_fall_through_without_one() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());

    assert!(matches!(
        handle_key(
            key(KeyCode::Down),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert_eq!(cursor_of(&state).as_deref(), Some("web"), "api → web");

    state.modal = None;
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
    assert!(state.modal.is_none(), "no modal, no chooser to walk");
}

/// The diary opens under `L` and the arrows route to its scroll
/// seat, not to a chooser.
#[test]
fn l_opens_the_diary_and_the_arrows_scroll_it() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    assert!(matches!(
        handle_key(
            key(KeyCode::Char('L')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert!(state.modal.as_ref().is_some_and(|kind| kind.is_logs()));

    handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        state.modal.as_ref().is_some_and(|kind| kind.is_logs()),
        "the diary stays up — the arrow scrolled its seat"
    );
}

/// The config acknowledge (`a`) and refusal (`d`) are GLOBAL
/// control verbs — the call is handed to the loop's control slot
/// regardless of the world's state (nothing-pending refuses 409 in
/// the daemon; the footer note speaks it). The future is never
/// polled here — the assertion is the Flow, not the reply.
#[test]
fn a_and_d_are_the_config_verbs_control_calls() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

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
    state.control = Box::pin(std::future::pending());
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('d')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Control(_)
    ));
}

/// THE CONFIG GATE: with the pending note up, EVERY keybind
/// except `a`/`d` is swallowed — no verb, no modal, no freeze, no
/// quit (`q` is a keybind; ctrl-c alone keeps the reflex) — and
/// the note cannot be dismissed by any of them. The gate lifts
/// only in the settle arms (not the keys' business).
#[test]
fn the_config_gate_swallows_every_keybind_but_a_and_d() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.config_gate = true;
    state.note = Some(Note::new(
        "config change pending (abc) — a apply · d discard".to_string(),
        tokio::time::Instant::now(),
    ));

    // The verbs: swallowed.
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
    // The diary: swallowed (`L` never opens it under the gate).
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('L')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert!(state.modal.is_none(), "no modal rises under the gate");
    // `q` is a keybind — swallowed too.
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
    // The note SURVIVED every swallow (it cannot be dismissed any
    // other way).
    assert!(
        state.note.is_some(),
        "the pending note stays up until a or d"
    );

    // The acknowledges: the ONLY keys that act.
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
    state.control = Box::pin(std::future::pending());
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('d')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Control(_)
    ));
}

/// Ctrl-c keeps the reflex under the gate — the panicking-operator
/// law holds in every state.
#[test]
fn ctrl_c_quits_even_under_the_config_gate() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.config_gate = true;

    let mut ctrl_c = key(KeyCode::Char('c'));
    ctrl_c
        .modifiers
        .insert(crossterm::event::KeyModifiers::CONTROL);
    assert!(matches!(
        handle_key(
            ctrl_c,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Quit
    ));
}

/// The config verbs stay verbs with a modal up? No — a modal owns
/// the keyboard: `a` inside a modal is swallowed, never an apply.
#[test]
fn a_is_swallowed_while_a_modal_is_up() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Some(Kind::logs(tee.clone()));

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
        state.modal.as_ref().is_some_and(|kind| kind.is_logs()),
        "the diary stays up — the key was swallowed"
    );
}

/// The progress dialog: cursorless and seatless — Enter no-ops on
/// it (it is not a chooser), the verb keys are swallowed while it
/// is up (a modal owns the keyboard), and Esc alone closes it.
#[test]
fn the_progress_dialog_owns_the_keyboard_until_esc() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    let (_sender, concluded) = tokio::sync::watch::channel(false);
    state.modal = Some(Kind::Progress(super::super::progress::Dialog::new(
        super::super::progress::ProgressSeed {
            verb: String::from("pin"),
            roots: vec![ProcessName::new("api")],
            concluded,
        },
        &crate::cli::glyphs::Glyphs::ASCII,
    )));

    // Enter no-ops — the dialog is not a chooser — and the modal
    // stays.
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
    assert!(
        state.modal.as_ref().is_some_and(|kind| kind.is_progress()),
        "Enter never closed the dialog"
    );
    // The verb keys are swallowed: `r` inside the dialog is
    // swallowed, never a restart.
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
        state.modal.as_ref().is_some_and(|kind| kind.is_progress()),
        "the dialog stays up — the key was swallowed"
    );
    // Esc closes it — the whole gesture, aborting nothing.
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
    assert!(state.modal.is_none(), "Esc closed the dialog");
}

/// THE TAB DIGITS: `1` goes home (the dashboard), `2` opens the
/// aimed monitor — and the INCOMING side derives its deadlines
/// fresh (the monitor driver's beat arms from an alive summary
/// the moment it is aimed at). Pressing the tab already up
/// changes nothing.
#[test]
fn the_digits_switch_screens_and_activation_derives_fresh() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    let mut alive = summary("api", State::Alive);
    alive.uptime_ms = Some(30_000);
    monitor.summaries = vec![alive.clone(), summary("web", State::Idle)];

    // The monitor is up: pressing `2` is a no-op.
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('2')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee
        ),
        Flow::Continue
    ));
    assert_eq!(state.active, Tab::Monitor);

    // `1` goes home; the dashboard derives its beat from the
    // alive summary.
    handle_key(
        key(KeyCode::Char('1')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(state.active, Tab::Dashboard);
    assert!(
        dashboard_driver.beat_at.is_some(),
        "the incoming side derives its beat fresh"
    );

    // `2` comes back; the monitor's beat derives fresh too.
    handle_key(
        key(KeyCode::Char('2')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(state.active, Tab::Monitor);
    assert!(monitor_driver.beat_at.is_some());
}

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

/// The GLOBAL keys keep working on the dashboard: the digits'
/// siblings — `L` opens the diary over either screen, `R`/`a`/`d`
/// stay control verbs.
#[test]
fn the_global_keys_keep_working_on_the_dashboard() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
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
    assert!(
        matches!(
            handle_key(
                key(KeyCode::Char('R')),
                &mut state,
                &mut monitor,
                &mut monitor_driver,
                &mut dashboard_driver,
                &tee
            ),
            Flow::Control(_)
        ),
        "the batch rite is global"
    );
    state.control = Box::pin(std::future::pending());
    assert!(
        matches!(
            handle_key(
                key(KeyCode::Char('a')),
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

/// THE WHEEL ON THE DASHBOARD follows the cursor: the half under
/// it scrolls, the other holds — and the sign flips (the halves
/// are top-anchored: wheel-up steps the offset DOWN, toward the
/// first rows). A MouseDown on a strip label selects the tab.
#[test]
fn the_wheel_routes_to_the_half_under_the_cursor_and_the_strip_clicks() {
    use crossterm::event::MouseButton;

    let (mut monitor, mut state, _tee, mut monitor_driver, mut dashboard_driver) = world();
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
    );
    assert_eq!(
        state.active,
        Tab::Dashboard,
        "a click off the labels routes nowhere"
    );
}

mod menu;
