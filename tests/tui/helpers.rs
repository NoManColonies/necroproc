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

/// The wait budget: the FAILURE path's deadline, never the success
/// path's cost — every gate returns the instant its needle lands, so
/// a fast machine never feels this number. The dev container's seat
/// (a VM pty's slower echo-render cadence) doubled it from the host's
/// 10s; the diagnosis lives in the plan's re-baseline record.
const WAIT_BUDGET: Duration = Duration::from_secs(20);

/// The gate-bound budget: the apply's and the discard's acknowledgment
/// rides the server's release gate — the product's own
/// [`necroproc::supervisor::GATE_TIMEOUT`] is that walk's documented
/// worst case, so the FAILURE-path deadline HERE must dominate it (a
/// budget under the gate turns a legitimate slow gate into a flake).
const GATED_BUDGET: Duration =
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

/// The cell's foreground color at an explicit geometry — the style
/// probes (the hover's cyan, the bold) read the same full replay the
/// text decodes run: vt100's grid keeps what ratatui's diff painted,
/// basic cyan arriving as index 6. Zero-based cell, the parser's own
/// axis.
pub(crate) fn fg_at(
    captured: &Arc<Mutex<Vec<u8>>>,
    rows: u16,
    cols: u16,
    row: u16,
    col: u16,
) -> vt100::Color {
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let mut parser = vt100::Parser::new(
        rows.try_into().expect("the probe rows fit"),
        cols.try_into().expect("the probe cols fit"),
        0,
    );
    parser.process(&guard[..]);
    parser
        .screen()
        .cell(row, col)
        .expect("the probed cell sits inside the grid")
        .fgcolor()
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
            start.elapsed() < WAIT_BUDGET,
            "the window never rendered {needle:?} at {rows}×{cols} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The gate-bound geometry poll: [`wait_screen_at`] at the
/// [`GATED_BUDGET`] — the acknowledgment waits (the apply's, the
/// discard's) sit behind the server's release gate, whose documented
/// worst case the default budget cannot dominate.
pub(crate) fn wait_screen_gated_at(
    captured: &Arc<Mutex<Vec<u8>>>,
    rows: u16,
    cols: u16,
    needle: &str,
) {
    let start = Instant::now();
    loop {
        let screen = screen_text_at(captured, rows, cols);
        if screen.contains(needle) {
            return;
        }
        assert!(
            start.elapsed() < GATED_BUDGET,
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
            start.elapsed() < WAIT_BUDGET,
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
            start.elapsed() < WAIT_BUDGET,
            "the window never rendered {needles:?} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The gate-bound [`wait_until`]: the acknowledgment needles at the
/// default decode, the same [`GATED_BUDGET`] law.
pub(crate) fn wait_until_gated(captured: &Arc<Mutex<Vec<u8>>>, needles: &[&str]) {
    let start = Instant::now();
    loop {
        let screen = screen_text(captured);
        if needles.iter().all(|needle| screen.contains(needle)) {
            return;
        }
        assert!(
            start.elapsed() < GATED_BUDGET,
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
            start.elapsed() < WAIT_BUDGET,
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

/// The geometry-aware footer row: [`footer_text`] at an explicit
/// decode geometry — the companion of [`screen_text_at`].
pub(crate) fn footer_text_at(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16) -> String {
    let row = screen_text_at(captured, rows, cols)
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
/// footer's; the ring's permanent copy stays behind `D`) until the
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
            start.elapsed() < WAIT_BUDGET,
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

pub(crate) fn open_log_modal(writer: &mut dyn std::io::Write, captured: &Arc<Mutex<Vec<u8>>>) {
    writer.write_all(b"D").expect("type D into the window");
    wait_until(captured, &[" logging (capacity "]);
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
