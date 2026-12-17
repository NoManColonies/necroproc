//! THE DUMP'S BYTE LAW, pinned to the byte — and against its old
//! author's TESTAMENT: before vt100 left the tree (130) its basic
//! capture of every feed these pins replay was written down under
//! `fixtures/`, a file a feed — the bytes that went in, then what the
//! old author wrote back at three shapes — and the engine is held to
//! the writing, byte for byte.

use super::CAPACITY;
use super::Reader;
use super::engine;

/// The seven feeds and their files: a file a feed.
const TESTAMENTS: [(&str, &[u8], &[u8]); 7] = [
    ("empty", b"", include_bytes!("fixtures/empty.feed")),
    (
        "two-lines",
        b"hello\r\nworld",
        include_bytes!("fixtures/two-lines.feed"),
    ),
    (
        "styled-wrapped",
        b"\x1b[31mred\x1b[0m plain\r\n\x1b[1;32mbold green\x1b[0m\r\nwrapped text that exceeds\r\nlast\x1b[7m!\x1b[0m",
        include_bytes!("fixtures/styled-wrapped.feed"),
    ),
    (
        "truecolor",
        b"\x1b[38;2;12;34;56mtruecolor\x1b[0m \x1b[38;5;200mindexed\x1b[0m \x1b[90mbright\x1b[0m\r\nover",
        include_bytes!("fixtures/truecolor.feed"),
    ),
    (
        "colored-blank",
        b"\x1b[44m   \x1b[0m|\x1b[41m \x1b[0m\r\nnext line here\r\nthird\r\nfourth\r\nfifth\r\nsixth\r\nseventh\r\n\r\n\r\n",
        include_bytes!("fixtures/colored-blank.feed"),
    ),
    (
        "cursor-mid-row",
        b"one\r\ntwo\r\nthree\r\nfour\r\n\x1b[2;4H",
        include_bytes!("fixtures/cursor-mid-row.feed"),
    ),
    (
        "long-wrap",
        b"a very long line that wraps and wraps and wraps again and again until it scrolls\r\n",
        include_bytes!("fixtures/long-wrap.feed"),
    ),
];

/// The shapes a testament is written at.
const SHAPES: [(u16, u16); 3] = [(4, 10), (24, 80), (3, 7)];

/// One written feed, as its file holds it: the feed's own bytes and a
/// section a reading. A section is a header line — `[title]` alone on
/// its line — then its bytes up to the newline before the next header,
/// or the end of the file; a section may be empty.
struct Testament {
    sections: Vec<(String, Vec<u8>)>,
}

impl Testament {
    /// The file `written`, read back — its `[feed]` section must be the
    /// very bytes the test replays.
    fn read(name: &str, feed: &[u8], written: &[u8]) -> Self {
        let text = std::str::from_utf8(written).expect("a testament is UTF-8: escapes and text");
        // Every header: `[title]` alone on its line, its title bare of
        // brackets.
        let mut headers: Vec<(usize, String)> = Vec::new();
        let mut at = 0usize;
        for line in text.split_inclusive('\n') {
            let body = line.strip_suffix('\n').unwrap_or(line);
            let bracketed = body.len() > 2 && body.starts_with('[') && body.ends_with(']');
            let title = bracketed.then(|| &body[1..body.len() - 1]);
            if let Some(title) =
                title.filter(|title| !title.bytes().any(|byte| byte == b'[' || byte == b']'))
            {
                headers.push((at, title.to_owned()));
            }
            at += line.len();
        }
        let sections = headers
            .iter()
            .enumerate()
            .map(|(index, (start, title))| {
                // Past `[`, the title, `]` and the header's newline.
                let content = start + title.len() + 3;
                // The newline before the next header is the separator.
                let end = headers
                    .get(index + 1)
                    .map_or(text.len(), |(next, _)| next - 1);
                (title.clone(), text.as_bytes()[content..end].to_vec())
            })
            .collect();
        let testament = Self { sections };
        assert_eq!(
            testament.sections.len(),
            2 + 3 * SHAPES.len(),
            "{name}.feed: the written sections, a reading a shape"
        );
        assert_eq!(
            testament.section("feed"),
            feed,
            "{name}.feed carries the very feed the test replays"
        );
        testament
    }

    /// A section's bytes — the testament is a bug without it.
    fn section(&self, title: &str) -> &[u8] {
        self.sections
            .iter()
            .find(|(found, _)| found == title)
            .unwrap_or_else(|| {
                panic!(
                    "the testament lacks a section {title:?}: {:?}",
                    self.sections
                        .iter()
                        .map(|(found, _)| found)
                        .collect::<Vec<_>>()
                )
            })
            .1
            .as_slice()
    }

    /// The section a shape's reading is written under.
    fn title(rows: u16, cols: u16, reading: &str) -> String {
        format!("rows {rows} x cols {cols}, {reading}")
    }
}

/// A scrolled, styled, wrapped screen — 4 rows of 10 columns:
/// - `red` in the foreground, then the plain word after the reset;
/// - bold green (one SGR for both: the colours before the flags);
/// - a line that soft-wraps over three rows and SCROLLS the two above
///   it into history — the wrapped rows join with no separator;
/// - a reverse-video glyph that ends the stream in its own style.
#[test]
fn the_dump_keeps_the_byte_law() {
    let (_, feed, written) = &TESTAMENTS[2];
    let testament = Testament::read("styled-wrapped", feed, written);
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

    // AND THE WRITTEN BYTES: the old author's testament, byte for byte.
    assert_eq!(
        whole.as_bytes(),
        testament.section(&Testament::title(4, 10, "history")),
        "the whole screen, as the old author wrote it"
    );
    assert_eq!(
        reader.dump(&mut terminal, false).as_bytes(),
        testament.section(&Testament::title(4, 10, "viewport")),
        "the viewport alone, as the old author wrote it"
    );
    assert_eq!(
        reader.text(&mut terminal).as_bytes(),
        testament.section(&Testament::title(4, 10, "text")),
        "the text, as the old author wrote it"
    );
    assert_eq!(
        super::super::dump::cursor(&terminal),
        (3, 5),
        "the cursor is the bottom row's, past `last!`"
    );
}

/// THE WRITTEN BYTES: for every shape the dump can meet — styled runs,
/// truecolor, palette colors, a colored blank that keeps its style, a
/// wrapped row, a scrolled history, a blank screen, a cursor mid-row
/// and at the viewport's top — the engine's dump is what the old
/// author wrote, with and without the history, and its text is the
/// old author's text: every feed, every shape, byte for byte.
#[test]
fn the_dump_keeps_the_written_bytes() {
    for (name, feed, written) in &TESTAMENTS {
        let testament = Testament::read(name, feed, written);
        for (rows, cols) in SHAPES {
            let mut terminal = engine(cols, rows, CAPACITY);
            terminal.vt_write(feed);
            let mut reader = Reader::new();
            for (history, reading) in [(true, "history"), (false, "viewport")] {
                assert_eq!(
                    reader.dump(&mut terminal, history).as_bytes(),
                    testament.section(&Testament::title(rows, cols, reading)),
                    "{name}.feed, rows {rows} × cols {cols}, {reading}: the written bytes"
                );
            }
            assert_eq!(
                reader.text(&mut terminal).as_bytes(),
                testament.section(&Testament::title(rows, cols, "text")),
                "{name}.feed, rows {rows} × cols {cols}: the written text"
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
