//! The goodbye page's tests: the title's exact line at widths (the
//! grammar, the spinner leading, the chunk padded to its window),
//! the narrow cascade, the paint on a test backend (the rows under
//! the title, no chrome anywhere, an empty world the title alone,
//! no hint targets), and the third tenant's wake and step — the
//! pulse every step, the walk only at the sentence's own boundary.

use std::sync::Arc;

use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::Page;
use super::SENTENCE;
use super::THROB_STEP;
use super::title_window;
use crate::cli::glyphs::Spinner;
use crate::cli::throb::CYCLE;
use crate::config::DEFAULT_SCROLLBACK_CAPACITY;
use crate::entity::Health;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::tui::SeatToken;
use crate::tui::driver::DashboardDriver;
use crate::tui::driver::Tab;
use crate::tui::monitor::Monitor;
use crate::tui::note::Note;
use crate::tui::session::Session;
use crate::tui::view::draw;
use crate::wire::ProcessSummary;

/// A deterministic face — the plain cycle, no colors: the pins read
/// exact glyphs (a rolled face would speak whichever template).
static PLAIN: Spinner = Spinner {
    glyphs: CYCLE,
    colors: &[],
    success: "y",
    failure: "n",
};

/// A page born on a deterministic face at `now`.
fn a_page(now: tokio::time::Instant) -> Page {
    Page {
        announced: None,
        note: Note::new(String::from(SENTENCE), now),
        face: &PLAIN,
        tick: 0,
        at: None,
        scroll: 0,
    }
}

fn session() -> Session {
    Session::new(Arc::new(parking_lot::Mutex::new(None)), Tab::Dashboard)
}

#[test]
fn heard_clears_the_modal_note_and_control_once() {
    let mut state = session();
    let glyphs = Monitor::fixture(vec![], None).glyphs;
    state.modal = Some(crate::tui::modal::Kind::hints(Tab::Dashboard));
    state.note = Some(Note::new("busy".into(), tokio::time::Instant::now()));
    state.advance_at = Some(tokio::time::Instant::now());
    let guard = Arc::new(());
    let held = guard.clone();
    state.control = Box::pin(async move {
        let _held = held;
        std::future::pending().await
    });
    state.control_quiet = true;
    assert!(super::heard(&mut state, glyphs, 1));
    assert_eq!(Arc::strong_count(&guard), 1);
    assert!(!state.control_quiet && state.modal.is_none());
    assert!(state.note.is_none() && state.advance_at.is_none());
    assert!(state.carousel_wake().is_none());
    state.rearm_page();
    assert!(!super::heard(&mut state, glyphs, 7));
    assert!(state.carousel_wake().is_some());
    assert_eq!(
        super::stream_ended(&state).as_deref(),
        Some("1 pin released — daemon shut down\n")
    );
}

#[test]
fn only_a_heard_page_closes_at_stream_end() {
    for (count, line) in [
        (0, "daemon shut down\n"),
        (2, "2 pins released — daemon shut down\n"),
    ] {
        let mut state = session();
        assert!(super::stream_ended(&state).is_none());
        super::heard(&mut state, Monitor::fixture(vec![], None).glyphs, count);
        assert_eq!(super::stream_ended(&state).as_deref(), Some(line));
    }
}

#[test]
fn a_failed_stream_lifts_the_heard_page() {
    let mut state = session();
    super::heard(&mut state, Monitor::fixture(vec![], None).glyphs, 0);
    state.rearm_page();
    super::stream_failed(&mut state, Some("lost connection".into()));
    assert!(state.shutdown.is_none());
    assert_eq!(
        state.note.unwrap().visible(80).trim_end(),
        "lost connection"
    );
}

#[test]
fn local_shutdown_and_restart_wait_for_the_reply() {
    let monitor = Monitor::fixture(vec![], None);
    for restarting in [false, true] {
        let mut state = session();
        state.restarting = restarting;
        if restarting {
            assert!(!super::heard(&mut state, monitor.glyphs, 1));
            assert!(state.shutdown.is_none(), "bare restart");
        }
        super::rise(monitor.shutdown_daemon(), &mut state, monitor.glyphs);
        assert!(!super::heard(&mut state, monitor.glyphs, 1));
        assert!(super::stream_ended(&state).is_none());
        super::stream_failed(&mut state, Some("failure".into()));
        assert!(state.shutdown.is_some() && state.note.is_none());
    }
}

fn summary(name: &str, state: State) -> ProcessSummary {
    ProcessSummary {
        name: ProcessName::new(name),
        state,
        health: Health::None,
        geometry: crate::wire::ScreenGeometry {
            rows: 24,
            cols: 80,
            scrollback_capacity: DEFAULT_SCROLLBACK_CAPACITY,
        },
        pid: None,
        uptime_ms: None,
        restarts: 0,
        last_death: None,
        pinned: false,
        active_preset: None,
        default_pin_preset: PresetName::new("default"),
        default_dep_preset: PresetName::new("default"),
        presets: Vec::new(),
        depends_on: Vec::new(),
        cyclic: Vec::new(),
        deferred: false,
        cwd: None,
    }
}

/// THE TITLE'S GRAMMAR AT WIDTH: `─══ ` dim, the spinner leading,
/// the sentence's head chunk padded to its window, the trailing
/// air, the floor's two bars and the cap — the row exactly full at
/// every width, and the padding constant (the fill never wobbles as
/// the walk advances).
#[test]
fn the_title_speaks_the_grammar_and_pads_the_chunk() {
    let now = tokio::time::Instant::now();
    let mut page = a_page(now);
    page.rearm(title_window(80), now);
    let line = page.title(80);
    assert_eq!(line.width(), 80, "the row exactly full");
    let flat: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(flat.starts_with("─══ "), "the dim lead: {flat:?}");
    assert_eq!(
        flat.chars().nth(4),
        PLAIN.glyphs[0].chars().next(),
        "the spinner leads the sentence"
    );
    // THE CHUNK: the sentence's head, padded to the whole window —
    // the bars behind it constant (window 70 at width 80).
    let expect: String = SENTENCE.chars().take(70).collect();
    let mid: String = flat.chars().skip(6).take(70).collect();
    assert!(
        mid == format!("{expect:<70}"),
        "the chunk padded to its window: {mid:?}"
    );
    assert!(flat.ends_with(" ══─"), "the floor's pair and the cap");
}

/// THE NARROW CASCADE: a row too narrow for the sentence parks the
/// walk — the title the spinner alone between the chrome, the row
/// at width 10 exactly full; below it the line stays whole and the
/// renderer clips (honest at any width). The wake there is the
/// pulse's alone — the sentence owes nothing at a zero window.
#[test]
fn the_narrow_cascade_parks_the_walk_and_keeps_the_pulse() {
    let now = tokio::time::Instant::now();
    let mut page = a_page(now);
    let line = page.title(10);
    assert_eq!(line.width(), 10, "the floor row exactly full");
    let flat: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(
        flat,
        format!("─══ {}  ══─", PLAIN.glyphs[0]),
        "the spinner alone between the chrome: {flat:?}"
    );
    assert_eq!(page.title(9).width(), 10, "below the floor: the clip");

    // THE WAKE: pulse only at a zero window; the pulse's alone when
    // the breath stands (it outlasts the step).
    page.rearm(0, now);
    assert_eq!(page.at, Some(now + THROB_STEP), "pulse only");
    page.rearm(title_window(80), now);
    assert_eq!(page.at, Some(now + THROB_STEP), "the breath outlasts it");
}

/// THE STEP: the pulse advances every fired wake (the spinner's
/// frames), the sentence only when ITS OWN boundary is due — the
/// breath holds the seat through the early pulses, the walk starts
/// at the breath's end, and a firing that owes the page nothing
/// (an unrelated tenant's deadline) leaves both standing.
#[test]
fn the_step_pulses_always_and_walks_only_at_the_boundary() {
    let now = tokio::time::Instant::now();
    let mut page = a_page(now);
    let window = title_window(80);
    page.rearm(window, now);
    let seat = page.note.visible(window);

    // THE UNRELATED FIRING: a wake that is not the page's — the
    // stored deadline stands in the future — moves nothing.
    page.step(window, now);
    assert_eq!(page.tick, 0, "not the page's wake: no pulse");
    assert_eq!(page.note.visible(window), seat, "nor a step of the walk");

    // THE PULSE: the page's own wake fires — one frame per pulse,
    // the seat held (the sentence's breath stands for seconds).
    let pulse = page.at.expect("the pulse never disarms");
    page.step(window, pulse);
    assert_eq!(page.tick, 1, "one pulse, one frame");
    assert_eq!(page.note.visible(window), seat, "the breath holds");

    // THE BREATH'S END: the walk begins — the first advance opens
    // it (the seat still reads the head), the next step moves it.
    let breath_end = pulse + THROB_STEP * 24;
    page.step(window, breath_end);
    assert_eq!(page.note.visible(window), seat, "the walk opens");
    page.step(window, breath_end + THROB_STEP);
    assert_ne!(
        page.note.visible(window),
        seat,
        "the sentence walks once the breath is spent"
    );
}

/// THE RESIZE CASCADE: a static title (a window too narrow for any
/// walk) turned into a walker by a wider window — the re-derivation
/// arms the sentence's boundary beside the pulse, and the walk
/// resumes from its seat.
#[test]
fn a_resize_turns_a_parked_title_into_a_walker() {
    let now = tokio::time::Instant::now();
    let mut page = a_page(now);
    // PARKED: the zero window walks nothing through many pulses.
    for i in 1..=10 {
        page.step(0, now + THROB_STEP * i);
    }
    assert_eq!(page.note.visible(0), "", "no walk at a zero window");
    // THE WIDER WINDOW: the re-arm arms the sentence beside the
    // pulse — the seat reads the head at the fresh window, and the
    // walk resumes at the breath's end.
    let window = title_window(80);
    page.rearm(window, now + THROB_STEP * 10);
    let head: String = SENTENCE.chars().take(window).collect();
    assert_eq!(
        page.note.visible(window),
        head,
        "the seat reads the sentence's head at the fresh window"
    );
    let breath = now + std::time::Duration::from_secs(3);
    page.step(window, breath);
    page.step(window, breath + THROB_STEP);
    assert_ne!(
        page.note.visible(window),
        head,
        "the parked title walks at the wider window"
    );
}

/// THE PAINT: through the real `draw`, the frame is the page alone —
/// row one the title, the tree's body below it draining, no strip,
/// no horde line, no footer, no hint targets; an empty world the
/// title alone.
#[test]
fn the_paint_is_the_page_alone() {
    let mut monitor = Monitor::fixture(vec![summary("api", State::Alive)], None);
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(Arc::new(parking_lot::Mutex::new(None)), Tab::Monitor);
    let now = tokio::time::Instant::now();
    session.shutdown = Some(a_page(now));
    session.rearm_page();

    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");

    let buffer = terminal.backend().buffer();
    let text = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    // ROW ONE: the title's grammar.
    assert_eq!(text(0, 0), "─", "the lead cap");
    assert_eq!(text(1, 0), "═", "the lead pair");
    assert_eq!(text(4, 0), PLAIN.glyphs[0], "the spinner leads");
    // THE BODY: the tree's row below the title — the world draining
    // (a cell glyph and the name's letters ride the body's rows).
    let body_has_row = (1..12).any(|y| (0..40).any(|x| !text(x, y).trim().is_empty()));
    assert!(body_has_row, "the tree's body rides under the title");
    // NO CHROME anywhere: no strip logo, no horde line, no footer
    // legs — the last row the bare wash.
    let bg = |x: u16, y: u16| buffer[(x, y)].bg;
    assert_eq!(bg(0, 11), crate::tui::theme::page(), "no footer row");
    assert!(session.hint_hits.is_empty(), "the page answers no hints");

    // THE EMPTY WORLD: the title alone — no body row anywhere.
    let mut monitor = Monitor::fixture(vec![], None);
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(Arc::new(parking_lot::Mutex::new(None)), Tab::Monitor);
    session.shutdown = Some(a_page(now));
    session.rearm_page();
    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");
    let buffer = terminal.backend().buffer();
    let text = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    assert_eq!(text(4, 0), PLAIN.glyphs[0], "the title alone");
    let body: String = (1..12)
        .flat_map(|y| (0..40).map(move |x| text(x, y)))
        .collect();
    assert_eq!(body.trim(), "── processes ──");
}

/// THE LIFT: the page drops with a failed settle — the stored wake
/// dies with it (nothing owes the loop a tick), the footer's own
/// voice free to speak again.
#[test]
fn the_lift_drops_the_wake_with_the_page() {
    let seat: SeatToken = Arc::new(parking_lot::Mutex::new(None));
    let mut session = Session::new(seat, Tab::Dashboard);
    let now = tokio::time::Instant::now();
    session.shutdown = Some(a_page(now));
    session.rearm_page();
    assert!(
        session.carousel_wake().is_some(),
        "the page's wake arms the loop"
    );
    session.shutdown = None;
    assert_eq!(
        session.carousel_wake(),
        None,
        "the lift drops the wake whole"
    );
}
