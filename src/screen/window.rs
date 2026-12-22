//! The owned window (129): what a frame is handed. A terminal is
//! `!Send` and lives on its owning thread ([`super::terminals`]); a
//! window is plain data and goes anywhere — the monitor's draw,
//! `attach`'s, the freeze's page, the bench's tables. It is the
//! child's grid, `rows × cols` of cells copied out of the engine, and
//! the seat facts the pane's anchor law reads beside them
//! (`window_start`, `src/tui/term.rs`).
//!
//! THE CELL is the bench's `OwnedCell` grown into the product (129.3,
//! ruled): the cluster's text in a compact string — ratatui's own
//! cell keeps one; inline to twenty-four bytes, the heap past them, so
//! a cluster is never cut — two colours, the five attributes the
//! pane's renderer reads, and the bit the bench had no tape for:
//! [`Cell::WIDE`], the head of a two-column cluster. A wide cluster's
//! spacer is a BLANK cell, no text and no style (the engine's own
//! words: "Do not render").
//!
//! THE SEAT FACTS speak vt100's vocabulary, the anchor law's: `offset`
//! is the rows the viewport sits above the live tail (0 is live),
//! `history` the rows the terminal holds, `cursor` the LIVE row and
//! column — a cursor in pending wrap sits one past the last column,
//! where a vt100 grid leaves it ([`super::dump::cursor`]).
//!
//! [`Window::read`] is THE ONE WAY a window is read off the engine —
//! the seat's owner and the bench's engine table both call it, so the
//! seat facts are read by one arithmetic — and the engine's reader is
//! the window's one writer: nothing outside this module sets a cell.

use compact_str::CompactString;
use libghostty_vt::RenderState;
use libghostty_vt::Terminal;
use libghostty_vt::render::CellIterator;
use libghostty_vt::render::RowIterator;
use libghostty_vt::screen::CellWide;
use libghostty_vt::screen::cell;
use libghostty_vt::style::Style;
use libghostty_vt::style::StyleColor;
use libghostty_vt::style::Underline;

/// A colour as the pane's renderer takes it: the terminal's default,
/// a palette index, or a direct RGB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Paint {
    #[default]
    Default,
    Idx(u8),
    Rgb(u8, u8, u8),
}

impl Paint {
    fn of_engine(color: StyleColor) -> Self {
        match color {
            StyleColor::None => Self::Default,
            StyleColor::Palette(index) => Self::Idx(index.0),
            StyleColor::Rgb(rgb) => Self::Rgb(rgb.r, rgb.g, rgb.b),
        }
    }
}

/// An OWNED cell — what a frame is handed: the cluster's text, the
/// two colours and the attributes the pane's renderer reads
/// (`PaneCell::apply`, `src/tui/term.rs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    text: CompactString,
    fg: Paint,
    bg: Paint,
    attrs: u8,
}

impl Cell {
    pub(crate) fn invert(&mut self) {
        // Default ink and paper are distinct terminal roles. Only explicit
        // colours can trade places without the terminal's reverse-video bit.
        if self.inverse() || self.fg == Paint::Default || self.bg == Paint::Default {
            self.attrs ^= Self::INVERSE;
        } else {
            std::mem::swap(&mut self.fg, &mut self.bg);
        }
    }
    pub const BOLD: u8 = 1 << 0;
    pub const ITALIC: u8 = 1 << 1;
    pub const UNDERLINE: u8 = 1 << 2;
    pub const INVERSE: u8 = 1 << 3;
    pub const DIM: u8 = 1 << 4;
    /// The head of a two-column cluster; its second column is a
    /// blank cell on the window.
    pub const WIDE: u8 = 1 << 5;

    /// A blank in the terminal's default colours.
    pub const fn blank() -> Self {
        Self {
            text: CompactString::const_new(""),
            fg: Paint::Default,
            bg: Paint::Default,
            attrs: 0,
        }
    }

    /// A cell from its cluster, its colours and its attribute bits —
    /// the tests write their expectations with it. A cluster past the
    /// inline room spills to the heap whole; nothing is cut.
    pub fn new(text: &str, fg: Paint, bg: Paint, attrs: u8) -> Self {
        Self {
            text: CompactString::new(text),
            fg,
            bg,
            attrs,
        }
    }

    /// The engine's cell: the cluster the iteration handed back, its
    /// width, and the style it answered for it — `None` when the cell
    /// carries none (the default colours and no attribute).
    fn of_engine(cluster: &str, style: Option<Style>, wide: CellWide) -> Self {
        let mut attrs = if wide == CellWide::Wide {
            Self::WIDE
        } else {
            0
        };
        let Some(style) = style else {
            return Self {
                text: CompactString::new(cluster),
                fg: Paint::Default,
                bg: Paint::Default,
                attrs,
            };
        };
        if style.bold {
            attrs |= Self::BOLD;
        }
        if style.italic {
            attrs |= Self::ITALIC;
        }
        if style.underline != Underline::None {
            attrs |= Self::UNDERLINE;
        }
        if style.inverse {
            attrs |= Self::INVERSE;
        }
        if style.faint {
            attrs |= Self::DIM;
        }
        Self {
            text: CompactString::new(cluster),
            fg: Paint::of_engine(style.fg_color),
            bg: Paint::of_engine(style.bg_color),
            attrs,
        }
    }

    /// The cell's cluster.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub const fn fg(&self) -> Paint {
        self.fg
    }

    pub const fn bg(&self) -> Paint {
        self.bg
    }

    pub const fn has(&self, attr: u8) -> bool {
        self.attrs & attr != 0
    }

    pub const fn bold(&self) -> bool {
        self.has(Self::BOLD)
    }

    pub const fn italic(&self) -> bool {
        self.has(Self::ITALIC)
    }

    pub const fn underline(&self) -> bool {
        self.has(Self::UNDERLINE)
    }

    pub const fn inverse(&self) -> bool {
        self.has(Self::INVERSE)
    }

    pub const fn dim(&self) -> bool {
        self.has(Self::DIM)
    }

    pub const fn wide(&self) -> bool {
        self.has(Self::WIDE)
    }

    /// Whether the cell carries a cluster (a spacer and a blank do
    /// not).
    pub fn has_text(&self) -> bool {
        !self.text.is_empty()
    }
}

/// The pane's window, owned: the child's grid, `rows × cols` cells
/// row-major, and the seat facts beside them. One buffer, refilled a
/// frame — handed back to the owner with every ask, so a pane of a
/// steady shape never allocates for its frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    rows: u16,
    cols: u16,
    cells: Vec<Cell>,
    cursor: (u16, u16),
    offset: usize,
    history: usize,
}

impl Window {
    /// The window before its first answer: no rows and no columns, so
    /// every position a pane asks for is past the grid.
    pub fn empty() -> Self {
        Self {
            rows: 0,
            cols: 0,
            cells: Vec::new(),
            cursor: (0, 0),
            offset: 0,
            history: 0,
        }
    }

    /// A blank window of the given shape.
    pub fn new(rows: u16, cols: u16) -> Self {
        let count = usize::from(rows) * usize::from(cols);
        Self {
            rows,
            cols,
            cells: vec![Cell::blank(); count],
            cursor: (0, 0),
            offset: 0,
            history: 0,
        }
    }

    /// The buffer for a window of this shape: a handed-back buffer of
    /// the same shape is kept as it stands, any other is replaced.
    /// Nothing is cleared — the one reader overwrites every cell and
    /// every seat fact, so a frame costs no second pass.
    pub(crate) fn reuse(buffer: Option<Window>, rows: u16, cols: u16) -> Self {
        match buffer {
            Some(window) if window.rows == rows && window.cols == cols => window,
            _ => Self::new(rows, cols),
        }
    }

    pub const fn rows(&self) -> u16 {
        self.rows
    }

    pub const fn cols(&self) -> u16 {
        self.cols
    }

    /// The child's cursor: the LIVE row and column, whatever the seat.
    pub const fn cursor(&self) -> (u16, u16) {
        self.cursor
    }

    /// The rows the viewport sits above the live tail — 0 is live.
    pub const fn offset(&self) -> usize {
        self.offset
    }

    /// The rows of history the terminal holds.
    pub const fn history(&self) -> usize {
        self.history
    }

    /// The cell at a grid position — `None` past the child's grid (a
    /// pane bigger than the screen).
    pub fn cell(&self, row: u16, col: u16) -> Option<&Cell> {
        if row >= self.rows || col >= self.cols {
            return None;
        }
        let index = usize::from(row) * usize::from(self.cols) + usize::from(col);
        self.cells.get(index)
    }

    /// Write one cell — the reader's door, and this module's tests'.
    /// A position outside the grid is a bug and panics as one.
    pub(crate) fn put(&mut self, row: u16, col: u16, cell: Cell) {
        let index = usize::from(row) * usize::from(self.cols) + usize::from(col);
        self.cells[index] = cell;
    }

    /// Read a terminal's viewport into a window — the cells, then the
    /// seat facts — re-using the handed-back buffer when its shape
    /// still fits. THE ONE WAY a window is read off the engine.
    pub fn read(
        terminal: &Terminal<'_>,
        reader: &mut WindowReader,
        buffer: Option<Window>,
    ) -> Self {
        let (rows, cols) = super::size(terminal);
        let mut window = Self::reuse(buffer, rows, cols);
        reader.fill(terminal, &mut window);
        let bar = terminal
            .scrollbar()
            .expect("a scrollbar read on a live terminal cannot fail");
        // vt100's offset: the rows between the viewport's bottom and
        // the live tail.
        let offset = usize::try_from(bar.total.saturating_sub(bar.len).saturating_sub(bar.offset))
            .expect("a row count fits usize");
        let history = terminal
            .scrollback_rows()
            .expect("a row count on a live terminal cannot fail");
        window.set_seat(super::dump::cursor(terminal), offset, history);
        window
    }

    /// The buffer's identity — the tests' proof that a handed-back
    /// buffer is the one taken again.
    #[cfg(test)]
    pub(crate) fn buffer_id(&self) -> usize {
        self.cells.as_ptr() as usize
    }

    /// The seat facts, as the owner reads them off the terminal.
    pub(super) fn set_seat(&mut self, cursor: (u16, u16), offset: usize, history: usize) {
        self.cursor = cursor;
        self.offset = offset;
        self.history = history;
    }
}

/// The engine's reader for windows: one render state and its two
/// iterators, born once on the owning thread and reused a frame at a
/// time — the daemon's reader's shape (`super::dump::Reader`).
pub struct WindowReader {
    render: RenderState<'static>,
    rows: RowIterator<'static>,
    cells: CellIterator<'static>,
    /// One cluster, as the engine hands it back (its read REPLACES the
    /// buffer).
    cluster: String,
}

impl Default for WindowReader {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowReader {
    /// The render state and its iterators: a live client allocates
    /// them, and nothing here can refuse.
    pub fn new() -> Self {
        Self {
            render: RenderState::new().expect("the engine's render state allocates"),
            rows: RowIterator::new().expect("the engine's row iterator allocates"),
            cells: CellIterator::new().expect("the engine's cell iterator allocates"),
            cluster: String::new(),
        }
    }

    /// Copy the terminal's viewport into the window — one snapshot,
    /// its rows, each row's cells — EVERY COLUMN YIELDING A CELL. The
    /// caller sizes the window to the terminal (`super::size`); a walk
    /// past it is a bug, and panics as one.
    pub fn fill(&mut self, terminal: &Terminal<'_>, window: &mut Window) {
        let snapshot = self
            .render
            .update(terminal)
            .expect("a render update on a live terminal allocates or cannot fail");
        let mut rows = self
            .rows
            .update(&snapshot)
            .expect("a row iteration over a fresh snapshot cannot fail");
        let mut y = 0u16;
        while let Some(row) = rows.next() {
            let mut cells = self
                .cells
                .update(row)
                .expect("a cell iteration over a live row cannot fail");
            let mut x = 0u16;
            while let Some(cell) = cells.next() {
                // ONE question a cell: its width, and whether it carries
                // a cluster or a style at all. A cell that carries
                // neither — a blank, a wide cluster's spacer — is
                // answered as a blank and asked nothing more.
                let (wide, has_text, styled) = cell
                    .raw_cell()
                    .expect("a raw cell on a live terminal cannot fail")
                    .get_multi((cell::Wide, cell::HasText, cell::HasStyling))
                    .expect("a cell read on a live terminal cannot fail");
                if !has_text && !styled {
                    window.put(y, x, Cell::blank());
                    x += 1;
                    continue;
                }
                cell.graphemes_utf8(&mut self.cluster)
                    .expect("a cluster read on a live cell cannot fail");
                let style = styled
                    .then(|| cell.style())
                    .transpose()
                    .expect("a cell's style on a live terminal cannot fail");
                window.put(y, x, Cell::of_engine(&self.cluster, style, wide));
                x += 1;
            }
            y += 1;
        }
    }
}
