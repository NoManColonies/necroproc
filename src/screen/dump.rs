//! Reading the engine's screen — the plain text the tests and the
//! resize tail read, and THE DUMP'S BYTE LAW (127.5) rebuilt over the
//! engine's cells. Nothing here names a wire or a route: the owner
//! thread calls in, a `String` comes out.
//!
//! THE WALK: the screen is read a viewport at a time from the top —
//! `scroll_viewport` moves the viewport, `RenderState::update` captures
//! it, the row iterator hands each row's raw cells (about
//! `total_rows / rows` snapshots for the history, the last overlapping;
//! one for the viewport alone), and the viewport returns to the bottom
//! where the daemon's terminals always sit (nothing else scrolls them).
//! The engine's grid references are not the walker: a lookup in history
//! may cross the whole page list per cell.
//!
//! THE TEXT is vt100's `contents()` law, kept because six dozen
//! standing assertions read it: each visible row right-trimmed of its
//! blank cells, a wide glyph in two columns, a wrapped row joined to
//! the next, a blank row that continues a wrap still its own line, and
//! the trailing blank rows gone.
//!
//! THE DUMP is what the daemon has always written — `capture_dump`'s
//! law to the byte: SGR at attribute transitions and never a leading
//! or trailing reset, no separator on a soft-wrapped row, CRLF between
//! the rest, a trailing relative cursor restore from the viewport's
//! bottom row. The stream is REPLAY-SAFE — SGR runs and row separators
//! only, no clears, no absolute cursor moves — so a client parser
//! replays it like ordinary program output (history lands in the
//! client's scrollback, the viewport ends up live) and the live bytes
//! that follow continue seamlessly. (A leading home + clear-below —
//! vt100's `contents_formatted` — would erase the just-replayed
//! history in the client; the basic capture replaced it.)
//!
//! THE SEPARATORS ARE CRLF: a bare LF is faithful only into a terminal
//! with output processing, where ONLCR turns it into CRLF; a parser
//! honors LF as a linefeed WITHOUT carriage return, so every row after
//! the first stairs right by its predecessor's width — the mangled
//! resume render. CRLF replays correctly into both (a processing
//! terminal turns it into CR CR LF, visually identical). No separator
//! is invented on a wrapped row: its continuation flows on the same
//! line.
//!
//! THE CURSOR RESTORE IS RELATIVE to where the stream leaves its
//! consumer — and it leaves it somewhere exact: each row's separator
//! walks the cursor into that row's line, empty rows included, so the
//! stream always ends on the VIEWPORT'S BOTTOM ROW. From there,
//! `bottom - cursor_row` CUUs and one CHA seat the daemon's exact
//! cursor in ANY consumer: an equal-geometry parser (the TUI's replay)
//! and a real terminal (`tail --history`, `dump`, `attach`), whose
//! height and scroll offset are the consumer's own business. (An
//! absolute `ESC r;c H` counted from the consumer's screen top — a
//! taller terminal saw the cursor jump up into the printed block, and
//! live bytes began replacing history lines: the `tail --history`
//! report.) The settle ritual's snapshot file is this stream, and the
//! on-disk format is state across the upgrade.
//! The SGR vocabulary is vt100's seven parts (foreground,
//! background, intensity, italic, underline, inverse — the client's
//! hardcopy writes the same, `src/tui/freeze.rs`); the attributes the
//! engine models beyond them (blink, invisible, strikethrough, overline,
//! the underline styles and color) have never ridden the dump and do
//! not start now. The library's VT formatter is not used.

use libghostty_vt::RenderState;
use libghostty_vt::Terminal;
use libghostty_vt::render::CellIterator;
use libghostty_vt::render::RowIterator;
use libghostty_vt::screen::Cell;
use libghostty_vt::screen::CellWide;
use libghostty_vt::screen::cell;
use libghostty_vt::style::Style;
use libghostty_vt::style::StyleColor;
use libghostty_vt::style::Underline;
use libghostty_vt::terminal::ScrollViewport;

/// The engine's reader: one render state and its two iterators, born
/// once on the owning thread and fed every read. Reusable row buffers
/// ride beside them, so a warm row costs no allocation.
pub(super) struct Reader {
    render: RenderState<'static>,
    rows: RowIterator<'static>,
    cells: CellIterator<'static>,
    /// One row's raw cells, copied out of the snapshot.
    raw: Vec<Cell>,
    /// One cluster, as the engine hands it back (its read REPLACES the
    /// buffer — so the row's text is assembled beside it).
    cluster: String,
    /// One row's text clusters, in cell order.
    text: String,
    /// One row's non-default cells: where each cluster sits.
    read: Vec<CellRead>,
}

/// One non-default cell of a row: its column, its width, its cluster's
/// slice of the row's text, and its style when it carries one.
struct CellRead {
    x: u16,
    wide: bool,
    offset: u32,
    len: u32,
    style: Option<Style>,
}

/// One row as the walk hands it to a reader: whether it soft-wraps,
/// its clusters, and the cells that hold them.
#[derive(Clone, Copy)]
struct RowRead<'a> {
    wrapped: bool,
    text: &'a str,
    cells: &'a [CellRead],
}

impl RowRead<'_> {
    /// One cell's cluster — empty for a styled blank.
    fn cluster<'a>(&'a self, cell: &'a CellRead) -> &'a str {
        let start = usize::try_from(cell.offset).expect("a row's offset fits usize");
        let end = start + usize::try_from(cell.len).expect("a cluster's length fits usize");
        &self.text[start..end]
    }
}

impl Reader {
    /// The render state and its iterators: a live process allocates
    /// them, and nothing here can refuse.
    pub(super) fn new() -> Self {
        Self {
            render: RenderState::new().expect("the engine's render state allocates"),
            rows: RowIterator::new().expect("the engine's row iterator allocates"),
            cells: CellIterator::new().expect("the engine's cell iterator allocates"),
            raw: Vec::new(),
            cluster: String::new(),
            text: String::new(),
            read: Vec::new(),
        }
    }

    /// The visible screen's rows, top to bottom — each right-trimmed of
    /// its blank cells.
    pub(super) fn text_rows(&mut self, terminal: &mut Terminal<'_>) -> Vec<String> {
        let mut lines = Vec::new();
        self.walk(terminal, false, &mut |row| lines.push(plain_row(row)));
        lines
    }

    /// The visible screen's text, vt100's `contents()` law (the module
    /// doc) — the tests' `contents()`.
    #[cfg(test)]
    pub(super) fn text(&mut self, terminal: &mut Terminal<'_>) -> String {
        let mut out = String::new();
        let mut wrapping = false;
        self.walk(terminal, false, &mut |row| {
            let line = plain_row(row);
            // A blank row that continues a wrap is still its own line.
            if line.is_empty() && wrapping {
                out.push('\n');
            }
            out.push_str(&line);
            if !row.wrapped {
                out.push('\n');
            }
            wrapping = row.wrapped;
        });
        while out.ends_with('\n') {
            out.pop();
        }
        out
    }

    /// THE DUMP: the whole screen (scrollback + viewport) or the
    /// viewport alone, in one replay-safe byte stream — the module
    /// doc's law.
    pub(super) fn dump(&mut self, terminal: &mut Terminal<'_>, history: bool) -> String {
        let mut out = String::new();
        let mut current = Vt100::DEFAULT;
        let mut newline_pending = false;
        self.walk(terminal, history, &mut |row| {
            if newline_pending {
                out.push_str("\r\n");
            }
            let mut pending = 0usize;
            for cell in row.cells {
                for _ in 0..std::mem::take(&mut pending) {
                    out.push(' ');
                }
                if let Some(style) = cell.style {
                    let next = Vt100::of(style);
                    sgr_diff(&mut out, current, next);
                    current = next;
                } else if current != Vt100::DEFAULT {
                    // A default cell after styled ones: the reset alone.
                    out.push_str("\x1b[m");
                    current = Vt100::DEFAULT;
                }
                let cluster = row.cluster(cell);
                if cluster.is_empty() {
                    out.push(' ');
                } else {
                    out.push_str(cluster);
                }
            }
            newline_pending = !row.wrapped;
        });

        // THE RELATIVE RESTORE: the capture leaves its consumer on the
        // viewport's bottom row; `bottom - row` CUUs and one CHA seat
        // the daemon's exact cursor in ANY consumer. A cursor in
        // pending wrap sits past the last column (the CHA clamps).
        let rows = terminal
            .rows()
            .expect("a row count on a live terminal cannot fail");
        let (cursor_row, cursor_col) = cursor(terminal);
        let bottom = rows - 1;
        if cursor_row < bottom {
            out.push_str(&format!("\x1b[{}A", bottom - cursor_row));
        }
        out.push_str(&format!("\x1b[{}G", cursor_col + 1));
        out
    }

    /// Walk the screen's rows, a viewport at a time from the top, and
    /// hand each to `visit` — the history too when `history` is asked.
    fn walk(
        &mut self,
        terminal: &mut Terminal<'_>,
        history: bool,
        visit: &mut dyn FnMut(RowRead<'_>),
    ) {
        let rows = usize::from(
            terminal
                .rows()
                .expect("a row count on a live terminal cannot fail"),
        );
        let total = if history {
            terminal
                .total_rows()
                .expect("a row count on a live terminal cannot fail")
        } else {
            rows
        };
        // The viewport's top row, counted from the top of the
        // scrollback; the last step is clamped so the viewport ends on
        // the active area — and then overlaps the rows the step before
        // it already handed over, which are skipped.
        let mut top = 0;
        loop {
            let last = top + rows >= total;
            let seat = if last { total - rows } else { top };
            if history {
                terminal
                    .scroll_viewport(ScrollViewport::Row(seat))
                    .expect("a viewport seat inside the screen cannot fail");
            }
            let overlap = top.saturating_sub(seat);
            let snapshot = self
                .render
                .update(terminal)
                .expect("a render update on a live terminal allocates or cannot fail");
            {
                let mut iteration = self
                    .rows
                    .update(&snapshot)
                    .expect("a row iteration over a fresh snapshot cannot fail");
                let mut position = 0;
                while let Some(row) = iteration.next() {
                    if position < overlap {
                        position += 1;
                        continue;
                    }
                    position += 1;
                    let wrapped = row
                        .raw_row()
                        .expect("a row read on a live terminal cannot fail")
                        .is_wrapped()
                        .expect("a row read on a live terminal cannot fail");
                    self.raw.clear();
                    self.raw
                        .extend(row.cells_raw().expect("a row's cells cannot fail to read"));
                    self.text.clear();
                    self.read.clear();
                    let mut cells = self
                        .cells
                        .update(row)
                        .expect("a cell iteration over a live row cannot fail");
                    for (x, cell) in self.raw.iter().enumerate() {
                        let (wide, has_text, styled) = cell
                            .get_multi((cell::Wide, cell::HasText, cell::HasStyling))
                            .expect("a cell read on a live terminal cannot fail");
                        // A wide glyph's tail is its second column, not
                        // a cell of its own; a default cell is a blank
                        // that may still be deferred as a space.
                        if wide == CellWide::SpacerTail || !(has_text || styled) {
                            continue;
                        }
                        let x = u16::try_from(x).expect("a column index fits u16");
                        let offset = u32::try_from(self.text.len()).expect("a row fits u32");
                        if has_text {
                            cells
                                .select(x)
                                .expect("a column on the row cannot fail to select");
                            cells
                                .graphemes_utf8(&mut self.cluster)
                                .expect("a cluster read on a live cell cannot fail");
                            self.text.push_str(&self.cluster);
                        }
                        let style = if styled {
                            cells
                                .select(x)
                                .expect("a column on the row cannot fail to select");
                            Some(
                                cells
                                    .style()
                                    .expect("a style read on a live cell cannot fail"),
                            )
                        } else {
                            None
                        };
                        self.read.push(CellRead {
                            x,
                            wide: wide == CellWide::Wide,
                            offset,
                            len: u32::try_from(self.text.len()).expect("a row fits u32") - offset,
                            style,
                        });
                    }
                    visit(RowRead {
                        wrapped,
                        text: &self.text,
                        cells: &self.read,
                    });
                }
            }
            if last {
                break;
            }
            top += rows;
        }
        if history {
            terminal
                .scroll_viewport(ScrollViewport::Bottom)
                .expect("a viewport seat inside the screen cannot fail");
        }
    }
}

/// One row's plain text: its clusters padded into their columns, a
/// wide glyph in two, the blank cells that carry nothing unprinted.
fn plain_row(row: RowRead<'_>) -> String {
    let mut out = String::new();
    let mut col: u32 = 0;
    for cell in row.cells {
        while col < u32::from(cell.x) {
            out.push(' ');
            col += 1;
        }
        if cell.len > 0 {
            out.push_str(row.cluster(cell));
            col += if cell.wide { 2 } else { 1 };
        }
    }
    out
}

/// The cursor's place in the viewport: (row, column), as the dump's
/// restore and the tests read it. A cursor in pending wrap sits one
/// past the last column — where a vt100 grid leaves it.
pub(super) fn cursor(terminal: &Terminal<'_>) -> (u16, u16) {
    let row = terminal
        .cursor_y()
        .expect("a cursor read on a live terminal cannot fail");
    let pending = terminal
        .is_cursor_pending_wrap()
        .expect("a cursor read on a live terminal cannot fail");
    let col = if pending {
        terminal
            .cols()
            .expect("a column count on a live terminal cannot fail")
    } else {
        terminal
            .cursor_x()
            .expect("a cursor read on a live terminal cannot fail")
    };
    (row, col)
}

// ---- THE SGR VOCABULARY ----

/// The seven parts vt100 models of a style — the dump's whole
/// vocabulary. The attributes the engine models beyond them never
/// ride.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Vt100 {
    fg: StyleColor,
    bg: StyleColor,
    /// 0 normal, 1 bold, 2 dim — the field vt100's attrs keep.
    intensity: u8,
    italic: bool,
    underline: bool,
    inverse: bool,
}

impl Vt100 {
    const DEFAULT: Self = Self {
        fg: StyleColor::None,
        bg: StyleColor::None,
        intensity: 0,
        italic: false,
        underline: false,
        inverse: false,
    };

    fn of(style: Style) -> Self {
        Self {
            fg: style.fg_color,
            bg: style.bg_color,
            intensity: if style.bold {
                1
            } else if style.faint {
                2
            } else {
                0
            },
            italic: style.italic,
            underline: style.underline != Underline::None,
            inverse: style.inverse,
        }
    }
}

/// SGR at the transition only: nothing when the two views agree, the
/// bare reset when the next is the default, and otherwise one SGR
/// carrying just the parts that moved — foreground, background,
/// intensity, italic, underline, inverse, in that order.
fn sgr_diff(out: &mut String, from: Vt100, to: Vt100) {
    if from == to {
        return;
    }
    if to == Vt100::DEFAULT {
        out.push_str("\x1b[m");
        return;
    }
    let mut params: Vec<u32> = Vec::new();
    if from.fg != to.fg {
        push_color(&mut params, to.fg, true);
    }
    if from.bg != to.bg {
        push_color(&mut params, to.bg, false);
    }
    if from.intensity != to.intensity {
        params.push(match to.intensity {
            0 => 22,
            1 => 1,
            _ => 2,
        });
    }
    if from.italic != to.italic {
        params.push(if to.italic { 3 } else { 23 });
    }
    if from.underline != to.underline {
        params.push(if to.underline { 4 } else { 24 });
    }
    if from.inverse != to.inverse {
        params.push(if to.inverse { 7 } else { 27 });
    }
    let spoken: Vec<String> = params.iter().map(u32::to_string).collect();
    out.push_str("\x1b[");
    out.push_str(&spoken.join(";"));
    out.push('m');
}

/// One color's SGR parameters: the default (39/49), the two palette
/// ranges (30/40 and 90/100), the 256-color and truecolor forms.
fn push_color(params: &mut Vec<u32>, color: StyleColor, foreground: bool) {
    match color {
        StyleColor::None => params.push(if foreground { 39 } else { 49 }),
        StyleColor::Palette(index) => {
            let index = u32::from(index.0);
            if index < 8 {
                params.push(index + if foreground { 30 } else { 40 });
            } else if index < 16 {
                params.push(index + if foreground { 82 } else { 92 });
            } else {
                params.extend([if foreground { 38 } else { 48 }, 5, index]);
            }
        }
        StyleColor::Rgb(rgb) => params.extend([
            if foreground { 38 } else { 48 },
            2,
            u32::from(rgb.r),
            u32::from(rgb.g),
            u32::from(rgb.b),
        ]),
    }
}
