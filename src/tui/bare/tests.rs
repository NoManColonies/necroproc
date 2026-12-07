//! The bare window's tests, without a terminal: the footer's exact
//! line, the budget's yield, the targets sitting on the cells the
//! footer paints, the rule-free body render, and the widget's own
//! key table (each mapped key's flow, every foreign key swallowed,
//! the modal's shared remap riding whole).

use std::sync::Arc;

use crossterm::event::KeyCode;
use crossterm::event::KeyEvent;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyEventState;
use crossterm::event::KeyModifiers;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::Line;

use crate::entity::ProcessName;
use crate::entity::State;
use crate::tui::SeatToken;
use crate::tui::driver::DashboardDriver;
use crate::tui::driver::MonitorDriver;
use crate::tui::driver::Tab;
use crate::tui::hint::HintSurface;
use crate::tui::modal::ConfirmAction;
use crate::tui::modal::Kind;
use crate::tui::monitor::Monitor;
use crate::tui::session::Session;
use crate::util::logging::RingTee;
use crate::wire::ProcessSummary;

use super::*;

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

/// The bare dispatch's world: a raised-looking monitor (no daemon,
/// no chosen — the tree names every member itself), the session
/// landed on the dashboard (the bare window's one view), and the two
/// drivers (the dashboard's polled, the monitor's only riding the
/// shared signatures).
fn world() -> (Monitor, Session, RingTee, MonitorDriver, DashboardDriver) {
    let summaries = vec![summary("api", State::Alive), summary("web", State::Idle)];
    let monitor = Monitor::fixture(summaries, None);
    let seat: SeatToken = Arc::new(parking_lot::Mutex::new(None));
    let state = Session::new(seat, Tab::Dashboard);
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
/// quiet arm.
fn tee_redraw() -> tokio::sync::watch::Receiver<u64> {
    let (_tx, rx) = tokio::sync::watch::channel(0u64);
    rx
}

/// THE EXACT LINE: THE RULES' OWN GRAMMAR — `─══ ` behind the legs,
/// the air, the `═` bars eating the row's surplus to the far cap,
/// all the chrome dim; the legs the hint template's (key white,
/// action dim, separators dim), the slash speaking the arrow group
/// as 22's law has it.
#[test]
fn the_bare_footer_speaks_the_wrapped_line() {
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(HintSurface::BareFooter, None, false, &mut hits);
    let line = bare_footer(
        &BARE_LEGS,
        Rect {
            x: 0,
            y: 9,
            width: 60,
            height: 1,
        },
        None,
        &mut sink,
    );
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(
        text,
        format!("─══ q quit · ↑/↓ scroll {}─", "═".repeat(35)),
        "the bars run the row's surplus to the far cap"
    );
    assert_eq!(
        line.spans.len(),
        11,
        "cap, pair, air, two legs, air, fill, cap"
    );
    // THE CHROME: dim — the separator's own recess, cap to cap.
    for span in [
        line.spans[0].clone(),
        line.spans[1].clone(),
        line.spans[2].clone(),
        line.spans[8].clone(),
        line.spans[9].clone(),
        line.spans[10].clone(),
    ] {
        assert!(
            span.style.fg.is_none() && span.style.add_modifier.contains(Modifier::DIM),
            "the chrome recedes dim: {span:?}"
        );
    }
    // THE LEGS: key white, action dim.
    assert_eq!(line.spans[3].content, "q");
    assert_eq!(line.spans[3].style.fg, Some(crate::tui::theme::KEY));
    assert_eq!(line.spans[4].content, " quit");
    assert!(line.spans[4].style.add_modifier.contains(Modifier::DIM));
    assert_eq!(line.spans[5].content, " · ");
    assert_eq!(line.spans[6].content, "↑/↓");
    assert_eq!(line.spans[6].style.fg, Some(crate::tui::theme::KEY));
    assert_eq!(line.spans[7].content, " scroll");
    assert!(line.spans[7].style.add_modifier.contains(Modifier::DIM));
}

/// THE BUDGET: the legs yield whole from the tail while the wrapper
/// holds the row — the group leg goes first, the quit leg at the
/// very end; a yielded leg records nothing (an invisible hint is no
/// target). The fill follows the legs: whatever the yield frees, the
/// bars eat, the cap hugging the last cell either way.
#[test]
fn the_budget_yields_legs_and_the_wrapper_holds() {
    // At 20 the pair cannot fit (27 cells); the group yields, the
    // quit leg and the wrapper hold — the freed cells to the bars.
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(HintSurface::BareFooter, None, false, &mut hits);
    let line = bare_footer(
        &BARE_LEGS,
        Rect {
            x: 0,
            y: 0,
            width: 20,
            height: 1,
        },
        None,
        &mut sink,
    );
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(text, format!("─══ q quit {}─", "═".repeat(8)));
    assert_eq!(hits.len(), 1, "only the kept leg is a target");
    assert_eq!(hits[0].1.key, KeyCode::Char('q'));

    // At 13 the quit leg yields too — the wrapper alone holds the row.
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(HintSurface::BareFooter, None, false, &mut hits);
    let line = bare_footer(
        &BARE_LEGS,
        Rect {
            x: 0,
            y: 0,
            width: 13,
            height: 1,
        },
        None,
        &mut sink,
    );
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(
        text,
        format!("─══  {}─", "═".repeat(7)),
        "the wrapper alone, holding the whole row"
    );
    assert!(hits.is_empty(), "nothing visible, nothing clickable");
}

/// THE TARGETS SIT ON THE CELLS THE FOOTER PAINTS: the recorded rects
/// read back through the same buffer the draw painted — the whole-leg
/// target opens on `q`'s own letter, the group splits around the
/// slash (the `/` carrying no target), the wrapper's four leading
/// cells are chrome. An origin off by a cell is a click on nothing.
#[test]
fn the_bare_targets_sit_on_the_cells_the_footer_paints() {
    let mut monitor = Monitor::fixture(vec![summary("api", State::Idle)], None);
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &monitor.summaries);
    let seat: SeatToken = Arc::new(parking_lot::Mutex::new(None));
    let mut state = Session::new(seat, Tab::Dashboard);
    let backend = TestBackend::new(60, 10);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw_bare(&mut terminal, &mut monitor, &mut dashboard, &mut state).expect("the draw");

    // The footer is the frame's last row; the legs sit four cells in.
    let hits: Vec<(u16, u16, String)> = state
        .hint_hits
        .iter()
        .filter(|(_, hit)| hit.surface == HintSurface::BareFooter)
        .map(|(rect, hit)| {
            (
                rect.x,
                rect.width,
                match hit.key {
                    KeyCode::Up => "up".to_owned(),
                    KeyCode::Down => "down".to_owned(),
                    other => format!("{other:?}"),
                },
            )
        })
        .collect();
    assert_eq!(
        hits,
        vec![
            (4, 6, format!("{:?}", KeyCode::Char('q'))),
            (13, 1, "up".to_owned()),
            (15, 1, "down".to_owned()),
        ],
        "the whole quit leg, the group split around the slash"
    );
    // THE CELLS SPEAK: the chrome's four leading cells — the rules'
    // own `─══ ` offset — the quit leg whole under its target, the
    // glyphs under the group's, the slash between them inert.
    let buffer = terminal.backend().buffer();
    let cell = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    let cap: String = (0..4).map(|offset| cell(offset, 9)).collect();
    assert_eq!(cap, "─══ ", "the chrome the legs hide behind");
    let quit: String = (0..6).map(|offset| cell(4 + offset, 9)).collect();
    assert_eq!(quit, "q quit", "the whole leg under its target");
    assert_eq!(cell(13, 9), "↑", "the up glyph under its target");
    assert_eq!(cell(14, 9), "/", "the slash joins the glyphs — no target");
    assert_eq!(cell(15, 9), "↓", "the down glyph under its target");
    let label: String = (0..7).map(|offset| cell(16 + offset, 9)).collect();
    assert_eq!(label, " scroll", "the label's cells are nobody's target");
    // THE FILL: the air, then the `═` bars eating the surplus to the
    // far cap — the rules' own grammar, the row held whole.
    assert_eq!(cell(23, 9), " ", "the air between the legs and the fill");
    assert_eq!(cell(24, 9), "═", "the fill begins where the legs end");
    assert_eq!(cell(58, 9), "═", "the floor's bars before the cap");
    assert_eq!(cell(59, 9), "─", "the far cap hugs the row's last cell");
}

/// THE BODY RENDER IS RULE-FREE OVER A FULL RECT: the split render
/// draws the centered block alone — no title rule, no needle, no
/// focus face — the centering law over whatever area it gets, and
/// the clamp settling at the render.
#[test]
fn the_body_render_is_rule_free_over_a_full_rect() {
    let rows = vec![Line::from("alpha"), Line::from("beta"), Line::from("gamma")];
    let mut scroll = 500usize; // a stale offset the clamp must settle
    let backend = TestBackend::new(40, 10);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            super::dashboard::render_tree_body(frame, frame.area(), &rows, &mut scroll);
        })
        .expect("the draw");
    assert_eq!(scroll, 0, "the clamp settles against the real content");

    // NO RULE ANYWHERE: not one `─` on the glass — the body render
    // spends nothing on chrome.
    let buffer = terminal.backend().buffer();
    for y in 0..10u16 {
        for x in 0..40u16 {
            assert_ne!(buffer[(x, y)].symbol(), "─", "no rule at {x},{y}");
        }
    }
    // THE CENTERING: three rows into ten — half the slack, floored,
    // opens the view; the block floats mid-glass, its pad measured
    // against the widest row (5 cells → pad 17).
    let cell = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    let row_text = |y: u16| (0..40u16).map(|x| cell(x, y)).collect::<String>();
    assert!(row_text(0).trim().is_empty(), "the air above the block");
    assert!(row_text(2).trim().is_empty(), "the air's last row");
    assert_eq!(
        row_text(3).trim(),
        "alpha",
        "the block's first row, centered"
    );
    assert_eq!(row_text(5).trim(), "gamma", "the block's last row");
    assert!(row_text(6).trim().is_empty(), "the air below the block");
}

/// THE WIDGET'S OWN TABLE: `q` and ctrl-c quit, the arrows scroll
/// the tree (saturating), `L` raises the diary, `R`/`a`/`d` raise
/// their confirms — and every foreign key is swallowed whole (no
/// pages, no `s`, no monitor keys; nothing rises, nothing moves).
#[test]
fn the_bare_key_table_answers_its_own_and_swallows_the_rest() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    // THE EXITS.
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('q')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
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
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        ),
        Flow::Quit
    ));

    // THE SCROLL: one row per press, saturating at the top.
    dashboard_driver.tree_scroll = 3;
    assert!(matches!(
        handle_key(
            key(KeyCode::Up),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        ),
        Flow::Continue
    ));
    assert_eq!(dashboard_driver.tree_scroll, 2);
    assert!(matches!(
        handle_key(
            key(KeyCode::Down),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        ),
        Flow::Continue
    ));
    assert_eq!(dashboard_driver.tree_scroll, 3);
    dashboard_driver.tree_scroll = 0;
    handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.tree_scroll, 0, "the top saturates");

    // THE GLOBAL CHROME: the diary and the three confirms rise.
    handle_key(
        key(KeyCode::Char('L')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        state.modal.as_ref().is_some_and(Kind::is_logs),
        "`L` raises the diary"
    );
    state.modal = None;
    for (code, action, question) in [
        (
            KeyCode::Char('R'),
            ConfirmAction::RestartCrashed,
            "restart every crashed process?",
        ),
        (
            KeyCode::Char('a'),
            ConfirmAction::Apply,
            "apply the pending config?",
        ),
        (
            KeyCode::Char('d'),
            ConfirmAction::Discard,
            "discard the pending config?",
        ),
    ] {
        handle_key(
            key(code),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        );
        let Some(Kind::Confirm {
            title, action: got, ..
        }) = state.modal.as_ref()
        else {
            panic!("{code:?} must raise its confirm");
        };
        assert_eq!(got, &action, "{code:?}'s own act");
        assert_eq!(&**title, &format!(" {question} "), "the question as title");
        state.modal = None;
    }

    // THE FOREIGN KEYS: swallowed — nothing rises, nothing moves.
    dashboard_driver.tree_scroll = 7;
    for code in [
        KeyCode::Char('1'),
        KeyCode::Char('2'),
        KeyCode::Char('s'),
        KeyCode::Char('z'),
        KeyCode::Char(' '),
        KeyCode::Char('p'),
        KeyCode::Char('r'),
        KeyCode::Tab,
        KeyCode::Enter,
        KeyCode::Right,
        KeyCode::Left,
    ] {
        let flow = handle_key(
            key(code),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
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
/// table stands down — the diary's arrows scroll the diary (not the
/// tree), Esc closes, and the shared arm's laws answer untouched.
#[test]
fn the_modal_owns_the_bare_keyboard_through_the_shared_remap() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    dashboard_driver.tree_scroll = 4;
    handle_key(
        key(KeyCode::Char('L')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.as_ref().is_some_and(Kind::is_logs));

    // The arrow scrolls the DIARY — the tree's offset stands.
    handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert_eq!(dashboard_driver.tree_scroll, 4, "the tree does not move");
    // Esc closes — the modal's own key through the shared arm.
    handle_key(
        key(KeyCode::Esc),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(state.modal.is_none(), "Esc closed the diary");

    // And `q` behind the close quits — the table's own key again.
    assert!(matches!(
        handle_key(
            key(KeyCode::Char('q')),
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        ),
        Flow::Quit
    ));
}
