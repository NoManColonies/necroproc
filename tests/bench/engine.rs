//! The engines, parse alone (127): the daemon's vt100 screen against
//! libghostty-vt on the same bytes — THE SWAP'S STOP POINT. No daemon,
//! no socket, no product code: one harness feeds four tapes, built in
//! memory, to each engine and reads the CPU each one spent.
//!
//! THE TAPES ARE SHAPES, 4 MiB each: `yes` — `y\r\n` repeated, the
//! PTY's ONLCR form of 125's flood, a scroll for every three bytes; a
//! build log — 111-column compile lines that wrap at 80, every seventh
//! followed by a green finished line; a full-screen repaint — cursor
//! home, 24 rows in their own truecolor foregrounds, the last row's
//! newline scrolling once and a reverse-video status row landing on the
//! new bottom line; a one-line spinner — erase-line, carriage return, a
//! cyan glyph, a counter, never a scroll. The first is the flood 125
//! measured; the other three are what a watched process prints all day.
//!
//! THE ACCOUNTING IS 125's: `libc::getrusage(RUSAGE_SELF)` deltas, and
//! the feed is the pump's own — 16 KiB chunks. An engine warms on a
//! quarter of its tape (its steady state: the scrollback is full), then
//! takes three whole-tape passes, each its own delta; the table prints
//! every pass and keeps the best — the engine's floor, the least the
//! machine's noise adds.
//!
//! THE HISTORY COLUMN IS A FINDING, NOT A DECORATION: the engines keep
//! history by different laws. vt100 keeps exactly the configured
//! lines. libghostty-vt has two limits — bytes and lines — and
//! enforces either a whole page at a time (its own words: "complete
//! historical pages are the smallest unit that enforcement removes"),
//! so a line limit is a ceiling: the history sits somewhere between a
//! page under the limit and the limit itself, by content and by where
//! the feed ends — at 80 columns a page is roughly 250 to 530 rows.
//! Its byte cap defaults to 10,000 — under the engine's two-page
//! floor, where no line limit matters at all — and `None` on either
//! setter restores the default rather than lifting a cap. So the seat
//! sets the configured lines and no byte cap, and the column prints
//! what that left beside vt100's thousand; how the daemon's own
//! `scrollback` setting becomes these two limits is the swap's
//! question, not the bench's.
//!
//! THE READING IS THE USER's: the ignored test prints the table with
//! the stop point's arithmetic beside it and asserts nothing about
//! speed — a threshold in the battery would be a flaky test, and the
//! ruling on these numbers is the ledger's.

use std::io::Write as _;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use libghostty_vt::Terminal;
use libghostty_vt::sys::Level;
use libghostty_vt::sys::Logger;
use vt100::Parser;

use crate::COLS;
use crate::ROWS;
use crate::SCROLLBACK;
use crate::cpu_seconds;

/// The feed's chunk — the pump's own (`CHUNK`, `src/supervisor/pump.rs`):
/// each engine sees the bytes as the daemon hands its screen.
const CHUNK: usize = 16 * 1024;

/// One tape's length. Whole records only, so a tape runs past it by
/// less than one record. Long enough that a pass dwarfs its own
/// measurement; short enough that eight warm-ups and twenty-four
/// passes stay a coffee.
const TAPE: usize = 4 * 1024 * 1024;

/// Whole-tape passes per measured engine; the table keeps the best.
const PASSES: usize = 3;

const MIB: usize = 1024 * 1024;

// ---- THE TAPES ----

/// The four tapes. Each is a builder of one RECORD at a time — a line,
/// a log record, a frame — so a tape is a whole number of them and
/// never ends mid-sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tape {
    /// `y\r\n`: a line per write, a scroll per line.
    Yes,
    /// A cargo-shaped log: long wrapped compile lines, a green
    /// finished line every seventh record.
    BuildLog,
    /// A full-screen TUI frame.
    Repaint,
    /// A one-line spinner redraw.
    Spinner,
}

impl Tape {
    /// The table's rows, in order.
    const ALL: [Self; 4] = [Self::Yes, Self::BuildLog, Self::Repaint, Self::Spinner];

    fn label(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::BuildLog => "build-log",
            Self::Repaint => "repaint",
            Self::Spinner => "spinner",
        }
    }

    /// Append record `n` of the tape — the tape's whole shape, one
    /// unit of it.
    fn push_record(self, n: usize, out: &mut Vec<u8>) {
        match self {
            Self::Yes => out.extend_from_slice(b"y\r\n"),
            Self::BuildLog => {
                let _ = write!(
                    out,
                    "   Compiling crate-{n} v0.{n}.3 (/Users/someone/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/crate-{n}-0.{n}.3)\r\n"
                );
                if n.is_multiple_of(7) {
                    let _ = write!(
                        out,
                        "\x1b[32m    Finished `dev` profile [unoptimized] target(s) in {}.{:02}s\x1b[0m\r\n",
                        n % 90 + 1,
                        n % 100
                    );
                }
            }
            Self::Repaint => {
                out.extend_from_slice(b"\x1b[H");
                for row in 0..ROWS.get() as usize {
                    let _ = write!(out, "\x1b[38;2;{};80;{}m", 100 + row * 5, 200 - row * 6);
                    let letter = b'a' + (row % 26) as u8;
                    for col in 0..COLS.get() as usize {
                        out.push(if col % 10 == 9 { b' ' } else { letter });
                    }
                    out.extend_from_slice(b"\x1b[0m\r\n");
                }
                out.extend_from_slice(b"\x1b[7m normal  /tmp/some/file.rs  +12 -3  \x1b[0m");
            }
            Self::Spinner => {
                // The spinner's four frames — braille and a wheel of
                // dharma, cited by code point: none is typed here.
                const GLYPHS: [char; 4] = ['\u{280B}', '\u{2819}', '\u{2839}', '\u{2638}'];
                let _ = write!(
                    out,
                    "\x1b[2K\r\x1b[36m{}\x1b[0m working {n:6} items",
                    GLYPHS[n % GLYPHS.len()]
                );
            }
        }
    }

    /// A plain record's bytes — record 1 (the build log's record 0
    /// carries its finished line): the table's unit column.
    fn unit_bytes(self) -> usize {
        let mut record = Vec::new();
        self.push_record(1, &mut record);
        record.len()
    }

    /// The tape: records until the length is reached. Returns the
    /// bytes and how many records they are.
    fn build(self) -> (Vec<u8>, usize) {
        let mut tape = Vec::with_capacity(TAPE + 256);
        let mut records = 0;
        while tape.len() < TAPE {
            self.push_record(records, &mut tape);
            records += 1;
        }
        (tape, records)
    }
}

/// Records a MiB of tape — whole records; the table's shape column.
fn records_per_mib(records: usize, bytes: usize) -> usize {
    records * MIB / bytes
}

// ---- THE ENGINES ----

/// One engine's seat behind the bench: born at the shared shape, fed
/// the tape's bytes, asked how many rows of history it kept. Both
/// engines live and die on the bench's own thread — libghostty-vt's
/// terminal is `!Send`, and vt100's parser asks for nothing.
trait Engine {
    fn born() -> Self;
    fn feed(&mut self, chunk: &[u8]);
    fn scrollback_rows(&self) -> usize;
}

impl Engine for Parser {
    fn born() -> Self {
        Parser::new(ROWS, COLS, SCROLLBACK)
    }

    fn feed(&mut self, chunk: &[u8]) {
        self.process(chunk);
    }

    fn scrollback_rows(&self) -> usize {
        self.screen().scrollback_len()
    }
}

impl Engine for Terminal<'static> {
    fn born() -> Self {
        // Both of the engine's limits, set on purpose (the module doc):
        // the configured lines, and no byte cap — `None` would restore
        // a 10,000-byte default under the engine's floor, so "no cap"
        // is spelled as the largest value. The table's history column
        // shows what the line limit left.
        let mut terminal = Terminal::new(COLS.get(), ROWS.get())
            .expect("the engine's terminal is born at the shared geometry");
        terminal
            .set_scrollback_max_lines(Some(SCROLLBACK))
            .expect("the engine takes its line limit");
        terminal
            .set_scrollback_max_bytes(Some(usize::MAX))
            .expect("the engine takes its byte cap");
        terminal
    }

    fn feed(&mut self, chunk: &[u8]) {
        self.vt_write(chunk);
    }

    fn scrollback_rows(&self) -> usize {
        self.scrollback_rows()
            .expect("a row count on a live terminal cannot fail")
    }
}

/// The tape through one engine, the pump's way: 16 KiB at a time.
fn feed<E: Engine>(engine: &mut E, tape: &[u8]) {
    for chunk in tape.chunks(CHUNK) {
        engine.feed(chunk);
    }
}

/// The engine's log, counted. The engine is silent unless a logger is
/// installed; the bench installs a tally so the table can say whether
/// a tape carried anything the engine would log — and so nothing
/// reaches stderr mid-measurement.
struct LogTally;

static LOG_LINES: AtomicUsize = AtomicUsize::new(0);

impl Logger for LogTally {
    fn log(&self, _level: Level, _scope: &str, _message: &str) {
        LOG_LINES.fetch_add(1, Ordering::Relaxed);
    }
}

// ---- THE ACCOUNTING ----

/// CPU milliseconds per MiB of tape — the table's unit.
fn ms_per_mib(cpu_s: f64, bytes: usize) -> f64 {
    cpu_s * 1000.0 * MIB as f64 / bytes as f64
}

/// One engine on one tape: every pass's CPU ms per MiB, and the
/// history the engine kept when the tape ran out.
struct Sample {
    passes: [f64; PASSES],
    scrollback_rows: usize,
}

impl Sample {
    /// The best pass — the engine's floor.
    fn best(&self) -> f64 {
        self.passes.iter().copied().fold(f64::INFINITY, f64::min)
    }
}

/// The warm pass (a quarter of the tape — the engine's steady state),
/// then [`PASSES`] whole-tape passes, each its own `RUSAGE_SELF`
/// delta.
fn measure<E: Engine>(tape: &[u8]) -> Sample {
    let mut engine = E::born();
    feed(&mut engine, &tape[..tape.len() / 4]);

    let mut passes = [0.0; PASSES];
    for pass in &mut passes {
        let before = cpu_seconds(libc::RUSAGE_SELF);
        feed(&mut engine, tape);
        let cpu_s = cpu_seconds(libc::RUSAGE_SELF) - before;
        *pass = ms_per_mib(cpu_s, tape.len());
    }
    Sample {
        passes,
        scrollback_rows: engine.scrollback_rows(),
    }
}

// ---- THE TABLE ----

/// One tape's row: its shape, and both engines' samples.
struct Row {
    tape: Tape,
    unit_bytes: usize,
    records_per_mib: usize,
    vt100: Sample,
    ghostty: Sample,
}

/// The table: per tape, per engine, the passes and the best; the
/// history kept; the engine's log tally; then the stop point's
/// arithmetic.
fn print_table(rows: &[Row], tallied: bool) {
    println!(
        "\nThe engine table — CPU ms per MiB; {} MiB a tape in {} KiB chunks; \
         {PASSES} whole-tape passes after a warm quarter; the best kept",
        TAPE / MIB,
        CHUNK / 1024
    );
    println!(
        "{:<10} {:>6} {:>12}   {:<13} {:<24} {:>7} {:>8}",
        "tape", "unit B", "rec/MiB", "engine", "passes", "best", "history"
    );
    for row in rows {
        for (engine, sample) in [("vt100", &row.vt100), ("libghostty-vt", &row.ghostty)] {
            let passes = sample
                .passes
                .iter()
                .map(|ms| format!("{ms:.2}"))
                .collect::<Vec<_>>()
                .join("  ");
            println!(
                "{:<10} {:>6} {:>12}   {:<13} {:<24} {:>7.2} {:>8}",
                row.tape.label(),
                row.unit_bytes,
                row.records_per_mib,
                engine,
                passes,
                sample.best(),
                sample.scrollback_rows
            );
        }
        let ratio = row.ghostty.best() / row.vt100.best();
        println!(
            "{:<10} libghostty-vt / vt100 on the best pass: {ratio:.2}",
            ""
        );
    }
    if tallied {
        println!(
            "the engine's log lines across the table: {}",
            LOG_LINES.load(Ordering::Relaxed)
        );
    } else {
        println!("the engine's log lines across the table: not counted (no seat in this process)");
    }

    let yes = &rows[0];
    let ratio = yes.ghostty.best() / yes.vt100.best();
    let verdict = if ratio <= 0.5 {
        "at most half — MET"
    } else {
        "more than half — NOT MET"
    };
    println!(
        "THE STOP POINT — libghostty-vt at most half of vt100 on `{}` on the best pass: \
         {ratio:.2} ({verdict}); the ruling is the user's",
        yes.tape.label()
    );
}

/// THE MEASURING TEST: one row a tape, both engines, the table.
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
        rows.push(Row {
            tape,
            unit_bytes: tape.unit_bytes(),
            records_per_mib: records_per_mib(records, bytes.len()),
            vt100: measure::<Parser>(&bytes),
            ghostty: measure::<Terminal<'static>>(&bytes),
        });
    }
    print_table(&rows, tallied);
}

// ---- THE TAPES' OWN PINS (un-ignored — the battery carries them;
// the ignored test skips there, and the skip is the assertion) ----

/// `yes`: three bytes a line — `y`, CR, LF, the PTY's ONLCR form — a
/// whole number of lines to the tape's end.
#[test]
fn the_yes_tape_is_a_line_a_record() {
    let mut record = Vec::new();
    Tape::Yes.push_record(0, &mut record);
    assert_eq!(record, b"y\r\n");

    let (tape, lines) = Tape::Yes.build();
    assert_eq!(lines, 1_398_102, "whole lines, the last crossing the mark");
    assert_eq!(lines * 3, tape.len(), "every line is on the tape");
    assert_eq!(records_per_mib(lines, tape.len()), 349_525);
}

/// The build log: record 0 is a 111-column compile line — past the 80
/// it wraps at — closed by the green finished line; record 1 is the
/// compile line alone.
#[test]
fn the_build_log_tape_wraps_at_the_screen_width() {
    let mut record = Vec::new();
    Tape::BuildLog.push_record(0, &mut record);
    let record = String::from_utf8(record).expect("a record is UTF-8");
    // `lines` splits on LF and hands each line back without its CR.
    let mut lines = record.lines();
    let compile = lines.next().expect("the compile line");
    let finished = lines.next().expect("the finished line");

    assert_eq!(compile.len(), 111);
    assert!(
        compile.len() > COLS.get() as usize,
        "a compile line wraps: {} columns over {}",
        compile.len(),
        COLS.get()
    );
    assert!(
        finished.starts_with("\x1b[32m    Finished"),
        "the finished line is green"
    );
    assert!(lines.next().is_none(), "record 0 is two lines");

    let mut record = Vec::new();
    Tape::BuildLog.push_record(1, &mut record);
    assert_eq!(
        record.iter().filter(|byte| **byte == b'\n').count(),
        1,
        "a plain record is one line"
    );

    let (tape, records) = Tape::BuildLog.build();
    assert_eq!(records_per_mib(records, tape.len()), 7_616);
}

/// The repaint: a frame is cursor home, every row in its own
/// truecolor foreground with every column written, exactly one newline
/// a row (the last one scrolls), and the reverse-video status row
/// closing it with no newline.
#[test]
fn the_repaint_tape_is_a_full_screen_frame() {
    let mut frame = Vec::new();
    Tape::Repaint.push_record(0, &mut frame);

    assert!(frame.starts_with(b"\x1b[H"), "the frame begins at home");
    assert!(frame.ends_with(b"\x1b[0m"), "the status row resets");
    assert!(!frame.ends_with(b"\n"), "the status row does not scroll");
    assert_eq!(
        frame.iter().filter(|byte| **byte == b'\n').count(),
        ROWS.get() as usize,
        "a newline a row, a scroll a frame"
    );
    assert_eq!(
        frame.iter().filter(|byte| **byte == b'\x1b').count(),
        ROWS.get() as usize * 2 + 3,
        "a truecolor SGR and a reset a row, the home, the status row's pair"
    );
    assert_eq!(frame.len(), 2_536);

    let (tape, frames) = Tape::Repaint.build();
    assert_eq!(records_per_mib(frames, tape.len()), 413);
}

/// The spinner: a frame is erase-line, carriage return, a cyan glyph
/// out of the four, a counter — and never a newline, so never a scroll.
#[test]
fn the_spinner_tape_never_scrolls() {
    let mut frames = Vec::new();
    for n in 0..4 {
        Tape::Spinner.push_record(n, &mut frames);
    }
    assert!(!frames.contains(&b'\n'), "no newline in any frame");
    assert!(
        frames.starts_with(b"\x1b[2K\r\x1b[36m"),
        "erased, homed on the line, cyan"
    );

    // The four glyphs, cited by code point.
    let glyphs = ['\u{280B}', '\u{2819}', '\u{2839}', '\u{2638}'];
    for (n, glyph) in glyphs.iter().enumerate() {
        let mut frame = Vec::new();
        Tape::Spinner.push_record(n, &mut frame);
        let text = String::from_utf8(frame).expect("a frame is UTF-8");
        assert!(text.contains(*glyph), "frame {n} carries its glyph");
    }

    let (tape, frames) = Tape::Spinner.build();
    assert_eq!(records_per_mib(frames, tape.len()), 27_594);
}

/// THE HISTORY COLUMN's LAW: the flood leaves both engines with
/// history — vt100 exactly the configured lines, libghostty-vt what
/// its page-wise line limit left: never more than configured, and
/// never nothing (the module doc; the exact count is the table's to
/// print) — and the spinner's frames, which never scroll, leave
/// neither a row. The flood is only a few screens past the limit: in
/// the battery's dev profile the engine is a Debug build, and a whole
/// MiB of lines there costs the suite a minute.
#[test]
fn both_engines_keep_history_on_the_flood_and_none_on_the_spinner() {
    fn history<E: Engine>(tape: &[u8]) -> usize {
        let mut engine = E::born();
        feed(&mut engine, tape);
        engine.scrollback_rows()
    }

    let mut flood = Vec::new();
    for n in 0..4 * SCROLLBACK {
        Tape::Yes.push_record(n, &mut flood);
    }
    let mut spinner = Vec::new();
    for n in 0..2_000 {
        Tape::Spinner.push_record(n, &mut spinner);
    }

    assert_eq!(
        history::<Parser>(&flood),
        SCROLLBACK,
        "vt100 keeps exactly the configured lines"
    );
    let kept = history::<Terminal<'static>>(&flood);
    assert!(
        kept > 0 && kept <= SCROLLBACK,
        "libghostty-vt's line limit is a ceiling on the flood: {kept} rows"
    );
    assert_eq!(
        history::<Parser>(&spinner),
        0,
        "the spinner never scrolls a row into vt100's history"
    );
    assert_eq!(
        history::<Terminal<'static>>(&spinner),
        0,
        "nor into libghostty-vt's"
    );
}

/// THE TABLE'S ARITHMETIC: CPU ms per MiB divides by the tape's MiB —
/// one second over 4 MiB is 250 — and records a MiB count whole
/// records over the bytes they took.
#[test]
fn the_table_reports_cpu_ms_and_records_per_mib() {
    assert_eq!(ms_per_mib(1.0, 4 * MIB), 250.0);
    assert_eq!(ms_per_mib(0.0, TAPE), 0.0);
    assert_eq!(ms_per_mib(0.25, 4 * MIB), 62.5);

    assert_eq!(records_per_mib(1_398_102, 1_398_102 * 3), 349_525);
    assert_eq!(records_per_mib(1_000, MIB), 1_000);
}
