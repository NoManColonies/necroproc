//! The client's own settings file on glass: the boot's migration
//! prompt rising after the first paint, the confirm's write (the
//! transplant beside the config, the yaml byte-identical), the
//! denial's return on the next boot, and the detection law painted —
//! the file present owns the face, the stale yaml `ui` moving
//! nothing.

use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;

use crate::common::*;
use crate::helpers::*;

/// A live daemon whose config already carries the `[ui]` section —
/// the section rides the file BEFORE the boot (a post-boot edit
/// lands a pending change and gates every window this test spawns;
/// the harness lesson). The socket and the shape are
/// [`raise_daemon`]'s own; the ui body is the test's words.
fn raise_daemon_with_ui(dir: &Path, ui: &str) -> (Daemon, PathBuf) {
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses: []\n\n{ui}",
            socket.display()
        ),
    )
    .expect("write the world's config");
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");
    (daemon, config)
}

/// THE MIGRATION'S ARC: the glass asks over the first paint; the
/// confirm writes the file (the header leading, the value
/// transplanted, the yaml untouched byte for byte); the ring
/// carries the receipt; and the NEXT boot reads through the new
/// file — no prompt, and the migrated knob speaking from it.
#[test]
fn the_migration_glass_asks_after_the_boot_and_its_confirm_writes_the_file() {
    let dir = temp_dir("settings-confirm");
    let (_daemon, config) = raise_daemon_with_ui(&dir, "ui:\n  ring_capacity: 999\n");
    let yaml_before = std::fs::read_to_string(&config).expect("read the yaml");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // THE WORLD FIRST, then the glass over it: the dashboard's first
    // paint done, the prompt asks its question — the cursor born on
    // cancel, the safe default.
    wait_until(&captured, &["[1] dashboard"]);
    wait_until(
        &captured,
        &["migrate settings to necroproc-setting.toml?", "> cancel"],
    );

    let mut writer = master.take_writer().expect("take the pty writer");
    // THE CONFIRM: up to the named row, Enter fires the write — and
    // the glass closes, this boot uninterrupted (the footer back).
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> migrate"]);
    writer.write_all(b"\r").expect("type enter into the window");
    wait_until_gone(&captured, "migrate settings");
    wait_until(&captured, &["q quit"]);

    // THE FILE: written beside the config — the header comment
    // leading, the value transplanted whole. THE YAML: byte for
    // byte the same (the dead weight stays, untouched).
    let setting = dir.join("necroproc-setting.toml");
    let text = std::fs::read_to_string(&setting).expect("the migration wrote the file");
    assert!(text.starts_with('#'), "the header leads: {text:?}");
    assert!(text.contains("ring_capacity = 999"), "{text:?}");
    let yaml_after = std::fs::read_to_string(&config).expect("read the yaml");
    assert_eq!(yaml_before, yaml_after, "the yaml keeps its bytes");

    // THE RING'S RECEIPT: the migration's own row on the log page —
    // the window's story belongs in the pane.
    open_log_page(&mut writer, &captured);
    wait_until(&captured, &["the settings migrate to"]);

    // THE NEXT BOOT reads through the new file: no prompt anywhere,
    // and the migrated knob speaking FROM THE FILE (the detection
    // law's own face).
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard", "q quit"]);
    let seen = screen_text(&captured);
    assert!(
        !seen.contains("migrate settings"),
        "no prompt the second boot: {seen:?}"
    );
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_page(&mut writer, &captured);
    wait_until(&captured, &["logging (capacity 999)"]);
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");
}

/// THE DENIAL: the cursor born on cancel — the bare Enter closes the
/// glass, nothing writes; and the offer STANDS — the next boot asks
/// again, the file still absent.
#[test]
fn the_migration_offer_denies_and_returns_on_the_next_boot() {
    let dir = temp_dir("settings-deny");
    let (_daemon, _config) = raise_daemon_with_ui(&dir, "ui:\n  ring_capacity: 55\n");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(
        &captured,
        &["migrate settings to necroproc-setting.toml?", "> cancel"],
    );

    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"\r").expect("type enter into the window");
    wait_until_gone(&captured, "migrate settings");
    assert!(
        !dir.join("necroproc-setting.toml").exists(),
        "a denial writes nothing"
    );
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");

    // THE NEXT BOOT asks again.
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(
        &captured,
        &["migrate settings to necroproc-setting.toml?", "> cancel"],
    );
    let mut writer = master.take_writer().expect("take the pty writer");
    // The glass owns the keys — esc closes it before the quit
    // speaks.
    writer.write_all(b"\x1b").expect("type esc into the window");
    wait_until_gone(&captured, "migrate settings");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");
}

/// THE DETECTION LAW PAINTED: the setting file PRESENT (a stale,
/// divergent yaml `ui` beside it) owns the whole face — no prompt
/// anywhere, and the file's knob speaking on the log page's rule
/// while the yaml's value moves nothing.
#[test]
fn the_setting_file_present_wears_the_face_and_ignores_the_stale_yaml_ui() {
    let dir = temp_dir("settings-owns");
    let (_daemon, _config) = raise_daemon_with_ui(&dir, "ui:\n  ring_capacity: 999\n");
    std::fs::write(dir.join("necroproc-setting.toml"), "ring_capacity = 4321\n")
        .expect("write the setting file");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard", "q quit"]);
    let seen = screen_text(&captured);
    assert!(
        !seen.contains("migrate settings"),
        "the file present — no prompt: {seen:?}"
    );
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_page(&mut writer, &captured);
    wait_until(&captured, &["logging (capacity 4321)"]);
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");
}
