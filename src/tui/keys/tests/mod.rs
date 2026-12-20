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
use crate::tui::modal::ConfirmAction;
use crate::tui::modal::Kind;
use crate::tui::monitor::Monitor;
use crate::tui::note::Note;
use crate::tui::session::Session;
use crate::wire::ProcessSummary;

use crate::tui::mouse::handle_mouse;

use super::Flow;
use super::handle_key;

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
            scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        },
        pid: None,
        uptime_ms: None,
        restarts: 0,
        last_death: None,
        pinned: false,
        active_preset: None,
        default_pin_preset: crate::entity::PresetName::new("default"),
        default_dep_preset: crate::entity::PresetName::new("default"),
        presets: vec![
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
        ],
        depends_on: Vec::new(),
        cyclic: Vec::new(),
        deferred: false,
        cwd: None,
    }
}

/// A raised-looking monitor (no daemon behind it), the session
/// that would ride the loop — landed on the MONITOR (the aimed
/// landing; the verbs answer) — and the two screen drivers, the
/// dispatch's stand-ins.
fn world() -> (Monitor, Session, MonitorDriver, DashboardDriver) {
    let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
    let monitor = Monitor::fixture(summaries, Some(ProcessName::new("api")));
    let seat: SeatToken = Arc::new(parking_lot::Mutex::new(None));
    let mut state = Session::new(seat, Tab::Monitor);
    state.active = Tab::Monitor;
    let monitor_driver = MonitorDriver::new(tee_redraw(), &monitor.summaries, 0);
    let dashboard_driver = DashboardDriver::new(
        Box::pin(tokio_stream::pending()),
        &monitor.summaries,
        0,
        Vec::new(),
    );
    (monitor, state, monitor_driver, dashboard_driver)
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

/// The test's seat: the row the glass rides (the band is the raise's
/// own arithmetic — the key-path tests pin the row alone; the raise
/// pins assert the band against the driver's area).
fn seat(row: u16) -> crate::tui::modal::Anchor {
    crate::tui::modal::Anchor {
        row,
        band: ratatui::layout::Rect::default(),
    }
}

/// THE CONFIRM'S FIRING GESTURE, as the operator makes it: the walk
/// up off the born-on-cancel cursor plus the Enter. Returns the flow
/// the dispatch built (the glass closes behind every choice).
fn fire_confirm(
    state: &mut Session,
    monitor: &mut Monitor,
    monitor_driver: &mut MonitorDriver,
    dashboard_driver: &mut DashboardDriver,
) -> Flow {
    handle_key(
        key(KeyCode::Up),
        state,
        monitor,
        monitor_driver,
        dashboard_driver,
    );
    handle_key(
        key(KeyCode::Enter),
        state,
        monitor,
        monitor_driver,
        dashboard_driver,
    )
}

/// `q` quits the open world; under a modal it is swallowed — a
/// stray quit from inside a list being browsed is how windows
/// lose work.
#[test]
fn q_quits_the_open_world_and_waits_behind_a_modal() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();

    assert!(matches!(
        handle_key(
            key(KeyCode::Char('q')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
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
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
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
        ),
        Flow::Quit
    ));
}

/// The acknowledge law: any keypress clears the last refusal and
/// disarms the carousel's ADVANCE GATE — acknowledgement, not a
/// timer.
#[test]
fn a_fresh_keypress_acknowledges_the_refusal() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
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
    );
    assert!(state.note.is_none(), "the note is a flag, not a timer");
    assert!(state.advance_at.is_none(), "the advance gate disarms");
}

/// The toggles: each modal closes on its own key's second press,
/// and the OTHER toggle keys are swallowed while a modal is up —
/// a modal owns the keyboard. Esc closes any.
#[test]
fn the_toggles_close_only_their_own_modal() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    let picker = || {
        Kind::presets(
            &[
                crate::wire::PresetSummary {
                    name: crate::entity::PresetName::new("chant"),
                    depends_on: Vec::new(),
                    deferred: false,
                },
                crate::wire::PresetSummary {
                    name: crate::entity::PresetName::new("bridge"),
                    depends_on: Vec::new(),
                    deferred: false,
                },
            ],
            None,
            &ProcessName::new("api"),
            None,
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
        ),
        Flow::Continue
    ));
    assert!(state.modal.is_none());
}

/// Every verb key is swallowed inside a modal — `p` inside a
/// modal is swallowed, never a pin.
#[test]
fn a_verb_key_inside_a_modal_is_swallowed() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());

    assert!(matches!(
        handle_key(
            key(KeyCode::Char('p')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));
    assert!(state.modal.is_some(), "the modal stays up");
}

/// The arrows walk the LIVE dropdown (the cursor anchored by
/// name) and are swallowed when no modal holds them.
#[test]
fn the_arrows_walk_the_dropdown_and_fall_through_without_one() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());

    assert!(matches!(
        handle_key(
            key(KeyCode::Down),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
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
        ),
        Flow::Continue
    ));
    assert!(state.modal.is_none(), "no modal, no chooser to walk");
}

/// The diary opens under `D` — and closes on the same key's second
/// the glass owns the keys — the law every toggleable kind rides.
/// THE RETIREMENT: `D` is mapped NOWHERE — the log page is the
/// ring's face and the capital is free (the bare windows' arms
/// carry their own pins).
#[test]
fn d_is_mapped_nowhere() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();

    assert!(matches!(
        handle_key(
            key(KeyCode::Char('D')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));
    assert!(state.modal.is_none(), "D opens nothing");
    assert_eq!(
        state.active,
        Tab::Monitor,
        "the strip never cycled on the retired key"
    );
}

/// The config acknowledge (`a`) and refusal (`d`) are GLOBAL
/// control verbs — and each DISPATCHES ON ITS OWN PRESS (the
/// deliberate press IS the confirm; the note names the keys): the
/// wire call rides the flow directly — no glass, no walk-up-Enter
/// dance. The future is never polled here — the assertion is the
/// Flow, not the reply.
#[test]
fn a_and_d_dispatch_the_config_verbs_directly() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();

    for code in [KeyCode::Char('a'), KeyCode::Char('d')] {
        let flow = handle_key(
            key(code),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        );
        assert!(
            matches!(flow, Flow::Control(_)),
            "{code:?} dispatches its config verb on the press"
        );
        assert!(state.modal.is_none(), "no glass rises");
    }
}

/// The manual stroke (`c`) is a GLOBAL control verb — it dispatches
/// ON ITS OWN PRESS: the rescan call rides the flow directly, no
/// glass, the same shape as `a`/`d`. Under the gate it is swallowed
/// (the gate test owns that law). The future is never polled here —
/// the assertion is the Flow, not the reply.
#[test]
fn c_dispatches_the_rescan_on_the_press() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();

    let flow = handle_key(
        key(KeyCode::Char('c')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        matches!(flow, Flow::Control(_)),
        "the rescan dispatches on the press"
    );
    assert!(state.modal.is_none(), "no glass rises");
    // ctrl-c keeps its reflex — the stroke never shades the exit.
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
        ),
        Flow::Quit
    ));
}

/// THE CONFIG GATE: with the pending note up, EVERY keybind
/// except `a`/`d` is swallowed — no verb, no modal, no freeze, no
/// quit (`q` is a keybind; ctrl-c alone keeps the reflex) — and
/// the note cannot be dismissed by any of them. `a`/`d` DISPATCH ON
/// THE PRESS under the gate (the deliberate press IS the confirm —
/// the gate-shaped future folds the refusal for the settle arm's
/// re-check). The gate lifts only in the settle arms (not the keys'
/// business).
#[test]
fn the_config_gate_swallows_every_keybind_but_a_and_d() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.config_gate = true;
    state.note = Some(Note::new(
        "config change pending (abc) — a apply · d discard".to_string(),
        tokio::time::Instant::now(),
    ));

    // The verbs: swallowed — the manual stroke with them (the gate
    // law absolute: the note names `a`/`d` and never `c`), the
    // category dialog's key with them (`g` waits like every verb),
    // the diary's `D` with them (the toggle waits), and the tab
    // cycle's `H`/`L` with them (the strip waits too).
    for code in [
        KeyCode::Char('p'),
        KeyCode::Char('r'),
        KeyCode::Char('D'),
        KeyCode::Char('H'),
        KeyCode::Char('L'),
        KeyCode::Char('q'),
        KeyCode::Char('s'),
        KeyCode::Char('c'),
        KeyCode::Char('g'),
    ] {
        assert!(
            matches!(
                handle_key(
                    key(code),
                    &mut state,
                    &mut monitor,
                    &mut monitor_driver,
                    &mut dashboard_driver,
                ),
                Flow::Continue
            ),
            "{code:?} swallowed under the gate"
        );
    }
    assert!(state.modal.is_none(), "no modal rises under the gate");
    // The note SURVIVED every swallow (it cannot be dismissed any
    // other way).
    assert!(
        state.note.is_some(),
        "the pending note stays up until a or d"
    );

    // `a`: the wire goes out DIRECTLY under the gate (the
    // gate-shaped future — never polled here), no glass — and the
    // gate's other keys stay swallowed (`s` again: nothing).
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('a')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Control(_)
    ));
    assert!(state.modal.is_none(), "no confirm rises over the gate");
    assert!(
        matches!(
            handle_key(
                key(KeyCode::Char('s')),
                &mut state,
                &mut monitor,
                &mut monitor_driver,
                &mut dashboard_driver,
            ),
            Flow::Continue
        ),
        "the gate keeps swallowing after the dispatch"
    );
    assert!(state.note.is_some(), "the swallow never cleared the note");
    assert!(state.config_gate, "the gate lifts in the settle arm only");

    // `d`: its own dispatch on the press, the same gate-shaped wire.
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('d')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Control(_)
    ));
    assert!(state.modal.is_none(), "no glass, no esc dance");
    assert!(state.config_gate, "the bare gate stands beneath");
    assert!(state.note.is_some(), "the note outlives the dispatch");
}

/// Ctrl-c keeps the reflex under the gate — the panicking-operator
/// law holds in every state.
#[test]
fn ctrl_c_quits_even_under_the_config_gate() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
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
        ),
        Flow::Quit
    ));
}

/// The config verbs stay verbs with a modal up? No — a modal owns
/// the keyboard: `a` inside a modal is swallowed, never an apply.
#[test]
fn a_is_swallowed_while_a_modal_is_up() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Some(Kind::hints(state.active));

    assert!(matches!(
        handle_key(
            key(KeyCode::Char('a')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));
    assert!(
        state.modal.as_ref().is_some_and(|kind| kind.is_hints()),
        "the catalog stays up — the key was swallowed"
    );
}

/// The progress dialog: cursorless and seatless — Enter no-ops on
/// it (it is not a chooser), the verb keys are swallowed while it
/// is up (a modal owns the keyboard), and Esc alone closes it.
#[test]
fn the_progress_dialog_owns_the_keyboard_until_esc() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.modal = Some(Kind::Progress(super::super::progress::Dialog::new(
        super::super::progress::ProgressSeed {
            verb: String::from("pin"),
            roots: vec![ProcessName::new("api")],
            concluded: tokio::sync::watch::channel(None).1,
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
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    let mut alive = summary("api", State::Alive);
    alive.uptime_ms = Some(30_000);
    monitor.summaries = vec![alive.clone(), summary("web", State::Idle)];

    // The monitor is up: pressing `2` is a no-op — no flight armed.
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('2')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));
    assert_eq!(state.active, Tab::Monitor);
    assert!(state.pager.is_none(), "the standing tab arms nothing");

    // `1` goes home — THE ARM: the session's truth is the
    // destination, the flight carries the transit (the monitor
    // leaving, the dashboard arriving), the tick deadline stands.
    // The beat does NOT derive yet: the activation rides the
    // ARRIVAL (the flight's completion), not the arm.
    handle_key(
        key(KeyCode::Char('1')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(state.active, Tab::Dashboard);
    let flight = state.pager.expect("the arm raises the flight");
    assert_eq!(flight.from(), Tab::Monitor, "the monitor departs");
    assert_eq!(flight.to(), Tab::Dashboard, "the dashboard arrives");
    assert!(state.pager_at.is_some(), "the tick stands");

    // THE ARRIVAL: the flight's completion — the pager retires and
    // the dashboard derives its beat from the alive summary.
    super::arrive(
        &mut state,
        &monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(state.pager.is_none(), "the arrival retires the flight");
    assert!(state.pager_at.is_none(), "the tick stands down");
    assert!(
        dashboard_driver.beat_at.is_some(),
        "the incoming side derives its beat fresh"
    );

    // `2` comes back mid-nothing: a fresh arm, then the arrival —
    // the monitor's beat derives fresh too.
    handle_key(
        key(KeyCode::Char('2')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(state.active, Tab::Monitor);
    assert!(state.pager.is_some(), "the return trip arms its own flight");
    super::arrive(
        &mut state,
        &monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(monitor_driver.beat_at.is_some());
}

/// THE FLIP'S DIRECT WRITE (the user's word): `0` moves the session
/// live AND lands the leaf in the setting file — no glass, the
/// corner's click riding this arm. The file materializes whole (the
/// winners' document on a bare world), each flip restating it.
#[test]
fn the_zero_flip_persists_the_leaf() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    let dir = std::env::temp_dir().join(format!("necroproc-keys-flip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the scratch dir");
    let path = dir.join("necroproc-setting.toml");
    state.setting = crate::tui::setting::SettingPage::new(path.clone(), None);

    // The bare world boots dark: the flip lands light — the session
    // live, the file born whole.
    assert_eq!(state.theme_mode, crate::tui::theme::ModeState::Dark);
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('0')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));
    assert_eq!(
        state.theme_mode,
        crate::tui::theme::ModeState::Light,
        "the flip moved live"
    );
    let text = std::fs::read_to_string(&path).expect("the flip wrote the file");
    assert!(
        text.contains("default = \"light\""),
        "the flip's leaf landed: {text:?}"
    );

    // The flip back: the file restated, the leaf following.
    handle_key(
        key(KeyCode::Char('0')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(state.theme_mode, crate::tui::theme::ModeState::Dark);
    let text = std::fs::read_to_string(&path).expect("the restated file");
    assert!(
        text.contains("default = \"dark\""),
        "the flip's leaf followed: {text:?}"
    );
}

/// THE RADIO ARM'S STAMP: the space on a mode radio lands the live
/// move AND stamps the draft's leaf — the save, when it comes,
/// carries the choice into the file.
#[test]
fn the_radio_arm_stamps_the_leaf() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    state.active = Tab::Setting;

    // The walk to the system radio (the sixth row) and the space.
    for _ in 0..6 {
        assert!(matches!(
            handle_key(
                key(KeyCode::Down),
                &mut state,
                &mut monitor,
                &mut monitor_driver,
                &mut dashboard_driver,
            ),
            Flow::Continue
        ));
    }
    assert!(matches!(
        handle_key(
            key(KeyCode::Char(' ')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));

    assert!(
        matches!(state.theme_mode, crate::tui::theme::ModeState::System(_)),
        "the radio moved the session live"
    );
    assert_eq!(
        state.setting.default_leaf(),
        Some(crate::config::DefaultMode::System),
        "the radio's leaf stamped — the save carries it"
    );
}

/// THE CATEGORY DIALOG'S KEY (`g`), MONITOR-SCOPED: on the monitor
/// the fetch rides the control flow — the reply's settle raises the
/// glass (the settle arm's law, [`super::super`] not polled here);
/// on the DASHBOARD the key is unmapped — no fetch, no glass (the
/// sidebar is the dashboard's category face, the dialog never opens
/// there).
#[test]
fn g_fetches_the_registry_on_the_monitor_and_stays_dead_on_the_dashboard() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();

    let flow = handle_key(
        key(KeyCode::Char('g')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(matches!(flow, Flow::Control(_)), "the fetch rides the flow");
    assert!(state.modal.is_none(), "no glass until the settle");

    state.active = Tab::Dashboard;
    assert!(
        matches!(
            handle_key(
                key(KeyCode::Char('g')),
                &mut state,
                &mut monitor,
                &mut monitor_driver,
                &mut dashboard_driver,
            ),
            Flow::Continue
        ),
        "the dashboard never maps g"
    );
}

/// THE DIALOG'S OWN KEYS: the glass up (the snapshot in hand), `p`
/// closes it and rides the LOUD walk aimed at the cursor's category;
/// `P` closes it and rides the settle-whole release; `esc` closes
/// inertly; ENTER IS INERT — the corner names the whole map (`p`,
/// `P`, `esc`), so the glass stays up, owning the keyboard still.
/// The arrows wrap the snapshot's length.
#[test]
fn the_dialog_p_p_dispatch_and_close_and_enter_is_inert() {
    let (mut monitor, mut state, mut monitor_driver, mut dashboard_driver) = world();
    let categories = vec![
        crate::wire::CategorySummary {
            name: crate::entity::CategoryName::new("data"),
            members: Vec::new(),
        },
        crate::wire::CategorySummary {
            name: crate::entity::CategoryName::new("web"),
            members: Vec::new(),
        },
    ];
    state.modal = Kind::categories(&categories);

    // The arrows walk the wrap: down to `web`, down again wraps to
    // `data` — the picker's own carousel law.
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        state.modal.as_ref().and_then(Kind::selected_category),
        Some(&crate::entity::CategoryName::new("web"))
    );
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert_eq!(
        state.modal.as_ref().and_then(Kind::selected_category),
        Some(&crate::entity::CategoryName::new("data")),
        "the wrap: past the last row lands on the first"
    );

    // ENTER IS INERT: the glass stays, the cursor stays.
    assert!(matches!(
        handle_key(
            key(KeyCode::Enter),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));
    assert!(
        state.modal.is_some(),
        "Enter closed nothing — the hint is the map"
    );

    // `p`: the LOUD walk, the glass closed behind it.
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    let flow = handle_key(
        key(KeyCode::Char('p')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        matches!(flow, Flow::Control(_)),
        "the category pin rides the flow"
    );
    assert!(state.modal.is_none(), "the glass closed behind the verb");

    // `P`: the release, the same close — its settle is whole (no
    // dialog ever rises for an unpin).
    state.modal = Kind::categories(&categories);
    let flow = handle_key(
        key(KeyCode::Char('P')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
    );
    assert!(
        matches!(flow, Flow::Control(_)),
        "the category release rides the flow"
    );
    assert!(state.modal.is_none(), "the glass closed behind the verb");

    // `esc` closes inertly.
    state.modal = Kind::categories(&categories);
    assert!(matches!(
        handle_key(
            key(KeyCode::Esc),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
        ),
        Flow::Continue
    ));
    assert!(state.modal.is_none(), "esc closed the dialog");
}

mod catalog;
mod choosers;
mod confirm;
mod dash;
mod filter;
mod hints;
mod hover;
mod menu;
mod operations;
mod pane;
mod search;
mod search_dropdown;
mod shutdown;
mod sidebar;
mod tabs;
mod version;
mod wheel;
