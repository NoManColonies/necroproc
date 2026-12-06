//! The dashboard's tests: the membership predicate, the root rule,
//! the tree's nesting and centering, the table's widget face (the
//! exact strings are the E2Es' needles' law), the breathing columns,
//! the rules' far-cap arithmetic, and the strip's click rects — the
//! whole model without a terminal.

use super::*;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Modifier;
use ratatui::widgets::Row;
use ratatui::widgets::Table;
use ratatui::widgets::TableState;

use crate::entity::CrashReason;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::wire::ProcessSummary;

use super::DashboardDriver;
use super::Tab;
use super::is_member;
use super::member_roots;
use super::render;
use super::tab_label;
use super::table_header;
use super::table_row;
use super::tree_rows;
use crate::wire::ProcessStats;
use crate::wire::StatsFrame;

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
        presets: vec![PresetName::new("default")],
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

/// The membership predicate: the never-summoned and the
/// laid-to-rest are out; the corpses show (they are revivable);
/// every live and transit state is in.
#[test]
fn the_tree_is_the_living_story() {
    assert!(!is_member(&State::Idle), "Idle is out");
    assert!(!is_member(&State::Banished), "Banished is out");
    assert!(is_member(&State::Alive));
    assert!(is_member(&State::Degraded));
    assert!(
        is_member(&State::Crashed(CrashReason::Exited(Some(1)))),
        "the corpse shows — it is revivable"
    );
    assert!(is_member(&State::DepsFailed), "the held deps show");
    assert!(is_member(&State::RetryingDeps));
    assert!(is_member(&State::Summoning));
    assert!(is_member(&State::Restarting));
}

/// The root rule: a member nested under another MEMBER is not
/// repeated as a root; a member whose only parent is EXCLUDED
/// stands as a root of its own.
#[test]
fn a_nested_member_is_never_a_root() {
    let mut api = summary("api", State::Alive);
    api.depends_on = vec![ProcessName::new("postgres")];
    let postgres = summary("postgres", State::Alive);
    let mut orphan = summary("orphan", State::Alive);
    orphan.depends_on = vec![ProcessName::new("idler")];
    let idler = summary("idler", State::Idle);
    let world = [api, postgres, orphan, idler];

    let roots: Vec<String> = member_roots(&world)
        .into_iter()
        .map(|root| root.name.to_string())
        .collect();
    assert_eq!(
        roots,
        vec![String::from("api"), String::from("orphan")],
        "postgres nests under api; idler is excluded so orphan's dep claims nothing"
    );
}

/// The tree: the closure nests beneath each root, children sorted
/// by name, every member exactly once, the excluded never — and
/// the rows are the dialog's own face, pid-less where the truth
/// has no pid.
#[test]
fn the_tree_nests_each_member_exactly_once() {
    let mut api = summary("api", State::Alive);
    api.pid = Some(4211);
    api.active_preset = Some(PresetName::new("default"));
    api.depends_on = vec![ProcessName::new("postgres"), ProcessName::new("queue")];
    let mut postgres = summary("postgres", State::Alive);
    postgres.pid = Some(77);
    let mut queue = summary("queue", State::Alive);
    queue.pid = Some(9);
    let corpse = summary("corpse", State::Crashed(CrashReason::Exited(Some(1))));
    let idler = summary("idler", State::Idle);
    let rested = summary("rested", State::Banished);
    // The daemon's own order: name-sorted.
    let world = [api, corpse, idler, postgres, queue, rested];

    let lines = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0);
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("● api · preset default · alive · pid 4211"),
            String::from("  ● postgres · alive · pid 77"),
            String::from("  ● queue · alive · pid 9"),
            String::from("◉ corpse · crashed — exited (code 1)"),
        ],
        "roots in name order, the closure nested, each member exactly once"
    );
}

/// The tree's in-flight rows throb on the driver's counter — the
/// resting hollow at even ticks, the beating fisheye at odd — while
/// the settled rows never move (their faces are fixed glyphs).
#[test]
fn the_tree_throbs_only_the_in_flight_rows() {
    let mut rising = summary("worker", State::Rising);
    rising.pid = Some(5);
    let mut alive = summary("api", State::Alive);
    alive.pid = Some(1);
    let world = [rising, alive];
    let glyphs = &crate::cli::glyphs::Glyphs::ASCII;

    let at_rest = tree_rows(&world, glyphs, 0);
    let at_beat = tree_rows(&world, glyphs, 1);
    let text = |lines: &[ratatui::text::Line<'static>]| -> Vec<String> {
        lines.iter().map(|line| line.to_string()).collect()
    };
    assert_eq!(
        text(&at_rest),
        vec![
            String::from("○ worker · rising · pid 5"),
            String::from("● api · alive · pid 1"),
        ],
        "the resting frame opens the beat"
    );
    assert_eq!(
        text(&at_beat),
        vec![
            String::from("◉ worker · rising · pid 5"),
            String::from("● api · alive · pid 1"),
        ],
        "one pulse flips the in-flight row alone"
    );
}

/// The table face decoded line by line — the exact strings are
/// the E2Es' needles' law, so they are read off the widget's own
/// layout (a `Table` over [`super::columns`], the header pinned),
/// not off the rows' `Display`.
fn table_screen(rows: Vec<Row<'static>>, width: u16) -> Vec<String> {
    let backend = TestBackend::new(width, rows.len() as u16 + 1);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            let (air, widths) = super::columns(width);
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
/// name taking the slack (8 cells at the E2Es' 80-column window;
/// the fixed budgets sum to 72) — and `—` wherever the frame
/// carries no row. The exact strings are the E2Es' needles' law.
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
        net_up_bps: 0,
        net_down_bps: 0,
    };

    let glyphs = &crate::cli::glyphs::Glyphs::ASCII;
    let rows = vec![
        table_row(&api, stats.processes.first(), glyphs),
        table_row(&idler, None, glyphs),
        table_row(&corpse, None, glyphs),
    ];
    let screen = table_screen(rows, 80);

    // THE JOINED ROW: telemetry where the frame carries it — the
    // disk cell the read/write pair, spaces dropped.
    assert_eq!(
        screen[1],
        "api     defaultalive          4211   5s    2       1.3%  5.3 MiB  293.0KiB/0B   ",
        "name(8) preset(7) state(15) pid(7) uptime(6) restarts(8) cpu(6) memory(9) disk(14)"
    );
    // The idle process: `—` wherever nothing lives, `—` where the
    // frame carries no row.
    assert_eq!(
        screen[2],
        "idler   —      idle           —      —     0       —     —        —             ",
    );
    // The corpse: no pid, no uptime, no telemetry — but its
    // restarts count stands.
    assert_eq!(
        screen[3],
        "corpse  —      crashed        —      —     0       —     —        —             ",
    );
}

/// The header speaks the columns' names over the same budgets (the
/// widget pins it to the body's first row), so the columns never
/// shift between the header and the rows.
#[test]
fn the_table_header_pins_the_columns() {
    let screen = table_screen(Vec::new(), 80);
    assert_eq!(
        screen[0],
        "name    preset state          pid    uptimerestartscpu   memory   disk          ",
    );
}

/// The state cell elides the crash reason — the column's budget
/// holds every state word whole.
#[test]
fn the_state_cell_elides_the_reason() {
    assert_eq!(
        super::state_cell(&State::Crashed(CrashReason::Exited(Some(1)))),
        "crashed"
    );
    assert_eq!(super::state_cell(&State::DepsFailed), "deps-failed");
    assert_eq!(super::state_cell(&State::Banished), "stopped");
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

/// The strip's spans and click rects: the active tab bold, the
/// other dim, one hit rect per label — exactly the cells the
/// label spends, so a MouseDown routes by label.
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
        " [1] dashboard · [2] monitor: api",
        "the strip is the two labels and their join"
    );
    assert_eq!(hits.len(), 2, "one click rect per label");
    // The active tab's span carries BOLD; the other carries DIM.
    let active = &spans[1];
    assert!(active.style.add_modifier.contains(Modifier::BOLD));
    let inactive = &spans[3];
    assert!(inactive.style.add_modifier.contains(Modifier::DIM));
    // The hit rects sit where the labels sit: label 1 right after
    // the leading space, label 2 after the three-cell join.
    assert_eq!(hits[0].0.x, 1);
    assert_eq!(hits[0].0.width, "[1] dashboard".width() as u16);
    assert_eq!(
        hits[1].0.x,
        1 + "[1] dashboard".width() as u16 + 3,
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
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world);
    driver.tree_scroll = 100;
    driver.table_scroll = 100;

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

/// THE CENTERING: the tree block centers in its half — every row
/// carrying the same left pad, measured against the widest row of
/// ALL rows (the nesting's left edge stays a left edge) — while
/// the table keeps its own left edge.
#[test]
fn the_tree_centers_its_block_in_the_half() {
    let mut api = summary("api", State::Alive);
    api.pid = Some(1);
    let mut widescreen = summary("a-long-named-process", State::Alive);
    widescreen.pid = Some(2);
    let world = [api, widescreen];
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world);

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
            )
        })
        .expect("the draw");

    // The expected pad: the block's width is the widest row's.
    let rows = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0);
    let block = rows.iter().map(|row| row.width()).max().unwrap_or(0) as u16;
    let pad = ((80 - block) / 2) as usize;
    assert!(pad > 0, "the world is narrow enough to need centering");

    // The halves split 10/10: the tree's top rule is row 0, its
    // body rows 1..9 (eight rows). Two tree rows fit — THE
    // VERTICAL AIR opens three blank rows under the rule, and the
    // block floats mid-panel. Every body row carries the SAME pad.
    let screen = screen(&terminal);
    let lead = |line: &str| line.len() - line.trim_start().len();
    assert!(
        screen[1].trim().is_empty() && screen[2].trim().is_empty() && screen[3].trim().is_empty(),
        "the fitting tree floats: the body opens with the vertical air: {:?}",
        screen[1]
    );
    assert_eq!(
        lead(&screen[4]),
        pad,
        "the short row carries the block's pad"
    );
    assert_eq!(
        lead(&screen[5]),
        pad,
        "the widest row carries the same pad — one block, one left edge"
    );
    // And the table keeps its own left edge: its header (row 11,
    // under its top rule at row 10) starts at column 0.
    assert_eq!(lead(&screen[11]), 0, "the table is not centered");
}

/// THE PIN'S SUFFIX: a pinned process's name wears the palette's
/// thumbtack after one space of air — the tree's rows AND the
/// table's name cell — in the CLI pin vocabulary's blue; an
/// unpinned name carries nothing.
#[test]
fn the_pinned_wear_the_pin_suffix_on_both_halves() {
    let mut pinned = summary("api", State::Alive);
    pinned.pinned = true;
    pinned.pid = Some(1);
    let unpinned = summary("postgres", State::Alive);
    let glyphs = &crate::cli::glyphs::Glyphs::ASCII;

    // THE TREE: the suffix hugs the NAME — before the fact chain
    // joins in, never stranded at the line's tail — and rides blue.
    let lines = tree_rows(&[pinned.clone(), unpinned.clone()], glyphs, 0);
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

    // THE TABLE: the name cell suffixes too (rendered through the
    // widget — a `Row` has no `Display` of its own).
    let rows = vec![
        table_row(&pinned, None, glyphs),
        table_row(&unpinned, None, glyphs),
    ];
    let screen = table_screen(rows, 80);
    assert!(
        screen[1].contains("api *"),
        "the table's name cell wears the suffix: {:?}",
        screen[1]
    );
    assert!(
        !screen[2].contains('*'),
        "the unpinned table name carries nothing: {:?}",
        screen[2]
    );
}

/// THE RULES REACH THE FAR CAP: the composed grammar spends six
/// cells of chrome around its information, so the `═` body runs
/// exactly to the width and the trailing `─` cap lands on the last
/// column — never clipped off the edge. The scrolled half's
/// needle hugs that same far cap.
#[test]
fn the_rules_reach_the_far_cap() {
    let world: [ProcessSummary; 10] = std::array::from_fn(|index| {
        let mut summary = summary(&format!("p{index:02}"), State::Alive);
        summary.pid = Some(index as u32 + 1);
        summary
    });
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world);
    driver.tree_scroll = 5;
    // THE LINK IN THE RULE: a frame carrying real rates — the rule's
    // facts are the humanized rate face's law too.
    let stats = StatsFrame {
        sampled_at_ms: 1,
        processes: Vec::new(),
        net_up_bps: 340,
        net_down_bps: 1200,
    };

    let backend = TestBackend::new(80, 20);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
                &world,
                &stats,
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
            )
        })
        .expect("the draw");
    let screen = screen(&terminal);

    // Ten roots in an eight-row body: the clamp settles the
    // offset at 2 and the bottom rule grows the needle.
    assert_eq!(driver.tree_scroll, 2, "the clamp held");
    assert!(
        screen[0].ends_with('─'),
        "the tree's top rule reaches the far cap: {:?}",
        screen[0]
    );
    assert!(
        screen[9].ends_with(" ↑ 2 ══─"),
        "the needle hugs the right cap: {:?}",
        screen[9]
    );
    assert!(
        screen[10].contains("net ↓ 1.2 KiB/s ↑ 340 B/s"),
        "the table's rule carries the daemon-wide link: {:?}",
        screen[10]
    );
    assert!(
        screen[10].ends_with('─'),
        "the table's top rule still reaches the far cap: {:?}",
        screen[10]
    );
    assert!(
        screen[19].ends_with("══─"),
        "the needle-less bottom rule closes at the far cap: {:?}",
        screen[19]
    );
}

/// THE NET RULE'S GATE, PER STATE: every at-rest world hides the
/// link facts — idle, banished, crashed, deps-failed, and the empty
/// catalog vacuously; any runner or walker shows them — alive,
/// degraded, each of the six `*-ing` states — and one runner among
/// corpses keeps the facts showing.
#[test]
fn the_net_facts_gate_on_the_horde_running() {
    for state in [
        State::Idle,
        State::Banished,
        State::Crashed(CrashReason::LostDependency),
        State::DepsFailed,
    ] {
        let label = format!("{state:?}");
        assert!(
            !net_running(&[summary("web", state)]),
            "{label} rests — the facts hide"
        );
    }
    assert!(!net_running(&[]), "the empty catalog hides vacuously");
    assert!(net_running(&[summary("web", State::Alive)]));
    assert!(net_running(&[summary("web", State::Degraded)]));
    for state in [
        State::Summoning,
        State::Rising,
        State::RetryingDeps,
        State::Restarting,
        State::SwappingPreset(PresetName::new("default")),
        State::Dying,
    ] {
        let label = format!("{state:?}");
        assert!(
            net_running(&[summary("web", state)]),
            "{label} walks — the facts show"
        );
    }
    assert!(net_running(&[
        summary("api", State::Crashed(CrashReason::LostDependency)),
        summary("web", State::Alive),
    ]));
    assert!(!net_running(&[
        summary("api", State::Crashed(CrashReason::LostDependency)),
        summary("web", State::Banished),
    ]));
}

/// THE GATE'S RENDER FACE: an all-at-rest world renders the table's
/// rule TITLE-ONLY — no net facts, the line still reaching the far
/// cap — and the same frame with one runner restores today's face
/// (the shown face's own pin is the far-cap test above; the E2E
/// fixtures run alive, so their net needles stand untouched).
#[test]
fn the_table_rule_hides_the_net_facts_while_the_horde_rests() {
    let world: [ProcessSummary; 3] =
        std::array::from_fn(|index| summary(&format!("p{index:02}"), State::Idle));
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world);
    // Real rates in the frame — the gate hides the DISPLAY, the
    // sampling never stops.
    let stats = StatsFrame {
        sampled_at_ms: 1,
        processes: Vec::new(),
        net_up_bps: 340,
        net_down_bps: 1200,
    };

    let backend = TestBackend::new(80, 20);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
                &world,
                &stats,
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
            )
        })
        .expect("the draw");
    let resting = screen(&terminal);
    assert!(
        !resting[10].contains("net ↓"),
        "the resting horde hides the link: {:?}",
        resting[10]
    );
    assert!(
        resting[10].contains("══  processes  ══"),
        "the rule is title-only: {:?}",
        resting[10]
    );
    assert!(
        resting[10].ends_with('─'),
        "the title-only rule still reaches the far cap: {:?}",
        resting[10]
    );

    // One runner — the same frame, the rates unchanged — and the
    // facts return.
    let world = vec![summary("web", State::Alive)];
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world);
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
                &world,
                &stats,
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
            )
        })
        .expect("the draw");
    let running = screen(&terminal);
    assert!(
        running[10].contains("net ↓ 1.2 KiB/s ↑ 340 B/s"),
        "one runner restores the facts — the frame's rates unchanged: {:?}",
        running[10]
    );
}

/// THE COLUMNS BREATHE: beyond the fixed budgets and the name's
/// floor, the eight gaps widen — one cell, then two, never more —
/// and the name spends the rest of the slack. At the E2Es' 80
/// columns the budget cannot afford air (the pins above stay
/// tight); at 100 the gaps ride two cells and the name grows to
/// 15.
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
        net_up_bps: 0,
        net_down_bps: 0,
    };
    let screen = table_screen(
        vec![table_row(
            &api,
            stats.processes.first(),
            &crate::cli::glyphs::Glyphs::ASCII,
        )],
        100,
    );
    assert_eq!(
        screen[1],
        "api           default  alive            4211     5s      2         1.3%    5.3 MiB    5.3MiB/1.2GiB ",
        "name(12) 2-air preset(7) 2-air state(15) 2-air pid(7) 2-air uptime(6) 2-air restarts(8) 2-air cpu(6) 2-air memory(9) 2-air disk(14)",
    );
}

/// THE STRIPES: the body paints the base 234 under everything — the
/// header, the gaps, the below-last-row glass — and the data rows
/// alternate 236 over it (even rows the stripe, odd the base). Only
/// the buffer sees color; the vt100 E2Es are text-only.
#[test]
fn the_table_rows_alternate_the_two_shades_over_the_base() {
    let world: [ProcessSummary; 3] = std::array::from_fn(|index| {
        let mut summary = summary(&format!("p{index:02}"), State::Alive);
        summary.pid = Some(index as u32 + 1);
        summary
    });
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world);

    // 100 columns so the gaps ride two cells (the name 15): the gap
    // cells exist to be pinned.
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
            )
        })
        .expect("the draw");

    // The halves split 10/10: the table's top rule is row 10, its
    // header row 11, the three data rows 12..15 — the catalog fits,
    // no rows scroll in.
    let buffer = terminal.backend().buffer();
    let bg = |x: u16, y: u16| buffer[(x, y)].bg;
    assert_eq!(bg(0, 11), super::SHADE_BASE, "the header rides the base");
    assert_eq!(
        bg(0, 12),
        super::SHADE_STRIPE,
        "the first row is the stripe"
    );
    assert_eq!(
        bg(0, 13),
        super::SHADE_BASE,
        "the second row rides the base"
    );
    assert_eq!(
        bg(0, 14),
        super::SHADE_STRIPE,
        "the third row is the stripe again"
    );
    assert_eq!(
        bg(0, 16),
        super::SHADE_BASE,
        "the below-last-row glass is the base"
    );
    assert_eq!(
        bg(12, 12),
        super::SHADE_STRIPE,
        "the gap cell rides the row's stripe — the widget paints the \
         row's style across its whole strip, gaps included, so the \
         stripes read CONTINUOUS; the base shows only where no row sits"
    );
}

/// THE SELECTION WINS: the highlighted row paints its own shade over
/// whatever stripe it lands on — a Row style covers the full strip,
/// gaps included — and the render's clamp keeps a dangling cursor
/// honest (a shrunken catalog settles it on the last row; an empty
/// catalog has no cursor at all).
#[test]
fn the_selected_row_paints_its_shade_and_the_clamp_keeps_it_honest() {
    let world: [ProcessSummary; 3] = std::array::from_fn(|index| {
        let mut summary = summary(&format!("p{index:02}"), State::Alive);
        summary.pid = Some(index as u32 + 1);
        summary
    });
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world);
    driver.table_selected = Some(0);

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
            )
        })
        .expect("the draw");

    // The table's rows sit at 12..15: row 0 was the stripe — the
    // selection's shade covers it now, gaps included; the others
    // keep their stripes.
    let buffer = terminal.backend().buffer();
    let bg = |x: u16, y: u16| buffer[(x, y)].bg;
    assert_eq!(
        bg(0, 12),
        super::SHADE_SELECT,
        "row 0's stripe yields to the selection"
    );
    assert_eq!(bg(0, 13), super::SHADE_BASE, "row 1 keeps its stripe");
    assert_eq!(
        bg(12, 12),
        super::SHADE_SELECT,
        "the gap rides the selection's strip — the cursor reads as a band"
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
            )
        })
        .expect("the draw");
    assert_eq!(driver.table_selected, None, "no rows, no cursor");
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
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world);
    driver.table_selected = Some(9);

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
    assert_eq!(table_hit(area, 0, 5, 12), Some(0));
    assert_eq!(table_hit(area, 0, 5, 13), Some(1));

    // THE SCROLL WINDOW: the same strips resolve deeper into the
    // catalog once the view is scrolled (the render's offset is the
    // hit-test's base).
    assert_eq!(table_hit(area, 3, 8, 12), Some(3));
    assert_eq!(table_hit(area, 3, 8, 14), Some(5));

    // THE CLAMP: a click on the below-last-row glass seats the last
    // row (the cursor lands at the end, never past it) — with and
    // without scroll pushing the math over.
    assert_eq!(table_hit(area, 0, 5, 20), Some(4), "the glass clamps");
    assert_eq!(
        table_hit(area, 3, 5, 12),
        Some(3),
        "the clamp caps the scroll too"
    );

    // THE CHROME: the top rule, the header, the bottom rule, and
    // everything off the half answer nothing.
    assert_eq!(table_hit(area, 0, 5, 10), None, "the top rule");
    assert_eq!(table_hit(area, 0, 5, 11), None, "the header");
    assert_eq!(table_hit(area, 0, 5, 21), None, "the bottom rule");
    assert_eq!(table_hit(area, 0, 5, 9), None, "above the half");
    assert_eq!(table_hit(area, 0, 5, 22), None, "below the half");

    // THE EMPTY CATALOG: nothing to seat anywhere.
    assert_eq!(table_hit(area, 0, 0, 13), None);

    // THE DEGENERATE HALF: a body too short for rule + header + one
    // row has no glass at all.
    let stub = ratatui::layout::Rect {
        x: 0,
        y: 10,
        width: 80,
        height: 2,
    };
    assert_eq!(table_hit(stub, 0, 5, 12), None);
}
