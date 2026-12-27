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
pub(crate) use crate::screen::bg_at;
pub(crate) use crate::screen::cursor_at;
pub(crate) use crate::screen::cursor_hidden_at;
pub(crate) use crate::screen::fg_at;
pub(crate) use crate::screen::footer_text;
pub(crate) use crate::screen::footer_text_at;
pub(crate) use crate::screen::line_row_of;
pub(crate) use crate::screen::screen_text;
pub(crate) use crate::screen::screen_text_at;
pub(crate) use crate::screen::screen_text_before_exit;
pub(crate) use crate::screen::wait_footer;
pub(crate) use crate::screen::wait_line;
pub(crate) use crate::screen::wait_screen_at;
pub(crate) use crate::screen::wait_screen_gated_at;
pub(crate) use crate::screen::wait_screen_gone_at;
pub(crate) use crate::screen::wait_until;
pub(crate) use crate::screen::wait_until_gated;
pub(crate) use crate::screen::wait_until_gone;

/// The wait budget: the FAILURE path's deadline, never the success
/// path's cost — every gate returns the instant its needle lands, so
/// a fast machine never feels this number. The dev container's seat
/// (a VM pty's slower echo-render cadence) doubled it from the host's
/// 10s; the diagnosis lives in the plan's re-baseline record.
pub(crate) const WAIT_BUDGET: Duration = Duration::from_secs(20);

/// The gate-bound budget: the apply's and the discard's acknowledgment
/// rides the server's release gate — the product's own
/// [`necroproc::supervisor::GATE_TIMEOUT`] is that walk's documented
/// worst case, so the FAILURE-path deadline HERE must dominate it (a
/// budget under the gate turns a legitimate slow gate into a flake).
pub(crate) const GATED_BUDGET: Duration =
    Duration::from_secs(necroproc::supervisor::GATE_TIMEOUT.as_secs() + 5);

// THE CONFIG WRITERS' HOME: the suites' YAML fixtures live beside the
// window helpers as one family (the file law's split); the glob keeps
// every consumer's import untouched.
pub(crate) use crate::configs::*;

/// One live window under test: the child, the screen bytes it has
/// emitted so far, the pty master for typing keys, and the capture
/// thread's handle (joined before the final assertions so the last
/// bytes are in). Plainly destructurable — no drop law ON the seat:
/// the law rides the child itself ([`WindowChild`]).
pub(crate) struct Window {
    pub(crate) child: WindowChild,
    pub(crate) captured: Arc<Mutex<Vec<u8>>>,
    pub(crate) master: Box<dyn MasterPty + Send>,
    pub(crate) reader_thread: std::thread::JoinHandle<()>,
}

/// THE WINDOW CHILD'S DROP LAW — [`crate::common::Daemon`]'s shape on
/// the pty seat: a failed test's litter stops at the assertion. The
/// newtype rides the `child` binding every test destructures, so its
/// drop fires at the test frame's end — a panicking assert included —
/// reaping what the tail never got to. SIGINT to the child's group
/// first (the pid IS the group — a session leader by construction,
/// the portable-pty spawn `setsid`s; a child that ALREADY exited gets
/// no signal: signaling a reaped pid is a misdelivery into whatever
/// group the OS reused the number for). Then the grace: poll to a
/// deadline, SIGKILL the straggler, and the `wait` reaps. The master
/// pty beside it closes around the same teardown — the reader's EOF
/// lands and the capture thread ends by itself at the read that never
/// comes again.
pub(crate) struct WindowChild(pub(crate) Box<dyn Child + Send + Sync>);

impl std::ops::Deref for WindowChild {
    type Target = dyn Child + Send + Sync;

    fn deref(&self) -> &(dyn Child + Send + Sync) {
        self.0.as_ref()
    }
}

impl std::ops::DerefMut for WindowChild {
    fn deref_mut(&mut self) -> &mut (dyn Child + Send + Sync) {
        self.0.as_mut()
    }
}

impl Drop for WindowChild {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None))
            && let Some(pid) = self.0.process_id()
        {
            necroproc::util::signal::signal_group(pid, libc::SIGINT);
        }
        let deadline = Instant::now() + WAIT_BUDGET;
        let mut exited = false;
        while Instant::now() < deadline {
            match self.0.try_wait() {
                Ok(Some(_)) => {
                    exited = true;
                    break;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => break,
            }
        }
        if !exited {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

/// Spawn the default window — bare `necroproc` — on a fresh 24×80
/// pty, its env scrubbed like every suite process, with a reader
/// thread collecting the child's screen bytes until EOF. `extra_args`
/// and `env_overrides` let a test steer the knob layers (the flag,
/// the env, the config); the harness skips the intro
/// (`--skip-intro` prepended), the intro's own file spawns through
/// the door. The slave is dropped after spawn so the child's exit flows an EOF
/// to the reader — transient pty reads retry; a zero-byte read ends it.
pub(crate) fn spawn_tui(dir: &Path, extra_args: &[&str], env_overrides: &[(&str, &str)]) -> Window {
    spawn_tui_at(dir, 24, 80, extra_args, env_overrides)
}

/// Spawn `necroproc tail` — the follower — on the same ritual (the
/// pty pair, the scrubbed env, the capture thread): the tail's
/// resize-seat claim needs a terminal ("no terminal, no claim"), so
/// the holder rides its own pty even though nobody reads its glass.
pub(crate) fn spawn_tail(
    dir: &Path,
    extra_args: &[&str],
    env_overrides: &[(&str, &str)],
) -> Window {
    let mut args = vec!["tail"];
    args.extend_from_slice(extra_args);
    spawn_window_at(dir, 24, 80, &args, env_overrides)
}

/// THE SLIDE'S BOUND: the screen switch is a bounded flick (the
/// render loop's flight duration, mirrored here) — every E2E waits
/// it out after a switch gesture (the keys, a label click, the
/// menu's `view output`); no needle ever sees a half-slid frame.
pub(crate) fn wait_slide_landed() {
    std::thread::sleep(std::time::Duration::from_millis(600));
}

/// The dashboard's sidebar needs a WIDE glass: the window spawned at
/// an explicit geometry (the same ritual, the size the test asks
/// for). Bare `necroproc` IS the TUI — no verb, the extras are the
/// root flags — the harness prepends `--skip-intro` to them.
pub(crate) fn spawn_tui_at(
    dir: &Path,
    rows: u16,
    cols: u16,
    extra_args: &[&str],
    env_overrides: &[(&str, &str)],
) -> Window {
    let mut args = vec!["--skip-intro"];
    args.extend_from_slice(extra_args);
    spawn_window_at(dir, rows, cols, &args, env_overrides)
}

/// Spawn `necroproc tree` — the bare window — on the same ritual
/// (the pty pair, the scrubbed env, the capture thread); the tree
/// still names its verb, the one subcommand this window rides.
pub(crate) fn spawn_tree(
    dir: &Path,
    extra_args: &[&str],
    env_overrides: &[(&str, &str)],
) -> Window {
    // The harness skips the intro — the root flag rides before the verb.
    let mut args = vec!["--skip-intro", "tree"];
    args.extend_from_slice(extra_args);
    spawn_window_at(dir, 24, 80, &args, env_overrides)
}

/// Spawn `necroproc tabular` — the bare window's table face — on the
/// same ritual.
pub(crate) fn spawn_tabular(
    dir: &Path,
    extra_args: &[&str],
    env_overrides: &[(&str, &str)],
) -> Window {
    // The harness skips the intro — the root flag rides before the verb.
    let mut args = vec!["--skip-intro", "tabular"];
    args.extend_from_slice(extra_args);
    spawn_window_at(dir, 24, 80, &args, env_overrides)
}

/// THE INTRO'S DOOR — the windows' shared pty ritual, the args
/// riding AS GIVEN: the E2Es prove the bare command by construction.
pub(crate) fn spawn_window_at(
    dir: &Path,
    rows: u16,
    cols: u16,
    extra_args: &[&str],
    env_overrides: &[(&str, &str)],
) -> Window {
    // The fixture's own pty ask rides the daemon's retry law: the
    // platform's pty table flinches under parallel load (ENXIO on a
    // storm — `Os error -6`), and the window the test wants is a
    // transient refusal away, not a real one.
    let pair = {
        let size = PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        };
        let mut pair = Err(anyhow::anyhow!("no ask yet"));
        for attempt in 0..5 {
            match native_pty_system().openpty(size) {
                Ok(opened) => {
                    pair = Ok(opened);
                    break;
                }
                Err(error)
                    if attempt + 1 < 5
                        && error
                            .chain()
                            .find_map(|e| e.downcast_ref::<std::io::Error>())
                            .is_some_and(|e| {
                                matches!(
                                    e.raw_os_error(),
                                    Some(libc::EINTR)
                                        | Some(libc::EAGAIN)
                                        | Some(libc::ENOMEM)
                                        | Some(libc::ENXIO)
                                )
                            }) =>
                {
                    eprintln!("the pty ask flinched ({error}) — asking again");
                    std::thread::sleep(std::time::Duration::from_millis(50 * (attempt + 1)));
                }
                Err(error) => {
                    pair = Err(error);
                    break;
                }
            }
        }
        pair.expect("open the pty pair")
    };
    let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_necroproc"));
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
    let child = WindowChild(pair.slave.spawn_command(command).expect("spawn the tui"));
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
pub(crate) fn wait_for_exit(child: &mut WindowChild, captured: &Arc<Mutex<Vec<u8>>>) {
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

/// Press `3` and wait for the log page's rule — the page moved the
pub(crate) fn open_log_page(writer: &mut dyn std::io::Write, captured: &Arc<Mutex<Vec<u8>>>) {
    writer.write_all(b"3").expect("type 3 into the window");
    wait_until(captured, &["logging (capacity"]);
}

/// The migration glass's dismissal — a boot whose yaml carries the
/// `[ui]` section and no setting file prompts after the first
/// paint, and the modal owns the keys until it is gone. Esc closes
/// it. ONLY for worlds that prompt (the fixture carries the
/// section): a config without `ui` never shows the glass, and a
/// wait here would hang on its absence.
pub(crate) fn dismiss_migration_glass(
    writer: &mut dyn std::io::Write,
    captured: &Arc<Mutex<Vec<u8>>>,
) {
    wait_until(captured, &["migrate settings to necroproc-setting.toml?"]);
    writer.write_all(b"\x1b").expect("type esc into the window");
    wait_until_gone(captured, "migrate settings");
}

/// The splash's single-cell needle — the skull's left tooth
/// (U+259D). ONE cell on purpose: the grain gives every inked cell
/// its own true-color shade, so SGR codes stand between any two
/// neighbor cells in the raw pty stream and no two-cell needle
/// survives there. The glyph is unique to the splash in the whole
/// product — no glyph table or chrome carries it, and the logo wears
/// it exactly once (the art law pins the count).
pub(crate) const BANNER_ROW: &str = "\u{259d}";

/// A temp home for the run — no config file inside, deliberately. THE
/// DIR GUARD rides the return: the dir cleans through the unwind, the
/// manual tail each test carries staying as the passing path's
/// second, harmless clean.
pub(crate) fn temp_dir(tag: &str) -> TempDir {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-tui-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    TempDir::forge(dir)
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
pub(crate) fn wait_for_failure(child: &mut WindowChild) {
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

/// SGR motion with the left button held.
pub(crate) fn drag_to(writer: &mut impl std::io::Write, col: u16, row: u16) {
    write!(writer, "\x1b[<32;{col};{row}M").unwrap();
    writer.flush().unwrap();
}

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

/// `GET /processes` — the snapshot for facts OUTSIDE the window: the
/// batch rite's census counts the UNCHOSEN process's state, whose
/// strip never renders, so the E2E needs the wire's own truth.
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
