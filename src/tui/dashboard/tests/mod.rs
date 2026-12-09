//! The dashboard's tests: the membership predicate, the root rule,
//! the tree's nesting and centering, the category filter's seat (its
//! own tests file), the table's widget face (the
//! exact strings are the E2Es' needles' law), the breathing columns,
//! the rules' far-cap arithmetic, and the strip's click rects — the
//! whole model without a terminal.

use super::*;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Modifier;
use ratatui::widgets::Table;
use ratatui::widgets::TableState;

use crate::entity::CrashReason;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::wire::ProcessSummary;

use super::DashboardDriver;
use super::Half;
use super::Tab;
use super::render;
use super::tab_label;
use super::table_header;
use super::tree::Membership;
use super::tree::tree_rows;
use crate::wire::ProcessStats;
use crate::wire::StatsFrame;

mod columns;
mod filter;
mod rule;
mod sidebar;
mod threecol;
mod tree;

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
        default_pin_preset: PresetName::new("default"),
        default_dep_preset: PresetName::new("default"),
        presets: vec![PresetName::new("default"), PresetName::new("pool")],
        depends_on: Vec::new(),
        cwd: None,
    }
}

fn stats_row(name: &str, cpu: f32, memory: u64, read: u64, written: u64) -> ProcessStats {
    ProcessStats {
        name: ProcessName::new(name),
        pid: 1,
        cpu_percent: cpu,
        memory_bytes: memory,
        disk_read_bytes: read,
        disk_written_bytes: written,
    }
}

/// The table face decoded line by line — the exact strings are
/// the E2Es' needles' law, so they are read off the widget's own
/// layout (a `Table` over [`super::columns`], the header pinned),
/// not off the rows' `Display`. The rows built unmarked (no cursor,
/// no hover) over the summaries given, the columns' facts measured
/// as production measures them ([`super::column_facts`]).
fn table_screen(summaries: &[ProcessSummary], stats: &StatsFrame, width: u16) -> Vec<String> {
    let glyphs = &crate::cli::glyphs::Glyphs::ASCII;
    let catalog: Vec<&ProcessSummary> = summaries.iter().collect();
    let rows = table_rows(&catalog, stats, glyphs, None, None);
    let backend = TestBackend::new(width, rows.len() as u16 + 1);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            let (widest_name, widest_preset) = super::column_facts(summaries);
            let (air, widths) = super::columns(width, widest_name, widest_preset);
            let table = Table::new(rows, widths)
                .header(table_header())
                .column_spacing(air);
            frame.render_stateful_widget(table, frame.area(), &mut TableState::new());
        })
        .expect("the draw");
    screen(&terminal)
}

/// The whole test frame, decoded line by line.
fn screen(terminal: &Terminal<TestBackend>) -> Vec<String> {
    let area = terminal.backend().buffer().area;
    (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| terminal.backend().buffer()[(x, y)].symbol())
                .collect::<String>()
        })
        .collect()
}

/// The table's row model: the columns over their budgets — the
/// gutter first, the pin beside it, the name taking the ladder's
/// tail (9 cells at the E2Es' 80-column window: the catalog's names
/// sit within the floors, the surplus the remainder's alone; the
/// fixed budgets sum to 71) — and
/// `—` wherever the frame carries no row. The exact strings are the
/// E2Es' needles' law.
#[test]
fn the_table_row_joins_the_frame_by_name() {
    let mut api = summary("api", State::Alive);
    api.pid = Some(4211);
    api.uptime_ms = Some(5_000);
    api.restarts = 2;
    api.active_preset = Some(PresetName::new("default"));
    let idler = summary("idler", State::Idle);
    let corpse = summary("corpse", State::Crashed(CrashReason::Exited(Some(1))));

    let stats = StatsFrame {
        sampled_at_ms: 1,
        processes: vec![stats_row("api", 1.3, 5 * 1024 * 1024 + 300_000, 300_000, 0)],
    };

    let screen = table_screen(&[api, idler, corpse], &stats, 80);

    // THE JOINED ROW: telemetry where the frame carries it — the
    // disk cell the read/write pair, spaces dropped; the runs cell
    // the restarts plus the first run.
    assert_eq!(
        screen[1],
        "  api      defaultalive          4211   5s    3   1.3%  5.3 MiB  293.0KiB/0B    ",
        "gutter(1) pin(1) name(9) preset(7) state(15) pid(7) uptime(6) runs(4) cpu(6) memory(9) disk(14) end(1)"
    );
    // The idle process: `—` wherever nothing lives, `—` where the
    // frame carries no row — the pin cell blank, and the runs cell
    // the Idle's OWN exempt law: no run spent, no increment, the
    // bare 0.
    assert_eq!(
        screen[2],
        "  idler    —      idle           —      —     0   —     —        —              ",
    );
    // The corpse: no pid, no uptime, no telemetry — but its run
    // happened (it lived, then died): first run plus restarts.
    assert_eq!(
        screen[3],
        "  corpse   —      crashed        —      —     1   —     —        —              ",
    );
}

/// The header speaks the columns' names over the same budgets (the
/// widget pins it to the body's first row), so the columns never
/// shift between the header and the rows — the gutter and pin
/// columns headerless (mark columns speak no word).
#[test]
fn the_table_header_pins_the_columns() {
    let screen = table_screen(&[], &StatsFrame::unsampled(), 80);
    assert_eq!(
        screen[0],
        "  name     preset state          pid    uptimerunscpu   memory   disk           ",
    );
}

/// The state cell elides the crash reason — the ONE elision. The
/// degraded faces speak the terse words GLOBALLY now (`degraded
/// health` / `degraded deps`, [`crate::cli::status::state_text`]'s own
/// phrasing), so the cell delegates every other state verbatim: the
/// table invents no words of its own.
#[test]
fn the_state_cell_elides_the_reason() {
    assert_eq!(
        super::rows::state_cell(&State::Crashed(CrashReason::Exited(Some(1)))),
        "crashed"
    );
    // THE ONE VOCABULARY: both degraded faces, the same two phrases
    // every surface speaks.
    assert_eq!(
        super::rows::state_cell(&State::Degraded(crate::entity::DegradedReason::Check)),
        "degraded health",
        "the table's word IS the global word"
    );
    assert_eq!(
        super::rows::state_cell(&State::Degraded(crate::entity::DegradedReason::Dependency)),
        "degraded deps",
        "the table's word IS the global word"
    );
    assert_eq!(super::rows::state_cell(&State::DepsFailed), "deps-failed");
    assert_eq!(super::rows::state_cell(&State::Banished), "stopped");

    // THE CONVERGENCE SWEEP: the cell equals `state_text` on every
    // state except the single crashed elision — no fourth dialect,
    // the table and the status tree speaking one phrasing.
    let states = [
        State::Idle,
        State::Summoning,
        State::Rising,
        State::Alive,
        State::Degraded(crate::entity::DegradedReason::Check),
        State::Degraded(crate::entity::DegradedReason::Dependency),
        State::DepsFailed,
        State::RetryingDeps,
        State::Restarting,
        State::SwappingPreset(crate::entity::PresetName::new("default")),
        State::Banished,
        State::Dying,
    ];
    for state in states {
        assert_eq!(
            super::rows::state_cell(&state),
            crate::cli::status::state_text(state.clone()),
            "the cell speaks state_text's words: {state:?}"
        );
    }
}

/// The strip's labels: self-naming tabs, the aimed monitor's
/// name riding its label — `—` when the catalog aims at nothing.
#[test]
fn the_tab_labels_name_their_screens() {
    assert_eq!(tab_label(Tab::Dashboard, None), "[1] dashboard");
    assert_eq!(
        tab_label(Tab::Monitor, Some(&ProcessName::new("api"))),
        "[2] monitor: api"
    );
    assert_eq!(tab_label(Tab::Monitor, None), "[2] monitor: —");
}

/// The strip's spans and click rects: the LOGO leading (the brand
/// block's own cells, no click target), then the labels — the
/// active tab bold, the other dim, one hit rect per label — exactly
/// the cells the label spends, so a MouseDown routes by label, the
/// rects shifted by the logo's geometry (the render-time law).
#[test]
fn the_strip_highlights_the_active_tab_and_names_its_clicks() {
    let area = ratatui::layout::Rect {
        x: 0,
        y: 0,
        width: 80,
        height: 1,
    };
    let (spans, hits) = super::strip(Tab::Dashboard, Some(&ProcessName::new("api")), area);
    let text: Vec<String> = spans.iter().map(|span| span.to_string()).collect();
    assert_eq!(
        text.join(""),
        " NECROPROC  [1] dashboard · [2] monitor: api",
        "the logo leads, the two labels and their join follow"
    );
    assert_eq!(hits.len(), 2, "one click rect per label — the logo none");
    // The logo's span wears the inversion, letters bold; the active
    // tab's span carries BOLD; the other carries DIM.
    let logo = &spans[0];
    assert_eq!(logo.style.bg, Some(crate::tui::theme::BRAND));
    assert_eq!(logo.style.fg, Some(crate::tui::theme::PAGE));
    assert!(logo.style.add_modifier.contains(Modifier::BOLD));
    let active = &spans[2];
    assert!(active.style.add_modifier.contains(Modifier::BOLD));
    let inactive = &spans[4];
    assert!(inactive.style.add_modifier.contains(Modifier::DIM));
    // The hit rects sit where the labels sit: label 1 after the
    // logo's cells and the one cell of air, label 2 after the
    // three-cell join — the geometry the logo shifted.
    let lead = 1 + " NECROPROC ".width() as u16;
    assert_eq!(hits[0].0.x, lead);
    assert_eq!(hits[0].0.width, "[1] dashboard".width() as u16);
    assert_eq!(
        hits[1].0.x,
        lead + "[1] dashboard".width() as u16 + 3,
        "one space of air before the join, three cells of join"
    );
    assert_eq!(hits[1].1, Tab::Monitor);
}

/// The clamp law at the render: an offset stranded past the last
/// row settles to the honest window; the halves' geometry rides
/// back to the driver for the wheel's routing.
#[test]
fn the_render_clamps_the_scroll_and_reports_the_halves() {
    let mut api = summary("api", State::Alive);
    api.pid = Some(1);
    let world = [api];
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, Vec::new());
    driver.tree_scroll = 100;
    driver.table_scroll = 100;

    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let backend = TestBackend::new(80, 20);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
                &world,
                &StatsFrame::unsampled(),
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");

    // 20 rows: strip+horde are the window's chrome above this
    // area — here the halves split 10/10; the tree's single row
    // cannot scroll, the table's 2 cannot either.
    assert_eq!(driver.tree_scroll, 0);
    assert_eq!(driver.table_scroll, 0);
    assert!(driver.tree_area.height > 0, "the halves report back");
    assert!(driver.table_area.height > 0);
}

/// THE PIN'S FACE, PER SURFACE: the tree's row wears the suffix —
/// the thumbtack after one space of air, hugging the name, in the
/// CLI pin vocabulary's blue; the table's row carries the glyph in
/// its own first column, the name bare. An unpinned process wears
/// nothing anywhere.
#[test]
fn the_pinned_wear_the_pin_suffix_on_both_halves() {
    let mut pinned = summary("api", State::Alive);
    pinned.pinned = true;
    pinned.pid = Some(1);
    let unpinned = summary("postgres", State::Alive);
    let glyphs = &crate::cli::glyphs::Glyphs::ASCII;

    // THE TREE: the suffix hugs the NAME — before the fact chain
    // joins in, never stranded at the line's tail — and rides blue.
    let lines = tree_rows(
        &[pinned.clone(), unpinned.clone()],
        glyphs,
        0,
        None,
        Membership::Living,
    );
    let api_row = lines
        .iter()
        .find(|row| row.to_string().contains("api"))
        .expect("the pinned row");
    assert_eq!(
        api_row.to_string(),
        "● api * · alive · pid 1",
        "the ASCII pin suffixes the name, the chain after it: {api_row:?}"
    );
    let suffix = api_row.spans.get(3).expect("the suffix span");
    assert_eq!(
        suffix.style.fg,
        Some(ratatui::style::Color::Blue),
        "the pin rides the CLI pin vocabulary's blue"
    );
    let postgres = lines
        .iter()
        .find(|row| row.to_string().contains("postgres"))
        .expect("the unpinned row");
    assert!(
        !postgres.to_string().ends_with('*'),
        "the unpinned carries nothing: {postgres:?}"
    );

    // THE TABLE: the pin rides its own column, the GUTTER leading
    // the row before it (rendered through the widget — a `Row` has
    // no `Display` of its own), the name beside the pin bare — no
    // suffix anywhere on the row.
    let screen = table_screen(&[pinned, unpinned], &StatsFrame::unsampled(), 80);
    assert!(
        screen[1].starts_with(" *api"),
        "the blank gutter leads, the pin cell rides beside, the name \
         right behind it: {:?}",
        screen[1]
    );
    assert!(
        !screen[1][2..].contains('*'),
        "the name carries no suffix — the column is the pin's whole story: {:?}",
        screen[1]
    );
    assert!(
        !screen[2].contains('*'),
        "the unpinned row's pin cell is blank: {:?}",
        screen[2]
    );
}

/// THE COLUMNS BREATHE: beyond the fixed budgets and the floors,
/// the eleven gaps widen — one cell, then two, never more — and the
/// name spends the ladder's remainder. At the E2Es' 80 columns the
/// budget cannot afford air (the pins above stay tight); at 100 the
/// gaps ride one cell and the name grows to 18 (the catalog's facts
/// — a 3-cell name, a 7-cell preset — sit within the floors: the
/// remainder's alone).
#[test]
fn the_columns_breathe_when_the_width_affords_it() {
    let mut api = summary("api", State::Alive);
    api.pid = Some(4211);
    api.uptime_ms = Some(5_000);
    api.restarts = 2;
    api.active_preset = Some(PresetName::new("default"));

    let stats = StatsFrame {
        sampled_at_ms: 1,
        processes: vec![stats_row(
            "api",
            1.3,
            5 * 1024 * 1024 + 300_000,
            5 * 1024 * 1024 + 300_000,
            1_288_490_188,
        )],
    };
    let screen = table_screen(&[api], &stats, 100);
    assert_eq!(
        screen[1],
        "    api                default alive           4211    5s     3    1.3%   5.3 MiB   5.3MiB/1.2GiB   ",
        "gutter(1) 1-air pin(1) 1-air name(18) 1-air preset(7) 1-air state(15) 1-air pid(7) 1-air uptime(6) 1-air runs(4) 1-air cpu(6) 1-air memory(9) 1-air disk(14) 1-air end(1)",
    );
}

/// THE STRIPES: the body paints the panel's floor under everything —
/// the header, the gaps, the below-last-row glass — and the data rows
/// alternate the panel's stripe over it (even rows the stripe, odd
/// the floor). Only the buffer sees color; the vt100 E2Es are
/// text-only.
#[test]
fn the_table_rows_alternate_the_two_shades_over_the_base() {
    let world: [ProcessSummary; 3] = std::array::from_fn(|index| {
        let mut summary = summary(&format!("p{index:02}"), State::Alive);
        summary.pid = Some(index as u32 + 1);
        summary
    });
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, Vec::new());

    // 100 columns so the gaps ride two cells (the name 13): the gap
    // cells exist to be pinned.
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let backend = TestBackend::new(100, 20);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
                &world,
                &StatsFrame::unsampled(),
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");

    // The halves split 10/10: the table's top rule is row 10, its
    // header row 11, the three data rows 12..15 — the catalog fits,
    // no rows scroll in.
    let buffer = terminal.backend().buffer();
    let bg = |x: u16, y: u16| buffer[(x, y)].bg;
    assert_eq!(bg(0, 11), theme::PANEL, "the header rides the floor");
    assert_eq!(
        bg(0, 12),
        theme::PANEL_STRIPE,
        "the first row is the stripe"
    );
    assert_eq!(bg(0, 13), theme::PANEL, "the second row rides the floor");
    assert_eq!(
        bg(0, 14),
        theme::PANEL_STRIPE,
        "the third row is the stripe again"
    );
    assert_eq!(
        bg(0, 16),
        theme::PANEL,
        "the below-last-row glass is the floor"
    );
    assert_eq!(
        bg(12, 12),
        theme::PANEL_STRIPE,
        "the gap cell rides the row's stripe — the widget paints the \
         row's style across its whole strip, gaps included, so the \
         stripes read CONTINUOUS; the floor shows only where no row \
         sits"
    );
}

/// THE TARGETS SIT ON THE CELLS THE HINT PAINTS: the recorded rects
/// read back through the same buffer the draw painted — each target's
/// first cell is its key's glyph, the group's `/` joining the glyphs
/// stands between the rects and carries no target, the whole-leg
/// target opens on its key's own letter. An origin off by a cell is
/// a click on nothing — the rule's left slot starts behind `─══ `,
/// four cells of chrome, not three.
#[test]
fn the_table_rules_targets_sit_on_the_cells_the_hint_paints() {
    use crossterm::event::KeyCode;

    let world: [ProcessSummary; 3] = std::array::from_fn(|index| {
        let mut summary = summary(&format!("p{index:02}"), State::Alive);
        summary.pid = Some(index as u32 + 1);
        summary
    });
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, Vec::new());
    driver.focus = Half::Table;
    driver.table_selected = Some(0);

    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let backend = TestBackend::new(80, 20);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
                &world,
                &StatsFrame::unsampled(),
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");
    let _ = &sink;

    // The bottom rule is the frame's last row; the targets read back
    // against the very cells the rule painted.
    let buffer = terminal.backend().buffer();
    let rule_row = 19;
    let cell = |x: u16| buffer[(x, rule_row)].symbol().to_string();

    let table_hits: Vec<(u16, u16, String)> = hits
        .iter()
        .filter(|(_, hit)| hit.surface == crate::tui::hint::HintSurface::TableRule)
        .map(|(rect, hit)| {
            (
                rect.x,
                rect.width,
                match hit.key {
                    KeyCode::Up => "up".to_owned(),
                    KeyCode::Down => "down".to_owned(),
                    KeyCode::Enter => "enter".to_owned(),
                    other => format!("{other:?}"),
                },
            )
        })
        .collect();
    assert_eq!(
        table_hits,
        vec![
            (4, 1, "up".to_owned()),
            (6, 1, "down".to_owned()),
            (17, 10, "enter".to_owned()),
            (30, 13, "Char(' ')".to_owned()),
            (46, 5, "Char('p')".to_owned()),
            (54, 9, "Char('r')".to_owned()),
        ],
        "the slots' own map: the group split around the slash, the \
         single legs whole — the chrome is four cells (`─══ `), not \
         three"
    );
    // THE CELLS SPEAK: the glyphs under the group's targets, the
    // slash between them inert, the whole legs under their own
    // targets — the row verbs' legs seated behind the nav set, the
    // presets leg leading the pair (the monitor rule's own face).
    assert_eq!(cell(4), "↑", "the up glyph under its target");
    assert_eq!(cell(5), "/", "the slash joins the glyphs — no target");
    assert_eq!(cell(6), "↓", "the down glyph under its target");
    assert_eq!(cell(7), " ", "the label's air is nobody's target");
    let leg: String = (0..10).map(|offset| cell(17 + offset)).collect();
    assert_eq!(leg, "enter menu", "the whole leg under its target");
    let presets: String = (0..13).map(|offset| cell(30 + offset)).collect();
    assert_eq!(
        presets, "space presets",
        "the chooser's leg under its target"
    );
    let pin: String = (0..5).map(|offset| cell(46 + offset)).collect();
    assert_eq!(pin, "p pin", "the row verb's leg under its target");
    let restart: String = (0..9).map(|offset| cell(54 + offset)).collect();
    assert_eq!(restart, "r restart", "the gate's leg under its target");
}

/// THE MARKS, NOT A BACKDROP: the selected row keeps its stripe and
/// speaks the gutter's yellow `>` — no inverted bar (the chooser's
/// own doc) — and the render's clamp keeps a dangling cursor honest
/// (a shrunken catalog settles it on the last row; an empty catalog
/// has no cursor at all).
#[test]
fn the_selected_row_keeps_its_stripe_and_the_clamp_keeps_it_honest() {
    let world: [ProcessSummary; 3] = std::array::from_fn(|index| {
        let mut summary = summary(&format!("p{index:02}"), State::Alive);
        summary.pid = Some(index as u32 + 1);
        summary
    });
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, Vec::new());
    driver.table_selected = Some(0);

    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let backend = TestBackend::new(100, 20);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
                &world,
                &StatsFrame::unsampled(),
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");

    // The table's rows sit at 12..15: row 0 keeps its stripe whole —
    // the selection speaks the GUTTER's yellow `>` now, nothing
    // lits — and the others keep theirs.
    let buffer = terminal.backend().buffer();
    let bg = |x: u16, y: u16| buffer[(x, y)].bg;
    assert_eq!(
        bg(0, 12),
        theme::PANEL_STRIPE,
        "row 0 keeps its stripe — no inverted bar"
    );
    assert_eq!(bg(0, 13), theme::PANEL, "row 1 keeps its stripe");
    assert_eq!(
        bg(12, 12),
        theme::PANEL_STRIPE,
        "the gap rides the row's own stripe — the marks, not a band"
    );
    // The gutter cell: the yellow `>` leads the selected row (the
    // columns at 100: gutter at 0, the body at x 4..).
    let gutter = &buffer[(0, 12)];
    assert_eq!(gutter.symbol(), ">", "the selection's caret leads");
    assert_eq!(
        gutter.style().fg,
        Some(theme::CARET),
        "the caret speaks yellow"
    );
    assert_eq!(
        buffer[(4, 12)].symbol(),
        "p",
        "the name column opens right after the marks' air"
    );

    // The clamp: a cursor past the last row settles on it at the
    // render (the one site that always runs).
    driver.table_selected = Some(9);
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
                &world,
                &StatsFrame::unsampled(),
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");
    assert_eq!(
        driver.table_selected,
        Some(2),
        "the clamp settles on the last row"
    );

    // An empty catalog: no cursor at all.
    let empty: [ProcessSummary; 0] = [];
    driver.table_selected = Some(0);
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
                &empty,
                &StatsFrame::unsampled(),
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");
    assert_eq!(driver.table_selected, None, "no rows, no cursor");
}

/// THE HOVER'S MARKS: the hovered row speaks cyan at BOTH ends — the
/// gutter's `>` and the hover-end's `<` (the row's span read from
/// both ends at once) — and the hover wins the gutter when it lands
/// on the selected row (the chooser law); an unhovered row spends
/// blank bookends. The render's clamp reads the hover too: a
/// shrunken catalog settles the seat on the last row, an empty
/// catalog clears it.
#[test]
fn the_hover_marks_its_row_at_both_ends_and_wins_the_gutter() {
    let world: [ProcessSummary; 3] = std::array::from_fn(|index| {
        let mut summary = summary(&format!("p{index:02}"), State::Alive);
        summary.pid = Some(index as u32 + 1);
        summary
    });
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, Vec::new());
    driver.table_selected = Some(0);
    driver.hover = Some(1);

    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let backend = TestBackend::new(100, 20);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    let draw = |driver: &mut DashboardDriver,
                world: &[ProcessSummary],
                terminal: &mut Terminal<TestBackend>,
                sink: &mut crate::tui::hint::HintSink| {
        terminal
            .draw(|frame| {
                render(
                    frame,
                    frame.area(),
                    world,
                    &StatsFrame::unsampled(),
                    &crate::cli::glyphs::Glyphs::ASCII,
                    driver,
                    sink,
                )
            })
            .expect("the draw");
    };
    draw(&mut driver, &world, &mut terminal, &mut sink);
    let buffer = terminal.backend().buffer();

    // Row 1 (y 13): cyan at both ends. The columns at 100: the
    // gutter at x 0, the hover-end at x 99.
    let gutter = &buffer[(0, 13)];
    assert_eq!(gutter.symbol(), ">", "the hover's caret leads");
    assert_eq!(
        gutter.style().fg,
        Some(theme::WORKING),
        "the hover speaks cyan"
    );
    let end = &buffer[(99, 13)];
    assert_eq!(end.symbol(), "<", "the hover's tail closes");
    assert_eq!(
        end.style().fg,
        Some(theme::WORKING),
        "the tail speaks cyan too"
    );

    // Row 0 (y 12): selected but NOT hovered — the selection's
    // yellow stands, the tail stays blank.
    let gutter = &buffer[(0, 12)];
    assert_eq!(
        gutter.style().fg,
        Some(theme::CARET),
        "the unhovered selection keeps yellow"
    );
    assert_eq!(
        buffer[(99, 12)].symbol(),
        " ",
        "no tail where the hover isn't"
    );

    // THE COINCIDENCE: hover and selection on ONE row — the gutter
    // speaks cyan (hover wins, the chooser law).
    driver.hover = Some(0);
    draw(&mut driver, &world, &mut terminal, &mut sink);
    let buffer = terminal.backend().buffer();
    assert_eq!(
        buffer[(0, 12)].style().fg,
        Some(theme::WORKING),
        "hover wins the gutter when they coincide"
    );

    // THE CLAMP: a seat past the last row settles on it at the
    // render; an empty catalog clears the seat.
    driver.hover = Some(9);
    draw(&mut driver, &world, &mut terminal, &mut sink);
    assert_eq!(driver.hover, Some(2), "the clamp settles on the last row");
    let empty: [ProcessSummary; 0] = [];
    driver.hover = Some(0);
    draw(&mut driver, &empty, &mut terminal, &mut sink);
    assert_eq!(driver.hover, None, "no rows, no hover");
}

/// THE SEAT: the cursor drags the view — a step below the visible
/// window scrolls just enough to bring the row back (not to the
/// bottom — the minimal drag), a step above snaps the window to the
/// top.
#[test]
fn the_selection_drags_the_view() {
    let world: [ProcessSummary; 12] = std::array::from_fn(|index| {
        let mut summary = summary(&format!("p{index:02}"), State::Alive);
        summary.pid = Some(index as u32 + 1);
        summary
    });
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, Vec::new());
    driver.table_selected = Some(9);

    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let backend = TestBackend::new(100, 20);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
                &world,
                &StatsFrame::unsampled(),
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");

    // The halves split 10/10: the table's body (area − rule) is 9
    // tall, the header spends one — 7 data rows seat in the window.
    // A cursor at row 9 cannot sit in a window parked at 0: the
    // minimal drag is 9 + 1 − 7 = 3, the cursor on the window's
    // last row.
    assert_eq!(driver.table_scroll, 3, "the minimal drag seats the cursor");

    // A cursor above the window drags back to the top.
    driver.table_selected = Some(1);
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
                &world,
                &StatsFrame::unsampled(),
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");
    assert_eq!(driver.table_scroll, 1, "the window snapped to the top");
}

/// THE TABLE'S HIT-TEST: the rule and the header spent above the
/// glass, the scroll window converting the clicked strip to a
/// catalog index, the below-last-row glass clamping to the end — and
/// `None` off the glass entirely.
#[test]
fn the_table_hit_test_maps_the_click_to_the_catalog() {
    use super::table_hit;

    // The half's geometry (the render's write-back shape): rule at
    // 10, header at 11, the data rows 12..21, the bottom rule at 21.
    let area = ratatui::layout::Rect {
        x: 0,
        y: 10,
        width: 80,
        height: 12,
    };

    // THE GLASS: row 12 is the first data row — index 0 at scroll 0.
    assert_eq!(table_hit(area, 0, 5, 12, false), Some(0));
    assert_eq!(table_hit(area, 0, 5, 13, false), Some(1));

    // THE SCROLL WINDOW: the same strips resolve deeper into the
    // catalog once the view is scrolled (the render's offset is the
    // hit-test's base).
    assert_eq!(table_hit(area, 3, 8, 12, false), Some(3));
    assert_eq!(table_hit(area, 3, 8, 14, false), Some(5));

    // THE CLAMP: a click on the below-last-row glass seats the last
    // row (the cursor lands at the end, never past it) — with and
    // without scroll pushing the math over.
    assert_eq!(
        table_hit(area, 0, 5, 20, false),
        Some(4),
        "the glass clamps"
    );
    assert_eq!(
        table_hit(area, 3, 5, 12, false),
        Some(3),
        "the clamp caps the scroll too"
    );

    // THE CHROME: the top rule, the header, the bottom rule, and
    // everything off the half answer nothing.
    assert_eq!(table_hit(area, 0, 5, 10, false), None, "the top rule");
    assert_eq!(table_hit(area, 0, 5, 11, false), None, "the header");
    assert_eq!(table_hit(area, 0, 5, 21, false), None, "the bottom rule");
    assert_eq!(table_hit(area, 0, 5, 9, false), None, "above the half");
    assert_eq!(table_hit(area, 0, 5, 22, false), None, "below the half");

    // THE EMPTY CATALOG: nothing to seat anywhere.
    assert_eq!(table_hit(area, 0, 0, 13, false), None);

    // THE BARE BODY'S LAW (`necroproc tabular`): the header spends
    // the rect's first row alone — no top rule above, no bottom rule
    // inside (the footer lives outside the body) — so the glass is
    // the rect's second row through its last. Same rect, one row
    // earlier open, one row later closed.
    assert_eq!(
        table_hit(area, 0, 5, 11, true),
        Some(0),
        "the bare glass opens right under the header"
    );
    assert_eq!(
        table_hit(area, 0, 5, 21, true),
        Some(4),
        "the bare glass reaches the last row"
    );
    assert_eq!(
        table_hit(area, 0, 5, 10, true),
        None,
        "the header is chrome in the bare body too"
    );
    assert_eq!(
        table_hit(area, 0, 5, 22, true),
        None,
        "the footer's row is outside the bare body"
    );
    assert_eq!(
        table_hit(area, 2, 8, 13, true),
        Some(4),
        "the scroll window rides the bare glass the same"
    );

    // THE DEGENERATE HALF: a body too short for rule + header + one
    // row has no glass at all.
    let stub = ratatui::layout::Rect {
        x: 0,
        y: 10,
        width: 80,
        height: 2,
    };
    assert_eq!(table_hit(stub, 0, 5, 12, false), None);
}
