//! The engine bench's tapes (127): four SHAPES, 4 MiB each, built in
//! memory — `yes` — `y\r\n` repeated, the PTY's ONLCR form of the
//! flood the routes' harness measures, a scroll for every three bytes;
//! a build log — 111-column compile lines that wrap at 80, every
//! seventh followed by a green finished line; a full-screen repaint —
//! cursor home, 24 rows in their own truecolor foregrounds, the last
//! row's newline scrolling once and a reverse-video status row landing
//! on the new bottom line; a one-line spinner — erase-line, carriage
//! return, a cyan glyph, a counter, never a scroll; a CJK service log
//! (129) — wide glyphs, a cluster with a combining mark, and a wide
//! glyph seated on the last column, where it cannot fit. The first is
//! the flood 125 measured; the others are what a watched process
//! prints all day. A child of `engine.rs` since the window shape
//! (128): the builders and their pins together, the engines apart.

use std::io::Write as _;

use crate::COLS;
use crate::ROWS;

/// One tape's length. Whole records only, so a tape runs past it by
/// less than one record. Long enough that a pass dwarfs its own
/// measurement; short enough that two engines in two shapes — sixteen
/// warm-ups and forty-eight passes — stay a coffee.
pub(crate) const TAPE: usize = 4 * 1024 * 1024;

pub(crate) const MIB: usize = 1024 * 1024;

/// The tapes. Each is a builder of one RECORD at a time — a line, a
/// log record, a frame — so a tape is a whole number of them and never
/// ends mid-sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tape {
    /// `y\r\n`: a line per write, a scroll per line.
    Yes,
    /// A cargo-shaped log: long wrapped compile lines, a green
    /// finished line every seventh record.
    BuildLog,
    /// A full-screen TUI frame.
    Repaint,
    /// A one-line spinner redraw.
    Spinner,
    /// A CJK service log: wide glyphs, a fullwidth comma, a cluster
    /// with a combining mark, and a wide glyph on the last column.
    Wide,
}

impl Tape {
    /// The table's rows, in order.
    pub(crate) const ALL: [Self; 5] = [
        Self::Yes,
        Self::BuildLog,
        Self::Repaint,
        Self::Spinner,
        Self::Wide,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::BuildLog => "build-log",
            Self::Repaint => "repaint",
            Self::Spinner => "spinner",
            Self::Wide => "wide",
        }
    }

    /// Append record `n` of the tape — the tape's whole shape, one
    /// unit of it.
    pub(crate) fn push_record(self, n: usize, out: &mut Vec<u8>) {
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
            Self::Wide => {
                // A CJK service log line, 81 columns wide on the
                // 80-column screen: its last glyph is wide and sits on
                // the last column, where it cannot fit — the wrap
                // carries it whole. The ideographs are typed (none is a
                // box glyph); the combining mark and the glyph at the
                // margin are cited by code point, so the pins and the
                // tape name them the same way.
                let _ = write!(
                    out,
                    "\x1b[36mINFO\x1b[0m 服务 api-{n:04} · 请求 GET /v1/items 200 ok · 耗时 {:3} ms · co\u{301}t 总计，完成 a\u{7EC8}\r\n",
                    n % 900
                );
            }
        }
    }

    /// A plain record's bytes — record 1 (the build log's record 0
    /// carries its finished line): the table's unit column.
    pub(crate) fn unit_bytes(self) -> usize {
        let mut record = Vec::new();
        self.push_record(1, &mut record);
        record.len()
    }

    /// The tape: records until the length is reached. Returns the
    /// bytes and how many records they are.
    pub(crate) fn build(self) -> (Vec<u8>, usize) {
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
pub(crate) fn records_per_mib(records: usize, bytes: usize) -> usize {
    records * MIB / bytes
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

/// The wide tape's records a MiB — the table's shape column.
const RECORDS_PER_MIB: usize = 9_555;

/// The CJK tape: a record is one log line 81 columns wide — past the
/// 80 it wraps at — carrying wide glyphs and a cluster with a combining
/// mark, and its last glyph is a wide one seated on the screen's last
/// column, where it cannot fit (the tape's builder cites it by code
/// point). The widths are counted, not trusted.
#[test]
fn the_wide_tape_seats_a_wide_glyph_on_the_last_column() {
    use unicode_width::UnicodeWidthStr as _;

    let mut record = Vec::new();
    Tape::Wide.push_record(0, &mut record);
    let record = String::from_utf8(record).expect("a record is UTF-8");
    let line = record.trim_end_matches("\r\n");
    let text = line.replace("\x1b[36m", "").replace("\x1b[0m", "");
    assert!(text.starts_with("INFO "), "INFO opens the record, in cyan");
    assert!(record.ends_with("\r\n"), "a record is one closed line");
    assert!(text.contains('\u{301}'), "a cluster with a combining mark");
    assert!(text.contains('，'), "a fullwidth comma, two columns");
    assert_eq!(
        text.width(),
        COLS.get() as usize + 1,
        "one column past the screen"
    );
    let (before, last) = text.split_at(text.len() - '\u{7EC8}'.len_utf8());
    assert!(last.starts_with('\u{7EC8}'));
    assert_eq!(
        before.width(),
        COLS.get() as usize - 1,
        "the wide glyph starts on the LAST column, where two do not fit"
    );

    let (tape, records) = Tape::Wide.build();
    assert_eq!(records_per_mib(records, tape.len()), RECORDS_PER_MIB);
}
