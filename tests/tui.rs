//! E2E: the logging window under a REAL pty, opened the way
//! a user opens it — on a live daemon connection. The testing
//! philosophy — real effects, no seams — means the TUI runs as the
//! actual binary attached to an actual terminal pair: keys are typed
//! into the master side, the pane's bytes are read back raw, and the
//! assertions ride the ANSI discipline itself (alt-screen enter/leave)
//! plus the rendered chrome (title, footer, and the events the ring tee
//! must have carried into the pane). Since 15 the window opens only on
//! a connection (the connect story: discovery, retry/backoff, auto-summon),
//! so every window test raises its own daemon first (`common`) — a test
//! that leaned on the TUI's auto-summon would orphan a daemon behind
//! its assertions; the summon path gets its own test with its own
//! cleanup.

use std::io::Read;
use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use portable_pty::Child;
use portable_pty::CommandBuilder;
use portable_pty::MasterPty;
use portable_pty::PtySize;
use portable_pty::native_pty_system;

mod common;
use common::Daemon;
use common::spawn_daemon;
use common::wait_for_socket;
use common::write_config;

/// One live window under test: the child, the screen bytes it has
/// emitted so far, the pty master for typing keys, and the capture
/// thread's handle (joined before the final assertions so the last
/// bytes are in).
struct Window {
    child: Box<dyn Child + Send + Sync>,
    captured: Arc<Mutex<Vec<u8>>>,
    master: Box<dyn MasterPty + Send>,
    reader_thread: std::thread::JoinHandle<()>,
}

/// Spawn `necroproc tui` attached to a fresh 24×80 pty, its env scrubbed
/// like every suite process, with a reader thread collecting the
/// child's screen bytes until EOF. `extra_args` and `env_overrides` let
/// a test steer the knob layers (flag > env > config). The slave is
/// dropped after spawn so the child's exit flows an EOF to the reader —
/// but a pty master read can also answer transiently (an empty buffer,
/// an interrupt), so those retry with a breath instead of ending the
/// capture; only a true zero-byte read ends the thread.
fn spawn_tui(dir: &Path, extra_args: &[&str], env_overrides: &[(&str, &str)]) -> Window {
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("open the pty pair");
    let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_necroproc"));
    command.arg("tui");
    for extra in extra_args {
        command.arg(extra);
    }
    command.cwd(dir);
    command.env_clear();
    command.env("HOME", dir);
    command.env("PATH", "/usr/bin:/bin");
    command.env("TMPDIR", dir);
    for (key, value) in env_overrides {
        command.env(key, value);
    }
    let child = pair.slave.spawn_command(command).expect("spawn the tui");
    drop(pair.slave);
    let reader = pair
        .master
        .try_clone_reader()
        .expect("clone the pty reader");
    let captured = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&captured);
    let reader_thread = std::thread::spawn(move || {
        let mut reader = reader;
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => sink
                    .lock()
                    .expect("the capture lock cannot be poisoned")
                    .extend_from_slice(&chunk[..n]),
                // An empty pty buffer is a "come back later", not an end.
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => panic!("reading the screen failed: {err}"),
            }
        }
    });
    Window {
        child,
        captured,
        master: pair.master,
        reader_thread,
    }
}

/// The screen as the terminal would show it: the raw capture decoded
/// through the same vt100 parser the monitor will use, ALL of it.
/// ratatui's diff emits cursor jumps between words, so prose assertions
/// must read the rendered cells, never the byte stream. There used to
/// be a cut before the closing `?1049l` here, back when that byte run
/// only ever meant `q` — the freeze (17) makes the alternate screen a
/// switchable state (`c` out, any key back), so the decode shows
/// whatever screen is CURRENT: the panes, the page, the panes again.
/// A window that actually exited paints the empty main screen, and the
/// only decode after an exit is a panic about a window that would not.
fn screen_text(captured: &Arc<Mutex<Vec<u8>>>) -> String {
    screen_text_at(captured, 24, 80)
}

/// The decode at an EXPLICIT geometry — the resize test's need: a
/// test that resized its master pty must decode at the NEW size, or a
/// 100-col frame replays onto an 80-cell grid as garbage. Same parser,
/// same full-replay discipline, the grid the window actually stands on.
fn screen_text_at(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16) -> String {
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let mut parser = vt100::Parser::new(
        rows.try_into().expect("the probe rows fit"),
        cols.try_into().expect("the probe cols fit"),
        0,
    );
    parser.process(&guard[..]);
    parser.screen().contents()
}

/// The geometry-aware needle poll: [`wait_until`] at an explicit decode
/// geometry — the companion of [`screen_text_at`].
fn wait_screen_at(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16, needle: &str) {
    let start = Instant::now();
    loop {
        let screen = screen_text_at(captured, rows, cols);
        if screen.contains(needle) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the window never rendered {needle:?} at {rows}×{cols} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The geometry-aware negative poll: the needle must LEAVE the decode.
fn wait_screen_gone_at(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16, needle: &str) {
    let start = Instant::now();
    loop {
        let screen = screen_text_at(captured, rows, cols);
        if !screen.contains(needle) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the screen still carries {needle:?} at {rows}×{cols} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The LAST ALTERNATE-SCREEN FRAME, for decodes that run after the
/// window has exited (`q` restore and all): the capture cut before the
/// final `?1049l` — the restore only ever means the exit, so cutting it
/// leaves the pane the operator last saw instead of the shell's empty
/// main screen. Mid-run decodes (the freeze page lives here now) must use
/// [`screen_text`], the current screen.
fn screen_text_before_exit(captured: &Arc<Mutex<Vec<u8>>>) -> String {
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    const ALT_EXIT: &[u8] = b"\x1b[?1049l";
    let end = guard
        .windows(ALT_EXIT.len())
        .rposition(|window| window == ALT_EXIT)
        .unwrap_or(guard.len());
    let mut parser = vt100::Parser::new(
        24.try_into().expect("the probe rows fit"),
        80.try_into().expect("the probe cols fit"),
        0,
    );
    parser.process(&guard[..end]);
    parser.screen().contents()
}

/// Block until the rendered screen contains every needle, then some —
/// the frame-after-frame poll is how a human eyeballs the pane, only
/// machine-paced.
fn wait_until(captured: &Arc<Mutex<Vec<u8>>>, needles: &[&str]) {
    let start = Instant::now();
    loop {
        let screen = screen_text(captured);
        if needles.iter().all(|needle| screen.contains(needle)) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the window never rendered {needles:?} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The negative poll: block until the rendered screen has STOPPED
/// carrying a needle — the overflow gate (the diary may not
/// detach until it holds more rows than the glass shows, because with
/// fewer rows than the glass there is nothing to scroll), and the
/// wheel's title-marker release.
fn wait_until_gone(captured: &Arc<Mutex<Vec<u8>>>, needle: &str) {
    let start = Instant::now();
    loop {
        let screen = screen_text(captured);
        if !screen.contains(needle) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the screen still carries {needle:?} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The footer-row poll: the carousel walks a WIDE note, so a
/// fragment is only ever up at SOME phase — the TEST-DETERMINISM LAW
/// says never an exact scroll offset. Poll the decode's LAST row (the
/// footer's; the ring's permanent copy stays behind `d`) until the
/// fragment surfaces, or starve at the usual budget. The needle must
/// be chosen phase-robust: visible across a run of steps, not one
/// instant of the walk.
fn wait_footer(captured: &Arc<Mutex<Vec<u8>>>, needle: &str) {
    let start = Instant::now();
    loop {
        let footer = screen_text(captured)
            .lines()
            .last()
            .unwrap_or_default()
            .to_owned();
        if footer.contains(needle) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the footer never surfaced {needle:?} — last row so far: {footer:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Poll the decode until some line carries `needle`, returning that
/// line — the progress dialog title's reader (whether the throbber
/// glyph still rides it is the caller's assertion).
fn wait_line(captured: &Arc<Mutex<Vec<u8>>>, needle: &str) -> String {
    let start = Instant::now();
    loop {
        let screen = screen_text(captured);
        if let Some(line) = screen.lines().find(|line| line.contains(needle)) {
            return line.to_owned();
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "the needle never surfaced: {needle:?} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Whether the line still carries the throbber — one of the cycle's
/// four glyphs riding immediately before the verb (`- pin · …`). The
/// caller cannot know which beat the poll caught; the cycle is the
/// assertion.
fn throbbed(title: &str, verb: &str) -> bool {
    let needle = format!("{verb} · ");
    ["- ", "\\ ", "| ", "/ "]
        .iter()
        .any(|glyph| title.contains(&format!("{glyph}{needle}")))
}

/// Wait for the child to exit, asserting a clean success; a hung window
/// is killed after a grace period so the failure names the screen, not a
/// silent timeout.
fn wait_for_exit(child: &mut Box<dyn Child + Send + Sync>, captured: &Arc<Mutex<Vec<u8>>>) {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                assert!(
                    status.success(),
                    "the window exited dirty: {:?}",
                    status.exit_code()
                );
                return;
            }
            Ok(None) => {}
            Err(err) => panic!("waiting on the window failed: {err}"),
        }
        if start.elapsed() > Duration::from_secs(5) {
            let _ = child.kill();
            let screen = screen_text_before_exit(captured);
            panic!("the window never answered the key — screen so far: {screen:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Press `d` and wait for the logging modal's title — the modal moved the
/// ring's only render site into the near-full overlay, so every
/// ring-line assertion reads THROUGH the modal.
/// A full GET that closes the connection; returns (status line, body).
/// The seat tests' window onto the daemon's side of the story — the
/// refusal prose a raw claimant hears, the world geometry. The read is
/// BOUNDED, not EOF-or-bust: a claim that WINS (an SSE stream that
/// holds until dropped) never ends — the answer is whatever arrived
/// inside the window, and the drop on return releases the seat again.
fn get(socket: &Path, route: &str) -> (String, String) {
    let mut stream = UnixStream::connect(socket).expect("connect to the daemon socket");
    stream
        .write_all(
            format!("GET {route} HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .expect("write the request");
    stream
        .set_read_timeout(Some(Duration::from_millis(700)))
        .expect("set a read timeout");
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break, // EOF — the answer is complete
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            // A held SSE stream's timeout is "take what came", not an error.
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut =>
            {
                break;
            }
            Err(err) => panic!("read the response: {err}"),
        }
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text
        .split_once("\r\n\r\n")
        .expect("HTTP response has a header/body split");
    (head.to_string(), body.to_string())
}

/// A full POST that closes the connection; returns (status line, body).
/// The rival-acknowledge tests' window onto the daemon: the config
/// endpoints, driven from the test while the window holds the gate.
fn post_json(socket: &Path, route: &str, body: &str) -> (String, String) {
    let mut stream = UnixStream::connect(socket).expect("connect to the daemon socket");
    let request = format!(
        "POST {route} HTTP/1.1\r\nHost: necroproc\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .expect("write the request");
    let mut raw = Vec::new();
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .expect("set a read timeout");
    stream.read_to_end(&mut raw).expect("read the response");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text
        .split_once("\r\n\r\n")
        .expect("HTTP response has a header/body split");
    (head.to_string(), body.to_string())
}

/// Open a raw SSE claim and read its FIRST frame; returns the stream
/// (its drop is the release — the holder's lease), the head, and the
/// frame. The seat tests' way to hold a seat from the test process.
fn open_sse_and_read_frame(socket: &Path, route: &str) -> (UnixStream, String, String) {
    let mut stream = UnixStream::connect(socket).expect("connect for the claim");
    stream
        .write_all(format!("GET {route} HTTP/1.1\r\nHost: necroproc\r\n\r\n").as_bytes())
        .expect("write the claim request");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte).expect("head byte");
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let head_text = String::from_utf8_lossy(&head).into_owned();
    // A refusal carries no frame — the body ended with the head. The
    // caller polls; only a 200 claim has a granted frame to read.
    if !head_text.contains("200") {
        return (stream, head_text, String::new());
    }
    // One frame: event line, data line, blank line (axum's SSE framing
    // is bare-LF — the daemon.rs suite's helper reads the same).
    let mut frame = Vec::new();
    loop {
        stream.read_exact(&mut byte).expect("frame byte");
        frame.push(byte[0]);
        if frame.ends_with(b"\n\n") {
            break;
        }
    }
    (
        stream,
        head_text,
        String::from_utf8_lossy(&frame).into_owned(),
    )
}

fn open_log_modal(writer: &mut dyn std::io::Write, captured: &Arc<Mutex<Vec<u8>>>) {
    writer.write_all(b"L").expect("type L into the window");
    wait_until(captured, &[" logging (capacity "]);
}

/// A temp home for the run — no config file inside, deliberately.
fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-tui-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    dir
}

/// A live daemon bound to the socket the dir's config names: the
/// pre-raised world every window test runs against. The config carries
/// only `server.*` — no `ui` section — so capacity and glyph peeks still
/// see their layers as absent.
fn raise_daemon(dir: &Path) -> (Daemon, PathBuf) {
    let socket = dir.join("daemon.sock");
    let config = write_config(dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");
    (daemon, config)
}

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

    // The first frame: the monitor pane and the footer — and, the
    // retirement, NO ring content anywhere: the fixed pane is gone,
    // the diary waits behind `d`.
    wait_until(&captured, &["no processes configured", "q quit"]);
    let bare = screen_text(&captured);
    assert!(
        !bare.contains("logging (capacity"),
        "the fixed pane retired — the bare screen carries no diary: {bare:?}"
    );

    // `d` opens the diary: the startup event carried through the ring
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

    // The toggle closes its own modal; `q` (swallowed while it was up)
    // quits only behind the close.
    writer.write_all(b"L").expect("type L to close the diary");
    std::thread::sleep(Duration::from_millis(150));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("logging (capacity"),
        "the second d closed the diary: {closed:?}"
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
    } = spawn_tui(&dir, &[], &[("RUST_LOG", "necroproc=debug")]);
    wait_until(&captured, &["api · alive", "q quit"]);

    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_modal(&mut writer, &captured);
    wait_until(
        &captured,
        &["the logging window", "monitor: subscribed", "to api"],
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
        writer.write_all(b"L").expect("type L to close the diary");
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
    wait_until(&captured, &["no processes configured", "q quit"]);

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

/// Wait for the child to exit with a FAILURE status — the mirror of
/// [`wait_for_exit`] for the rituals that must fail before any window.
fn wait_for_failure(child: &mut Box<dyn Child + Send + Sync>) {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                assert!(
                    !status.success(),
                    "the ritual must fail loudly, not exit clean: {:?}",
                    status.exit_code()
                );
                return;
            }
            Ok(None) => {}
            Err(err) => panic!("waiting on the window failed: {err}"),
        }
        if start.elapsed() > Duration::from_secs(5) {
            let _ = child.kill();
            panic!("the ritual never reported its failure");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The window connects through the SHARED story and says so.
/// A daemon on a custom socket (the dir's config names it), the TUI
/// spawned bare — discovery answers `./necroproc.yaml`, the first probe
/// succeeds (no summon, no retry), and the pane carries the proof: the
/// answers line names the socket the connection came up on. The temp
/// path is longer than the pane, so the line WRAPS — and the path's
/// tail riding its own wrapped row is the wrapping's proof: the
/// needle is the tail FRAGMENT `.sock`:
/// the exact chunk boundary shifts with the temp path's pid digits, but
/// the last row always carries the socket name's ending.
#[test]
fn the_window_connects_through_the_shared_story_and_names_the_socket() {
    let dir = temp_dir("connect");
    let (_daemon, _config) = raise_daemon(&dir);
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    wait_until(&captured, &["no processes configured", "q quit"]);

    // The answers line is diary — `d` opens the glass it rides in.
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_modal(&mut writer, &captured);
    wait_until(&captured, &["the daemon answers ", ".sock"]);

    writer.write_all(b"L").expect("type L to close the diary");
    std::thread::sleep(Duration::from_millis(100));
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The rpc story, reused whole: no daemon anywhere — the
/// window's first probe finds nothing, the ritual raises the daemon by
/// re-execing this very binary detached, and the retries wait out its
/// boot. The daemon boots from the config fallback answer — this dir seeds
/// the XDG config (minimal, no server section: the socket lands on the
/// home-anchored default, where discovery looks too; the boot
/// treats a missing file everywhere as a failed boot, so a seed is what
/// "raising from nothing" means). Its scrubbed HOME puts socket + pid
/// under the temp dir. The pane's answers line is the proof the
/// connection came up; bind → pid → serve means the pid file already
/// stands when it renders. The window quits; the SUMMONED daemon
/// outlives it by design — the harness plays operator, lays it to rest
/// via its pid (the published handle), and the graceful exit unlinks both
/// artifacts.
#[test]
fn the_window_summons_the_daemon_when_none_answers() {
    let dir = temp_dir("summon");
    let xdg = dir.join(".config/necroproc");
    std::fs::create_dir_all(&xdg).expect("create the xdg config dir");
    std::fs::write(xdg.join("necroproc.yaml"), "processes: []\n")
        .expect("seed the fallback config");
    let runtime_dir = dir.join(".necroproc");
    let socket = runtime_dir.join("daemon.sock");
    let pid_path = runtime_dir.join("daemon.pid");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    wait_until(&captured, &["no processes configured", "q quit"]);

    // The answers line rides the diary; the artifacts land on disk
    // before the glass could name the socket.
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_modal(&mut writer, &captured);
    wait_until(&captured, &["the daemon answers "]);
    assert!(
        pid_path.exists(),
        "the summoned daemon published its pid before the pane could name the socket"
    );
    assert!(
        socket.exists(),
        "the summoned daemon bound the default socket"
    );

    writer.write_all(b"L").expect("type L to close the diary");
    std::thread::sleep(Duration::from_millis(100));
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // Graceful rest via the operator's handle. The daemon is its own
    // group leader (summon uses process_group(0)), so the SIGINT lands
    // like a user's ctrl-c; the corpse-pid liveness polls lie (the child
    // is unwaited), so the UNLINKED artifacts are the exit's proof.
    let pid: u32 = std::fs::read_to_string(&pid_path)
        .expect("the pid file still stands")
        .trim()
        .parse()
        .expect("the pid file holds a pid");
    necroproc::util::signal::signal_group(pid, libc::SIGINT);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && pid_path.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!pid_path.exists(), "the pid file was unlinked on exit");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && socket.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!socket.exists(), "the socket was unlinked on exit");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The attach rule, now the window's: the connect runs BEFORE the
/// alternate screen, so a ritual that cannot answer fails on the
/// ordinary terminal — `main`'s styled error line, no alt-screen bytes
/// ever emitted, a failure exit code. An explicit `--config` at garbage
/// is the cheapest way to stop discovery (an unparsable config
/// fails the surface — no daemon the client could find is really
/// listening on garbage, so summoning would be a lie).
#[test]
fn a_failed_ritual_fails_on_the_ordinary_terminal() {
    let dir = temp_dir("bad-config");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&config, "\tserver: [unclosed").expect("write the garbage");
    let config_arg = config.to_str().expect("utf-8 temp dir");
    let Window {
        mut child,
        captured,
        master: _master,
        reader_thread,
    } = spawn_tui(&dir, &["--config", config_arg], &[]);

    wait_for_failure(&mut child);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // No window ever: the prose rode the same pty (stderr is the child's
    // terminal — a canvas, so the styled line keeps its codes and the
    // vt100 decode reads the words back). Decode FIRST — the raw-capture
    // guard below must never be held across `screen_text` (the capture
    // mutex is not reentrant; the q-path test documents the law).
    let decoded = screen_text(&captured);
    assert!(
        decoded.contains("could not parse config"),
        "the discovery failure renders on the ordinary terminal: {decoded:?}"
    );
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let raw = String::from_utf8_lossy(&guard);
    assert!(
        !raw.contains("\u{1b}[?1049h"),
        "the window must never open on a failed ritual: {raw:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The pre-flight's face in the window: a catalog fault the discovery
/// peek cannot see (duplicate names — they parse, the socket field is
/// clean) stops the ritual at the summon, BEFORE the exec. The verdict
/// rides the ordinary terminal verbatim (`main`'s styled error line),
/// the window never opens, and nothing was exec'd — no daemon log, no
/// socket, no pid file.
#[test]
fn a_broken_catalog_refuses_the_window_on_the_ordinary_terminal() {
    let dir = temp_dir("guard-tui");
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    std::fs::write(
        config_dir.join("necroproc.yaml"),
        "processes:\n  - name: twice\n    cmd: /bin/true\n  - name: twice\n    cmd: /bin/true\n",
    )
    .expect("write the broken catalog");
    let Window {
        mut child,
        captured,
        master: _master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    wait_for_failure(&mut child);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // The verdict on the ordinary terminal — the same words the CLI's
    // error line carries.
    let decoded = screen_text(&captured);
    assert!(
        decoded.contains("declared more than once"),
        "the verdict renders on the ordinary terminal: {decoded:?}"
    );
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let raw = String::from_utf8_lossy(&guard);
    assert!(
        !raw.contains("\u{1b}[?1049h"),
        "the window must never open on a refused summon: {raw:?}"
    );
    let runtime = dir.join(".necroproc");
    assert!(
        !runtime.join("daemon.log").exists() && !runtime.join("daemon.pid").exists(),
        "nothing was exec'd — the pre-flight stopped the summon"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The dir's config, extended with the two-process catalog (`api` then
/// `web`, none started): the SAME server section preserved — the
/// harness lesson, never drop it — plus ABSOLUTE cmds (the config-cwd
/// law). `api` sorts first, so it is the one the default choice picks.
fn extend_with_catalog(config: &Path, socket: &Path) {
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: api\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo api-ready; sleep 30\"]\n\
             \x20 - name: web\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [30]\n",
            socket.display()
        ),
    )
    .expect("extend the config with the catalog");
}

/// The read-only monitor. A daemon with two configured
/// processes, none started — the window opens on the chosen process's
/// idle strip (first of the server's sorted list) with the fan-out
/// proven by the ring: ONE subscription per configured process, opened
/// before the alt screen. Then the harness plays operator and pins the
/// chosen process from OUTSIDE the window — and the strip flips alive,
/// the pid lands, and the child's output rides the already-warm
/// subscription into the pane. No reconnect, no re-subscribe: that is
/// the whole point of fanning out at startup. `q` closes; the daemon's
/// own rest reaps the child.
#[test]
fn the_monitor_names_the_chosen_process_and_follows_it_alive() {
    let dir = temp_dir("monitor");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // Startup: the fan-out in the ring (its diary waits behind `d`
    // now — the strip's presence already implies the subscriptions,
    // which the monitor raises before the first frame), the chosen
    // strip IDLE (the lazy law — nothing runs until a verb), the
    // footer's always set.
    wait_until(&captured, &["api · idle", "q quit"]);

    // The operator pins from outside the window — the CLI rides the
    // same discovery story (cwd's ./necroproc.yaml).
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "api"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );

    // The strip flips alive (the lifecycle stream + re-sync), the pid
    // lands, and the child's opening output reaches the pane through
    // the subscription that predates its existence. And the horde
    // panel speaks the world: one alive (the pin), one idle
    // (the web that never woke) — the green bucket's E2E proof.
    wait_until(&captured, &["api · alive", "pid ", "api-ready"]);
    let panel = screen_text(&captured);
    assert!(
        panel.lines().any(|line| line.contains("1 alive · 1 idle")),
        "the horde panel counts the world: {panel:?}"
    );

    master
        .take_writer()
        .expect("take the pty writer")
        .write_all(b"q")
        .expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The picker remap: `space` opens the preset picker and its
/// second press closes it (the modal law), the footer advertises the
/// adaptive map — the idle process's verbs only: `p pin` names the
/// toggle's current action and `r restart` hides (the daemon would 409
/// a never-summoned process) — never a retired key (`S pin`/`u unpin`
/// are gone), and `p` — the pin/unpin verb now — is SWALLOWED while the
/// modal is up: it neither closes the picker nor leaks a pin. The
/// swallow rides a composite proof: after the swallowed `p`, the next
/// `space` must CLOSE and the one after that must RE-OPEN — so the
/// reopen gate below only passes if `p` left the modal exactly as it
/// found it. A `p` that still closed (the old toggle wiring) or one
/// that pinned through starves it, and a leaked pin fails the absence.
#[test]
fn the_space_key_toggles_the_preset_picker_and_p_waits_behind_it() {
    let dir = temp_dir("space-toggle");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // Startup: the chosen strip IDLE (the lazy law) — and the footer
    // speaking the adaptive map: `p pin` naming the toggle's current
    // action, `r restart` hidden (the daemon would 409 a handle-less
    // verb), and no retired key advertised anywhere.
    wait_until(&captured, &["api · idle", "q quit"]);
    let screen = screen_text(&captured);
    let footer = screen.lines().last().unwrap_or_default().trim().to_owned();
    assert_eq!(
        footer, "q quit · tab procs · space presets · p pin · L logs · z freeze",
        "the idle footer offers the pin and hides the restart: {footer:?}"
    );
    assert!(
        !screen.contains("S pin") && !screen.contains("u unpin"),
        "the footer never advertises a dead key: {screen:?}"
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // `space` opens the picker over the idle window; the title names
    // the chosen process.
    writer.write_all(b" ").expect("type space into the window");
    wait_until(&captured, &["presets · api"]);

    // The swallowed `p`, then the toggle law's composite: close,
    // re-open — the gate only passes if the modal survived the `p`.
    writer.write_all(b"p").expect("type p into the modal");
    writer.write_all(b" ").expect("type space to close");
    writer.write_all(b" ").expect("type space to re-open");
    wait_until(&captured, &["presets · api"]);
    let screen = screen_text(&captured);
    assert!(
        // The footer still names the TOGGLE'S action `p pin` — the
        // swallowed key never leaked a pin (the picker row's own
        // `· active` fact is the picker's, not the strip's).
        screen.lines().last().unwrap_or_default().contains("p pin"),
        "the swallowed `p` never leaked a pin: {screen:?}"
    );

    // The toggle closes its own modal; `q` behind it quits.
    writer.write_all(b" ").expect("type space to close");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The verb remap: `p` is ONE state-adaptive pin/unpin toggle
/// through the real daemon — unpinned pins (the default-pin preset:
/// the daemon summons, the strip grows the `preset default` fact, the
/// child rides the subscription that predates it), pinned unpins (the
/// pin-ref releases, the daemon's stop lands, the strip reads
/// `stopped` and the death banner rides the pane). The
/// footer rides the daemon through BOTH transitions: the idle
/// unpinned line offers `p pin` and hides `r restart`, the pinned
/// alive line names `p unpin` and offers the restart, and the stopped
/// line is back to `p pin` — the verb would refuse a process whose
/// handle went with its pin. The retired keys stay dead at BOTH
/// states: `S` never pins an unpinned process, `u` never unpins —
/// pinned or unpinned — and never speaks the old refusal note.
#[test]
fn the_p_key_toggles_the_pin_state_adaptively_and_the_retired_keys_stay_dead() {
    let dir = temp_dir("pin-toggle");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // Startup: the chosen strip ALIVE and UNPINNED (the birth law) —
    // the footer offers the toggle as `p pin` and the restart (the
    // Startup: the chosen strip IDLE (the lazy law) — unpinned, no
    // preset fact. The footer offers the toggle as `p pin` and hides
    // the restart (an idle process has no handle to bounce).
    wait_until(&captured, &["api · idle", "q quit"]);
    let mut writer = master.take_writer().expect("take the pty writer");

    // `S` on the idle process: retired, dead — and the strip stays
    // bare (no preset fact to vouch for).
    writer.write_all(b"S").expect("type the retired S");
    std::thread::sleep(Duration::from_millis(500));
    let screen = screen_text(&captured);
    assert!(
        screen.contains("api · idle") && !screen.contains("· preset default"),
        "the retired `S` never pinned: {screen:?}"
    );

    // `u` on the idle process: dead — and quiet about it. The old
    // wiring refused into a footer note that REPLACED the controls
    // line; the adaptive controls line standing intact is the proof.
    writer.write_all(b"u").expect("type the retired u");
    std::thread::sleep(Duration::from_millis(500));
    let screen = screen_text(&captured);
    let footer = screen.lines().last().unwrap_or_default().trim().to_owned();
    assert_eq!(
        footer, "q quit · tab procs · space presets · p pin · L logs · z freeze",
        "the retired `u` never refused nor unpinned — controls standing: {footer:?}"
    );

    // `p` on the idle process: the pin leg, through the daemon — the
    // WALK summons (the streamed dialog rises); Esc retires it (the
    // footer assertions below read around it, and the unpin leg needs
    // the keyboard back).
    writer.write_all(b"p").expect("type p into the window");
    wait_line(&captured, "pin · api");
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until(&captured, &["api · alive", "· preset default", "api-ready"]);

    // The footer follows the daemon: pinned names `p unpin`, and the
    // live process's restart hint lands with the pin (the verb works
    // on the alive process it just summoned).
    let screen = screen_text(&captured);
    let footer = screen.lines().last().unwrap_or_default().trim().to_owned();
    assert_eq!(
        footer, "q quit · tab procs · space presets · p unpin · r restart · L logs · z freeze",
        "the pinned alive footer offers the unpin and the restart: {footer:?}"
    );

    // `u` on the PINNED process: retired, dead. The uptime's
    // one-second beat gates real frames — `up 5s` leaves the wired-`u`
    // window (the unpin would have landed and stopped the child
    // seconds before) riding in the same decode the absence reads.
    writer.write_all(b"u").expect("type the retired u");
    wait_until(&captured, &["up 5s"]);
    let screen = screen_text(&captured);
    assert!(
        screen.contains("api · alive") && screen.contains("· preset default"),
        "the retired `u` never unpinned a pinned process: {screen:?}"
    );
    assert!(
        !screen.contains("stopped"),
        "the child still lives under its pin: {screen:?}"
    );

    // `p` on the pinned process: the unpin leg. The pin-ref releases,
    // nothing else holds it, the daemon's stop lands — the strip reads
    // `stopped`, the death banner rides the pane, and the strip's
    // preset fact drops (the separator-names needle — the log pane's
    // own `api pinned (preset default)` line stays and must not count).
    writer.write_all(b"p").expect("type p into the window");
    wait_until(&captured, &["api · stopped", "stopped #1 (unpin)"]);
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("· preset default"),
        "the unpin dropped the strip's preset fact: {screen:?}"
    );

    // The footer follows the daemon down too: the stopped process's
    // handle went with its pin, so the restart hint hides again and
    // the toggle names the pin it would apply now.
    let footer = screen.lines().last().unwrap_or_default().trim().to_owned();
    assert_eq!(
        footer, "q quit · tab procs · space presets · p pin · L logs · z freeze",
        "the stopped footer is back to the pin offer: {footer:?}"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The logging dialog: `d` opens the ring's tail as a NEAR-FULL
/// centered LIVE overlay — the fixed pane retired, so the bare screen
/// carries no diary at all until the key. The modal is the ring's only
/// render site, so lines that land while it is UP appear without a
/// reopen: the proof rides a `p` pin started right before the `d` —
/// the daemon's summon walk outlasts the keystroke, so `pinned
/// (preset …)` must surface in the open glass. The toggle law holds:
/// the second `d` closes, Esc closes, `q` is swallowed while it is up
/// and quits only behind the close — and the world keeps spinning: the
/// strip's alive facts ride the same pin while the glass is up.
#[test]
fn the_d_key_opens_the_live_log_modal_and_toggles_it_shut() {
    let dir = temp_dir("log-modal");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // The bare window: monitor pane + footer, NO diary anywhere — the
    // fixed pane retired.
    wait_until(&captured, &["api · alive", "q quit"]);
    let bare = screen_text(&captured);
    assert!(
        !bare.contains("logging (capacity"),
        "the bare screen carries no diary: {bare:?}"
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // The pin over the RUNNING attempt is a pure REGISTRATION (the
    // birth law raised api at boot) — no daemon walk, no dialog: the
    // footer flips to the unpin word straight away. `L` opens the
    // glass right behind it.
    writer.write_all(b"p").expect("type p into the window");
    wait_line(&captured, "p unpin");
    writer.write_all(b"L").expect("type L into the window");
    wait_until(&captured, &[" logging (capacity ", "the logging window"]);

    // A modal owns the keyboard: `q` waits behind the close — the
    // window must neither quit nor drop the glass.
    writer.write_all(b"q").expect("type q into the modal");
    std::thread::sleep(Duration::from_millis(300));
    let swallowed = screen_text(&captured);
    assert!(
        swallowed.contains(" logging (capacity "),
        "the modal swallows q — it stays up: {swallowed:?}"
    );
    assert!(
        child.try_wait().expect("probe the window").is_none(),
        "the window must not quit behind a modal"
    );

    // The picker's toggle is swallowed too: `space` must not close the
    // diary — the diary is not the picker, and a modal owns the
    // keyboard.
    writer.write_all(b" ").expect("type space into the modal");
    std::thread::sleep(Duration::from_millis(150));
    let space_kept = screen_text(&captured);
    assert!(
        space_kept.contains(" logging (capacity "),
        "space is swallowed while the diary is up: {space_kept:?}"
    );

    // The toggle closes its own modal: the diary leaves the glass.
    // And the strip — under the glass until now — speaks the pin's
    // settle: the walk landed while the glass was up.
    writer.write_all(b"L").expect("type L to close the diary");
    std::thread::sleep(Duration::from_millis(150));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("logging (capacity"),
        "the second d closed the diary: {closed:?}"
    );
    assert!(
        closed.contains("api · stopped"),
        "the strip rode the same lifecycle, revealed: {closed:?}"
    );

    // Esc closes too: `d` opens, Esc shuts.
    writer.write_all(b"L").expect("type L to reopen the diary");
    wait_until(&captured, &[" logging (capacity "]);
    writer.write_all(b"\x1b").expect("type Esc into the window");
    std::thread::sleep(Duration::from_millis(150));
    let esc_closed = screen_text(&captured);
    assert!(
        !esc_closed.contains("logging (capacity"),
        "Esc closed the diary: {esc_closed:?}"
    );

    // `q` behind the close quits clean.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The diary's scrollback: the log modal's seat is END-ANCHORED
/// — scrolling up detaches the window from the live tail and the
/// content HOLDS while new lines land (the pin), `G` releases it and
/// the tail returns, the wheel is the diary's while the glass is up,
/// and the title names the distance from home (`· ↑N`). The overflow
/// gate makes the arithmetic self-verifying: the test may not detach
/// until the OLDEST diary line (`the daemon answers …`) has fallen
/// out of the live glass, because with fewer rows than the glass
/// there is nothing to scroll. The detached proof rides a pin of the
/// OTHER process (`web` — its `turned` lines are text-distinct from
/// `api`'s): while the window sits on `api`'s oldest rows, `web`'s
/// summon walk must NOT push in; `G` must surface it.
#[test]
fn the_diary_scrolls_back_and_g_returns_to_the_live_tail() {
    let dir = temp_dir("diary-scroll");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // DEBUG capture: every lifecycle transition speaks a `turned` line
    // into the ring — the scroll testbed's content.
    pin_alive(&dir, &socket, "api");
    pin_alive(&dir, &socket, "web");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[("RUST_LOG", "necroproc=debug")]);

    wait_until(&captured, &["api · alive", "q quit"]);
    // The birth law raised web too: REGISTER its pin now so the walk
    // pinned to the other process below is the unpin's real kill walk.
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_modal(&mut writer, &captured);

    // External control verbs (the window logs nothing for them but the
    // transitions): each half-cycle is gated on the DAEMON'S OWN truth
    // (the wire snapshot — the strip is under the glass since the horde row's
    // horde row, and diary lines are cumulative, so neither can gate a
    // cycle) plus the glass surfacing the DEBUG `turned` line, which
    // proves the render path per cycle. Each cycle fattens the diary
    // by four ONE-row `turned` lines (rising/alive/stopping/stopped —
    // the compact prefix leaves them whole), so three cycles on top of
    // the eleven startup rows clear the glass's nineteen.
    let verb = |verb: &str, name: &str| {
        std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
            .args([verb, name])
            .current_dir(&dir)
            .env_clear()
            .env("HOME", &dir)
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("run the control verb")
    };
    // The birth law raised web too: REGISTER its pin now so the walk
    // pinned to the other process below is the unpin's real kill walk.
    let arm_web = verb("pin", "web");
    assert!(
        arm_web.status.success(),
        "the web pin registers: {}",
        String::from_utf8_lossy(&arm_web.stderr)
    );
    for cycle in 0..3 {
        let pin = verb("pin", "api");
        assert!(
            pin.status.success(),
            "the pin verb succeeds: {}",
            String::from_utf8_lossy(&pin.stderr)
        );
        wait_process(&socket, "api", |row| row["state"] == "alive");
        // CYCLE 1's pin is a pure REGISTRATION (api rose at boot — the
        // birth law; no transition, and the boot's `turned alive` line
        // predates the TUI's ring). Cycles 2-3 raise fresh from
        // banished — their `turned alive` lines are new ring content.
        if cycle > 0 {
            wait_until(&captured, &["turned alive"]);
        }
        let unpin = verb("unpin", "api");
        assert!(
            unpin.status.success(),
            "the unpin verb succeeds: {}",
            String::from_utf8_lossy(&unpin.stderr)
        );
        wait_process(&socket, "api", |row| row["state"] == "banished");
        wait_until(&captured, &["turned stopped"]);
    }

    // The overflow gate: the oldest line has fallen out of the LIVE
    // glass — the diary now holds more rows than the window shows.
    wait_until_gone(&captured, "the daemon answers ");

    // To the top: pages clamp at the oldest retained row, and the
    // title names the retained depth.
    for _ in 0..5 {
        writer
            .write_all(b"\x1b[5~")
            .expect("type PageUp into the modal");
        std::thread::sleep(Duration::from_millis(40));
    }
    wait_until(&captured, &["the daemon answers ", "· ↑"]);

    // THE UNPIN: a kill walk on the other process lands in the ring
    // BELOW the detached window — the oldest line holds its seat and
    // the new lines do not push in. The strip cannot vouch for `web`
    // (it is not the chosen process), so the verb's own success plus
    // a breath stands in for the landing; the proof completes after
    // `G`, where the waited-for line retroactively dates the landing.
    let unpin_web = verb("unpin", "web");
    assert!(
        unpin_web.status.success(),
        "the web unpin succeeds: {}",
        String::from_utf8_lossy(&unpin_web.stderr)
    );
    std::thread::sleep(Duration::from_millis(500));
    let held = screen_text(&captured);
    assert!(
        held.contains("the daemon answers "),
        "the window's content stood still: {held:?}"
    );
    assert!(
        !held.contains("web turned stopping"),
        "the landing did not push into the glass: {held:?}"
    );

    // `G` releases the seat: the tail returns and `web`'s walk
    // surfaces without a reopen.
    writer.write_all(b"G").expect("type G into the modal");
    wait_until(&captured, &["web turned stopped"]);
    let live_again = screen_text(&captured);
    assert!(
        !live_again.contains("· ↑"),
        "the released seat wears no marker: {live_again:?}"
    );

    // The wheel is the diary's while the glass is up: two up-notches
    // = six rows out, the title says so; two down-notches return to
    // the live tail and the marker leaves with the seat.
    wheel(&mut writer, 2, true);
    wait_until(&captured, &["· ↑6"]);
    wheel(&mut writer, 2, false);
    wait_until_gone(&captured, "· ↑");

    // The toggle still closes its own modal; `q` behind the close
    // quits clean.
    writer.write_all(b"L").expect("type L to close the diary");
    std::thread::sleep(Duration::from_millis(150));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("logging (capacity"),
        "the second d closed the diary: {closed:?}"
    );
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The dir's config, extended with the wheel testbed: one process,
/// `monk`, whose default preset chants THIRTY numbered verses
/// (`verse 10`..`verse 39`, two digits so no needle prefixes another)
/// and then sleeps. `server.*` preserved — the harness lesson.
fn extend_with_monk(config: &Path, socket: &Path) {
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: monk\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"for i in $(seq 10 39); do echo verse $$i; done; sleep 60\"]\n",
            socket.display()
        ),
    )
    .expect("extend the config with the monk");
}

/// Type `notches` of wheel motion into the window: real SGR mouse
/// sequences (`ESC[<64;…M` up, `ESC[<65;…M` down), the bytes a terminal
/// sends once the window has taken the wheel over. Each notch is one
/// input event — three rows (the `WHEEL_STEP`).
fn wheel(writer: &mut impl std::io::Write, notches: usize, up: bool) {
    let byte: &[u8] = if up {
        b"\x1b[<64;40;10M"
    } else {
        b"\x1b[<65;40;10M"
    };
    for _ in 0..notches {
        writer
            .write_all(byte)
            .expect("wheel a notch into the window");
    }
}

/// THE WHEEL: the mouse wheel is the monitor pane's
/// scrollback control. The monk chants thirty verses — more than the
/// daemon's 24-row viewport holds — and sleeps, so the parser holds
/// history the pane cannot show. Up-notches walk the pane back through
/// it (part-way first, then to the spawn separator at the very
/// top), and down-notches return the live tail; the raw `?1000h`
/// proves the window took the wheel over from the terminal for its
/// lifetime.
///
/// The arithmetic this test rides: the separator plus thirty CRLF
/// verses is 31 content rows plus the cursor's empty resting row — 32
/// on a 24-row viewport — so eight rows of history sit above the live
/// window (separator + verses 10..16) and the 21-row pane (the
/// fixed pane's ten rows went to the body), anchored at the cursor's
/// bottom, opens on verses 20..39. A scrolled pane seats at the
/// window's TOP, so the partial scroll still tops on `verse 11` and
/// the full clamp still opens on the separator.
#[test]
fn the_wheel_scrolls_the_pane_back_through_the_history() {
    let dir = temp_dir("wheel");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_monk(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE PIN raises monk before the window: the pane's verses flow
    // from the opening frame.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "{}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_process(&socket, "monk", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // Startup: the chosen strip ALIVE — the chant already running (the
    // fan-out's diary lines wait behind `d`; the strip's presence
    // implies the subscriptions). The strip rides the composed top
    // rule — one row BELOW the horde panel — and the bottom rule
    // speaks the live tail.
    wait_until(&captured, &["monk · alive", "q quit", "live tail"]);
    let screen = screen_text(&captured);
    let rows = screen.lines().collect::<Vec<_>>();
    assert_eq!(rows.len(), 24, "the decode is the full screen");
    assert_eq!(
        rows[0], "1 alive",
        "the horde panel names the world: {:?}",
        rows[0]
    );
    assert!(
        rows[1].starts_with("─══ monk · alive"),
        "the strip hugs the top rule's LEFT edge: {:?}",
        rows[1]
    );
    assert!(
        rows[22].trim_end().ends_with("══ live tail ══─"),
        "the scroll state hugs the bottom rule's RIGHT edge: {:?}",
        rows[22]
    );

    // The operator summons from outside the window (the monitor test's
    // pin): thirty verses ride the already-warm subscription into the
    // parser, and the pane opens on the live tail — verses 30..39 with
    // the cursor's empty resting row at its bottom.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_until(&captured, &["monk · alive", "verse 39"]);
    // The verse stream ENDS at 39 (the child sleeps after the seq) —
    // wait it out so the scroll math is deterministic against a fixed
    // history.
    std::thread::sleep(Duration::from_millis(800));

    // The wheel capture is a raw-byte fact, not a screen cell.
    assert!(
        String::from_utf8_lossy(
            &captured
                .lock()
                .expect("the capture lock cannot be poisoned")
        )
        .contains("\u{1b}[?1000h"),
        "the window must take over the mouse wheel"
    );

    // Two up-notches, six rows — a PARTIAL scroll, no clamp: the pane
    // tops on `verse 15` and the tail has left it, and the bottom rule
    // names the walk (the scroll state IS the bottom rule). The
    // geometry is the seat's: the child summoned into the holder's 20×80
    // world (the boot takeover post), so the screen holds verses
    // 21..39 and the seat walks the scrollback's tail.
    let mut writer = master.take_writer().expect("take the pty writer");
    wheel(&mut writer, 2, true);
    wait_until(&captured, &["history ↑ 6"]);
    assert!(
        !screen_text(&captured).contains("verse 39"),
        "the tail left the pane while scrolled back: {:?}",
        screen_text(&captured)
    );

    // Two more demand the full twelve and clamp there. The rule names
    // the clamp (the top row's content rides the separator count —
    // under the birth law the resize edge precedes the spawn in the
    // history, so the clamp's top row is a verse, not the spawn line).
    wheel(&mut writer, 2, true);
    wait_until(&captured, &["history ↑ 12"]);

    // Four down-notches travel the full twelve the other way: past the
    // clamp, back to the live tail — the history leaves, the newest
    // verses return, and the rule returns to its rest.
    wheel(&mut writer, 4, false);
    wait_until(&captured, &["verse 30", "verse 39", "live tail"]);
    assert!(
        !screen_text(&captured).contains("verse 10"),
        "the history left the pane at the tail: {:?}",
        screen_text(&captured)
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The deferred beat: a child that says NOTHING
/// still ticks the strip's uptime forward — `up 0s` through `up 3s` is
/// three consecutive humanize-boundary wakes with no output bytes, no
/// lifecycle events, and no keys between. The deferred-render law says
/// nothing else can advance the strip here: the only trigger left is
/// the beat itself, so a broken boundary computation (or a beat that
/// never arms) freezes the strip and this test names the freeze.
#[test]
fn the_uptime_keeps_ticking_while_the_child_says_nothing() {
    let dir = temp_dir("uptime");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // The chosen process rises from OUTSIDE the window (the monitor
    // test's pin), its opening `echo` lands once, and then: silence —
    // the child is just `/bin/sleep 30` from here on.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "api"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_until(&captured, &["api · alive", "up 0s"]);

    // Three boundary crossings, each one a wake → sync → draw round
    // trip with nothing else happening in the world.
    wait_until(&captured, &["up 2s"]);
    wait_until(&captured, &["up 3s"]);

    master
        .take_writer()
        .expect("take the pty writer")
        .write_all(b"q")
        .expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A dark daemon mid-window (the retirement law, now under the
/// deferred render): the lifecycle arm retires into its pending future
/// and the window does NOT end — no spurious exit, the diary names
/// every stream's end (lifecycle and both subscriptions), and `q`
/// still closes cleanly afterwards. An idle world has no beat armed,
/// so nothing here redraws but the wakes themselves.
#[test]
fn a_dark_daemon_quiets_the_window_without_ending_it() {
    let dir = temp_dir("dark");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["api · alive", "q quit"]);

    // The diary is the proof, and the modal is where it lives: `d`
    // opens the glass BEFORE the daemon rests, so the retirement's
    // lines must surface in the open glass — liveness, on the warn
    // path. The needles are the route fragments that fit the modal's
    // 70-column wrap deterministically (the fixed-width compact
    // prefix puts them inside the first chunk — the whole route never
    // sits on one row; that is the needle law, at the new width).
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_modal(&mut writer, &captured);
    drop(daemon);
    wait_until(
        &captured,
        // The needle law at the diary's 70-column wrap: the api line's
        // continuation row holds the route tail whole; the events line
        // splits mid-word (`…/sse/event│s ended…`), so its fragment is
        // the tail both shares.
        &["output/api ended", "ended — the daemon shut down"],
    );

    // The window survived the dark daemon — the glass comes down, and
    // `q` (swallowed while it was up) still closes the window.
    writer.write_all(b"L").expect("type L to close the diary");
    std::thread::sleep(Duration::from_millis(100));
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `tui --process` aims the pane before the picker exists:
/// the named process's strip renders — the LIST ORDER does not decide —
/// while the fan-out still subscribes to every configured process (the
/// ring names both). The un-chosen strip never reaches the screen.
#[test]
fn the_process_flag_aims_the_pane_at_the_named_process() {
    let dir = temp_dir("flag");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "web");
    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "web"], &[]);

    wait_until(&captured, &["web · alive"]);

    // The fan-out's both subscriptions are diary now — the glass names
    // them both while the strip sits on `web` alone.
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_modal(&mut writer, &captured);
    wait_until(&captured, &["monitor: subscribed", "to api", "to web"]);
    writer.write_all(b"L").expect("type L to close the diary");
    std::thread::sleep(Duration::from_millis(100));
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // The negative is the point: `web` rode the flag, so the strip the
    // list order would have picked never renders.
    let decoded = screen_text_before_exit(&captured);
    assert!(
        !decoded.contains("api · alive"), // the decoded chunk never shows the BIRTH world — alive by then
        "the default strip must not render under --process web: {decoded:?}"
    );
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A `--process` name the catalog does not hold fails the ritual —
/// before any window: a failure exit, no alt screen ever entered, and
/// the error line naming the missing process on the ordinary terminal
/// (the attach rule, one name deeper).
#[test]
fn a_process_flag_the_catalog_does_not_hold_fails_before_any_window() {
    let dir = temp_dir("ghost-flag");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "ghost"], &[]);

    wait_for_failure(&mut child);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let raw = String::from_utf8_lossy(&guard);
    assert!(
        !raw.contains("\u{1b}[?1049h"),
        "the window must never open on a failed ritual: {raw:?}"
    );
    assert!(
        raw.contains("no process named ghost is configured"),
        "the error line names the missing process: {raw:?}"
    );
    drop(master);
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The resume render (the reported mangling): a child fills its screen
/// with history, the window closes and RE-OPENS — the second session
/// replays the whole stored screen as its snapshot, and the replay must
/// be ROW-ALIGNED. The capture's bare-LF separators would stair every
/// row right by its predecessor's width inside a vt100 parser (a
/// processing terminal hides the bug behind ONLCR; the TUI's client
/// parser has none), so the server's dump carries CRLF — and this test
/// reads the rendered cells: many pane rows must START with the child's
/// line. Under the stair bug not one would.
#[test]
fn a_reopened_window_replays_the_history_row_aligned() {
    let dir = temp_dir("resume");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    // One process: 30 flushes, then silence. YAML single-quoted scalars
    // carry the shell's quotes and dollars verbatim; after `wal flush
    // ok 29` the child never writes again, so the resumed pane is a
    // PURE snapshot replay — exactly the reported failure's shape.
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: wal\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: ['-c', 'i=0; while [ $$i -lt 30 ]; do echo \"wal flush ok $$i\"; i=$((i+1)); done; sleep 30']\n",
            socket.display()
        ),
    )
    .expect("write the config");
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The operator pins, then waits for the child to finish its batch —
    // the dump carries the last line only once the screen holds it.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "wal"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let dump = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
            .args(["dump", "wal"])
            .current_dir(&dir)
            .env_clear()
            .env("HOME", &dir)
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("run the dump verb");
        if String::from_utf8_lossy(&dump.stdout).contains("wal flush ok 29") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the child never finished its 30 flushes"
        );
        std::thread::sleep(Duration::from_millis(100));
    }

    // Session one: open on the live history, close. Nothing it saw
    // matters — the point is the close/re-open cycle.
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["wal · alive"]);
    master
        .take_writer()
        .expect("take the pty writer")
        .write_all(b"q")
        .expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // Session two: the resumed window replays the whole stored screen —
    // the rows must land at column 0.
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["wal · alive"]);
    let decoded = screen_text(&captured);
    let aligned = decoded
        .lines()
        .filter(|line| line.starts_with("wal flush ok"))
        .count();
    assert!(
        aligned >= 5,
        "the resumed pane must show row-aligned history, got {aligned} aligned rows: {decoded:?}"
    );

    master
        .take_writer()
        .expect("take the pty writer")
        .write_all(b"q")
        .expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The freeze: `z` leaves the coven — alternate screen,
/// raw mode, mouse capture all handed back — and hardcopies the chosen
/// process's pane onto the real screen, framed by the separator and
/// closed with the re-entry hint. The proof has two halves: the page
/// is THERE (the alt chrome is gone from the decoded screen), and SSE
/// consumption never pauses — the monk is summoned WHILE the page is
/// out, thirty verses flow into the parser with nothing painted, and
/// the re-entering keypress (any key, riding an Enter on the cooked
/// screen) redraws the CURRENT tail, not the empty pane that was
/// dumped.
#[test]
fn the_freeze_hardcopies_the_pane_and_any_key_reenters() {
    let dir = temp_dir("freeze");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_monk(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // Startup: the chosen strip idle — the monk has not been summoned
    // yet.
    wait_until(&captured, &["monk · idle", "q quit"]);

    // `z` before the monk ever spoke: the page frames an empty pane —
    // the separator names the monk and the live seat, the hint closes
    // it, and the alternate screen's chrome is GONE (the decoded main
    // screen holds the page, not the window).
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"z").expect("type z into the window");
    wait_until(
        &captured,
        &[
            "─── monk",
            "scrollback 0/1000",
            "press any key to re-enter the coven",
        ],
    );
    let page = screen_text(&captured);
    assert!(
        !page.contains("logging (capacity"),
        "the alt screen was left: {page:?}"
    );
    assert!(
        !page.contains("q quit"),
        "the window's chrome is not on the real screen: {page:?}"
    );

    // The operator summons from OUTSIDE while the page is out: thirty
    // verses ride the warm subscription into the parser, unpainted —
    // the deferred-render gate skips every draw while the page is on
    // the real screen.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );

    // Any key re-enters — on the cooked main screen the terminal
    // line-buffers, so the keypress rides an Enter — and the redraw is
    // the CURRENT truth: verses that arrived during the dump now fill
    // the pane, and the window's chrome is back.
    writer
        .write_all(b"x\n")
        .expect("type a key into the window");
    wait_until(&captured, &["monk · alive", "z freeze", "verse 39"]);
    assert!(
        !screen_text(&captured).contains("press any key"),
        "the page is gone: {:?}",
        screen_text(&captured)
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The scroll seam, hardcopy edition (the wheel test's arithmetic):
/// thirty verses spill the daemon's 24-row viewport, and the 21-row
/// pane rides the cursor's bottom on the live tail. A live dump names
/// `scrollback 0/1000` and holds that tail; one wheel notch (three
/// rows) seats the pane off the newest rows — and the SECOND dump
/// holds that seat instead: the page hardcopies the same anchor law
/// the renderer draws, never the newest rows behind the operator's
/// back.
#[test]
fn the_freeze_hardcopies_the_scrolled_seat() {
    let dir = temp_dir("freezeseat");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_monk(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE PIN raises monk BEFORE the window: the pane opens on the
    // live tail of a running chant.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_process(&socket, "monk", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    wait_until(&captured, &["monk · alive", "q quit"]);
    wait_until(&captured, &["monk · alive", "verse 30", "verse 39"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // The live dump: the seat is the tail, and the tail is what lands
    // on the real screen.
    writer.write_all(b"z").expect("type z into the window");
    wait_until(&captured, &["scrollback 0/1000"]);
    let live_page = screen_text(&captured);
    assert!(
        live_page.contains("verse 39"),
        "the tail is the page's body: {live_page:?}"
    );
    assert!(
        !live_page.contains("verse 14"),
        "the history sat above the pane's window: {live_page:?}"
    );

    // Back into the coven, then one wheel notch: the pane re-seats at
    // the window's top — verses 18..37 (the wheel test's arithmetic,
    // at the 20-row pane: the boot geometry summons the child into
    // the holder's 20×80 world).
    writer
        .write_all(b"x\n")
        .expect("type a key into the window");
    wait_until(&captured, &["monk · alive", "z freeze"]);
    // One notch, three rows off the tail — the boot history carries
    // separator rows the old arithmetic never counted, so the seat's
    // own number (the rule names it) is the assertion, not the top
    // verse's identity.
    wheel(&mut writer, 1, true);
    wait_until(&captured, &["history ↑ 3"]);

    // The scrolled dump: the seat names itself, and the seat is what
    // lands — the live tail stayed below, out of the page.
    writer.write_all(b"z").expect("type z into the window");
    wait_until(&captured, &["scrollback 3/1000"]);
    let scrolled_page = screen_text(&captured);
    assert!(
        !scrolled_page.contains("verse 39"),
        "the tail is below the seat: {scrolled_page:?}"
    );
    assert!(
        !scrolled_page.contains("logging (capacity"),
        "still off the alt screen: {scrolled_page:?}"
    );

    // Any key re-enters a second time; the window keeps living.
    writer
        .write_all(b"x\n")
        .expect("type a key into the window");
    wait_until(&captured, &["monk · alive", "z freeze"]);

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The dir's config, extended with the picker's testbed: one process,
/// `choir`, with TWO presets — `chant` and `hum` — each echoing its own
/// opening line and sleeping. Two presets so the cursor has somewhere
/// to go; distinct openings so the chosen preset's SPAWN is provable
/// from the pane. `server.*` preserved — the harness lesson.
fn extend_with_choir(config: &Path, socket: &Path) {
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: choir\n\
             \x20   presets:\n\
             \x20     - name: chant\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo chant-begin; sleep 60\"]\n\
             \x20     - name: hum\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo hum-begin; sleep 60\"]\n",
            socket.display()
        ),
    )
    .expect("extend the config with the choir");
}

/// The forest: api depends on postgres — the pin family's tree dialog
/// needs a closure to nest. API's pre-spawn hook sleeps two seconds,
/// so the walk (and the dialog's live window) outlasts the test's own
/// poll by a wide margin — the closure rises in the first moments
/// (postgres's pid lands while the dialog lives) and the receipt
/// waits on api's liturgy. A no-check raise concludes within
/// milliseconds and nothing would be catchable.
fn extend_with_forest(config: &Path, socket: &Path) {
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: api\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo api-ready; sleep 30\"]\n\
             \x20       depends_on: [postgres]\n\
             \x20       pre_spawn:\n\
             \x20         - cmd: /bin/sh\n\
             \x20           args: [-c, \"sleep 2\"]\n\
             \x20 - name: postgres\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo pg-ready; sleep 30\"]\n",
            socket.display()
        ),
    )
    .expect("extend the config with the forest");
}

/// The dropdown (Tab — the `o` alias retired): a centered modal
/// over the horde vocabulary — the theme's state icon, the pin glyph,
/// the active preset — whose Enter switches the monitored process. The switch is LOCAL
/// (the fan-out law): web's parser has been warm since boot, so the
/// pane re-points with no new subscription, and the OUTPUT the old
/// pane carried leaves the screen in the same breath. The cursor opens
/// on the monitored process; Esc closes; `q` (which a modal swallows)
/// works again after — that is the close's proof.
#[test]
fn the_tab_dropdown_toggles_and_switches_the_monitored_process() {
    let dir = temp_dir("dropdown");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // Startup: both parsers warm from t=0 (their diary lines wait
    // behind `d`; the strip's presence implies the fan-out), the
    // default strip on api (the list order's first) — IDLE (the lazy
    // law).
    wait_until(&captured, &["api · idle", "q quit"]);

    // The operator summons api from OUTSIDE the window — its opening
    // line rides the warm subscription into the pane.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "api"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_until(&captured, &["api · alive", "api-ready"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // The retired `o` alias maps to NOTHING: a modal must not open
    // (the negative gates the Tab proof below — an `o` that still
    // worked would make this a pass even if Tab were broken).
    writer
        .write_all(b"o")
        .expect("type the retired o into the window");
    std::thread::sleep(Duration::from_millis(100));
    let retired = screen_text(&captured);
    assert!(
        !retired.contains("processes · api"),
        "the o alias is retired — no modal may open: {retired:?}"
    );

    // Tab opens the dropdown: the server-sorted list, the cursor on the
    // monitored api — the horde vocabulary in the ASCII glyph column
    // (`+` alive, `*` pin; NO emoji — the glyph table speaks every
    // pictogram), api's pin marker and preset fact riding — and web
    // IDLE beside it (nothing ever claimed it).
    writer.write_all(b"\t").expect("Tab opens the dropdown");
    wait_until(
        &captured,
        &["processes · api", "> + api * · preset default", ". web"],
    );

    // Down to web, Enter: the strip flips and the pane RE-POINTS — the
    // api output is gone in the same breath (a switch is a re-render
    // from another warm parser, not a re-subscribe; the monitor E2E
    // already proved the fan-out's one-subscription law). Web speaks
    // its idle fact — nothing ever claimed it.
    writer.write_all(b"\x1b[B").expect("arrow down to web");
    writer.write_all(b"\r").expect("Enter on web");
    wait_until(&captured, &["web · idle"]);

    // The negative is the point: the pane no longer carries api's
    // output. (The strip needle above gates the frame; this decode
    // reads the CURRENT glass.)
    let switched = screen_text(&captured);
    assert!(
        !switched.contains("api-ready"),
        "the pane must re-point away from api: {switched:?}"
    );

    // Switch back — the dropdown opens ON the monitored web this time,
    // and the arrows are a CAROUSEL: one Down (past the last row)
    // WRAPS to api, Enter lands there. api's screen is STILL there,
    // output and all, straight from the parser that never stopped
    // eating.
    writer.write_all(b"\t").expect("Tab opens the dropdown");
    wait_until(&captured, &["processes · web"]);
    writer
        .write_all(b"\x1b[B")
        .expect("arrow Down wraps to api");
    writer.write_all(b"\r").expect("Enter on api");
    wait_until(&captured, &["api · alive", "api-ready"]);

    // Tab opens, Tab TOGGLES it closed — the same key both ways — and
    // `q` (swallowed while a modal is up) closes the WINDOW only after
    // the close, which is the close's proof. The write before `q` must
    // be consumed ALONE: a `q` racing the previous byte lands in the
    // same read buffer and merges (the modal's catch-all then swallows
    // the pair — the same line-riding lesson the freeze page taught
    // the harness).
    writer.write_all(b"\t").expect("Tab opens the dropdown");
    wait_until(&captured, &["processes · api"]);
    writer.write_all(b"\t").expect("Tab closes the dropdown");
    std::thread::sleep(Duration::from_millis(100));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("processes · api"),
        "Tab closed the dropdown: {closed:?}"
    );
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // The glyph THEME rides the same layer chain the CLI speaks (flag >
    // env > config > ASCII): a second window under
    // `NECROPROC_GLYPHS=nerd-font` opens the same dropdown in the Nerd
    // column — the thumbtack pin, the heart_pulse alive icon — proof
    // the modal's pictograms come from the theme, not literals.
    let Window {
        child: mut nerd_child,
        captured: nerd_captured,
        master: nerd_master,
        reader_thread: nerd_reader,
    } = spawn_tui(&dir, &[], &[("NECROPROC_GLYPHS", "nerd-font")]);
    // api is still pinned from the first half — the strip speaks alive.
    wait_until(&nerd_captured, &["api · alive"]);
    let mut nerd_writer = nerd_master.take_writer().expect("take the pty writer");
    nerd_writer
        .write_all(b"\t")
        .expect("Tab opens the dropdown");
    // The heart_pulse glyph carries TWO trailing blanks (the palette's
    // double-width law), so the needle stops at the glyph itself.
    wait_until(&nerd_captured, &["processes · api", "> \u{f21e}"]);
    nerd_writer
        .write_all(b"\t")
        .expect("Tab closes the dropdown");
    nerd_writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut nerd_child, &nerd_captured);
    nerd_reader
        .join()
        .expect("the reader thread survives the run");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The dropdown is LIVE: a death driven from OUTSIDE the window — the
/// modal owns every keypress, so the corpse is signalled straight
/// from the suite — repaints the STILL-OPEN chooser: api's state icon
/// flips `+` → `x` under an unmoved cursor, with no close and no
/// reopen (no key was sent between the open and the proof, and the
/// modal title still riding the glass is the no-close's evidence).
/// The name anchor is the point: the icon moves, the selection does
/// not.
#[test]
fn a_death_outside_the_window_repaints_the_still_open_dropdown() {
    let dir = temp_dir("dropdown-live");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    pin_alive(&dir, &socket, "web");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);
    wait_until(&captured, &["api · alive", "q quit"]);

    // The operator summons api from OUTSIDE the window — the suite's
    // CLI speaks the pin, the pane rides the warm subscription.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "api"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_until(&captured, &["api · alive", "api-ready"]);

    // The pid comes off the strip — the client's own truth, carried by
    // the wire — and is the handle the kill needs (the modal will own
    // the keyboard; the death cannot be typed into the window).
    let screen = screen_text(&captured);
    let strip = screen
        .lines()
        .find(|line| line.contains("api · alive"))
        .expect("the alive strip names the process");
    let pid: String = strip
        .split("pid ")
        .nth(1)
        .expect("the strip carries the pid")
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    assert!(!pid.is_empty(), "a pid to kill: {strip:?}");

    let mut writer = master.take_writer().expect("take the pty writer");

    // Tab opens the dropdown on the monitored api: the alive icon
    // under the cursor — the frame the death will flip.
    writer.write_all(b"\t").expect("Tab opens the dropdown");
    wait_until(
        &captured,
        &["processes · api", "> + api * · preset default"],
    );

    // THE DEATH, from outside: a SIGTERM straight from the suite.
    std::process::Command::new("kill")
        .args(["-TERM", &pid])
        .output()
        .expect("signal the corpse");

    // The STILL-OPEN chooser repaints the truth: the icon flips under
    // an unmoved cursor, the pin glyph and preset fact riding (the
    // pin survives a crash). No close, no reopen — no key was sent.
    wait_until(
        &captured,
        &["processes · api", "> x api * · preset default"],
    );
    let live = screen_text(&captured);
    assert!(
        live.contains("+ web"),
        "the rest of the list survives beside the flip (web alive — the birth law): {live:?}"
    );

    // Esc closes; `q` quits — the window's farewell.
    writer.write_all(b"\x1b").expect("Esc closes the dropdown");
    std::thread::sleep(Duration::from_millis(100));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("processes · api"),
        "Esc closed the dropdown: {closed:?}"
    );
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The remap, whole: the picker (`space`, a toggle) and the
/// state-adaptive `p` (pin when unpinned, unpin when pinned). Choosing
/// a preset in the picker issues `POST /pin {names, preset}` — the pin
/// API IS the preset-selection API — so the monitored process
/// summons with THE chosen preset's instruction; `p` on the pinned
/// process releases the pin (the unpin latch: nothing else holds it, so
/// it stops); `p` on the unpinned process pins the default-pin preset
/// again. A refusal — `r` on a never-summoned process, the map's one
/// reachable refusal — speaks in the footer (the themed error) until
/// the next keypress acknowledges it.
#[test]
fn the_picker_pins_the_chosen_preset_and_the_keys_pin_and_unpin() {
    let dir = temp_dir("picker");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_choir(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    wait_until(&captured, &["choir · idle"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // `r` on the never-summoned choir: the daemon refuses (no handle,
    // nothing to restart) and the refusal SPEAKS in the footer, in
    // red — the streamed walk's verdict verbatim (the failure frame's
    // reason, no route or status prose around it). The strip is
    // untouched. The footer-specific proof matters: the ring's WARN
    // line below carries the same words forever, so the needle alone
    // could pass on the ring's copy — `wait_footer` reads only the
    // decode's LAST row. The note is a carousel: the prose is long
    // against a 78-cell window, so it WALKS — the head fragment rides
    // the whole first cycle (phase-robust, never an exact offset), and
    // the TAIL — clamped away in the old static world — surfaces when
    // the walk reaches the end.
    writer.write_all(b"r").expect("type r into the window");
    wait_footer(&captured, "choir has never been started —");
    // The walk's proof: the tail the row once lost now has its day.
    wait_footer(&captured, "pin it first");

    // `space` opens the picker — and the keypress acknowledges the
    // note (the controls are back in the footer). No active preset yet
    // (the choir is unselected), so the cursor opens on the first,
    // `chant`.
    writer.write_all(b" ").expect("type space into the window");
    wait_until(&captured, &["presets · choir", "q quit"]);
    let modal = screen_text(&captured);
    // The acknowledgement is a footer fact: the ring's WARN copy keeps
    // the refusal's words forever (that is its job), so the last row —
    // the footer's — is where the controls must be back.
    let footer = modal.lines().last().unwrap_or_default().trim();
    assert!(
        footer.starts_with("q quit"),
        "the keypress acknowledged the refusal — controls in the footer: {modal:?}"
    );
    assert!(
        modal.contains("chant") && modal.contains("hum"),
        "the catalog lists both presets: {modal:?}"
    );

    // `space` TOGGLES: the second press closes its own modal (the
    // footer's controls are back, the list is gone); the third reopens
    // it for the actual choosing.
    writer
        .write_all(b" ")
        .expect("second space closes the picker");
    std::thread::sleep(Duration::from_millis(100));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("presets · choir"),
        "the second space closed the picker: {closed:?}"
    );
    writer
        .write_all(b" ")
        .expect("third space reopens the picker");
    wait_until(&captured, &["presets · choir"]);

    // Down to `hum`, Enter: the pin RESOLVES to the chosen preset —
    // the choir summons with hum's instruction, and its opening line
    // rides the warm subscription into the pane. The streamed walk
    // rises the dialog first; Esc retires it (aborts nothing — the
    // needles are the walk's own conclusion).
    writer.write_all(b"\x1b[B").expect("arrow down to hum");
    writer.write_all(b"\r").expect("Enter on hum");
    wait_line(&captured, "pin · choir");
    // THE WALK'S CONCLUSION, on the wire, BEFORE the retire: the
    // receipt event rides a beat behind the state flip, and an Esc
    // that beats it sees the receipt RE-RISE the dialog (the late
    // `p` below would land in the still-open modal).
    wait_process(&socket, "choir", |row| row["state"] == "alive");
    std::thread::sleep(Duration::from_millis(200));
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "pin · choir");
    wait_until(&captured, &["choir · alive", "· preset hum", "hum-begin"]);

    // `p` on the pinned choir: the unpin leg. Nothing else holds the
    // choir, so the latch lets it die — the strip speaks the
    // banishment. The kill owned the ending, and its banner
    // lands in the pane below the hum attempt's own stream — the
    // daemon speaks the death edge even for the banishment.
    writer.write_all(b"p").expect("type p into the window");
    wait_until(&captured, &["choir · stopped"]);
    wait_until(&captured, &["stopped #1 (unpin)"]);
    let stopped = screen_text(&captured);
    // The phrase targets the BANNER (`hum · stopped …` — the death
    // edge speaks the preset the dying attempt ran under), not
    // any bare occurrence of the words — a summary seat above the
    // pane may legitimately speak them too.
    match (
        stopped.find("hum-begin"),
        stopped.find("hum · stopped #1 (unpin)"),
    ) {
        (Some(out), Some(banner)) => assert!(
            out < banner,
            "the death banner lands below the child's stream: {stopped:?}"
        ),
        _ => panic!("the pane lost its story: {stopped:?}"),
    }

    // `p` on the now-unpinned choir: the pin leg — the default-pin
    // preset (first in the list, `chant`, no modal): a fresh summon
    // speaks chant's opening line. The dialog rises with the walk;
    // Esc retires it before `q` (a modal owns the keyboard — `q`
    // waits behind it).
    writer.write_all(b"p").expect("type p into the window");
    wait_line(&captured, "pin · choir");
    // Same law: the wire's conclusion seats the receipt BEFORE the
    // Esc — nothing follows to re-rise the dialog over the `q`.
    wait_process(&socket, "choir", |row| row["state"] == "alive");
    std::thread::sleep(Duration::from_millis(200));
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "pin · choir");
    wait_until(
        &captured,
        &["choir · alive", "· preset chant", "chant-begin"],
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The restart verb `r`: the corrective rite — the in-place bounce.
/// The alive attempt retires, a fresh one rises in the same handle. The
/// pane is the SERVER screen's mirror (the persistence rule: the
/// screen is never reset across attempts — the separators mark the
/// boundaries IN a continuous history), so the fresh banner lands BELOW
/// the old attempt's words, never instead of them: a client that wiped
/// its grid at the separator would desync from the snapshot replays
/// and the same-history scrollback the daemon holds. The strip speaks
/// the attempt number; the pane speaks the whole story. A modal
/// swallows the key.
#[test]
fn the_r_key_bounces_the_chosen_process() {
    let dir = temp_dir("restart");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    wait_until(&captured, &["api · idle"]);

    // The operator summons api from OUTSIDE the window: the FIRST
    // attempt's separator rides the warm subscription — this is also
    // the baseline the bounce must retire.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "api"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_until(&captured, &["api · alive", "spawn #1 (spawn)", "api-ready"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // A modal owns the keyboard: `r` inside the dropdown does NOTHING
    // — the modal stays up, the daemon is never asked, the strip keeps
    // its alive facts.
    writer.write_all(b"\t").expect("Tab opens the dropdown");
    wait_until(&captured, &["processes · api"]);
    writer.write_all(b"r").expect("type r into the modal");
    std::thread::sleep(Duration::from_millis(150));
    let swallowed = screen_text(&captured);
    assert!(
        swallowed.contains("processes · api"),
        "the modal swallows r — it stays up: {swallowed:?}"
    );
    assert!(
        swallowed.contains("api · alive") && !swallowed.contains("attempt #"),
        "no restart slipped past the modal: {swallowed:?}"
    );
    writer.write_all(b"\t").expect("Tab closes the dropdown");
    std::thread::sleep(Duration::from_millis(150));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("processes · api"),
        "the toggle closed the dropdown: {closed:?}"
    );

    // THE BOUNCE: `r` on the alive api. The old attempt retires, the
    // fresh one rises in the same handle — the strip counts the
    // attempt, the pane opens on the new separator, and the FIRST
    // attempt's words are gone in the same breath.
    writer.write_all(b"r").expect("type r into the window");
    // THE DIALOG: rises at `validated` — the rite's target as a flat
    // row, the throbber riding the border while the rite runs. Esc
    // mid-walk is the whole gesture: the glass closes and aborts
    // nothing — the needles below are the walk's own conclusion,
    // reached without the dialog.
    let _title = wait_line(&captured, "restart · api");
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "restart · api");
    wait_until(
        &captured,
        &[
            "api · alive",
            "attempt #2",
            "spawn #2 (manual-restart)",
            "api-ready",
        ],
    );
    let bounced = screen_text(&captured);
    assert!(
        bounced.contains("spawn #1 (spawn)"),
        "the pane mirrors the server screen — attempt 1's words persist: {bounced:?}"
    );
    assert_eq!(
        bounced.matches("api-ready").count(),
        2,
        "both attempts speak in one continuous history: {bounced:?}"
    );

    // The key is repeatable, not a one-shot: the second bounce climbs
    // the counter and retires attempt 2's screen the same way. The
    // third opening line lands a beat behind its separator (the child
    // must speak), so the ECHO COUNT is the needle — a separator can
    // render while its attempt's words are still in flight. The
    // dialog rises again with the verb; Esc retires it first.
    writer.write_all(b"r").expect("type r again");
    wait_line(&captured, "restart · api");
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until(&captured, &["attempt #3", "spawn #3 (manual-restart)"]);
    let start = Instant::now();
    let twice = loop {
        let screen = screen_text(&captured);
        if screen.matches("api-ready").count() == 3 {
            break screen;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the third attempt's opening line never rendered — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(
        twice.contains("spawn #1 (spawn)") && twice.contains("spawn #2 (manual-restart)"),
        "three attempts, one continuous pane — nothing ever wiped: {twice:?}"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The other half: the revive. The operator kills the child
/// OUTSIDE the window (the pid read off the strip — the wire-carried
/// facts at work), the daemon lands the corpse in Crashed, and `r`
/// revives it IN PLACE — `spawn #2 (revive)` lands in the SAME
/// continuous history, the corpse's screen intact above it: the
/// persistence rule keeps the pane the server screen's mirror.
#[test]
fn the_r_key_revives_a_crashed_process() {
    let dir = temp_dir("revive");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    wait_until(&captured, &["api · idle"]);

    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "api"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_until(&captured, &["api · alive", "spawn #1 (spawn)", "api-ready"]);

    // The pid comes off the strip — the client's own truth, carried by
    // the wire), is the handle the kill needs.
    let screen = screen_text(&captured);
    let strip = screen
        .lines()
        .find(|line| line.contains("api · alive"))
        .expect("the alive strip names the process");
    let pid: String = strip
        .split("pid ")
        .nth(1)
        .expect("the alive strip carries the pid")
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    assert!(!pid.is_empty(), "a pid to kill: {strip:?}");
    std::process::Command::new("kill")
        .args(["-TERM", &pid])
        .output()
        .expect("signal the child");
    wait_until(&captured, &["api · crashed"]);
    // The death poll speaks the ending into the same pane — the
    // state event lands a beat before the banner (state first, then the
    // pump drains and the banner feeds), so the banner waits its own gate.
    wait_until(&captured, &["crashed #1 (killed by signal)"]);

    // `r` on the corpse: the revive — same handle, fresh attempt. The
    // dialog rises at `validated` (the corpse its flat row); Esc
    // mid-rite retires the glass and aborts nothing — the needles are
    // the rite's own conclusion.
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"r").expect("type r into the window");
    wait_line(&captured, "restart · api");
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "restart · api");
    wait_until(
        &captured,
        &[
            "api · alive",
            "attempt #2",
            "spawn #2 (revive)",
            "crashed #1 (killed by signal)",
            "api-ready",
        ],
    );
    let revived = screen_text(&captured);
    assert!(
        revived.contains("spawn #1 (spawn)"),
        "the corpse's screen persists — the mirror never wipes: {revived:?}"
    );
    assert_eq!(
        revived.matches("api-ready").count(),
        2,
        "corpse and revival speak in one history: {revived:?}"
    );
    // The daemon speaks BOTH edges of attempt #1 and the raise edge of
    // #2 — one continuous history, in that order. (The phrases target
    // the daemon LINES, not any bare occurrence — a summary seat above
    // the pane may legitimately speak the same words.)
    match (
        revived.find("spawn #1 (spawn)"),
        revived.find("default · crashed #1 (killed by signal)"),
        revived.find("spawn #2 (revive)"),
    ) {
        (Some(a), Some(b), Some(c)) => assert!(
            a < b && b < c,
            "raise, death, revive — the daemon speaks both edges, in order: {revived:?}"
        ),
        _ => panic!("the pane lost a daemon line: {revived:?}"),
    }

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `GET /processes` — the snapshot for facts OUTSIDE the window: the
/// batch rite's census counts the UNCHOSEN process's state, whose
/// strip never renders, so the E2E needs the wire's own truth.
/// A raw POST over the socket — the config verbs' acknowledge in the
/// integration tests.
fn http_post(socket: &Path, route: &str) {
    let mut stream =
        std::os::unix::net::UnixStream::connect(socket).expect("connect to the daemon socket");
    stream
        .write_all(
            format!("POST {route} HTTP/1.1\r\nHost: necroproc\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .expect("write the request");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set a read timeout");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read the response");
    let text = String::from_utf8_lossy(&raw).into_owned();
    assert!(text.contains(" 200 "), "the POST landed: {text}");
}

/// The raw GET's body — the pending poll's input.
fn http_get_body(socket: &Path, route: &str) -> String {
    let mut stream =
        std::os::unix::net::UnixStream::connect(socket).expect("connect to the daemon socket");
    stream
        .write_all(
            format!("GET {route} HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .expect("write the request");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set a read timeout");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read the response");
    String::from_utf8_lossy(&raw)
        .split_once("\r\n\r\n")
        .expect("HTTP response has a header/body split")
        .1
        .to_owned()
}

fn processes_json(socket: &Path) -> serde_json::Value {
    let mut stream =
        std::os::unix::net::UnixStream::connect(socket).expect("connect to the daemon socket");
    stream
        .write_all(b"GET /processes HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n")
        .expect("write the request");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set a read timeout");
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("read the response");
    let text = String::from_utf8_lossy(&raw);
    let body = text
        .split_once("\r\n\r\n")
        .expect("HTTP response has a header/body split")
        .1;
    serde_json::from_str(body).expect("the snapshot parses")
}

/// Poll the snapshot until `name` satisfies `predicate`.
/// The harness plays operator: the pin verb from the dir (the CLI's
/// cwd discovery), waited to alive on the wire.
fn pin_alive(dir: &Path, socket: &Path, name: &str) {
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", name])
        .current_dir(dir)
        .env_clear()
        .env("HOME", dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_process(socket, name, |row| row["state"] == "alive");
}

fn wait_process(socket: &Path, name: &str, predicate: impl Fn(&serde_json::Value) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut last = serde_json::Value::Null;
    while Instant::now() < deadline {
        let snapshot = processes_json(socket);
        last = snapshot.clone();
        let row = snapshot["processes"]
            .as_array()
            .expect("processes array")
            .iter()
            .find(|row| row["name"] == name);
        if row.is_some_and(&predicate) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{name} never satisfied the predicate; last snapshot: {last}");
}

/// The batch rite: `R` is GLOBAL — the chosen process stays
/// alive while an UNCHOSEN corpse walks — and the horde panel (the
/// topmost row) speaks the `1 crashed` bucket only while corpses
/// exist. The footer's `R batch` advertisement yields to the budget
/// when the alive chosen already spends cells on `r restart` — the
/// verb stays mapped regardless (an unadvertised verb still walks).
/// On a healthy world the key still fires; the daemon's 409 speaks
/// in the footer (the carousel feeds on exactly this refusal).
#[test]
fn the_r_key_walks_an_unchosen_corpse_and_the_refusal_speaks() {
    let dir = temp_dir("batch-restart");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["api · idle", "q quit"]);

    // The healthy world: no census on the top rule, no batch leg in
    // the footer.
    let healthy = screen_text(&captured);
    assert!(
        healthy.contains("api · idle"),
        "the chosen strip: {healthy:?}"
    );
    assert!(
        !healthy.contains("crashed"),
        "a healthy world spends no cells on the census: {healthy:?}"
    );
    assert!(
        !healthy.contains("R batch"),
        "no census, no batch leg: {healthy:?}"
    );

    // `R` fires anyway (mapped, just unadvertised): the daemon refuses
    // and the footer note speaks the refusal verbatim. The
    // note is a carousel — the prose is 89 cells against a 78-cell
    // window, so it WALKS: the mid fragment rides the whole first
    // cycle (phase-robust, never an exact offset), and the tail the
    // old static clamp never showed surfaces at the walk's end.
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"R").expect("type R into the window");
    wait_footer(
        &captured,
        "/processes/restart-crashed (409): nothing is crashed",
    );
    wait_footer(&captured, "no walk to kick");
    // A keypress acknowledges the note away (the footer's law) — the
    // whole-cycle needle leaves with it: the walk may already have
    // scrolled the head off, so only a fragment visible at EVERY
    // phase proves the note is gone rather than merely out of seat.
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "nothing is crashed");

    // The corpse: web pinned from OUTSIDE the window, then killed by
    // signal. The strip cannot vouch for web — it is not the chosen
    // process — so the wire snapshot gates each step.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "web"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_process(&socket, "web", |row| row["state"] == "alive");
    let web_pid = processes_json(&socket)["processes"]
        .as_array()
        .expect("processes array")
        .iter()
        .find(|row| row["name"] == "web")
        .expect("web on the wire")["pid"]
        .as_u64()
        .expect("alive pid");
    necroproc::util::signal::signal_group(web_pid as u32, libc::SIGKILL);
    wait_process(&socket, "web", |row| row["state"].is_object());

    // THE HORDE SUMMARY: the topmost row speaks the whole
    // world — `1 crashed · 1 idle`, the buckets above the title —
    // while the CHOSEN strip stays bare: the crashed report lives in
    // the panel, not on the rule. The footer offers the batch leg (an
    // idle chosen frees the cells; the leg fits at 80).
    wait_until(&captured, &["1 crashed"]);
    let census = screen_text(&captured);
    let panel = census
        .lines()
        .find(|line| line.contains("1 crashed"))
        .expect("the horde panel renders");
    assert!(
        panel.contains("1 crashed · 1 idle"),
        "the panel names every bucket: {panel:?}"
    );
    let rule = census
        .lines()
        .find(|line| line.contains("api · idle"))
        .expect("the chosen rule renders");
    assert!(
        !rule.contains("crashed"),
        "the strip stays bare — the report lives in the panel: {rule:?}"
    );
    assert!(
        census.contains("p pin · R batch · L logs"),
        "the batch leg rides the footer: {census:?}"
    );

    // `R`: the batch walks the corpse back — the receipt in the diary,
    // then the bucket empties and the leg leaves. Only the daemon
    // could have flipped web; the window never aimed at it. The
    // dialog rises GLOBAL like the verb — the unchosen corpse is its
    // row; Esc retires it (the wire waits below are the walks' own
    // conclusion).
    writer.write_all(b"R").expect("type R into the window");
    wait_line(&captured, "batch restart · web");
    writer.write_all(b"\x1b").expect("tap escape");
    wait_process(&socket, "web", |row| row["state"] == "alive");
    wait_until_gone(&captured, "1 crashed");
    let settled = screen_text(&captured);
    assert!(
        settled.contains("api · idle") && !settled.contains("crashed"),
        "the world is healthy again: {settled:?}"
    );
    assert!(
        settled
            .lines()
            .any(|line| line.contains("1 alive · 1 idle")),
        "the panel speaks the settled world: {settled:?}"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The seat, end to end through the window, PER PROCESS: the holder's
/// pty resize drives ITS process's geometry (the pane shows the child's
/// own winsize receipts), the focus switch re-claims under the new name
/// (the old seat frees — a raw claimant wins it), the switches back and
/// forth at a constant window are SILENT (each screen holds exactly one
/// boundary — the separator dedup rule), a second window aimed at the
/// held process is refused (its resize lands nowhere, though it still
/// mirrors the stored truth through the wire), and the holder's quit
/// hands THAT process's seat to the survivor — whose takeover
/// reconciliation speaks its own window at once.
#[test]
fn the_holder_window_drives_the_children_and_the_survivor_takes_over() {
    let dir = temp_dir("resize-window");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n  - name: hermit\n    cmd: {poltergeist}\n    args: [--stdout-text, hermit-verse, --stdout-every, 2000]\n  - name: monk\n    cmd: {poltergeist}\n    args: [--stdout-text, monk-rune, --stdout-every, 2000, --winsize-at-boot]\n",
            socket.display()
        ),
    )
    .expect("write the config");
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // Window A: it claims the seat for its AIMED process at boot (the
    // `--process` aim names monk — the catalog's second name; the
    // claim conversation carries it) and its takeover
    // reconciliation posts its own window (24 − the 4 chrome rows =
    // 20) before anything is summoned.
    // HERMIT is claimed live before the window (its strip must speak
    // alive when the switch lands there); MONK stays idle — its
    // summon must happen INSIDE the holder's geometry.
    let hermit_pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "hermit"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the hermit pin");
    assert!(hermit_pin.status.success(), "hermit pins");
    wait_process(&socket, "hermit", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "monk"], &[]);
    wait_until(&captured, &["monk · idle", "q quit"]);

    // The child summons INTO the holder's geometry: its boot receipt
    // names the size it was born at.
    let pinned = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(pinned.status.success(), "monk pins");
    wait_process(&socket, "monk", |row| row["state"] == "alive");
    wait_until(&captured, &["winsize 20x80"]);

    // A resizes its pty: the window's truth drives the daemon — the
    // child re-winsizes and its SIGWINCH receipt names the new size in
    // the pane (26 = 30 minus the chrome).
    master
        .resize(PtySize {
            rows: 30,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("resize the holder's window");
    // Every decode from here on rides the NEW geometry — the window
    // writes 100-col frames now, and the fixed 24×80 decoder would
    // replay them as garbage.
    wait_screen_at(&captured, 30, 100, "winsize 26x100");
    // The boundary rode the fan-out into the PANE (the subscriber feed):
    // the dim boundary line, in the boot line's rows×cols order, at the
    // CHILD-sized truth.
    wait_screen_at(&captured, 30, 100, "resized to 26×100");
    let mut writer = master.take_writer().expect("take the pty writer");

    // The window SPEAKS the applied truth: `d` opens the ring
    // and the resize line stands in it — the daemon's geometry in the
    // boot line's own vocabulary.
    writer.write_all(b"L").expect("open the diary");
    wait_screen_at(&captured, 30, 100, "geometry moved");
    writer.write_all(b"L").expect("close the diary");
    wait_screen_gone_at(&captured, 30, 100, "geometry moved");

    // THE SWITCH MOVES THE CLAIM: the dropdown re-aims the pane —
    // hermit here (the list sorts hermit, monk; the cursor opens on
    // the monitored monk, Down wraps to hermit) — and the window
    // releases monk's seat and re-claims HERMIT's. Tab opens, Down
    // moves, Enter switches.
    writer.write_all(b"\t").expect("open the dropdown");
    wait_screen_at(&captured, 30, 100, "processes · monk");
    writer.write_all(b"\x1b[B").expect("arrow down to hermit");
    writer.write_all(b"\r").expect("switch the pane to hermit");
    wait_screen_at(&captured, 30, 100, "hermit · alive");

    // The re-claim, proven by the refusal's prose: HERMIT's seat is
    // held (by this very window — the refusal names it), and MONK's
    // seat is now FREE — a raw claimant wins it at once, and its drop
    // (the connection's end) releases it again. Two seats, two lives.
    let deadline = Instant::now() + Duration::from_secs(10);
    let (mut status, mut body) = (String::new(), String::new());
    while Instant::now() < deadline {
        let attempt = get(&socket, "/sse/resize-seat?process=hermit");
        status = attempt.0;
        body = attempt.1;
        if status.contains("409") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        status.contains("409") && body.contains("the resize seat for hermit is held"),
        "the window re-claimed hermit's seat: {status} {body}"
    );
    // MONK's seat is now FREE — a raw claimant wins it at once (the
    // attempt polls: the switch's handover is brief), and its drop (the
    // connection's end) releases it again. Two seats, two lives.
    let deadline = Instant::now() + Duration::from_secs(10);
    let (mut holder, mut granted_frame) = (None, String::new());
    while Instant::now() < deadline {
        let (stream, head, frame) =
            open_sse_and_read_frame(&socket, "/sse/resize-seat?process=monk");
        if head.contains("200") {
            holder = Some(stream);
            granted_frame = frame;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        holder.is_some(),
        "monk's seat is free after the switch — the raw claimant wins it"
    );
    assert!(
        granted_frame.contains("granted"),
        "the raw claimant's grant: {granted_frame}"
    );
    drop(holder);

    // THE SWITCH-BACK IS SILENT: monk's stored geometry is ALREADY the
    // window's truth (26×100) — the takeover re-speaking it fires
    // nothing (the separator dedup rule): no new boundary, no PTY poke,
    // no broadcast. Tab, Down (wraps to monk), Enter.
    writer.write_all(b"\t").expect("open the dropdown");
    wait_screen_at(&captured, 30, 100, "processes · hermit");
    writer.write_all(b"\x1b[B").expect("arrow down to monk");
    writer
        .write_all(b"\r")
        .expect("switch the pane back to monk");
    wait_screen_at(&captured, 30, 100, "monk · alive");

    // AND BACK TO HERMIT — same silent law, and the test's end state:
    // A holds HERMIT's seat (monk's seat stands free, as the raw
    // claimant proved).
    writer.write_all(b"\t").expect("open the dropdown");
    wait_screen_at(&captured, 30, 100, "processes · monk");
    writer.write_all(b"\x1b[B").expect("arrow down to hermit");
    writer
        .write_all(b"\r")
        .expect("switch the pane to hermit again");
    wait_screen_at(&captured, 30, 100, "hermit · alive");

    // The silence, proven in the daemon's stored screens: each process
    // carries EXACTLY ONE boundary line at the window's truth — monk's
    // from its original resize, hermit's from its switch-in takeover —
    // and the switches back and forth added none.
    let (_, body) = get(&socket, "/processes/monk/output");
    assert_eq!(
        body.matches("resized to 26×100").count(),
        1,
        "monk's screen holds exactly one 26×100 boundary: {body:?}"
    );
    let (_, body) = get(&socket, "/processes/hermit/output");
    assert_eq!(
        body.matches("resized to 26×100").count(),
        1,
        "hermit's screen holds exactly one 26×100 boundary — the takeover spoke once, the switch-back stayed silent: {body:?}"
    );

    // Window B aims HERMIT — whose seat A now holds. B's claim is
    // refused (the per-process seat map grants it nothing while A
    // holds), its resize lands NOWHERE, and its parsers still seed from
    // each process's OWN stored geometry.
    let Window {
        child: mut child_b,
        captured: captured_b,
        master: master_b,
        reader_thread: reader_b,
    } = spawn_tui(&dir, &["--process", "hermit"], &[]);
    wait_until(&captured_b, &["hermit · alive"]);
    let mut writer_b = master_b.take_writer().expect("take B's pty writer");
    master_b
        .resize(PtySize {
            rows: 34,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("resize the pretender's window");
    std::thread::sleep(Duration::from_millis(700));
    let screen_b = screen_text_at(&captured_b, 34, 120);
    assert!(
        !screen_b.contains("resized to 30×120"),
        "the seatless window's resize lands nowhere: {screen_b:?}"
    );
    assert!(
        screen_b.contains("resized to 26×100"),
        "the pretender still mirrors hermit's stored truth: {screen_b:?}"
    );

    // A quits: HERMIT's seat frees — B's re-claim wins instantly — and
    // the TAKEOVER RECONCILIATION posts B's own window (34 − 4 = 30)
    // for hermit with no resize event at all (the boundary speaks it).
    writer.write_all(b"q").expect("type q into the holder");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    wait_screen_at(&captured_b, 34, 120, "resized to 30×120");

    // The survivor's own farewell.
    writer_b.write_all(b"q").expect("type q into the survivor");
    wait_for_exit(&mut child_b, &captured_b);
    reader_b
        .join()
        .expect("the survivor's reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CONFIG GATE: the pending-change footer note owns the keyboard —
/// every keybind except `a`/`d` is swallowed (the freeze never opens,
/// the diary never opens, the note survives them), and `a` lifts the
/// gate: the note goes home, the keys answer again, and the diary
/// carries the apply's receipt.
#[test]
fn the_config_note_gates_the_keyboard_until_the_acknowledge() {
    let dir = temp_dir("config-gate");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["api · alive", "q quit"]);

    // THE EDIT (post-boot): a pending change is born — the note rises
    // and the gate closes with it.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace("echo api-ready", "echo api-ready-2")
        .replace("sleep 30", "sleep 60");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_footer(&captured, "config change pending");

    // `z` is SWALLOWED: the freeze page never opens, and the note
    // survives the keypress (it cannot be dismissed any other way).
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"z").expect("type z into the window");
    std::thread::sleep(Duration::from_millis(300));
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("re-enter the coven"),
        "the freeze is swallowed under the gate: {screen:?}"
    );
    assert!(
        screen.contains("config change pending"),
        "the note survives the swallowed key: {screen:?}"
    );

    // `L` is SWALLOWED: the diary never opens.
    writer.write_all(b"L").expect("type L into the window");
    std::thread::sleep(Duration::from_millis(300));
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("logging (capacity"),
        "the diary is swallowed under the gate: {screen:?}"
    );
    assert!(
        screen.contains("config change pending"),
        "the note still waits: {screen:?}"
    );

    // `a` — THE ACKNOWLEDGE: the gate lifts, the note goes home, the
    // keys answer again.
    writer.write_all(b"a").expect("type a into the window");
    wait_until_gone(&captured, "config change pending");

    // The diary answers again — and it carries the apply's receipt.
    writer.write_all(b"L").expect("type L into the window");
    wait_until(&captured, &["logging (capacity", "config applied"]);

    writer.write_all(b"L").expect("type L to close the diary");

    let _ = child.kill();
    let _ = child.wait();
    let _ = master;
    let _ = reader_thread.join();
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE OUT-OF-BAND ACKNOWLEDGE: a rival client (a CLI verb, another
/// window) APPLIES the pending change while this window's gate is up.
/// The `ConfigApplied` event reaches every window: the stale note
/// retires, the receipt speaks in its place, and the gate lifts — the
/// keys answer again.
#[test]
fn a_rival_apply_lifts_the_gate_and_retires_the_stale_note() {
    let dir = temp_dir("rival-apply");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["api · alive", "q quit"]);

    // THE EDIT (post-boot): the note rises, the gate closes.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("echo api-ready", "echo api-ready-2");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_footer(&captured, "config change pending");

    // THE RIVAL'S `a`: the pending is consumed out-of-band.
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(
        status.contains("200"),
        "the rival apply landed: {status} {body}"
    );

    // The stale note retires — the receipt speaks in its place.
    wait_until_gone(&captured, "config change pending");
    wait_until(&captured, &["config applied"]);

    // THE GATE LIFTED: the diary answers again.
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"L").expect("type L into the window");
    wait_until(&captured, &["logging (capacity"]);
    writer.write_all(b"L").expect("type L to close the diary");

    let _ = child.kill();
    let _ = child.wait();
    let _ = master;
    let _ = reader_thread.join();
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE OUT-OF-BAND DISCARD (the apply's twin): a rival client throws
/// the pending change away — the `ConfigDiscarded` event reaches every
/// window: the stale note retires, the prose speaks, the gate lifts.
#[test]
fn a_rival_discard_lifts_the_gate_and_retires_the_stale_note() {
    let dir = temp_dir("rival-discard");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["api · alive", "q quit"]);

    // THE EDIT (post-boot): the note rises, the gate closes.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("echo api-ready", "echo api-ready-2");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_footer(&captured, "config change pending");

    // THE RIVAL'S `d`: the pending is thrown away out-of-band.
    let (status, body) = post_json(&socket, "/config/discard", "");
    assert!(
        status.contains("200"),
        "the rival discard landed: {status} {body}"
    );

    // The stale note retires — the prose speaks in its place.
    wait_until_gone(&captured, "config change pending");
    wait_until(&captured, &["config discarded"]);

    // THE GATE LIFTED: the diary answers again.
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"L").expect("type L into the window");
    wait_until(&captured, &["logging (capacity"]);
    writer.write_all(b"L").expect("type L to close the diary");

    let _ = child.kill();
    let _ = child.wait();
    let _ = master;
    let _ = reader_thread.join();
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE TARGETED REFRESH: the apply's diff moves the world and the
/// window keeps its feet — the released row LEAVES the horde, the
/// added row WARMS in, the kept rows ride untouched. No re-bootstrap:
/// the window never blinks.
#[test]
fn the_apply_refresh_retargets_the_window() {
    let dir = temp_dir("config-refresh");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["api · alive", "q quit"]);

    // THE EDIT (post-boot): `web` becomes `newcomer` — a release and
    // an install. The note rises; the gate closes.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace("  - name: web\n", "  - name: newcomer\n")
        .replace("args: [30]", "args: [45]");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_footer(&captured, "config change pending");

    // `a` — THE ACKNOWLEDGE: the diff runs (web released, newcomer
    // installed, api untouched).
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"a").expect("type a into the window");
    wait_until_gone(&captured, "config change pending");

    // THE ROW SET MOVED: the dropdown is the horde's face — the
    // released name is gone, the added name sits in. The kept chosen
    // strip rides untouched, and the window still stands (the chrome
    // never left — no re-bootstrap).
    writer.write_all(b"\t").expect("type tab into the window");
    wait_until(&captured, &["newcomer"]);
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("web ·"),
        "the released row left the horde: {screen:?}"
    );
    assert!(
        screen.contains("api · alive"),
        "the kept strip rides untouched: {screen:?}"
    );
    assert!(
        screen.contains("q quit"),
        "the window never re-bootstrapped: {screen:?}"
    );

    // THE ADDED PANE IS WARM: switching to the newcomer lands —
    // `switch_to` refuses a name with no parser, so the switch IS the
    // warmth proof.
    writer
        .write_all(b"\x1b[B")
        .expect("type down into the window");
    writer.write_all(b"\r").expect("type enter into the window");
    wait_until(&captured, &["newcomer · idle"]);
    let _ = child.kill();
    let _ = child.wait();
    let _ = master;
    let _ = reader_thread.join();
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The verb progress dialog (the pin family, the TREE shape): `p`
/// streams the walk and the dialog rises at `validated` — the title
/// naming the verb and the target, the throbber riding the border
/// while the walk runs. The rows are the operation's cast with the
/// dependency closure NESTED beneath its dependent, live from the
/// synced summaries — the dep's pid lands while the dialog still
/// throbs (the walk raises postgres, then api's pre-spawn liturgy
/// holds it open for two seconds) — and live ALL the way: the
/// conclusion only stills the throbber, the glass keeps tracking the
/// hub, so a kill outside the window (the herald taking the dependent
/// down with its dep) repaints the dialog like any other beat. Esc
/// closes it, aborting nothing.
#[test]
fn the_pin_dialog_rises_the_tree_tracks_the_hub_live() {
    let dir = temp_dir("progress-dialog");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_forest(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["api · idle", "q quit"]);

    let mut writer = master.take_writer().expect("take the pty writer");
    // THE PIN: the walk claims the idle forest — postgres rises
    // beneath api, api's pre-spawn liturgy holds the walk open — and
    // the dialog lives for the whole arc.
    writer.write_all(b"p").expect("type p into the window");

    // THE DIALOG: the title names the verb and the target — and the
    // throbber rides it while the walk runs (the poll cannot know
    // which beat it caught; the cycle is the assertion).
    let title = wait_line(&captured, "pin · api");
    assert!(
        throbbed(&title, "pin"),
        "the throbber rides the border while the walk runs: {title:?}"
    );
    // The close hint rides the bottom border's right corner — the
    // dialog's one key, spoken where the hand rests.
    wait_until(&captured, &["esc close"]);

    // THE TREE, LIVE: the rows nest the closure and track the hub —
    // postgres's pid lands in its (indented) row while the title
    // STILL THROBS (api's pre-spawn liturgy — sleep 2 — holds the
    // walk open around it).
    let start = Instant::now();
    let live = loop {
        let screen = screen_text(&captured);
        let row = screen
            .lines()
            .find(|line| line.contains("postgres · preset default") && line.contains(" · pid "));
        let title = screen.lines().find(|line| line.contains("pin · api"));
        if let (Some(row), Some(title)) = (row, title)
            && throbbed(title, "pin")
        {
            break row.to_owned();
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "the dep's pid never landed while the walk lived — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(
        live.contains("+ postgres"),
        "the dep's row nested under its dependent, alive icon and all: {live:?}"
    );

    // THE CONCLUSION: the receipt stills the throbber — and the rows,
    // live throughout, carry the whole risen cast (both rows with
    // their pids). Nothing is captured: this is convergence, not a
    // frame.
    let start = Instant::now();
    loop {
        let screen = screen_text(&captured);
        let title = screen.lines().find(|line| line.contains("pin · api"));
        let postgres = screen
            .lines()
            .find(|line| line.contains("postgres · preset default") && line.contains(" · pid "));
        let api = screen
            .lines()
            .find(|line| line.contains("+ api · preset default") && line.contains(" · pid "));
        if let Some(title) = title
            && postgres.is_some()
            && api.is_some()
            && !throbbed(title, "pin")
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "the walk never concluded — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE LIVE GLASS: postgres dies OUTSIDE the window and the herald
    // takes api down with it — the horde counts both corpses, and the
    // open dialog repaints the deaths like any other beat: both rows
    // speak `crashed`.
    let pg_pid = processes_json(&socket)["processes"]
        .as_array()
        .expect("processes array")
        .iter()
        .find(|row| row["name"] == "postgres")
        .expect("postgres on the wire")["pid"]
        .as_u64()
        .expect("the alive dep's pid");
    necroproc::util::signal::signal_group(pg_pid as u32, libc::SIGKILL);
    wait_until(&captured, &["2 crashed"]);
    let start = Instant::now();
    loop {
        let screen = screen_text(&captured);
        let pg_dead = screen
            .lines()
            .any(|line| line.contains("postgres · preset default") && line.contains(" · crashed"));
        let api_dead = screen
            .lines()
            .any(|line| line.contains("api · preset default") && line.contains(" · crashed"));
        if pg_dead && api_dead {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "the dialog never repainted the deaths — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // ESC: closes and aborts nothing — the walk was long concluded.
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "pin · api");

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
