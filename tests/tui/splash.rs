//! The intro's dedicated E2E: the splash's two faces on the live
//! glass. Through THE DOOR (the raw spawn — the args ride as given)
//! the banner is the FIRST paint — on the glass while the daemon
//! connection is still underneath — and the page replaces it only
//! once the dwell has passed AND the snapshot landed; the timing
//! bound rides the capture itself. Through the harness's own spawns
//! (`--skip-intro` prepended) the page is the first sight: the
//! capture through EOF carries neither the tooth nor the splash's
//! words, the intro's absence signature.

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
    } = spawn_window_at(&dir, 24, 80, &[], &[("NECROPROC_SPLASH_DWELL", "1500")]);
    let mut writer = master.take_writer().expect("take the pty writer");

    // THE FIRST PAINT: a snapshot taken well inside the named dwell
    // (the door's spawn rides as given — no harness knob — so this
    // test names 1500ms and the splash holds it) already carries the
    // banner — and carries NO page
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
    } = spawn_window_at(&dir, 24, 80, &[], &[("NECROPROC_SPLASH_DWELL", "1500")]);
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

/// THE BANNER LAW, even on a doomed run (moved here from the ritual
/// suite, whose harness default now skips the intro): with the intro
/// on — the door — the alternate screen rises FIRST (the splash is
/// the first paint), the connect runs underneath it, and a ritual
/// that cannot answer yields the splash at once — the shell restored,
/// `main`'s styled error line on the ordinary terminal. The order is
/// the law: enter < banner < leave < verdict.
#[test]
fn the_splash_rises_even_on_a_doomed_run() {
    let dir = temp_dir("splash-doomed");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&config, "\tserver: [unclosed").expect("write the garbage");
    let config_arg = config.to_str().expect("utf-8 temp dir");
    let Window {
        mut child,
        captured,
        master: _master,
        reader_thread,
    } = spawn_window_at(&dir, 24, 80, &["--config", config_arg], &[]);

    wait_for_failure(&mut child);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let raw = String::from_utf8_lossy(&guard);
    let banner = raw
        .find(BANNER_ROW)
        .expect("the splash rose before the connect ran");
    let enter = raw
        .find("\u{1b}[?1049h")
        .expect("the alternate screen opened for the splash");
    let leave = raw
        .find("\u{1b}[?1049l")
        .expect("the shell was restored before the error");
    let verdict = raw
        .find("could not parse config")
        .expect("the verdict printed");
    assert!(
        enter < banner,
        "the splash painted inside the alternate screen"
    );
    assert!(
        leave > enter && leave < verdict,
        "the restore sits between the splash and the verdict: {raw:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SKIP'S ABSENCE SIGNATURE, flag over config: the fixture's
/// config says `ui.skip_intro: false` OUTRIGHT, and the harness's own
/// spawn injects `--skip-intro` — the flag wins over the config's
/// false, and the window boots straight to the page. Through EOF the
/// raw capture carries neither the tooth (`BANNER_ROW`, unique to the
/// splash in the whole UI), nor the boot line's words, nor the
/// subtitle's, while the alternate screen's enter still precedes its
/// leave.
#[test]
fn the_flag_skips_the_intro_over_the_config_s_false() {
    let dir = temp_dir("skip-flag");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    std::fs::write(
        &config,
        format!(
            "{}\nui:\n  skip_intro: false\n",
            std::fs::read_to_string(&config).expect("read the fixture")
        ),
    )
    .expect("say skip_intro: false outright");
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    let mut writer = master.take_writer().expect("take the pty writer");

    // THE PAGE IS THE FIRST SIGHT: the window lives (the footer
    // speaks with no splash seen before it — `wait_until` reads the
    // whole replay), and `q` walks it home so the capture runs to
    // EOF: the absence is proven over the window's WHOLE life.
    wait_until(&captured, &["q quit"]);
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let raw = String::from_utf8_lossy(&guard);
    assert!(
        !raw.contains(BANNER_ROW),
        "the tooth never rode the capture — the intro was skipped"
    );
    assert!(
        !raw.contains("Making local development awesome"),
        "the boot line never rode the capture"
    );
    assert!(
        !raw.contains("The terminal process manager"),
        "the subtitle never rode the capture"
    );
    let enter = raw
        .find("\u{1b}[?1049h")
        .expect("the alternate screen opened for the window");
    let leave = raw
        .find("\u{1b}[?1049l")
        .expect("the shell was restored at the quit");
    assert!(enter < leave, "the window ran inside the alternate screen");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SKIP'S ABSENCE SIGNATURE, config alone: NO flag — the door,
/// `--config` naming a config that carries `ui.skip_intro: true`,
/// written BEFORE the daemon rises (no pending change to discard; the
/// daemon's boot on that file is the DTO's own proof). The window
/// boots straight to the page, and the absence signature is the flag
/// test's own.
#[test]
fn the_config_s_skip_intro_drops_the_splash() {
    let dir = temp_dir("skip-config");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    std::fs::write(
        &config,
        format!(
            "{}\nui:\n  skip_intro: true\n",
            std::fs::read_to_string(&config).expect("read the fixture")
        ),
    )
    .expect("say skip_intro: true outright");
    let config_arg = config.to_str().expect("utf-8 temp dir");
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_window_at(&dir, 24, 80, &["--config", config_arg], &[]);
    let mut writer = master.take_writer().expect("take the pty writer");

    // THE PAGE IS THE FIRST SIGHT — the same walk home, the capture
    // through EOF, the absence over the whole life.
    wait_until(&captured, &["q quit"]);
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let raw = String::from_utf8_lossy(&guard);
    assert!(
        !raw.contains(BANNER_ROW),
        "the tooth never rode the capture — the intro was skipped"
    );
    assert!(
        !raw.contains("Making local development awesome"),
        "the boot line never rode the capture"
    );
    assert!(
        !raw.contains("The terminal process manager"),
        "the subtitle never rode the capture"
    );
    let enter = raw
        .find("\u{1b}[?1049h")
        .expect("the alternate screen opened for the window");
    let leave = raw
        .find("\u{1b}[?1049l")
        .expect("the shell was restored at the quit");
    assert!(enter < leave, "the window ran inside the alternate screen");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
