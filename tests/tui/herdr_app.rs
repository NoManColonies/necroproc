//! The Herdr App door on glass, black-box: the TUI inside a
//! herdr-core terminal — `HC_TERMINAL_ID` present, the config's
//! sibling flag alone opened — speaking the forest as OSC 7501 into
//! the terminal it lives in. The protocol's bytes pass the terminal's
//! parser without touching the grid, so the assertions ride the RAW
//! captured stream: the frames extracted whole, the raise's idle, the
//! restart's working (progress riding it), the idle fallback, the
//! crash's error with the summary riding base64 msg — and the silent
//! faces (the config off, the env absent) leaving not one sequence.
//! No goodbye: the program's exit is core's own clear.

use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The dir's config: the socket, one slow-checking process, the App
/// flag written only when asked — the TUI door's `enabled` leaf
/// deliberately absent, the sibling flag opening its door alone.
fn write_config(dir: &Path, socket: &Path, app_enabled: bool) -> PathBuf {
    let config = dir.join("necroproc.yaml");
    let integration = if app_enabled {
        "\nintegration:\n  herdr:\n    app:\n      enabled: true\n"
    } else {
        ""
    };
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: api\n    cmd: /bin/sh\n    args: [-c, 'sleep 5; echo up; sleep 300']\n    check:\n      log:\n        pattern: up\n        timeout: 8s\n{integration}",
            socket.display()
        ),
    )
    .expect("write the temp config");
    config
}

/// The restart verb, spoken the way a user speaks it (the scrubbed
/// env, the dir's config). The walk holds mid-air on the slow check.
fn restart_verb(dir: &Path, name: &str) {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"));
    command.arg("restart").arg(name).current_dir(dir);
    command
        .env_clear()
        .env("HOME", dir)
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", dir);
    let done = command.output().expect("run the restart verb");
    assert!(
        done.status.success(),
        "the restart verb succeeds: {}",
        String::from_utf8_lossy(&done.stderr)
    );
}

/// The introducer and the terminator the protocol writes.
const INTRODUCER: &[u8] = b"\x1b]7501;";
const TERMINATOR: &[u8] = b"\x1b\\";

fn window_at(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Every 7501 frame's payload so far, in wire order — introducer and
/// terminator stripped, the bytes between them as text (the payloads
/// are pure ASCII). A frame whose terminator has not landed yet is
/// torn, not read.
fn frames_of(captured: &Arc<Mutex<Vec<u8>>>) -> Vec<String> {
    let guard = captured.lock().expect("the capture lock");
    let mut frames = Vec::new();
    let mut rest = &guard[..];
    while let Some(at) = window_at(rest, INTRODUCER) {
        let after = &rest[at + INTRODUCER.len()..];
        match window_at(after, TERMINATOR) {
            Some(end) => {
                frames.push(String::from_utf8_lossy(&after[..end]).into_owned());
                rest = &after[end + TERMINATOR.len()..];
            }
            None => break,
        }
    }
    frames
}

/// Poll until some frame carries the needle, returned whole.
fn wait_frame(captured: &Arc<Mutex<Vec<u8>>>, needle: &str) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let frames = frames_of(captured);
        if frames.iter().any(|frame| frame.contains(needle)) {
            return frames;
        }
        assert!(
            Instant::now() < deadline,
            "the stream never spoke {needle:?} — frames so far: {:?}",
            frames_of(captured)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn count_frames(frames: &[String], needle: &str) -> usize {
    frames.iter().filter(|frame| frame.contains(needle)).count()
}

/// The raise's word, exact: idle, the app named, nothing else riding.
const RAISE_IDLE: &str = "state=idle:app=necroproc";
/// The working word, exact: one process in motion shares all of it.
const WORKING: &str = "state=working:progress=100:app=necroproc";
/// The crash's word, exact: the summary riding base64 msg
/// (`1 crashed`), no progress.
const CRASHED: &str = "state=error:app=necroproc:msg=MSBjcmFzaGVk";

#[test]
fn the_app_hears_the_forest_from_raise_to_crash() {
    let dir = temp_dir("herdr-app-arc");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket, true);

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // THE SIBLING FLAG ALONE: no HERDR_* env at all, no fake herdr
    // binary — the CLI door's config leaf is absent, so even a pane
    // env would open nothing. The core terminal's id rides alone.
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[("HC_TERMINAL_ID", "t1")]);
    wait_until(&captured, &["[1] dashboard"]);

    // THE RAISE'S FIRST REPORT: the empty forest at rest is idle.
    let frames = wait_frame(&captured, RAISE_IDLE);
    assert_eq!(
        count_frames(&frames, RAISE_IDLE),
        1,
        "the raise: {frames:?}"
    );

    // THE PIN: the spawn lands fast, and a running service is not
    // progress — whatever blink the spawn gave, the forest rests
    // idle again before the walk below.
    pin_alive(&dir, &socket, "api");

    // THE RESTART: the walk holds the registry mid-air for seconds —
    // the working word deterministic (one process in motion shares
    // all of it). Once done — the process still ALIVE — the word
    // falls back to idle: the raise's idle and the fallback's.
    restart_verb(&dir, "api");
    let frames = wait_frame(&captured, WORKING);
    assert!(
        count_frames(&frames, RAISE_IDLE) >= 1,
        "the raise: {frames:?}"
    );
    wait_process(&socket, "api", |row| row["state"] == "alive");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let frames = frames_of(&captured);
        if count_frames(&frames, RAISE_IDLE) >= 2 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the word never fell back to idle: {:?}",
            frames_of(&captured)
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // THE KILL: an external death the daemon witnesses — the
    // protocol's honest failure word, the summary riding msg, no
    // progress — spoken ONCE (the change-only law: the same word
    // twice is silence).
    let snapshot = processes_json(&socket);
    let pid = snapshot["processes"]
        .as_array()
        .expect("processes array")
        .iter()
        .find(|row| row["name"] == "api")
        .and_then(|row| row["pid"].as_u64())
        .expect("the api's pid");
    std::process::Command::new("/bin/kill")
        .arg("-9")
        .arg(pid.to_string())
        .output()
        .expect("kill the api");
    wait_process(&socket, "api", |row| row["state"].get("crashed").is_some());
    let frames = wait_frame(&captured, CRASHED);
    assert_eq!(count_frames(&frames, CRASHED), 1, "the crash: {frames:?}");

    // THE QUIT, NO GOODBYE: the program's exit is core's own clear —
    // the door carries no parting word, and no gate shut ever fired
    // one mid-session either.
    let writer = master.take_writer().expect("take the pty writer");
    let mut writer = writer;
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);

    // THE RECORD, READ WHOLE: every frame adjacent-distinct (the
    // change-only law on glass), no clear anywhere, the crash the
    // last word.
    let frames = frames_of(&captured);
    assert!(
        frames.windows(2).all(|pair| pair[0] != pair[1]),
        "no word repeats: {frames:?}"
    );
    assert_eq!(
        count_frames(&frames, "state=clear"),
        0,
        "no goodbye: {frames:?}"
    );
    assert_eq!(
        frames.last().map(String::as_str),
        Some("state=error:app=necroproc:msg=MSBjcmFzaGVk"),
        "the crash is the last word: {frames:?}"
    );

    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn the_disabled_app_records_nothing() {
    let dir = temp_dir("herdr-app-off");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket, false);

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // The config's integration section absent, the terminal id
    // present: the config gate shut, the stream stays clean.
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[("HC_TERMINAL_ID", "t1")]);
    wait_until(&captured, &["[1] dashboard"]);

    pin_alive(&dir, &socket, "api");
    std::thread::sleep(Duration::from_millis(500));
    let writer = master.take_writer().expect("take the pty writer");
    let mut writer = writer;
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    assert!(
        window_at(&captured.lock().expect("the capture lock"), INTRODUCER).is_none(),
        "the disabled face writes nothing"
    );

    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn the_outside_core_face_records_nothing() {
    let dir = temp_dir("herdr-app-nocore");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket, true);

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // The flag enabled, the terminal id absent — no core terminal,
    // silence.
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard"]);

    pin_alive(&dir, &socket, "api");
    std::thread::sleep(Duration::from_millis(500));
    let writer = master.take_writer().expect("take the pty writer");
    let mut writer = writer;
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    assert!(
        window_at(&captured.lock().expect("the capture lock"), INTRODUCER).is_none(),
        "the outside face writes nothing"
    );

    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
