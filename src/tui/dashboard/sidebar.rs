//! The category sidebar's pure face: the column's rows (`<no
//! filter>` first, then the registry's `name · N` faces), its width
//! arithmetic, its hit-test, and the filter's catalog view — the one
//! vocabulary every surface (the render, the keys, the mouse) speaks,
//! pure so the whole model is unit-tested without a terminal.

use std::collections::BTreeSet;

use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;

use crate::entity::ProcessName;
use crate::wire::CategorySummary;
use crate::wire::ProcessSummary;

use super::theme;
use super::tree::selected;

/// THE WIDTH GATE: the sidebar renders only past this many cells —
/// below it the column is absent, the filter is RESET to `<no
/// filter>` (an invisible filter is a trap the operator can neither
/// see nor clear), and the focus can never stand on it. The gate is
/// the dashboard's content width — the column's presence is a
/// function of width alone, so the dashboard's geometry never shifts
/// under a config apply.
pub(in crate::tui) const SIDEBAR_MIN_COLS: u16 = 120;

/// The column's cap: a wide registry never eats the tree half past
/// this — the rows truncate honestly (the renderer clips), the way
/// every budgeted fact speaks.
pub(in crate::tui) const SIDEBAR_CAP: u16 = 28;

/// The column's floor: the rule's own minimum — the `categories`
/// title and its chrome (the grammar retires a title below its fit;
/// a ruleless column would be an unnamed face). The width is the
/// widest row clamped between this and the cap.
pub(in crate::tui) const SIDEBAR_FLOOR: u16 = 18;

/// THE COLUMN'S ROWS: `<no filter>` first — the DEFAULT SEAT, nothing
/// selected — then the registry in its resolved order, each row the
/// item-50 face (`name · N`, the count dim beside the name). The
/// seated row speaks the table's own caret law: the head `>` and the
/// tail `<` in the selection's yellow, every other row spending its
/// blank head cell (the text column never shifts — the caret hangs
/// outside it). An empty registry is ONE row, the lone `<no
/// filter>`: the column's presence is width's business alone. Pure,
/// unit-tested.
pub(in crate::tui) fn sidebar_rows(
    seat: usize,
    categories: &[CategorySummary],
) -> Vec<Line<'static>> {
    let mut rows = Vec::with_capacity(categories.len() + 1);
    rows.push(row_line(
        0 == seat,
        &[Span::raw(String::from("<no filter>"))],
    ));
    for (index, category) in categories.iter().enumerate() {
        let text = vec![
            Span::raw(category.name.to_string()),
            Span::styled(
                format!(" · {}", category.members.len()),
                Style::new().add_modifier(Modifier::DIM),
            ),
        ];
        rows.push(row_line(index + 1 == seat, &text));
    }
    rows
}

/// One row: the head cell (`> ` seated, blanks otherwise), the text
/// whole, the tail (` <`) seated-only — the seat's head and tail
/// bookend the row the way the table's gutter and end cells do.
fn row_line(seated: bool, text: &[Span<'static>]) -> Line<'static> {
    let caret = Style::new().fg(theme::CARET);
    let mut spans = Vec::with_capacity(text.len() + 2);
    spans.push(if seated {
        Span::styled(String::from("> "), caret)
    } else {
        Span::raw(String::from("  "))
    });
    spans.extend(text.iter().cloned());
    if seated {
        spans.push(Span::styled(String::from(" <"), caret));
    }
    Line::from(spans)
}

/// The column's width: the widest row's own (the seated row is the
/// widest form — head, text, tail) — the caller clamps to the cap.
/// Pure, unit-tested.
pub(in crate::tui) fn sidebar_width(rows: &[Line<'static>]) -> u16 {
    rows.iter().map(|row| row.width()).max().unwrap_or(0) as u16
}

/// THE COLUMN'S HIT-TEST: which row a click landed on. The rule row
/// is chrome; the body's rows map through the scroll window, a click
/// on the below-last-row glass clamping to the end (the table's own
/// law), `None` off the column entirely. Pure, so the geometry is
/// unit-tested without a terminal.
pub(in crate::tui) fn sidebar_hit(
    area: Rect,
    scroll: usize,
    len: usize,
    row: u16,
) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let first = area.y + 1;
    let floor = area.y.saturating_add(area.height);
    if row < first || row >= floor {
        return None;
    }
    Some(((row - first) as usize).saturating_add(scroll).min(last))
}

/// THE FILTER'S CATALOG VIEW: the summaries the seated category
/// selects, in catalog order — the table's rows, the seat's walk, the
/// hit-test's index space (`None` selects everything: the unfiltered
/// catalog, the old law bit-for-bit). The chrome counts stay global —
/// this is the view, not the world. Pure, unit-tested.
pub(in crate::tui) fn filtered_catalog<'a>(
    summaries: &'a [ProcessSummary],
    filter: Option<&BTreeSet<ProcessName>>,
) -> Vec<&'a ProcessSummary> {
    summaries
        .iter()
        .filter(|summary| selected(summary, filter))
        .collect()
}
