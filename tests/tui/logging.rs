//! The log page: `3` lands it, the borders and the widget rule wear
//! it, the cycle walks all three stops, the severity styles and the
//! filter's gate, the strip's walk and toggle through the real
//! dispatch, the ring-capacity layering, and ctrl-c's reflex
//! exit.

use std::io::Write as _;
use std::path::Path;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

#[test]
fn floating_thumb_tracks_the_log_window_then_hides_on_idle() {
    let dir = temp_dir("float-log");
    let (_daemon, _config) = raise_daemon(&dir);
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 10, 80, &[], &[("RUST_LOG", "debug")]);
    let mut writer = master.take_writer().unwrap();
    let wait = |text| wait_screen_at(&captured, 10, 80, text);
    wait("q quit");
    writer.write_all(b"3").unwrap();
    wait("logging (capacity");
    wait("live tail");
    writer.write_all(b"\x1b[A").unwrap();
    wait("history ↑ 1");
    assert!(!screen_text_at(&captured, 10, 80).contains('┃'));
    writer.write_all(b"G").unwrap();
    wait("live tail");
    move_at(&mut writer, 40, 6);
    wait("┃");
    let start = Instant::now();
    assert_eq!(
        fg_at(&captured, 10, 80, 7, 79),
        decode::Paint::Rgb(0xbd, 0x93, 0xf9)
    );
    std::thread::sleep(Duration::from_secs(1));
    assert!(screen_text_at(&captured, 10, 80).contains('┃'));
    wait_screen_gone_at(&captured, 10, 80, "┃");
    assert!(start.elapsed() < Duration::from_secs(3));
    move_at(&mut writer, 40, 6);
    wait("┃");
    writer.write_all(b"\x1b[<0;80;8M").unwrap();
    drag_to(&mut writer, 80, 5);
    writer.write_all(b"\x1b[<0;80;5m").unwrap();
    wait("history ↑");
    writer.write_all(b"q").unwrap();
    wait_for_exit(&mut child, &captured);
    reader_thread.join().unwrap();
}

#[test]
fn the_log_page_lands_on_three_and_the_cycle_walks_three_stops() {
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
    // fixed pane is long gone and the page waits behind `3`.
    wait_until(&captured, &["[1] dashboard", "q quit"]);
    let bare = screen_text(&captured);
    assert!(
        !bare.contains("logging (capacity"),
        "the bare screen carries no log: {bare:?}"
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // `3` lands the log page: the top rule names the ring (the
    // capacity), the bottom rule carries the widget's own hint legs
    // and the live-tail word — the borders the monitor page wears,
    // at the same slots.
    open_log_page(&mut writer, &captured);
    wait_until(
        &captured,
        &[
            "[3] log",
            "logging (capacity",
            "↑/↓ scroll · G tail",
            "live tail",
        ],
    );

    // THE PAGE'S FOOTER: the plain chrome face — the four legs, no
    // process verbs, no `z freeze`, no `g category`, no `D debug`,
    // no `t theme` (the dialog retired, the setting page its
    // successor).
    let footer = screen_text(&captured);
    assert!(
        footer.contains(" q quit · ? hint · s shutdown · c rescan "),
        "the page's footer is the plain chrome: {footer:?}"
    );
    assert!(
        !footer.contains("D debug")
            && !footer.contains("z freeze")
            && !footer.contains("g category")
            && !footer.contains("t theme"),
        "no retired leg speaks on the page: {footer:?}"
    );

    // THE CYCLE: `H` walks back to the monitor, `L` forward again —
    // the strip's ring carries three stops and both ends wrap.
    writer.write_all(b"H").expect("type H into the window");
    wait_until(&captured, &["[2] monitor: —"]);
    writer.write_all(b"L").expect("type L into the window");
    wait_until(&captured, &["↑/↓ scroll · G tail"]);

    // THE CATALOG: `?` opens the ACTIVE page's listing — the Log
    // section's own rows.
    writer.write_all(b"?").expect("type ? into the window");
    wait_until(&captured, &[" keybinds ", "Open the log page"]);
    writer.write_all(b"?").expect("type ? to close the catalog");
    wait_until_gone(&captured, " keybinds ");

    // THE MODE FLIP IS GLOBAL: `0` flips the palette on the log page
    // too (141's law, the log page included).
    writer.write_all(b"0").expect("type 0 into the window");
    wait_until(&captured, &["☀"]);
    writer.write_all(b"0").expect("type 0 to flip back");
    wait_until(&captured, &["☾"]);

    // The alt-screen discipline is a raw-byte fact, not a screen cell
    // (the page rode it all along).
    assert!(
        String::from_utf8_lossy(
            &captured
                .lock()
                .expect("the capture lock cannot be poisoned")
        )
        .contains("\u{1b}[?1049h"),
        "the window must open on the alternate screen"
    );

    // `1` walks home; `q` quits from the dashboard.
    writer.write_all(b"1").expect("type 1 into the window");
    wait_until(&captured, &["[1] dashboard"]);
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // The shell got its view back: alt screen left after the quit. The
    // DEBUG farewell stays uncaptured under the default filter — below
    // it, nothing ever renders the window closed.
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

/// The severity filter walks and toggles on the LIVE page: the
/// strip boots all four boxes checked (the walked seat on the first
/// box, its label underlined), the arrows circle the four
/// (the wrap both ends), and space flips the walked box through the
/// real dispatch — the strip speaking `[ ]` for the quieted
/// severity. The gate's row truth is the unit pins'; this walk owns
/// the keys' dispatch and the strip's face through the pty.
#[test]
fn the_severity_boxes_walk_and_toggle_on_the_live_page() {
    let dir = temp_dir("filter");
    let (_daemon, _config) = raise_daemon(&dir);
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    wait_until(&captured, &["[1] dashboard", "q quit"]);
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_page(&mut writer, &captured);

    // THE STRIP BOOTS ALL-CHECKED — and the filter's legs ride the
    // page's own rule beside the scrollback's.
    wait_until(
        &captured,
        &[
            "[x] Debug",
            "[x] Info",
            "[x] Warning",
            "[x] Error",
            "←/→ focus · space toggle",
        ],
    );

    // THE WALK: three rights seat the cursor on Error — the
    // underline a style voice (pinned at lib), the decoded text
    // silent — and space quiets the WALKED box, the flip itself
    // proving the seat.
    for _ in 0..3 {
        writer
            .write_all(b"\x1b[C")
            .expect("type right into the window");
    }
    writer.write_all(b" ").expect("type space into the window");
    wait_until(&captured, &["[ ] Error"]);

    // THE WRAP: one more right rides home to Debug — space quiets
    // the verbose gate's box (TRACE riding it in the unit pins).
    writer
        .write_all(b"\x1b[C")
        .expect("type right into the window");
    writer.write_all(b" ").expect("type space into the window");
    wait_until(&captured, &["[ ] Debug"]);

    // THE MOUSE: a click on Info IS the space on the box it chose —
    // the cursor walks there and the box flips (the strip rides the
    // content band's first row, the boxes' cells the render's own
    // arithmetic pinned at lib). THE WAIT: the slide's flight
    // composes both pages into scratch (mid-flight the page content
    // answers nothing — both pages would claim the same strip row),
    // so the mouse waits out the flight before it speaks to the
    // settled page's own rects. The walk's underline and the hover's
    // bold cyan are style voices — the decoded text carries the
    // flip alone; the faces are pinned at lib.
    std::thread::sleep(Duration::from_millis(300));
    click_at(&mut writer, 17, 3);
    wait_until(&captured, &["[ ] Debug  [x] Info"]);

    let decoded = screen_text(&captured);
    assert!(
        decoded.contains("[ ] Debug") && decoded.contains("[ ] Error"),
        "both quieted boxes speak bare: {decoded:?}"
    );

    // The page quits whole (`q` — the plain chrome's own leg).
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The severity styling (on the log page): the ring
/// stays ANSI-free — the color lives in the structured level and
/// happens ratatui-side at render. `RUST_LOG=debug` lets the
/// lifecycle's per-transition diary lines through; an EXTERNAL pin
/// drives the daemon while the page stands, and the fresh DEBUG lines
/// surfacing on the OPEN page prove both the liveness (no reopen) and
/// the render path end to end.
#[test]
fn the_page_styles_severity_and_the_filter_gates_it() {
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
    open_log_page(&mut writer, &captured);
    wait_until(
        &captured,
        &["logging (capacity", "monitor::stream", "subscribed"],
    );

    // An EXTERNAL verb drives the daemon while the page stands: the
    // lifecycle transitions ride SSE, the DEBUG diary lines land in
    // the ring, and the OPEN page must show them without a reopen.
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

    // ctrl-c keeps its reflex meaning with the page up.
    writer
        .write_all(b"\x03")
        .expect("type ctrl-c into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // The page rendered — and its dim severity rode the cells as
    // real SGR, ratatui-emitted, not ring-embedded.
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
/// the winner is read back from the page itself — the top rule names
/// the bound it installed.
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
    // keys swallowed). The ui knob is a CLIENT-side read (the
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

    // One cycle: spawn, land the log page (`3`), read the bound off
    // the top rule, walk home, quit, join the capture. `prompted`
    // says whether this world's yaml carries the `ui` section — the
    // migration glass rises there, and the modal owns the keys until
    // it is dismissed.
    fn capacity_for(dir: &Path, args: &[&str], env: &[(&str, &str)], prompted: bool) -> String {
        let Window {
            mut child,
            captured,
            master,
            reader_thread,
        } = spawn_tui(dir, args, env);
        let mut writer = master.take_writer().expect("take the pty writer");
        if prompted {
            dismiss_migration_glass(&mut writer, &captured);
        }
        open_log_page(&mut writer, &captured);
        // The top rule names the bound — read while the page stands,
        // polling until the digits land whole (the needle's wait
        // proves the rule's head, not the number's tail; a mid-paint
        // read would take a prefix).
        let mut capacity = String::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while capacity.is_empty() {
            let screen = screen_text(&captured);
            if let Some(bound) = screen.find("capacity ") {
                let rest = &screen[bound + "capacity ".len()..];
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                // The reading lands WHOLE: the digits run into the
                // rule's closing paren — a mid-paint prefix keeps
                // polling.
                if !digits.is_empty() && rest[digits.len()..].starts_with(')') {
                    capacity = digits;
                }
            }
            assert!(
                Instant::now() < deadline,
                "the rule never named the bound — screen: {screen:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        writer.write_all(b"1").expect("type 1 to walk home");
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
            true,
        ),
        "7"
    );
    // No flag: the env var beats the config.
    assert_eq!(
        capacity_for(
            &dir,
            &["--config", config_arg],
            &[("NECROPROC_RING_CAPACITY", "5")],
            true,
        ),
        "5"
    );
    // No flag, no env: the config's ui.ring_capacity.
    assert_eq!(
        capacity_for(&dir, &["--config", config_arg], &[], true),
        "9"
    );
    // Nothing anywhere: the default bound. A separate dir — the first
    // dir still holds the test's own richer config — whose config names
    // ONLY the socket (no `ui` section), so the capacity chain ends at
    // the default while the pre-raised daemon answers discovery.
    let bare = temp_dir("ring-default");
    let (_bare_daemon, _bare_config) = raise_daemon(&bare);
    assert_eq!(capacity_for(&bare, &[], &[], false), "1000");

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
