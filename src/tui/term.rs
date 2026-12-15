//! The bridge between the daemon's screen truth (vt100 0.18) and the
//! monitor's renderer (tui-term's `PseudoTerminal`). tui-term
//! renders anything that speaks its public [`Screen`]/[`Cell`] traits —
//! its own `vt100` feature pins vt100 0.16, and two vt100s in the tree
//! cannot share a parser — so this module implements the traits for OUR
//! wrapper types, adapted from tui-term's own 0.16 impl (MIT).
//!
//! The wrapper is a WINDOW, not the whole screen: the child's viewport
//! is the daemon's configured rows×cols (24×80 by default), while the
//! pane is whatever the user's terminal gives. Where the pane is
//! bigger than the viewport (a viewer whose window is bigger than the
//! resize seat holder's — the child keeps the holder's geometry), the
//! wrapper answers [`PaneCell::Floor`]: the renderer wipes its whole
//! area before painting, and the pane's margin must carry the panel's
//! recess, never the wipe's bare default. The window anchors at
//! the child's cursor — its bottom rides the line being written, the
//! way a follow-tail viewer does — and clamps into the viewport when
//! the child has barely printed, so a young process's first lines are
//! visible before any scrolling has ever happened. Mouse-wheel
//! scrolling adjusts vt100's OWN scrollback offset —
//! `Screen::cell` speaks already-scrolled coordinates — so the window
//! math is untouched; only the cursor needs care, because
//! `Screen::cursor_position` is the LIVE row and knows nothing of the
//! offset: its window coordinate is the live row RAISED by the offset.
//! The MAPPING stays — the anchor reads it, the window riding the
//! child's cursor row on the live tail — but the MARK is never drawn:
//! [`PaneScreen::hide_cursor`] answers `true`, one seat every renderer
//! of a [`PaneScreen`] obeys (the monitor pane and `attach` alike — a
//! read-only viewer marks a place nobody can type), and the child's
//! own DECTCEM is swallowed with it.
//!
//! Mechanically the window is a per-frame grid of cell REFERENCES —
//! [`PaneScreen`] resolves pane coordinates to child-screen cells once,
//! then hands tui-term borrowed views. No screen data is copied.

use ratatui::buffer::Cell as BufCell;
use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::style::Style;
use tui_term::widget::Cell as CellTrait;
use tui_term::widget::Screen as ScreenTrait;
use vt100::Cell as VtCell;
use vt100::Screen as VtScreen;

use super::theme;

/// A cursor-anchored window onto a child's screen. `height` is the
/// pane's body height; the window shows the `height` rows ENDING at the
/// child's cursor row (inclusive), shifted up when the cursor sits
/// near the viewport's top so the window never underflows.
pub struct PaneScreen<'a> {
    /// The window's cells, row-major: `row * width + col`. Positions
    /// past the child's viewport (a pane bigger than the screen — a
    /// viewer wider or taller than the resize seat holder's window)
    /// hold [`PaneCell::Floor`]: the renderer wipes its whole area
    /// before the first cell, and a skipped position would leave the
    /// wipe standing — the terminal's bare default bared through the
    /// pane's margin. The floor answers instead, the same shade the
    /// child's own default background lands on.
    cells: Vec<PaneCell<'a>>,
    height: u16,
    width: u16,
    /// The child's cursor mapped into window coordinates.
    cursor: (u16, u16),
}

impl<'a> PaneScreen<'a> {
    /// Window the screen to `height`×`width`, anchored at the child's
    /// cursor. A zero-sized pane anchors anywhere (the renderer's loops
    /// run zero times) but stays in bounds.
    pub fn new(screen: &'a VtScreen, height: u16, width: u16) -> Self {
        let offset = window_start(screen, height);
        let mut cells = Vec::with_capacity(usize::from(height) * usize::from(width));
        let (cursor_row, cursor_col) = screen.cursor_position();
        for row in 0..height {
            for col in 0..width {
                cells.push(
                    screen
                        .cell(row + offset, col)
                        .map_or(PaneCell::Floor, PaneCell::Ref),
                );
            }
        }
        // The cursor's coordinate INSIDE the scrolled window: `cell()`
        // speaks scrolled coordinates (vt100's docs — `cell(0, 0)` is the
        // window's top-left AFTER the offset), but `cursor_position()`
        // answers the LIVE row, so the cursor's window position is the
        // live row raised by however many history rows sit above the
        // window top (`scrollback()`). Live (`scrollback() == 0`) this
        // is today's mapping unchanged; the position feeds the anchor
        // — the MARK itself is never drawn (`hide_cursor` below).
        let raised = u32::from(cursor_row) + u32::try_from(screen.scrollback()).unwrap_or(u32::MAX);
        let cursor_row_in_pane = raised.saturating_sub(u32::from(offset));
        Self {
            cells,
            height,
            width,
            cursor: (
                u16::try_from(cursor_row_in_pane).unwrap_or(u16::MAX),
                cursor_col,
            ),
        }
    }
}

impl<'a> ScreenTrait for PaneScreen<'a> {
    type C = PaneCell<'a>;

    fn cell(&self, row: u16, col: u16) -> Option<&Self::C> {
        if row >= self.height || col >= self.width {
            return None;
        }
        Some(&self.cells[usize::from(row) * usize::from(self.width) + usize::from(col)])
    }

    fn hide_cursor(&self) -> bool {
        // THE MARK IS NEVER DRAWN: one answer, every renderer of a
        // `PaneScreen` obeys — the monitor pane and `attach` alike.
        // The pane is read-only to the child (no stdin forwarding), so
        // a cursor there would mark a place nobody can type; the
        // child's own DECTCEM is swallowed with it. The POSITION is
        // still mapped above — the anchor's input — only the mark
        // goes.
        true
    }

    fn cursor_position(&self) -> (u16, u16) {
        self.cursor
    }
}

/// The pane's first visible-grid row — the anchor law in ONE place,
/// shared by the renderer ([`PaneScreen`]) and the freeze dump, so a
/// pane and its hardcopy can never disagree. `cell()`
/// speaks scrolled coordinates, so this is the window's seat on the
/// (possibly scrolled) grid: live, it rides the cursor — bottom on the
/// line being written, shifted up just enough to keep it inside the
/// viewport, so a young process's first lines are visible before any
/// scrolling has ever happened. Scrolled, the cursor is BELOW the
/// window and riding it would pin the pane to the newest rows forever
/// — so the pane seats at the window's TOP instead: the pane shows the
/// history the user actually scrolled to, and the deepest wheel-up
/// reaches the oldest line regardless of pane height. (Crossing from
/// offset 1 back to the live tail re-seats the pane from window-top to
/// cursor — the one seam in the law, the price of a pane smaller than
/// the viewport.)
pub(crate) fn window_start(screen: &VtScreen, height: u16) -> u16 {
    if screen.scrollback() > 0 {
        0
    } else {
        let (rows, _) = screen.size();
        let (cursor_row, _) = screen.cursor_position();
        cursor_row
            .saturating_sub(height.saturating_sub(1))
            .min(rows.get().saturating_sub(height))
    }
}

/// One pane cell: a borrowed view of a child cell, or the pane's own
/// floor where the child's grid ends. The enum exists so the
/// orphan-rule-compliant [`CellTrait`] impl can live beside the
/// windowing logic — the mapping itself is tui-term's own vt100
/// shape, pointed at our 0.18 types.
pub enum PaneCell<'a> {
    /// A child cell inside the viewport.
    Ref(&'a VtCell),
    /// A position past the child's viewport. The renderer wipes its
    /// whole area before painting (the `Clear` opening its render),
    /// so an unanswered position would keep the wipe — bare terminal
    /// default bared through the pane's margin wherever the pane is
    /// bigger than the child's grid (a viewer whose window is bigger
    /// than the resize seat holder's). The floor answers instead,
    /// the same shade the child's default background lands on.
    Floor,
}

/// The cell mapping, adapted from tui-term's vt100 0.16 impl: text and
/// style onto a ratatui buffer cell. The child's colors ARE the pane's
/// colors — a passthrough surface, like the CLI's.
impl CellTrait for PaneCell<'_> {
    fn has_contents(&self) -> bool {
        match self {
            Self::Ref(cell) => cell.has_contents(),
            Self::Floor => false,
        }
    }

    fn apply(&self, cell: &mut BufCell) {
        let Self::Ref(inner) = self else {
            // THE FLOOR'S ANSWER: the panel's recess — the same
            // background the child's own default lands on — never the
            // wipe the renderer opened with.
            cell.set_style(Style::reset().bg(theme::PANEL));
            return;
        };
        if inner.has_contents() {
            cell.set_symbol(inner.contents());
        }

        let mut modifier = Modifier::empty();
        if inner.bold() {
            modifier |= Modifier::BOLD;
        }
        if inner.italic() {
            modifier |= Modifier::ITALIC;
        }
        if inner.underline() {
            modifier |= Modifier::UNDERLINED;
        }
        if inner.inverse() {
            modifier |= Modifier::REVERSED;
        }
        if inner.dim() {
            modifier |= Modifier::DIM;
        }

        let fg = map_color(inner.fgcolor());
        let bg = map_bg(inner.bgcolor());

        cell.set_style(Style::reset().fg(fg).bg(bg).add_modifier(modifier));
    }
}

/// vt100's color vocabulary is ratatui's — the mapping is the identity
/// in three moves (tui-term's own shape, ours points at 0.18).
fn map_color(color: vt100::Color) -> Color {
    match color {
        vt100::Color::Default => Color::Reset,
        vt100::Color::Idx(i) => Color::Indexed(i),
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

/// The pane's BACKGROUND mapping — the one themed arm. The child's
/// default background lands on the panel's floor ([`theme::PANEL`]):
/// the pane recesses onto it, so a default-styled child blends into
/// the surface instead of punching bare terminal default through it.
/// Any color the child names passes through whole — the child's
/// truth is the pane's colors.
fn map_bg(color: vt100::Color) -> Color {
    match color {
        vt100::Color::Default => theme::PANEL,
        vt100::Color::Idx(i) => Color::Indexed(i),
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

#[cfg(test)]
impl PaneCell<'_> {
    /// The cell's text — the tests' vocabulary for "this is the char
    /// that rendered". The floor carries none.
    fn contents_text(&self) -> String {
        match self {
            Self::Ref(cell) => cell.contents().to_owned(),
            Self::Floor => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use ratatui::buffer::Cell as BufCell;
    use ratatui::style::Color;
    use tui_term::widget::Cell as _;
    use tui_term::widget::Screen as _;
    use vt100::Parser;

    use super::PaneScreen;
    use super::theme;

    /// A 6×20 parser (small enough to window in every test below) with
    /// `lines` printed from the top, `\r\n`-separated, cursor resting at
    /// the end of the last line.
    fn screen(lines: &[&str]) -> Parser {
        let mut parser = Parser::new(
            6.try_into().expect("test rows fit"),
            20.try_into().expect("test cols fit"),
            0,
        );
        parser.process(lines.join("\r\n").as_bytes());
        parser
    }

    /// The same shape with scrollback ENABLED — the wheel's world. Ten
    /// rows of history is more than the 6-row screen spills in the tests
    /// below, so clamping never interferes with the assertions.
    fn scrolled_screen(lines: &[&str]) -> Parser {
        let mut parser = Parser::new(
            6.try_into().expect("test rows fit"),
            20.try_into().expect("test cols fit"),
            10,
        );
        parser.process(lines.join("\r\n").as_bytes());
        parser
    }

    #[test]
    fn a_fresh_child_shows_its_first_lines_not_a_blank_tail() {
        // Two lines printed, cursor at row 2: the window anchors at the
        // cursor, clamps to the viewport top, and rows 0..height show —
        // the child's opening output is visible before any scrolling.
        let parser = screen(&["hello", "world"]);
        let pane = PaneScreen::new(parser.screen(), 4, 20);
        let a = pane.cell(0, 0).expect("row 0 maps to the screen top");
        assert_eq!(a.contents_text(), "h");
        let b = pane.cell(1, 0).expect("row 1 maps to the second line");
        assert_eq!(b.contents_text(), "w");
    }

    #[test]
    fn a_full_child_shows_its_tail() {
        // Six lines fill the 6-row viewport, cursor resting at the end
        // of the last. A 3-row pane follows the cursor to the bottom:
        // `four` tops the window, `six` sits on its last row — and
        // `one` left the WINDOW, never the child's own screen.
        let parser = screen(&["one", "two", "three", "four", "five", "six"]);
        let pane = PaneScreen::new(parser.screen(), 3, 20);
        assert_eq!(pane.cell(0, 0).expect("window top").contents_text(), "f");
        let bottom = pane.cell(2, 0).expect("the window's last row");
        assert_eq!(bottom.contents_text(), "s", "the tail line shows");
    }

    #[test]
    fn cells_past_the_childs_viewport_carry_the_floor_not_the_wipe() {
        // A bigger pane than the child's viewport: every in-bounds
        // screen row answers Some (blanks included — the renderer
        // styles them), and the rows PAST the screen answer the
        // Floor — the renderer wipes its whole area before painting,
        // and the margin must land the panel's recess, never the
        // wipe's bare default (the bigger-viewer bug: a viewer whose
        // window is bigger than the seat holder's lost the pane's
        // backdrop past the holder's geometry).
        let parser = screen(&["only"]);
        let pane = PaneScreen::new(parser.screen(), 10, 20);
        assert!(pane.cell(0, 0).is_some());
        assert!(pane.cell(2, 0).is_some(), "in-viewport blank: still a cell");
        let floor = pane
            .cell(6, 0)
            .expect("row 6 is past the 6-row screen: the floor answers");
        let mut cell = BufCell::EMPTY;
        floor.apply(&mut cell);
        assert_eq!(
            cell.style().bg,
            Some(theme::PANEL),
            "the past-viewport cell carries the panel's floor"
        );
        assert_eq!(
            cell.style().fg,
            Some(Color::Reset),
            "the floor's fg rides reset, as a default child cell's does"
        );
        assert!(!floor.has_contents(), "the floor carries no symbol");
    }

    #[test]
    fn cols_clip_at_the_window_width() {
        let parser = screen(&["abcdefghijklmnopqrst"]);
        let pane = PaneScreen::new(parser.screen(), 4, 10);
        assert!(pane.cell(0, 9).is_some(), "col 9 fits a 10-wide window");
        assert!(pane.cell(0, 10).is_none(), "col 10 clips");
    }

    #[test]
    fn the_cursor_maps_into_window_coordinates() {
        let parser = screen(&["one", "two", "three", "four", "five", "six"]);
        let pane = PaneScreen::new(parser.screen(), 3, 20);
        let (row, _) = pane.cursor_position();
        assert_eq!(row, 2, "the cursor rides the window's last row");
        assert!(
            pane.hide_cursor(),
            "the mark is never drawn, whatever the window holds"
        );
    }

    #[test]
    fn the_mark_is_never_shown_whatever_the_child_decided() {
        // DECTCEM (`?25l`) is the child's choice about its cursor — and
        // the pane answers `true` either way: one seat, before the
        // child speaks and after.
        let parser = screen(&["hello"]);
        let pane = PaneScreen::new(parser.screen(), 4, 20);
        assert!(pane.hide_cursor(), "the pane hides the mark from the start");
        let mut parser = screen(&["hello"]);
        parser.process(b"\x1b[?25l");
        let pane = PaneScreen::new(parser.screen(), 4, 20);
        assert!(pane.hide_cursor(), "the child's own hiding changes nothing");
    }

    /// THE WIDGET LEVEL: the trait's answer is one thing, the painted
    /// buffer the visible fact. A `PaneScreen` through tui-term's
    /// `PseudoTerminal` onto a `TestBackend`: the cursor resting on
    /// the empty row under the child's last line paints a space with
    /// no modifier (the gray block gone), and the cursor pulled onto
    /// text paints the text with no REVERSED.
    #[test]
    fn the_widget_paints_no_cursor_mark() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        use ratatui::style::Modifier;
        use tui_term::widget::PseudoTerminal;

        // The resting row: `hello`, newline, the cursor on the empty
        // row under it.
        let mut resting = screen(&["hello"]);
        resting.process(b"\r\n");
        let pane = PaneScreen::new(resting.screen(), 4, 20);
        let mut terminal = Terminal::new(TestBackend::new(20, 4)).expect("the test terminal");
        terminal
            .draw(|frame| frame.render_widget(PseudoTerminal::new(&pane), frame.area()))
            .expect("the draw");
        let buffer = terminal.backend().buffer();
        let cell = &buffer[(0, 1)];
        assert_eq!(cell.symbol(), " ", "the resting row paints empty");
        assert_eq!(cell.modifier, Modifier::empty(), "no mark rides it");

        // Over text: the cursor pulled back onto `hello`'s letters.
        let mut over_text = screen(&["hello"]);
        over_text.process(b"\r\x1b[2C");
        let pane = PaneScreen::new(over_text.screen(), 4, 20);
        let mut terminal = Terminal::new(TestBackend::new(20, 4)).expect("the test terminal");
        terminal
            .draw(|frame| frame.render_widget(PseudoTerminal::new(&pane), frame.area()))
            .expect("the draw");
        let buffer = terminal.backend().buffer();
        let cell = &buffer[(2, 0)];
        assert_eq!(cell.symbol(), "l", "the text paints");
        assert!(
            !cell.modifier.contains(Modifier::REVERSED),
            "no cursor mark rides the text"
        );
    }

    /// THE PANE'S FLOOR: a default-styled child cell lands its
    /// background on the panel's shade (the pane recesses onto the
    /// theme's floor, not bare terminal default), while a background
    /// the child NAMES passes through whole — the child's truth is
    /// the pane's colors.
    #[test]
    fn the_childs_default_background_lands_on_the_panel_floor() {
        let parser = screen(&["hello"]);
        let pane = PaneScreen::new(parser.screen(), 4, 20);
        let mut cell = BufCell::EMPTY;
        pane.cell(0, 0).expect("row 0 maps").apply(&mut cell);
        assert_eq!(
            cell.style().bg,
            Some(theme::PANEL),
            "the default bg lands on the floor"
        );
        assert_eq!(
            cell.style().fg,
            Some(Color::Reset),
            "the default fg stays reset"
        );

        // The child names its own background: it keeps it. The escape
        // paints the run — the cell beneath `painted` carries the rgb.
        let mut parser = screen(&[]);
        parser.process(b"\x1b[48;2;10;20;30mpainted\x1b[0m");
        let pane = PaneScreen::new(parser.screen(), 4, 20);
        let mut cell = BufCell::EMPTY;
        pane.cell(0, 0).expect("row 0 maps").apply(&mut cell);
        assert_eq!(
            cell.style().bg,
            Some(Color::Rgb(10, 20, 30)),
            "the child's own bg passes through"
        );
    }

    #[test]
    fn a_scrolled_window_shows_the_history_above() {
        // Eight lines over a 6-row screen push `one` and `two` into
        // scrollback. Wheel the window back to the very top: the pane
        // (tall as the viewport) now opens on `one` — content that had
        // left the screen — and the lines below follow in order.
        let mut parser = scrolled_screen(&[
            "one", "two", "three", "four", "five", "six", "seven", "eight",
        ]);
        assert_eq!(
            parser.screen().scrollback_len(),
            2,
            "the spill: {:#?}",
            parser.screen().contents()
        );
        parser.screen_mut().set_scrollback(2);
        let pane = PaneScreen::new(parser.screen(), 6, 20);
        assert_eq!(
            pane.cell(0, 0).expect("window top").contents_text(),
            "o",
            "the scrolled pane opens on history"
        );
        assert_eq!(
            pane.cell(1, 0).expect("second history row").contents_text(),
            "t",
            "two"
        );
        assert_eq!(
            pane.cell(2, 0)
                .expect("the live screen's first row")
                .contents_text(),
            "t",
            "three"
        );
    }

    #[test]
    fn the_cursor_hides_once_scrolled_off_a_short_pane() {
        // The 4-row pane rides the window's BOTTOM: scrolled back, the
        // cursor's line (`eight`, the live bottom) sits below the pane's
        // window — hidden, and no phantom cursor may render on the
        // history that took its place.
        let mut parser = scrolled_screen(&[
            "one", "two", "three", "four", "five", "six", "seven", "eight",
        ]);
        parser.screen_mut().set_scrollback(2);
        let pane = PaneScreen::new(parser.screen(), 4, 20);
        assert!(pane.hide_cursor(), "the cursor is below the scrolled pane");
        // And live again, the same pane rides the cursor as always —
        // the mark staying hidden with it.
        parser.screen_mut().set_scrollback(0);
        let pane = PaneScreen::new(parser.screen(), 4, 20);
        assert!(
            pane.hide_cursor(),
            "back at the bottom, the mark still never shows"
        );
    }

    #[test]
    fn the_cursor_rides_its_true_line_when_the_pane_spans_the_window() {
        // A pane taller than the scrolled window shows every row the
        // window holds — so the cursor's line (`eight`, live row 5,
        // raised by the 2-row offset to window row 7) IS in the pane,
        // sitting on its own content. The mapping must use the raised
        // row: the live row alone would paint a phantom cursor on
        // `seven`.
        let mut parser = scrolled_screen(&[
            "one", "two", "three", "four", "five", "six", "seven", "eight",
        ]);
        parser.screen_mut().set_scrollback(2);
        let pane = PaneScreen::new(parser.screen(), 10, 20);
        assert!(
            pane.hide_cursor(),
            "the pane spans the whole window, the mark never drawn"
        );
        let (row, _) = pane.cursor_position();
        assert_eq!(row, 7, "the cursor sits on `eight`'s window row");
    }

    #[test]
    fn a_scrolled_short_pane_shows_the_history_not_its_bottom() {
        // THE distinguishing fact of the scrolled anchor: a pane
        // shorter than the viewport, cursor riding the bottom, window
        // scrolled back two. The old cursor-riding anchor would seat
        // the pane at the window's BOTTOM rows (`three`..`seven`) —
        // wheeling up could never reach the oldest line. The scrolled
        // pane seats at the window's TOP instead: `one` — the history
        // the user asked for. Back at offset 0, the same pane rides the
        // cursor again and `three` tops it.
        let mut parser = scrolled_screen(&[
            "one", "two", "three", "four", "five", "six", "seven", "eight",
        ]);
        parser.screen_mut().set_scrollback(2);
        let pane = PaneScreen::new(parser.screen(), 4, 20);
        assert_eq!(
            pane.cell(0, 0).expect("window top").contents_text(),
            "o",
            "the scrolled pane tops on `one` — the deepest history"
        );
        assert!(pane.hide_cursor(), "the cursor is below the scrolled pane");

        parser.screen_mut().set_scrollback(0);
        let pane = PaneScreen::new(parser.screen(), 4, 20);
        assert_eq!(
            pane.cell(0, 0).expect("window top").contents_text(),
            "f",
            "live again, the pane rides the cursor and `five` tops it"
        );
    }
}
