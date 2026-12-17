//! The test-side decoder (130): ONE way the suites read a captured
//! screen — the engine's, the tree's own. Before it each harness
//! carried a vt100 parser of its own: the TUI's screen reader and its
//! five local probes, the CLI verbs' pty reader. A terminal is born
//! per call on the calling thread, the capture is fed WHOLE, and the
//! cells are read back through the product's own window
//! (`necroproc::screen::Window::read`, the one way a window is read
//! off the engine) — so a test reads the cells a pane would be handed,
//! never the byte stream (ratatui's diff emits cursor jumps between
//! words; a stream read is garbage).
//!
//! THE TEXT LAW is the harness's old one, kept to the letter: each
//! visible row in its columns — spaces up to a cell's column, its
//! cluster, two columns for a wide head — a wrapped row joined to the
//! next, a blank row that continues a wrap still its own line, the
//! trailing blank rows gone. A WRITTEN space is a cell and stays; only
//! what was never painted falls away. The wrap is the engine's own row
//! flag, read in one render snapshot beside the window: a window
//! carries cells and no wraps, and a long line's soft wrap must read
//! as one line, as it always did.
//!
//! THE CURSOR is zero-based, the viewport's own axis, and hidden is
//! the engine's DEC 25 read — the TUI's own caret: claimed through a
//! frame's last word, hidden by every frame that claims none. The
//! current screen is whichever the capture left active — the TUI
//! switches the alternate screen on and off (the freeze), and a decode
//! shows the screen that is CURRENT.
//!
//! THE COLOURS answer the product's own `Paint` — `Default`, `Idx(u8)`,
//! `Rgb(u8, u8, u8)` — in vt100's colour's place.
//!
//! NO SCROLLBACK: the harness's parsers never kept one, and neither
//! does this — a capture longer than the screen shows its last screen.
//! The engine is named directly, as the bench names it, and nothing
//! here seats a logger: with none seated the engine is silent.

use libghostty_vt::RenderState;
use libghostty_vt::Terminal;
use libghostty_vt::render::RowIterator;

use necroproc::screen::Cell;
pub use necroproc::screen::Paint;
use necroproc::screen::Window;
use necroproc::screen::WindowReader;

/// A capture, decoded whole at a geometry: the screen's cells in the
/// product's own window, the rows' wrap flags, and the cursor's
/// visibility — one terminal's answer, read as many times as a test
/// likes.
pub struct Screen {
    window: Window,
    wraps: Vec<bool>,
    cursor_hidden: bool,
}

/// Decode a capture at a geometry: a terminal born for the call, the
/// bytes fed whole, the screen read back once.
pub fn screen(bytes: &[u8], rows: u16, cols: u16) -> Screen {
    let mut terminal =
        Terminal::new(cols, rows).expect("the engine's terminal is born at the decode's geometry");
    terminal
        .set_scrollback_max_lines(None)
        .expect("the engine takes an unlimited line count");
    terminal
        .set_scrollback_max_bytes(Some(0))
        .expect("the engine takes a zero byte cap: no scrollback");
    terminal.vt_write(bytes);
    let window = Window::read(&terminal, &mut WindowReader::new(), None);
    let wraps = wrap_flags(&terminal, rows);
    let cursor_hidden = !terminal
        .is_cursor_visible()
        .expect("a cursor read on a live terminal cannot fail");
    Screen {
        window,
        wraps,
        cursor_hidden,
    }
}

/// The rows' wrap flags, top to bottom — one render snapshot, its rows.
fn wrap_flags(terminal: &Terminal<'_>, rows: u16) -> Vec<bool> {
    let mut render = RenderState::new().expect("the engine's render state allocates");
    let snapshot = render
        .update(terminal)
        .expect("a render update on a live terminal cannot fail");
    let mut rows_of = RowIterator::new().expect("the engine's row iterator allocates");
    let mut iteration = rows_of
        .update(&snapshot)
        .expect("a row iteration over a fresh snapshot cannot fail");
    let mut wraps = Vec::with_capacity(usize::from(rows));
    while let Some(row) = iteration.next() {
        wraps.push(
            row.raw_row()
                .expect("a row read on a live terminal cannot fail")
                .is_wrapped()
                .expect("a row's wrap reads on a live terminal"),
        );
    }
    wraps
}

impl Screen {
    /// The visible screen's text — the text law of the module doc.
    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut wrapping = false;
        for row in 0..self.window.rows() {
            let line = self.row_text(row);
            // A blank row that continues a wrap is still its own line.
            if line.is_empty() && wrapping {
                out.push('\n');
            }
            out.push_str(&line);
            if !self.wraps[usize::from(row)] {
                out.push('\n');
            }
            wrapping = self.wraps[usize::from(row)];
        }
        while out.ends_with('\n') {
            out.pop();
        }
        out
    }

    /// The cursor's position — (row, column), zero-based, the viewport's
    /// own axis. A cursor in pending wrap sits one past the last column,
    /// as the harness's parser always left it.
    pub fn cursor(&self) -> (u16, u16) {
        self.window.cursor()
    }

    /// Whether the cursor is hidden.
    pub fn cursor_hidden(&self) -> bool {
        self.cursor_hidden
    }

    /// The cell at a grid position — `None` past the grid.
    pub fn cell(&self, row: u16, col: u16) -> Option<&Cell> {
        self.window.cell(row, col)
    }

    /// One row in its columns: spaces up to each cell that carries a
    /// cluster, the cluster, two columns for a wide head.
    fn row_text(&self, row: u16) -> String {
        let mut out = String::new();
        let mut col = 0u16;
        for at in 0..self.window.cols() {
            let Some(cell) = self.window.cell(row, at) else {
                break;
            };
            if cell.has_text() {
                while col < at {
                    out.push(' ');
                    col += 1;
                }
                out.push_str(cell.text());
                col += if cell.wide() { 2 } else { 1 };
            }
        }
        out
    }
}

/// The visible screen's text — the text law of the module doc.
pub fn text(bytes: &[u8], rows: u16, cols: u16) -> String {
    screen(bytes, rows, cols).text()
}

/// The cursor's position — (row, column), zero-based.
pub fn cursor(bytes: &[u8], rows: u16, cols: u16) -> (u16, u16) {
    screen(bytes, rows, cols).cursor()
}

/// Whether the cursor is hidden.
pub fn cursor_hidden(bytes: &[u8], rows: u16, cols: u16) -> bool {
    screen(bytes, rows, cols).cursor_hidden()
}

/// A cell's foreground color at a grid position; the cell must sit
/// inside the grid.
pub fn fg(bytes: &[u8], rows: u16, cols: u16, row: u16, col: u16) -> Paint {
    let screen = screen(bytes, rows, cols);
    screen
        .cell(row, col)
        .expect("the probed cell sits inside the grid")
        .fg()
}

/// A cell's background color at a grid position.
pub fn bg(bytes: &[u8], rows: u16, cols: u16, row: u16, col: u16) -> Paint {
    let screen = screen(bytes, rows, cols);
    screen
        .cell(row, col)
        .expect("the probed cell sits inside the grid")
        .bg()
}
