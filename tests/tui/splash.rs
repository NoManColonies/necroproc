//! The splash E2E: the banner is the FIRST paint — on the glass while
//! the daemon connection is still underneath — and the page replaces
//! it only once the dwell has passed AND the snapshot landed. The
//! timing bound rides the capture itself: a snapshot taken well
//! inside the dwell holds the banner and not the page.

use std::io::Write as _;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

#[test]
fn the_splash_is_the_first_paint_and_yields_to_the_world() {
    let dir = temp_dir("splash");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        child: _child,
        captured,
        master,
        reader_thread: _reader,
    } = spawn_tui(&dir, &[], &[("NECROPROC_SPLASH_DWELL", "1500")]);
    let mut writer = master.take_writer().expect("take the pty writer");

    // THE FIRST PAINT: a snapshot taken well inside the named dwell
    // (the harness zeroes the splash's dwell for every window; this
    // test is ABOUT the splash, so it names 1500ms and the splash
    // holds it) already carries the banner — and carries NO page
    // chrome, the window's first frame leading with the art while
    // the connection ran underneath.
    let deadline = Instant::now() + Duration::from_millis(800);
    loop {
        let snapshot: Vec<u8> = captured
            .lock()
            .expect("the capture lock cannot be poisoned")
            .clone();
        let mut parser = vt100::Parser::new(
            24u16.try_into().expect("the probe rows fit"),
            80u16.try_into().expect("the probe cols fit"),
            0,
        );
        parser.process(&snapshot);
        let screen = parser.screen().contents();
        if screen.contains(BANNER_ROW) {
            assert!(
                !screen.contains("q quit"),
                "the splash leads — no page chrome may share the first paint: {screen:?}"
            );
            // THE TRUE COLOR REACHES THE GLASS — on a QUIET frame:
            // the tear may have the tooth displaced for its one
            // frame, so the probe RETRIES instead of reading once
            // (ticks 0..=4 are always quiet, and every tear releases
            // in 100ms). The ramp's integer arithmetic survived the
            // whole encode: widget to diff to SGR to this parser.
            if fg_at(&captured, 24, 80, 12, 37) == vt100::Color::Rgb(0xb4, 0xa5, 0x87) {
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "the banner never led the paint: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE HANDOFF: the dwell passed and the snapshot landed — the
    // page stands, and the banner leaves the live screen.
    wait_until(&captured, &["q quit"]);
    wait_until_gone(&captured, BANNER_ROW);

    // THE WINDOW ANSWERS AFTER THE SPLASH: a key through the page
    // proves the handoff left a live loop, not a still — `2` walks to
    // the monitor, whose footer speaks `z freeze` (the dashboard's
    // arm never carries it).
    writer.write_all(b"2").expect("switch to the monitor");
    wait_slide_landed();
    wait_until(&captured, &["z freeze"]);
}

/// THE TEAR, live: with the named dwell of 1500ms (ticks 0..=15)
/// the schedule's first right slips — ticks 5 and 11 — both land
/// row 3's tail cell (the word's art col 52, U+259B) one cell into
/// the air right of the word, at screen (66, 11). The probe polls
/// the live screen until a torn frame is SEEN, then walks the
/// handoff as the first test does: a tear never holds the glass,
/// and the page still replaces the word at the dwell.
#[test]
fn the_word_tears_on_the_schedule_and_still_yields_to_the_world() {
    let dir = temp_dir("splash-tear");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        child: _child,
        captured,
        master,
        reader_thread: _reader,
    } = spawn_tui(&dir, &[], &[("NECROPROC_SPLASH_DWELL", "1500")]);
    let mut writer = master.take_writer().expect("take the pty writer");

    let deadline = Instant::now() + Duration::from_millis(1500);
    loop {
        let snapshot: Vec<u8> = captured
            .lock()
            .expect("the capture lock cannot be poisoned")
            .clone();
        let mut parser = vt100::Parser::new(
            24u16.try_into().expect("the probe rows fit"),
            80u16.try_into().expect("the probe cols fit"),
            0,
        );
        parser.process(&snapshot);
        let torn = parser
            .screen()
            .cell(11, 66)
            .is_some_and(|cell| cell.contents() == "\u{259b}");
        if torn {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the tear never took the air beside the word"
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    // THE HANDOFF: the dwell passed and the snapshot landed — the
    // page stands, the banner leaves the live screen, and the loop
    // answers after the tear, as after any frame.
    wait_until(&captured, &["q quit"]);
    wait_until_gone(&captured, BANNER_ROW);
    writer.write_all(b"2").expect("switch to the monitor");
    wait_slide_landed();
    wait_until(&captured, &["z freeze"]);
}
