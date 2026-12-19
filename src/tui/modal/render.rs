//! The modal paint: the chooser lists' shared face (the content-fit
//! glass, the yellow cursor, the hover's cyan wrap, the corner
//! hint's targets), the menu's seated glass, and the diary's
//! near-full overlay — the render side of [`Kind`], split beside the
//! state (the house pattern). The corner hints record their targets
//! through the session's sink here — the geometry settles at the
//! render, the one site that always runs.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Block;
use ratatui::widgets::Borders;
use ratatui::widgets::Clear;
use ratatui::widgets::List;
use ratatui::widgets::ListState;
use ratatui::widgets::Paragraph;

use super::Kind;
use super::diary::Diary;
use super::glass;
use super::theme;
use crate::tui::driver::settle_view;
use crate::tui::text::diary_rows;
use crate::tui::text::tail_rows;

impl Kind {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_list(
        frame: &mut Frame,
        area: Rect,
        title: Line<'static>,
        rows: &[Line<'static>],
        cursor: usize,
        window: &mut Option<usize>,
        hover: Option<usize>,
        hint: &mut crate::tui::hint::HintSink,
        legs: &[(&'static str, &'static str)],
        floor_width: u16,
        floor_rows: usize,
    ) -> Rect {
        let hint_width = crate::tui::hint::width(&crate::tui::hint::padded(legs, None)) as u16;
        let (width, height) = glass::list_size(
            area,
            &title,
            rows,
            hover,
            hint_width,
            floor_width,
            floor_rows,
        );
        let glass = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        };
        Self::paint_list(frame, glass, title, rows, cursor, window, hover, hint, legs);
        glass
    }

    /// The SEATED list: the chooser's content-fit glass with its top
    /// on the anchor — the verb menu's own law, shared with the
    /// presets chooser's row-raised face (one arithmetic, two
    /// glasses). The seat: top on the anchor's row, clamped into the
    /// screen — a walked-onto row at the window's floor slides the
    /// glass up, never off — and the x CENTERED IN THE ANCHOR'S
    /// BAND, the raising panel's own rect: a menu hugs its pane in
    /// the wide face (the stacked faces' band IS the screen, the
    /// arithmetic degenerating to the screen-center those faces
    /// always spoke; a band narrower than the glass left-aligns it
    /// into the band, the band already on-screen).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_seated_list(
        frame: &mut Frame,
        area: Rect,
        title: Line<'static>,
        rows: &[Line<'static>],
        cursor: usize,
        window: &mut Option<usize>,
        hover: Option<usize>,
        hint: &mut crate::tui::hint::HintSink,
        anchor: super::Anchor,
        legs: &[(&'static str, &'static str)],
    ) -> Rect {
        let hint_width = crate::tui::hint::width(&crate::tui::hint::padded(legs, None)) as u16;
        let (width, height) = glass::seated_list_size(area, &title, rows, hover, hint_width);
        let seated = Rect {
            x: anchor.band.x + (anchor.band.width.saturating_sub(width)) / 2,
            y: anchor
                .row
                .max(area.y)
                .min(area.y + area.height.saturating_sub(height)),
            width,
            height,
        };
        Self::paint_list(
            frame, seated, title, rows, cursor, window, hover, hint, legs,
        );
        seated
    }

    /// The glass itself: the clear, the bordered list, the yellow `>`
    /// cursor riding the gutter — the choosers' and the menu's shared
    /// face — and the HOVERED row wrapped in its cyan pair ([`theme::working()`]):
    /// the `<` rides the row's own line (one space of air, hugging
    /// the tail — nothing before it shifts), the `> ` patched into
    /// the two-cell gutter AFTER the render, where the highlight
    /// symbol's blanks already live — a line-level prefix would shove
    /// the hovered row's text two cells past its siblings'. On
    /// coincide the hover wins the gutter: the cursor's yellow yields
    /// until the mouse leaves, then returns. The glass measures the
    /// wrap in ([`list_size`]) — a wrap clipped is a wrap half-true,
    /// the hint's own law.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_list(
        frame: &mut Frame,
        glass: Rect,
        title: Line<'static>,
        rows: &[Line<'static>],
        cursor: usize,
        window: &mut Option<usize>,
        hover: Option<usize>,
        hint: &mut crate::tui::hint::HintSink,
        legs: &[(&'static str, &'static str)],
    ) {
        frame.render_widget(Clear, glass);
        // The dialog's floor: the glass recesses onto the panel's
        // shade over the page's wash — the Clear wipes what the pages
        // painted, the patch lays the dialog's own floor in.
        frame
            .buffer_mut()
            .set_style(glass, Style::new().bg(theme::panel()));
        // The wrap's tail: the hovered row's line grows the one cyan
        // `<` — the rows' snapshot stays pure, the patch lives only
        // in this frame's paint.
        let painted: Vec<Line<'static>> = rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                if hover == Some(index) {
                    let mut spans = row.spans.clone();
                    spans.push(Span::styled(" <", Style::new().fg(theme::working())));
                    Line::from(spans)
                } else {
                    row.clone()
                }
            })
            .collect();
        // THE WINDOW: the STORED window is the truth — the wheel's
        // steps and the keys' settles live there (item 109: the wheel
        // moves the content, the keys own the cursor). The FIRST
        // paint parks it on the cursor (the fresh-from-zero derive —
        // the opening glass seats the cursor it opened on); every
        // paint after runs the CLAMP ONLY and writes the clamped
        // value back — never the drag, which would fight the wheel
        // every frame. The hit-test ([`Kind::chooser_row`]) reads the
        // SAME stored window through the same clamp — paint and
        // hit-test speaking one truth (a scrolled glass maps a click
        // to the PAINTED index).
        let budget = (glass.height as usize).saturating_sub(2);
        let offset = match *window {
            Some(seeded) => {
                let mut clamped = seeded;
                settle_view(&mut clamped, budget, rows.len(), None);
                *window = Some(clamped);
                clamped
            }
            None => {
                let mut parked = 0usize;
                settle_view(&mut parked, budget, rows.len(), Some(cursor));
                *window = Some(parked);
                parked
            }
        };
        let mut state = ListState::default();
        // THE CURSOR'S MARK ONLY WHEN IN VIEW — THE GUTTER ALWAYS:
        // ratatui's own list render drags the offset to make a
        // selected row visible — an ensure-visible of its own, exactly
        // what the law retired from the paint. In view, the selection
        // passes (the adjustment a no-op); drifted out, the mark stays
        // unspoken — the yellow `>` waits for the keys' rescue, the
        // window standing where the wheel and the keys left it. The
        // SPACING PINNED ALWAYS: ratatui's default drops the whole
        // two-cell gutter with the selection — the rows would shift
        // left and the hover's patched carets would land on the text
        // (the operator's catch). The column stands blank instead;
        // only the mark waits.
        if cursor >= offset && cursor < offset + budget {
            state = state.with_selected(Some(cursor)).with_offset(offset);
        } else {
            state = state.with_offset(offset);
        }
        let hint_hover = hint.hovered();
        let corner = Line::from(crate::tui::hint::padded(legs, hint_hover)).right_aligned();
        let list = List::new(painted)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_set(glass::DIALOG_BORDER)
                    .title(title)
                    // The keys' hint: the bottom border's right
                    // corner, the template's own face — the glass's
                    // one constant affordance (the walk dialog's
                    // `esc close`, grown to the chooser's full map;
                    // the category dialog speaks its own verb map
                    // from the same corner). The hovered leg bolds;
                    // the targets record below (the same corner, the
                    // same arithmetic).
                    .title_bottom(corner),
            )
            // The cursor's mark (the operator's ruling): a yellow `>`
            // in the gutter — the rows' own styles stand untouched, no
            // inverted bar. The symbol is a styled Line, so the color
            // rides the prefix alone; the space beside it stays bare
            // alignment. The gutter's spacing is PINNED (the column
            // never collapses — the mark alone waits out of view).
            .highlight_spacing(ratatui::widgets::HighlightSpacing::Always)
            .highlight_symbol(Line::from(vec![
                Span::styled(">", Style::new().fg(theme::caret())),
                Span::raw(" "),
            ]));
        frame.render_stateful_widget(list, glass, &mut state);
        // THE FRAME'S RECEDE: the border glyphs dim after the render
        // — the patch walks the perimeter and dims the face's own
        // glyphs alone, the speech riding the glass (the title, the
        // hint's white keys) keeping exactly the faces it spoke.
        glass::dim_border(frame.buffer_mut(), glass);
        // The wrap's head: the hovered row's two gutter cells speak
        // the cyan — patched after the render, the offset read off
        // the state the widget just wrote (the scroll's truth; the
        // content-fit glass rides offset 0, [`Kind::chooser_row`]'s
        // index law). On coincide this paints OVER the cursor's
        // yellow — the yield is the patch, the return is the patch's
        // absence.
        if let Some(hovered) = hover {
            let y = glass
                .y
                .saturating_add(1 + (hovered as u16).saturating_sub(state.offset() as u16));
            let wrap = Style::new().fg(theme::working());
            let buffer = frame.buffer_mut();
            if let Some(cell) = buffer.cell_mut((glass.x.saturating_add(1), y)) {
                cell.set_symbol(">").set_style(wrap);
            }
            if let Some(cell) = buffer.cell_mut((glass.x.saturating_add(2), y)) {
                cell.set_symbol(" ").set_style(wrap);
            }
        }
        // THE CORNER'S TARGETS: the hint right-aligned in the bottom
        // border's inner row — its first cell sits one air inside the
        // glass's right edge minus the hint's own width (ratatui's
        // right-aligned title arithmetic); the floor law keeps the
        // hint whole, so the budget is the hint's own width. A click
        // on any leg fires its keybind through the real dispatch —
        // the chooser's arrows walk, Enter dispatches the seated
        // choice, Esc closes (the category dialog's legs fire its own
        // verbs — `p`/`P` — through the same replay).
        let width = crate::tui::hint::width(&crate::tui::hint::padded(legs, None)) as u16;
        hint.row(
            legs,
            glass.x + glass.width.saturating_sub(1 + width),
            glass.y + glass.height.saturating_sub(1),
            width,
            true,
        );
    }

    /// The log modal's glass: ~90% of the window, centered (the
    /// ruling) — the same Clear-then-block overlay discipline, the
    /// same title the old pane wore riding in from the seat. Two
    /// seats: offset 0 renders
    /// the live tail exactly as `tail_rows` always has (newest at the
    /// bottom, whole lines, the watched event's tail concession); a
    /// DETACHED offset reads a straight window out of the
    /// wrapped grid ([`diary_rows`]) — rows cut at the glass edges
    /// the way a pager cuts a page — and the title names the
    /// distance from home (`· ↑N`). The bottom border's right corner
    /// names the diary's own keys (`↑/↓ scroll · esc close` — the
    /// wheel and the toggle stay unadvertised). The settle runs
    /// first: the pin's reconciliation and both clamps ride the
    /// render.
    pub(super) fn render_diary(
        diary: &mut Diary,
        frame: &mut Frame,
        area: Rect,
        hint: &mut crate::tui::hint::HintSink,
    ) {
        let width = area.width * 9 / 10;
        let height = area.height * 9 / 10;
        let glass = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        };
        diary.glass = Some(glass);

        frame.render_widget(Clear, glass);
        // The dialog's floor: the same panel shade the other glasses
        // recess onto (the chooser above, the progress walk beside).
        frame
            .buffer_mut()
            .set_style(glass, Style::new().bg(theme::panel()));
        let view = glass.height.saturating_sub(2) as usize;
        let body_width = glass.width.saturating_sub(2);
        let lines = diary.settle(body_width, view);
        let body = if diary.offset == 0 {
            tail_rows(&lines, view, body_width)
        } else {
            let rows = diary_rows(&lines, body_width);
            let end = rows.len() - diary.offset;
            rows[end - view..end].to_vec()
        };
        // The detached seat names its distance from the live edge —
        // the operator's answer to "how far from home am I".
        let title = if diary.offset == 0 {
            diary.title.clone()
        } else {
            format!("{} · ↑{} ", diary.title.trim_end(), diary.offset)
        };
        let hint_hover = hint.hovered();
        let pane = Paragraph::new(body).block(
            Block::default()
                .borders(Borders::ALL)
                .border_set(glass::DIALOG_BORDER)
                .title(title.as_str())
                // The diary earns its hint: the scroll and the close
                // speak from the same corner the selector glasses
                // do (the wheel and the toggle stay unadvertised).
                // The hovered leg bolds; the targets record below.
                .title_bottom(glass::diary_hint(hint_hover)),
        );
        frame.render_widget(pane, glass);
        // The frame's recede: the same post-render dim the choosers
        // ride — the glyphs quiet, the title and the hint's white
        // keys untouched.
        glass::dim_border(frame.buffer_mut(), glass);
        // THE CORNER'S TARGETS: the chooser corner's own arithmetic
        // (right-aligned behind its air, the floor keeping it whole).
        let legs = glass::diary_legs();
        let width = crate::tui::hint::width(&crate::tui::hint::padded(&legs, None)) as u16;
        hint.row(
            &legs,
            glass.x + glass.width.saturating_sub(1 + width),
            glass.y + glass.height.saturating_sub(1),
            width,
            true,
        );
    }

    /// The keybind catalog's glass: content-fit with the WIDE FACE —
    /// a quarter of the screen's width as the floor (documentation
    /// breathes; the words never clip), the widest row, the title,
    /// and the corner hint holding their own floors beneath it —
    /// and centered, the separators NEVER measuring (short flanked
    /// words beside the rows, never a span to fit). The body is the
    /// sections' rows under their flanked-header separators — each
    /// header indented to the page's shared action column, the key
    /// column's own edge — windowed by the scroll seat when the
    /// content overflows the screen. No cursor,
    /// no hover: a [`Paragraph`] paints the words — documentation,
    /// not verbs — and the seat's clamp rides the render (the one
    /// site that always runs, the diary's own shape). The corner
    /// advertises the scroll only while it exists.
    pub(super) fn render_hints(
        frame: &mut Frame,
        area: Rect,
        title: &str,
        sections: &[super::catalog::Section],
        scroll: &mut usize,
        hint: &mut crate::tui::hint::HintSink,
    ) -> Rect {
        let rows_width = sections
            .iter()
            .flat_map(|section| section.rows.iter())
            .map(|row| row.width())
            .max()
            .unwrap_or(0) as u16;
        // The floor speaks the OVERFLOWING corner — the wider map —
        // so the glass fits its affordance whatever the screen's
        // height decides (the hint floor's own law).
        let hint_width =
            crate::tui::hint::width(&crate::tui::hint::padded(&glass::scroll_legs(true), None))
                as u16;
        let width = rows_width
            .saturating_add(2) // borders — no highlight gutter, no cursor
            .max(unicode_width::UnicodeWidthStr::width(title) as u16 + 2)
            .max(hint_width + 2)
            // THE WIDE FACE: the catalog is documentation, not a
            // chooser hugging its longest row — a quarter of the
            // screen's width is its floor, the words breathing wider
            // than their longest leg. The content still holds its own
            // floor: a glass narrower than its words would clip them
            // into a lie (the hint floor's own law).
            .max(area.width / 4)
            .min(area.width);
        // The flat body: per section, its header flanked at the page's
        // shared action column (the key column's own edge), then its
        // rows.
        let mut body: Vec<Line<'static>> = Vec::new();
        for section in sections {
            body.push(separator_line(
                section.header,
                section.keycol.saturating_add(1),
            ));
            body.extend(section.rows.iter().cloned());
        }
        let height = glass::dialog_height(body.len(), area);
        let glass = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        };
        let view = glass.height.saturating_sub(2) as usize;
        let overflowing = body.len() > view;
        // The seat's clamp: the deepest window holds the body's tail
        // — over-scrolling past it costs nothing, the window simply
        // rests on the last rows.
        *scroll = (*scroll).min(body.len().saturating_sub(view));

        frame.render_widget(Clear, glass);
        // The dialog's floor: the same panel shade every glass
        // recesses onto.
        frame
            .buffer_mut()
            .set_style(glass, Style::new().bg(theme::panel()));
        let hint_hover = hint.hovered();
        let legs = glass::scroll_legs(overflowing);
        let corner = Line::from(crate::tui::hint::padded(&legs, hint_hover)).right_aligned();
        let window: Vec<Line<'static>> = body.iter().skip(*scroll).take(view).cloned().collect();
        let pane = Paragraph::new(window).block(
            Block::default()
                .borders(Borders::ALL)
                .border_set(glass::DIALOG_BORDER)
                .title(title.to_owned())
                // The keys' hint: the bottom border's right corner,
                // the template's own face — the close always, the
                // scroll only while the content overflows. The
                // hovered leg bolds; the targets record below.
                .title_bottom(corner),
        );
        frame.render_widget(pane, glass);
        // The frame's recede: the same post-render dim the choosers
        // ride — the glyphs quiet, the title and the hint's white
        // keys untouched.
        glass::dim_border(frame.buffer_mut(), glass);
        // THE CORNER'S TARGETS: the chooser corner's own arithmetic
        // (right-aligned behind its air, the floor keeping it whole).
        let width = crate::tui::hint::width(&crate::tui::hint::padded(&legs, None)) as u16;
        hint.row(
            &legs,
            glass.x + glass.width.saturating_sub(1 + width),
            glass.y + glass.height.saturating_sub(1),
            width,
            true,
        );
        glass
    }
}

/// The section separator: the header flanked by the dialog border's
/// own rail — `── header ──`, one air each side — the whole word the
/// theme's primary voice ([`theme::brand()`] — the palette names no
/// literal primary; the purple IS the brand). The word never
/// measures and never fills: the caller indents it to the page's
/// shared action column, the glass breathing whatever width remains.
/// Pure, so the shape stays unit-tested.
pub(super) fn separator_line(header: &str, indent: usize) -> Line<'static> {
    Line::from(vec![
        Span::raw(" ".repeat(indent)),
        Span::styled(format!("── {header} ──"), Style::new().fg(theme::brand())),
    ])
}

/// THE COMPOSED TITLE: the dropdown's base title with the search's
/// input riding after it — ` processes · api · /w` — the diary's own
/// composition shape. The input speaks WARN while EDITING (the
/// attention voice), the query's visible window under the budget
/// (the tail-window law; the trimmed head wearing `…`) — and the
/// seat INSIDE it is not painted: THE REAL CURSOR, the terminal's
/// own caret, rides there while the mode edits, claimed at the
/// frame's tail ([`composed_caret_cell`]; the window is
/// [`crate::tui::search::query_window`]'s law), CARET when SUBMITTED
/// (the category facts' family — a second filter fact, no cursor:
/// the query is a standing fact then). An idle search composes
/// nothing — the title as it always was. Pure.
pub(super) fn composed_title(
    base: &str,
    search: &crate::tui::search::Search,
    budget: u16,
) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    if !search.filtering() && !search.editing() {
        spans.push(Span::raw(base.to_owned()));
        return Line::from(spans);
    }
    spans.push(Span::raw(format!("{} · ", base.trim_end())));
    let color = if search.editing() {
        theme::warn()
    } else {
        theme::caret()
    };
    if search.editing() {
        // THE REAL CURSOR'S WINDOW: the query's visible slice under
        // the budget — the caret's seat is the terminal's own, not a
        // painted glyph (the cursor claimed at the frame's tail).
        let window = crate::tui::search::query_window(search.query(), search.caret(), budget);
        spans.push(Span::styled(
            format!("/{}", window.text),
            Style::new().fg(color),
        ));
    } else {
        spans.push(Span::styled(
            format!("/{}", search.query()),
            Style::new().fg(color),
        ));
    }
    Line::from(spans)
}

/// THE WINDOW'S BUDGET, both glass speakers share: the screen's own —
/// the glass fits its title ([`glass::list_width`]'s title floor),
/// clamped at the screen; sizing the window to the screen parks the
/// glass at the clamp while the mode edits instead of chasing the
/// query. The composed prefix and the glass's two borders counted
/// back. The paint and the caret's claim both read this one fn — the
/// claim always matches the paint. Pure.
pub(super) fn window_budget(screen_width: u16, base: &str) -> u16 {
    use unicode_width::UnicodeWidthStr;
    screen_width.saturating_sub(base.trim_end().width() as u16 + 4 + 2)
}

/// THE CARET'S CELL: the column offset from the title's own origin
/// (the glass's inner edge) to where the terminal's cursor lands —
/// the same composition [`composed_title`] speaks, measured to the
/// caret's boundary ([`query_window`]). None while the mode is off —
/// the cursor belongs to no one then. Pure — paired with the
/// composer, the pins hold the pair together.
pub(super) fn composed_caret_cell(
    base: &str,
    search: &crate::tui::search::Search,
    budget: u16,
) -> Option<u16> {
    use unicode_width::UnicodeWidthStr;
    if !search.editing() {
        return None;
    }
    let window = crate::tui::search::query_window(search.query(), search.caret(), budget);
    Some(base.trim_end().width() as u16 + 3 + 1 + window.caret_cell)
}
