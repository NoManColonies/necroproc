//! The TUI suite's harness: the real binary on a real pty —
//! the `Window` seat, the screen readers and wait gates, the raw
//! HTTP/SSE probes over the socket, the daemon raise.

use portable_pty::Child;
use portable_pty::CommandBuilder;
use portable_pty::MasterPty;
use portable_pty::PtySize;
use portable_pty::native_pty_system;
use std::io::Read;
use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;

/// One live window under test: the child, the screen bytes it has
/// emitted so far, the pty master for typing keys, and the capture
/// thread's handle (joined before the final assertions so the last
/// bytes are in).
pub(crate) struct Window {
    pub(crate) child: Box<dyn Child + Send + Sync>,
    pub(crate) captured: Arc<Mutex<Vec<u8>>>,
    pub(crate) master: Box<dyn MasterPty + Send>,
    pub(crate) reader_thread: std::thread::JoinHandle<()>,
}

/// Spawn `necroproc tui` attached to a fresh 24×80 pty, its env scrubbed
/// like every suite process, with a reader thread collecting the
/// child's screen bytes until EOF. `extra_args` and `env_overrides` let
/// a test steer the knob layers (flag > env > config). The slave is
/// dropped after spawn so the child's exit flows an EOF to the reader —
/// but a pty master read can also answer transiently (an empty buffer,
/// an interrupt), so those retry with a breath instead of ending the
/// capture; only a true zero-byte read ends the thread.
pub(crate) fn spawn_tui(dir: &Path, extra_args: &[&str], env_overrides: &[(&str, &str)]) -> Window {
    spawn_tui_at(dir, 24, 80, extra_args, env_overrides)
}

/// The dashboard's sidebar needs a WIDE glass: the window spawned at
/// an explicit geometry (the same ritual, the size the test asks
/// for).
pub(crate) fn spawn_tui_at(
    dir: &Path,
    rows: u16,
    cols: u16,
    extra_args: &[&str],
    env_overrides: &[(&str, &str)],
) -> Window {
    spawn_window_at(dir, "tui", rows, cols, extra_args, env_overrides)
}

/// Spawn `necroproc tree` — the bare window — on the same ritual
/// (the pty pair, the scrubbed env, the capture thread).
pub(crate) fn spawn_tree(
    dir: &Path,
    extra_args: &[&str],
    env_overrides: &[(&str, &str)],
) -> Window {
    spawn_window_at(dir, "tree", 24, 80, extra_args, env_overrides)
}

/// Spawn `necroproc tabular` — the bare window's table face — on the
/// same ritual.
pub(crate) fn spawn_tabular(
    dir: &Path,
    extra_args: &[&str],
    env_overrides: &[(&str, &str)],
) -> Window {
    spawn_window_at(dir, "tabular", 24, 80, extra_args, env_overrides)
}

/// The pty ritual both window verbs share: the only difference is the
/// subcommand and the glass's geometry.
fn spawn_window_at(
    dir: &Path,
    verb: &str,
    rows: u16,
    cols: u16,
    extra_args: &[&str],
    env_overrides: &[(&str, &str)],
) -> Window {
    let pair = native_pty_system()
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("open the pty pair");
    let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_necroproc"));
    command.arg(verb);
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
pub(crate) fn screen_text(captured: &Arc<Mutex<Vec<u8>>>) -> String {
    screen_text_at(captured, 24, 80)
}

/// The decode at an EXPLICIT geometry — the resize test's need: a
/// test that resized its master pty must decode at the NEW size, or a
/// 100-col frame replays onto an 80-cell grid as garbage. Same parser,
/// same full-replay discipline, the grid the window actually stands on.
pub(crate) fn screen_text_at(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16) -> String {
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
pub(crate) fn wait_screen_at(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16, needle: &str) {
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
pub(crate) fn wait_screen_gone_at(
    captured: &Arc<Mutex<Vec<u8>>>,
    rows: u16,
    cols: u16,
    needle: &str,
) {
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
pub(crate) fn screen_text_before_exit(captured: &Arc<Mutex<Vec<u8>>>) -> String {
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
pub(crate) fn wait_until(captured: &Arc<Mutex<Vec<u8>>>, needles: &[&str]) {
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
pub(crate) fn wait_until_gone(captured: &Arc<Mutex<Vec<u8>>>, needle: &str) {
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

/// The footer row's own text: the last screen line with the version
/// corner's cells carved off the tail — the corner is identity
/// chrome; the row's truth is its legs. The corner's text rides the
/// build's own version, read here so a bump never rots a pin.
pub(crate) fn footer_text(captured: &Arc<Mutex<Vec<u8>>>) -> String {
    let row = screen_text(captured)
        .lines()
        .last()
        .unwrap_or_default()
        .trim()
        .to_owned();
    row.strip_suffix(&format!("v{}", env!("CARGO_PKG_VERSION")))
        .unwrap_or(&row)
        .trim()
        .to_owned()
}

/// The footer-row poll: the carousel walks a WIDE note, so a
/// fragment is only ever up at SOME phase — the TEST-DETERMINISM LAW
/// says never an exact scroll offset. Poll the decode's LAST row (the
/// footer's; the ring's permanent copy stays behind `L`) until the
/// fragment surfaces, or starve at the usual budget. The needle must
/// be chosen phase-robust: visible across a run of steps, not one
/// instant of the walk.
pub(crate) fn wait_footer(captured: &Arc<Mutex<Vec<u8>>>, needle: &str) {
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
pub(crate) fn wait_line(captured: &Arc<Mutex<Vec<u8>>>, needle: &str) -> String {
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
pub(crate) fn throbbed(title: &str, verb: &str) -> bool {
    let needle = format!("{verb} · ");
    ["- ", "\\ ", "| ", "/ "]
        .iter()
        .any(|glyph| title.contains(&format!("{glyph}{needle}")))
}

/// Wait for the child to exit, asserting a clean success; a hung window
/// is killed after a grace period so the failure names the screen, not a
/// silent timeout.
pub(crate) fn wait_for_exit(
    child: &mut Box<dyn Child + Send + Sync>,
    captured: &Arc<Mutex<Vec<u8>>>,
) {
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
        // The budget is load, not behavior: a bare fork/exec under
        // full-suite parallel load has measured 3.2s, so the quit's
        // whole boot-teardown-exit arc gets 15 — a hang is a test bug,
        // the deadline only has to outlive the machine.
        if start.elapsed() > Duration::from_secs(15) {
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
pub(crate) fn get(socket: &Path, route: &str) -> (String, String) {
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
pub(crate) fn post_json(socket: &Path, route: &str, body: &str) -> (String, String) {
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
pub(crate) fn open_sse_and_read_frame(socket: &Path, route: &str) -> (UnixStream, String, String) {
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

/// The streamed control verb, opened the way the registry hears it:
/// `POST` with `Accept: text/event-stream` — the daemon answers with
/// a `200` speaking `text/event-stream` at once, the walk runs in
/// its own task, and the operation is REGISTERED (the face that
/// broadcasts registers; the plain face never speaks to the feed).
/// Returns the held stream (dropping it orphans the walk — the story
/// still concludes on the feed), the response head, and the FIRST
/// frame (the `validated` instant — the proof the walk accepted its
/// targets). The SSE framing is bare-LF, the GET helper's same law.
pub(crate) fn open_progress(
    socket: &Path,
    route: &str,
    body: &str,
) -> (UnixStream, String, String) {
    let mut stream = UnixStream::connect(socket).expect("connect for the progress stream");
    let request = format!(
        "POST {route} HTTP/1.1\r\nHost: necroproc\r\nContent-Type: application/json\r\nAccept: text/event-stream\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .expect("write the request");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set the read timeout");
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
    // One frame: event line, data line, blank line.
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

pub(crate) fn open_log_modal(writer: &mut dyn std::io::Write, captured: &Arc<Mutex<Vec<u8>>>) {
    writer.write_all(b"L").expect("type L into the window");
    wait_until(captured, &[" logging (capacity "]);
}

/// A distinctive sculpt row — the splash banner's fourth line,
/// box-free and unique to the splash (the pages' chrome is
/// box-drawing glyphs and prose; nothing else paints `/_/ /_/\___`).
pub(crate) const BANNER_ROW: &str = "_/ /_/\\___";

/// A temp home for the run — no config file inside, deliberately.
pub(crate) fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-tui-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    dir
}

/// A live daemon bound to the socket the dir's config names: the
/// pre-raised world every window test runs against. The config carries
/// only `server.*` — no `ui` section — so capacity and glyph peeks still
/// see their layers as absent.
pub(crate) fn raise_daemon(dir: &Path) -> (Daemon, PathBuf) {
    let socket = dir.join("daemon.sock");
    let config = write_config(dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");
    (daemon, config)
}

/// Wait for the child to exit with a FAILURE status — the mirror of
/// [`wait_for_exit`] for the rituals that must fail before any window.
/// The budget is load, not behavior: the ritual's boot-then-refuse arc
/// is fork/exec-bound (3.2s bare under full-suite load), so the
/// deadline has headroom — a hang is a test bug.
pub(crate) fn wait_for_failure(child: &mut Box<dyn Child + Send + Sync>) {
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
        if start.elapsed() > Duration::from_secs(15) {
            let _ = child.kill();
            panic!("the ritual never reported its failure");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The dir's config, extended with the two-process catalog (`api` then
/// `web`, none started): the SAME server section preserved — the
/// harness lesson, never drop it — plus ABSOLUTE cmds (the config-cwd
/// law). `api` sorts first, so it is the one the default choice picks.
pub(crate) fn extend_with_catalog(config: &Path, socket: &Path) {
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
             \x20     - name: pool\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [75]\n\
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

/// One left-button press + release at an explicit cell — the tab
/// strip's click, or a chooser's row choice. SGR: button 0, `M`
/// press, `m` release.
pub(crate) fn click_at(writer: &mut impl std::io::Write, col: u16, row: u16) {
    write!(writer, "\x1b[<0;{col};{row}M\x1b[<0;{col};{row}m").expect("click into the window");
    writer.flush().expect("flush the click");
}

/// One right-button press + release at an explicit cell — the
/// context-menu gesture on the catalog's rows. SGR: button 2.
pub(crate) fn right_click_at(writer: &mut impl std::io::Write, col: u16, row: u16) {
    write!(writer, "\x1b[<2;{col};{row}M\x1b[<2;{col};{row}m")
        .expect("right-click into the window");
    writer.flush().expect("flush the right-click");
}

/// A pointer motion to an explicit cell — the hover's own gesture
/// (SGR 35): pure sight, it seats nothing and dispatches nothing.
pub(crate) fn move_at(writer: &mut impl std::io::Write, col: u16, row: u16) {
    write!(writer, "\x1b[<35;{col};{row}M").expect("move into the window");
    writer.flush().expect("flush the move");
}

/// The screen row (1-based, the SGR mouse's coordinates) of the
/// FIRST line containing `needle` — a floating glass's title, whose
/// rows sit at fixed offsets below it.
pub(crate) fn line_row_of(
    captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    needle: &str,
) -> u16 {
    let lines: Vec<String> = screen_text(captured).lines().map(String::from).collect();
    let hit = lines
        .iter()
        .position(|line| line.contains(needle))
        .expect("the needle on screen");
    (hit as u16) + 1
}

/// The dir's config, extended with the wheel testbed: one process,
/// `monk`, whose default preset chants THIRTY numbered verses
/// (`verse 10`..`verse 39`, two digits so no needle prefixes another)
/// and then sleeps. `server.*` preserved — the harness lesson.
pub(crate) fn extend_with_monk(config: &Path, socket: &Path) {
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
pub(crate) fn wheel(writer: &mut impl std::io::Write, notches: usize, up: bool) {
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

/// The dir's config, extended with the picker's testbed: one process,
/// `choir`, with TWO presets — `chant` and `hum` — each echoing its own
/// opening line and sleeping. Two presets so the cursor has somewhere
/// to go; distinct openings so the chosen preset's SPAWN is provable
/// from the pane. `server.*` preserved — the harness lesson.
/// The categories world: three INDEPENDENT poltergeist children (a
/// category walk's cast is exactly its members, no closure riders) —
/// `data` → [alpha, beta]; `web` → [beta, solo]. The dialog E2E's
/// and the dashboard sidebar's shared fixture.
pub(crate) fn write_categories_config(
    dir: &std::path::Path,
    socket: &std::path::Path,
) -> std::path::PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             categories: [data, web]\n\n\
             processes:\n\
             \x20 - name: alpha\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, alpha-verse, --stdout-every, 200]\n\
             \x20   categories: [data]\n\
             \x20 - name: beta\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, beta-verse, --stdout-every, 200]\n\
             \x20   categories: [data, web]\n\
             \x20 - name: solo\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, solo-verse, --stdout-every, 200]\n\
             \x20   categories: [web]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

pub(crate) fn extend_with_choir(config: &Path, socket: &Path) {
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
pub(crate) fn extend_with_forest(config: &Path, socket: &Path) {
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

/// The grove: twenty-six independent sleepers, `t01`..`t26` — the
/// bare window's wheel testbed. Twenty-six root rows overflow the
/// 24-row pty's body (23 rows above the footer), so the first rows
/// scroll out of view and the last rows wait below the fold.
pub(crate) fn extend_with_grove(config: &Path, socket: &Path) {
    let mut processes = String::new();
    for index in 1..=26 {
        processes.push_str(&format!(
            " - name: t{index:02}\n   presets:\n     - name: default\n       \
             cmd: /bin/sleep\n       args: [60]\n     - name: pool\n       \
             cmd: /bin/sleep\n       args: [75]\n"
        ));
    }
    std::fs::write(
        config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n{processes}",
            socket.display()
        ),
    )
    .expect("extend the config with the grove");
}

/// The mixed world: two livers (one depending on the other), a
/// scheduled crasher, and two at-rest shapes — the row verbs' and
/// the menus' testbed (the gates speak over the finished truth: the
/// livers alive, the crasher dead on schedule, the idler and the
/// banisher never summoned).
pub(crate) fn write_mixed_config(
    dir: &std::path::Path,
    socket: &std::path::Path,
) -> std::path::PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: api\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo api-ready; sleep 30\"]\n\
             \x20       depends_on: [postgres]\n\
             \x20     - name: pool\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [75]\n\
             \x20 - name: postgres\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [30]\n\
             \x20     - name: pool\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [75]\n\
             \x20 - name: crasher\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: {poltergeist}\n\
             \x20       args: [--crash-after, 1]\n\
             \x20     - name: pool\n\
             \x20       cmd: {poltergeist}\n\
             \x20       args: [--crash-after, 1]\n\
             \x20 - name: idler\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [30]\n\
             \x20     - name: pool\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [75]\n\
             \x20 - name: banisher\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [30]\n",
            socket.display()
        ),
    )
    .expect("write the mixed config");
    config
}

/// `GET /processes` — the snapshot for facts OUTSIDE the window: the
/// batch rite's census counts the UNCHOSEN process's state, whose
/// strip never renders, so the E2E needs the wire's own truth.
/// A raw POST over the socket — the config verbs' acknowledge in the
/// integration tests.
pub(crate) fn http_post(socket: &Path, route: &str) {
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
pub(crate) fn http_get_body(socket: &Path, route: &str) -> String {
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

pub(crate) fn processes_json(socket: &Path) -> serde_json::Value {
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
pub(crate) fn pin_alive(dir: &Path, socket: &Path, name: &str) {
    pin_alive_all(dir, socket, &[name]);
}

/// The batch shape of [`pin_alive`]: ONE pin invocation for the whole
/// list — the verb's two-phase walk summons them together — then each
/// name waited to alive on the wire (the wave lands together; the
/// polls mostly confirm).
pub(crate) fn pin_alive_all(dir: &Path, socket: &Path, names: &[&str]) {
    let mut pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"));
    pin.arg("pin").args(names).current_dir(dir);
    pin.env_clear()
        .env("HOME", dir)
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", dir);
    let done = pin.output().expect("run the pin verb");
    assert!(
        done.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&done.stderr)
    );
    for name in names {
        wait_process(socket, name, |row| row["state"] == "alive");
    }
}

pub(crate) fn wait_process(
    socket: &Path,
    name: &str,
    predicate: impl Fn(&serde_json::Value) -> bool,
) {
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
