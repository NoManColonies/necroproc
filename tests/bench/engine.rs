//! The engines, measured (127): the old daemon's vt100 screen against
//! libghostty-vt on the same bytes — THE SWAP'S STOP POINT, and since
//! the swap the record of what the daemon left and took — in TWO
//! SHAPES (128): the parse ALONE, the daemon's own cost (one owner
//! thread a process feeds the engine, and nothing else reads it), and
//! the parse with a WINDOW built after every chunk, the client's cost
//! (what a pane pays a frame). No daemon, no socket, no product code:
//! one harness feeds the four tapes (`tapes.rs`) to each engine and
//! reads the CPU each one spent.
//!
//! THE WINDOW IS THE CLIENT'S SHAPE: after every 16 KiB chunk the
//! pane's rows and columns are copied into an OWNED grid — vt100
//! through the `Screen::cell` loop, the way `PaneScreen::new` reads it
//! (`src/tui/term.rs`), libghostty-vt the one way every window is read
//! off the engine (`Window::read`). THE WINDOW IS THE
//! PRODUCT'S OWN SINCE 129 (`necroproc::screen::{Cell, Window}`): the
//! bridge this bench carried in miniature retired into it, and vt100's
//! side now fills the product's window through a bench-local adapter —
//! the one writer outside the seat. The pins hold the two engines to
//! one window, cell for cell, the wide bit included.
//!
//! THE ACCOUNTING IS 125's: `libc::getrusage(RUSAGE_SELF)` deltas, and
//! the feed is the pump's own — 16 KiB chunks. An engine warms on a
//! quarter of its tape (its steady state: the scrollback is full), then
//! takes three whole-tape passes, each its own delta — in the shape it
//! is measured in, window and all; the table prints every pass and
//! keeps the best, the engine's floor, the least the machine's noise
//! adds. EACH TAPE RUNS UNDER BOTH ORDERS of its shapes — the parse
//! first with vt100 first inside a shape, then the window first with
//! libghostty-vt first — and every cell keeps its lesser floor: the
//! order of measurement can only add to a number, so the lesser is the
//! engine's own, and an order's effect is never read as an engine's.
//!
//! THE HISTORY COLUMN IS A FINDING, NOT A DECORATION: the engines keep
//! history by different laws. vt100 keeps exactly the configured
//! lines — the OLD daemon's thousand. libghostty-vt, THE DAEMON'S
//! ENGINE SINCE THE SWAP, keeps a byte budget: it enforces either of
//! its two limits (bytes or lines) a whole page at a time (its own
//! words: "complete historical pages are the smallest unit that
//! enforcement removes"), so a budget's lines are a range that moves
//! with the content and the width — at 80 columns a page is roughly
//! 250 to 530 rows. The seat follows the daemon's law as the swap
//! seated it (`src/screen/`): the byte cap, and no line limit —
//! `None` on the line setter is the engine's "unlimited". The column
//! prints what that left beside vt100's thousand.
//!
//! THE GATE IS THE USER's: the ignored test prints the table with the
//! gate's arithmetic beside it — 128's criteria, fixed before this
//! measure — and asserts nothing about speed; a threshold in the
//! battery would be a flaky test, and the ruling on these numbers is
//! the ledger's.

use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use libghostty_vt::Terminal;
use necroproc::screen::Cell;
use necroproc::screen::Paint;
use necroproc::screen::Window;
use necroproc::screen::WindowReader;
use vt100::Cell as VtCell;
use vt100::Color as VtColor;
use vt100::Parser;

use crate::COLS;
use crate::ROWS;
use crate::SCROLLBACK;
use crate::SCROLLBACK_CAPACITY;
use crate::cpu_seconds;
use crate::tapes::MIB;
use crate::tapes::TAPE;
use crate::tapes::Tape;
use crate::tapes::records_per_mib;

/// The feed's chunk — the pump's own (`CHUNK`, `src/supervisor/pump.rs`):
/// each engine sees the bytes as the daemon hands its screen.
const CHUNK: usize = 16 * 1024;

/// Whole-tape passes per measured engine; the table keeps the best.
const PASSES: usize = 3;

// ---- THE SHAPES ----

/// The two shapes a tape runs in: the daemon's — the parse alone — and
/// the client's — the parse, then a window after every chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Parse,
    ParseAndWindow,
}

impl Shape {
    const ALL: [Self; 2] = [Self::Parse, Self::ParseAndWindow];

    fn label(self) -> &'static str {
        match self {
            Self::Parse => "parse",
            Self::ParseAndWindow => "parse + window",
        }
    }

    /// Whether a chunk closes with a window.
    fn windows(self) -> bool {
        self == Self::ParseAndWindow
    }
}

// ---- THE WINDOW (the client's shape; the product's own type) ----

/// vt100's colour as the pane's renderer takes it.
fn paint_of_vt100(color: VtColor) -> Paint {
    match color {
        VtColor::Default => Paint::Default,
        VtColor::Idx(index) => Paint::Idx(index),
        VtColor::Rgb(r, g, b) => Paint::Rgb(r, g, b),
    }
}

/// vt100's cell into the product's own — the bench-local adapter, the
/// one writer outside the seat. The five attributes the pane's renderer
/// reads, and the wide bit: vt100 marks the head of a two-column
/// cluster with `is_wide`, its second column an empty cell.
fn cell_of_vt100(cell: &VtCell) -> Cell {
    let mut attrs = 0;
    if cell.bold() {
        attrs |= Cell::BOLD;
    }
    if cell.italic() {
        attrs |= Cell::ITALIC;
    }
    if cell.underline() {
        attrs |= Cell::UNDERLINE;
    }
    if cell.inverse() {
        attrs |= Cell::INVERSE;
    }
    if cell.dim() {
        attrs |= Cell::DIM;
    }
    if cell.is_wide() {
        attrs |= Cell::WIDE;
    }
    Cell::new(
        cell.contents(),
        paint_of_vt100(cell.fgcolor()),
        paint_of_vt100(cell.bgcolor()),
        attrs,
    )
}

// ---- THE ENGINES ----

/// One engine's seat behind the bench: born at the shared shape, fed
/// the tape's bytes, asked for its window and how many rows of history
/// it kept. Both engines live and die on the bench's own thread —
/// libghostty-vt's terminal is `!Send`, and vt100's parser asks for
/// nothing.
trait Engine {
    fn born() -> Self;
    fn feed(&mut self, chunk: &[u8]);
    /// Copy the engine's viewport into the window — the live screen —
    /// the seat facts read beside the cells.
    fn window(&mut self, into: &mut Window);
    fn scrollback_rows(&self) -> usize;
}

impl Engine for Parser {
    fn born() -> Self {
        Parser::new(ROWS, COLS, SCROLLBACK)
    }

    fn feed(&mut self, chunk: &[u8]) {
        self.process(chunk);
    }

    /// `PaneScreen::new`'s loop (`src/tui/term.rs`): every pane cell is
    /// the child's cell at its row — the live screen, a bench parser
    /// never scrolled.
    fn window(&mut self, into: &mut Window) {
        let screen = self.screen();
        for row in 0..ROWS.get() {
            for col in 0..COLS.get() {
                into.put(
                    row,
                    col,
                    screen
                        .cell(row, col)
                        .map_or_else(Cell::blank, cell_of_vt100),
                );
            }
        }
        into.set_seat(
            screen.cursor_position(),
            screen.scrollback(),
            screen.scrollback_len(),
        );
    }

    fn scrollback_rows(&self) -> usize {
        self.screen().scrollback_len()
    }
}

/// libghostty-vt's seat: the terminal and the product's own reader —
/// born once and reused a frame at a time, as the client seat's owner
/// reuses its own.
struct Ghostty {
    terminal: Terminal<'static>,
    reader: WindowReader,
}

impl Engine for Ghostty {
    fn born() -> Self {
        // THE DAEMON'S LAW, as the swap seats it on every screen: the
        // byte cap, and never a line count — `None` on the line setter
        // is the engine's "unlimited" (the module doc). The table's
        // history column shows what the budget left.
        let mut terminal = Terminal::new(COLS.get(), ROWS.get())
            .expect("the engine's terminal is born at the shared geometry");
        terminal
            .set_scrollback_max_lines(None)
            .expect("the engine takes an unlimited line count");
        terminal
            .set_scrollback_max_bytes(Some(
                usize::try_from(SCROLLBACK_CAPACITY).expect("the budget fits usize"),
            ))
            .expect("the engine takes its byte cap");
        Self {
            terminal,
            reader: WindowReader::new(),
        }
    }

    fn feed(&mut self, chunk: &[u8]) {
        self.terminal.vt_write(chunk);
    }

    /// The one way every window is read off the engine — the product's
    /// own function, the buffer handed back for the re-use.
    fn window(&mut self, into: &mut Window) {
        let buffer = std::mem::replace(into, Window::empty());
        *into = Window::read(&self.terminal, &mut self.reader, Some(buffer));
    }

    fn scrollback_rows(&self) -> usize {
        self.terminal
            .scrollback_rows()
            .expect("a row count on a live terminal cannot fail")
    }
}

/// The tape through one engine, the pump's way: 16 KiB at a time — and
/// a window after every chunk when the shape is the client's.
fn feed<E: Engine>(engine: &mut E, tape: &[u8], shape: Shape) {
    let mut window = Window::new(ROWS.get(), COLS.get());
    for chunk in tape.chunks(CHUNK) {
        engine.feed(chunk);
        if shape.windows() {
            engine.window(&mut window);
        }
    }
}

/// The engine's log, counted. The engine is silent unless a logger is
/// installed; the bench installs a tally so the table can say whether
/// a tape carried anything the engine would log — and so nothing
/// reaches stderr mid-measurement.
struct LogTally;

static LOG_LINES: AtomicUsize = AtomicUsize::new(0);

impl libghostty_vt::sys::Logger for LogTally {
    fn log(&self, _level: libghostty_vt::sys::Level, _scope: &str, _message: &str) {
        LOG_LINES.fetch_add(1, Ordering::Relaxed);
    }
}

// ---- THE ACCOUNTING ----

/// CPU milliseconds per MiB of tape — the table's unit.
fn ms_per_mib(cpu_s: f64, bytes: usize) -> f64 {
    cpu_s * 1000.0 * MIB as f64 / bytes as f64
}

/// One engine on one tape, in one shape: every pass's CPU ms per MiB,
/// and the history the engine kept when the tape ran out.
#[derive(Clone, Copy)]
struct Sample {
    passes: [f64; PASSES],
    scrollback_rows: usize,
}

impl Sample {
    /// The best pass — the engine's floor.
    fn best(&self) -> f64 {
        self.passes.iter().copied().fold(f64::INFINITY, f64::min)
    }

    /// The lesser floor of two samples — the order of measurement can
    /// only add to a number, so the lesser is the engine's own.
    fn better(self, other: Self) -> Self {
        if self.best() <= other.best() {
            self
        } else {
            other
        }
    }
}

/// The warm pass (a quarter of the tape — the engine's steady state),
/// then [`PASSES`] whole-tape passes, each its own `RUSAGE_SELF`
/// delta — the shape's work in every pass.
fn measure<E: Engine>(tape: &[u8], shape: Shape) -> Sample {
    let mut engine = E::born();
    feed(&mut engine, &tape[..tape.len() / 4], shape);

    let mut passes = [0.0; PASSES];
    for pass in &mut passes {
        let before = cpu_seconds(libc::RUSAGE_SELF);
        feed(&mut engine, tape, shape);
        let cpu_s = cpu_seconds(libc::RUSAGE_SELF) - before;
        *pass = ms_per_mib(cpu_s, tape.len());
    }
    Sample {
        passes,
        scrollback_rows: engine.scrollback_rows(),
    }
}

// ---- THE GATE ----

/// THE GATE'S CRITERIA on one shape (128): libghostty-vt costs at most
/// HALF of vt100's on `yes`, and NO MORE than vt100's on each real
/// tape after it — the bounds themselves are met.
fn shape_opens(ratios: &[f64]) -> bool {
    ratios[0] <= 0.5 && ratios[1..].iter().all(|ratio| *ratio <= 1.0)
}

// ---- THE TABLE ----

/// Both engines on one tape, in one shape.
struct Pair {
    vt100: Sample,
    ghostty: Sample,
}

impl Pair {
    /// libghostty-vt's share of vt100's cost on the best pass — the
    /// gate's unit.
    fn ratio(&self) -> f64 {
        self.ghostty.best() / self.vt100.best()
    }

    /// The lesser floor per engine, of two orders' measurements.
    fn better(self, other: Self) -> Self {
        Self {
            vt100: self.vt100.better(other.vt100),
            ghostty: self.ghostty.better(other.ghostty),
        }
    }
}

/// Both engines in both shapes, in ONE order: `first`'s shape before
/// the other's, and inside a shape the engines as `vt100_first` names.
/// The answer is per shape, the parse first.
fn measure_order(bytes: &[u8], first: Shape, vt100_first: bool) -> [Pair; 2] {
    let second = if first.windows() {
        Shape::Parse
    } else {
        Shape::ParseAndWindow
    };
    let pair = |shape: Shape| {
        if vt100_first {
            let vt100 = measure::<Parser>(bytes, shape);
            Pair {
                vt100,
                ghostty: measure::<Ghostty>(bytes, shape),
            }
        } else {
            let ghostty = measure::<Ghostty>(bytes, shape);
            Pair {
                vt100: measure::<Parser>(bytes, shape),
                ghostty,
            }
        }
    };
    if first.windows() {
        [pair(second), pair(first)]
    } else {
        [pair(first), pair(second)]
    }
}

/// One tape's row: its shape, and both engines' samples in both shapes.
struct Row {
    tape: Tape,
    unit_bytes: usize,
    records_per_mib: usize,
    parse: Pair,
    window: Pair,
}

impl Row {
    fn pair(&self, shape: Shape) -> &Pair {
        if shape.windows() {
            &self.window
        } else {
            &self.parse
        }
    }
}

/// The table: per tape, per shape, per engine, the passes and the
/// best; the history kept; the engine's log tally; then the gate's
/// arithmetic.
fn print_table(rows: &[Row], tallied: bool) {
    println!(
        "\nThe engine table — CPU ms per MiB; {} MiB a tape in {} KiB chunks; \
         a window after every chunk in the client's shape; {PASSES} whole-tape \
         passes after a warm quarter, in the shape measured; each tape under \
         both orders of its shapes, the lesser floor kept",
        TAPE / MIB,
        CHUNK / 1024
    );
    println!(
        "{:<10} {:>6} {:>12} {:<15} {:<13} {:<24} {:>7} {:>8}",
        "tape", "unit B", "rec/MiB", "shape", "engine", "passes", "best", "history"
    );
    let mut ratios: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
    for row in rows.iter() {
        println!(
            "{:<10} {:>6} {:>12}",
            row.tape.label(),
            row.unit_bytes,
            row.records_per_mib
        );
        for shape in Shape::ALL {
            let pair = row.pair(shape);
            ratios[usize::from(shape.windows())].push(pair.ratio());
            for (engine, sample) in [("vt100", &pair.vt100), ("libghostty-vt", &pair.ghostty)] {
                let passes = sample
                    .passes
                    .iter()
                    .map(|ms| format!("{ms:.2}"))
                    .collect::<Vec<_>>()
                    .join("  ");
                println!(
                    "{:<10} {:>6} {:>12} {:<15} {:<13} {:<24} {:>7.2} {:>8}",
                    "",
                    "",
                    "",
                    shape.label(),
                    engine,
                    passes,
                    sample.best(),
                    sample.scrollback_rows
                );
            }
            println!(
                "{:<10} {:>6} {:>12} {:<15} libghostty-vt / vt100 on the best pass: {:.2}",
                "",
                "",
                "",
                shape.label(),
                pair.ratio()
            );
        }
    }
    if tallied {
        println!(
            "the engine's log lines across the table: {}",
            LOG_LINES.load(Ordering::Relaxed)
        );
    } else {
        println!("the engine's log lines across the table: not counted (no seat in this process)");
    }

    println!(
        "\nTHE GATE — 128's criteria: libghostty-vt costs at most half of vt100's on `{}`, \
         no more than vt100's on each real tape, in BOTH shapes",
        rows[0].tape.label()
    );
    for shape in Shape::ALL {
        let shape_ratios = &ratios[usize::from(shape.windows())];
        for (index, (row, ratio)) in rows.iter().zip(shape_ratios).enumerate() {
            let (bound, criterion) = if index == 0 {
                (0.5, "at most half")
            } else {
                (1.0, "no more than vt100's")
            };
            println!(
                "  {:<10} {:<15} {:>5.2}  {criterion} — {}",
                row.tape.label(),
                shape.label(),
                ratio,
                if *ratio <= bound { "met" } else { "NOT met" }
            );
        }
        println!(
            "  {:<10} {:<15} the shape {}",
            "",
            shape.label(),
            if shape_opens(shape_ratios) {
                "opens"
            } else {
                "does not open"
            }
        );
    }
    let opens = ratios.iter().all(|shape| shape_opens(shape));
    println!(
        "THE GATE'S ARITHMETIC ON THIS TABLE: {} — the ruling is the user's",
        if opens {
            "every criterion met, in both shapes"
        } else {
            "a criterion is not met"
        }
    );
}

/// THE MEASURING TEST: one row a tape, both engines, both shapes, the
/// table — each tape under both orders (the module doc), every cell
/// keeping its lesser floor.
#[test]
#[ignore = "run deliberately: `just cargo test --release --test bench the_engine_table -- --ignored --nocapture`"]
fn the_engine_table() {
    // The seat takes one handler a process, and only before the engine
    // is first used; if another test in this process got there first
    // there is nothing to count, and the table says so.
    let tallied = libghostty_vt::sys::LOGGER.install(&LogTally).is_ok();

    let mut rows = Vec::new();
    for tape in Tape::ALL {
        let (bytes, records) = tape.build();
        let [parse_a, window_a] = measure_order(&bytes, Shape::Parse, true);
        let [parse_b, window_b] = measure_order(&bytes, Shape::ParseAndWindow, false);
        rows.push(Row {
            tape,
            unit_bytes: tape.unit_bytes(),
            records_per_mib: records_per_mib(records, bytes.len()),
            parse: parse_a.better(parse_b),
            window: window_a.better(window_b),
        });
    }
    print_table(&rows, tallied);
}

#[cfg(test)]
mod tests;
