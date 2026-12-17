//! The engine, measured (127): libghostty-vt on the tapes — THE RECORD
//! of what the swap took, and the tree's one terminal engine since the
//! clients moved onto it (129) and vt100 left (130) — in TWO SHAPES
//! (128): the parse ALONE, the daemon's own cost (one owner thread a
//! process feeds the engine, and nothing else reads it), and the parse
//! with a WINDOW built after every chunk, the client's cost (what a pane
//! pays a frame). No daemon, no socket, no product code beyond the
//! window: one harness feeds the five tapes (`tapes.rs`) to the engine
//! and reads the CPU it spent.
//!
//! THE WINDOW IS THE CLIENT'S SHAPE: after every 16 KiB chunk the
//! pane's rows and columns are copied into an OWNED window — the
//! product's own (`necroproc::screen::Window`), through the one way
//! every window is read off the engine (`Window::read`). Before 130 a
//! second column stood here, vt100's, and the table was a gate: the
//! readings that opened it are 127's, 128's and 129's seals, and
//! vt100's reading of each tape's final window is WRITTEN DOWN under
//! `tests/bench/fixtures/` — the engine is held to the writing
//! (`engine/tests.rs`).
//!
//! THE ACCOUNTING IS 125's: `libc::getrusage(RUSAGE_SELF)` deltas, and
//! the feed is the pump's own — 16 KiB chunks. An engine warms on a
//! quarter of its tape (its steady state: the scrollback is full), then
//! takes three whole-tape passes, each its own delta — in the shape it
//! is measured in, window and all; the table prints every pass and
//! keeps the best, the engine's floor, the least the machine's noise
//! adds. EACH TAPE RUNS UNDER BOTH ORDERS of its shapes — the parse
//! first, then the window first — and every cell keeps its lesser
//! floor: a process's first measurement reads high, so the order of
//! measurement can only add to a number, and an order's effect is
//! never read as the engine's.
//!
//! THE HISTORY COLUMN IS A FINDING, NOT A DECORATION: the engine keeps
//! a byte budget: it enforces either of its two limits (bytes or lines)
//! a whole page at a time (its own words: "complete historical pages
//! are the smallest unit that enforcement removes"), so a budget's
//! lines are a range that moves with the content and the width — at 80
//! columns a page is roughly 250 to 530 rows. The seat follows the
//! daemon's law as the swap seated it (`src/screen/`): the byte cap,
//! and no line limit — `None` on the line setter is the engine's
//! "unlimited".
//!
//! THE WATCH: every cell prints beside the range 129's seal wrote for
//! it — the last table measured against a reference — within, below or
//! above. The ignored test prints the table and asserts nothing about
//! speed; a threshold in the battery would be a flaky test, and the
//! ruling on these numbers is the ledger's.

use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use libghostty_vt::Terminal;
use necroproc::screen::Window;
use necroproc::screen::WindowReader;

use crate::COLS;
use crate::ROWS;
use crate::SCROLLBACK_CAPACITY;
use crate::cpu_seconds;
use crate::tapes::MIB;
use crate::tapes::TAPE;
use crate::tapes::Tape;
use crate::tapes::records_per_mib;

/// The feed's chunk — the pump's own (`CHUNK`, `src/supervisor/pump.rs`):
/// the engine sees the bytes as the daemon hands its screen.
const CHUNK: usize = 16 * 1024;

/// Whole-tape passes per measured shape; the table keeps the best.
const PASSES: usize = 3;

/// 129's seal — the best pass of three runs, per tape and shape, CPU ms
/// per MiB, as the last table measured against a reference printed
/// them. The watch's anchor: every cell below is read beside its range.
const SEALED_129: [(&str, [f64; 2], [f64; 2]); 5] = [
    ("yes", [5.91, 5.99], [6.75, 6.77]),
    ("build-log", [0.45, 0.46], [1.65, 1.67]),
    ("repaint", [0.78, 0.79], [2.60, 2.63]),
    ("spinner", [2.59, 2.61], [3.38, 3.41]),
    ("wide", [2.18, 2.22], [3.36, 3.38]),
];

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
        self == Shape::ParseAndWindow
    }

    /// The range 129's seal wrote for a tape in this shape.
    fn sealed(self, tape: &str) -> [f64; 2] {
        let (_, parse, window) = SEALED_129
            .iter()
            .find(|(name, _, _)| *name == tape)
            .unwrap_or_else(|| panic!("129's seal holds no row for {tape:?}"));
        if self.windows() { *window } else { *parse }
    }
}

// ---- THE ENGINE ----

/// The engine's seat behind the bench: born at the shared shape, fed the
/// tape's bytes, asked for its window and how many rows of history it
/// kept. It lives and dies on the bench's own thread — the terminal is
/// `!Send`.
struct Engine {
    terminal: Terminal<'static>,
    reader: WindowReader,
}

impl Engine {
    /// THE DAEMON'S LAW, as the swap seats it on every screen: the byte
    /// cap, and never a line count — `None` on the line setter is the
    /// engine's "unlimited" (the module doc). The table's history column
    /// shows what the budget left.
    fn born() -> Self {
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

/// The tape through the engine, the pump's way: 16 KiB at a time — and
/// a window after every chunk when the shape is the client's.
fn feed(engine: &mut Engine, tape: &[u8], shape: Shape) {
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

/// The engine on one tape, in one shape: every pass's CPU ms per MiB,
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
fn measure(tape: &[u8], shape: Shape) -> Sample {
    let mut engine = Engine::born();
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

// ---- THE WATCH ----

/// What a cell says beside the range the last seal wrote for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Below,
    Within,
    Above,
}

impl Verdict {
    fn label(self) -> &'static str {
        match self {
            Self::Below => "below",
            Self::Within => "within",
            Self::Above => "above",
        }
    }
}

/// A cell against its sealed range: inside it `Within`, under its
/// floor `Below`, over its ceiling `Above` — the equal itself within.
fn watch(best: f64, sealed: [f64; 2]) -> Verdict {
    if best < sealed[0] {
        Verdict::Below
    } else if best > sealed[1] {
        Verdict::Above
    } else {
        Verdict::Within
    }
}

// ---- THE TABLE ----

/// Both shapes in ONE order: `first`'s shape before the other's. The
/// answer is per shape, the parse first.
fn measure_order(bytes: &[u8], first: Shape) -> [Sample; 2] {
    let second = if first.windows() {
        Shape::Parse
    } else {
        Shape::ParseAndWindow
    };
    if first.windows() {
        [measure(bytes, second), measure(bytes, first)]
    } else {
        [measure(bytes, first), measure(bytes, second)]
    }
}

/// One tape's row: its shape, and the engine's samples in both shapes.
struct Row {
    tape: Tape,
    unit_bytes: usize,
    records_per_mib: usize,
    parse: Sample,
    window: Sample,
}

impl Row {
    fn sample(&self, shape: Shape) -> &Sample {
        if shape.windows() {
            &self.window
        } else {
            &self.parse
        }
    }
}

/// The table: per tape, per shape, the passes and the best; the history
/// kept; 129's seal beside every cell; the engine's log tally.
fn print_table(rows: &[Row], tallied: bool) {
    println!(
        "\nThe engine table — CPU ms per MiB; {} MiB a tape in {} KiB chunks; \
         a window after every chunk in the client's shape; {PASSES} whole-tape \
         passes after a warm quarter, in the shape measured; each tape under \
         both orders of its shapes, the lesser floor kept; 129's seal beside \
         every cell",
        TAPE / MIB,
        CHUNK / 1024
    );
    println!(
        "{:<10} {:>6} {:>12} {:<15} {:<24} {:>7} {:>8} {:<13} watch",
        "tape", "unit B", "rec/MiB", "shape", "passes", "best", "history", "129's seal"
    );
    for row in rows {
        for shape in Shape::ALL {
            let sample = row.sample(shape);
            let sealed = shape.sealed(row.tape.label());
            let passes = sample
                .passes
                .iter()
                .map(|ms| format!("{ms:.2}"))
                .collect::<Vec<_>>()
                .join("  ");
            println!(
                "{:<10} {:>6} {:>12} {:<15} {:<24} {:>7.2} {:>8} {:<13} {}",
                row.tape.label(),
                row.unit_bytes,
                row.records_per_mib,
                shape.label(),
                passes,
                sample.best(),
                sample.scrollback_rows,
                format!("{:.2}–{:.2}", sealed[0], sealed[1]),
                watch(sample.best(), sealed).label()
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
    // THE WATCH's sum: a cell above its range is the news; below is the
    // machine's kindness or the engine's own, and says so by count.
    let verdicts: Vec<Verdict> = rows
        .iter()
        .flat_map(|row| {
            Shape::ALL.map(|shape| watch(row.sample(shape).best(), shape.sealed(row.tape.label())))
        })
        .collect();
    let above = verdicts
        .iter()
        .filter(|verdict| **verdict == Verdict::Above)
        .count();
    let below = verdicts
        .iter()
        .filter(|verdict| **verdict == Verdict::Below)
        .count();
    let sum = match (above, below) {
        (0, 0) => "every cell within".to_owned(),
        (0, below) => format!("none above, {below} below their floor"),
        (above, 0) => format!("{above} ABOVE their range — the ruling is the user's"),
        (above, below) => format!(
            "{above} ABOVE their range (the ruling is the user's), {below} below their floor"
        ),
    };
    println!("\nTHE WATCH: every cell against the range 129's seal wrote for it — {sum}");
}

/// THE MEASURING TEST: one row a tape, both shapes, the table — each
/// tape under both orders (the module doc), every cell keeping its
/// lesser floor.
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
        let [parse_a, window_a] = measure_order(&bytes, Shape::Parse);
        let [parse_b, window_b] = measure_order(&bytes, Shape::ParseAndWindow);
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
