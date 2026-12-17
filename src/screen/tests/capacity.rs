//! THE SCROLLBACK CAPACITY (127.2), read off the engine itself: the
//! budget is BYTES and never a line count — the engine prunes history
//! a whole page at a time and re-wraps it at every resize — and the
//! client's line-counting conversion must never undercut what the
//! engine keeps. The engines here live on the test's own thread,
//! seated exactly as the owner seats them.

use libghostty_vt::Terminal;
use tokio::sync::broadcast;

use crate::entity::OutputChunk;

use super::CAPACITY;
use super::Reader;
use super::engine;

/// The seven widths the pins read — a sliver to a wall.
const WIDTHS: [u16; 7] = [10, 20, 40, 80, 120, 200, 400];

/// The pump's chunk — the feed is the daemon's own.
const CHUNK: usize = 16 * 1024;

/// The four tape shapes (`tests/bench/engine.rs`), one RECORD at a
/// time: a line a write (a scroll each), a long compile line that
/// wraps (a green finished line every seventh), a full-screen frame (a
/// scroll each), and a one-line redraw that never scrolls.
#[derive(Clone, Copy)]
enum Tape {
    Yes,
    BuildLog,
    Repaint,
    Spinner,
}

impl Tape {
    fn label(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::BuildLog => "build-log",
            Self::Repaint => "repaint",
            Self::Spinner => "spinner",
        }
    }

    fn push_record(self, n: usize, out: &mut Vec<u8>) {
        let row = 24u16;
        match self {
            Self::Yes => out.extend_from_slice(b"y\r\n"),
            Self::BuildLog => {
                let record = format!(
                    "   Compiling crate-{n} v0.{n}.3 (/Users/someone/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/crate-{n}-0.{n}.3)\r\n"
                );
                out.extend_from_slice(record.as_bytes());
                if n.is_multiple_of(7) {
                    let finished = format!(
                        "\x1b[32m    Finished `dev` profile [unoptimized] target(s) in {}.{:02}s\x1b[0m\r\n",
                        n % 90 + 1,
                        n % 100
                    );
                    out.extend_from_slice(finished.as_bytes());
                }
            }
            Self::Repaint => {
                out.extend_from_slice(b"\x1b[H");
                for line in 0..row as usize {
                    let color = format!("\x1b[38;2;{};80;{}m", 100 + line * 5, 200 - line * 6);
                    out.extend_from_slice(color.as_bytes());
                    let letter = b'a' + (line % 26) as u8;
                    out.extend(std::iter::repeat_n(letter, 79));
                    out.extend_from_slice(b"\x1b[0m\r\n");
                }
                out.extend_from_slice(b"\x1b[7m status  /tmp/some/file.rs  +12 -3  \x1b[0m");
            }
            Self::Spinner => {
                let frame = format!(
                    "\x1b[2K\r\x1b[36m{}\x1b[0m working {n:6} items",
                    (b'a' + (n % 4) as u8) as char
                );
                out.extend_from_slice(frame.as_bytes());
            }
        }
    }
}

fn resident(terminal: &Terminal<'_>) -> u64 {
    terminal
        .memory_usage()
        .expect("a memory read on a live terminal cannot fail")
        .primary
        .resident_bytes
}

fn history_rows(terminal: &Terminal<'_>) -> usize {
    terminal
        .scrollback_rows()
        .expect("a row count on a live terminal cannot fail")
}

/// THE BUDGET IS BYTES: on every width, every tape fed two budgets'
/// past the cap leaves the primary screen's resident bytes at or under
/// it — the engine prunes page-wise, and the pages never run past the
/// ask. The table of what each tape kept is printed for the seal.
#[test]
fn the_screen_keeps_the_capacity_on_every_width() {
    let cap = CAPACITY;
    for cols in WIDTHS {
        for tape in [Tape::Yes, Tape::BuildLog, Tape::Repaint, Tape::Spinner] {
            let mut terminal = engine(cols, 24, cap);
            let mut out = Vec::new();
            let past = 2 * usize::try_from(cap).expect("the budget fits usize");
            for n in 0.. {
                tape.push_record(n, &mut out);
                if out.len() >= past {
                    break;
                }
            }
            for chunk in out.chunks(CHUNK) {
                terminal.vt_write(chunk);
            }
            let kept = history_rows(&terminal);
            let bytes = resident(&terminal);
            println!(
                "capacity table: {:<9} at {cols:>3} columns: {kept:>5} rows kept, {bytes:>7} resident bytes (cap {cap})",
                tape.label()
            );
            assert!(
                bytes <= cap,
                "{} at {cols} columns sits over its budget: {bytes} > {cap}",
                tape.label()
            );
        }
    }
}

/// THE CAP IS RE-ASKED AT EVERY RESIZE: the engine does not enforce
/// its budget on the re-wrap itself — a widened screen re-wraps its
/// history into pages several times the size and sits over the cap
/// until something prunes. The owner's resize message ends with the
/// same ask, read back from the engine: an idle screen is under its
/// budget the moment the resize answers. Zero reaches the engine as
/// zero, at a resize too.
#[test]
fn the_cap_is_re_asked_at_a_resize() {
    let cap = CAPACITY;
    let (fanout, _subscriber) = broadcast::channel::<OutputChunk>(16);

    // THE ENGINE'S OWN GAP, shown for the record (never pinned — it is
    // the engine's law, not ours): a bare widen leaves the old pages.
    let mut bare = engine(80, 24, cap);
    for _ in 0..6_000 {
        bare.vt_write(b"line past the budget\r\n");
    }
    let filled = resident(&bare);
    bare.resize(400, 24, 0, 0)
        .expect("a resize on a live terminal cannot fail");
    println!(
        "the engine's gap: {filled} bytes filled at 80 columns, {} after a bare widen to 400 (cap {cap})",
        resident(&bare)
    );
    drop(bare);

    // THE OWNER'S DOOR: filled at 80, widened to 400 with no output
    // after — under the budget at once.
    let mut terminal = engine(80, 24, cap);
    let mut reader = Reader::new();
    for _ in 0..6_000 {
        terminal.vt_write(b"line past the budget\r\n");
    }
    assert!(resident(&terminal) <= cap, "filled and pruned at 80");
    assert!(
        super::super::resize_and_banner(
            &mut terminal,
            &mut reader,
            24,
            400,
            "a resize banner\r\n",
            &fanout,
        ),
        "the geometry moved"
    );
    assert_eq!(
        super::super::size(&terminal),
        (24, 400),
        "the engine took the new grid"
    );
    assert!(
        resident(&terminal) <= cap,
        "re-asked at the resize: {} > {cap}",
        resident(&terminal)
    );

    // ZERO: no scrollback before or after a resize.
    let mut zero = engine(80, 24, 0);
    for _ in 0..100 {
        zero.vt_write(b"no history to keep\r\n");
    }
    assert_eq!(history_rows(&zero), 0);
    assert!(super::super::resize_and_banner(
        &mut zero,
        &mut reader,
        24,
        120,
        "a resize banner\r\n",
        &fanout,
    ));
    assert_eq!(
        zero.scrollback_max_bytes()
            .expect("a scrollback read on a live terminal cannot fail"),
        Some(0),
        "zero reaches the engine as zero, at a resize too"
    );
    assert_eq!(history_rows(&zero), 0, "and keeps no history");
}

/// NO LINE LIMIT IS EVER SET: at birth, after a feed, after a resize
/// — the line setter's `None` (the engine's unlimited) stands.
#[test]
fn no_line_limit_is_ever_set() {
    let (fanout, _subscriber) = broadcast::channel::<OutputChunk>(16);
    let mut terminal = engine(80, 24, CAPACITY);
    let limit = |terminal: &Terminal<'_>| {
        terminal
            .scrollback_max_lines()
            .expect("a scrollback read on a live terminal cannot fail")
    };
    assert_eq!(limit(&terminal), None, "at birth");
    for _ in 0..2_000 {
        terminal.vt_write(b"a line past any thousand\r\n");
    }
    assert_eq!(limit(&terminal), None, "after a feed");
    assert!(
        history_rows(&terminal) > 1_000,
        "the budget, not a line count, is what prunes: {} rows kept",
        history_rows(&terminal)
    );
    super::super::resize_and_banner(
        &mut terminal,
        &mut Reader::new(),
        30,
        100,
        "a resize banner\r\n",
        &fanout,
    );
    assert_eq!(limit(&terminal), None, "after a resize");
}

/// THE CLIENT HOLDS AT LEAST THE HISTORY THE DAEMON HOLDS (the
/// mirror law, RE-SHAPED at 129): the client's engine is the daemon's
/// own — the same bytes, the same byte budget — so the law holds by
/// construction, and the pin reads it off a real replay. At seven
/// widths a daemon's screen is filled past its budget and dumps its
/// history; a client terminal under the same budget replays the dump
/// whole. The default budget, and a budget under the engine's two-page
/// floor — accepted, never refused, keeping its two pages (127.12's
/// law) and mirrored the same. The pair is printed for the seal.
#[test]
fn the_client_holds_at_least_the_history_the_daemon_holds() {
    for capacity in [CAPACITY, 1000] {
        for cols in WIDTHS {
            let mut daemon = engine(cols, 24, capacity);
            for _ in 0..6_000 {
                daemon.vt_write(b"line past the budget\r\n");
            }
            let mut reader = Reader::new();
            let dump = reader.dump(&mut daemon, true);
            let held = history_rows(&daemon);

            let mut client = engine(cols, 24, capacity);
            client.vt_write(dump.as_bytes());
            let mirrored = history_rows(&client);
            println!(
                "mirror table: a {capacity:>7}-byte budget at {cols:>3} columns: the daemon holds {held:>5} rows, the client {mirrored:>5}"
            );
            assert!(
                held > 0,
                "a {capacity}-byte budget is accepted — the engine keeps its floor's pages"
            );
            assert!(
                mirrored >= held,
                "at {cols} columns a {capacity}-byte budget: the client mirrored {mirrored} rows of the daemon's {held}"
            );
        }
    }
}

/// ZERO DISABLES AND ERASES: no history, one page — and a budget
/// lowered to zero takes the history it kept with it.
#[test]
fn zero_disables_and_erases() {
    let mut terminal = engine(80, 24, 0);
    for _ in 0..100 {
        terminal.vt_write(b"a line with nowhere to go\r\n");
    }
    assert_eq!(history_rows(&terminal), 0, "no scrollback");
    assert_eq!(
        terminal
            .total_rows()
            .expect("a row count on a live terminal cannot fail"),
        24,
        "the viewport alone"
    );
    assert_eq!(
        terminal
            .memory_usage()
            .expect("a memory read on a live terminal cannot fail")
            .primary
            .pages,
        1,
        "one page"
    );

    let mut terminal = engine(80, 24, CAPACITY);
    for _ in 0..2_000 {
        terminal.vt_write(b"a line the budget will lose\r\n");
    }
    assert!(history_rows(&terminal) > 0, "history first");
    super::super::seat_capacity(&mut terminal, 0);
    assert_eq!(history_rows(&terminal), 0, "erased by the lowered ask");
}
