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
/// roster, the source boot's layer naming the mode's source).
fn write_config(dir: &Path, socket: &Path, theme: Option<&str>, source: Option<&str>) -> PathBuf {
    let config = dir.join("necroproc.yaml");
    let mut section = String::new();
    if theme.is_some() || source.is_some() {
        section.push_str("\nui:\n  theme:\n");
        if let Some(source) = source {
            section.push_str(&format!("    default: {source}\n"));
        }
        if let Some(name) = theme {
            section.push_str(&format!("    dark: {name}\n    light: {name}\n"));
        }
    }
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

/// Poll until a cell's background wears the palette's voice — the
/// preview's repaint is the frame after the caret moves (the
/// background probe: the field's recede and the glass's floor, the
/// two faces the preview wears).
fn wait_bg(captured: &Arc<Mutex<Vec<u8>>>, row: u16, col: u16, want: Paint) {
    let start = std::time::Instant::now();
    loop {
        if bg_at(captured, 24, 80, row, col) == want {
            return;
        }
        assert!(
            start.elapsed() < WAIT_BUDGET,
            "the cell at {row}×{col} never wore {want:?} — reads {:?}",
            bg_at(captured, 24, 80, row, col),
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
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
fn the_mode_flip_and_the_page_breathe_the_palette() {
    let dir = temp_dir("theme-arc");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket, None, None);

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

    // THE RETIRED `t` CLAIMS NOTHING: the dialog is gone — the key
    // answers nothing, and the setting page's `4` lands at once (a
    // standing glass would own the keys and swallow it).
    type_keys!(&mut writer, b"t");
    type_keys!(&mut writer, b"4");
    wait_slide_landed();
    wait_until(&captured, &[" setting ", "theme light"]);
    let screen = screen_text(&captured);
    assert!(!screen.contains("themes"), "no dialog anywhere: {screen:?}");

    // THE DRAFT'S BLOCK: the fields centered, the modes' defaults
    // spoken (the file absent, the resolved winners).
    wait_until(&captured, &["theme dark: dracula", "skip intro: [ ]"]);

    // THE WALK TO THE LIGHT ROW: two steps down from the glyphs.
    type_keys!(&mut writer, b"\x1b[B");
    type_keys!(&mut writer, b"\x1b[B");

    // THE PANE'S BREATH: space opens the light field's selector —
    // the options stand right of config, the walk steps the option
    // to `gruvbox-light` and the WHOLE FRAME wears it — the
    // footer's cell and the body's cell the option's page — while
    // the config row still speaks the draft's word (the ink
    // unlanded until the pick).
    type_keys!(&mut writer, b" ");
    wait_until(&captured, &["gruvbox-light"]);
    type_keys!(&mut writer, b"\x1b[B");
    wait_bg(&captured, 23, 30, Paint::Rgb(0xfb, 0xf1, 0xc7));
    wait_bg(&captured, 10, 46, Paint::Rgb(0xfb, 0xf1, 0xc7));
    let screen = screen_text(&captured);
    assert!(
        screen.contains("theme light: dracula-light"),
        "the walked option never lands the row: {screen:?}"
    );

    // THE PICK LANDS: space on the walked option — the pane folds,
    // the draft stamps, the row speaks the choice, and the breath
    // follows the stamped draft (the frame keeps the option's page).
    type_keys!(&mut writer, b" ");
    wait_until(&captured, &["theme light: gruvbox-light"]);
    wait_bg(&captured, 23, 30, Paint::Rgb(0xfb, 0xf1, 0xc7));
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("solarized-light"),
        "the pick closed the pane: {screen:?}"
    );

    // THE DEPARTURE RESTORES: two steps off the light row (the dark
    // row between breathes its own draft — the machinery's honest
    // reach) — the frame repaints in the session's own palette (the
    // light default's page), the draft's ink stowed for the save.
    type_keys!(&mut writer, b"\x1b[B");
    type_keys!(&mut writer, b"\x1b[B");
    wait_bg(&captured, 23, 30, Paint::Rgb(0xf8, 0xf8, 0xf2));

    // ENTER OPENS THE SAVE'S GLASS; ESC DENIES IT: the draft is ink
    // — the denial unwrites nothing (the file's own truth stands:
    // the flip's earlier write the whole document, the stepped
    // palette never landing in it).
    type_keys!(&mut writer, b"\r");
    wait_until(&captured, &["save settings to necroproc-setting.toml?"]);
    wait_until(&captured, &["save", "cancel"]);
    type_keys!(&mut writer, b"\x1b");
    wait_until_gone(&captured, "save settings to necroproc-setting.toml?");
    let file = std::fs::read_to_string(dir.join("necroproc-setting.toml"))
        .expect("the flip's write stands");
    assert!(
        file.contains("default = \"light\"") && !file.contains("gruvbox"),
        "the denial unwrote nothing, the ink never landed: {file:?}"
    );

    // `r` OPENS THE RESET'S GLASS; ESC DENIES IT the same way.
    type_keys!(&mut writer, b"r");
    wait_until(&captured, &["restore the built-in defaults?"]);
    type_keys!(&mut writer, b"\x1b");
    wait_until_gone(&captured, "restore the built-in defaults?");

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
    let config = write_config(&dir, &socket, Some("an-unknown-theme"), None);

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
    // The yaml's `ui` section prompts — the glass owns the keys
    // until it is dismissed.
    dismiss_migration_glass(&mut writer, &captured);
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
    let config = write_config(&dir, &socket, None, None);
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
#[test]
fn the_default_source_names_the_boot_mode() {
    let dir = temp_dir("theme-default-light");
    let socket = dir.join("daemon.sock");
    // THE SOURCE PINNED: `default: light` — the boot's face is the
    // light cut (the sun rides the strip, the key cell wears the
    // light ink), and the flip's arithmetic starts from it (`0`
    // lands dark, the moon).
    let config = write_config(&dir, &socket, None, Some("light"));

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
    // The yaml's `ui` section prompts — the glass owns the keys
    // until it is dismissed.
    dismiss_migration_glass(&mut writer, &captured);
    wait_paint(&captured, LIGHT_KEY);
    wait_until(&captured, &["☀"]);
    wait_until_gone(&captured, "☾");

    // THE FLIP RIDES THE BOOT'S MODE: dark serves, the moon.
    type_keys!(&mut writer, b"0");
    wait_paint(&captured, DARK_KEY);
    wait_until(&captured, &["☾"]);
    wait_until_gone(&captured, "☀");

    type_keys!(&mut writer, b"q");
    wait_for_exit(&mut child, &captured);

    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn the_env_source_overrides_the_config_leaf() {
    let dir = temp_dir("theme-default-env");
    let socket = dir.join("daemon.sock");
    // THE ENV LAYER: the config pins dark, the env says light — the
    // glyphs' ladder shape, the env overriding the config leaf.
    let config = write_config(&dir, &socket, None, Some("dark"));

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[("NECROPROC_THEME_DEFAULT", "light")]);
    let mut writer = master.take_writer().expect("take the pty writer");
    wait_until(&captured, &["[1] dashboard"]);
    // The yaml's `ui` section prompts — the glass owns the keys
    // until it is dismissed.
    dismiss_migration_glass(&mut writer, &captured);
    wait_paint(&captured, LIGHT_KEY);
    wait_until(&captured, &["☀"]);

    // And the session's movers answer from the env-named boot: the
    // flip lands dark.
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
#[test]
fn the_curated_boot_steps_its_roster_on_the_page() {
    let dir = temp_dir("theme-curated");
    let socket = dir.join("daemon.sock");
    // THE CURATED BOOT: the dark leaf names a Ghostty family cut —
    // the boot resolves it (the same leniency ladder, the name now
    // ON the roster), the moon rides the strip (a dark seat is a
    // dark seat — the palette's face, not the mode's). The light
    // leaf stays silent: this proof is the dark mode's alone.
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: api\n    cmd: /bin/sleep\n    args: [300]\n\nui:\n  theme:\n    dark: tokyo-night\n",
            socket.display()
        ),
    )
    .expect("write the curated config");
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
    // The yaml's `ui` section prompts — the glass owns the keys
    // until it is dismissed.
    dismiss_migration_glass(&mut writer, &captured);
    wait_paint(&captured, DARK_KEY);
    wait_until(&captured, &["☾"]);

    // THE PAGE SPEAKS THE BOOT'S CUT: the dark row's value the
    // curated name (the draft's birth reads the resolved winners).
    type_keys!(&mut writer, b"4");
    wait_slide_landed();
    wait_until(&captured, &["theme dark: tokyo-night"]);

    // THE WALK TO THE DARK ROW: three steps down from the glyphs.
    for _ in 0..3 {
        type_keys!(&mut writer, b"\x1b[B");
    }

    // THE PANE'S BREATH: space opens the dark field's selector —
    // seated on the curated cut — the walk steps the option to
    // catppuccin-mocha and the WHOLE FRAME breathes it, the
    // footer's cell the option's page, the config row still the
    // boot's word.
    type_keys!(&mut writer, b" ");
    wait_until(&captured, &["● tokyo-night"]);
    type_keys!(&mut writer, b"\x1b[B");
    wait_until(&captured, &["○ catppuccin-mocha"]);
    wait_bg(&captured, 23, 30, Paint::Rgb(0x1e, 0x1e, 0x2e));
    let screen = screen_text(&captured);
    assert!(
        screen.contains("theme dark: tokyo-night"),
        "the walked option never lands the row: {screen:?}"
    );

    // THE PICK LANDS: the draft stamps the walked cut — the row
    // speaks it, the breath follows the stamped draft.
    type_keys!(&mut writer, b" ");
    wait_until(&captured, &["theme dark: catppuccin-mocha"]);
    wait_bg(&captured, 23, 30, Paint::Rgb(0x1e, 0x1e, 0x2e));

    // THE DEPARTURE RESTORES THE BOOT'S FACE: the draft's ink stowed
    // for the save — the frame back in the curated cut.
    type_keys!(&mut writer, b"\x1b[B");
    wait_bg(&captured, 23, 30, Paint::Rgb(0x1a, 0x1b, 0x26));
    wait_paint(&captured, DARK_KEY);

    type_keys!(&mut writer, b"q");
    wait_for_exit(&mut child, &captured);

    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SYSTEM STATE: the radio's third choice enters the following
/// state — the strip's corner wears 𝐀 while it stands (the state's
/// own mark, whatever the carried mode serves), `0` lands on the
/// displayed mode's OPPOSITE (manual — the toggle's own meaning),
/// and the state dies with the session (the config never moving).
#[test]
fn the_system_state_wears_its_mark_and_flips_out_pinned() {
    let dir = temp_dir("theme-system");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket, None, None);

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

    // THE PAGE'S MODE PICK: four steps down from the glyphs to the
    // mode row — the pane opens seated on the boot's dark, the walk
    // lands system, the pick enters the following state.
    type_keys!(&mut writer, b"4");
    wait_slide_landed();
    wait_until(&captured, &[" setting "]);
    for _ in 0..4 {
        type_keys!(&mut writer, b"\x1b[B");
    }
    wait_until(&captured, &["mode: dark"]);
    type_keys!(&mut writer, b" ");
    wait_until(&captured, &["● dark"]);
    type_keys!(&mut writer, b"\x1b[B");
    wait_until(&captured, &["○ system"]);
    type_keys!(&mut writer, b" ");
    wait_until(&captured, &["mode: system"]);
    wait_until(&captured, &["𝐀"]);
    wait_until_gone(&captured, "☾");

    // THE FLIP'S EXIT: from the following state the toggle lands on
    // the DISPLAYED mode's opposite, manual — the carried answer's
    // dark serves, so light rises, the sun.
    type_keys!(&mut writer, b"0");
    wait_paint(&captured, LIGHT_KEY);
    wait_until(&captured, &["☀"]);
    wait_until_gone(&captured, "𝐀");

    // THE FLIP BACK: dark again, the moon — the state never
    // re-entered (the radio its only door, the session's choice).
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
