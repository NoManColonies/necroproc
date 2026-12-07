//! The chooser glass's geometry — the content-fit size and the
//! keys' hint, shared by every chooser's render (the dropdown, the
//! presets picker, the verb menu, the confirm glass) — and the
//! diary's hint beside them, the same corner of its own glass. The
//! glass's FACE lives here too: [`DIALOG_BORDER`], the hybrid border
//! every dialog draws.
//! Split beside the modal's other pieces (the house tests-file
//! pattern; the file law).

use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::symbols::border;
use ratatui::text::Line;
use unicode_width::UnicodeWidthStr;

/// The dialog glass's face — the hybrid border: the SIDES double
/// (`║`), the TOP and BOTTOM single (`─`), the corners `╓ ╖ ╙ ╜`. No
/// [`ratatui::widgets::BorderType`] preset speaks this hybrid (the
/// doubled sides and the single rails mix the `Double` and `Plain`
/// vocabularies), so one const defines it and every dialog's block
/// rides [`ratatui::widgets::Block::border_set`] with it — the
/// choosers ([`super::render`]'s `paint_list`: Confirm, Processes,
/// Presets, Menu), the diary overlay (`render_diary`), and the
/// progress walk dialog ([`crate::tui::progress`]). The splash's
/// frame stays `Thick` — the splash is not a dialog.
pub(crate) const DIALOG_BORDER: border::Set<'static> = border::Set {
    top_left: "╓",
    top_right: "╖",
    bottom_left: "╙",
    bottom_right: "╜",
    vertical_left: "║",
    vertical_right: "║",
    horizontal_top: "─",
    horizontal_bottom: "─",
};

/// The glass's border voice: DIM — the border glyphs recede, chrome
/// speaking quiet like the page's other chrome (the rules' faces,
/// the hint legs' actions), so the speech riding the glass and the
/// rows inside keep the eye. [`dim_border`] lays it after the
/// render; the splash's `Thick` frame stays bright — the splash is
/// not a dialog.
pub(crate) const DIALOG_BORDER_STYLE: Style = Style::new().add_modifier(Modifier::DIM);

/// The glass's frame dimmed, the speech riding it untouched: a walk
/// over the glass's PERIMETER laying [`DIALOG_BORDER_STYLE`] on the
/// cells whose glyph is one of the hybrid set's own ([`DIALOG_BORDER`])
/// — the borders patch first, the titles and the hint legs render
/// over them, and this walks last — so a border glyph dims while a
/// cell the speech occupies (the title's prose, the hint's white
/// keys) keeps exactly the face it spoke. The interior never meets
/// the perimeter (the block's inner area is inset by the borders),
/// so no row's content can be caught by the walk. The same
/// post-render patch the floor's recess rides
/// ([`crate::tui::progress`]'s own).
pub(crate) fn dim_border(buf: &mut ratatui::buffer::Buffer, glass: Rect) {
    let face = [
        DIALOG_BORDER.top_left,
        DIALOG_BORDER.top_right,
        DIALOG_BORDER.bottom_left,
        DIALOG_BORDER.bottom_right,
        DIALOG_BORDER.vertical_left,
        DIALOG_BORDER.vertical_right,
        DIALOG_BORDER.horizontal_top,
        DIALOG_BORDER.horizontal_bottom,
    ];
    for y in glass.top()..glass.bottom() {
        for x in glass.left()..glass.right() {
            let on_edge = y == glass.top() || y == glass.bottom() - 1;
            let side_reaches = x == glass.left() || x == glass.right() - 1;
            if on_edge || side_reaches {
                let cell = &mut buf[(x, y)];
                if face.contains(&cell.symbol()) {
                    cell.set_style(DIALOG_BORDER_STYLE);
                }
            }
        }
    }
}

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
