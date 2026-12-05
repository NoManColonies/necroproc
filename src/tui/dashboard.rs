//! The dashboard: the TUI's landing screen — the living tree on the
//! top half, the whole catalog as a flat table on the bottom, and the
//! tab strip both screens share.
//!
//! THE TOP HALF is the verb progress dialog's craft grown into a
//! screen region: every configured process EXCEPT `Idle` and
//! `Banished` — the corpses (`Crashed`, `DepsFailed`) show too, their
//! deps are held and they are revivable; the tree is the living
//! story, not the pid census, and pid-less rows render state without
//! a pid, which the row face already speaks. Each root's dependency
//! closure nests beneath it; a process already nested as a dependency
//! is not repeated as a root — each process appears exactly once. The
//! membership predicate is one pure fn ([`is_member`]); the root rule
//! is another ([`member_roots`]); both unit-tested. The rows are the
//! dialog's own ([`progress::summary_row`]) — one vocabulary, live
//! from the synced summaries — and the whole block CENTERS in the
//! half: one left pad for every row, measured against the widest row
//! of all of them (not the visible window, so scrolling never shifts
//! the block sideways), the nesting's left edge kept.
//!
//! THE BOTTOM HALF is the flat table of ALL configured processes —
//! including the `Banished` and `Idle` the tree leaves out — name ·
//! preset (`—` when unselected) · state · pid · uptime · attempts
//! (the summary's `restarts`) · cpu · memory · disk, name-sorted,
//! human units, `—` wherever the stats frame carries no row (the same
//! live gate as `pid`: absence IS the `None`). The frame is joined by
//! NAME against the summaries — telemetry rides its own channel, the
//! truth its own; the table is where the two meet. The face is
//! ratatui's own [`Table`]: the header pinned to its row, the rows
//! scrolling beneath, the columns laid by the computed budgets
//! ([`columns`]) with no spacing between them.
//!
//! Each half scrolls independently when its content overflows: the
//! wheel scrolls the half under the cursor (the geometry written back
//! at render — the one site that always runs), Up/Down scroll the
//! FOCUSED half, and the focused half's border speaks (its title
//! bold where the other recedes dim).

use std::collections::HashSet;

use ratatui::Frame;
use ratatui::layout::Constraint;
use ratatui::layout::Layout;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Cell;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Row;
use ratatui::widgets::Table;
use ratatui::widgets::TableState;
use unicode_width::UnicodeWidthStr;

use crate::cli::glyphs::Glyphs;
use crate::cli::status;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::wire::ProcessStats;
use crate::wire::ProcessSummary;
use crate::wire::StatsFrame;

use super::driver::DashboardDriver;
use super::driver::Half;
use super::driver::Tab;
use super::monitor::state_style;
use super::progress;

/// THE MEMBERSHIP PREDICATE: the tree is the living story — every
/// configured process EXCEPT the never-summoned (`Idle`) and the
/// laid-to-rest (`Banished`). The corpses show (their deps are held;
/// they are revivable). Pure, unit-tested — the one fn the whole
/// half's membership speaks through.
pub(super) fn is_member(state: &State) -> bool {
    !matches!(state, State::Idle | State::Banished)
}

/// THE ROOT RULE: the members that no MEMBER nests as a dependency —
/// a process already nested under an earlier root is not repeated as
/// a root (each process appears exactly once). An excluded parent
/// nests nothing: its member deps stand as roots of their own. Pure,
/// unit-tested.
pub(super) fn member_roots(summaries: &[ProcessSummary]) -> Vec<&ProcessSummary> {
    let members: Vec<&ProcessSummary> = summaries
        .iter()
        .filter(|summary| is_member(&summary.state))
        .collect();
    let nested: HashSet<&ProcessName> = members
        .iter()
        .flat_map(|summary| summary.depends_on.iter())
        .collect();
    members
        .into_iter()
        .filter(|summary| !nested.contains(&summary.name))
        .collect()
}

/// The tree rows: the roots in the daemon's own (name-sorted) order,
/// each root's MEMBER closure nested beneath it — children sorted by
/// name, an excluded state never rendered (root or child), each
/// process exactly once. The rows are the dialog's own face.
pub(super) fn tree_rows(summaries: &[ProcessSummary], glyphs: &Glyphs) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut seen = HashSet::new();
    for root in member_roots(summaries) {
        push_member(&mut lines, &mut seen, summaries, &root.name, 0, glyphs);
    }
    lines
}

/// One depth-first visit: the row (if a new MEMBER), then the member
/// children in name order.
fn push_member(
    lines: &mut Vec<Line<'static>>,
    seen: &mut HashSet<ProcessName>,
    summaries: &[ProcessSummary],
    name: &ProcessName,
    depth: usize,
    glyphs: &Glyphs,
) {
    if !seen.insert(name.clone()) {
        return;
    }
    let Some(summary) = summaries.iter().find(|summary| &summary.name == name) else {
        return;
    };
    if !is_member(&summary.state) {
        return;
    }
    lines.push(progress::summary_row(summary, depth, glyphs));
    let mut children = summary.depends_on.clone();
    children.sort();
    for child in children {
        push_member(lines, seen, summaries, &child, depth + 1, glyphs);
    }
}

/// The table's column budgets: fixed cells for every fact but the
/// name — the name takes the slack and truncates (the one column a
/// narrow row may shorten; every fact keeps its shape). The budgets
/// ARE the widget's columns: a [`Constraint::Length`] per fact, the
/// name's width computed first, and the columns touching
/// (`column_spacing(0)`) exactly as the budgets spell them. The
/// header speaks the same widths, so the columns never shift between
/// the header and the rows.
const PRESET_CELLS: u16 = 7;
const STATE_CELLS: u16 = 15;
const PID_CELLS: u16 = 7;
const UPTIME_CELLS: u16 = 6;
const ATTEMPTS_CELLS: u16 = 8;
const CPU_CELLS: u16 = 6;
const MEMORY_CELLS: u16 = 9;
const DISK_CELLS: u16 = 9;
const FIXED_CELLS: u16 = PRESET_CELLS
    + STATE_CELLS
    + PID_CELLS
    + UPTIME_CELLS
    + ATTEMPTS_CELLS
    + CPU_CELLS
    + MEMORY_CELLS
    + DISK_CELLS;

/// The columns' layout for one render. The name's width is COMPUTED —
/// the slack after the fixed budgets, floored at 8 (a 1-cell name
/// column would truncate every name into noise; below the floor the
/// row overflows and the renderer clips — honest at any width) — and
/// every fact is a plain `Length`: the widget's solver shares a
/// `Min`'s slack with the trailing air, which would drift the
/// columns off the budgets the header and the rows both speak.
fn columns(table_width: u16) -> [Constraint; 9] {
    [
        Constraint::Length(table_width.saturating_sub(FIXED_CELLS).max(8)),
        Constraint::Length(PRESET_CELLS),
        Constraint::Length(STATE_CELLS),
        Constraint::Length(PID_CELLS),
        Constraint::Length(UPTIME_CELLS),
        Constraint::Length(ATTEMPTS_CELLS),
        Constraint::Length(CPU_CELLS),
        Constraint::Length(MEMORY_CELLS),
        Constraint::Length(DISK_CELLS),
    ]
}

/// A dim cell — the fact columns' face (the name and the state word
/// wear their own).
fn dim_cell(text: impl Into<String>) -> Cell<'static> {
    Cell::from(Span::styled(
        text.into(),
        Style::new().add_modifier(Modifier::DIM),
    ))
}

/// The table's state word: [`status::state_text`] with the crash
/// reason elided — the column's budget holds every state word whole,
/// and the reason's story is the tree's and the monitor's to tell
/// (the horde row counts a plain `crashed` the same way).
fn state_cell(state: &State) -> String {
    match state {
        State::Crashed(_) => String::from("crashed"),
        other => status::state_text(other.clone()),
    }
}

/// The header row: the columns' names in their budgets' order, dim.
pub(super) fn table_header() -> Row<'static> {
    Row::new([
        dim_cell("name"),
        dim_cell("preset"),
        dim_cell("state"),
        dim_cell("pid"),
        dim_cell("uptime"),
        dim_cell("attempts"),
        dim_cell("cpu"),
        dim_cell("memory"),
        dim_cell("disk"),
    ])
}

/// One table row: the summary's truth and the frame's telemetry,
/// joined by name — `—` wherever the frame carries no row (the same
/// live gate as `pid`), the facts dim, the state word wearing the
/// state palette. The summaries arrive name-sorted from the server;
/// the rows keep that order (the table is name-sorted by
/// construction).
pub(super) fn table_row(summary: &ProcessSummary, stats: Option<&ProcessStats>) -> Row<'static> {
    let dash = || String::from("—");
    Row::new([
        Cell::from(Span::raw(summary.name.to_string())),
        dim_cell(
            summary
                .active_preset
                .as_ref()
                .map(|preset| preset.to_string())
                .unwrap_or_else(dash),
        ),
        Cell::from(Span::styled(
            state_cell(&summary.state),
            state_style(summary.state.clone()),
        )),
        dim_cell(summary.pid.map(|pid| pid.to_string()).unwrap_or_else(dash)),
        dim_cell(
            summary
                .uptime_ms
                .map(status::humanize_uptime)
                .unwrap_or_else(dash),
        ),
        dim_cell(summary.restarts.to_string()),
        dim_cell(
            stats
                .map(|row| format!("{:.1}%", row.cpu_percent))
                .unwrap_or_else(dash),
        ),
        dim_cell(
            stats
                .map(|row| status::humanize_bytes(row.memory_bytes))
                .unwrap_or_else(dash),
        ),
        dim_cell(
            stats
                .map(|row| status::humanize_bytes(row.disk_bytes))
                .unwrap_or_else(dash),
        ),
    ])
}

/// The whole table: one row per configured process (the header rides
/// the widget separately — pinned, never scrolled).
pub(super) fn table_rows(summaries: &[ProcessSummary], stats: &StatsFrame) -> Vec<Row<'static>> {
    summaries
        .iter()
        .map(|summary| {
            let row = stats.processes.iter().find(|row| row.name == summary.name);
            table_row(summary, row)
        })
        .collect()
}

/// The tab strip's label for one tab: `[1] dashboard` — self-naming —
/// and `[2] monitor: <aimed>` (the aimed process's name; `—` when the
/// catalog aims at nothing). Pure, unit-tested.
fn tab_label(tab: Tab, chosen: Option<&ProcessName>) -> String {
    match tab {
        Tab::Dashboard => String::from("[1] dashboard"),
        Tab::Monitor => match chosen {
            Some(name) => format!("[2] monitor: {name}"),
            None => String::from("[2] monitor: —"),
        },
    }
}

/// The tab strip: both screens' topmost row — the two labels joined
/// by ` · `, the ACTIVE tab bold where the other recedes dim. The
/// click rects ride back with the spans: one per label, exactly the
/// cells the label spends, so a MouseDown routes by label. Pure, so
/// the arithmetic is unit-tested.
pub(super) fn strip(
    active: Tab,
    chosen: Option<&ProcessName>,
    area: Rect,
) -> (Vec<Span<'static>>, Vec<(Rect, Tab)>) {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let mut spans = vec![Span::raw(" ")];
    let mut hits = Vec::new();
    let mut x = area.x + 1;
    for (index, tab) in [Tab::Dashboard, Tab::Monitor].into_iter().enumerate() {
        let label = tab_label(tab, chosen);
        if index > 0 {
            spans.push(Span::styled(" · ", dim));
            x += 3;
        }
        let style = if tab == active {
            Style::new().add_modifier(Modifier::BOLD)
        } else {
            dim
        };
        spans.push(Span::styled(label.clone(), style));
        hits.push((
            Rect {
                x,
                y: area.y,
                width: label.width() as u16,
                height: 1,
            },
            tab,
        ));
        x += label.width() as u16;
    }
    (spans, hits)
}

/// The dashboard's frame: the content area split into the two halves
/// — the tree on top, the catalog below — each half a bordered region
/// whose border speaks the focus and whose bottom rule carries the
/// scroll needle. The scroll offsets clamp HERE, at the render (the
/// one site that always runs), and the halves' geometry rides back to
/// the driver for the wheel's under-cursor routing.
pub(super) fn render(
    frame: &mut Frame,
    area: Rect,
    summaries: &[ProcessSummary],
    stats: &StatsFrame,
    glyphs: &Glyphs,
    driver: &mut DashboardDriver,
) {
    let [tree_area, table_area] =
        Layout::vertical([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(area);
    driver.tree_area = tree_area;
    driver.table_area = table_area;

    let tree = tree_rows(summaries, glyphs);
    render_tree_half(
        frame,
        tree_area,
        " tree ",
        &tree,
        &mut driver.tree_scroll,
        driver.focus == Half::Tree,
    );

    let header = table_header();
    let rows = table_rows(summaries, stats);
    render_table_half(
        frame,
        table_area,
        " processes ",
        header,
        rows,
        &mut driver.table_scroll,
        driver.focus == Half::Table,
    );
}

/// The tree's half: the top rule (the title hugging the left), the
/// body rows, the bottom rule (the scroll needle hugging the right
/// once the view is scrolled). THE CENTERING: the whole tree block
/// centers in the half — the pad measured against the widest row of
/// ALL rows (not the visible window, so scrolling never shifts the
/// block sideways), and every row carries the same pad, so the
/// nesting's left edge stays a left edge. The offset clamps against
/// the real content; an overflowed budget is worth nothing (the half
/// never renders).
fn render_tree_half(
    frame: &mut Frame,
    area: Rect,
    title: &'static str,
    rows: &[Line<'static>],
    scroll: &mut usize,
    focused: bool,
) {
    if area.height < 3 || area.width == 0 {
        *scroll = 0;
        return;
    }
    frame.render_widget(
        Paragraph::new(top_rule(title, focused, area.width)),
        Rect { height: 1, ..area },
    );

    let body = Rect {
        y: area.y + 1,
        height: area.height - 2,
        ..area
    };
    // THE CLAMP: the offset settles at the render — the one site that
    // always runs — so a shrink or a shortened catalog can never leave
    // the view stranded past the last row.
    let budget = body.height as usize;
    let max = rows.len().saturating_sub(budget);
    *scroll = (*scroll).min(max);
    let block_width = rows.iter().map(|row| row.width()).max().unwrap_or(0) as u16;
    let pad = body.width.saturating_sub(block_width) / 2;
    let view: Vec<Line<'static>> = rows
        .iter()
        .skip(*scroll)
        .take(budget)
        .map(|row| centered(row, pad))
        .collect();
    frame.render_widget(Paragraph::new(view), body);
    render_bottom_rule(frame, area, *scroll);
}

/// One row with the block's centering pad: leading air, then the row
/// whole (its spans untouched — the pad is raw space before them).
fn centered(row: &Line<'static>, pad: u16) -> Line<'static> {
    if pad == 0 {
        return row.clone();
    }
    let mut spans = Vec::with_capacity(row.spans.len() + 1);
    spans.push(Span::raw(" ".repeat(pad as usize)));
    spans.extend(row.spans.iter().cloned());
    Line::from(spans)
}

/// The table's half: the same two rules, and between them the catalog
/// as ratatui's own [`Table`] — the header pinned to the body's first
/// row, the rows scrolling beneath it, the columns laid by
/// [`columns`] with no spacing. The offset clamps against the real
/// content — one row tighter than a headerless half, the header's row
/// being spent — and a body that holds only the header holds no rows
/// and owes no offset.
fn render_table_half(
    frame: &mut Frame,
    area: Rect,
    title: &'static str,
    header: Row<'static>,
    rows: Vec<Row<'static>>,
    scroll: &mut usize,
    focused: bool,
) {
    if area.height < 3 || area.width == 0 {
        *scroll = 0;
        return;
    }
    frame.render_widget(
        Paragraph::new(top_rule(title, focused, area.width)),
        Rect { height: 1, ..area },
    );

    let body = Rect {
        y: area.y + 1,
        height: area.height - 2,
        ..area
    };
    // THE CLAMP: the offset settles at the render — the one site that
    // always runs — so a shrink or a shortened catalog can never leave
    // the view stranded past the last row.
    let budget = (body.height as usize).saturating_sub(1);
    if budget == 0 {
        *scroll = 0;
    } else {
        let max = rows.len().saturating_sub(budget);
        *scroll = (*scroll).min(max);
    }

    let table = Table::new(rows, columns(body.width))
        .header(header)
        .column_spacing(0);
    frame.render_stateful_widget(table, body, &mut TableState::new().with_offset(*scroll));
    render_bottom_rule(frame, area, *scroll);
}

/// The bottom rule with the scroll needle hugging the right edge —
/// `↑ N` once the view is scrolled, bare body otherwise (a top-of-
/// half owes no needle).
fn render_bottom_rule(frame: &mut Frame, area: Rect, scroll: usize) {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let needle = (scroll > 0)
        .then(|| format!(" ↑ {scroll} "))
        .map(|prose| Span::styled(prose, dim));
    frame.render_widget(
        Paragraph::new(bottom_rule(needle, area.width)),
        Rect {
            y: area.y + area.height - 1,
            height: 1,
            ..area
        },
    );
}

/// One rule row — the house grammar ([`super::monitor`]'s composed
/// rules): the `─` caps, the `═` body, the information keeping its
/// own style behind one space of air. The dashboard's halves carry
/// the focus in the TITLE (bold where the other half recedes dim).
fn top_rule(title: &'static str, focused: bool, width: u16) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let title_style = if focused {
        Style::new().add_modifier(Modifier::BOLD)
    } else {
        dim
    };
    let title_cells = title.width() as u16;
    let mut spans = vec![Span::styled("─", dim)];
    if width < title_cells + 8 {
        if width >= 2 {
            spans.push(Span::styled("═".repeat(width as usize - 2), dim));
            spans.push(Span::styled("─", dim));
        }
        return Line::from(spans);
    }
    let body = Span::styled("═".repeat(width as usize - 4 - title_cells as usize), dim);
    spans.push(Span::styled("══ ", dim));
    spans.push(Span::styled(title, title_style));
    spans.push(Span::styled(" ", dim));
    spans.push(body);
    spans.push(Span::styled("─", dim));
    Line::from(spans)
}

/// The bottom rule with the scroll needle hugging the right edge —
/// `↑ N` once the view is scrolled, bare body otherwise (a top-of-
/// half owes no needle).
fn bottom_rule(needle: Option<Span<'static>>, width: u16) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let needle_cells = needle.as_ref().map_or(0, |span| span.width() as u16);
    let mut spans = vec![Span::styled("─", dim)];
    if width < needle_cells + 8 {
        if width >= 2 {
            spans.push(Span::styled("═".repeat(width as usize - 2), dim));
            spans.push(Span::styled("─", dim));
        }
        return Line::from(spans);
    }
    let body = Span::styled("═".repeat(width as usize - 4 - needle_cells as usize), dim);
    spans.push(body);
    if let Some(needle) = needle {
        spans.push(Span::styled(" ", dim));
        spans.push(needle);
        spans.push(Span::styled(" ", dim));
    }
    spans.push(Span::styled("══", dim));
    spans.push(Span::styled("─", dim));
    Line::from(spans)
}

#[cfg(test)]
mod tests {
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
    use unicode_width::UnicodeWidthStr as _;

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

    fn stats_row(name: &str, cpu: f32, memory: u64, disk: u64) -> ProcessStats {
        ProcessStats {
            name: ProcessName::new(name),
            pid: 1,
            cpu_percent: cpu,
            memory_bytes: memory,
            disk_bytes: disk,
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

        let lines = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII);
        let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
        assert_eq!(
            text,
            vec![
                String::from("+ api · preset default · alive · pid 4211"),
                String::from("  + postgres · alive · pid 77"),
                String::from("  + queue · alive · pid 9"),
                String::from("x corpse · crashed — exited (code 1)"),
            ],
            "roots in name order, the closure nested, each member exactly once"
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
                let table = Table::new(rows, super::columns(width))
                    .header(table_header())
                    .column_spacing(0);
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
    /// name taking the slack (13 cells at the E2Es' 80-column window;
    /// the fixed budgets sum to 67) — and `—` wherever the frame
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
            processes: vec![stats_row("api", 1.3, 5 * 1024 * 1024 + 300_000, 0)],
        };

        let rows = vec![
            table_row(&api, stats.processes.first()),
            table_row(&idler, None),
            table_row(&corpse, None),
        ];
        let screen = table_screen(rows, 80);

        // THE JOINED ROW: telemetry where the frame carries it.
        assert_eq!(
            screen[1],
            "api          defaultalive          4211   5s    2       1.3%  5.3 MiB  0 B      ",
            "name(13) preset(7) state(15) pid(7) uptime(6) attempts(8) cpu(6) memory(9) disk(9)"
        );
        // The idle process: `—` wherever nothing lives, `—` where the
        // frame carries no row.
        assert_eq!(
            screen[2],
            "idler        —      idle           —      —     0       —     —        —        ",
        );
        // The corpse: no pid, no uptime, no telemetry — but its
        // attempts count stands.
        assert_eq!(
            screen[3],
            "corpse       —      crashed        —      —     0       —     —        —        ",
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
            "name         preset state          pid    uptimeattemptscpu   memory   disk     ",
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
        let rows = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII);
        let block = rows.iter().map(|row| row.width()).max().unwrap_or(0) as u16;
        let pad = ((80 - block) / 2) as usize;
        assert!(pad > 0, "the world is narrow enough to need centering");

        // The halves split 10/10: the tree's top rule is row 0, its
        // body starts at row 1. Every body row carries the SAME pad.
        let screen = screen(&terminal);
        let lead = |line: &str| line.len() - line.trim_start().len();
        assert_eq!(
            lead(&screen[1]),
            pad,
            "the short row carries the block's pad"
        );
        assert_eq!(
            lead(&screen[2]),
            pad,
            "the widest row carries the same pad — one block, one left edge"
        );
        // And the table keeps its own left edge: its header (row 11,
        // under its top rule at row 10) starts at column 0.
        assert_eq!(lead(&screen[11]), 0, "the table is not centered");
    }
}
