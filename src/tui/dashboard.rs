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
//! the block sideways), the nesting's left edge kept — and vertically
//! when the tree fits, the block floating mid-panel until overflow
//! hands the glass to the scroll.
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
//! ([`columns`]) — the eight gaps between them breathing one-to-two
//! cells wide when the window can afford it, the name spending the
//! rest.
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
/// name's width computed first. The header speaks the same widths,
/// so the columns never shift between the header and the rows.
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

/// The nine columns make eight gaps.
const COLUMN_GAPS: u16 = 8;
/// The name column's floor (a 1-cell name column would truncate every
/// name into noise; below the floor the row overflows and the
/// renderer clips — honest at any width).
const NAME_FLOOR: u16 = 8;

/// The columns' layout for one render, with the air between them:
/// whatever the width holds beyond the fixed budgets and the name's
/// floor widens the eight gaps — one cell, then two, never more —
/// and the name spends the rest of the slack. The widths are all
/// COMPUTED, every fact a plain `Length`: the widget's solver shares
/// a `Min`'s slack with the trailing air, which would drift the
/// columns off the budgets the header and the rows both speak.
/// Returns the gap width and the columns in the rows' cell order.
fn columns(table_width: u16) -> (u16, [Constraint; 9]) {
    let spare = table_width.saturating_sub(FIXED_CELLS + NAME_FLOOR);
    let air = (spare / COLUMN_GAPS).min(2);
    let name = table_width
        .saturating_sub(FIXED_CELLS)
        .saturating_sub(air * COLUMN_GAPS)
        .max(NAME_FLOOR);
    (
        air,
        [
            Constraint::Length(name),
            Constraint::Length(PRESET_CELLS),
            Constraint::Length(STATE_CELLS),
            Constraint::Length(PID_CELLS),
            Constraint::Length(UPTIME_CELLS),
            Constraint::Length(ATTEMPTS_CELLS),
            Constraint::Length(CPU_CELLS),
            Constraint::Length(MEMORY_CELLS),
            Constraint::Length(DISK_CELLS),
        ],
    )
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
/// centers in the half, both ways. Horizontal — the pad measured
/// against the widest row of ALL rows (not the visible window, so
/// scrolling never shifts the block sideways), and every row carries
/// the same pad, so the nesting's left edge stays a left edge.
/// Vertical — when the tree FITS the body, blank rows open the view
/// (half the slack, floored) and the block floats mid-panel; the
/// moment it overflows, the air retires and the scroll owns the
/// glass. The offset clamps against the real content; an overflowed
/// budget is worth nothing (the half never renders).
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
    // THE VERTICAL AIR: half the slack, and only when the whole tree
    // fits — an overflowing tree has no slack to spend.
    let air = budget.saturating_sub(rows.len()) / 2;
    let mut view: Vec<Line<'static>> = vec![Line::from(String::new()); air];
    view.extend(
        rows.iter()
            .skip(*scroll)
            .take(budget)
            .map(|row| centered(row, pad)),
    );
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
/// The table's half: the same two rules, and between them the catalog
/// as ratatui's own [`Table`] — the header pinned to the body's first
/// row, the rows scrolling beneath it, the columns laid by
/// [`columns`] (its air included). The offset clamps against the real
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

    let (air, widths) = columns(body.width);
    let table = Table::new(rows, widths).header(header).column_spacing(air);
    frame.render_stateful_widget(table, body, &mut TableState::new().with_offset(*scroll));
    render_bottom_rule(frame, area, *scroll);
}

/// The bottom rule with the scroll needle hugging the right edge —
/// `↑ N` once the view is scrolled, bare body otherwise (a top-of-
/// half owes no needle).
fn render_bottom_rule(frame: &mut Frame, area: Rect, scroll: usize) {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let needle = (scroll > 0)
        .then(|| format!("↑ {scroll}"))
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
/// The accounting is the monitor's own: cap, `══`, air, title, air,
/// body, cap — six cells of chrome around the title, so the body
/// runs `width − 6 − title` and the line lands exactly on the width.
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
    let body = Span::styled("═".repeat(width as usize - 6 - title_cells as usize), dim);
    spans.push(Span::styled("══ ", dim));
    spans.push(Span::styled(title, title_style));
    spans.push(Span::styled(" ", dim));
    spans.push(body);
    spans.push(Span::styled("─", dim));
    Line::from(spans)
}

/// The bottom rule with the scroll needle hugging the right edge —
/// `↑ N` once the view is scrolled, bare body otherwise (a top-of-
/// half owes no needle). The accounting: cap, body, then — needle
/// days — air, needle, air, `══`, cap: six cells around the needle,
/// so the body runs `width − needle − 6`; needle-less it is the bare
/// `width − 4`. Either way the line lands exactly on the width.
fn bottom_rule(needle: Option<Span<'static>>, width: u16) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let needle_cells = needle.as_ref().map_or(0, |span| span.width() as u16);
    let air = if needle.is_some() {
        needle_cells + 6
    } else {
        4
    };
    let mut spans = vec![Span::styled("─", dim)];
    if width < needle_cells + 8 {
        if width >= 2 {
            spans.push(Span::styled("═".repeat(width as usize - 2), dim));
            spans.push(Span::styled("─", dim));
        }
        return Line::from(spans);
    }
    let body = Span::styled("═".repeat(width as usize - air as usize), dim);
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
mod tests;
