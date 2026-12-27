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

/// The dialog glass's face — the hybrid border: the SIDES double
/// (`║`), the TOP and BOTTOM single (`─`), the corners `╓ ╖ ╙ ╜`. No
/// [`ratatui::widgets::BorderType`] preset speaks this hybrid (the
/// doubled sides and the single rails mix the `Double` and `Plain`
/// vocabularies), so one const defines it and every dialog's block
/// rides [`ratatui::widgets::Block::border_set`] with it — the
/// choosers ([`super::render`]'s `paint_list`: Confirm, Processes,
/// Presets, Menu), the diary overlay (`render_diary`), and the
/// progress walk dialog ([`crate::tui::progress`]). The splash wears
/// no frame at all — the splash is not a dialog.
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
/// render; the splash's bare word stays bright — the splash is
/// not a dialog.
pub(crate) const DIALOG_BORDER_STYLE: Style = Style::new().add_modifier(Modifier::DIM);

/// The track includes both corners. Keep one free cell even when a
/// single hidden row would round the thumb up to the full height.
pub(in crate::tui) struct Scrollbar {
    pub head: u16,
    pub len: u16,
    travel: u16,
    limit: usize,
}

fn scale(value: usize, range: usize, span: usize) -> usize {
    ((value as u128 * span as u128 + range as u128 / 2) / range as u128) as usize
}

impl Scrollbar {
    pub fn new(glass: Rect, total: usize, offset: usize) -> Option<Self> {
        Self::with_view(
            glass,
            glass.height.saturating_sub(2) as usize,
            total,
            offset,
        )
    }

    pub fn with_view(area: Rect, view: usize, total: usize, offset: usize) -> Option<Self> {
        let track = area.height;
        if area.width == 0 || track < 2 || view == 0 || total <= view {
            return None;
        }
        let limit = total - view;
        let len = (scale(view, total, track as usize) as u16).clamp(1, track - 1);
        let travel = track - len;
        let head = area.y + scale(offset.min(limit), limit, travel as usize) as u16;
        Some(Self {
            head,
            len,
            travel,
            limit,
        })
    }

    pub fn offset(&self, top: u16, row: u16, grab: u16) -> usize {
        let pos = row
            .saturating_sub(top)
            .saturating_sub(grab)
            .min(self.travel);
        scale(pos as usize, self.travel as usize, self.limit)
    }
}

pub(crate) fn paint_scrollbar(
    buf: &mut ratatui::buffer::Buffer,
    glass: Rect,
    total: usize,
    offset: usize,
) {
    let Some(bar) = Scrollbar::new(glass, total, offset) else {
        return;
    };
    let style = Style::new()
        .fg(super::theme::brand())
        .remove_modifier(Modifier::DIM);
    for y in bar.head..bar.head + bar.len {
        let glyph = if y == glass.top() {
            "\u{2512}"
        } else if y == glass.bottom() - 1 {
            "\u{251a}"
        } else {
            "\u{2503}"
        };
        buf[(glass.right() - 1, y)]
            .set_symbol(glyph)
            .set_style(style);
    }
}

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

/// The dialog's dimmed field — the face the whole page recedes to
/// under a glass: the dim voice in the foreground
/// ([`super::theme::dim_text()`]), the page's own wash in the
/// background ([`super::theme::page()`]), `DIM` riding the conventions
/// stack exactly as the footer's dim spans always have (widely
/// supported, graceful under `TERM=dumb`). Runtime-resolved — the
/// palette is the active one, so the dim rides the session's theme.
pub(crate) fn dim_field_style() -> Style {
    Style::new()
        .fg(super::theme::dim_text())
        .bg(super::theme::page())
        .add_modifier(Modifier::DIM)
}

/// The dialog's dimmed field: every cell of the frame the glass does
/// NOT cover patched to [`DIM_FIELD`], in place. The patch rides
/// [`ratatui::buffer::Cell::set_style`]'s exact semantics — the fg/bg
/// REPLACED where the patch speaks them (every color the page gives
/// way, the field one voice), `DIM` ORed into the modifiers, and the
/// standing decorations never removed: bold, italic, underline keep
/// riding under the new colors (a reversed cell keeps reading
/// through — nothing speaks one today, the override simply reads
/// through it if one ever does). NO clear-and-repaint: clearing the
/// field would erase the page — the same post-render patch
/// [`dim_border`] set, the whole field now instead of the perimeter.
/// The voices read the ACTIVE palette at patch time — the theme
/// dialog's breath has the caret row's palette standing, so the
/// field recedes in the CANDIDATE's own voices (the preview is the
/// whole frame's: the page, the glass, and the dim with it). The
/// glass's own cells never walk (the rect is the one
/// exemption), so the speech inside keeps exactly the faces it
/// spoke — the border's own dim, the rows, the corner hint. The
/// throb keeps beating under the dim (a menu up over an in-flight
/// tree still throbs — dimmed, visible): each frame repaints, the
/// patch walks after. And the field IS the dismissable: everything
/// dimmed answers the click that closes — the visual half of the
/// outside-click law. The splash stays out: not a dialog, never
/// through [`super::Kind`]'s render.
pub(crate) fn dim_field(buf: &mut ratatui::buffer::Buffer, glass: Rect) {
    let area = buf.area;
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            if !glass.contains(ratatui::layout::Position { x, y }) {
                buf[(x, y)].set_style(dim_field_style());
            }
        }
    }
}

/// The capped dialog height: 20 cells (18 inner content rows plus the
/// two border rails). Subject dialogs shrink naturally to fit shorter
/// content and cap at `min(DIALOG_MAX_HEIGHT, area.height)` when
/// taller, scrolling inside the capped glass. Exempt: the seated
/// context menu (`Kind::Menu`), the dashboard's seated preset chooser
/// (`Kind::Presets` with an anchor), and the debug log diary
/// (`Kind::Logs`, ~90% of the terminal).
pub(crate) const DIALOG_MAX_HEIGHT: u16 = 20;

/// The capped dialog height for `rows` content rows inside `area`:
/// `(rows + 2).min(DIALOG_MAX_HEIGHT).min(area.height)`.
pub(crate) fn dialog_height(rows: usize, area: Rect) -> u16 {
    (rows.saturating_add(2).min(u16::MAX as usize) as u16)
        .min(DIALOG_MAX_HEIGHT)
        .min(area.height)
}

/// The choosers' content-fit width: whichever is wider — the rows
/// (highlight gutter + borders), the title (which draws inside the
/// top border and clips otherwise), the corner hint, or the standing
/// floor — clipped to `area.width`. The HOVERED row measures two wider
/// (its wrap's ` <` tail): a wrap clipped is a wrap half-true, the
/// hint floor's own law.
fn list_width(
    area: Rect,
    title: &Line<'static>,
    rows: &[Line<'static>],
    hover: Option<usize>,
    hint_width: u16,
    floor_width: u16,
) -> u16 {
    let rows_width = rows
        .iter()
        .enumerate()
        .map(|(index, row)| row.width() as u16 + if hover == Some(index) { 2 } else { 0 })
        .max()
        .unwrap_or(0);
    (rows_width + 4)
        .max(title.width() as u16 + 2)
        // The hint holds the floor: a glass narrower than its own
        // affordance would clip the words into a lie (the walk
        // dialog's own law — the glass fits its content). The floor
        // is the glass's OWN corner's width — the chooser family and
        // the category dialog speak different maps.
        .max(hint_width + 2)
        .max(floor_width + 2)
        .min(area.width)
}

/// The centered choosers' size: content-fit width ([`list_width`])
/// paired with the capped height ([`dialog_height`] — at most 20 cells
/// or `area.height`). Shared by `Processes`, centered `Presets`,
/// `Categories`, and `Confirm`. THE TWO FLOORS: `floor_width` — the
/// search mode's shorter corner never collapses the glass's width —
/// and `floor_rows` — the searchable dropdown's query never shrinks
/// its glass's height (the searched rows ride under it bare; the
/// callers without a search pass 0). Both floors ride `dialog_height`'s
/// cap and screen clamp exactly as real rows do.
pub(super) fn list_size(
    area: Rect,
    title: &Line<'static>,
    rows: &[Line<'static>],
    hover: Option<usize>,
    hint_width: u16,
    floor_width: u16,
    floor_rows: usize,
) -> (u16, u16) {
    let width = list_width(area, title, rows, hover, hint_width, floor_width);
    let height = dialog_height(rows.len().max(floor_rows), area);
    (width, height)
}

/// The seated choosers' size: content-fit width ([`list_width`]) and
/// UN-CAPPED content-fit height (clipped only by `area.height`).
/// Exempt from [`DIALOG_MAX_HEIGHT`] — used by the dashboard's seated
/// context menu (`Kind::Menu`) and row-seated preset dialog
/// (`Kind::Presets` with an anchor).
pub(super) fn seated_list_size(
    area: Rect,
    title: &Line<'static>,
    rows: &[Line<'static>],
    hover: Option<usize>,
    hint_width: u16,
) -> (u16, u16) {
    let width = list_width(area, title, rows, hover, hint_width, 0);
    let height = (rows.len().saturating_add(2).min(u16::MAX as usize) as u16).min(area.height);
    (width, height)
}

/// The chooser hint's legs — the corner's one truth, spoken by the
/// corner line's spans ([`paint_list`]'s parameter), the width's
/// floor ([`list_size`]'s parameter), and the targets' recording
/// alike.
pub(super) fn chooser_legs() -> Vec<(&'static str, &'static str)> {
    vec![("↑/↓", "select"), ("enter", "select"), ("esc", "close")]
}

/// The standing search's idle corner — the chooser legs with the esc
/// leg speaking its next truth: `esc clear` (the ladder's first step
/// — the close rides the SECOND esc, so `esc close` while a value
/// stands would advertise a lie). The walk and the dispatch legs
/// keep their words.
pub(super) fn chooser_standing_legs() -> Vec<(&'static str, &'static str)> {
    vec![("↑/↓", "select"), ("enter", "select"), ("esc", "clear")]
}

/// The chooser family's width floor — the REGULAR corner's padded
/// measure, the width a searchable glass never shrinks below (the
/// search mode's two verbs measure shorter: without the floor,
/// opening the mode would collapse the glass and let the layout
/// jump; with it, the mode opens inside the standing shape). The
/// searchable dropdown's own [`list_size`] floor — the width's twin
/// is `floor_rows`, the height the standing query never shrinks.
pub(super) fn chooser_floor_width() -> u16 {
    crate::tui::hint::width(&crate::tui::hint::padded(&chooser_legs(), None)) as u16
}

/// The search mode's legs — the corner's face while the mode edits:
/// the standing keybinds hidden whole, the mode's two verbs alone,
/// in that order (the searchable catalog's own law; both surfaces —
/// the dropdown's corner and the table's bottom rule — speak the
/// same two).
pub(super) fn search_legs() -> Vec<(&'static str, &'static str)> {
    vec![("esc", "cancel"), ("enter", "submit")]
}

/// The category dialog's corner legs — its own verb map, the
/// dispatch's truth (`p` pin, `P` unpin, `esc` close; Enter plays no
/// part there, so no row speaks it).
pub(super) fn categories_legs() -> Vec<(&'static str, &'static str)> {
    vec![("p", "pin"), ("P", "unpin"), ("esc", "close")]
}

/// The scrollable body dialogs' corner legs: `esc close` always —
/// `↑/↓ scroll` joining only while the content overflows the glass
/// (the chooser dropdown's own law: the hint advertises only what
/// answers). Shared by `Hints`, `Progress`, and `Operations`.
pub(crate) fn scroll_legs(overflowing: bool) -> Vec<(&'static str, &'static str)> {
    if overflowing {
        vec![("↑/↓", "scroll"), ("esc", "close")]
    } else {
        vec![("esc", "close")]
    }
}
