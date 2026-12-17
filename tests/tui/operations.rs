//! THE OPERATIONS THROBBER, black-box: the horde summary line's
//! background bucket — the walk-throbber itself (the progress
//! dialog's rolled spinner face) beside `N Pending background
//! task(s)` — speaking the operations registry's count on the real
//! glass. The feed's seed-on-connect (the window boots while an
//! operation is already in flight and counts it from frame one), the
//! honest pluralization, the face's cycle turning on the shared tick
//! while the registry holds anything, and the whole bucket — glyph
//! and label alike — gone the moment the registry empties. The
//! operations ride STREAMED verbs issued from outside the window
//! (the face that broadcasts registers); the window is pure audience
//! — passive chrome, no keybind ever pressed.

use std::io::Write as _;
use std::time::Duration;

use crate::common::*;
use crate::helpers::*;

/// Two slow-raising processes: each check proves itself on a word a
/// real 5s in, so every restart walk sits mid-air for seconds — the
/// window's boot (fork/exec-bound, seconds under suite load) always
/// lands inside it, the seed reading a registry that still holds
/// both operations.
fn write_ops_config(dir: &std::path::Path, socket: &std::path::Path) -> std::path::PathBuf {
    let config = dir.join("necroproc.yaml");
    let process = |name: &str| {
        format!(
            "  - name: {name}\n    cmd: /bin/sh\n    args: [-c, 'sleep 5; echo up; sleep 30']\n    check:\n      log:\n        pattern: up\n        timeout: 8s\n"
        )
    };
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n{}{}",
            socket.display(),
            process("api"),
            process("web"),
        ),
    )
    .expect("write the temp config");
    config
}

/// `the window boots into a mid-air operation and counts it from
/// frame one; the beat frame walks; the bucket vanishes when the
/// registry empties.` Two overlapping streamed restarts speak the
/// plural; the label is gone when both walks land.
#[test]
fn the_summary_line_counts_the_registry_from_boot_to_empty() {
    let dir = temp_dir("operations");
    let socket = dir.join("daemon.sock");
    let config = write_ops_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world stands up (the plain pin face registers nothing —
    // the rite below is the registered voice).
    pin_alive_all(&dir, &socket, &["api", "web"]);
    wait_process(&socket, "api", |p| p["state"] == "alive");
    wait_process(&socket, "web", |p| p["state"] == "alive");

    // TWO STREAMED RESTARTS, overlapping mid-air: each operation
    // registers (validated names its target), the walks run in the
    // daemon's own tasks, and the registry holds both.
    let (_issuer_api, head_api, first_api) = open_progress(&socket, "/processes/api/restart", "{}");
    assert!(head_api.contains("200"), "{head_api}");
    assert!(
        first_api.contains("validated") && first_api.contains("api"),
        "the walk accepted its target: {first_api}"
    );
    let (_issuer_web, head_web, first_web) = open_progress(&socket, "/processes/web/restart", "{}");
    assert!(head_web.contains("200"), "{head_web}");
    assert!(
        first_web.contains("validated") && first_web.contains("web"),
        "the walk accepted its target: {first_web}"
    );

    // THE WINDOW BOOTS INTO THE MID-AIR WORK: the seed-on-connect
    // law — the subscription opens with the registry's snapshot, and
    // the summary line counts BOTH operations from frame one,
    // pluralized honestly.
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["2 Pending background tasks"]);

    // THE CADENCE'S WALK: the background glyph turns the
    // walk-throbber's face — the classic four-stroke cycle — one
    // stroke per pulse while the registry holds anything. The caller
    // cannot know which stroke a poll catches (the world tick is
    // shared with every pulsing surface); the CYCLE is the
    // assertion: two distinct strokes seen riding the label.
    let mut seen: Vec<&str> = Vec::new();
    let start = std::time::Instant::now();
    while seen.len() < 2 {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the background throbber never walked its cycle: {seen:?}"
        );
        let screen = screen_text(&captured);
        for stroke in ["- ", "\\ ", "| ", "/ "] {
            let needle = format!("{stroke}2 Pending background tasks");
            if screen.contains(&needle) && !seen.contains(&stroke) {
                seen.push(stroke);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE WALKS LAND: the registry empties and the whole bucket —
    // glyph and label alike — is gone. The restarted pair stand
    // alive again (the horde line's own buckets carry on).
    wait_until_gone(&captured, "Pending background task");
    wait_process(&socket, "api", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    wait_process(&socket, "web", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });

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

/// `o` OPENS THE REGISTRY'S GLASS, two sessions on one daemon: the
/// aimed session issues its own restart (`r` — the local dialog
/// rising at `validated`), an external streamed restart holds `web`
/// mid-air beside it, and the second session's `o` shows BOTH — the
/// foreign operation rendering identically to the local one, the
/// rule fill separating the blocks. A section that concludes freezes
/// in place and STAYS while the other still runs; the close is the
/// flush (the re-open seeds the in-flight set alone); the empty
/// registry refuses the keybind with the footer note.
#[test]
fn the_operation_summary_shows_the_registry_per_session() {
    let dir = temp_dir("summary");
    let socket = dir.join("daemon.sock");
    let config = write_ops_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the windows");

    // The world stands up before any window boots.
    pin_alive_all(&dir, &socket, &["api", "web"]);
    wait_process(&socket, "api", |p| p["state"] == "alive");
    wait_process(&socket, "web", |p| p["state"] == "alive");

    // SESSION A: the aimed monitor — the restart key's own screen.
    let mut session_a = spawn_tui(&dir, &["--process", "api"], &[]);
    wait_until(&session_a.captured, &["2 alive"]);

    // SESSION B: the plain dashboard, a pure audience for the
    // registry.
    let mut session_b = spawn_tui(&dir, &[], &[]);
    wait_until(&session_b.captured, &["2 alive"]);

    let mut b_writer = session_b.master.take_writer().expect("take the pty writer");
    let mut a_writer = session_a.master.take_writer().expect("take the pty writer");

    // THE LOCAL WALK, FIRST: A issues its own restart — the confirm
    // asks, the walk-up-plus-Enter fires it (the cursor is BORN ON
    // CANCEL), the dialog rises at `validated`.
    a_writer
        .write_all(b"r")
        .expect("type r into the aimed window");
    wait_until(&session_a.captured, &["restart \"api\"?"]);
    a_writer.write_all(b"\x1b[A\r").expect("fire the confirm");
    wait_until(&session_a.captured, &[" restart · api "]);
    wait_until(&session_a.captured, &["1 Pending background task"]);

    // THE FOREIGN WALK, a breath behind: `web`'s restart held
    // mid-air from OUTSIDE any window — the walks land ~2s apart,
    // so each conclusion is its own observable beat (registered
    // together they would land together and blur).
    std::thread::sleep(Duration::from_secs(2));
    let (_issuer_web, head_web, first_web) = open_progress(&socket, "/processes/web/restart", "{}");
    assert!(head_web.contains("200"), "{head_web}");
    assert!(
        first_web.contains("validated") && first_web.contains("web"),
        "the walk accepted its target: {first_web}"
    );
    wait_until(&session_a.captured, &["2 Pending background tasks"]);
    wait_until(&session_b.captured, &["2 Pending background tasks"]);

    // B OPENS THE SUMMARY: both sections ride one glass — the
    // foreign and the local speaking the same words — the rule fill
    // between them.
    b_writer.write_all(b"o").expect("type o into the window");
    wait_until(&session_b.captured, &[" operations "]);
    wait_until(&session_b.captured, &[" restart · web "]);
    wait_until(&session_b.captured, &[" restart · api "]);
    wait_until(&session_b.captured, &["════"]);

    // THE LOCAL WALK LANDS FIRST: the registry drops to one — and
    // api's section FREEZES in place, still on the glass beside the
    // live one (the server's snapshot is free to forget; the client
    // keeps the rendered section).
    wait_until(&session_b.captured, &["1 Pending background task"]);
    wait_until(&session_b.captured, &[" restart · api "]);

    // THE CLOSE IS THE FLUSH: Esc, then a re-open seeds the
    // in-flight set alone — api's frozen section is gone, web's
    // live one remains.
    b_writer.write_all(b"\x1b").expect("close the glass");
    wait_until_gone(&session_b.captured, " operations ");
    b_writer.write_all(b"o").expect("reopen the glass");
    wait_until(&session_b.captured, &[" restart · web "]);
    wait_until_gone(&session_b.captured, " restart · api ");

    // THE FOREIGN WALK LANDS: the registry empties, the web section
    // freezes and stays — the frozen exit's own law.
    wait_until_gone(&session_b.captured, "Pending background task");
    wait_until(&session_b.captured, &[" restart · web "]);

    // THE EMPTY REGISTRY REFUSES: Esc, then `o` — the footer note
    // speaks, no glass rises.
    b_writer.write_all(b"\x1b").expect("close the glass");
    wait_until_gone(&session_b.captured, " operations ");
    b_writer.write_all(b"o").expect("type o into the window");
    wait_footer(&session_b.captured, "no operations in flight");

    // A's stilled dialog still owns the keys — `q` waits behind the
    // close — so Esc retires the glass first, and the bytes sit far
    // enough apart that the parser reads a lone Esc (a fast follow-up
    // byte reads as Alt).
    a_writer.write_all(b"\x1b").expect("close the local dialog");
    wait_until_gone(&session_a.captured, " restart · api ");
    a_writer
        .write_all(b"q")
        .expect("type q into the aimed window");
    wait_for_exit(&mut session_a.child, &session_a.captured);
    b_writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut session_b.child, &session_b.captured);
    session_a
        .reader_thread
        .join()
        .expect("the reader thread survives the run");
    session_b
        .reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
