//! The bridge between the engine's owned window (129,
//! `crate::screen::Window`) and the monitor's renderer (tui-term's
//! `PseudoTerminal`). tui-term renders anything that speaks its public
//! [`Screen`]/[`Cell`] traits — its own `vt100` feature would bring a
//! second terminal engine into the graph — so this module implements
//! the traits for OUR types, adapted from tui-term's own 0.16 impl
//! (MIT).
//!
//! The wrapper is a WINDOW, not the whole screen: the child's viewport
//! is the daemon's configured rows×cols (24×80 by default), while the
//! pane is whatever the user's terminal gives. Where the pane is
//! bigger than the viewport (a viewer whose window is bigger than the
//! resize seat holder's — the child keeps the holder's geometry), the
//! wrapper answers a BLANK cell in the terminal's default colours: the
//! renderer wipes its whole area before painting, and the pane's
//! margin must carry the panel's recess, never the wipe's bare default
//! (the floor's answer and a default-styled blank child cell's are one
//! answer). The window anchors at the child's cursor — its bottom
//! rides the line being written, the way a follow-tail viewer does —
//! and clamps into the viewport when the child has barely printed, so
//! a young process's first lines are visible before any scrolling has
//! ever happened. Mouse-wheel scrolling moves the OWNER's viewport —
//! the window speaks already-scrolled coordinates — so the window math
//! is untouched; only the cursor needs care, because the window's
//! cursor is the LIVE row and knows nothing of the seat: its window
//! coordinate is the live row RAISED by the offset. The MAPPING stays
//! — the anchor reads it, the window riding the child's cursor row on
//! the live tail — but the MARK is never drawn: [`PaneScreen::hide_cursor`]
//! answers `true`, one seat every renderer of a [`PaneScreen`] obeys
//! (the monitor pane and `attach` alike — a read-only viewer marks a
//! place nobody can type), and the child's own DECTCEM is swallowed
//! with it.
//!
//! Mechanically the window is the owner's own copy — plain data,
//! handed a frame at a time ([`super::monitor::pane`]) — and
//! [`PaneScreen`] resolves pane coordinates into it as the renderer
//! asks: no grid of references is built a frame, no cell is copied.

use ratatui::buffer::Cell as BufCell;
use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::style::Style;
use tui_term::widget::Cell as CellTrait;
use tui_term::widget::Screen as ScreenTrait;

use super::theme;
use crate::screen::Cell;
use crate::screen::Paint;
use crate::screen::Window;

/// A cursor-anchored window onto a child's screen. `height` is the
/// pane's body height; the window shows the `height` rows ENDING at the
/// child's cursor row (inclusive), shifted up when the cursor sits
/// near the viewport's top so the window never underflows.
pub struct PaneScreen<'a> {
    /// The child's grid as its owner last handed it.
    window: &'a Window,
    height: u16,
    width: u16,
    /// The window's first row on the child's (possibly scrolled) grid
    /// — the anchor's seat.
    start: u16,
    /// The floor: what every position past the child's viewport
    /// answers (a pane bigger than the screen — a viewer wider or
    /// taller than the resize seat holder's window).
    floor: Cell,
    /// The child's cursor mapped into window coordinates.
    cursor: (u16, u16),
}

impl<'a> PaneScreen<'a> {
    /// Window the screen to `height`×`width`, anchored at the child's
    /// cursor. A zero-sized pane anchors anywhere (the renderer's loops
    /// run zero times) but stays in bounds.
    pub fn new(window: &'a Window, height: u16, width: u16) -> Self {
        let start = window_start(window, height);
        let (cursor_row, cursor_col) = window.cursor();
        // The cursor's coordinate INSIDE the scrolled window: the
        // window's cells speak scrolled coordinates, but its cursor is
        // the LIVE row, so the cursor's window position is the live row
        // raised by however many rows the seat sits above the live
        // tail (`offset`). Live (`offset == 0`) this is the old mapping
        // unchanged; the position feeds the anchor — the MARK itself is
        // never drawn (`hide_cursor` below).
        let raised = u32::from(cursor_row) + u32::try_from(window.offset()).unwrap_or(u32::MAX);
        let cursor_row_in_pane = raised.saturating_sub(u32::from(start));
        Self {
            window,
            height,
            width,
            start,
            floor: Cell::blank(),
            cursor: (
                u16::try_from(cursor_row_in_pane).unwrap_or(u16::MAX),
                cursor_col,
            ),
        }
    }
}

impl ScreenTrait for PaneScreen<'_> {
    type C = Cell;

    fn cell(&self, row: u16, col: u16) -> Option<&Cell> {
        if row >= self.height || col >= self.width {
            return None;
        }
        // Inside the child's grid: its cell; past it: the floor.
        Some(
            self.window
                .cell(row.saturating_add(self.start), col)
                .unwrap_or(&self.floor),
        )
    }

    fn hide_cursor(&self) -> bool {
        // THE MARK IS NEVER DRAWN: one answer, every renderer of a
        // `PaneScreen` obeys — the monitor pane and `attach` alike. The
        // pane is read-only to the child (no stdin forwarding), so a
        // cursor there would mark a place nobody can type; the child's
        // own DECTCEM is swallowed with it. The POSITION is still
        // mapped above — the anchor's input — only the mark goes.
        true
    }

    fn cursor_position(&self) -> (u16, u16) {
        self.cursor
    }
}

/// The pane's first visible-grid row — the anchor law in ONE place,
/// shared by the renderer ([`PaneScreen`]) and the freeze dump, so a
/// pane and its hardcopy can never disagree. The window's cells speak
/// scrolled coordinates, so this is the window's seat on the (possibly
/// scrolled) grid: live, it rides the cursor — bottom on the line
/// being written, shifted up just enough to keep it inside the
/// viewport, so a young process's first lines are visible before any
/// scrolling has ever happened. Scrolled, the cursor is BELOW the
/// window and riding it would pin the pane to the newest rows forever
/// — so the pane seats at the window's TOP instead: the pane shows the
/// history the user actually scrolled to, and the deepest wheel-up
/// reaches the oldest line regardless of pane height. (Crossing from
/// offset 1 back to the live tail re-seats the pane from window-top to
/// cursor — the one seam in the law, the price of a pane smaller than
/// the viewport.)
pub(crate) fn window_start(window: &Window, height: u16) -> u16 {
    if window.offset() > 0 {
        0
    } else {
        let rows = window.rows();
        let (cursor_row, _) = window.cursor();
        cursor_row
            .saturating_sub(height.saturating_sub(1))
            .min(rows.saturating_sub(height))
    }
}

/// The cell mapping, adapted from tui-term's vt100 0.16 impl: text and
/// style onto a ratatui buffer cell. The child's colors ARE the pane's
/// colors — a passthrough surface, like the CLI's.
impl CellTrait for Cell {
    fn has_contents(&self) -> bool {
        self.has_text()
    }

    fn apply(&self, cell: &mut BufCell) {
        if self.has_text() {
            cell.set_symbol(self.text());
        }

        let mut modifier = Modifier::empty();
        if self.bold() {
            modifier |= Modifier::BOLD;
        }
        if self.italic() {
            modifier |= Modifier::ITALIC;
        }
        if self.underline() {
            modifier |= Modifier::UNDERLINED;
        }
        if self.inverse() {
            modifier |= Modifier::REVERSED;
        }
        if self.dim() {
            modifier |= Modifier::DIM;
        }

        let fg = map_color(self.fg());
        let bg = map_bg(self.bg());

        cell.set_style(Style::reset().fg(fg).bg(bg).add_modifier(modifier));
    }
}

/// The engine's colour vocabulary is ratatui's — the mapping is the
/// identity in three moves (tui-term's own shape, ours points at the
/// owned cell).
fn map_color(paint: Paint) -> Color {
    match paint {
        Paint::Default => Color::Reset,
        Paint::Idx(i) => Color::Indexed(i),
        Paint::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

/// The pane's BACKGROUND mapping — the one themed arm. The child's
/// default background lands on the panel's floor ([`theme::panel()`]):
/// the pane recesses onto it, so a default-styled child blends into the
/// surface instead of punching bare terminal default through it. Any
/// color the child names passes through whole — the child's truth is
/// the pane's colors. The floor past the child's grid answers the same
/// shade through the same arm: a blank cell in default colours.
fn map_bg(paint: Paint) -> Color {
    match paint {
        Paint::Default => theme::panel(),
        Paint::Idx(i) => Color::Indexed(i),
        Paint::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use ratatui::buffer::Cell as BufCell;
    use ratatui::style::Color;
    use tui_term::widget::Cell as _;
    use tui_term::widget::Screen as _;

    use super::PaneScreen;
    use super::theme;
    use crate::screen::Cell;
    use crate::screen::Window;
    use crate::screen::terminals::Id;
    use crate::screen::terminals::Terminals;

    /// The cell's text — the tests' vocabulary for "this is the char
    /// that rendered". A blank carries none.
    trait ContentsText {
        fn contents_text(&self) -> String;
    }

    impl ContentsText for Cell {
        fn contents_text(&self) -> String {
            self.text().to_owned()
        }
    }

    /// A 6×20 terminal on a seat of its own (small enough to window in
    /// every test below), `lines` printed from the top, `\r\n`-separated,
    /// cursor resting at the end of the last line — the product's own
    /// path: born, fed and read back through the owner.
    fn screen(lines: &[&str]) -> (Terminals, Id) {
        let terminals = Terminals::spawn();
        let id = terminals.birth(6, 20, crate::config::DEFAULT_SCROLLBACK_CAPACITY);
        feed(&terminals, id, &lines.join("\r\n"));
        (terminals, id)
    }

    fn feed(terminals: &Terminals, id: Id, text: &str) {
        assert!(
            terminals.feed(id, Bytes::copy_from_slice(text.as_bytes())),
            "the owner takes the bytes"
        );
    }

    fn frame(terminals: &Terminals, id: Id) -> Window {
        terminals
            .window(id, None)
            .expect("the owner answers a window")
    }

    #[test]
    fn a_fresh_child_shows_its_first_lines_not_a_blank_tail() {
        // Two lines printed, cursor at row 2: the window anchors at the
        // cursor, clamps to the viewport top, and rows 0..height show —
        // the child's opening output is visible before any scrolling.
        let (terminals, id) = screen(&["hello", "world"]);
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 4, 20);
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
        let (terminals, id) = screen(&["one", "two", "three", "four", "five", "six"]);
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 3, 20);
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
        let (terminals, id) = screen(&["only"]);
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 10, 20);
        assert!(pane.cell(0, 0).is_some());
        assert!(pane.cell(2, 0).is_some(), "in-viewport blank: still a cell");
        let floor = pane
            .cell(6, 0)
            .expect("row 6 is past the 6-row screen: the floor answers");
        let mut cell = BufCell::EMPTY;
        floor.apply(&mut cell);
        assert_eq!(
            cell.style().bg,
            Some(theme::panel()),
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
        let (terminals, id) = screen(&["abcdefghijklmnopqrst"]);
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 4, 10);
        assert!(pane.cell(0, 9).is_some(), "col 9 fits a 10-wide window");
        assert!(pane.cell(0, 10).is_none(), "col 10 clips");
    }

    #[test]
    fn the_cursor_maps_into_window_coordinates() {
        let (terminals, id) = screen(&["one", "two", "three", "four", "five", "six"]);
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 3, 20);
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
        let (terminals, id) = screen(&["hello"]);
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 4, 20);
        assert!(pane.hide_cursor(), "the pane hides the mark from the start");
        feed(&terminals, id, "\x1b[?25l");
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 4, 20);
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
        let (resting, id) = screen(&["hello"]);
        feed(&resting, id, "\r\n");
        let window = frame(&resting, id);
        let pane = PaneScreen::new(&window, 4, 20);
        let mut terminal = Terminal::new(TestBackend::new(20, 4)).expect("the test terminal");
        terminal
            .draw(|frame| frame.render_widget(PseudoTerminal::new(&pane), frame.area()))
            .expect("the draw");
        let buffer = terminal.backend().buffer();
        let cell = &buffer[(0, 1)];
        assert_eq!(cell.symbol(), " ", "the resting row paints empty");
        assert_eq!(cell.modifier, Modifier::empty(), "no mark rides it");

        // Over text: the cursor pulled back onto `hello`'s letters.
        let (over_text, id) = screen(&["hello"]);
        feed(&over_text, id, "\r\x1b[2C");
        let window = frame(&over_text, id);
        let pane = PaneScreen::new(&window, 4, 20);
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
        let (terminals, id) = screen(&["hello"]);
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 4, 20);
        let mut cell = BufCell::EMPTY;
        pane.cell(0, 0).expect("row 0 maps").apply(&mut cell);
        assert_eq!(
            cell.style().bg,
            Some(theme::panel()),
            "the default bg lands on the floor"
        );
        assert_eq!(
            cell.style().fg,
            Some(Color::Reset),
            "the default fg stays reset"
        );

        // The child names its own background: it keeps it. The escape
        // paints the run — the cell beneath `painted` carries the rgb.
        let (terminals, id) = screen(&[]);
        feed(&terminals, id, "\x1b[48;2;10;20;30mpainted\x1b[0m");
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 4, 20);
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
        let (terminals, id) = screen(&[
            "one", "two", "three", "four", "five", "six", "seven", "eight",
        ]);
        assert_eq!(
            frame(&terminals, id).history(),
            2,
            "eight lines over a 6-row screen spill two"
        );
        terminals.scroll(id, 2);
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 6, 20);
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
        let (terminals, id) = screen(&[
            "one", "two", "three", "four", "five", "six", "seven", "eight",
        ]);
        terminals.scroll(id, 2);
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 4, 20);
        assert!(pane.hide_cursor(), "the cursor is below the scrolled pane");
        // And live again, the same pane rides the cursor as always —
        // the mark staying hidden with it.
        terminals.tail(id);
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 4, 20);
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
        let (terminals, id) = screen(&[
            "one", "two", "three", "four", "five", "six", "seven", "eight",
        ]);
        terminals.scroll(id, 2);
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 10, 20);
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
        let (terminals, id) = screen(&[
            "one", "two", "three", "four", "five", "six", "seven", "eight",
        ]);
        terminals.scroll(id, 2);
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 4, 20);
        assert_eq!(
            pane.cell(0, 0).expect("window top").contents_text(),
            "o",
            "the scrolled pane tops on `one` — the deepest history"
        );
        assert!(pane.hide_cursor(), "the cursor is below the scrolled pane");

        terminals.tail(id);
        let window = frame(&terminals, id);
        let pane = PaneScreen::new(&window, 4, 20);
        assert_eq!(
            pane.cell(0, 0).expect("window top").contents_text(),
            "f",
            "live again, the pane rides the cursor and `five` tops it"
        );
    }
}
