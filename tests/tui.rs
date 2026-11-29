//! Phase 14 E2E: the logging window under a REAL pty. §14's testing
//! philosophy — real effects, no seams — means the TUI runs as the actual
//! binary attached to an actual terminal pair: keys are typed into the
//! master side, the pane's bytes are read back raw, and the assertions
//! ride the ANSI discipline itself (alt-screen enter/leave) plus the
//! rendered chrome (title, footer, and the startup event the ring tee
//! must have carried into the pane). No config file exists in the temp
//! dir: at 14 the TUI peeks nothing (§6 — the catalog stays the
//! daemon's), so a bare dir proves the lenient fallback.

use std::io::Read;
use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use portable_pty::Child;
use portable_pty::CommandBuilder;
use portable_pty::MasterPty;
use portable_pty::PtySize;
use portable_pty::native_pty_system;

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
/// like every suite process (§14), with a reader thread collecting the
/// child's screen bytes until EOF. `extra_args` and `env_overrides` let
/// a test steer the knob layers (§10: flag > env > config). The slave is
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
/// through the same vt100 parser the monitor will use (§13). ratatui's
/// diff emits cursor jumps between words, so prose assertions must read
/// the rendered cells, never the byte stream. The window's whole life
/// is on the alt screen — once the capture includes the closing
/// `?1049l`, the parser sits back on the shell's (empty) main screen —
/// so the decode cuts before the last exit to keep the pane visible.
fn screen_text(captured: &Arc<Mutex<Vec<u8>>>) -> String {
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
            let screen = screen_text(captured);
            panic!("the window never answered the key — screen so far: {screen:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A temp home for the run — no config file inside, deliberately.
fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-tui-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    dir
}

#[test]
fn the_logging_window_opens_on_the_alt_screen_and_q_closes_it() {
    let dir = temp_dir("q");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // The first frame: the pane titled, and — the whole point of phase
    // 14 — the startup event carried through the ring tee into the
    // rendered body, with the `q` hint on the border.
    wait_until(
        &captured,
        &["logging", "the logging window opens", "q quit"],
    );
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

    master
        .take_writer()
        .expect("take the pty writer")
        .write_all(b"q")
        .expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // The shell got its view back: alt screen left after the quit. The
    // DEBUG farewell stays uncaptured under the default filter — below
    // it, the pane never learns the window closed.
    let decoded = screen_text(&captured);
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

/// The severity styling (14 amendment): the ring stays ANSI-free — the
/// color lives in the structured level and happens ratatui-side at
/// render. `RUST_LOG=debug` lets the farewell through, and its dim
/// style bytes prove the render path end to end.
#[test]
fn the_pane_styles_severity_and_the_filter_gates_it() {
    let dir = temp_dir("severity");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[("RUST_LOG", "debug")]);
    wait_until(&captured, &["logging", "the logging window opens"]);

    master
        .take_writer()
        .expect("take the pty writer")
        .write_all(b"q")
        .expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // The farewell rendered — and its dim styling rode the cells as
    // real SGR, ratatui-emitted, not ring-embedded.
    let decoded = screen_text(&captured);
    assert!(
        decoded.contains("the logging window closes"),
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
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The ring-capacity knob (phase 14 amendment): the §10 chain — flag >
/// `NECROPROC_RING_CAPACITY` env > config `ui.ring_capacity` > default —
/// driven through REAL windows. Each run is a full spawn, frame, quit;
/// the winner is read back from the pane itself — the title names the
/// bound it installed.
#[test]
fn the_ring_capacity_layers_stack_flag_over_env_over_config() {
    let dir = temp_dir("ring-capacity");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&config, "processes: []\n\nui:\n  ring_capacity: 9\n")
        .expect("write the config");
    let config_arg = config.to_str().expect("utf-8 temp dir");

    // One cycle: spawn, wait for the pane, type q, join the capture,
    // then read the bound off the pane title.
    fn capacity_for(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> String {
        let Window {
            mut child,
            captured,
            master,
            reader_thread,
        } = spawn_tui(dir, args, env);
        wait_until(&captured, &["logging", "the logging window opens"]);
        master
            .take_writer()
            .expect("take the pty writer")
            .write_all(b"q")
            .expect("type q into the window");
        wait_for_exit(&mut child, &captured);
        reader_thread
            .join()
            .expect("the reader thread survives the run");
        let screen = screen_text(&captured);
        let bound = screen
            .find("capacity ")
            .unwrap_or_else(|| panic!("the title names the bound — screen: {screen:?}"));
        screen[bound + "capacity ".len()..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect()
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
    // Nothing anywhere: the default bound. A separate bare dir — the
    // first dir still holds the test's `./necroproc.yaml`, and the §10
    // search (cwd next after `--config`) would rightly find it.
    let bare = temp_dir("ring-default");
    assert_eq!(capacity_for(&bare, &[], &[]), "1000");

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
    std::fs::remove_dir_all(&bare).expect("clean the temp dir");
}

#[test]
fn ctrl_c_stays_the_reflex_exit() {
    let dir = temp_dir("ctrl-c");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["logging"]);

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
