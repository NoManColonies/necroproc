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
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n{}{}",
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
