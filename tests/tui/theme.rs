//! The theme switcher on glass, black-box: the session's palette
//! movers — the mode flip (`0` and the corner icon), the theme
//! dialog (`t`, the mode-scoped roster, the idempotent Enter, Esc's
//! rollback) — and the boot's leniency (`ui.theme` naming a theme
//! off the roster reads the mode's default, never a refusal). The
//! palette's face is COLOR, so the probes read the paint: the
//! footer's key cell carries the active palette's key voice (the
//! dark seat's white, the light cut's ink), and the strip's right
//! end carries the mode's glyph (the moon while dark, the sun while
//! light).

use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;

use crate::common::decode::Paint;
use crate::common::*;
use crate::helpers::*;

/// The dir's config: the socket and one process — plus the config's
/// `ui.theme` section written only when asked (the bare boot's
/// layers absent, the leniency boot's layer naming a theme off the
/// roster).
fn write_config(dir: &Path, socket: &Path, theme: Option<&str>) -> PathBuf {
    let config = dir.join("necroproc.yaml");
    let section = match theme {
        Some(name) => format!("\nui:\n  theme:\n    dark: {}\n    light: {}\n", name, name),
        None => String::new(),
    };
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: api\n    cmd: /bin/sleep\n    args: [300]\n{}",
            socket.display(),
            section
        ),
    )
    .expect("write the temp config");
    config
}

/// The active palette's voice at the footer's key cell — the `q` of
/// `q quit`, the row's first leg (one air cell, then the key). The
/// dark seat speaks the terminal's bright white; the light cut
/// speaks its ink (the dark seat's own wash as the foreground).
const DARK_KEY: Paint = Paint::Idx(15);
const LIGHT_KEY: Paint = Paint::Rgb(0x28, 0x2a, 0x36);

fn key_paint(captured: &Arc<Mutex<Vec<u8>>>) -> Paint {
    fg_at(captured, 24, 80, 23, 1)
}

/// Poll until the footer's key cell wears the palette's voice — the
/// flip's repaint is the frame after the keypress.
fn wait_paint(captured: &Arc<Mutex<Vec<u8>>>, want: Paint) {
    let start = std::time::Instant::now();
    loop {
        if key_paint(captured) == want {
            return;
        }
        assert!(
            start.elapsed() < WAIT_BUDGET,
            "the palette never settled on {want:?} — the key cell wears {:?}, the row reads {:?}, the screen reads {:?}",
            key_paint(captured),
            footer_text(captured),
            screen_text(captured),
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// THE WRITER'S HOLD: portable_pty's master writer speaks a newline
/// and an EOF byte at its DROP — the shell consumer's courtesy — and
/// crossterm parses those bytes as keys (the control-modified `j`
/// and `d` — the discard's own letter!). So the window's writer is
/// taken ONCE per test and held to the end: every keystroke rides
/// the held writer, the EOF farewell landing only after the window
/// quit. (The other suites' law: `take_writer` once, keep the
/// binding.)
macro_rules! type_keys {
    ($writer:expr, $keys:expr) => {{
        $writer.write_all($keys).expect("type into the window");
        $writer.flush().expect("flush the keys");
    }};
}

#[test]
fn the_mode_flip_and_the_dialog_speak_the_palette() {
    let dir = temp_dir("theme-arc");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket, None);

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // THE BARE BOOT: no ui.theme anywhere — the dark seat serves,
    // the moon rides the strip's right end.
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    let mut writer = master.take_writer().expect("take the pty writer");
    wait_until(&captured, &["[1] dashboard"]);
    wait_paint(&captured, DARK_KEY);
    wait_until(&captured, &["☾"]);

    // THE FLIP'S KEYBOARD FACE: `0`, the digit layer's third key —
    // the light cut serves, the sun rides the strip.
    type_keys!(&mut writer, b"0");
    wait_paint(&captured, LIGHT_KEY);
    wait_until(&captured, &["☀"]);
    wait_until_gone(&captured, "☾");

    // THE DIALOG: `t` opens the CURRENT mode's glass — the light
    // roster's row, the active marker riding, the corner's own map
    // (`enter choose`).
    type_keys!(&mut writer, b"t");
    wait_until(&captured, &[" themes "]);
    wait_until(&captured, &["dracular-light · active"]);
    wait_until(&captured, &["enter choose"]);

    // ESC ROLLS BACK: the glass closes and nothing happened — the
    // session's own face stands (the breath never touched it).
    type_keys!(&mut writer, b"\x1b");
    wait_until_gone(&captured, " themes ");
    wait_paint(&captured, LIGHT_KEY);

    // THE TOGGLE'S SECOND PRESS: `t` opens, `t` closes — the same
    // law the other toggles speak.
    type_keys!(&mut writer, b"t");
    wait_until(&captured, &[" themes "]);
    type_keys!(&mut writer, b"t");
    wait_until_gone(&captured, " themes ");

    // ENTER COMMITS, IDEMPOTENTLY: the caret sits on the active row,
    // so the commit re-commits the same theme — the glass closes,
    // the face stands.
    type_keys!(&mut writer, b"t");
    wait_until(&captured, &[" themes "]);
    type_keys!(&mut writer, b"\r");
    wait_until_gone(&captured, " themes ");
    wait_paint(&captured, LIGHT_KEY);

    // THE FLIP HOME: `0` again — the dark seat serves, the moon
    // returns.
    type_keys!(&mut writer, b"0");
    wait_paint(&captured, DARK_KEY);
    wait_until(&captured, &["☾"]);
    wait_until_gone(&captured, "☀");

    // THE QUIT, THE ORDINARY GOODBYE.
    type_keys!(&mut writer, b"q");
    wait_for_exit(&mut child, &captured);

    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn the_config_theme_boots_lenient() {
    let dir = temp_dir("theme-lenient");
    let socket = dir.join("daemon.sock");
    // The leaf names a theme NO roster carries: the resolution
    // reads the mode's default — the boot never refuses, a
    // cosmetic preference never fails a client.
    let config = write_config(&dir, &socket, Some("an-unknown-theme"));

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    let mut writer = master.take_writer().expect("take the pty writer");
    wait_until(&captured, &["[1] dashboard"]);
    wait_paint(&captured, DARK_KEY);
    wait_until(&captured, &["☾"]);

    // And the session's movers still answer: the flip speaks the
    // light cut on the glass, the config's unknown name no wall.
    type_keys!(&mut writer, b"0");
    wait_paint(&captured, LIGHT_KEY);
    type_keys!(&mut writer, b"0");
    wait_paint(&captured, DARK_KEY);

    type_keys!(&mut writer, b"q");
    wait_for_exit(&mut child, &captured);

    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
#[test]
fn the_probe_keys() {
    let dir = temp_dir("theme-probe");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket, None);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    let mut writer = master.take_writer().expect("take the pty writer");
    wait_until(&captured, &["[1] dashboard"]);
    wait_paint(&captured, DARK_KEY);
    wait_until(&captured, &["☾"]);
    type_keys!(&mut writer, b"0");
    wait_paint(&captured, LIGHT_KEY);
    wait_until(&captured, &["☀"]);
    type_keys!(&mut writer, b"0");
    wait_paint(&captured, DARK_KEY);
    wait_until(&captured, &["☾"]);
    type_keys!(&mut writer, b"q");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
