//! The chrome's draw tests: the wash, the corners (the logo's
//! block leading the strip, the version's block trailing the
//! footer on a reservation no leg borrows), the horde's indent,
//! the hover's bold, the pane rules' targets on their painted
//! cells, the truths under a modal — through the real `draw`, the
//! whole frame without a terminal.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use unicode_width::UnicodeWidthStr;

use super::super::DashboardDriver;
use super::super::Monitor;
use super::super::Session;
use super::super::Tab;
use super::super::draw;
use super::super::theme;
use crate::cli::glyphs::Glyphs;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::tui::modal::ConfirmAction;
use crate::tui::modal::Kind;
use crate::tui::pager::Pager;

/// THE WASH, pinned at the cells: drawn through the real `draw`
/// (a TestBackend, no daemon), the chrome — strip, horde, both
/// rules, footer — rides the splash's backdrop while the
/// monitor's body recesses onto the panel's darker floor, screen
/// or no screen (a quiet pane keeps the bare floor between its
/// rules). The page/panel distinction, the theme's whole point.
#[test]
fn the_page_washes_and_the_panel_recesses() {
    let mut monitor = Monitor::fixture(vec![], None);
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(
        std::sync::Arc::new(parking_lot::Mutex::new(None)),
        Tab::Monitor,
    );

    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");

    // 12 rows: 0 the strip (the logo's block leading it), 1 the
    // horde, 2 the top rule, 3..10 the body (no screen — the bare
    // floor), 10 the bottom rule, 11 the footer (the version block
    // trailing it).
    let buffer = terminal.backend().buffer();
    let bg = |x: u16, y: u16| buffer[(x, y)].bg;
    assert_eq!(bg(0, 0), theme::BRAND, "the logo's block leads the strip");
    assert_eq!(
        bg(12, 0),
        theme::PAGE,
        "the strip past the block rides the page"
    );
    assert_eq!(bg(0, 1), theme::PAGE, "the horde rides the page");
    assert_eq!(bg(0, 2), theme::PAGE, "the top rule rides the page");
    assert_eq!(bg(0, 3), theme::PANEL, "the body's top-left recesses");
    assert_eq!(bg(39, 9), theme::PANEL, "the body's bottom-right recesses");
    assert_eq!(bg(0, 10), theme::PAGE, "the bottom rule rides the page");
    assert_eq!(bg(0, 11), theme::PAGE, "the footer rides the page");
    let corner = theme::version_block().width() as u16;
    assert_eq!(
        bg(40 - corner, 11),
        theme::BRAND,
        "the version's block trails the footer"
    );
}

/// THE MARGIN'S FLOOR: a chosen pane whose child grid is smaller than
/// the pane — a viewer whose window is bigger than the resize seat
/// holder's (the child keeps the holder's geometry, the viewer's own
/// resize posts nothing) — still recesses across its WHOLE body. The
/// renderer wipes its area before painting, and the cells past the
/// child's viewport must answer the floor, never the wipe's bare
/// default: the holder's smaller geometry must not bare a band
/// through the pane's margin.
#[test]
fn a_pane_bigger_than_the_childs_grid_keeps_its_floor() {
    let name = ProcessName::new("proc");
    let mut monitor = Monitor::fixture(vec![], Some(name.clone()));
    monitor.attach_parser(&name);
    monitor
        .chosen_screen()
        .expect("the attached pane")
        .lock()
        .process(b"hello\r\n");

    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(
        std::sync::Arc::new(parking_lot::Mutex::new(None)),
        Tab::Monitor,
    );

    // 100×30 against the child's 24×80: every body cell past col 80
    // or row 24 sits past the viewport. The bands: 0 the strip, 1 the
    // horde, 2 the top rule, 3..27 the body, 28 the bottom rule, 29
    // the footer.
    let backend = TestBackend::new(100, 30);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");

    let buffer = terminal.backend().buffer();
    let bg = |x: u16, y: u16| buffer[(x, y)].bg;
    assert_eq!(
        bg(95, 20),
        theme::PANEL,
        "past the child's cols: the floor, not the wipe"
    );
    assert_eq!(
        bg(5, 27),
        theme::PANEL,
        "past the child's rows: the floor, not the wipe"
    );
    assert_eq!(bg(99, 27), theme::PANEL, "the body's far corner: the floor");
    assert_eq!(
        bg(5, 4),
        theme::PANEL,
        "the child's own default rides the floor inside the viewport too"
    );
}

/// THE VERSION CORNER'S BUDGET, through the real `draw`: the block
/// trails the footer row and NEVER yields — a leg that only fit by
/// borrowing the corner's cells drops first (`c rescan` at 80
/// columns — the hint leg claims before it now, pushing the third
/// claim out of the printable row), and joins the moment the row
/// honestly holds it beside the block (88; the category dialog's
/// own join at 95). The strip's logo leads the same law: the tabs'
/// click rects shift past its cells, the block itself targetless —
/// no strip hit, no footer target touching the corner.
#[test]
fn the_version_corner_reserves_its_cells_and_the_logo_leads_targetless() {
    let mut monitor = Monitor::fixture(vec![], None);
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(
        std::sync::Arc::new(parking_lot::Mutex::new(None)),
        Tab::Monitor,
    );

    let corner = theme::version_block().width() as u16;

    // 80 COLUMNS: the monitor's third permanent claim only fit by
    // borrowing the corner's cells — it drops; the claims before it
    // hold (the hint leg among them — its claim runs first), and
    // the block sits at the row's tail.
    let backend = TestBackend::new(80, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");
    let buffer = terminal.backend().buffer();
    let row: String = (0..80)
        .map(|x| buffer[(x, 11)].symbol().to_string())
        .collect();
    assert!(
        !row.contains("c rescan"),
        "the borrowed-cells leg dropped: {row:?}"
    );
    assert!(
        row.contains("? hint") && row.contains("s shutdown"),
        "the claims before it hold: {row:?}"
    );
    let tail: String = (80 - corner..80)
        .map(|x| buffer[(x, 11)].symbol().to_string())
        .collect();
    assert_eq!(
        tail,
        concat!(" v", env!("CARGO_PKG_VERSION"), " "),
        "the block trails the row's right edge"
    );
    // THE LOGO LEADS: the strip's first cells are the block's, the
    // tabs' rects shifted past it — and no click target anywhere
    // touches the corners (identity chrome, not verbs).
    let strip_row: String = (0..40)
        .map(|x| buffer[(x, 0)].symbol().to_string())
        .collect();
    assert!(
        strip_row.starts_with(" NECROPROC "),
        "the logo leads the strip: {strip_row:?}"
    );
    let lead = 1 + " NECROPROC ".width() as u16;
    assert!(
        session.strip_hits.iter().all(|(rect, _)| rect.x >= lead),
        "the tabs' rects start past the logo's cells"
    );
    assert!(
        session
            .hint_hits
            .iter()
            .all(|(rect, _)| rect.x + rect.width <= 80 - corner),
        "no footer target borrows the corner's cells"
    );

    // 88 COLUMNS: the row honestly holds the third claim beside the
    // block — the stroke joins, the corner still trailing. The
    // category dialog's own join needs the wider row (87 printable
    // cells): 95 holds it, the corner never moving.
    let backend = TestBackend::new(88, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");
    let buffer = terminal.backend().buffer();
    let row: String = (0..88)
        .map(|x| buffer[(x, 11)].symbol().to_string())
        .collect();
    assert!(
        row.contains("c rescan") && !row.contains("g category"),
        "the stroke joins where the row holds it honestly, the dialog still yielding: {row:?}"
    );
    let tail: String = (88 - corner..88)
        .map(|x| buffer[(x, 11)].symbol().to_string())
        .collect();
    assert_eq!(
        tail,
        concat!(" v", env!("CARGO_PKG_VERSION"), " "),
        "the corner never moves off the right edge"
    );

    // 95 COLUMNS: the printable row holds every claim — the dialog
    // joins beside the block.
    let backend = TestBackend::new(95, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");
    let buffer = terminal.backend().buffer();
    let row: String = (0..95)
        .map(|x| buffer[(x, 11)].symbol().to_string())
        .collect();
    assert!(
        row.contains("g category"),
        "the dialog joins where the row holds it honestly: {row:?}"
    );
}

/// THE HORDE'S INDENT, against the real `draw`: the summary line
/// rides at x + 4 — the block titles' own column (the titles sit
/// exactly there once their embedded padding dropped) — and the
/// truncation budget follows (four cells short of the row).
#[test]
fn the_horde_line_indents_to_the_titles_column() {
    fn summary() -> crate::wire::ProcessSummary {
        crate::wire::ProcessSummary {
            name: crate::entity::ProcessName::new("api"),
            state: crate::entity::State::Alive,
            health: crate::entity::Health::None,
            geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            pid: Some(7),
            uptime_ms: Some(1_000),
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
    let mut monitor = Monitor::fixture(vec![summary()], None);
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(
        std::sync::Arc::new(parking_lot::Mutex::new(None)),
        Tab::Dashboard,
    );

    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");

    // Row 1 is the horde's: four cells of air, then the world.
    let buffer = terminal.backend().buffer();
    let row: String = (0..40)
        .map(|x| buffer[(x, 1)].symbol().to_string())
        .collect();
    assert!(
        row.starts_with("    ● 1 alive"),
        "the horde line rides at the titles' column: {row:?}"
    );
}

/// THE HOVER'S BOLD, through the real `draw`: the session's
/// hover address bolds its leg's BOTH cells — colors and width
/// untouched — and the unhovered row renders byte-identical. The
/// hit rects land in the session beside it (the footer's own
/// recording, riding the same frame).
#[test]
fn the_hover_bolds_its_leg_through_the_draw() {
    fn summary() -> crate::wire::ProcessSummary {
        crate::wire::ProcessSummary {
            name: crate::entity::ProcessName::new("api"),
            state: crate::entity::State::Idle,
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

    let mut monitor = Monitor::fixture(vec![summary()], None);
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(
        std::sync::Arc::new(parking_lot::Mutex::new(None)),
        Tab::Monitor,
    );

    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    let mut draw_once = |session: &mut Session,
                         terminal: &mut Terminal<TestBackend>|
     -> (
        Vec<bool>,
        Vec<(ratatui::layout::Rect, crate::tui::hint::HintHit)>,
    ) {
        draw(terminal, &mut monitor, &mut dashboard, session).expect("the draw");
        let buffer = terminal.backend().buffer();
        // The monitor footer at 40 columns: the budget yields
        // `s shutdown` — ` q quit · tab procs · z freeze · D debug `
        // is 41 cells... at 40 even more yields; the q leg sits at
        // cells 1..7 whatever the budget cut behind it. The bold is
        // the question: which cells wear it.
        let bolds: Vec<bool> = (0..8)
            .map(|x| {
                buffer[(x, 11)]
                    .style()
                    .add_modifier
                    .contains(ratatui::style::Modifier::BOLD)
            })
            .collect();
        let hits = session.hint_hits.clone();
        (bolds, hits)
    };

    // Plain: no bold anywhere on the leg.
    let (bolds, _) = draw_once(&mut session, &mut terminal);
    assert!(
        !bolds.iter().any(|bold| *bold),
        "the unhovered row renders plain: {bolds:?}"
    );
    session.hint_hover = Some((crate::tui::hint::HintSurface::MonitorFooter, 0));
    let (bolds, hits) = draw_once(&mut session, &mut terminal);
    assert!(
        bolds[1] && bolds[6],
        "the hovered leg's key and action cells bold: {bolds:?}"
    );
    assert!(
        !bolds[0] && !bolds[7],
        "the air outside the leg stays plain: {bolds:?}"
    );
    assert!(
        !hits.is_empty(),
        "the same frame recorded the footer's targets"
    );
    // The hover cleared (the session's own field — the mouse's
    // arm is its keeper): the next draw renders plain again.
    session.hint_hover = None;
    let (bolds, _) = draw_once(&mut session, &mut terminal);
    assert!(!bolds.iter().any(|bold| *bold), "the bold cleared");
}

/// THE PANE RULE'S TARGETS, ON THE CELLS IT PAINTS: the monitor's
/// bottom rule hugs its hint legs behind `─══ ` — four cells of
/// chrome, the same offset the table rule speaks — and the recorded
/// rects read back through the buffer: each target opens on its
/// key's own letter at the rule row. An origin off by a cell is a
/// click on nothing.
#[test]
fn the_pane_rules_targets_sit_on_the_cells_the_hint_paints() {
    fn summary() -> crate::wire::ProcessSummary {
        crate::wire::ProcessSummary {
            name: crate::entity::ProcessName::new("api"),
            state: crate::entity::State::Alive,
            health: crate::entity::Health::None,
            geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            pid: Some(7),
            uptime_ms: Some(1_000),
            restarts: 0,
            last_death: None,
            pinned: false,
            active_preset: None,
            default_pin_preset: crate::entity::PresetName::new("default"),
            default_dep_preset: crate::entity::PresetName::new("default"),
            presets: vec![
                crate::entity::PresetName::new("default"),
                crate::entity::PresetName::new("pool"),
            ],
            depends_on: Vec::new(),
            cwd: None,
        }
    }

    let mut monitor = Monitor::fixture(
        vec![summary()],
        Some(crate::entity::ProcessName::new("api")),
    );
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(
        std::sync::Arc::new(parking_lot::Mutex::new(None)),
        Tab::Monitor,
    );

    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");

    // The bottom rule is the content band's last row (the strip and
    // horde above, the footer below — the pane's rule at row 10 of
    // 12); the alive chosen speaks `space presets · p pin`.
    let hits = session.hint_hits.clone();
    let pane: Vec<(u16, u16, String)> = hits
        .iter()
        .filter(|(_, hit)| hit.surface == crate::tui::hint::HintSurface::PaneRule)
        .map(|(rect, hit)| {
            (
                rect.x,
                rect.width,
                match hit.key {
                    crossterm::event::KeyCode::Char(ch) => format!("'{ch}'"),
                    other => format!("{other:?}"),
                },
            )
        })
        .collect();
    assert_eq!(
        pane,
        vec![(4, 13, "' '".to_owned()), (20, 5, "'p'".to_owned())],
        "the legs at the rule's own chrome offset — four cells, not \
         three"
    );
    let buffer = terminal.backend().buffer();
    let cell = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    assert_eq!(cell(4, 10), "s", "the presets leg opens on its key");
    let leg: String = (0..13).map(|offset| cell(4 + offset, 10)).collect();
    assert_eq!(leg, "space presets", "the whole leg under its target");
    assert_eq!(cell(20, 10), "p", "the pin leg opens on its key");
    let pin: String = (0..5).map(|offset| cell(20 + offset, 10)).collect();
    assert_eq!(pin, "p pin", "the whole leg under its target");
}

/// THE SCROLL LEGS' TARGETS: a pane holding history records the
/// arrows' GROUP split — one cell each, the slash inert — and, once
/// the seat walks away from the tail, the `G tail` leg whole; at the
/// tail the snap records nothing (the key would do nothing there).
/// The rect arithmetic rides the same legs the rule paints.
#[test]
fn the_scroll_legs_record_the_arrows_split_and_the_tail_snap() {
    fn summary() -> crate::wire::ProcessSummary {
        crate::wire::ProcessSummary {
            name: crate::entity::ProcessName::new("api"),
            state: crate::entity::State::Alive,
            health: crate::entity::Health::None,
            geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            pid: Some(7),
            uptime_ms: Some(1_000),
            restarts: 0,
            last_death: None,
            pinned: false,
            active_preset: None,
            default_pin_preset: crate::entity::PresetName::new("default"),
            default_dep_preset: crate::entity::PresetName::new("default"),
            presets: vec![
                crate::entity::PresetName::new("default"),
                crate::entity::PresetName::new("pool"),
            ],
            depends_on: Vec::new(),
            cwd: None,
        }
    }

    let mut monitor = Monitor::fixture(
        vec![summary()],
        Some(crate::entity::ProcessName::new("api")),
    );
    // A pane with a history: thirty verses spill rows above the
    // fixture's 24-row screen — the arrows' gate opens.
    monitor.attach_parser(&crate::entity::ProcessName::new("api"));
    {
        let parser = monitor.chosen_screen().expect("the pane exists");
        let mut guard = parser.lock();
        let verses: Vec<String> = (1..=30).map(|i| format!("verse {i}")).collect();
        guard.process(verses.join("\r\n").as_bytes());
    }

    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(
        std::sync::Arc::new(parking_lot::Mutex::new(None)),
        Tab::Monitor,
    );

    // Wide enough for every leg: the verbs, the arrows' split, and
    // (once scrolled) the snap — 80 cells against a 61-cell budget.
    let mut terminal = Terminal::new(TestBackend::new(80, 12)).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");

    let named = |session: &Session| -> Vec<(u16, u16, String)> {
        session
            .hint_hits
            .iter()
            .filter(|(_, hit)| hit.surface == crate::tui::hint::HintSurface::PaneRule)
            .map(|(rect, hit)| {
                (
                    rect.x,
                    rect.width,
                    match hit.key {
                        crossterm::event::KeyCode::Char(ch) => format!("'{ch}'"),
                        other => format!("{other:?}"),
                    },
                )
            })
            .collect()
    };

    // At the tail: the arrows split, the snap silent.
    assert_eq!(
        named(&session),
        vec![
            (4, 13, "' '".to_owned()),
            (20, 5, "'p'".to_owned()),
            (28, 9, "'r'".to_owned()),
            (40, 1, "Up".to_owned()),
            (42, 1, "Down".to_owned()),
        ],
        "the arrows' group splits per key, the slash inert"
    );
    // The painted cells under the split: `↑` and `↓` their own
    // targets, the `/` between them inert.
    let buffer = terminal.backend().buffer();
    let cell = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    assert_eq!(cell(40, 10), "↑", "the Up target opens on its glyph");
    assert_eq!(cell(41, 10), "/", "the slash between the glyphs is inert");
    assert_eq!(cell(42, 10), "↓", "the Down target opens on its glyph");

    // Scrolled away: the snap joins — one whole-leg target.
    monitor.scroll_chosen(2);
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the redraw");
    let pane = named(&session);
    assert_eq!(
        pane.last(),
        Some(&(53, 6, "'G'".to_owned())),
        "the tail snap records whole: {pane:?}"
    );
}

/// THE FOOTER'S TRUTH UNDER A MODAL, pinned per kind through the
/// real `draw`: a modal owns the keyboard, so the row advertises
/// only what still answers — the toggleable kinds keep their own
/// closing key's leg (`tab procs`, `space presets`, `D debug`),
/// the non-toggleable (the verb menu, the progress dialog, the
/// confirm glass) blank the row whole. The note, when one
/// stands, still wins over every kind.
#[test]
fn the_footer_tells_the_truth_under_a_modal() {
    fn summary() -> crate::wire::ProcessSummary {
        crate::wire::ProcessSummary {
            name: crate::entity::ProcessName::new("api"),
            state: crate::entity::State::Idle,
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
            presets: vec![
                crate::entity::PresetName::new("default"),
                crate::entity::PresetName::new("pool"),
            ],
            depends_on: Vec::new(),
            cwd: None,
        }
    }

    let mut monitor = Monitor::fixture(
        vec![summary()],
        Some(crate::entity::ProcessName::new("api")),
    );
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(
        std::sync::Arc::new(parking_lot::Mutex::new(None)),
        Tab::Monitor,
    );

    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");

    // One draw per kind; the footer's trimmed row is the pin — the
    // read carves the version corner's cells off the row's tail
    // (the corner is identity chrome; the row's truth is its legs).
    fn footer_of(
        kind: Kind,
        terminal: &mut ratatui::Terminal<TestBackend>,
        monitor: &mut Monitor,
        dashboard: &mut DashboardDriver,
        session: &mut Session,
    ) -> String {
        let edge = 40 - theme::version_block().width() as u16;
        session.modal = Some(kind);
        draw(terminal, monitor, dashboard, session).expect("the draw");
        let buffer = terminal.backend().buffer();
        (0..edge)
            .map(|x| buffer[(x, 11)].symbol())
            .collect::<String>()
            .trim()
            .to_owned()
    }

    // The toggleable three keep their own closing key's leg —
    // the footer still speaks the key that answers.
    let dropdown =
        Kind::processes(&monitor.summaries, monitor.chosen.as_ref()).expect("the dropdown");
    assert_eq!(
        footer_of(
            dropdown,
            &mut terminal,
            &mut monitor,
            &mut dashboard,
            &mut session
        ),
        "tab procs",
        "the dropdown's own leg"
    );
    let picker = Kind::presets(
        &[PresetName::new("default"), PresetName::new("pool")],
        None,
        &ProcessName::new("api"),
        None,
    )
    .expect("the picker");
    assert_eq!(
        footer_of(
            picker,
            &mut terminal,
            &mut monitor,
            &mut dashboard,
            &mut session
        ),
        "space presets",
        "the picker's own leg"
    );
    let diary = Kind::logs(crate::util::logging::RingTee::new(8));
    assert_eq!(
        footer_of(
            diary,
            &mut terminal,
            &mut monitor,
            &mut dashboard,
            &mut session
        ),
        "D debug",
        "the diary's own leg"
    );

    // The non-toggleable three blank the row whole — nothing the
    // footer names answers while they own the keys.
    let menu = Kind::menu(
        &summary(),
        crate::tui::modal::Anchor {
            row: 4,
            band: ratatui::layout::Rect::default(),
        },
    );
    assert_eq!(
        footer_of(
            menu,
            &mut terminal,
            &mut monitor,
            &mut dashboard,
            &mut session
        ),
        "",
        "the verb menu blanks the footer"
    );
    let (_sender, concluded) = tokio::sync::watch::channel(None);
    let progress = Kind::Progress(crate::tui::progress::Dialog::new(
        crate::tui::progress::ProgressSeed {
            verb: String::from("pin"),
            roots: vec![ProcessName::new("api")],
            concluded,
        },
        &Glyphs::ASCII,
    ));
    assert_eq!(
        footer_of(
            progress,
            &mut terminal,
            &mut monitor,
            &mut dashboard,
            &mut session
        ),
        "",
        "the progress dialog blanks the footer"
    );
    let confirm = Kind::confirm("shut down the daemon?", ConfirmAction::Shutdown);
    assert_eq!(
        footer_of(
            confirm,
            &mut terminal,
            &mut monitor,
            &mut dashboard,
            &mut session
        ),
        "",
        "the confirm glass blanks the footer"
    );

    // The note still wins: with a refusal standing, even a
    // toggleable modal's leg yields to the note's prose.
    session.note = Some(crate::tui::note::Note::new(
        String::from("the walk refused"),
        tokio::time::Instant::now(),
    ));
    let dropdown =
        Kind::processes(&monitor.summaries, monitor.chosen.as_ref()).expect("the dropdown");
    assert_eq!(
        footer_of(
            dropdown,
            &mut terminal,
            &mut monitor,
            &mut dashboard,
            &mut session
        ),
        "the walk refused",
        "the note wins under a modal too"
    );
}

/// THE PANE RULE'S TRUTH UNDER A MODAL, pinned through the real
/// `draw`: the modal owns the keys, so the chosen verbs' slot hides
/// whole (the table rule's own law reaching the pane) — the rule
/// runs bare to its scroll word while the footer speaks what still
/// answers — under the picker its lone toggle leg the only `space
/// presets` on the chrome (the dedup holding under glass).
#[test]
fn the_pane_rules_hints_hide_under_a_modal() {
    fn summary() -> crate::wire::ProcessSummary {
        crate::wire::ProcessSummary {
            name: crate::entity::ProcessName::new("api"),
            state: crate::entity::State::Alive,
            health: crate::entity::Health::None,
            geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            pid: Some(7),
            uptime_ms: Some(1_000),
            restarts: 0,
            last_death: None,
            pinned: false,
            active_preset: None,
            default_pin_preset: crate::entity::PresetName::new("default"),
            default_dep_preset: crate::entity::PresetName::new("default"),
            presets: vec![
                crate::entity::PresetName::new("default"),
                crate::entity::PresetName::new("pool"),
            ],
            depends_on: Vec::new(),
            cwd: None,
        }
    }

    let mut monitor = Monitor::fixture(
        vec![summary()],
        Some(crate::entity::ProcessName::new("api")),
    );
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(
        std::sync::Arc::new(parking_lot::Mutex::new(None)),
        Tab::Monitor,
    );

    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");

    // One draw per state; the rule row (10) and the footer row (11)
    // are the pins — the footer's read carves the version corner's
    // cells off (the corner is identity chrome; the row's truth is
    // its legs).
    fn rows_of(
        terminal: &mut ratatui::Terminal<TestBackend>,
        monitor: &mut Monitor,
        dashboard: &mut DashboardDriver,
        session: &mut Session,
    ) -> (String, String) {
        let edge = 40 - theme::version_block().width() as u16;
        draw(terminal, monitor, dashboard, session).expect("the draw");
        let buffer = terminal.backend().buffer();
        let row = |y: u16| (0..40).map(|x| buffer[(x, y)].symbol()).collect::<String>();
        let footer = (0..edge)
            .map(|x| buffer[(x, 11)].symbol())
            .collect::<String>();
        (row(10), footer)
    }

    // No modal: the rule speaks the chosen's verbs beside the
    // scroll word.
    let (rule, _) = rows_of(&mut terminal, &mut monitor, &mut dashboard, &mut session);
    assert!(
        rule.contains("p pin") && rule.contains("live tail"),
        "the chosen's verbs ride the rule: {rule:?}"
    );

    // The dropdown up (a non-toggleable kind — the verbs answer it,
    // not the pane): the rule runs bare to the scroll word.
    session.modal =
        Some(Kind::processes(&monitor.summaries, monitor.chosen.as_ref()).expect("the dropdown"));
    let (rule, _) = rows_of(&mut terminal, &mut monitor, &mut dashboard, &mut session);
    assert!(
        rule.contains("live tail") && !rule.contains("p pin") && !rule.contains("presets"),
        "the modal hides the slot whole: {rule:?}"
    );

    // The picker up (a toggleable kind): the same bare rule — and
    // the footer's lone toggle leg the only `space presets` on the
    // chrome.
    session.modal = Some(
        Kind::presets(
            &[PresetName::new("default"), PresetName::new("pool")],
            None,
            &ProcessName::new("api"),
            None,
        )
        .expect("the picker"),
    );
    let (rule, footer) = rows_of(&mut terminal, &mut monitor, &mut dashboard, &mut session);
    assert!(
        rule.contains("live tail") && !rule.contains("presets"),
        "the picker hides the verbs the same way: {rule:?}"
    );
    assert_eq!(
        footer.trim(),
        "space presets",
        "the toggle leg speaks from the footer alone: {footer:?}"
    );
}

/// THE SLIDE'S WORLD: a quiet monitor and a quiet dashboard — the
/// pager's golden renders need no daemon (the pages render live from
/// their persisted state; a quiet world speaks the chrome alone).
fn pager_world(active: Tab) -> (Monitor, DashboardDriver, Session) {
    let monitor = Monitor::fixture(vec![], None);
    let dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let session = Session::new(std::sync::Arc::new(parking_lot::Mutex::new(None)), active);
    (monitor, dashboard, session)
}

/// THE MID-FLIGHT GLASS: halfway through the trip out, the camera
/// sits at the band's middle — the dashboard's rule ends on the LEFT
/// half (its far cap at the camera's edge), the monitor's rule begins
/// on the RIGHT half (its head just past it), no gap between them —
/// and the chrome above stays anchored while the strip already names
/// the DESTINATION (the session's truth from the arm's instant).
#[test]
fn the_mid_flight_glass_names_the_destination_and_composes_the_band() {
    let (mut monitor, mut dashboard, mut session) = pager_world(Tab::Monitor);
    session.pager = Some(Pager::arm(
        Tab::Dashboard,
        Tab::Monitor,
        tokio::time::Instant::now() - std::time::Duration::from_millis(120),
    ));

    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");
    let buffer = terminal.backend().buffer();
    let glyph = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();

    // THE CAMERA AT THE MIDDLE: the dashboard's far cap rides the
    // left half's last column; the monitor's head opens the right
    // half's first three (the band tiled — no gap, no overlap).
    assert_eq!(
        glyph(19, 2),
        "─",
        "the dashboard's rule ends left of the camera"
    );
    assert_eq!(glyph(20, 2), "─", "the monitor's rule opens right of it");
    assert_eq!(glyph(21, 2), "═");
    assert_eq!(glyph(22, 2), "═");
    // The dashboard's body fills the left half (its rule's middle
    // ride the band's first column).
    assert_eq!(
        glyph(0, 2),
        "═",
        "the dashboard's rule body rides the left edge"
    );

    // THE STRIP NAMES THE DESTINATION: `[2] monitor` bold mid-flight
    // (the labels open past the logo's block at column 12).
    let label = &buffer[(28, 0)];
    assert_eq!(label.symbol(), "[", "the monitor's label leads at 28");
    assert!(
        label
            .style()
            .add_modifier
            .contains(ratatui::style::Modifier::BOLD),
        "the destination's label carries the bold mid-flight"
    );
}

/// THE FLIGHT'S ENTRIES: armed at rest the glass is the outgoing page
/// whole (the incoming one exactly one band offscreen — nothing of it
/// shows); past its duration the ARRIVAL — the incoming page whole at
/// the band's left edge, the outgoing one gone, the pane's floor
/// recessed beneath it.
#[test]
fn the_flight_starts_at_rest_and_lands_whole() {
    let (mut monitor, mut dashboard, mut session) = pager_world(Tab::Monitor);

    // THE ENTRY EDGE: the flight just armed — the dashboard whole.
    session.pager = Some(Pager::arm(
        Tab::Dashboard,
        Tab::Monitor,
        tokio::time::Instant::now(),
    ));
    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");
    let buffer = terminal.backend().buffer();
    let glyph = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    assert_eq!(glyph(0, 2), "─", "the dashboard's rule leads the band");
    assert_eq!(
        glyph(4, 2),
        "t",
        "the tree's title at its seat — the page whole"
    );
    assert_eq!(
        glyph(39, 2),
        "─",
        "the dashboard's rule reaches the far cap"
    );
    assert!(
        !String::from_iter((0..40).map(|x| glyph(x, 2))).contains("─══ ═"),
        "no second rule anywhere — the monitor is offscreen"
    );

    // THE ARRIVAL: the flight long past its duration — the monitor
    // whole at the band's edge, the tree title gone, the pane's
    // floor recessed.
    let (mut monitor, mut dashboard, mut session) = pager_world(Tab::Monitor);
    session.pager = Some(Pager::arm(
        Tab::Dashboard,
        Tab::Monitor,
        tokio::time::Instant::now() - std::time::Duration::from_millis(300),
    ));
    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");
    let buffer = terminal.backend().buffer();
    let glyph = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    assert_eq!(glyph(0, 2), "─", "the monitor's rule leads the band");
    assert_eq!(glyph(1, 2), "═");
    assert_eq!(glyph(2, 2), "═");
    let row: String = (0..40).map(|x| glyph(x, 2)).collect();
    assert!(
        !row.contains(" tree "),
        "the tree's title is gone — the dashboard slid out"
    );
    assert_eq!(buffer[(0, 3)].bg, theme::PANEL, "the pane's floor recesses");
}
