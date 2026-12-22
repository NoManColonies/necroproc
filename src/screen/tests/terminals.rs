//! The client seat's pins (129): the owning thread's laws — the
//! no-gaps order, the frame by value, the bounded hand-off, the scroll
//! word and the pinned view, the reset on the living terminal, the cap
//! re-asked at a resize, a freed terminal, a dead owner, the logger's
//! seat.

use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use bytes::Bytes;

use super::CAPACITY;
use super::LOG_TARGET;
use crate::screen::QUEUE;
use crate::screen::terminals::Id;
use crate::screen::terminals::Terminals;
use crate::screen::terminals::scrolled;
use crate::screen::window::Window;

/// A seat with one terminal, born at a geometry under the default cap.
fn seat(rows: u16, cols: u16) -> (Arc<Terminals>, Id) {
    let terminals = Arc::new(Terminals::spawn());
    let id = terminals.birth(rows, cols, CAPACITY);
    (terminals, id)
}

fn feed(terminals: &Terminals, id: Id, text: &str) {
    assert!(
        terminals.feed(id, Bytes::copy_from_slice(text.as_bytes())),
        "the owner takes the bytes"
    );
}

fn frame(terminals: &Terminals, id: Id) -> Window {
    terminals
        .window(id, None)
        .expect("the owner answers a window")
}

/// A window row's text, its trailing blanks trimmed.
fn text(window: &Window, row: u16) -> String {
    let mut line: String = (0..window.cols())
        .map(|col| window.cell(row, col).map_or("", |cell| cell.text()))
        .collect();
    while line.ends_with(' ') {
        line.pop();
    }
    line
}

/// `lines` numbered verses joined by CRLF, none trailing — the TUI's
/// own history fixture's shape: the cursor rests on the last line's
/// end.
fn verses(lines: usize) -> String {
    (1..=lines)
        .map(|i| format!("line {i:02}"))
        .collect::<Vec<_>>()
        .join("\r\n")
}

/// THE NO-GAPS ORDER on the owning thread: a window asked after a feed
/// is answered with that feed parsed — the ask stands in the queue
/// behind the bytes it followed, a queue's worth and more.
#[test]
fn a_window_asked_after_a_feed_sees_the_feed() {
    let (terminals, id) = seat(6, 20);
    for line in 0..QUEUE * 3 {
        feed(&terminals, id, &format!("line {line:02}\r\n"));
    }
    let window = frame(&terminals, id);
    assert_eq!(text(&window, 4), "line 23", "the last line printed");
    assert_eq!(text(&window, 5), "", "the cursor's fresh row under it");
    assert_eq!(window.cursor(), (5, 0));
}

/// THE FRAME IS ANSWERED BY VALUE, and the buffer handed back is the
/// one taken again — a pane of a steady shape never allocates for its
/// frames; a buffer of another shape is replaced.
#[test]
fn a_frame_is_answered_by_value_and_taken_back_for_the_next() {
    let (terminals, id) = seat(6, 20);
    let first = frame(&terminals, id);
    let address = first.buffer_id();
    feed(&terminals, id, "again");
    let second = terminals
        .window(id, Some(first))
        .expect("the owner answers a window");
    assert_eq!(
        second.buffer_id(),
        address,
        "the handed-back buffer, taken again"
    );
    assert_eq!(text(&second, 0), "again");
    assert!(terminals.resize(id, 6, 40));
    let third = terminals
        .window(id, Some(second))
        .expect("the owner answers a window");
    assert_ne!(third.buffer_id(), address, "another shape, another buffer");
    assert_eq!((third.rows(), third.cols()), (6, 40));
}

/// THE STALL LAW: the hand-off is bounded. An owner that falls behind
/// parks its feeder at the send, and no byte is dropped — everything
/// queued reaches the terminal once it drains.
#[test]
fn a_slow_owner_stalls_the_feeder_at_the_hand_off() {
    let (terminals, id) = seat(6, 20);
    // Quiet first: a sync ask queues behind the birth and proves the
    // owner has taken it — so only the gate may stand in the queue.
    let _ = terminals.limits(id);
    // An owner held still (the gate the owning thread parks on).
    let (gate, held) = mpsc::channel::<()>();
    terminals.hold(held);

    // The queue fills to its bound and refuses the next.
    let mut queued = 0usize;
    while terminals.try_feed(id, Bytes::from_static(b"x")).is_ok() {
        queued += 1;
    }
    assert!(
        queued == QUEUE || queued == QUEUE - 1,
        "at most {QUEUE} messages stand between a feeder and a stalled owner (the gate may hold one): {queued}"
    );

    // THE STALL: a feeder's blocking send parks while the owner is
    // held.
    let feeder = {
        let terminals = Arc::clone(&terminals);
        thread::spawn(move || {
            for _ in 0..20 {
                assert!(
                    terminals.feed(id, Bytes::from_static(b"x")),
                    "the owner takes every byte"
                );
            }
        })
    };
    thread::sleep(Duration::from_millis(80));
    assert!(
        !feeder.is_finished(),
        "the feeder is parked at the full hand-off"
    );

    // The owner drains: the feeder goes through, and every byte lands.
    drop(gate);
    feeder
        .join()
        .expect("the feeder finishes once the owner drains");
    let window = frame(&terminals, id);
    let crossed: usize = (0..6)
        .map(|row| {
            text(&window, row)
                .chars()
                .filter(|glyph| *glyph == 'x')
                .count()
        })
        .sum();
    assert_eq!(crossed, queued + 20, "no byte dropped at the hand-off");
}

/// THE SCROLL WORD counts from the live tail as vt100 counted it, and
/// the wheel walks the history and back.
#[test]
fn the_scroll_word_counts_from_the_live_tail() {
    let (terminals, id) = seat(6, 20);
    feed(&terminals, id, &verses(20));
    let window = frame(&terminals, id);
    assert_eq!(
        window.history(),
        14,
        "20 lines over a 6-row screen spill 14"
    );
    assert_eq!(window.offset(), 0, "the live tail");
    assert_eq!(
        text(&window, 0),
        "line 15",
        "the live window opens on line 15"
    );
    assert_eq!(
        window.cursor(),
        (5, 7),
        "the cursor is the LIVE row, wherever the seat"
    );

    assert!(terminals.scroll(id, 3));
    let window = frame(&terminals, id);
    assert_eq!(window.offset(), 3, "three rows up");
    assert_eq!(text(&window, 0), "line 12", "the window opens on line 12");
    assert_eq!(
        window.cursor(),
        (5, 7),
        "the cursor did not move with the view"
    );

    assert!(terminals.scroll(id, -50));
    let window = frame(&terminals, id);
    assert_eq!(window.offset(), 0, "the wheel returns to the tail");
    assert_eq!(text(&window, 0), "line 15");

    assert!(terminals.scroll(id, 2));
    assert!(terminals.tail(id));
    assert_eq!(frame(&terminals, id).offset(), 0, "the tail snaps home");
}

/// THE UX LAW the whole wheel rides on: while the user sits scrolled
/// back, new output grows the offset by the same count instead of
/// dragging the view down — the window stays glued to the content it
/// shows. (At offset 0 the view follows the tail, as a tail should.)
#[test]
fn the_view_stays_pinned_while_the_child_prints() {
    let (terminals, id) = seat(6, 20);
    feed(&terminals, id, &verses(20));
    terminals.scroll(id, 5);
    let window = frame(&terminals, id);
    assert_eq!(window.offset(), 5);
    assert_eq!(text(&window, 0), "line 10", "the window opens on line 10");

    // Three more lines arrive while scrolled: the window must not
    // move — same content, offset grown by the same three.
    feed(&terminals, id, "line 21\r\nline 22\r\nline 23\r\n");
    let window = frame(&terminals, id);
    assert_eq!(
        window.offset(),
        8,
        "the offset grew with the scroll so the view stays pinned"
    );
    assert_eq!(
        text(&window, 0),
        "line 10",
        "still line 10 at the top: nothing the child printed moved the view"
    );
}

/// THE CLAMPS: far past the top the window rests on the oldest row —
/// the offset is the history's depth; far past the bottom, the live
/// tail.
#[test]
fn the_wheel_clamps_at_both_ends_of_the_history() {
    let (terminals, id) = seat(6, 20);
    feed(&terminals, id, &verses(20));
    terminals.scroll(id, 1_000);
    let window = frame(&terminals, id);
    assert_eq!(
        window.offset(),
        window.history(),
        "far past the top, the window rests on the oldest row"
    );
    assert_eq!(text(&window, 0), "line 01");
    terminals.scroll(id, -1_000);
    assert_eq!(
        frame(&terminals, id).offset(),
        0,
        "far past the bottom, the live tail"
    );
    // The pure step underneath: saturating at zero, nothing fancy.
    assert_eq!(scrolled(5, -10), 0);
    assert_eq!(scrolled(5, 3), 8);
}

/// THE RESET (129.7, struck): the engine's `reset()` on the LIVING
/// terminal — the modes, the scrollback, the scrolling region and the
/// screen cleared, the dimensions kept, the cap re-asked and standing,
/// no line limit ever — and the pane back at the live tail, ready for
/// the new body's snapshot.
#[test]
fn a_reset_clears_the_terminal_and_keeps_its_capacity() {
    let (terminals, id) = seat(6, 20);
    feed(&terminals, id, &verses(20));
    feed(
        &terminals,
        id,
        "\x1b[?1049h\x1b[?25l\x1b[31mon the alt screen",
    );
    let before = terminals.limits(id).expect("the terminal is held");
    assert!(
        !before.active_primary,
        "the child took the alternate screen"
    );

    assert!(terminals.reset(id));
    let window = frame(&terminals, id);
    assert_eq!(window.history(), 0, "the scrollback is cleared");
    assert_eq!(window.offset(), 0, "the pane is back at the live tail");
    assert_eq!(
        (0..6).map(|row| text(&window, row)).collect::<Vec<_>>(),
        vec![""; 6],
        "the screen is cleared"
    );
    assert_eq!(window.cursor(), (0, 0), "homed");
    let after = terminals
        .limits(id)
        .expect("the same terminal is still held");
    assert!(after.active_primary, "the primary screen answers again");
    assert_eq!((after.rows, after.cols), (6, 20), "the dimensions are kept");
    assert_eq!(
        after.max_bytes,
        Some(usize::try_from(CAPACITY).expect("the cap fits usize")),
        "the capacity stands"
    );
    assert_eq!(after.max_lines, None, "and no line limit is ever set");

    // The new body's snapshot re-seeds it.
    feed(&terminals, id, &verses(3));
    let window = frame(&terminals, id);
    assert_eq!(text(&window, 0), "line 01");
    assert_eq!(text(&window, 2), "line 03");
}

/// THE CAP, RE-ASKED AT THE RESIZE — the daemon's law: a screen
/// filled at 80 columns and widened to 400 sits under its budget the
/// moment the resize answers, with no output after.
#[test]
fn a_resize_re_asks_the_cap() {
    let (terminals, id) = seat(24, 80);
    let fill = "line past the budget\r\n".repeat(6_000);
    feed(&terminals, id, &fill);
    let filled = terminals.limits(id).expect("the terminal is held");
    assert!(
        filled.resident_bytes <= CAPACITY,
        "filled and pruned at 80 columns"
    );

    assert!(terminals.resize(id, 24, 400));
    let widened = terminals.limits(id).expect("the terminal is held");
    assert_eq!(
        (widened.rows, widened.cols),
        (24, 400),
        "the engine took the new grid"
    );
    assert!(
        widened.resident_bytes <= CAPACITY,
        "re-asked at the resize: {} > {CAPACITY}",
        widened.resident_bytes
    );
    let window = frame(&terminals, id);
    assert_eq!(
        (window.rows(), window.cols()),
        (24, 400),
        "the window follows the grid"
    );
}

/// A FREED TERMINAL IS GONE — its name answers nothing, and a feed
/// under it resurrects nothing — and A DEAD OWNER ENDS ITS PANES:
/// every message after it is refused and every ask comes back empty.
#[test]
fn a_freed_pane_is_gone_and_a_dead_owner_ends_its_panes() {
    let terminals = Terminals::spawn();
    let id = terminals.birth(6, 20, CAPACITY);
    feed(&terminals, id, "kept");
    assert!(
        frame(&terminals, id)
            .cell(0, 0)
            .is_some_and(|cell| cell.text() == "k")
    );

    assert!(terminals.free(id));
    assert!(
        terminals.window(id, None).is_none(),
        "a freed terminal answers nothing"
    );
    feed(&terminals, id, "back?");
    assert!(
        terminals.window(id, None).is_none(),
        "a feed under a freed name resurrects nothing"
    );

    let dead = Terminals::dead();
    let id = dead.birth(6, 20, CAPACITY);
    assert!(
        !dead.feed(id, Bytes::from_static(b"nobody")),
        "a dead owner takes nothing"
    );
    assert!(!dead.reset(id) && !dead.resize(id, 6, 40) && !dead.scroll(id, 1));
    assert!(!dead.tail(id) && !dead.free(id));
    assert!(dead.window(id, None).is_none(), "and answers nothing");
}

/// THE LOGGER: the owner's first act seats the engine's log handler —
/// the engine's own warning rides `tracing` under the module's target,
/// on the owner's own thread, never stderr (the TUI's terminal). The
/// seat is proved by the engine speaking through it.
#[test]
fn the_logger_is_seated_before_the_first_terminal() {
    struct Capture(Arc<parking_lot::Mutex<Vec<u8>>>);
    impl std::io::Write for Capture {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let sink = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .with_writer({
            let sink = Arc::clone(&sink);
            move || Capture(Arc::clone(&sink))
        })
        .finish();

    // The owner runs under the capture: the engine speaks on ITS
    // thread, where the first act seated the handler.
    let terminals = Terminals::spawn_traced(Box::new(subscriber));
    let id = terminals.birth(6, 20, CAPACITY);
    // A CSI with a colon separator on a command that is not `m` — the
    // engine logs the mismatch.
    feed(&terminals, id, "\x1b[4:3m\x1b[1:2C");
    // The frame is the proof the owner has taken the bytes.
    let _ = frame(&terminals, id);
    let said = String::from_utf8(sink.lock().clone()).expect("the capture is UTF-8");
    assert!(
        said.contains("colon") && said.contains("m' command"),
        "the engine's own warning rode the seat: {said:?}"
    );
    assert!(
        said.contains(LOG_TARGET),
        "under the module's target: {said:?}"
    );
}
#[test]
fn search_across_a_soft_wrap() {
    let (owner, id) = seat(3, 6);
    owner.feed(id, Bytes::from("abcdError:\r\nerrors\r\nERROR\r\nÉ"));
    let (copy, _) = owner.capture(id).unwrap();
    let hits = owner.find(copy, "error").unwrap();
    assert_eq!(hits.len(), 3);
    assert_eq!((hits[0].start, hits[0].end), ((0, 4), (1, 2)));
    assert!(owner.find(copy, "é").unwrap().is_empty());
    owner.resize(copy, 3, 16);
    let wider = owner.find(copy, "error").unwrap();
    assert_eq!(wider[0].end, (0, 8));
    assert_eq!(hits[1].start, (2, 0));
    assert_eq!(wider[1].start, (1, 0));
}

#[test]
fn snapshot_preserves_the_viewport_and_unfinished_parser() {
    let (owner, id) = seat(3, 12);
    owner.feed(
        id,
        Bytes::from_static(b"\x1b[31mone\r\ntwo\r\nthree\r\nfour\x1b[3"),
    );
    owner.scroll(id, 1);
    let (copy, frame) = owner.capture(id).unwrap();
    assert_eq!(frame, owner.window(id, None).unwrap());
    assert_eq!(owner.limits(copy).unwrap().max_bytes, None);
    owner.feed(copy, Bytes::from_static(b"2m!"));
    owner.tail(copy);
    assert_eq!(
        owner.window(copy, None).unwrap().cell(2, 4).unwrap().fg(),
        crate::screen::Paint::Idx(2)
    );
    assert_eq!(frame, owner.window(id, None).unwrap());
    owner.free(copy);
    assert!(owner.window(copy, None).is_none());
    owner.feed(id, Bytes::from_static(b"0m\x1b[?1049hSECOND"));
    let (alt, frame) = owner.capture(id).unwrap();
    assert_eq!(frame, owner.window(id, None).unwrap());
    assert!(!owner.limits(alt).unwrap().active_primary);
    owner.feed(alt, Bytes::from_static(b"\x1b[?1049l"));
    assert_eq!(owner.find(alt, "three").unwrap().len(), 1);
}

#[test]
fn a_full_capture_keeps_history_across_reflow() {
    let (owner, id) = seat(24, 100);
    let mut data = String::new();
    for i in 0..100_000u64 {
        data.push_str(&format!(
            "{i} {:016x} request completed status={} elapsed={}ms\r\n",
            i.wrapping_mul(0x9e3779b97f4a7c15),
            if i % 100 == 0 { "Error" } else { "ok" },
            i % 123
        ));
    }
    owner.feed(id, Bytes::from(data));
    let frame = owner.window(id, None).unwrap();
    let (copy, frozen) = owner.capture(id).unwrap();
    assert_eq!(frame, frozen);
    let hits = owner.find(copy, "error").unwrap();
    assert!(hits.len() > 1);
    owner.resize(copy, 24, 45);
    assert_eq!(hits.len(), owner.find(copy, "error").unwrap().len());
}
