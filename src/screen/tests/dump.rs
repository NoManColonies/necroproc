//! THE DUMP'S BYTE LAW, pinned to the byte — and against its old
//! author: vt100's basic capture wrote these bytes before the swap,
//! and stays the tests' decoder until 130, so the same feed through
//! both must agree exactly.

use vt100::Parser;
use vt100::capture::BasicFormattedCaptureRange;
use vt100::capture::BasicFormattedCaptureState;

use super::CAPACITY;
use super::Reader;
use super::engine;

/// The law's OLD author, verbatim for the test: vt100's basic capture
/// of the same feed at the same geometry, its bare LFs rewritten to
/// CRLF and the relative restore appended — `capture_dump` as the
/// daemon wrote it before the swap.
fn oracle(feed: &[u8], rows: u16, cols: u16, history: bool) -> String {
    let mut parser = Parser::new(
        rows.try_into().expect("rows"),
        cols.try_into().expect("cols"),
        1_000,
    );
    parser.process(feed);
    let mut out = String::new();
    let mut state = BasicFormattedCaptureState::new();
    let written = if history {
        parser
            .screen()
            .write_contents_formatted_basic(&mut out, BasicFormattedCaptureRange::Full(&mut state))
    } else {
        parser
            .screen()
            .write_contents_formatted_basic(&mut out, BasicFormattedCaptureRange::Visible)
    };
    written.expect("a String writer never fails");
    let mut dump = out.replace('\n', "\r\n");
    let (row, col) = parser.screen().cursor_position();
    let bottom = rows - 1;
    if row < bottom {
        dump.push_str(&format!("\x1b[{}A", bottom - row));
    }
    dump.push_str(&format!("\x1b[{}G", col + 1));
    dump
}

/// A scrolled, styled, wrapped screen — 4 rows of 10 columns:
/// - `red` in the foreground, then the plain word after the reset;
/// - bold green (one SGR for both: the colours before the flags);
/// - a line that soft-wraps over three rows and SCROLLS the two above
///   it into history — the wrapped rows join with no separator;
/// - a reverse-video glyph that ends the stream in its own style.
#[test]
fn the_dump_keeps_the_byte_law() {
    let feed = b"\x1b[31mred\x1b[0m plain\r\n\x1b[1;32mbold green\x1b[0m\r\nwrapped text that exceeds\r\nlast\x1b[7m!\x1b[0m";
    let mut terminal = engine(10, 4, CAPACITY);
    terminal.vt_write(feed);
    let mut reader = Reader::new();

    // THE BYTES, PINNED: SGR at transitions and never a leading or
    // trailing reset — the reset to default is the bare `\x1b[m`,
    // written where a default cell first follows styled ones (the
    // start of the wrapped line, not the end of the bold one); a
    // moved part is one SGR, the colours before the flags, as the old
    // capture wrote them (`32;1`, never `1;32`); no separator on a
    // wrapped row; CRLF between the rest; the stream ends in its last
    // cell's style; and the relative restore from the viewport's
    // bottom row is one CHA (the cursor's column, 1-based).
    let whole = reader.dump(&mut terminal, true);
    assert_eq!(
        whole,
        "\x1b[31mred\x1b[m plain\r\n\x1b[32;1mbold green\r\n\x1b[mwrapped text that exceeds\r\nlast\x1b[7m!\x1b[6G",
        "the whole screen"
    );
    assert_eq!(
        reader.dump(&mut terminal, false),
        "wrapped text that exceeds\r\nlast\x1b[7m!\x1b[6G",
        "the viewport alone"
    );
    assert_eq!(
        oracle(feed, 4, 10, true),
        whole,
        "and the old author's bytes"
    );
    assert_eq!(
        super::super::dump::cursor(&terminal),
        (3, 5),
        "the cursor is the bottom row's, past `last!`"
    );
}

/// THE SAME BYTES AS THE OLD AUTHOR: for every shape the dump can
/// meet — styled runs, truecolor, palette colors, a colored blank
/// that keeps its style, a wrapped row, a scrolled history, a blank
/// screen, a cursor mid-row and at the viewport's top — the engine's
/// dump and vt100's capture agree to the byte, with and without the
/// history.
#[test]
fn the_dump_is_what_the_old_author_wrote() {
    let feeds: [&[u8]; 7] = [
        b"",
        b"hello\r\nworld",
        b"\x1b[31mred\x1b[0m plain\r\n\x1b[1;32mbold green\x1b[0m\r\nwrapped text that exceeds\r\nlast\x1b[7m!\x1b[0m",
        b"\x1b[38;2;12;34;56mtruecolor\x1b[0m \x1b[38;5;200mindexed\x1b[0m \x1b[90mbright\x1b[0m\r\nover",
        b"\x1b[44m   \x1b[0m|\x1b[41m \x1b[0m\r\nnext line here\r\nthird\r\nfourth\r\nfifth\r\nsixth\r\nseventh\r\n\r\n\r\n",
        b"one\r\ntwo\r\nthree\r\nfour\r\n\x1b[2;4H",
        b"a very long line that wraps and wraps and wraps again and again until it scrolls\r\n",
    ];
    for feed in feeds {
        for (rows, cols) in [(4u16, 10u16), (24, 80), (3, 7)] {
            let mut terminal = engine(cols, rows, CAPACITY);
            terminal.vt_write(feed);
            let mut reader = Reader::new();
            for history in [true, false] {
                assert_eq!(
                    reader.dump(&mut terminal, history),
                    oracle(feed, rows, cols, history),
                    "rows {rows} × cols {cols}, history {history}: {:?}",
                    String::from_utf8_lossy(feed)
                );
            }
            // The plain text agrees with vt100's too.
            let mut parser = Parser::new(
                rows.try_into().expect("rows"),
                cols.try_into().expect("cols"),
                1_000,
            );
            parser.process(feed);
            assert_eq!(
                reader.text(&mut terminal),
                parser.screen().contents(),
                "the text, rows {rows} × cols {cols}: {:?}",
                String::from_utf8_lossy(feed)
            );
        }
    }
}

/// The default/current-screen law: the viewport dump is the current
/// screen ALONE — the rows that scrolled into history are not in it —
/// and the history dump prepends them, in order.
#[test]
fn the_viewport_dump_is_the_current_screen_alone() {
    let mut terminal = engine(20, 6, CAPACITY);
    let mut reader = Reader::new();
    for line in 0..30 {
        terminal.vt_write(format!("line {line:02}\r\n").as_bytes());
    }
    let viewport = reader.dump(&mut terminal, false);
    assert!(viewport.contains("line 29"), "{viewport:?}");
    assert!(
        !viewport.contains("line 00") && !viewport.contains("line 10"),
        "the viewport alone: {viewport:?}"
    );
    assert_eq!(
        viewport.split("\r\n").count(),
        6,
        "six rows, the last unterminated: {viewport:?}"
    );

    let full = reader.dump(&mut terminal, true);
    let first = full.find("line 00").expect("the history's head");
    let last = full.find("line 29").expect("the live tail");
    assert!(first < last, "history before viewport: {full:?}");
    assert!(
        full.starts_with("line 00\r\n"),
        "the stream opens on the oldest row: {full:?}"
    );

    // And the walk left the viewport where the daemon's terminals sit.
    assert!(
        terminal
            .viewport_active()
            .expect("a viewport read on a live terminal cannot fail")
    );
    assert_eq!(
        super::super::dump::cursor(&terminal),
        (5, 0),
        "the cursor is untouched by a dump"
    );
}
