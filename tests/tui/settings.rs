//! The client's own settings file on glass: the boot's migration
//! prompt rising after the first paint, the confirm's write (the
//! transplant beside the config, the yaml byte-identical), the
//! denial's return on the next boot, and the detection law painted —
//! the file present owns the face, the stale yaml `ui` moving
//! nothing. Beside the boot's law, the file's LIVE EAR: a settled
//! edit applies the face with no dialog, a broken edit speaks the
//! footer note and keeps the face (the fixing edit applies), a
//! removal speaks the note (a fresh file applies), and the daemon
//! never hears the file — a settled setting-file edit lands no
//! pending, the daemon's gate never closes.

use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;

use crate::common::decode::Paint;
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

/// THE LIVE EAR: a settled edit on the file applies the face with NO
/// dialog and NO gate — the mode re-resolves (the icon flips), the
/// session's keys keep answering, and the ring carries the receipt.
#[test]
fn a_settled_edit_applies_the_face_live_without_a_dialog() {
    let dir = temp_dir("settings-hot-apply");
    let (_daemon, _config) = raise_daemon_with_ui(&dir, "");
    // The file at boot: dark (the boot's own default spelled, the
    // file owning the face from the first paint).
    std::fs::write(
        dir.join("necroproc-setting.toml"),
        "[theme]\ndefault = \"dark\"\n",
    )
    .expect("write the setting file");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard"]);
    wait_until(&captured, &["☾"]);
    let mut writer = master.take_writer().expect("take the pty writer");

    // THE SETTLED EDIT: the file flips its default — the ear hears,
    // the mode re-resolves, the icon follows. No dialog anywhere, no
    // gate: the keys keep answering.
    std::fs::write(
        dir.join("necroproc-setting.toml"),
        "[theme]\ndefault = \"light\"\n",
    )
    .expect("edit the setting file");
    wait_until(&captured, &["☀"]);
    let seen = screen_text(&captured);
    assert!(
        !seen.contains("migrate settings"),
        "no dialog on an apply: {seen:?}"
    );

    // THE KEYS ANSWER (the gate never closed) and THE RING CARRIES
    // THE RECEIPT: the log page opens, the ear's line spoken there.
    open_log_page(&mut writer, &captured);
    wait_until(&captured, &["the settings file settled"]);

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");
}

/// THE BROKEN EDIT: an unparsable file speaks the footer note (the
/// parse error's prose, the file named) and the session keeps its
/// face — then the FIXING edit applies when it settles.
#[test]
fn a_broken_edit_speaks_the_note_keeps_the_face_and_the_fix_applies() {
    let dir = temp_dir("settings-hot-broken");
    let (_daemon, _config) = raise_daemon_with_ui(&dir, "");
    std::fs::write(
        dir.join("necroproc-setting.toml"),
        "[theme]\ndefault = \"light\"\n",
    )
    .expect("write the setting file");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard"]);
    wait_until(&captured, &["☀"]);
    let mut writer = master.take_writer().expect("take the pty writer");

    // THE BROKEN EDIT: the note speaks at the footer, the face keeps
    // (the sun still rules — nothing applied).
    std::fs::write(dir.join("necroproc-setting.toml"), "ring_capacity = ")
        .expect("write the broken edit");
    wait_until(&captured, &["reads no settings"]);
    let seen = screen_text(&captured);
    assert!(seen.contains("☀"), "the face keeps: {seen:?}");

    // THE FIX: the file speaks again — the mode re-resolves, the
    // moon rises.
    std::fs::write(
        dir.join("necroproc-setting.toml"),
        "[theme]\ndefault = \"dark\"\n",
    )
    .expect("write the fixing edit");
    wait_until(&captured, &["☾"]);

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");
}

/// THE REMOVAL: the file's vanishing speaks the note and the session
/// keeps its face — and a FRESH file appearing applies (the
/// appearance is the same stroke as an edit).
#[test]
fn a_removed_file_speaks_the_note_and_a_fresh_file_applies() {
    let dir = temp_dir("settings-hot-removed");
    let (_daemon, _config) = raise_daemon_with_ui(&dir, "");
    std::fs::write(
        dir.join("necroproc-setting.toml"),
        "[theme]\ndefault = \"light\"\n",
    )
    .expect("write the setting file");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard"]);
    wait_until(&captured, &["☀"]);
    let mut writer = master.take_writer().expect("take the pty writer");

    // THE REMOVAL: the note speaks, the face keeps.
    std::fs::remove_file(dir.join("necroproc-setting.toml")).expect("remove the file");
    wait_until(&captured, &["is gone"]);
    let seen = screen_text(&captured);
    assert!(seen.contains("☀"), "the face keeps: {seen:?}");

    // THE RETURN: a fresh file applies — the ear never retired.
    std::fs::write(
        dir.join("necroproc-setting.toml"),
        "[theme]\ndefault = \"dark\"\n",
    )
    .expect("recreate the setting file");
    wait_until(&captured, &["☾"]);

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");
}

/// THE DAEMON'S BLINDNESS, painted: a settled edit on the setting
/// file re-seats the ring (the page's rule re-cut) and the ring
/// carries the receipt — while the DAEMON's pending never moves: no
/// gate prose anywhere, the keys answering throughout.
#[test]
fn the_daemon_never_hears_a_setting_file_edit() {
    let dir = temp_dir("settings-hot-daemon");
    // The yaml carries the section (the daemon's watch hears the
    // parent directory's every event) and the file stands beside it —
    // the detection law: the file owns, no prompt anywhere.
    let (_daemon, _config) = raise_daemon_with_ui(&dir, "ui:\n  ring_capacity: 999\n");
    std::fs::write(dir.join("necroproc-setting.toml"), "ring_capacity = 777\n")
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

    // THE SETTLED EDIT: the ceiling moves under the live page.
    std::fs::write(dir.join("necroproc-setting.toml"), "ring_capacity = 778\n")
        .expect("edit the setting file");

    // THE KEYS ANSWER (the daemon's gate never closed — the log page
    // opens), THE RE-SEAT PAINTED (the rule re-cut), THE RING
    // carries the receipt — and the DAEMON's pending prose never
    // spoke anywhere in the capture.
    open_log_page(&mut writer, &captured);
    wait_until(&captured, &["logging (capacity 778)"]);
    wait_until(&captured, &["the settings file settled"]);
    let seen = screen_text(&captured);
    assert!(
        !seen.contains("apply · d discard"),
        "the daemon never hears the file: {seen:?}"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");
}

/// THE PAGE SAVES AND THE EAR TAKES THE REST: the draft stepped on
/// the page, the save's glass confirmed — the write lands whole,
/// 148's ear applies it live (the face follows the file's settle),
/// the ring carries the receipt, and the file on disk carries the
/// draft's every field. THE PAGE'S WHOLE ACT IS THE WRITE: no other
/// landing exists.
#[test]
fn the_page_saves_and_the_ear_takes_the_rest() {
    let dir = temp_dir("settings-page-save");
    let (_daemon, _config) = raise_daemon_with_ui(&dir, "");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard"]);
    wait_until(&captured, &["☾"]);
    let mut writer = master.take_writer().expect("take the pty writer");

    // THE PAGE: the fourth stop, the draft's block — the dark row's
    // value the session's own resolution (the file absent, the
    // resolved winners).
    writer.write_all(b"4").expect("type 4 into the window");
    wait_slide_landed();
    wait_until(&captured, &[" setting ", "theme dark: dracula"]);

    // THE PANE: three rows down (the dark row), one space — the
    // selector opens, the walk steps the option to gruvbox-dark, the
    // frame breathes it (the option's page at the body's cell), and
    // the pick lands the draft's stamp.
    for _ in 0..3 {
        writer.write_all(b"\x1b[B").expect("type Down");
    }
    writer.write_all(b" ").expect("type space");
    wait_until(&captured, &["● dracula"]);
    writer.write_all(b"\x1b[B").expect("type Down");
    wait_until(&captured, &["○ gruvbox-dark"]);
    wait_until_paint(&captured, 24, 80, 10, 46, Paint::Rgb(0x28, 0x28, 0x28));
    writer.write_all(b" ").expect("type space");
    wait_until(&captured, &["theme dark: gruvbox-dark"]);

    // THE DEPARTURE: two steps off (the light row between breathes
    // its own draft) — the session's face stands, the pick stowed
    // for the save.
    writer.write_all(b"\x1b[B").expect("type Down");
    writer.write_all(b"\x1b[B").expect("type Down");
    wait_until_paint(&captured, 24, 80, 10, 46, Paint::Rgb(0x28, 0x2a, 0x36));

    // THE SAVE: enter opens the glass, the cursor BORN ON CANCEL —
    // Down to the confirm row, Enter fires the write.
    writer.write_all(b"\r").expect("type enter");
    wait_until(&captured, &["save settings to necroproc-setting.toml?"]);
    writer.write_all(b"\x1b[B").expect("type Down");
    wait_until(&captured, &["> save"]);
    writer.write_all(b"\r").expect("type enter");

    // THE EAR APPLIES: the file settled — the face follows it live
    // (gruvbox-dark's page over the body), no dialog anywhere.
    wait_until_paint(&captured, 24, 80, 10, 46, Paint::Rgb(0x28, 0x28, 0x28));
    let seen = screen_text(&captured);
    assert!(
        !seen.contains("migrate settings"),
        "no dialog on the apply: {seen:?}"
    );

    // THE RING'S RECEIPT and THE FILE'S WHOLENESS: the log page
    // names the settle; the disk carries the draft whole — every
    // field, the header leading.
    open_log_page(&mut writer, &captured);
    wait_until(&captured, &["the settings file settled"]);
    let file = std::fs::read_to_string(dir.join("necroproc-setting.toml"))
        .expect("the save wrote the file");
    assert!(file.starts_with('#'), "the header leads: {file:?}");
    assert!(file.contains("glyphs = \"ascii\""), "{file:?}");
    assert!(&file.contains("ring_capacity = 1000"), "{file:?}");
    assert!(file.contains("skip_intro = false"), "{file:?}");
    assert!(file.contains("dark = \"gruvbox-dark\""), "{file:?}");
    assert!(file.contains("light = \"dracula-light\""), "{file:?}");

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");
}

/// THE INTRO'S SAVE LANDS ON THE NEXT BOOT: the intro row toggled
/// on the page, the save confirmed — the file carries
/// `ui.skip_intro = true`, and the NEXT boot's stage skips the
/// splash whole (the page the first sight, the banner never riding
/// the capture).
#[test]
fn the_intro_s_save_lands_on_the_next_boot() {
    let dir = temp_dir("settings-page-intro");
    let (_daemon, _config) = raise_daemon_with_ui(&dir, "");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard"]);
    let mut writer = master.take_writer().expect("take the pty writer");

    // THE TOGGLE: `4` to the page, the walk to the intro row (the
    // wrap's last stop — one step UP from the glyphs), one space.
    writer.write_all(b"4").expect("type 4 into the window");
    wait_slide_landed();
    wait_until(&captured, &[" skip intro: [ ]"]);
    writer.write_all(b"\x1b[A").expect("type Up");
    writer.write_all(b" ").expect("type space");
    wait_until(&captured, &["skip intro: [x]"]);

    // THE SAVE: the glass, the confirm row, the write — the receipt
    // read at the ring's own page.
    writer.write_all(b"\r").expect("type enter");
    wait_until(&captured, &["save settings to necroproc-setting.toml?"]);
    writer.write_all(b"\x1b[B").expect("type Down");
    writer.write_all(b"\r").expect("type enter");
    open_log_page(&mut writer, &captured);
    wait_until(&captured, &["the settings file settled"]);

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");

    // THE FILE'S LEAF and THE NEXT BOOT: skip_intro spelled, and
    // the stage's intro face skipped — the page chrome the first
    // paint, the banner nowhere in the capture (the dwell lengthened
    // so an unskipped splash would certainly have ridden it).
    let file = std::fs::read_to_string(dir.join("necroproc-setting.toml"))
        .expect("the save wrote the file");
    assert!(file.contains("skip_intro = true"), "{file:?}");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[("NECROPROC_SPLASH_DWELL", "1500")]);
    wait_until(&captured, &["[1] dashboard", "q quit"]);
    std::thread::sleep(std::time::Duration::from_millis(1700));
    let raw: Vec<u8> = captured
        .lock()
        .expect("the capture lock cannot be poisoned")
        .clone();
    assert!(
        !raw.windows(BANNER_ROW.len())
            .any(|window| window == BANNER_ROW.as_bytes()),
        "the splash never rode the skipped boot: {}",
        String::from_utf8_lossy(&raw)
    );

    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");
}

/// THE FLIP'S PERSISTENCE (the user's word): `0` moves the session
/// live AND writes the file — no glass — and the NEXT BOOT wears the
/// flipped mode from the file's leaf alone. The corner's click is
/// the same arm (the synthesized `0` through the real dispatch).
#[test]
fn the_mode_flip_persists_and_the_next_boot_wears_it() {
    let dir = temp_dir("settings-flip");
    let (_daemon, _config) = raise_daemon_with_ui(&dir, "");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard"]);
    wait_until(&captured, &["☾"]);
    let mut writer = master.take_writer().expect("take the pty writer");

    // THE FLIP: dark to light, live — and the file born whole, the
    // leaf the boot's next word.
    writer.write_all(b"0").expect("type 0 into the window");
    wait_until(&captured, &["☀"]);
    let file = std::fs::read_to_string(dir.join("necroproc-setting.toml"))
        .expect("the flip wrote the file");
    assert!(file.contains("default = \"light\""), "{file:?}");

    // THE EAR'S RECEIPT: the write echoes through the ear — the
    // stroke re-resolving and landing the same state (idempotent),
    // the ring speaking the settle.
    open_log_page(&mut writer, &captured);
    wait_until(&captured, &["the settings file settled"]);

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");

    // THE NEXT BOOT WEARS IT: no key pressed — the file's leaf the
    // chain's word, the corner light from the first paint.
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["☀"]);
    let seen = screen_text(&captured);
    assert!(
        !seen.contains("☾"),
        "the boot never wore the pre-flip mode: {seen:?}"
    );

    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");
}

/// THE RADIO'S PERSISTENCE (the user's word): the space on a mode
/// radio moves the session live and stamps the draft's leaf — the
/// save, when it comes, carries the choice into the file, the ear
/// re-landing the same state.
#[test]
fn the_radio_s_choice_persists_through_the_save() {
    let dir = temp_dir("settings-radio");
    let (_daemon, _config) = raise_daemon_with_ui(&dir, "");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard"]);
    let mut writer = master.take_writer().expect("take the pty writer");

    // THE PAGE, THE WALK, THE PANE: four downs to the mode row —
    // the pane opens seated on the boot's dark, the walk lands
    // system, the pick moves the state live (the following state's
    // own mark).
    writer.write_all(b"4").expect("type 4 into the window");
    wait_slide_landed();
    wait_until(&captured, &[" setting ", "theme light: dracula-light"]);
    for _ in 0..4 {
        writer.write_all(b"\x1b[B").expect("type Down");
    }
    wait_until(&captured, &["mode: dark"]);
    writer.write_all(b" ").expect("type space");
    wait_until(&captured, &["● dark"]);
    writer.write_all(b"\x1b[B").expect("type Down");
    wait_until(&captured, &["○ system"]);
    writer.write_all(b" ").expect("type space");
    wait_until(&captured, &["mode: system", "\u{1d400}"]);

    // THE SAVE: the glass carries the stamped leaf — the cursor's
    // walk its own painted fact (Down's frame the gate), the confirm
    // writes, the file speaks the choice (the dispatch's write the
    // loop's own tick — polled, never assumed).
    writer.write_all(b"\r").expect("type enter");
    wait_until(&captured, &["save settings to necroproc-setting.toml?"]);
    writer.write_all(b"\x1b[B").expect("type Down");
    wait_until(&captured, &["> save"]);
    writer.write_all(b"\r").expect("type enter");
    let path = dir.join("necroproc-setting.toml");
    let deadline = std::time::Instant::now() + WAIT_BUDGET;
    let file = loop {
        match std::fs::read_to_string(&path) {
            Ok(file) => break file,
            Err(_) => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the save never wrote: {:?}",
                    screen_text(&captured)
                );
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    };
    assert!(file.contains("default = \"system\""), "{file:?}");

    // THE EAR'S LANDING: the stroke re-resolves the chain — the
    // file's `system` asking the machine, the following state back
    // (the mark never left).
    open_log_page(&mut writer, &captured);
    wait_until(&captured, &["the settings file settled"]);
    writer.write_all(b"0").expect("type 0 into the window");
    wait_until(&captured, &["☀"]);
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread.join().expect("join the capture");
}

/// Poll until a cell's background wears the paint — the save's live
/// landing is the frame after the ear's apply (the background probe
/// at an explicit geometry).
fn wait_until_paint(
    captured: &Arc<Mutex<Vec<u8>>>,
    rows: u16,
    cols: u16,
    row: u16,
    col: u16,
    want: Paint,
) {
    let start = std::time::Instant::now();
    loop {
        if bg_at(captured, rows, cols, row, col) == want {
            return;
        }
        assert!(
            start.elapsed() < WAIT_BUDGET,
            "the cell at {row}×{col} never wore {want:?} — reads {:?}",
            bg_at(captured, rows, cols, row, col),
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
