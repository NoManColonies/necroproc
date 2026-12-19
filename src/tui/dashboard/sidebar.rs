//! The category sidebar: the column's whole face — its rows (`<no
//! filter>` first, then the registry's `name · N` faces), its width
//! arithmetic, its hit-test, the filter's catalog view, and its
//! glass (the rule — the column's own chrome-less face —, the
//! recessed floor grown over the rule row and across the retired
//! seam's cell, the focused quick verbs' floating hint row) — the
//! one vocabulary every surface (the render, the keys, the mouse)
//! speaks. The arithmetic is pure so the whole model is unit-tested
//! without a terminal; the render is the pure face's own drawing.

use std::collections::BTreeSet;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Widget;

use unicode_width::UnicodeWidthStr;

use crate::entity::ProcessName;
use crate::wire::CategorySummary;
use crate::wire::ProcessSummary;

use super::theme;
use super::tree::selected;
use crate::tui::driver::settle_view;
use crate::tui::search::Search;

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

/// The column's floor: the `categories` title at its seat — the
/// word at column 4, air its only chrome either side — with room
/// for the rows' `name · N` faces. The width is the widest row
/// clamped between this and the cap.
pub(in crate::tui) const SIDEBAR_FLOOR: u16 = 18;

/// THE COLUMN'S ROWS: `<no filter>` first — the DEFAULT SEAT, nothing
/// selected — then the registry in its resolved order, each row the
/// item-50 face (`name · N`, the count dim beside the name). THE
/// MARKS are the table's own law, split by the pointer: the SEATED
/// row speaks the gutter's single yellow `>` ([`theme::caret()`]) —
/// no tail, no inverted bar; the HOVERED row speaks the cyan `>` and
/// the cyan tail `<` ([`theme::working()`]) — and ONLY while the
/// pointer rests there (the carets are the hover's whole voice);
/// hover wins the head when both land on one row (the chooser law);
/// every other row spends its blank head cell — the text column
/// never shifts, the carets hang outside it. An empty registry is
/// ONE row, the lone `<no filter>`: the column's presence is width's
/// business alone. Pure, unit-tested.
pub(in crate::tui) fn sidebar_rows(
    seat: usize,
    hover: Option<usize>,
    categories: &[CategorySummary],
) -> Vec<Line<'static>> {
    let mut rows = Vec::with_capacity(categories.len() + 1);
    rows.push(row_line(
        0 == seat,
        Some(0) == hover,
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
        rows.push(row_line(index + 1 == seat, Some(index + 1) == hover, &text));
    }
    rows
}

/// One row: the head cell (`> ` seated — yellow — or hovered — cyan,
/// the hover's word the fresher; blanks otherwise), the text whole,
/// the tail (` <`) hovered-only — the table's gutter-and-end law,
/// the seat's tail retired (the chooser's own doc). Pure sight.
fn row_line(seated: bool, hovered: bool, text: &[Span<'static>]) -> Line<'static> {
    let mut spans = Vec::with_capacity(text.len() + 3);
    if hovered {
        let caret = Style::new().fg(theme::working());
        spans.push(Span::styled(String::from("> "), caret));
        spans.extend(text.iter().cloned());
        spans.push(Span::styled(String::from(" <"), caret));
    } else if seated {
        spans.push(Span::styled(
            String::from("> "),
            Style::new().fg(theme::caret()),
        ));
        spans.extend(text.iter().cloned());
    } else {
        spans.push(Span::raw(String::from("  ")));
        spans.extend(text.iter().cloned());
    }
    Line::from(spans)
}

/// The column's width: the widest row plus THE TAIL'S RESERVE — the
/// two cells any row's hover carets may grow into — so the column
/// never shifts on a hover or a seat (the geometry is the registry's
/// business alone). The caller clamps to the floor and the cap. Pure,
/// unit-tested.
pub(in crate::tui) fn sidebar_width(rows: &[Line<'static>]) -> u16 {
    rows.iter().map(|row| row.width()).max().unwrap_or(0) as u16 + 2
}

/// THE COLUMN'S HIT-TEST: which row a click landed on. The rule row
/// and the float row are chrome (the float's own cells answer its
/// hint targets alone); the body's rows map through the scroll
/// window — the body spending the rect's rows between the rule and
/// the float — a click on the below-last-row glass clamping to the
/// end (the table's own law), `None` off the column entirely. Pure,
/// so the geometry is unit-tested without a terminal.
pub(in crate::tui) fn sidebar_hit(
    area: Rect,
    scroll: usize,
    len: usize,
    row: u16,
) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let first = area.y + 1;
    let floor = area.y.saturating_add(area.height.saturating_sub(1));
    if row < first || row >= floor {
        return None;
    }
    Some(((row - first) as usize).saturating_add(scroll).min(last))
}

/// THE FILTER'S CATALOG VIEW: the summaries the seated category
/// selects, in catalog order — the table's rows, the seat's walk, the
/// hit-test's index space (`None` selects everything: the unfiltered
/// catalog, the old law bit-for-bit) — narrowed further by the
/// search's query (the ONE derivation: the walk, the hit-test, the
/// render, and the mouse's routing all read the searched set, no
/// second index space). The category filter composes: search narrows
/// WITHIN the seated subset. The chrome counts stay global — this is
/// the view, not the world. Pure, unit-tested.
pub(in crate::tui) fn filtered_catalog<'a>(
    summaries: &'a [ProcessSummary],
    filter: Option<&BTreeSet<ProcessName>>,
    search: &Search,
) -> Vec<&'a ProcessSummary> {
    summaries
        .iter()
        .filter(|summary| selected(summary, filter))
        .filter(|summary| search.matches(summary.name.as_str()))
        .collect()
}
/// THE FLOAT'S OWN GATE: the quick verbs' hint legs (`p pin · P
/// unpin`), spoken only where they can work — the gated-verb law. A
/// MODAL up hides the slot whole (the keys the legs name answer the
/// modal); an UNFOCUSED column advertises nothing (the float is the
/// focused face's own chrome); over `<no filter>` (seat 0) the verbs
/// cannot work — the slot empties; a seat past the shrunken catalog
/// is no seat at all. The legs are UNIFORM labels — the category
/// verbs aim by seat, not by any row's pin bit (the row's own `p`
/// flips its label; the column's does not). Pure, unit-tested.
pub(in crate::tui) fn sidebar_hints(
    focused: bool,
    seat: usize,
    categories: usize,
    modal_up: bool,
) -> Option<Vec<(&'static str, &'static str)>> {
    if modal_up || !focused || seat == 0 || seat > categories {
        return None;
    }
    Some(vec![("p", "pin"), ("P", "unpin")])
}

/// The column's OWN rule: the `categories` title at the house
/// grammar's seat (column 4 — exactly where the tree's and table's
/// words ride) and AIR either side — the chrome the shared grammar
/// paints (`─══ ` and the `══─`/`═` run) retired to whitespace of
/// the same width, the row landing pure: air, the word, air. The
/// grammar's VOICE keeps: bold under the focus, dim beside it — and
/// the pointer's CYAN in the same slot ([`crate::tui::theme`]'s
/// working color, [`top_rule`]'s own ladder), hover winning where it
/// coincides with the focus (cyan bold).
/// Pure, unit-tested.
pub(in crate::tui) fn sidebar_rule(focused: bool, hovered: bool, width: u16) -> Line<'static> {
    let title_style = match (hovered, focused) {
        (true, true) => Style::new()
            .fg(crate::tui::theme::working())
            .add_modifier(Modifier::BOLD),
        (true, false) => Style::new().fg(crate::tui::theme::working()),
        (false, true) => Style::new().add_modifier(Modifier::BOLD),
        (false, false) => Style::new().add_modifier(Modifier::DIM),
    };
    let mut spans = vec![Span::raw(String::from("    "))];
    spans.push(Span::styled(String::from("categories"), title_style));
    let spent = 4 + "categories".width() as u16;
    if width > spent {
        spans.push(Span::raw(" ".repeat((width - spent) as usize)));
    }
    Line::from(spans)
}

/// The sidebar's half: its ONE rule — the top ([`sidebar_rule`], the
/// column's own face) — then the column's rows, left-flush (the
/// caret hangs in the head cell, the text column never shifts), and
/// THE FLOAT: the column's last row carries the focused quick
/// verbs' hint legs — the words alone on the panel floor, NO border
/// grammar — the gated legs present only while the column is
/// focused over a real seat, blank floor otherwise. THE BACKDROP:
/// the WHOLE column recesses on the monitor pane's own floor
/// ([`theme::panel()`]) — from the column's top edge (the rule row
/// under the floor) and out across the retired seam's cell (the
/// recorded rect grown by it, paint and routing alike) — the column
/// reads as one seamless panel, not as loose text on the page. The
/// clamp and the seat's ensure-visible drag settle here — the one
/// site that always runs — the scroll never stranded past the last
/// row, the seat always on the glass; the float row is chrome (the
/// hit-test excludes it), its targets recorded at the render (the
/// strip_hits law).
#[allow(clippy::too_many_arguments)]
pub(in crate::tui) fn render_sidebar_half(
    buf: &mut Buffer,
    area: Rect,
    focused: bool,
    hovered: bool,
    rows: &[Line<'static>],
    seat: usize,
    scroll: &mut usize,
    hint: &mut crate::tui::hint::HintSink,
) {
    if area.height < 3 || area.width == 0 {
        *scroll = 0;
        return;
    }
    // THE CLAMP, then nothing else — the SHARED SETTLE LAW's clamp
    // arm (the table's own, [`crate::tui::driver::settle_view`]):
    // the render CLAMPS ONLY (a shrink can never strand the view
    // past the last row); the seat's drag lives at key time (the
    // keys own the cursor — a drag here would fight the wheel every
    // frame). The float row spends the rect's last row — the body's
    // budget is the height minus the rule and the float, both chrome.
    let budget = (area.height - 2) as usize;
    settle_view(scroll, budget, rows.len(), None);
    let body = Rect {
        y: area.y + 1,
        height: area.height - 2,
        ..area
    };
    // THE PANEL'S FLOOR: the monitor pane's own recess, painted under
    // the rows and the float first — the column's backdrop, not the
    // page's wash.
    buf.set_style(area, Style::new().bg(theme::panel()));
    let view: Vec<Line<'static>> = rows.iter().skip(*scroll).take(budget).cloned().collect();
    Paragraph::new(view).render(body, buf);
    Paragraph::new(sidebar_rule(focused, hovered, area.width))
        .render(Rect { height: 1, ..area }, buf);
    // THE FLOAT: the gated legs, composed on the column's last row —
    // the words alone on the panel floor, the hover's bold riding the
    // template — and their clickable targets recorded against the
    // row (the budget the column's own width; a leg the width cut
    // records nothing — an invisible hint is no target).
    if let Some(legs) = sidebar_hints(focused, seat, rows.len().saturating_sub(1), hint.modal_up) {
        let float = Rect {
            y: area.y + area.height - 1,
            height: 1,
            ..area
        };
        let spans: Vec<Span<'static>> = crate::tui::hint::compose(&legs, hint.hovered());
        Paragraph::new(Line::from(spans)).render(float, buf);
        hint.row(&legs, float.x, float.y, float.width, false);
    }
}
