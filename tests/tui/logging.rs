//! The logging window: the alt-screen open and the `q` close, the
//! severity styles and the filter's gate, the ring-capacity layering,
//! and ctrl-c's reflex exit.

use std::io::Write as _;
use std::path::Path;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

#[test]
fn the_logging_window_opens_on_the_alt_screen_and_q_closes_it() {
    let dir = temp_dir("q");
    let (_daemon, _config) = raise_daemon(&dir);
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // The first frame: the dashboard (the no-flag landing) and the
    // footer — and, the retirement, NO ring content anywhere: the
    // fixed pane is gone, the diary waits behind `D`.
    wait_until(&captured, &["[1] dashboard", "q quit"]);
    let bare = screen_text(&captured);
    assert!(
        !bare.contains("logging (capacity"),
        "the fixed pane retired — the bare screen carries no diary: {bare:?}"
    );

    // `D` opens the diary: the startup event carried through the ring
    // tee into the overlay, exactly as the pane once carried it.
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_modal(&mut writer, &captured);
    wait_until(&captured, &["the logging window"]);

    // The alt-screen discipline is a raw-byte fact, not a screen cell.
    assert!(
        String::from_utf8_lossy(
            &captured
                .lock()
                .expect("the capture lock cannot be poisoned")
        )
        .contains("\u{1b}[?1049h"),
        "the window must open on the alternate screen"
    );

    // THE GLASS'S BOTTOM ROW GROWS CONTENT: the diary earns its
    // hint — the scroll and the close speak from the same corner
    // the selector glasses do (the wheel and the toggle stay
    // unadvertised; the footer's `D debug` leg already speaks the
    // toggle, so the glass never names it twice).
    let under = screen_text(&captured);
    let bottom = under.lines().nth(21).unwrap_or_default().trim_end();
    assert!(
        bottom.ends_with("scroll · esc close ╜"),
        "the diary's hint rides the glass's bottom border: {under:?}"
    );

    // THE OUTSIDE CLICK CLOSES — the global rule: a press off the
    // diary's near-full glass (the top-left corner is chrome-free)
    // is Esc's twin, the click consumed. The diary reopens for the
    // toggle leg below.
    click_at(&mut writer, 1, 1);
    wait_until_gone(&captured, "logging (capacity");
    open_log_modal(&mut writer, &captured);
    wait_until(&captured, &["the logging window"]);

    // The toggle closes its own modal; `q` (swallowed while it was up)
    // quits only behind the close.
    writer.write_all(b"D").expect("type D to close the diary");
    std::thread::sleep(Duration::from_millis(150));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("logging (capacity"),
        "the second D closed the diary: {closed:?}"
    );
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // The shell got its view back: alt screen left after the quit. The
    // DEBUG farewell stays uncaptured under the default filter — below
    // it, nothing ever renders the window closed (and the modal was
    // closed before `q`, so no glass stood at the farewell frame).
    let decoded = screen_text_before_exit(&captured);
    assert!(
        !decoded.contains("the logging window closes"),
        "the default filter gates the farewell: {decoded:?}"
    );
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let screen = String::from_utf8_lossy(&guard);
    assert!(
        screen.contains("\u{1b}[?1049l"),
        "the window must restore the shell's view: {screen:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The severity styling (through the log modal): the ring
/// stays ANSI-free — the color lives in the structured level and
/// happens ratatui-side at render. `RUST_LOG=debug` lets the
/// lifecycle's per-transition diary lines through; an EXTERNAL pin
/// drives the daemon while the modal is up, and the fresh DEBUG lines
/// surfacing in the OPEN glass prove both the liveness (no reopen) and
/// the render path end to end. The farewell still doubles as the
/// canary: ctrl-c breaks the loop WITHOUT closing the modal (`q` would
/// have to close it first), so the farewell frame renders the diary
/// holding its own closing line — dim.
#[test]
fn the_pane_styles_severity_and_the_filter_gates_it() {
    let dir = temp_dir("severity");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");
    // The filter names OUR crate: the test's subject is the window's
    // own DEBUG lines rendering dim — not the HTTP stack's connection
    // diary, which at a bare `debug` would out-shout them (the monitor
    // rides the same transport the verbs do).
    // THE PIN raises api BEFORE the window — the raised world's DEBUG
    // diary is the testbed, and the external verb below (the unpin)
    // is the kill walk.
    let arm = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "api"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        arm.status.success(),
        "the pin verb registers: {}",
        String::from_utf8_lossy(&arm.stderr)
    );
    wait_process(&socket, "api", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(
        &dir,
        &["--process", "api"],
        &[("RUST_LOG", "necroproc=debug")],
    );
    wait_until(&captured, &["api * · alive", "q quit"]);

    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_modal(&mut writer, &captured);
    wait_until(
        &captured,
        &["the logging window", "monitor::stream", "to api"],
    );

    // An EXTERNAL verb drives the daemon while the modal is up: the
    // lifecycle transitions ride SSE, the DEBUG diary lines land in
    // the ring, and the OPEN glass must show them without a reopen.
    // (Under the default filter these lines would never be in the
    // ring at all — that gate is the q test's bare screen.)
    let unpin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["unpin", "api"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the unpin verb");
    assert!(
        unpin.status.success(),
        "the unpin verb succeeds: {}",
        String::from_utf8_lossy(&unpin.stderr)
    );
    wait_until(&captured, &["api turned stopped"]);

    // ctrl-c keeps its reflex meaning with a modal up — and the
    // farewell frame then paints the diary still holding the glass:
    // the closing line renders through it.
    writer
        .write_all(b"\x03")
        .expect("type ctrl-c into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // The farewell rendered — and its dim styling rode the cells as
    // real SGR, ratatui-emitted, not ring-embedded.
    let decoded = screen_text_before_exit(&captured);
    assert!(
        // The needle law at the diary's 70-column wrap: the compact
        // prefix leaves the message's first ~20 cells on the first
        // row, so the head names the line — `…window c` is the
        // farewell's, where the opens line wears `…window o`.
        decoded.contains("the logging window c"),
        "the farewell frame renders: {decoded:?}"
    );
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let raw = String::from_utf8_lossy(&guard);
    assert!(
        raw.contains("\u{1b}[2m"),
        "the dim severity reaches the terminal as SGR: {raw:?}"
    );
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The ring-capacity knob: the layer chain — flag >
/// `NECROPROC_RING_CAPACITY` env > config `ui.ring_capacity` > default —
/// driven through REAL windows. Each run is a full spawn, frame, quit;
/// the winner is read back from the pane itself — the title names the
/// bound it installed.
#[test]
fn the_ring_capacity_layers_stack_flag_over_env_over_config() {
    let dir = temp_dir("ring-capacity");
    // The pre-raised daemon keeps every window on a live connection —
    // its config (written by `raise_daemon`) is then EXTENDED with the
    // ui knob, never overwritten: the `server.socket` the daemon bound
    // must stay exactly what discovery reads back.
    let (_daemon, config) = raise_daemon(&dir);
    let mut text = std::fs::read_to_string(&config).expect("read the raised config");
    text.push_str("\nui:\n  ring_capacity: 9\n");
    std::fs::write(&config, text).expect("extend the raised config");
    // The edit lands a PENDING change (the daemon watches its config
    // now) — and every window this test spawns would boot GATED (the
    // diary key swallowed). The ui knob is a CLIENT-side read (the
    // file's own words), so the daemon-side acknowledge is a pure
    // side-effect cleanup: wait for the pending to land (the watcher's
    // debounce), discard it — the file keeps the knob.
    let socket = dir.join("daemon.sock");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let body = http_get_body(&socket, "/config/pending");
        if !body.contains("\"none\"") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the pending never landed: {body}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    http_post(&socket, "/config/discard");
    let config_arg = config.to_str().expect("utf-8 temp dir");

    // One cycle: spawn, open the diary (`d`), read the bound off the
    // modal's title, close, quit, join the capture.
    fn capacity_for(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> String {
        let Window {
            mut child,
            captured,
            master,
            reader_thread,
        } = spawn_tui(dir, args, env);
        let mut writer = master.take_writer().expect("take the pty writer");
        open_log_modal(&mut writer, &captured);
        // The title names the bound — read while the glass is up.
        let screen = screen_text(&captured);
        let bound = screen
            .find("capacity ")
            .unwrap_or_else(|| panic!("the title names the bound — screen: {screen:?}"));
        let capacity = screen[bound + "capacity ".len()..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        writer.write_all(b"D").expect("type D to close the diary");
        std::thread::sleep(Duration::from_millis(100));
        writer.write_all(b"q").expect("type q into the window");
        wait_for_exit(&mut child, &captured);
        reader_thread
            .join()
            .expect("the reader thread survives the run");
        capacity
    }

    // The flag beats env AND config.
    assert_eq!(
        capacity_for(
            &dir,
            &["--ring-capacity", "7", "--config", config_arg],
            &[("NECROPROC_RING_CAPACITY", "5")],
        ),
        "7"
    );
    // No flag: the env var beats the config.
    assert_eq!(
        capacity_for(
            &dir,
            &["--config", config_arg],
            &[("NECROPROC_RING_CAPACITY", "5")],
        ),
        "5"
    );
    // No flag, no env: the config's ui.ring_capacity.
    assert_eq!(capacity_for(&dir, &["--config", config_arg], &[]), "9");
    // Nothing anywhere: the default bound. A separate dir — the first
    // dir still holds the test's own richer config — whose config names
    // ONLY the socket (no `ui` section), so the capacity chain ends at
    // the default while the pre-raised daemon answers discovery.
    let bare = temp_dir("ring-default");
    let (_bare_daemon, _bare_config) = raise_daemon(&bare);
    assert_eq!(capacity_for(&bare, &[], &[]), "1000");

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
    std::fs::remove_dir_all(&bare).expect("clean the temp dir");
}

#[test]
fn ctrl_c_stays_the_reflex_exit() {
    let dir = temp_dir("ctrl-c");
    let (_daemon, _config) = raise_daemon(&dir);
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    // The first frame: the dashboard's strip and the footer — the
    // ctrl-c reflex holds under every state, the landing included.
    wait_until(&captured, &["[1] dashboard", "q quit"]);

    // Raw mode swallows the terminal's own SIGINT, so the window maps
    // the literal ctrl-c keypress itself.
    master
        .take_writer()
        .expect("take the pty writer")
        .write_all(b"\x03")
        .expect("type ctrl-c into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let screen = String::from_utf8_lossy(&guard);
    assert!(
        screen.contains("\u{1b}[?1049l"),
        "the window must restore the shell's view: {screen:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
