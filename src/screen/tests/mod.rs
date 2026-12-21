//! The screen module's pins, a child file per law: `dump.rs` — the
//! byte law; `capacity.rs` — the scrollback budget and the client's
//! conversion; `window.rs` — the owned window's cells (129);
//! `terminals.rs` — the client seat's laws across its owning thread
//! (129); and here the daemon hand-off's own laws — the one-hold law,
//! the no-gaps order, the stall, the log.

mod capacity;
mod dump;
mod preserve;
mod terminals;
mod window;

use std::collections::HashMap;
use std::num::NonZeroU16;
use std::sync::Arc;
use std::time::Duration;

use libghostty_vt::Terminal;
use tokio::sync::broadcast;

use crate::entity::OutputChunk;
use crate::entity::PresetName;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;

use super::LOG_TARGET;
use super::QUEUE;
use super::dump::Reader;

/// The default budget, as the daemon seats it.
const CAPACITY: u64 = crate::config::DEFAULT_SCROLLBACK_CAPACITY;

/// A process whose screen is a real owning thread — the daemon's
/// shape, a bare catalog — with a receiver subscribed before the first
/// byte (a broadcast with no subscriber drops its sends).
fn screen(
    rows: u16,
    cols: u16,
    capacity: u64,
) -> (Arc<ProcessMetadata>, broadcast::Receiver<OutputChunk>) {
    let meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new("screen-test"),
        HashMap::new(),
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        NonZeroU16::new(rows).expect("rows"),
        NonZeroU16::new(cols).expect("cols"),
        capacity,
    ));
    let rx = meta.output_tx.subscribe();
    (meta, rx)
}

/// The engine alone, on THIS thread — seated exactly as the owner
/// seats it at birth. The capacity pins read the engine directly.
fn engine(cols: u16, rows: u16, capacity: u64) -> Terminal<'static> {
    super::seat_logger();
    let mut terminal = Terminal::new(cols, rows).expect("the engine's terminal is born");
    super::seat_capacity(&mut terminal, capacity);
    terminal
}

/// Drain a receiver dry into one tape.
fn tape(rx: &mut broadcast::Receiver<OutputChunk>) -> Vec<u8> {
    let mut tape = Vec::new();
    while let Ok(chunk) = rx.try_recv() {
        tape.extend_from_slice(chunk.as_slice());
    }
    tape
}

/// The screen's rows as the dump speaks them (SGR stripped).
fn rows_of(dump: &str) -> Vec<String> {
    dump.split("\r\n")
        .map(|row| {
            let mut bare = String::new();
            let mut rest = row;
            while let Some(start) = rest.find('\x1b') {
                bare.push_str(&rest[..start]);
                let after = &rest[start + 1..];
                match after.find('m') {
                    Some(end) => rest = &after[end + 1..],
                    None => rest = "",
                }
            }
            bare.push_str(rest);
            bare
        })
        .collect()
}

/// THE ONE-HOLD LAW ACROSS THE HAND-OFF: four feeders hammer the
/// screen while the seat resizes under them — and no byte is lost
/// (the overwrite never erases a child's line) and no two resize
/// banners ever stand side by side (the flood's end holds). The
/// decision is one message on the owning thread: a feeder lands
/// before or after it, never inside.
#[test]
fn a_feed_and_a_banner_never_interleave_inside_a_resize_decision() {
    const FEEDERS: usize = 4;
    const LINES: usize = 150;
    const RESIZES: usize = 150;
    let (meta, _subscriber) = screen(24, 80, CAPACITY);

    let mut feeders = Vec::new();
    for feeder in 0..FEEDERS {
        let meta = Arc::clone(&meta);
        feeders.push(std::thread::spawn(move || {
            for line in 0..LINES {
                assert!(
                    meta.screen
                        .feed(format!("fed {feeder}:{line}\r\n").into_bytes()),
                    "the screen takes every line"
                );
            }
        }));
    }
    for turn in 0..RESIZES {
        let rows = if turn % 2 == 0 { 25 } else { 24 };
        meta.resize_screen(
            NonZeroU16::new(rows).expect("rows"),
            NonZeroU16::new(80).expect("cols"),
        );
    }
    for feeder in feeders {
        feeder.join().expect("a feeder never panics");
    }
    // Quiet: a sync query queues behind every feed — its answer is
    // the proof that the screen has taken them all.
    let _ = meta.screen_text();
    let rows = rows_of(&meta.screen_dump(true));

    for feeder in 0..FEEDERS {
        for line in 0..LINES {
            let spoken = format!("fed {feeder}:{line}");
            let times = rows.iter().filter(|row| **row == spoken).count();
            assert_eq!(times, 1, "'{spoken}' lands exactly once — no byte lost");
        }
    }
    let banners = rows
        .iter()
        .map(|row| row.contains("resized to "))
        .collect::<Vec<_>>();
    assert!(
        banners.iter().any(|&banner| banner),
        "the resizes spoke their banners"
    );
    for pair in banners.windows(2) {
        assert!(
            !(pair[0] && pair[1]),
            "two resize banners side by side — the overwrite missed: {rows:?}"
        );
    }
}

/// THE NO-GAPS ORDER on the owning thread: the subscription is one
/// message in queue order — every byte fed before it is in the
/// snapshot and never streams again; every byte after it streams
/// exactly once, in order.
#[test]
fn a_subscriber_sees_every_byte_after_its_snapshot_and_none_twice() {
    let (meta, _subscriber) = screen(24, 80, CAPACITY);
    assert!(meta.screen.feed(b"before one\r\n".to_vec()));
    assert!(meta.screen.feed(b"before two\r\n".to_vec()));
    let (mut rx, snapshot) = meta.screen.subscribe_and_snapshot();
    assert!(
        snapshot.contains("before one") && snapshot.contains("before two"),
        "the seed carries what was fed before it: {snapshot:?}"
    );
    assert!(
        rx.try_recv().is_err(),
        "nothing is buffered in a receiver born at subscribe time"
    );

    assert!(meta.screen.feed(b"after one\r\n".to_vec()));
    assert!(meta.screen.feed(b"after two\r\n".to_vec()));
    meta.screen.banner("a banner\r\n".to_string());
    let _ = meta.screen_text();
    assert_eq!(
        tape(&mut rx),
        b"after one\r\nafter two\r\na banner\r\n".to_vec(),
        "every byte after the snapshot, once, in order — and none before it"
    );
}

/// THE STALL LAW: the hand-off is bounded. A screen that falls behind
/// parks its feeder at the send — exactly where the inline parse used
/// to slow it — and no byte is dropped: everything queued reaches the
/// screen and the fan-out once it drains.
#[test]
fn a_slow_screen_stalls_the_pump_at_the_hand_off() {
    let (meta, mut rx) = screen(24, 80, CAPACITY);
    // A screen held still (the gate the owning thread parks on).
    let (gate, held) = std::sync::mpsc::channel::<()>();
    meta.screen.hold(held);

    // The queue fills to its bound and refuses the next.
    let mut queued = 0usize;
    while meta
        .screen
        .try_feed(format!("line {queued}\r\n").into_bytes())
        .is_ok()
    {
        queued += 1;
    }
    assert!(
        queued == QUEUE || queued == QUEUE - 1,
        "at most {QUEUE} messages stand between a feeder and a stalled screen (the gate may hold one): {queued}"
    );

    // THE STALL: a feeder's blocking send parks while the screen is
    // held, and nothing reaches the fan-out meanwhile.
    let pump = {
        let meta = Arc::clone(&meta);
        std::thread::spawn(move || {
            for line in queued..queued + 20 {
                assert!(
                    meta.screen.feed(format!("line {line}\r\n").into_bytes()),
                    "the screen takes every line"
                );
            }
        })
    };
    std::thread::sleep(Duration::from_millis(80));
    assert!(
        !pump.is_finished(),
        "the feeder is parked at the full hand-off"
    );
    assert!(
        rx.try_recv().is_err(),
        "a held screen has fanned out nothing"
    );

    // The screen drains: the feeder goes through, and every line
    // lands — none dropped, in order.
    drop(gate);
    pump.join()
        .expect("the feeder finishes once the screen drains");
    let _ = meta.screen_text();
    let expected: Vec<u8> = (0..queued + 20)
        .flat_map(|line| format!("line {line}\r\n").into_bytes())
        .collect();
    assert_eq!(tape(&mut rx), expected, "no byte dropped at the hand-off");
}

/// THE LOGGER: the engine's own log is seated — its words reach
/// `tracing` under the module's target (an unseated engine discards
/// them at this pin; an older one wrote them to stderr — the TUI's
/// terminal). The seat is proved by the engine speaking through it,
/// the route by the handler's own hop.
#[test]
fn the_engine_log_reaches_tracing_not_stderr() {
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

    let mut terminal = engine(80, 24, CAPACITY);
    tracing::subscriber::with_default(subscriber, || {
        // A CSI with a colon separator on a command that is not `m` —
        // the engine logs the mismatch.
        terminal.vt_write(b"\x1b[4:3m\x1b[1:2C");
        // The handler's own hop, in case the engine's vocabulary of
        // warnings ever moves: what is seated speaks.
        libghostty_vt::sys::Logger::log(
            &super::EngineLog,
            libghostty_vt::sys::Level::Error,
            "a scope",
            "the handler's own hop",
        );
    });
    let said = String::from_utf8(sink.lock().clone()).expect("the capture is UTF-8");
    assert!(
        said.contains("the handler's own hop") && said.contains("a scope"),
        "the handler routes into tracing under the module's target: {said:?}"
    );
    assert!(said.contains(LOG_TARGET), "{said:?}");
    assert!(
        said.contains("colon") && said.contains("m' command"),
        "the engine's own warning rode the seat: {said:?}"
    );
}
