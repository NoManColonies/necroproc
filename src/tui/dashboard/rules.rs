//! The dashboard's rules: the house grammar's two rows — the top
//! rule (the title, the facts, the needle's tail slot) and the
//! bottom rule (the hint legs' slot and the needle) — plus the one
//! surviving seam painter (the wide face's tree│table divide), the
//! chrome the halves speak, split beside the module (the house
//! tests-file law's mirror).

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Widget;
use unicode_width::UnicodeWidthStr;

use crate::tui::search::Search;
use crate::tui::theme;

/// The bottom rule with the scroll needle hugging the right edge —
/// `↑ N` once the view is scrolled, bare body otherwise (a top-of-
/// half owes no needle) — and the owning half's hint legs hugging
/// the LEFT edge behind `══` (the template's own face): the
/// half's own keybinds, advertised only where they can work (the
/// keybind-table law). At narrow widths the hints truncate FIRST —
/// the cut never splits a glyph — retiring whole when nothing fits;
/// the needle keeps its own floor (below needle + 8 the row runs
/// bare, the needle retiring rather than cramp).
pub(super) fn render_bottom_rule(
    buf: &mut Buffer,
    area: Rect,
    legs: Option<Vec<(&'static str, &'static str)>>,
    scroll: usize,
    hint: &mut crate::tui::hint::HintSink,
) {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let needle = (scroll > 0)
        .then(|| format!("↑ {scroll}"))
        .map(|prose| Span::styled(prose, dim));
    let hover = hint.hovered();
    let hints = legs
        .as_ref()
        .map(|legs| crate::tui::hint::compose(legs, hover));
    Paragraph::new(bottom_rule(hints.as_deref(), needle.clone(), area.width)).render(
        Rect {
            y: area.y + area.height - 1,
            height: 1,
            ..area
        },
        buf,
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

/// One rule row — the house grammar ([`crate::tui::monitor`]'s composed
/// rules): the `─` caps, the `═` body, the information keeping its
/// own style behind one space of air — the TITLE rides bare, the
/// grammar's `══ ` before it and ` ` after it its whole air, so the
/// word sits exactly at column 4 (the horde summary's own indent).
/// The dashboard's halves carry
/// the focus in the TITLE (bold where the other half recedes dim),
/// and the hover in the same slot — CYAN ([`theme::working()`], the
/// pointer resting on the rule row), HOVER WINS where the voices
/// coincide (cyan bold). The info slot may carry FACTS beside the
/// title — the table
/// half's daemon-wide link — joined by the three-cell ` · `; the
/// SEARCH slot rides after the facts (the searchable catalog's input
/// — `/que▏`, WARN while editing, CARET when submitted — the same
/// three-cell join); the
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
/// runs bare between the caps, the tail gone with it — the search
/// slot retiring whole with the info (the input going invisible at
/// tiny widths is the rule's own law).
pub(in crate::tui) fn top_rule(
    title: &'static str,
    facts: Option<Span<'static>>,
    search: Option<Span<'static>>,
    tail: Option<Span<'static>>,
    focused: bool,
    hovered: bool,
    width: u16,
) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let title_style = match (hovered, focused) {
        (true, true) => Style::new()
            .fg(theme::working())
            .add_modifier(Modifier::BOLD),
        (true, false) => Style::new().fg(theme::working()),
        (false, true) => Style::new().add_modifier(Modifier::BOLD),
        (false, false) => dim,
    };
    // THE INFO SLOT: the title, then — facts days — the three-cell
    // join and the facts themselves, then — search days — the input's
    // own three-cell join.
    let info_cells = title.width() as u16
        + facts.as_ref().map_or(0, |span| span.width() as u16 + 3)
        + search.as_ref().map_or(0, |span| span.width() as u16 + 3);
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
        if let Some(search) = search {
            spans.push(Span::styled(" · ", dim));
            spans.push(search);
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
    if let Some(search) = search {
        spans.push(Span::styled(" · ", dim));
        spans.push(search);
    }
    spans.push(Span::styled(" ", dim));
    spans.push(body);
    spans.push(Span::styled("─", dim));
    Line::from(spans)
}

/// THE RULE'S QUERY BUDGET: the cells the rule can spend on the
/// windowed query — [`top_rule`]'s own fit chrome counted back (the
/// cap, the pair, the airs and the body's floor: eight cells; the
/// title; the facts' join and width; the search's own join and
/// slash). [`search_span`] and [`search_caret_cell`] read this one
/// fn — the span's paint and the caret's claim never drift. Pure.
pub(super) fn query_budget(rule_width: u16, title_width: u16, facts_cells: u16) -> u16 {
    rule_width.saturating_sub(title_width + facts_cells + 12)
}

/// THE SEARCH SPAN'S COMPOSER: the input as the rule's info slot
/// speaks it — `/query` styled WARN while EDITING (the attention
/// voice), the query's visible window under the budget (the
/// tail-window law; the trimmed head wearing `…`) — and the seat
/// INSIDE it is not painted: THE REAL CURSOR, the terminal's own
/// caret, rides there while the mode edits, claimed at the frame's
/// tail ([`search_caret_cell`]), CARET when SUBMITTED (the category
/// facts' family — a second filter fact, no cursor: the query is a
/// standing fact then, not a live input). Nothing when the query is
/// empty and the mode off — an idle search is invisible. Pure.
pub(super) fn search_span(search: &Search, budget: u16) -> Option<Span<'static>> {
    if search.editing() {
        let window = crate::tui::search::query_window(search.query(), search.caret(), budget);
        return Some(Span::styled(
            format!("/{}", window.text),
            Style::new().fg(theme::warn()),
        ));
    }
    if search.filtering() {
        return Some(Span::styled(
            format!("/{}", search.query()),
            Style::new().fg(theme::caret()),
        ));
    }
    None
}

/// THE CARET'S OFFSET IN THE RULE: the column from the rule's own
/// origin where the terminal's cursor lands while the mode edits —
/// the painted prefix measured to the caret's boundary
/// ([`query_window`]). None while the mode is off, or where even
/// the windowed span cannot fit ([`top_rule`]'s gate retires the
/// info whole and runs the rule bare — the cursor belongs to no one
/// then). Pure — paired with the composer, the pins hold the pair
/// together.
pub(super) fn search_caret_cell(
    search: &Search,
    rule_width: u16,
    title_width: u16,
    facts_cells: u16,
) -> Option<u16> {
    use unicode_width::UnicodeWidthStr;
    if !search.editing() {
        return None;
    }
    let budget = query_budget(rule_width, title_width, facts_cells);
    let window = crate::tui::search::query_window(search.query(), search.caret(), budget);
    // [`top_rule`]'s own gate, spoken here: the span survives only
    // when the rule fits its info whole (the bare branch paints
    // nothing to claim).
    let info = title_width + facts_cells + 3 + 1 + window.text.width() as u16;
    if rule_width < info + 8 {
        return None;
    }
    Some(1 + 3 + title_width + facts_cells + 3 + 1 + window.caret_cell)
}

/// THE NET RULE'S GATE: whether the horde holds something running —
/// the link facts only speak while a child serves or a walk moves.
/// The bottom rule, two-slot: the hint legs hug the LEFT edge behind
/// `══` (`─══ ↑/↓ select ═══════ ↑ 3 ══─` — the house grammar), the
/// scroll needle hugs the RIGHT edge before `══`. The hints truncate
/// first (both slots' chrome is ten cells plus the needle; nothing
/// left for even one cell retires the hints whole — the needle keeps
/// the row's job); the needle's own floor stands (`width < needle +
/// 8` runs the row bare). The accounting: cap, [`══`, air, hints,
/// air], body, [air, needle, air], `══`, cap. Either way the line
/// lands exactly on the width. Pure — the tests own the arithmetic.
pub(super) fn bottom_rule(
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
        let cut = crate::tui::monitor::truncate_spans(spans, budget);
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

/// THE TREE│TABLE SEAM: one dim `│` between the wide face's middle
/// and right columns, the glass's height whole — the one divide the
/// three columns' face still paints (the sidebar's own seam retired:
/// its panel runs seamless to the tree's edge, the former seam's
/// cell the column's own air). Chrome: it routes nothing (the tree's
/// recede pays its cell; a hit there is the tree's business). The
/// caller sites it; the grammar owns its face.
pub(super) fn render_seam(buf: &mut Buffer, area: Rect) {
    if area.height == 0 {
        return;
    }
    let seam: Vec<Line<'static>> = vec![
        Line::from(Span::styled(
            String::from("│"),
            Style::new().add_modifier(Modifier::DIM),
        ));
        area.height as usize
    ];
    Paragraph::new(seam).render(area, buf);
}
