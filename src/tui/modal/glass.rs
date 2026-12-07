//! The chooser glass's geometry — the content-fit size and the
//! keys' hint, shared by every chooser's render (the dropdown, the
//! presets picker, the verb menu, the confirm glass) — and the
//! diary's hint beside them, the same corner of its own glass.
//! Split beside the modal's other pieces (the house tests-file
//! pattern; the file law).

use ratatui::layout::Rect;
use ratatui::text::Line;
use unicode_width::UnicodeWidthStr;

/// The choosers' content-fit size: whichever is wider — the rows
/// (highlight gutter + borders) or the title (which draws inside the
/// top border and clips otherwise) — tall by the rows' count plus
/// borders, clipped to the area. The HOVERED row measures two wider
/// (its wrap's ` <` tail): a wrap clipped is a wrap half-true, the
/// hint floor's own law. [`crate::tui::modal::Kind`]'s render paths'
/// shared geometry.
pub(super) fn list_size(
    area: Rect,
    title: &str,
    rows: &[Line<'static>],
    hover: Option<usize>,
) -> (u16, u16) {
    let rows_width = rows
        .iter()
        .enumerate()
        .map(|(index, row)| row.width() as u16 + if hover == Some(index) { 2 } else { 0 })
        .max()
        .unwrap_or(0);
    let width = (rows_width + 4)
        .max(title.width() as u16 + 2)
        // The hint holds the floor: a glass narrower than its own
        // affordance would clip the words into a lie (the walk
        // dialog's own law — the glass fits its content).
        .max(chooser_hint_width() + 2)
        .min(area.width);
    let height = (rows.len() as u16 + 2).min(area.height);
    (width, height)
}

/// The chooser hint's legs — the corner's one truth, spoken by the
/// hint's own spans ([`chooser_hint`]), the width's floor
/// ([`chooser_hint_width`]), and the targets' recording alike.
pub(super) fn chooser_legs() -> Vec<(&'static str, &'static str)> {
    vec![("↑/↓", "select"), ("enter", "select"), ("esc", "close")]
}

/// The chooser keys' hint — the bottom border's right corner on
/// EVERY selector glass (the dropdown, the presets picker, the verb
/// menu, the confirm glass): the navigation, the dispatch, the
/// close, in the hint template's own face — key white, action dim,
/// separators dim, right-aligned behind one space of air each end.
/// The hovered leg bolds (colors and width untouched).
pub(super) fn chooser_hint(hovered: Option<usize>) -> Line<'static> {
    Line::from(crate::tui::hint::padded(&chooser_legs(), hovered)).right_aligned()
}

/// The hint's honest measure — [`list_size`]'s floor.
pub(super) fn chooser_hint_width() -> u16 {
    crate::tui::hint::width(&crate::tui::hint::padded(&chooser_legs(), None)) as u16
}

/// The diary hint's legs — the corner's one truth, spoken by the
/// hint's spans and the targets' recording alike.
pub(super) fn diary_legs() -> Vec<(&'static str, &'static str)> {
    vec![("↑/↓", "scroll"), ("esc", "close")]
}

/// The diary keys' hint — the log modal's bottom border's right
/// corner, the same corner the selector glasses speak from: the
/// scroll and the close in the hint template's own face (key white,
/// action dim, separator dim, right-aligned behind one space of air
/// each end). The wheel and the toggle (`L`) stay unadvertised —
/// the surplus keys, like every other glass. The hovered leg bolds.
pub(super) fn diary_hint(hovered: Option<usize>) -> Line<'static> {
    Line::from(crate::tui::hint::padded(&diary_legs(), hovered)).right_aligned()
}
