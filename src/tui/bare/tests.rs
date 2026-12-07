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

use crate::entity::CrashReason;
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
/// as 22's law has it. THE GATE: `R revive` joins only where corpses
/// exist — a quiet world speaks the walk and the diary alone.
#[test]
fn the_bare_footer_speaks_the_wrapped_line() {
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(HintSurface::BareFooter, None, false, &mut hits);
    let line = bare_footer(
        &tree_legs(1),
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
        format!(
            "─══ q quit · ↑/↓ scroll · R revive · L logs {}─",
            "═".repeat(15)
        ),
        "the bars run the row's surplus to the far cap"
    );
    assert_eq!(
        line.spans.len(),
        17,
        "cap, pair, air, four legs, air, fill, cap"
    );
    // THE CHROME: dim — the separator's own recess, cap to cap.
    for span in [
        line.spans[0].clone(),
        line.spans[1].clone(),
        line.spans[2].clone(),
        line.spans[5].clone(),
        line.spans[8].clone(),
        line.spans[11].clone(),
        line.spans[14].clone(),
        line.spans[15].clone(),
        line.spans[16].clone(),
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
    assert_eq!(line.spans[6].content, "↑/↓");
    assert_eq!(line.spans[6].style.fg, Some(crate::tui::theme::KEY));
    assert_eq!(line.spans[7].content, " scroll");
    assert!(line.spans[7].style.add_modifier.contains(Modifier::DIM));
    assert_eq!(line.spans[9].content, "R");
    assert_eq!(line.spans[9].style.fg, Some(crate::tui::theme::KEY));
    assert_eq!(line.spans[10].content, " revive");
    assert!(line.spans[10].style.add_modifier.contains(Modifier::DIM));
    assert_eq!(line.spans[12].content, "L");
    assert_eq!(line.spans[12].style.fg, Some(crate::tui::theme::KEY));
    assert_eq!(line.spans[13].content, " logs");
    assert!(line.spans[13].style.add_modifier.contains(Modifier::DIM));

    // THE GATE: a quiet world (no corpses) speaks the walk and the
    // diary alone — the batch rite's leg retires whole.
    assert_eq!(
        tree_legs(0),
        vec![("q", "quit"), ("↑/↓", "scroll"), ("L", "logs")],
        "no corpses, no revive leg"
    );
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
        &tree_legs(0),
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
        &tree_legs(0),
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
    let mut monitor = Monitor::fixture(
        vec![
            summary("api", State::Idle),
            summary("web", State::Crashed(CrashReason::Exited(Some(1)))),
        ],
        None,
    );
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &monitor.summaries);
    let seat: SeatToken = Arc::new(parking_lot::Mutex::new(None));
    let mut state = Session::new(seat, Tab::Dashboard);
    let backend = TestBackend::new(60, 10);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw_bare(
        &mut terminal,
        &mut monitor,
        &mut dashboard,
        &mut state,
        BareKind::Tree,
    )
    .expect("the draw");

    // The footer is the frame's last row; the legs sit four cells in.
    // THE CORPSE lights the revive leg — the gate's own proof.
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
            (26, 8, format!("{:?}", KeyCode::Char('R'))),
            (37, 6, format!("{:?}", KeyCode::Char('L'))),
        ],
        "the whole quit leg, the group split around the slash, the globals whole"
    );
    // THE CELLS SPEAK: the chrome's four leading cells — the rules'
    // own `─══ ` offset — the quit leg whole under its target, the
    // glyphs under the group's, the slash between them inert, the
    // globals whole under theirs.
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
    let revive: String = (0..8).map(|offset| cell(26 + offset, 9)).collect();
    assert_eq!(revive, "R revive", "the batch rite's leg whole");
    let logs: String = (0..6).map(|offset| cell(37 + offset, 9)).collect();
    assert_eq!(logs, "L logs", "the diary's leg whole");
    // THE FILL: the air, then the `═` bars eating the surplus to the
    // far cap — the rules' own grammar, the row held whole.
    assert_eq!(cell(43, 9), " ", "the air between the legs and the fill");
    assert_eq!(cell(44, 9), "═", "the fill begins where the legs end");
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
            BareKind::Tree,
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
            BareKind::Tree,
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
            BareKind::Tree,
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
            BareKind::Tree,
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
        BareKind::Tree,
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
        BareKind::Tree,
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
            ConfirmAction::Revive,
            "revive every crashed process?",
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
            BareKind::Tree,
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
            BareKind::Tree,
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
        BareKind::Tree,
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
        BareKind::Tree,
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
        BareKind::Tree,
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
            BareKind::Tree,
            &mut state,
            &mut monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        ),
        Flow::Quit
    ));
}

/// THE TABULAR FOOTER NAMES THE SELECT SET: the rules' own grammar
/// over the gated legs — `q quit` always, `↑/↓ select` over a catalog
/// to walk, `enter menu` riding the cursor's existence. No cursor,
/// the menu leg retires; an empty catalog retires the select leg
/// with it (the keybind-table law: a hint only where the verb can
/// work). The wrapper's arithmetic the tree's pins already speak —
/// this pin speaks the legs.
#[test]
fn the_tabular_footer_names_the_select_set() {
    let legs_over_a_cursor = tabular_legs(2, Some(0), 1);
    assert_eq!(
        legs_over_a_cursor,
        vec![
            ("q", "quit"),
            ("↑/↓", "select"),
            ("enter", "menu"),
            ("R", "revive"),
            ("L", "logs"),
        ],
        "the whole set behind a live cursor and a corpse"
    );
    assert_eq!(
        tabular_legs(2, None, 0),
        vec![("q", "quit"), ("↑/↓", "select"), ("L", "logs")],
        "no cursor, no menu leg; no corpse, no revive leg"
    );
    assert_eq!(
        tabular_legs(0, None, 0),
        vec![("q", "quit"), ("L", "logs")],
        "an empty catalog walks nothing"
    );

    // THE EXACT LINE at 60 with the cursor and a corpse up: the legs
    // (52 cells) behind `─══ `, the air, the floor's own two bars,
    // the far cap.
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(HintSurface::BareFooter, None, false, &mut hits);
    let line = bare_footer(
        &legs_over_a_cursor,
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
        format!(
            "─══ q quit · ↑/↓ select · enter menu · R revive · L logs {}─",
            "═".repeat(2)
        ),
        "the select set and the globals behind the rules' own chrome"
    );
    // THE TARGETS: every kept leg a click target — the arrow group
    // splitting around the slash (the `/` carrying none), the menu
    // and the globals whole.
    let keys: Vec<String> = hits
        .iter()
        .map(|(_, hit)| match hit.key {
            KeyCode::Up => "up".to_owned(),
            KeyCode::Down => "down".to_owned(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        keys,
        vec![
            format!("{:?}", KeyCode::Char('q')),
            "up".to_owned(),
            "down".to_owned(),
            format!("{:?}", KeyCode::Enter),
            format!("{:?}", KeyCode::Char('R')),
            format!("{:?}", KeyCode::Char('L')),
        ],
        "every kept leg is a target"
    );
}

/// THE TABULAR KEY TABLE WALKS THE CURSOR AND OPENS THE MENU: the
/// first arrow lights row 0, the walk wraps at both edges (19's law),
/// `enter` opens the walked row's verb menu seated by the bare
/// geometry (header above, no rule), an unmapped enter (no cursor)
/// stays swallowed — and `q` quits, the foreign keys move nothing.
#[test]
fn the_tabular_key_table_walks_the_cursor_and_opens_the_menu() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    // THE WALK: the first press LIGHTS row 0; the wrap circles both
    // edges (two rows: 0 → 1 → 0 down, 0 → 1 up).
    handle_key(
        key(KeyCode::Down),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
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
        &tee,
    );
    assert_eq!(dashboard_driver.table_selected, Some(1));
    handle_key(
        key(KeyCode::Down),
        BareKind::Table,
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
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
        &tee,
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
        &tee,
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
        &tee,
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
            &tee,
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
            &tee,
        );
        assert!(matches!(flow, Flow::Continue), "{code:?} continues");
        assert!(state.modal.is_none(), "{code:?} raises nothing");
    }
    assert_eq!(dashboard_driver.tree_scroll, 5, "the tree offset stands");
}

/// THE TABULAR BODY RENDERS THE CATALOG OVER THE WHOLE RECT: the
/// header at the very top (no rule above it), the rows striped over
/// the full width (the tail mark hugging the rect's last cell — the
/// columns computed over the whole body), the stats frame joined by
/// name (`1.5%` where a row lives, `—` where none does), the stale
/// scroll clamped, and the cursor's yellow gutter leading its row.
#[test]
fn the_tabular_body_renders_the_catalog_over_the_whole_rect() {
    let mut monitor = Monitor::fixture(
        vec![summary("api", State::Alive), summary("web", State::Alive)],
        None,
    );
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &monitor.summaries);
    dashboard.table_bare = true;
    dashboard.table_selected = Some(0);
    dashboard.hover = Some(1);
    dashboard.table_scroll = 99; // a stale offset the clamp must settle
    // THE TELEMETRY: one live row — the join speaks `1.5%` for api
    // and `—` for the name the frame does not carry.
    dashboard.latest = crate::wire::StatsFrame {
        sampled_at_ms: 12,
        processes: vec![crate::wire::ProcessStats {
            name: ProcessName::new("api"),
            pid: 42,
            cpu_percent: 1.5,
            memory_bytes: 1024,
            disk_read_bytes: 0,
            disk_written_bytes: 0,
        }],
        ..crate::wire::StatsFrame::default()
    };
    let backend = TestBackend::new(80, 10);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    let seat: SeatToken = Arc::new(parking_lot::Mutex::new(None));
    let mut state = Session::new(seat, Tab::Dashboard);
    draw_bare(
        &mut terminal,
        &mut monitor,
        &mut dashboard,
        &mut state,
        BareKind::Table,
    )
    .expect("the draw");

    assert_eq!(
        dashboard.table_scroll, 0,
        "the clamp settles against the catalog"
    );
    let buffer = terminal.backend().buffer();
    let cell = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    let row_text = |y: u16| (0..80u16).map(|x| cell(x, y)).collect::<String>();

    // THE HEADER at the very top — the columns' own words, no rule
    // above it, no `═` chrome anywhere in the body.
    assert!(
        row_text(0).contains("name") && row_text(0).contains("disk"),
        "the header leads the body: {:?}",
        row_text(0)
    );
    for y in 0..9u16 {
        for x in 0..80u16 {
            assert_ne!(buffer[(x, y)].symbol(), "═", "no fill chrome at {x},{y}");
        }
    }
    // THE JOIN: api's row carries the frame's cpu; web's row (no
    // frame row) speaks the honest dash.
    let api = row_text(1);
    assert!(
        api.contains("api") && api.contains("1.5%"),
        "the live join: {api:?}"
    );
    let web = row_text(2);
    assert!(
        web.contains("web") && web.contains("—"),
        "the absent row: {web:?}"
    );
    // THE MARKS: the cursor's yellow gutter leads its row; the
    // hover's tail hugs the rect's LAST cell — the columns computed
    // over the whole body, edge to edge.
    assert_eq!(cell(0, 1), ">", "the cursor's gutter leads its row");
    assert_eq!(cell(79, 2), "<", "the hover's tail hugs the far edge");
}
