//! The dashboard: the TUI's landing screen — the living tree on the
//! top half, the whole catalog as a flat table on the bottom, and the
//! tab strip both screens share.
//!
//! THE TOP HALF is the verb progress dialog's craft grown into a
//! screen region: every configured process EXCEPT `Idle` and
//! `Banished` — the corpses (`Crashed`, `DepsFailed`) show too, their
//! deps are held and they are revivable; the tree is the living
//! story, not the pid census, and pid-less rows render state without
//! a pid, which the row face already speaks. THE OWNERSHIP LAW
//! ([`tree`]): every pinned member roots beside every member no
//! member references; a child answers to one owner (nesting whole)
//! or to many (a shallow row under each, the child itself promoted
//! to the top level behind a separator) — so a pinned process's
//! closure lives in its own root row and a world with no pins and no
//! shared dependencies nests exactly the old depth. The rows are the
//! dialog's own ([`progress::summary_row`]) — one vocabulary, live
//! from the synced summaries — and the whole block CENTERS in the
//! half: one left pad for every row, measured against the widest row
//! of all of them (not the visible window, so scrolling never shifts
//! the block sideways), the nesting's left edge kept — and vertically
//! when the tree fits, the block floating mid-panel until overflow
//! hands the glass to the scroll. THE PIN: a pinned process's name
//! wears the palette's thumbtack as a SUFFIX, in the CLI pin
//! vocabulary's blue — the ROW FACE's own ([`progress::summary_row`],
//! so the verb dialog and the monitor tree speak it alike). The
//! table's name carries NO suffix: the table has the fact's own
//! FIRST COLUMN — the glyph there, blank otherwise — so the marker
//! can never eat into the name beside it.
//!
//! THE BOTTOM HALF is the flat table of ALL configured processes —
//! including the `Banished` and `Idle` the tree leaves out — gutter ·
//! pin · name · preset (`—` when unselected) · state · pid · uptime ·
//! runs · cpu · memory · disk · hover-end (the accumulated read/write
//! PAIR,
//! slash-joined, spaces dropped), name-sorted, human units, `—`
//! wherever the stats frame carries no row (the same live gate as
//! `pid`: absence IS the `None`). The frame is joined by NAME
//! against the summaries — telemetry rides its own channel, the truth
//! its own; the table is where the two meet. The face is ratatui's
//! own [`Table`]: the header pinned to its row, the rows scrolling
//! beneath, the columns laid by the computed budgets ([`columns`]) —
//! the eleven gaps between them breathing one-to-two cells wide when
//! the window can afford it, the name spending the rest. THE STRIPES:
//! the rows alternate the two shades — even rows 236, odd the base
//! 234 — and the widget paints a row's strip WHOLE (the gaps
//! included), so each stripe is one continuous band over the base the
//! half paints under everything; the header keeps its dim face on the
//! base, and the glass below the last row rests on it too. THE
//! MARKS: the selector's law — the keyboard-selected row speaks the
//! gutter's yellow `>`, the mouse-hovered row the cyan `>` and the
//! end's cyan `<` (hover wins the gutter when they coincide), no
//! inverted bar anywhere. And the
//! half's top rule carries the daemon-wide link in the monitor
//! grammar's info slot (`net ↓ X ↑ Y` — the MACHINE's up/down, not a
//! child's: per-process network IO has no public API), the title
//! keeping the focus.
//!
//! Each half scrolls independently when its content overflows: the
//! wheel scrolls the half under the cursor (the geometry written back
//! at render — the one site that always runs), Up/Down scroll the
//! FOCUSED half, and the focused half's border speaks (its title
//! bold where the other recedes dim).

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
use super::driver::settle_table_view;
use super::monitor::state_style;
use super::progress;
use super::theme;

mod tree;

use self::tree::tree_rows;
// The bare window draws the tree body alone — the widget's one truth,
// re-exported so `super::dashboard::tree_rows` reaches `tui::bare`.
pub(super) use self::tree::tree_rows as bare_tree_rows;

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
/// The pin column — the FIRST fact: the palette's thumbtack for the
/// pinned, blank otherwise, one cell whole (the glyph trimmed of its
/// own trailing spacing — the column gap IS the air, and the
/// dedicated cell absorbs a wide themed glyph's overflow where a
/// name suffix would let it eat the name).
const PIN_CELLS: u16 = 1;
/// The gutter column — FIRST of all, before the pin: the selector's
/// own mark. The keyboard-selected row carries the yellow `>`
/// ([`theme::CARET`]), the mouse-hovered row the cyan `>`
/// ([`theme::WORKING`]) — hover wins when they coincide (the chooser
/// law) — and an unmarked row spends a blank cell.
const GUTTER_CELLS: u16 = 1;
/// The hover-end column — LAST of all, after disk: the hovered row's
/// cyan `<` ([`theme::WORKING`]), the row's span read from both
/// ends at once; an unhovered row spends a blank cell.
const END_CELLS: u16 = 1;
/// The runs column — the header names the summary's restarts plus
/// the FIRST run (`runs`, 4 cells whole; extremes truncate honestly).
const RUNS_CELLS: u16 = 4;
const CPU_CELLS: u16 = 6;
const MEMORY_CELLS: u16 = 9;
/// The disk pair: two compacted human counts joined by `/`
/// (`5.3MiB/1.2GiB`); extremes truncate honestly.
const DISK_CELLS: u16 = 14;
const FIXED_CELLS: u16 = GUTTER_CELLS
    + PIN_CELLS
    + PRESET_CELLS
    + STATE_CELLS
    + PID_CELLS
    + UPTIME_CELLS
    + RUNS_CELLS
    + CPU_CELLS
    + MEMORY_CELLS
    + DISK_CELLS
    + END_CELLS;

/// The twelve columns make eleven gaps.
const COLUMN_GAPS: u16 = 11;
/// The name column's floor (a 1-cell name column would truncate every
/// name into noise; below the floor the row overflows and the
/// renderer clips — honest at any width).
const NAME_FLOOR: u16 = 8;

/// The columns' layout for one render, with the air between them:
/// whatever the width holds beyond the fixed budgets and the name's
/// floor widens the eleven gaps — one cell, then two, never more —
/// and the name spends the rest of the slack. The widths are all
/// COMPUTED, every fact a plain `Length`: the widget's solver shares
/// a `Min`'s slack with the trailing air, which would drift the
/// columns off the budgets the header and the rows both speak.
/// Returns the gap width and the columns in the rows' cell order.
pub(super) fn columns(table_width: u16) -> (u16, [Constraint; 12]) {
    let spare = table_width.saturating_sub(FIXED_CELLS + NAME_FLOOR);
    let air = (spare / COLUMN_GAPS).min(2);
    let name = table_width
        .saturating_sub(FIXED_CELLS)
        .saturating_sub(air * COLUMN_GAPS)
        .max(NAME_FLOOR);
    (
        air,
        [
            Constraint::Length(GUTTER_CELLS),
            Constraint::Length(PIN_CELLS),
            Constraint::Length(name),
            Constraint::Length(PRESET_CELLS),
            Constraint::Length(STATE_CELLS),
            Constraint::Length(PID_CELLS),
            Constraint::Length(UPTIME_CELLS),
            Constraint::Length(RUNS_CELLS),
            Constraint::Length(CPU_CELLS),
            Constraint::Length(MEMORY_CELLS),
            Constraint::Length(DISK_CELLS),
            Constraint::Length(END_CELLS),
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

/// The header row: the columns' names in their budgets' order, dim —
/// the gutter and the pin columns headerless (mark columns speak no
/// word).
pub(super) fn table_header() -> Row<'static> {
    Row::new([
        dim_cell(""),
        dim_cell(""),
        dim_cell("name"),
        dim_cell("preset"),
        dim_cell("state"),
        dim_cell("pid"),
        dim_cell("uptime"),
        dim_cell("runs"),
        dim_cell("cpu"),
        dim_cell("memory"),
        dim_cell("disk"),
        dim_cell(""),
    ])
}

/// One table row: the summary's truth and the frame's telemetry,
/// joined by name — `—` wherever the frame carries no row (the same
/// live gate as `pid`), the facts dim, the state word wearing the
/// state palette. THE MARKS BOOKEND THE FACTS: the gutter's `>`
/// (`mark` — the selection's yellow, the hover's cyan) leads, the
/// hover-end's `<` (`tail` — the hover's alone) closes, each `None`
/// spending its blank cell. The PIN rides beside the name: the
/// thumbtack in the CLI
/// vocabulary's blue where the process is pinned, a blank cell
/// otherwise — the name beside it stays bare (the suffix is the tree
/// and the dialog rows' face; the column is the table's). The runs
/// cell counts the first run plus every restart — the IDLE exempt:
/// never spawned, it has spent no run, and its bare restart count
/// stands. The summaries
/// arrive name-sorted from the server; the rows keep that order (the
/// table is name-sorted by construction).
pub(super) fn table_row(
    summary: &ProcessSummary,
    stats: Option<&ProcessStats>,
    glyphs: &Glyphs,
    mark: Option<ratatui::style::Color>,
    tail: Option<ratatui::style::Color>,
) -> Row<'static> {
    let dash = || String::from("—");
    // THE RUNS CELL: the first run plus every restart — but the
    // Idle has spent no run (configured, never spawned): its bare
    // restart count stands, the increment never riding.
    let runs = match summary.state {
        State::Idle => summary.restarts,
        _ => summary.restarts + 1,
    };
    let pin_cell = if summary.pinned {
        Cell::from(Span::styled(
            glyphs.pin.trim_end().to_string(),
            Style::new().fg(theme::PIN),
        ))
    } else {
        Cell::from("")
    };
    let mark_cell = match mark {
        Some(color) => Cell::from(Span::styled(">", Style::new().fg(color))),
        None => Cell::from(""),
    };
    let tail_cell = match tail {
        Some(color) => Cell::from(Span::styled("<", Style::new().fg(color))),
        None => Cell::from(""),
    };
    Row::new([
        mark_cell,
        pin_cell,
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
        dim_cell(runs.to_string()),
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
                .map(|row| status::humanize_pair(row.disk_read_bytes, row.disk_written_bytes))
                .unwrap_or_else(dash),
        ),
        tail_cell,
    ])
}

/// The whole table: one row per configured process (the header rides
/// the widget separately — pinned, never scrolled), each row wearing
/// its stripe — even rows the panel's lighter stripe, odd rows the
/// panel's floor. THE STRIPES ARE CONTINUOUS: the widget paints the
/// row's style across its whole strip — the column gaps included — so
/// a stripe is one unbroken band; the floor shows only where no row
/// sits (the header's row, the below-last-row glass — the half paints
/// it under everything). THE MARKS, NOT A BACKDROP: the selection
/// keeps its stripe and speaks the gutter's yellow `>` — no inverted
/// bar (the chooser's own doc); the hover speaks the cyan `>` and the
/// end's cyan `<` — and hover wins the gutter when both land on one
/// row (the chooser law).
pub(super) fn table_rows(
    summaries: &[ProcessSummary],
    stats: &StatsFrame,
    glyphs: &Glyphs,
    selected: Option<usize>,
    hover: Option<usize>,
) -> Vec<Row<'static>> {
    summaries
        .iter()
        .enumerate()
        .map(|(index, summary)| {
            let row = stats.processes.iter().find(|row| row.name == summary.name);
            // THE MARKS: the hovered row wears cyan at both ends —
            // the gutter's `>` even over the selection's yellow (the
            // chooser law: the pointer's word is the fresher) — the
            // selected row's yellow `>` rides where the hover doesn't.
            let mark = if hover == Some(index) {
                Some(theme::WORKING)
            } else if selected == Some(index) {
                Some(theme::CARET)
            } else {
                None
            };
            let tail = (hover == Some(index)).then_some(theme::WORKING);
            // THE STRIPE PLAIN: the shades alternate, nothing lits —
            // the marks carry the cursor now.
            let shade = if index % 2 == 0 {
                theme::PANEL_STRIPE
            } else {
                theme::PANEL
            };
            table_row(summary, row, glyphs, mark, tail).style(Style::new().bg(shade))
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
/// the driver for the wheel's under-cursor routing. `modal_up` is
/// the footer's truth law reaching the panel: while a modal owns
/// the keyboard, the half's in-panel hints (`↑/↓ select`, `enter
/// menu`) hide — the keys they name answer the modal, not the
/// table.
pub(super) fn render(
    frame: &mut Frame,
    area: Rect,
    summaries: &[ProcessSummary],
    stats: &StatsFrame,
    glyphs: &Glyphs,
    driver: &mut DashboardDriver,
    hint: &mut crate::tui::hint::HintSink,
) {
    let [tree_area, table_area] =
        Layout::vertical([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(area);
    driver.tree_area = tree_area;
    driver.table_area = table_area;

    let tree = tree_rows(summaries, glyphs, driver.throb_tick);
    render_tree_half(
        frame,
        tree_area,
        driver.focus == Half::Tree,
        &tree,
        &mut driver.tree_scroll,
    );

    // THE SELECTION'S CLAMP — the render's law, the same one the
    // scrolls keep: a shrunken catalog can never leave the cursor
    // dangling past the last row, and an empty catalog has no cursor
    // at all. THE HOVER READS THE SAME LAW: the pointer's seat
    // clamps to the fresh catalog at the render — motion holds the
    // truth between frames, the render holds it against a catalog
    // that moved under it.
    driver.table_selected = match driver.table_selected {
        Some(selected) if !summaries.is_empty() => Some(selected.min(summaries.len() - 1)),
        _ => None,
    };
    driver.hover = match driver.hover {
        Some(hover) if !summaries.is_empty() => Some(hover.min(summaries.len() - 1)),
        _ => None,
    };

    let header = table_header();
    let rows = table_rows(
        summaries,
        stats,
        glyphs,
        driver.table_selected,
        driver.hover,
    );
    // THE NET RULE'S GATE: the link facts ride only while the horde
    // holds something running ([`net_running`]) — every row at rest,
    // the slot spends nothing.
    let facts = if net_running(summaries) {
        Some(net_facts(stats))
    } else {
        None
    };
    // The half's own hint legs read the SEATED ROW — the summary
    // the cursor names, the pin bit and the restart gate the row
    // verbs' legs speak (the clamp already ran at the render).
    render_table_half(
        frame,
        table_area,
        top_rule(
            "processes",
            facts,
            None,
            driver.focus == Half::Table,
            table_area.width,
        ),
        header,
        rows,
        driver.table_selected.and_then(|i| summaries.get(i)),
        driver,
        hint,
    );
}

/// The tree's half: its ONE rule — the top (the bottom border
/// retired; the body grew the freed row) — then the body rows. THE
/// NEEDLE'S NEW HOME: the scroll needle rides the top rule's right
/// end, in the rule grammar's tail slot, built AFTER the clamp (the
/// settled scroll is the only truth the needle may speak — a stale
/// count over a fit view would be a lie). THE CENTERING: the whole
/// tree block centers in the half, both ways. Horizontal — the pad
/// measured against the widest row of ALL rows (not the visible
/// window, so scrolling never shifts the block sideways), and every
/// row carries the same pad, so the nesting's left edge stays a left
/// edge. Vertical — when the tree FITS the body, blank rows open the
/// view (half the slack, floored) and the block floats mid-panel;
/// the moment it overflows, the air retires and the scroll owns the
/// glass. The offset clamps against the real content; an overflowed
/// budget is worth nothing (the half never renders).
///
/// The body is [`render_tree_body`]'s — the rule row spends this
/// half's first row and the body render takes the rest, the clamp
/// settling before the needle reads the scroll it names.
fn render_tree_half(
    frame: &mut Frame,
    area: Rect,
    focused: bool,
    rows: &[Line<'static>],
    scroll: &mut usize,
) {
    if area.height < 2 || area.width == 0 {
        *scroll = 0;
        return;
    }
    // THE BODY, first — the clamp inside settles the scroll the
    // needle below reads (the settled scroll is the only truth the
    // needle may speak).
    let body = Rect {
        y: area.y + 1,
        height: area.height - 1,
        ..area
    };
    render_tree_body(frame, body, rows, scroll);
    // THE SCROLL NEEDLE: the top rule's tail — `↑ N` hugging the
    // right cap once the view is scrolled (a top-of-half owes no
    // needle), the same dim face the bottom rule speaks.
    let dim = Style::new().add_modifier(Modifier::DIM);
    let needle = (*scroll > 0)
        .then(|| format!("↑ {scroll}"))
        .map(|prose| Span::styled(prose, dim));
    frame.render_widget(
        Paragraph::new(top_rule("tree", None, needle, focused, area.width)),
        Rect { height: 1, ..area },
    );
}

/// The tree's BODY, split from the half so the bare window can draw
/// the widget alone: the clamp, then the centered block over
/// whatever area the caller hands — NO rule, no needle, no focus
/// face. THE CENTERING: horizontal — the pad measured against the
/// widest row of ALL rows (not the visible window, so scrolling
/// never shifts the block sideways), every row carrying the same
/// pad, so the nesting's left edge stays a left edge; vertical —
/// when the tree FITS the area, blank rows open the view (half the
/// slack, floored) and the block floats mid-glass; the moment it
/// overflows, the air retires and the scroll owns the glass. The
/// offset clamps against the real content — the render is the one
/// site that always runs. The full dashboard's half is this render
/// plus its rule row; the bare window is this render plus its
/// footer — one body, two frames.
pub(super) fn render_tree_body(
    frame: &mut Frame,
    area: Rect,
    rows: &[Line<'static>],
    scroll: &mut usize,
) {
    if area.height == 0 || area.width == 0 {
        *scroll = 0;
        return;
    }
    // THE CLAMP: the offset settles at the render — the one site that
    // always runs — so a shrink or a shortened catalog can never leave
    // the view stranded past the last row.
    let budget = area.height as usize;
    let max = rows.len().saturating_sub(budget);
    *scroll = (*scroll).min(max);
    let block_width = rows.iter().map(|row| row.width()).max().unwrap_or(0) as u16;
    let pad = area.width.saturating_sub(block_width) / 2;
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
    frame.render_widget(Paragraph::new(view), area);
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

/// The table's half: its ready-made top rule — the title and the
/// daemon-wide link facts beside it ([`net_facts`]), built at the
/// render where the width and the focus live — and between the rules
/// the catalog as ratatui's own [`Table`]: the header pinned to the
/// body's first row, the rows scrolling beneath it, the columns laid
/// by [`columns`] (its air included). THE BASE SHADE paints the body
/// first, under everything: the gaps, the below-last-row glass, every
/// cell the rows' own stripes don't cover. The offset clamps against
/// the real content — one row tighter than a headerless half, the
/// header's row being spent — and a body that holds only the header
/// holds no rows and owes no offset.
#[allow(clippy::too_many_arguments)]
fn render_table_half(
    frame: &mut Frame,
    area: Rect,
    rule: Line<'static>,
    header: Row<'static>,
    rows: Vec<Row<'static>>,
    selected_summary: Option<&ProcessSummary>,
    driver: &mut DashboardDriver,
    hint: &mut crate::tui::hint::HintSink,
) {
    let scroll = &mut driver.table_scroll;
    let selected = driver.table_selected;
    if area.height < 3 || area.width == 0 {
        *scroll = 0;
        return;
    }
    frame.render_widget(Paragraph::new(rule), Rect { height: 1, ..area });

    let body = Rect {
        y: area.y + 1,
        height: area.height - 2,
        ..area
    };
    settle_table_view(scroll, body.height, rows.len(), selected);
    // THE FLOOR, under everything: the panel's own shade — paint
    // patches only the bg the rows don't speak — the stripes land
    // over one floor.
    frame
        .buffer_mut()
        .set_style(body, Style::new().bg(theme::PANEL));

    let (air, widths) = columns(body.width);
    let catalog = rows.len();
    let table = Table::new(rows, widths).header(header).column_spacing(air);
    frame.render_stateful_widget(table, body, &mut TableState::new().with_offset(*scroll));
    // The half's own hint legs, read AFTER the clamp (the cursor the
    // rule names is the cursor the body shows) — and under the
    // modal's truth law: a modal owning the keys hides the hints
    // whole. The legs ride to the rule's render, where the compose
    // (the hover's bold) and the targets' recording live.
    let hints = table_hints(driver.focus, catalog, selected_summary, hint.modal_up);
    render_bottom_rule(frame, area, hints, *scroll, hint);
}

/// The table half's own hint legs — its bottom rule's left slot, each
/// leg keeping its own gate (the keybind-table law: a hint only
/// where the verb can work): `↑/↓ select` rides the table half OWNING
/// the arrows (the focused half's law — the tree half's arrows
/// scroll, so the hint would lie) over a catalog to walk (an empty
/// table has no cursor to move); `enter menu` rides the CURSOR's
/// existence ON THE OWNING HALF — Enter is the table half's key
/// (the tree half's Enter is unmapped; the tree is click-inert), so
/// the hint hides with the focus. THE ROW'S QUICK VERBS behind the
/// nav set: `p pin`/`p unpin` over any seated row — the bit naming
/// the toggle's direction, every state welcome — and `r restart`
/// uniform over the daemon's restart gate (the pane rule's set:
/// `Alive`/`Degraded` bounce, `Crashed` revives, `DepsFailed` runs
/// the cascade; the at-rest states hide the leg — the label stays
/// uniform per the rule-slot law, the MENU rows keeping their
/// per-state faces). NO ROW-SCOPED `R revive` — the batch rite
/// keeps its global advertisement alone (the footer's leg, any
/// corpse lights it).
/// And A MODAL UP hides the slot whole — the footer's truth law
/// reaching the panel: the keys the legs name answer the modal.
/// The legs speak [`crate::tui::hint`]'s template — the
/// compose happens at the rule's render, where the hover's bold and
/// the targets' recording live. Pure — the unit tests own the gates.
fn table_hints(
    focus: Half,
    catalog: usize,
    selected: Option<&ProcessSummary>,
    modal_up: bool,
) -> Option<Vec<(&'static str, &'static str)>> {
    if modal_up {
        return None;
    }
    let mut legs: Vec<(&'static str, &'static str)> = Vec::new();
    if focus == Half::Table && catalog > 0 {
        legs.push(("↑/↓", "select"));
    }
    if focus == Half::Table && selected.is_some() {
        legs.push(("enter", "menu"));
    }
    if let Some(summary) = selected.filter(|_| focus == Half::Table) {
        legs.push(("p", if summary.pinned { "unpin" } else { "pin" }));
        if matches!(
            summary.state,
            State::Alive | State::Degraded | State::Crashed(_) | State::DepsFailed
        ) {
            legs.push(("r", "restart"));
        }
    }
    (!legs.is_empty()).then_some(legs)
}

/// The table half's hit-test: which catalog row a click (or the
/// pointer's rest) landed on. The geometry is the render's own read
/// back: the FULL half spends its first two rows on the top rule and
/// the header and its last on the bottom rule (`area.y + 2` opens
/// the glass, `area.y + height − 1` closes it); the BARE tabular
/// body spends its first row on the header alone and keeps no rule
/// in the rect at all — the footer lives outside the body — so the
/// glass is `area.y + 1` through the rect's last row. The scroll
/// window converts the clicked strip to a catalog index — clamped
/// to the catalog, so a click on the below-last-row glass still
/// seats the cursor at the end. `None` off the glass entirely (the
/// rules are chrome; the empty catalog has nothing to seat). Pure,
/// so the geometry is unit-tested without a terminal.
pub(super) fn table_hit(
    area: Rect,
    scroll: usize,
    len: usize,
    row: u16,
    bare: bool,
) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let first = area.y + if bare { 1 } else { 2 };
    let floor = if bare {
        area.y.saturating_add(area.height)
    } else {
        area.y.saturating_add(area.height.saturating_sub(1))
    };
    if row < first || row >= floor {
        return None;
    }
    Some(((row - first) as usize).saturating_add(scroll).min(last))
}

/// The bottom rule with the scroll needle hugging the right edge —
/// `↑ N` once the view is scrolled, bare body otherwise (a top-of-
/// half owes no needle) — and, table-half days, the hint legs hugging
/// the LEFT edge behind `══` (the template's own face): the
/// half's own keybinds, advertised only where they can work (the
/// keybind-table law). At narrow widths the hints truncate FIRST —
/// the cut never splits a glyph — retiring whole when nothing fits;
/// the needle keeps its own floor (below needle + 8 the row runs
/// bare, the needle retiring rather than cramp).
fn render_bottom_rule(
    frame: &mut Frame,
    area: Rect,
    legs: Option<Vec<(&'static str, &'static str)>>,
    scroll: usize,
    hint: &mut crate::tui::hint::HintSink,
) {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let needle = (scroll > 0)
        .then(|| format!("↑ {scroll}"))
        .map(|prose| Span::styled(prose, dim));
    let hover = hint.hover;
    let hints = legs
        .as_ref()
        .map(|legs| crate::tui::hint::compose(legs, hover));
    frame.render_widget(
        Paragraph::new(bottom_rule(hints.as_deref(), needle.clone(), area.width)),
        Rect {
            y: area.y + area.height - 1,
            height: 1,
            ..area
        },
    );
    // THE HINTS' TARGETS: the left slot's legs — behind `─══ ` (the
    // cap, the pair, the air: offset 4, the rule's own chrome) —
    // recorded against the rule row, the budget the rule's own
    // arithmetic (both slots' chrome, ten cells, minus the needle's
    // own). A leg the budget cut records nothing — an invisible hint
    // is no target.
    if let Some(legs) = legs {
        let needle_cells = needle.as_ref().map_or(0, |span| span.width()) as u16;
        hint.row(
            &legs,
            area.x + 4,
            area.y + area.height.saturating_sub(1),
            area.width.saturating_sub(10 + needle_cells),
            false,
        );
    }
}

/// One rule row — the house grammar ([`super::monitor`]'s composed
/// rules): the `─` caps, the `═` body, the information keeping its
/// own style behind one space of air — the TITLE rides bare, the
/// grammar's `══ ` before it and ` ` after it its whole air, so the
/// word sits exactly at column 4 (the horde summary's own indent).
/// The dashboard's halves carry
/// the focus in the TITLE (bold where the other half recedes dim),
/// and the info slot may carry FACTS beside the title — the table
/// half's daemon-wide link — joined by the three-cell ` · `; the
/// TAIL slot (the tree's one rule is its only bearer — the table
/// passes `None`) carries the scroll needle hugging the right cap.
/// The accounting: cap, `══`, air, info, air, body, [air, tail, air,
/// `══`], cap — six cells of chrome around the whole information
/// (ten with a tail, the bottom rule's own arithmetic), so the body
/// runs `width − 6 − info` (− tail − 4 more on tail days) and the
/// line lands exactly on the width. THE NARROW
/// CASCADE: the needle wins over the `═` body — the body shrinks to
/// nothing before the tail retires whole (rather cramps than lies,
/// the bottom rule's own law) — and the mid-zone law stands under
/// both: below the rule's minimum the title retires and the body
/// runs bare between the caps, the tail gone with it.
fn top_rule(
    title: &'static str,
    facts: Option<Span<'static>>,
    tail: Option<Span<'static>>,
    focused: bool,
    width: u16,
) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let title_style = if focused {
        Style::new().add_modifier(Modifier::BOLD)
    } else {
        dim
    };
    // THE INFO SLOT: the title, then — facts days — the three-cell
    // join and the facts themselves.
    let info_cells =
        title.width() as u16 + facts.as_ref().map_or(0, |span| span.width() as u16 + 3);
    let tail_cells = tail.as_ref().map_or(0, |span| span.width() as u16);
    let mut spans = vec![Span::styled("─", dim)];
    // THE TAIL'S RULE: ten cells of chrome around info + tail; the
    // body takes what remains (its floor is nothing — the airs merge
    // at the fit's edge). Below the fit the tail retires whole and
    // today's rule runs on.
    if let Some(tail) = tail.filter(|_| width >= info_cells + tail_cells + 10) {
        let body = Span::styled(
            "═".repeat(width as usize - 10 - info_cells as usize - tail_cells as usize),
            dim,
        );
        spans.push(Span::styled("══ ", dim));
        spans.push(Span::styled(title, title_style));
        if let Some(facts) = facts {
            spans.push(Span::styled(" · ", dim));
            spans.push(facts);
        }
        spans.push(Span::styled(" ", dim));
        spans.push(body);
        spans.push(Span::styled(" ", dim));
        spans.push(tail);
        spans.push(Span::styled(" ", dim));
        spans.push(Span::styled("══", dim));
        spans.push(Span::styled("─", dim));
        return Line::from(spans);
    }
    if width < info_cells + 8 {
        if width >= 2 {
            spans.push(Span::styled("═".repeat(width as usize - 2), dim));
            spans.push(Span::styled("─", dim));
        }
        return Line::from(spans);
    }
    let body = Span::styled("═".repeat(width as usize - 6 - info_cells as usize), dim);
    spans.push(Span::styled("══ ", dim));
    spans.push(Span::styled(title, title_style));
    if let Some(facts) = facts {
        spans.push(Span::styled(" · ", dim));
        spans.push(facts);
    }
    spans.push(Span::styled(" ", dim));
    spans.push(body);
    spans.push(Span::styled("─", dim));
    Line::from(spans)
}

/// THE NET RULE'S GATE: whether the horde holds something running —
/// the link facts only speak while a child serves or a walk moves.
/// Every row at rest — idle, banished, crashed, deps-failed — hides
/// them, the empty catalog hiding vacuously; any `*-ing` state
/// counts as running (work in flight, and `rising`'s child may
/// already pull traffic), as do alive/degraded. Pure over the
/// summaries; the daemon keeps sampling and the wire carries the
/// rates regardless — this gates the DISPLAY, nothing else.
fn net_running(summaries: &[ProcessSummary]) -> bool {
    summaries.iter().any(|row| {
        !matches!(
            row.state,
            State::Idle | State::Banished | State::Crashed(_) | State::DepsFailed
        )
    })
}

/// The table half's rule facts: the daemon-wide link —
/// `net ↓ X ↑ Y`, down first (received), up second (transmitted).
/// THE MACHINE'S OWN, not a child's: per-process network IO has no
/// public API on this platform, so the honest scope is the frame's
/// one fact. Dim, like the rule's fill.
fn net_facts(stats: &StatsFrame) -> Span<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    Span::styled(
        format!(
            "net ↓ {} ↑ {}",
            status::humanize_rate(stats.net_down_bps),
            status::humanize_rate(stats.net_up_bps)
        ),
        dim,
    )
}

/// The bottom rule, two-slot: the hint legs hug the LEFT edge behind
/// `══` (`─══ ↑/↓ select ═══════ ↑ 3 ══─` — the house grammar), the
/// scroll needle hugs the RIGHT edge before `══`. The hints truncate
/// first (both slots' chrome is ten cells plus the needle; nothing
/// left for even one cell retires the hints whole — the needle keeps
/// the row's job); the needle's own floor stands (`width < needle +
/// 8` runs the row bare). The accounting: cap, [`══`, air, hints,
/// air], body, [air, needle, air], `══`, cap. Either way the line
/// lands exactly on the width. Pure — the tests own the arithmetic.
fn bottom_rule(
    hints: Option<&[Span<'static>]>,
    needle: Option<Span<'static>>,
    width: u16,
) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let needle_cells = needle.as_ref().map_or(0, |span| span.width() as u16);
    let mut spans = vec![Span::styled("─", dim)];
    if width < 8 || (needle.is_some() && width < needle_cells + 8) {
        if width >= 2 {
            spans.push(Span::styled("═".repeat(width as usize - 2), dim));
            spans.push(Span::styled("─", dim));
        }
        return Line::from(spans);
    }
    // The hints' budget: both slots' chrome (10) plus the needle;
    // nothing left retires them whole (the cut never splits a glyph).
    let hints = hints.and_then(|spans| {
        let budget = width.saturating_sub(10 + needle_cells);
        let cut = super::monitor::truncate_spans(spans, budget);
        cut.iter()
            .map(|span| span.width())
            .sum::<usize>()
            .gt(&0)
            .then_some(cut)
    });
    let hint_cells = hints
        .as_ref()
        .map(|spans| spans.iter().map(|span| span.width() as u16).sum::<u16>())
        .unwrap_or(0);
    // The body fills whatever the slots leave: cap + `══` + cap is the
    // bare floor (4); the needle spends its cells and two airs; the
    // hints spend theirs and their four (`══` pair included).
    let body = Span::styled(
        "═".repeat(
            width as usize
                - 4
                - if needle.is_some() {
                    needle_cells as usize + 2
                } else {
                    0
                }
                - if hints.is_some() {
                    hint_cells as usize + 4
                } else {
                    0
                },
        ),
        dim,
    );
    if let Some(hints) = hints {
        spans.push(Span::styled("══", dim));
        spans.push(Span::styled(" ", dim));
        spans.extend(hints);
        spans.push(Span::styled(" ", dim));
    }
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
