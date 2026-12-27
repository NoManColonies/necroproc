//! The table's pure row builders: the header over the budgets, the
//! summary's truth joined with the frame's telemetry — the words the
//! widget paints, one fn for every caller that speaks the table's
//! vocabulary.

use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Span;
use ratatui::widgets::Cell;
use ratatui::widgets::Row;

use super::Entry;
use crate::cli::glyphs::Glyphs;
use crate::cli::status;
use crate::entity::State;
use crate::tui::monitor::state_style;
use crate::tui::theme;
use crate::wire::ProcessStats;
use crate::wire::ProcessSummary;
use crate::wire::StatsFrame;

/// A dim cell — the fact columns' face (the name and the state word
/// wear their own).
fn dim_cell(text: impl Into<String>) -> Cell<'static> {
    Cell::from(Span::styled(
        text.into(),
        Style::new().add_modifier(Modifier::DIM),
    ))
}

/// The table's state word: [`status::state_text`] with the crash
/// reason elided — THE one vocabulary everywhere else (the degraded
/// faces speak the terse words globally now), the column's budget
/// holding every state word whole. The crash's elision is the one
/// divergence: the reason's story is the tree's and the monitor's to
/// tell.
pub(super) fn state_cell(state: &State) -> String {
    match state {
        State::Crashed(_) => String::from("crashed"),
        other => status::state_text(other.clone()),
    }
}

/// The header row: the columns' names in their budgets' order, dim —
/// the gutter and the pin columns headerless.
pub(in crate::tui) fn table_header(disk: bool) -> Row<'static> {
    let cells = [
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
    ];
    Row::new(
        cells
            .into_iter()
            .chain(disk.then(|| dim_cell("disk")))
            .chain([dim_cell("")]),
    )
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
    disk: bool,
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
            Style::new().fg(theme::pin()),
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
    let cells = [
        mark_cell,
        pin_cell,
        Cell::from(super::workspace::labels(summary).1.to_owned()),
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
    ];
    let pair = disk.then(|| {
        dim_cell(
            stats
                .map(|row| status::humanize_pair(row.disk_read_bytes, row.disk_written_bytes))
                .unwrap_or_else(dash),
        )
    });
    Row::new(cells.into_iter().chain(pair).chain([tail_cell]))
}

/// The whole table: one row per visible process or workspace — the seated
/// category's subset under a filter, the whole catalog at `<no
/// filter>` (the caller's list IS the view; the seat's walk, the
/// hit-test, and the quick verbs address this same index space) —
/// each row wearing its stripe — even rows the panel's lighter
/// stripe, odd rows the panel's floor. THE STRIPES ARE CONTINUOUS:
/// the widget paints the row's style across its whole strip — the
/// column gaps included — so a stripe is one unbroken band; the floor
/// shows only where no row sits (the header's row, the
/// below-last-row glass — the half paints it under everything). THE
/// MARKS, NOT A BACKDROP: the selection keeps its stripe and speaks
/// the gutter's yellow `>` — no inverted bar (the chooser's own
/// doc); the hover speaks the cyan `>` and the end's cyan `<` — and
/// hover wins the gutter when both land on one row (the chooser
/// law).
pub(in crate::tui) fn table_rows(
    entries: &[Entry<'_>],
    stats: &StatsFrame,
    glyphs: &Glyphs,
    selected: Option<usize>,
    hover: Option<usize>,
    disk: bool,
) -> Vec<Row<'static>> {
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            // THE MARKS: the hovered row wears cyan at both ends —
            // the gutter's `>` even over the selection's yellow (the
            // chooser law: the pointer's word is the fresher) — the
            // selected row's yellow `>` rides where the hover doesn't.
            let mark = if hover == Some(index) {
                Some(theme::working())
            } else if selected == Some(index) {
                Some(theme::caret())
            } else {
                None
            };
            let tail = (hover == Some(index)).then_some(theme::working());
            // THE STRIPE PLAIN: the shades alternate, nothing lits —
            // the marks carry the cursor now.
            let shade = if index % 2 == 0 {
                theme::panel_stripe()
            } else {
                theme::panel()
            };
            match entry {
                Entry::Process(summary) => {
                    let row = stats.processes.iter().find(|row| row.name == summary.name);
                    table_row(summary, row, glyphs, mark, tail, disk)
                }
                Entry::Marker { name, folded } => {
                    let arrow = if *folded { "▶\u{fe0e}" } else { "▼" };
                    let style = mark.map_or_else(
                        || Style::new().add_modifier(Modifier::DIM),
                        |c| Style::new().fg(c),
                    );
                    // Empty cells must occupy one column; Default spans zero.
                    let mut cells = vec![Cell::from(""); if disk { 12 } else { 11 }];
                    if mark.is_some() {
                        cells[0] = Cell::from(Span::styled(">", style));
                    }
                    cells[1] = Cell::from(Span::styled(arrow, style));
                    cells[2] = Cell::from(Span::styled((*name).to_owned(), style));
                    if tail.is_some() {
                        *cells.last_mut().unwrap() = Cell::from(Span::styled("<", style));
                    }
                    Row::new(cells)
                }
            }
            .style(Style::new().bg(shade))
        })
        .collect()
}
