//! The view's tests: the footers' lines and targets, the wash,
//! the horde's indent, the truth under a modal, the hover's bold —
//! the whole chrome without a terminal.

/// The pins' footers: the real builders with a throwaway sink at
/// the origin — the text pins stand unchanged; the targets get
/// their own pins below.
#[allow(clippy::type_complexity)]
fn footer(
    crashed: usize,
    width: u16,
) -> (
    Line<'static>,
    Vec<(ratatui::layout::Rect, crate::tui::hint::HintHit)>,
) {
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::MonitorFooter,
        None,
        false,
        &mut hits,
    );
    let line = footer_line(crashed, width, 0, 0, &mut sink);
    (line, hits)
}

#[allow(clippy::type_complexity)]
fn dash_footer(
    crashed: usize,
    width: u16,
) -> (
    Line<'static>,
    Vec<(ratatui::layout::Rect, crate::tui::hint::HintHit)>,
) {
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::DashboardFooter,
        None,
        false,
        &mut hits,
    );
    let line = dashboard_footer_line(crashed, width, 0, 0, &mut sink);
    (line, hits)
}

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Modifier;

use super::DashboardDriver;
use super::Monitor;
use super::Session;
use super::Tab;
use super::dashboard_footer_line;
use super::draw;
use super::footer_line;
use super::theme;
use crate::cli::glyphs::Glyphs;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::tui::modal::ConfirmAction;
use crate::tui::modal::Kind;
use ratatui::text::Line;

/// The footers speak the hint template: the key spans WHITE, the
/// action spans dim — the split the TestBackend pins see (the
/// text is the E2E needles' law and carries no split).
#[test]
fn the_footers_wear_the_template_on_their_spans() {
    let footer = footer(0, 80).0;
    let key = footer
        .spans
        .iter()
        .find(|span| span.content == "q")
        .expect("the quit key speaks");
    assert_eq!(
        key.style.fg,
        Some(theme::KEY),
        "the key speaks the key white"
    );
    let action = footer
        .spans
        .iter()
        .find(|span| span.content.contains("quit"))
        .expect("the quit action speaks");
    assert!(
        action.style.fg.is_none() && action.style.add_modifier.contains(Modifier::DIM),
        "the action recedes dim"
    );
    let separator = footer
        .spans
        .iter()
        .find(|span| span.content == " · ")
        .expect("the separator speaks");
    assert!(separator.style.add_modifier.contains(Modifier::DIM));
}

/// The monitor page's footer: the GLOBAL chrome only — the
/// chosen process's own verbs live at the panel rule's left slot
/// now ([`process_hints`]' tests own their gates), `space
/// presets` with them (the dedup law: the footer does not repeat
/// the panel's words). `s shutdown` sits in the base (the goodbye
/// is global chrome) and `c rescan` the manual stroke beside it;
/// `R revive` joins only where corpses
/// exist, the budget yielding it (the row must hold the line it
/// makes).
#[test]
fn the_footer_without_a_chosen_process_speaks_only_the_always_set() {
    assert_eq!(
        footer(0, 80)
            .0
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect::<String>(),
        " q quit · tab procs · z freeze · L logs · s shutdown · c rescan · g category ",
    );
}

/// THE FOOTER'S TARGETS: the row's legs land in the session as
/// clickable rects — the whole-leg targets following the padded
/// row's own arithmetic (the leading air, the three-cell ` · `
/// between), each carrying its keybind. The vocabulary, pinned
/// per key-string.
#[test]
fn the_monitor_footer_records_each_legs_target() {
    let (_, hits) = footer(0, 80);
    let summary: Vec<(u16, u16, String)> = hits
        .iter()
        .map(|(rect, hit)| {
            (
                rect.x,
                rect.width,
                match hit.key {
                    crossterm::event::KeyCode::Char(ch) => format!("'{ch}'"),
                    crossterm::event::KeyCode::Tab => "tab".to_owned(),
                    other => format!("{other:?}"),
                },
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (1, 6, "'q'".to_owned()),
            (10, 9, "tab".to_owned()),
            (22, 8, "'z'".to_owned()),
            (33, 6, "'L'".to_owned()),
            (42, 10, "'s'".to_owned()),
            (55, 8, "'c'".to_owned()),
            (66, 10, "'g'".to_owned()),
        ],
        "air, leg, separator — the row's own map, every leg a \
         target whole"
    );
    // The heights are one row and the rects start at the origin
    // the draw passed (here the pins').
    assert!(
        hits.iter().all(|(rect, _)| rect.y == 0 && rect.height == 1),
        "the footer's targets are one row tall at the footer row"
    );
}

/// THE DASHBOARD FOOTER'S TARGETS: the row's legs land — the
/// focus leg THE FIRST GROUP (the `tab/←/→` word and arrows their
/// own cells, the slashes inert — the granularity law's three-key
/// group), the rest whole, each carrying its keybind through the
/// real dispatch.
#[test]
fn the_dashboard_footer_records_each_legs_target() {
    let (_, hits) = dash_footer(0, 80);
    let summary: Vec<(u16, u16, String)> = hits
        .iter()
        .map(|(rect, hit)| {
            (
                rect.x,
                rect.width,
                match hit.key {
                    crossterm::event::KeyCode::Char(ch) => format!("'{ch}'"),
                    crossterm::event::KeyCode::Tab => "tab".to_owned(),
                    other => format!("{other:?}"),
                },
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (1, 6, "'q'".to_owned()),
            (10, 3, "tab".to_owned()),
            (14, 1, "Left".to_owned()),
            (16, 1, "Right".to_owned()),
            (26, 6, "'L'".to_owned()),
            (35, 10, "'s'".to_owned()),
            (48, 8, "'c'".to_owned()),
        ],
        "the group splits per key, the rest a target whole"
    );
    // The heights are one row and the rects start at the origin
    // the draw passed (here the pins').
    assert!(
        hits.iter().all(|(rect, _)| rect.y == 0 && rect.height == 1),
        "the footer's targets are one row tall at the footer row"
    );
}

#[test]
fn the_footer_offers_the_batch_rite_where_crashes_exist_and_the_row_holds_it() {
    let text = |line: Line<'static>| -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    };
    // The census speaks — but the budget still governs: the full
    // line (base + the goodbye + the stroke + the dialog + the batch
    // leg) is 88 cells, so a 80-col row yields the batch leg whole
    // and the 88-col one holds it. An unadvertised-but-mapped verb
    // still works — `R` answers its keybind-table law even where the
    // row cannot carry its words.
    assert_eq!(
        text(footer(1, 88).0),
        " q quit · tab procs · R revive · z freeze · L logs · s shutdown · c rescan · g category ",
        "the widest row holds the batch leg"
    );
    // No census, no batch leg — the dialog's leg rides the base.
    assert_eq!(
        text(footer(0, 80).0),
        " q quit · tab procs · z freeze · L logs · s shutdown · c rescan · g category ",
    );
    // THE BUDGET LAW, ALL FOUR CLAIMS: the base row is 40 cells,
    // with `s shutdown` 53 — a 52-col row yields the goodbye whole,
    // the 53-col one holds it. The manual stroke is the cheaper
    // claim (51 cells) — at 52 it HOLDS where the goodbye yielded.
    // The dialog's claim rides third (64 cells) — at 64 it holds
    // where the stroke held, at 77 the full base. The batch line
    // with everything aboard is 88 cells — a 87-col row yields R
    // (the permanent claims are the scarcer seats), the 88-col row
    // holds all of it.
    assert_eq!(
        text(footer(0, 52).0),
        " q quit · tab procs · z freeze · L logs · c rescan ",
        "the goodbye yields; the cheaper stroke holds"
    );
    assert_eq!(
        text(footer(0, 53).0),
        " q quit · tab procs · z freeze · L logs · s shutdown ",
        "the wider row holds the goodbye"
    );
    assert_eq!(
        text(footer(1, 63).0),
        " q quit · tab procs · z freeze · L logs · s shutdown ",
        "the batch leg yields before the permanent claims"
    );
    assert_eq!(
        text(footer(1, 64).0),
        " q quit · tab procs · z freeze · L logs · s shutdown · c rescan ",
        "the wider row holds the goodbye and the stroke"
    );
    assert_eq!(
        text(footer(1, 75).0),
        " q quit · tab procs · R revive · z freeze · L logs · s shutdown · c rescan ",
        "the batch leg takes the row the dialog cannot"
    );
    assert_eq!(
        text(footer(0, 77).0),
        " q quit · tab procs · z freeze · L logs · s shutdown · c rescan · g category ",
        "the widest base holds the goodbye, the stroke, and the dialog"
    );
    assert_eq!(
        text(footer(1, 76).0),
        " q quit · tab procs · R revive · z freeze · L logs · s shutdown · c rescan ",
        "the dialog yields at 76; the batch leg takes its seat"
    );
    // The narrow surprise, pinned: below the goodbye's own
    // boundary the batch check runs against the SHORTER row — the
    // goodbye yields, the stroke (51 cells) holds the row, and the
    // batch leg (62 cells against that) yields after it.
    assert_eq!(
        text(footer(1, 52).0),
        " q quit · tab procs · z freeze · L logs · c rescan ",
        "at 52 the goodbye yields, the stroke holds, the batch yields"
    );
}

/// The dashboard's footer: its navigation and the global chrome —
/// ONE line on both halves (the table's rule carries the halves'
/// differences under their own gates; the footer doesn't repeat
/// the rule's words — the dedup law). `R revive` rides the census
/// with the budget's law (the batch rite is daemon-wide, no
/// selection needed). The freeze is NOT here: the dashboard has
/// nothing to freeze (`z` holds still on the monitor only), and
/// the monitor's chosen verbs stay unadvertised (the keybind-table
/// law — the dashboard shows no pane to act on).
#[test]
fn the_dashboard_footer_speaks_its_set() {
    let text = |line: Line<'static>| -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    };
    // One line on both halves — the focus split lives at the
    // table's rule now.
    assert_eq!(
        text(dash_footer(0, 80).0),
        " q quit · tab/←/→ focus · L logs · s shutdown · c rescan "
    );
    // The census speaks; the row holds the leg at any working
    // width — the full batch line is 68 cells.
    assert_eq!(
        text(dash_footer(1, 80).0),
        " q quit · tab/←/→ focus · R revive · L logs · s shutdown · c rescan "
    );
    // THE BUDGET LAW, ALL THREE CLAIMS: the base row is 33 cells,
    // with `s shutdown` 46 — a 45-col row yields the goodbye whole,
    // the 46-col one holds it. The manual stroke is the cheaper
    // claim (44 cells) — at 45 it HOLDS where the goodbye yielded.
    // The batch line with everything aboard is 68 cells — a 67-col
    // row yields R (the permanent claims are the scarcer seats),
    // the 68-col row holds all of it.
    assert_eq!(
        text(dash_footer(0, 45).0),
        " q quit · tab/←/→ focus · L logs · c rescan ",
        "the goodbye yields; the cheaper stroke holds"
    );
    assert_eq!(
        text(dash_footer(0, 46).0),
        " q quit · tab/←/→ focus · L logs · s shutdown ",
        "the wider row holds the goodbye"
    );
    assert_eq!(
        text(dash_footer(1, 56).0),
        " q quit · tab/←/→ focus · L logs · s shutdown ",
        "the batch leg yields before the permanent claims"
    );
    assert_eq!(
        text(dash_footer(1, 57).0),
        " q quit · tab/←/→ focus · L logs · s shutdown · c rescan ",
        "the wider row holds the goodbye and the stroke"
    );
    assert_eq!(
        text(dash_footer(1, 68).0),
        " q quit · tab/←/→ focus · R revive · L logs · s shutdown · c rescan ",
        "the widest row holds all of it"
    );
    // The narrow surprise, pinned: below the goodbye's own
    // boundary the batch check runs against the SHORTER row — the
    // goodbye yields, the stroke (44 cells) holds the row, and the
    // batch leg (55 cells against that) yields after it.
    assert_eq!(
        text(dash_footer(1, 45).0),
        " q quit · tab/←/→ focus · L logs · c rescan ",
        "at 45 the goodbye yields, the stroke holds, the batch yields"
    );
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

    // 12 rows: 0 the strip, 1 the horde, 2 the top rule, 3..10
    // the body (no screen — the bare floor), 10 the bottom rule,
    // 11 the footer.
    let buffer = terminal.backend().buffer();
    let bg = |x: u16, y: u16| buffer[(x, y)].bg;
    assert_eq!(bg(0, 0), theme::PAGE, "the strip rides the page");
    assert_eq!(bg(0, 1), theme::PAGE, "the horde rides the page");
    assert_eq!(bg(0, 2), theme::PAGE, "the top rule rides the page");
    assert_eq!(bg(0, 3), theme::PANEL, "the body's top-left recesses");
    assert_eq!(bg(39, 9), theme::PANEL, "the body's bottom-right recesses");
    assert_eq!(bg(0, 10), theme::PAGE, "the bottom rule rides the page");
    assert_eq!(bg(0, 11), theme::PAGE, "the footer rides the page");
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
        // `s shutdown` — ` q quit · tab procs · z freeze · L logs `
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

/// THE FOOTER'S TRUTH UNDER A MODAL, pinned per kind through the
/// real `draw`: a modal owns the keyboard, so the row advertises
/// only what still answers — the toggleable kinds keep their own
/// closing key's leg (`tab procs`, `space presets`, `L logs`),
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

    // One draw per kind; the footer's trimmed row is the pin.
    fn footer_of(
        kind: Kind,
        terminal: &mut ratatui::Terminal<TestBackend>,
        monitor: &mut Monitor,
        dashboard: &mut DashboardDriver,
        session: &mut Session,
    ) -> String {
        session.modal = Some(kind);
        draw(terminal, monitor, dashboard, session).expect("the draw");
        let buffer = terminal.backend().buffer();
        (0..40)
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
        "L logs",
        "the diary's own leg"
    );

    // The non-toggleable three blank the row whole — nothing the
    // footer names answers while they own the keys.
    let menu = Kind::menu(&summary(), 4);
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
    // are the pins.
    fn rows_of(
        terminal: &mut ratatui::Terminal<TestBackend>,
        monitor: &mut Monitor,
        dashboard: &mut DashboardDriver,
        session: &mut Session,
    ) -> (String, String) {
        draw(terminal, monitor, dashboard, session).expect("the draw");
        let buffer = terminal.backend().buffer();
        let row = |y: u16| (0..40).map(|x| buffer[(x, y)].symbol()).collect::<String>();
        (row(10), row(11))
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
