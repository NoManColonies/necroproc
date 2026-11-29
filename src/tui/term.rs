//! The bridge between the daemon's screen truth (vt100 0.18) and the
//! monitor's renderer (tui-term's `PseudoTerminal`, phase 16). tui-term
//! renders anything that speaks its public [`Screen`]/[`Cell`] traits —
//! its own `vt100` feature pins vt100 0.16, and two vt100s in the tree
//! cannot share a parser — so this module implements the traits for OUR
//! wrapper types, adapted from tui-term's own 0.16 impl (MIT).
//!
//! The wrapper is a WINDOW, not the whole screen: the child's viewport
//! is the daemon's configured rows×cols (24×80 by default), while the
//! pane is whatever the user's terminal gives. The window anchors at
//! the child's cursor — its bottom rides the line being written, the
//! way a follow-tail viewer does — and clamps into the viewport when
//! the child has barely printed, so a young process's first lines are
//! visible before any scrolling has ever happened. Phase 17's scroll
//! keys will adjust this anchor; nothing else needs to know it exists.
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

/// A cursor-anchored window onto a child's screen. `height` is the
/// pane's body height; the window shows the `height` rows ENDING at the
/// child's cursor row (inclusive), shifted up when the cursor sits
/// near the viewport's top so the window never underflows.
pub struct PaneScreen<'a> {
    /// The window's cells, row-major: `row * width + col`. Positions
    /// past the child's viewport (a pane taller than the screen) hold
    /// `None` and the renderer skips them.
    cells: Vec<Option<PaneCell<'a>>>,
    height: u16,
    width: u16,
    /// The child's cursor mapped into window coordinates.
    cursor: (u16, u16),
    hide_cursor: bool,
}

impl<'a> PaneScreen<'a> {
    /// Window the screen to `height`×`width`, anchored at the child's
    /// cursor. A zero-sized pane anchors anywhere (the renderer's loops
    /// run zero times) but stays in bounds.
    pub fn new(screen: &'a VtScreen, height: u16, width: u16) -> Self {
        let (rows, _) = screen.size();
        let rows = rows.get();
        let (cursor_row, cursor_col) = screen.cursor_position();
        // The window's bottom is the cursor's row; shift the window up
        // just enough to keep it inside the viewport.
        let offset = cursor_row
            .saturating_sub(height.saturating_sub(1))
            .min(rows.saturating_sub(height));
        let mut cells = Vec::with_capacity(usize::from(height) * usize::from(width));
        for row in 0..height {
            for col in 0..width {
                cells.push(screen.cell(row + offset, col).map(PaneCell));
            }
        }
        // The cursor is inside the window by construction today (the
        // anchor IS the cursor); the check keeps it honest once phase
        // 17's scrolling decouples the two.
        let window_end = u32::from(offset) + u32::from(height);
        let hide_cursor = !(u32::from(offset)..window_end).contains(&u32::from(cursor_row))
            || screen.hide_cursor();
        Self {
            cells,
            height,
            width,
            cursor: (cursor_row.saturating_sub(offset), cursor_col),
            hide_cursor,
        }
    }
}

impl<'a> ScreenTrait for PaneScreen<'a> {
    type C = PaneCell<'a>;

    fn cell(&self, row: u16, col: u16) -> Option<&Self::C> {
        if row >= self.height || col >= self.width {
            return None;
        }
        self.cells[usize::from(row) * usize::from(self.width) + usize::from(col)].as_ref()
    }

    fn hide_cursor(&self) -> bool {
        self.hide_cursor
    }

    fn cursor_position(&self) -> (u16, u16) {
        self.cursor
    }
}

/// A borrowed view of one child cell. The wrapper exists so the
/// orphan-rule-compliant [`CellTrait`] impl can live beside the
/// windowing logic — the mapping itself is tui-term's own vt100 shape,
/// pointed at our 0.18 types.
pub struct PaneCell<'a>(&'a VtCell);

/// The cell mapping, adapted from tui-term's vt100 0.16 impl: text and
/// style onto a ratatui buffer cell. The child's colors ARE the pane's
/// colors — a passthrough surface, like the CLI's.
impl CellTrait for PaneCell<'_> {
    fn has_contents(&self) -> bool {
        self.0.has_contents()
    }

    fn apply(&self, cell: &mut BufCell) {
        if self.0.has_contents() {
            cell.set_symbol(self.0.contents());
        }

        let mut modifier = Modifier::empty();
        if self.0.bold() {
            modifier |= Modifier::BOLD;
        }
        if self.0.italic() {
            modifier |= Modifier::ITALIC;
        }
        if self.0.underline() {
            modifier |= Modifier::UNDERLINED;
        }
        if self.0.inverse() {
            modifier |= Modifier::REVERSED;
        }
        if self.0.dim() {
            modifier |= Modifier::DIM;
        }

        let fg = map_color(self.0.fgcolor());
        let bg = map_color(self.0.bgcolor());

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

#[cfg(test)]
impl PaneCell<'_> {
    /// The cell's text — the tests' vocabulary for "this is the char
    /// that rendered".
    fn contents_text(&self) -> String {
        self.0.contents().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::PaneScreen;
    use tui_term::widget::Screen as _;
    use vt100::Parser;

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
    fn rows_past_the_childs_viewport_answer_none_but_empties_inside_answer_some() {
        // A taller pane than the child's viewport: every in-bounds
        // screen row answers Some (blanks included — the renderer
        // styles them), and rows past the screen answer None.
        let parser = screen(&["only"]);
        let pane = PaneScreen::new(parser.screen(), 10, 20);
        assert!(pane.cell(0, 0).is_some());
        assert!(pane.cell(2, 0).is_some(), "in-viewport blank: still a cell");
        assert!(pane.cell(6, 0).is_none(), "row 6 is past the 6-row screen");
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
        assert!(!pane.hide_cursor(), "the cursor is inside the window");
    }

    #[test]
    fn the_childs_own_cursor_hiding_passes_through() {
        // DECTCEM (`?25l`) is the child's choice about its cursor; the
        // window never overrides it back to visible.
        let mut parser = screen(&["hello"]);
        parser.process(b"\x1b[?25l");
        let pane = PaneScreen::new(parser.screen(), 4, 20);
        assert!(pane.hide_cursor(), "the child hid its cursor");
    }
}
