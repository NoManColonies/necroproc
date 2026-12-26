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

#[test]
fn hover_bolds_the_entire_search_rule_through_expansion() {
    use crossterm::event::KeyCode;
    use ratatui::layout::Position;
    use ratatui::style::Modifier;
    let name = ProcessName::new("api");
    let mut monitor = Monitor::fixture(vec![], Some(name.clone()));
    monitor.attach_parser(&name);
    monitor.feed_chosen(b"0\r\n1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\nhit");
    for c in "/hit".chars() {
        monitor.search_key(KeyCode::Char(c)).unwrap();
    }
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(Default::default(), Tab::Monitor);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let pos = Position::new(79, 3);
    for (hover, expand, label) in [
        (false, false, "@@@ 18 "),
        (true, false, "@@@ 18 "),
        (true, true, "@@@ 21 "),
    ] {
        let page = monitor.search.as_mut().unwrap();
        page.point(hover.then_some(pos));
        if expand {
            assert!(page.expand(pos));
        }
        draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).unwrap();
        let buf = terminal.backend().buffer();
        let text: String = (0..80).map(|x| buf[(x, 3)].symbol()).collect();
        assert!(text.starts_with(label) && text.ends_with('─'), "{text}");
        for x in 0..80 {
            assert_eq!(
                buf[(x, 3)].modifier.contains(Modifier::BOLD),
                hover,
                "column {x}"
            );
        }
    }
}

#[test]
fn seal_has_a_fixed_target_and_cyan_faces_on_every_page() {
    use ratatui::style::Modifier;
    let mut monitor = Monitor::fixture(vec![], None);
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(Default::default(), Tab::Dashboard);
    let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
    let x = 100 - theme::version_block().width() as u16 - 17;
    for (glyphs, open, lock) in [
        (&Glyphs::ASCII, "\u{25cb}", "\u{2298}"),
        (&Glyphs::NERD, "\u{f2fc}", "\u{f023}"),
    ] {
        monitor.glyphs = glyphs;
        for page in [Tab::Dashboard, Tab::Monitor, Tab::Logs, Tab::Setting] {
            session.active = page;
            for (sealed, icon, label) in
                [(true, lock, "Config sealed"), (false, open, "Config open")]
            {
                session.sealed = sealed;
                draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).unwrap();
                let rect = session.seal_hit.unwrap();
                assert_eq!(rect, ratatui::layout::Rect::new(x, 23, 17, 1));
                let buf = terminal.backend().buffer();
                let text: String = (x..rect.right()).map(|i| buf[(i, 23)].symbol()).collect();
                assert_eq!(text.trim(), format!("{icon} {label}"));
                assert_eq!(icon.width(), 1);
                for i in x + 1..x + 3 + label.len() as u16 {
                    let cell = &buf[(i, 23)];
                    assert_eq!(cell.fg, theme::working());
                    assert_eq!(cell.modifier.contains(Modifier::BOLD), i == x + 1);
                }
            }
        }
    }
}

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
    assert_eq!(bg(0, 0), theme::brand(), "the logo's block leads the strip");
    assert_eq!(
        bg(12, 0),
        theme::page(),
        "the strip past the block rides the page"
    );
    assert_eq!(bg(0, 1), theme::page(), "the horde rides the page");
    assert_eq!(bg(0, 2), theme::page(), "the top rule rides the page");
    assert_eq!(bg(0, 3), theme::panel(), "the body's top-left recesses");
    assert_eq!(
        bg(39, 9),
        theme::panel(),
        "the body's bottom-right recesses"
    );
    assert_eq!(bg(0, 10), theme::page(), "the bottom rule rides the page");
    assert_eq!(bg(0, 11), theme::page(), "the footer rides the page");
    let corner = theme::version_block().width() as u16;
    assert_eq!(
        bg(40 - corner, 11),
        theme::brand(),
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
    monitor.feed_chosen(b"hello\r\n");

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
        theme::panel(),
        "past the child's cols: the floor, not the wipe"
    );
    assert_eq!(
        bg(5, 27),
        theme::panel(),
        "past the child's rows: the floor, not the wipe"
    );
    assert_eq!(
        bg(99, 27),
        theme::panel(),
        "the body's far corner: the floor"
    );
    assert_eq!(
        bg(5, 4),
        theme::panel(),
        "the child's own default rides the floor inside the viewport too"
    );
}

/// THE VERSION CORNER'S BUDGET, through the real `draw`: the block
/// trails the footer row and NEVER yields — a leg that only fit by
/// borrowing the corner's cells drops first (`c rescan` at 80
/// columns), and rejoins on wider rows. The strip's logo leads the same law: the tabs'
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

    // At 80 columns the seal displaces rescan.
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
        row.contains("? hint") && row.contains("s shutdown") && row.contains("Config open"),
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
            .all(|(rect, _)| rect.x + rect.width <= 80 - corner - 17),
        "no footer target borrows the corner's cells"
    );

    // At 95 columns rescan returns before category.
    let backend = TestBackend::new(95, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");
    let buffer = terminal.backend().buffer();
    let row: String = (0..95)
        .map(|x| buffer[(x, 11)].symbol().to_string())
        .collect();
    assert!(
        row.contains("c rescan") && !row.contains("g category"),
        "the rescan leg returns: {row:?}"
    );
    let tail: String = (95 - corner..95)
        .map(|x| buffer[(x, 11)].symbol().to_string())
        .collect();
    assert_eq!(
        tail,
        concat!(" v", env!("CARGO_PKG_VERSION"), " "),
        "the corner never moves off the right edge"
    );

    // At 105 columns every claim fits.
    let backend = TestBackend::new(105, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");
    let buffer = terminal.backend().buffer();
    let row: String = (0..105)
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
                scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
            },
            pid: Some(7),
            uptime_ms: Some(1_000),
            restarts: 0,
            last_death: None,
            pinned: false,
            active_preset: None,
            default_pin_preset: crate::entity::PresetName::new("default"),
            default_dep_preset: crate::entity::PresetName::new("default"),
            presets: vec![crate::wire::PresetSummary {
                name: crate::entity::PresetName::new("default"),
                depends_on: Vec::new(),
                deferred: false,
            }],
            depends_on: Vec::new(),
            cyclic: Vec::new(),
            deferred: false,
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
            presets: vec![crate::wire::PresetSummary {
                name: crate::entity::PresetName::new("default"),
                depends_on: Vec::new(),
                deferred: false,
            }],
            depends_on: Vec::new(),
            cyclic: Vec::new(),
            deferred: false,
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
        // The monitor footer at 40 columns: the budget yields the
        // claims — ` q quit · tab procs · z freeze ` is 31 cells and
        // the hint's claim runs 40 against a 32-cell printable row.
        // The q leg sits at cells 1..7 whatever the budget cut
        // behind it. The bold is the question: which cells wear it.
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
                scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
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
                scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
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

    let mut monitor = Monitor::fixture(
        vec![summary()],
        Some(crate::entity::ProcessName::new("api")),
    );
    // A pane with a history: thirty verses spill rows above the
    // fixture's 24-row screen — the arrows' gate opens.
    monitor.attach_parser(&crate::entity::ProcessName::new("api"));
    let verses: Vec<String> = (1..=30).map(|i| format!("verse {i}")).collect();
    monitor.feed_chosen(verses.join("\r\n").as_bytes());

    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let mut session = Session::new(
        std::sync::Arc::new(parking_lot::Mutex::new(None)),
        Tab::Monitor,
    );

    // Wide enough for every leg: the verbs, the arrows' split, and
    // (once scrolled) the snap.
    let mut terminal = Terminal::new(TestBackend::new(92, 12)).expect("the test terminal");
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
            (40, 8, "'/'".to_owned()),
            (51, 1, "Up".to_owned()),
            (53, 1, "Down".to_owned()),
        ],
        "the arrows' group splits per key, the slash inert"
    );
    // The painted cells under the split: `↑` and `↓` their own
    // targets, the `/` between them inert.
    let buffer = terminal.backend().buffer();
    let cell = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    assert_eq!(cell(51, 10), "↑", "the Up target opens on its glyph");
    assert_eq!(cell(52, 10), "/", "the slash between the glyphs is inert");
    assert_eq!(cell(53, 10), "↓", "the Down target opens on its glyph");

    // Scrolled away: the snap joins — one whole-leg target.
    monitor.scroll_chosen(2);
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the redraw");
    let pane = named(&session);
    assert_eq!(
        pane.last(),
        Some(&(64, 6, "'G'".to_owned())),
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
        let edge = crate::tui::view::footer_printable(40);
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
        &[
            crate::wire::PresetSummary {
                name: PresetName::new("default"),
                depends_on: Vec::new(),
                deferred: false,
            },
            crate::wire::PresetSummary {
                name: PresetName::new("pool"),
                depends_on: Vec::new(),
                deferred: false,
            },
        ],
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
    // The diary retired: its toggle leg is gone with it — the
    // theme selector carries the toggleable face now.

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
        "the walk refu",
        "the note wins and walks the 13 remaining cells under a modal"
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
                scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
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
        let edge = crate::tui::view::footer_printable(40);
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
            &[
                crate::wire::PresetSummary {
                    name: PresetName::new("default"),
                    depends_on: Vec::new(),
                    deferred: false,
                },
                crate::wire::PresetSummary {
                    name: PresetName::new("pool"),
                    depends_on: Vec::new(),
                    deferred: false,
                },
            ],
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
