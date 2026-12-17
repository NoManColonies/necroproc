//! The decoder's own pins — the ONE way the suites read a captured
//! screen (`tests/common/decode.rs`), held to what the harnesses'
//! parser wrote before it left the tree (130): every expectation below
//! is that parser's own answer to the same bytes, written down while
//! it still ran. The decoder compiles into the daemon, TUI and bench
//! targets by way of the shared harness; here it rides ALONE, by path,
//! so its law is pinned once and counts nowhere else.

#[path = "common/decode.rs"]
mod decode;

use decode::Paint;

/// The probe's glass.
const R: u16 = 5;
const C: u16 = 20;

/// A line that fills the glass exactly.
const FULL: &str = "AAAAAAAAAAAAAAAAAAAA";

/// THE TEXT LAW: a wrapped row joins the next, spaces run up to a cell
/// that carries a cluster, a WRITTEN space is a cell and stays — at a
/// row's end too — a blank row between rows is its own line, and the
/// trailing blank rows fall away.
#[test]
fn the_text_joins_a_wrap_and_keeps_a_written_space() {
    assert_eq!(decode::text(b"", R, C), "", "an empty capture");
    assert_eq!(decode::text(b"hello\r\nworld", R, C), "hello\nworld");
    assert_eq!(
        decode::text(format!("{FULL}{}\r\nB", "A".repeat(5)).as_bytes(), R, C),
        "AAAAAAAAAAAAAAAAAAAAAAAAA\nB",
        "a full line and five: one line, joined"
    );
    assert_eq!(
        decode::text(format!("{}\r\nB", "A".repeat(19)).as_bytes(), R, C),
        "AAAAAAAAAAAAAAAAAAA\nB",
        "a line one short of the glass"
    );
    assert_eq!(
        decode::text(format!("{FULL}\r\n\r\nB").as_bytes(), R, C),
        "AAAAAAAAAAAAAAAAAAAA\n\nB",
        "a full line, an empty line, B"
    );
    assert_eq!(
        decode::text(b"ab   \r\ncd  ", R, C),
        "ab   \ncd  ",
        "written spaces stay, trailing ones too"
    );
    assert_eq!(
        decode::text(b"one\r\n\r\n\x1b[2Kthree\r\n\r\n\r\nfour", R, C),
        "\nthree\n\n\nfour",
        "blank rows between, a leading one too"
    );
}

/// THE SCREEN IS THE LAST ONE: a capture longer than the glass, with no
/// scrollback behind it, shows the rows it ended on.
#[test]
fn a_capture_longer_than_the_glass_shows_its_last_screen() {
    let bytes = format!("{FULL}\r\n{FULL}\r\n{FULL}\r\n{FULL}\r\n{FULL}\r\n{FULL}\r\nB");
    assert_eq!(
        decode::text(bytes.as_bytes(), R, C),
        "AAAAAAAAAAAAAAAAAAAA\nAAAAAAAAAAAAAAAAAAAA\nAAAAAAAAAAAAAAAAAAAA\nAAAAAAAAAAAAAAAAAAAA\nB"
    );
    assert_eq!(decode::cursor(bytes.as_bytes(), R, C), (4, 1));
}

/// THE CURSOR: zero-based, the viewport's own axis — and in pending wrap
/// one past the last column, where the harness's parser left it.
#[test]
fn the_cursor_sits_one_past_the_last_column_in_pending_wrap() {
    assert_eq!(decode::cursor(b"", R, C), (0, 0));
    assert_eq!(
        decode::cursor(FULL.as_bytes(), R, C),
        (0, 20),
        "pending wrap"
    );
    assert_eq!(
        decode::cursor(format!("{FULL}\r\nB").as_bytes(), R, C),
        (1, 1),
        "the wrap never came: the newline did"
    );
    assert_eq!(
        decode::cursor(format!("{FULL}\x1b[2;3H").as_bytes(), R, C),
        (1, 2)
    );
    assert_eq!(
        decode::cursor(b"\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\tX", R, C),
        (0, 20),
        "a cluster printed in the last column"
    );
}

/// THE CURSOR'S HIDING is the engine's DEC 25 read, and it survives the
/// alternate screen's exit unless the capture shows it again.
#[test]
fn the_hidden_cursor_is_the_engines_own_read() {
    assert!(!decode::cursor_hidden(b"", R, C));
    assert!(decode::cursor_hidden(b"\x1b[?25l", R, C));
    assert!(!decode::cursor_hidden(b"\x1b[?25l\x1b[?25h", R, C));
    assert!(decode::cursor_hidden(
        b"\x1b[?1049h\x1b[2J\x1b[Halt\x1b[?25l\x1b[?1049l",
        R,
        C
    ));
    assert!(!decode::cursor_hidden(
        b"\x1b[?25l\x1b[?1049h\x1b[?25lhidden\x1b[?1049l\x1b[?25h",
        R,
        C
    ));
}

/// THE CURRENT SCREEN is whichever the capture left active: the TUI's
/// alternate screen while it stands, the main screen once it leaves.
#[test]
fn the_current_screen_is_whichever_the_capture_left_active() {
    let inside = b"main\r\n\x1b[?1049h\x1b[2J\x1b[Halt screen\r\n";
    assert_eq!(decode::text(inside, R, C), "alt screen");
    assert_eq!(decode::cursor(inside, R, C), (1, 0));
    let left = b"main\r\n\x1b[?1049h\x1b[2J\x1b[Halt screen\r\n\x1b[?1049l";
    assert_eq!(decode::text(left, R, C), "main");
    assert_eq!(decode::cursor(left, R, C), (1, 0));
}

/// THE COLOURS answer the `Paint` — a palette index, a direct RGB, the
/// terminal's default — and inverse video is an attribute, never a
/// swap of the two.
#[test]
fn the_colours_answer_the_paint() {
    let bytes = b"\x1b[31mred\x1b[0m \x1b[38;5;200mix\x1b[0m \x1b[38;2;12;34;56mtc\x1b[0m \x1b[44mbg\x1b[0m \x1b[7minv\x1b[27m";
    assert_eq!(decode::fg(bytes, R, C, 0, 0), Paint::Idx(1));
    assert_eq!(decode::bg(bytes, R, C, 0, 0), Paint::Default);
    assert_eq!(decode::fg(bytes, R, C, 0, 4), Paint::Idx(200));
    assert_eq!(decode::fg(bytes, R, C, 0, 7), Paint::Rgb(12, 34, 56));
    assert_eq!(decode::fg(bytes, R, C, 0, 10), Paint::Default);
    assert_eq!(decode::bg(bytes, R, C, 0, 10), Paint::Idx(4));
    assert_eq!(decode::fg(bytes, R, C, 0, 13), Paint::Default);
    assert_eq!(decode::bg(bytes, R, C, 0, 13), Paint::Default);
    assert_eq!(decode::cursor(bytes, R, C), (0, 16));
}

/// A WIDE HEAD takes two columns and its spacer carries no text: the
/// head sits at its column, the next cluster two along.
#[test]
fn a_wide_head_takes_two_columns_and_its_spacer_is_blank() {
    let bytes = "\u{4e00}\u{4e8c}\u{4e09}\u{56db}\u{4e94}\u{516d}\u{4e03}\u{516b}\u{4e5d}\u{5341}Z"
        .as_bytes();
    assert_eq!(
        decode::text(bytes, R, C),
        "\u{4e00}\u{4e8c}\u{4e09}\u{56db}\u{4e94}\u{516d}\u{4e03}\u{516b}\u{4e5d}\u{5341}Z"
    );
    assert_eq!(decode::cursor(bytes, R, C), (1, 1));
    let screen = decode::screen(bytes, R, C);
    let text = |row: u16, col: u16| screen.cell(row, col).map(|cell| cell.text().to_owned());
    assert_eq!(text(0, 0), Some("\u{4e00}".to_owned()), "the head");
    assert_eq!(text(0, 1), Some(String::new()), "its spacer");
    assert_eq!(
        text(0, 2),
        Some("\u{4e8c}".to_owned()),
        "the next head, two along"
    );
    assert_eq!(
        text(1, 0),
        Some("Z".to_owned()),
        "the glyph that could not fit wraps whole"
    );
}

/// THE ONE READING THAT MOVED, written down with its diff: a BARE LF —
/// no CR — while a wrap is pending. The harness's parser moved down a
/// row and then wrapped (its text read `…\n\nB`, its cursor `(2, 1)`);
/// the engine keeps the column, as xterm does, and the next cluster
/// lands in that row's last column. No capture in either suite met it
/// — a pty turns an LF into CRLF, and the dump's own separators are
/// CRLF by law (`src/screen/dump.rs`).
#[test]
fn a_bare_lf_in_pending_wrap_keeps_the_column() {
    let bytes = format!("{FULL}\nB");
    assert_eq!(
        decode::text(bytes.as_bytes(), R, C),
        "AAAAAAAAAAAAAAAAAAAA\n                   B"
    );
    assert_eq!(decode::cursor(bytes.as_bytes(), R, C), (1, 20));
}
