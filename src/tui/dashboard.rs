//! The dashboard: the TUI's landing screen — the living tree on the
//! top half, the whole catalog as a flat table on the bottom, and the
//! tab strip both screens share.
//!
//! THE TOP HALF is the 2.2 dialog's craft grown into a screen region:
//! every configured process EXCEPT `Idle` and `Banished` — the
//! corpses (`Crashed`, `DepsFailed`) show too, their deps are held
//! and they are revivable; the tree is the living story, not the pid
//! census, and pid-less rows render state without a pid, which the
//! row face already speaks. Each root's dependency closure nests
//! beneath it; a process already nested as a dependency is not
//! repeated as a root — each process appears exactly once. The
//! membership predicate is one pure fn ([`is_member`]); the root rule
//! is another ([`member_roots`]); both unit-tested. The rows are the
//! dialog's own ([`progress::summary_row`]) — one vocabulary, live
//! from the synced summaries.
//!
//! THE BOTTOM HALF is the flat table of ALL configured processes —
//! including the `Banished` and `Idle` the tree leaves out — name ·
//! preset (`—` when unselected) · state · pid · uptime · attempts
//! (the summary's `restarts`) · cpu · memory · disk, name-sorted,
//! human units, `—` wherever the stats frame carries no row (the same
//! live gate as `pid`: absence IS the `None`). The frame is joined by
//! NAME against the summaries — telemetry rides its own channel, the
//! truth its own; the table is where the two meet.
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
use ratatui::widgets::Paragraph;
use unicode_truncate::UnicodeTruncateStr;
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
/// narrow row may shorten; every fact keeps its shape). The header
/// speaks the same budgets, so the columns never shift between the
/// header and the rows.
const PRESET_CELLS: usize = 7;
const STATE_CELLS: usize = 15;
const PID_CELLS: usize = 7;
const UPTIME_CELLS: usize = 6;
const ATTEMPTS_CELLS: usize = 8;
const CPU_CELLS: usize = 6;
const MEMORY_CELLS: usize = 9;
const DISK_CELLS: usize = 9;
const FIXED_CELLS: usize = PRESET_CELLS
    + STATE_CELLS
    + PID_CELLS
    + UPTIME_CELLS
    + ATTEMPTS_CELLS
    + CPU_CELLS
    + MEMORY_CELLS
    + DISK_CELLS;

/// The name column's budget at this table width: the slack after the
/// fixed columns, never fewer than 8 (a 1-cell name column would
/// truncate every name into noise; below the floor the row overflows
/// and the renderer clips — honest at any width).
fn name_budget(width: u16) -> usize {
    (width as usize).saturating_sub(FIXED_CELLS).max(8)
}

/// One cell: truncated to the budget (the cut never splits a glyph),
/// then right-padded — the budget IS the column.
fn cell(text: String, budget: usize) -> String {
    let (cut, _) = text.unicode_truncate(budget);
    format!("{cut:<budget$}")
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

/// The header row: the columns' names over their budgets, dim.
pub(super) fn table_header(name_cells: usize) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let mut spans = vec![Span::styled(cell(String::from("name"), name_cells), dim)];
    for (word, budget) in [
        ("preset", PRESET_CELLS),
        ("state", STATE_CELLS),
        ("pid", PID_CELLS),
        ("uptime", UPTIME_CELLS),
        ("attempts", ATTEMPTS_CELLS),
        ("cpu", CPU_CELLS),
        ("memory", MEMORY_CELLS),
        ("disk", DISK_CELLS),
    ] {
        spans.push(Span::styled(cell(word.to_owned(), budget), dim));
    }
    Line::from(spans)
}

/// One table row: the summary's truth and the frame's telemetry,
/// joined by name — `—` wherever the frame carries no row (the same
/// live gate as `pid`), the facts dim, the state word wearing the
/// state palette. The summaries arrive name-sorted from the server;
/// the rows keep that order (the table is name-sorted by
/// construction).
pub(super) fn table_row(
    summary: &ProcessSummary,
    stats: Option<&ProcessStats>,
    name_cells: usize,
) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let mut spans = vec![Span::raw(cell(summary.name.to_string(), name_cells))];
    spans.push(Span::styled(
        cell(
            summary
                .active_preset
                .as_ref()
                .map(|preset| preset.to_string())
                .unwrap_or_else(|| String::from("—")),
            PRESET_CELLS,
        ),
        dim,
    ));
    spans.push(Span::styled(
        cell(state_cell(&summary.state), STATE_CELLS),
        state_style(summary.state.clone()),
    ));
    spans.push(Span::styled(
        cell(
            summary
                .pid
                .map(|pid| pid.to_string())
                .unwrap_or_else(|| String::from("—")),
            PID_CELLS,
        ),
        dim,
    ));
    spans.push(Span::styled(
        cell(
            summary
                .uptime_ms
                .map(status::humanize_uptime)
                .unwrap_or_else(|| String::from("—")),
            UPTIME_CELLS,
        ),
        dim,
    ));
    spans.push(Span::styled(
        cell(summary.restarts.to_string(), ATTEMPTS_CELLS),
        dim,
    ));
    spans.push(Span::styled(
        cell(
            stats
                .map(|row| format!("{:.1}%", row.cpu_percent))
                .unwrap_or_else(|| String::from("—")),
            CPU_CELLS,
        ),
        dim,
    ));
    spans.push(Span::styled(
        cell(
            stats
                .map(|row| status::humanize_bytes(row.memory_bytes))
                .unwrap_or_else(|| String::from("—")),
            MEMORY_CELLS,
        ),
        dim,
    ));
    spans.push(Span::styled(
        cell(
            stats
                .map(|row| status::humanize_bytes(row.disk_bytes))
                .unwrap_or_else(|| String::from("—")),
            DISK_CELLS,
        ),
        dim,
    ));
    Line::from(spans)
}

/// The whole table: header row, then one row per configured process.
pub(super) fn table_rows(
    summaries: &[ProcessSummary],
    stats: &StatsFrame,
    name_cells: usize,
) -> Vec<Line<'static>> {
    let mut lines = vec![table_header(name_cells)];
    for summary in summaries {
        let row = stats.processes.iter().find(|row| row.name == summary.name);
        lines.push(table_row(summary, row, name_cells));
    }
    lines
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
    render_half(
        frame,
        tree_area,
        " tree ",
        &tree,
        &mut driver.tree_scroll,
        driver.focus == Half::Tree,
        None,
    );

    let name_cells = name_budget(table_area.width);
    let header = table_header(name_cells);
    let rows = table_rows(summaries, stats, name_cells);
    render_half(
        frame,
        table_area,
        " processes ",
        &rows,
        &mut driver.table_scroll,
        driver.focus == Half::Table,
        Some(&header),
    );
}

/// One half: the top rule (the title hugging the left), the body
/// rows (the header row pinned first when the half carries one), the
/// bottom rule (the scroll needle hugging the right once the view is
/// scrolled). The offset clamps against the real content; an
/// overflowed budget is worth nothing (the halves never render).
fn render_half(
    frame: &mut Frame,
    area: Rect,
    title: &'static str,
    rows: &[Line<'static>],
    scroll: &mut usize,
    focused: bool,
    header: Option<&Line<'static>>,
) {
    let dim = Style::new().add_modifier(Modifier::DIM);
    if area.height < 3 || area.width == 0 {
        *scroll = 0;
        return;
    }
    let top_rule_row = Rect { height: 1, ..area };
    frame.render_widget(
        Paragraph::new(top_rule(title, focused, area.width)),
        top_rule_row,
    );

    let body = Rect {
        y: area.y + 1,
        height: area.height - 2,
        ..area
    };
    // The header pins its row; the content scrolls under it.
    let (header_line, rows_area) = match header {
        Some(line) if body.height >= 2 => (
            Some(line),
            Rect {
                y: body.y + 1,
                height: body.height - 1,
                ..body
            },
        ),
        _ => (None, body),
    };
    if let Some(line) = header_line {
        frame.render_widget(Paragraph::new(line.to_owned()), Rect { height: 1, ..body });
    }

    // THE CLAMP: the offset settles at the render — the one site that
    // always runs — so a shrink or a shortened catalog can never leave
    // the view stranded past the last row.
    let budget = rows_area.height as usize;
    let max = rows.len().saturating_sub(budget);
    *scroll = (*scroll).min(max);
    let view: Vec<Line<'static>> = rows.iter().skip(*scroll).take(budget).cloned().collect();
    frame.render_widget(Paragraph::new(view), rows_area);

    let needle = (*scroll > 0)
        .then(|| format!(" ↑ {} ", scroll))
        .map(|prose| Span::styled(prose, dim));
    let bottom_rule_row = Rect {
        y: area.y + area.height - 1,
        height: 1,
        ..area
    };
    frame.render_widget(
        Paragraph::new(bottom_rule(needle, area.width)),
        bottom_rule_row,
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

    /// The table's row model: the columns over their budgets — the
    /// name taking the slack — and `—` wherever the frame carries no
    /// row. The exact strings are the E2Es' needles' law.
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
        let name_cells = 15;

        // THE JOINED ROW: telemetry where the frame carries it.
        let api = table_row(&api, stats.processes.first(), name_cells);
        assert_eq!(
            api.to_string(),
            "api            default alive          4211    5s        2        1.3%  5.3 MiB  0 B     ",
            "name(15) preset(7) state(15) pid(7) uptime(6) attempts(8) cpu(6) memory(9) disk(9)"
        );
        // The idle process: `—` wherever nothing lives, `—` where the
        // frame carries no row.
        let idler = table_row(&idler, None, name_cells);
        assert_eq!(
            idler.to_string(),
            "idler          —       idle           —       —         0        —     —        —       ",
        );
        // The corpse: no pid, no uptime, no telemetry — but its
        // attempts count stands.
        let corpse = table_row(&corpse, None, name_cells);
        assert_eq!(
            corpse.to_string(),
            "corpse         —       crashed        —       —         0        —     —        —       ",
        );
    }

    /// The header speaks the columns' names over the same budgets, so
    /// the columns never shift between the header and the rows.
    #[test]
    fn the_table_header_pins_the_columns() {
        let header = table_header(15);
        assert_eq!(
            header.to_string(),
            "name           preset  state          pid     uptime   attempts cpu    memory   disk    ",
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
}
