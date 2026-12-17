//! The daemon's engine across the upgrade (127): the snapshot file is
//! STATE — what a vt100 daemon wrote at its goodbye, the libghostty-vt
//! daemon restores at its boot, byte for byte. The dump's law stayed
//! ours while the engine under it changed, so the on-disk format
//! never noticed.

use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// THE FIXTURE: a snapshot file as the vt100 daemon wrote it — its
/// `capture_dump` over a postgres boot's last thirty-odd rows, the
/// settle tail's stamp in the flow (the dim boundary with U+2500
/// bars), the bare LFs rewritten to CRLF, the relative restore at the
/// end. Generated once through vt100's own capture; a committed file,
/// so the bytes outlive the crate that wrote them.
const VT100_SNAPSHOT: &str = include_str!("fixtures/vt100-daemon.snapshot");

/// THE UPGRADE: the old daemon's file, laid at a fresh daemon's
/// `snapshot_file`, seeds the new engine's screen at boot — history
/// AND viewport, the restore's edge speaking after them — and the
/// new daemon's own goodbye writes the same life back in the same
/// law.
#[test]
fn a_snapshot_file_from_a_vt100_daemon_restores_into_the_new_engine() {
    let dir = temp_e2e_dir("necro127-upgrade-");
    let socket = dir.join("daemon.sock");
    let snapshot = dir.join("postgres.snapshot");
    std::fs::write(&snapshot, VT100_SNAPSHOT).expect("lay the old daemon's snapshot");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, the-new-life-is-up, --stdout-every, 200]\n    snapshot_file: {}\n",
            socket.display(),
            snapshot.display()
        ),
    )
    .expect("write the config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE WHOLE LIFE IS BACK: a row the old screen had scrolled into
    // history, a row of its viewport, and the old stamp — and the
    // restore's edge AFTER them all.
    let (_, dump) = get(&socket, "/processes/postgres/output?history=true");
    for row in [
        "The files belonging to this database system",
        "initdb: warning: enabling \"trust\" authentication",
        "database system is ready to accept connections",
        "server started",
        "dumped to snapshot",
    ] {
        assert!(
            dump.contains(row),
            "'{row}' is in the restored screen: {dump:?}"
        );
    }
    let old_stamp = dump
        .find("dumped to snapshot")
        .expect("the old stamp rode the file");
    let restored_at = dump
        .rfind("restored from snapshot")
        .expect("the restore edge speaks the banner grammar");
    assert!(
        old_stamp < restored_at,
        "the previous life reads as everything-before-the-line: {dump:?}"
    );

    // THE LAW HELD ON THE WAY IN: every LF in the new daemon's own
    // dump is CR-preceded — the same byte law the old file speaks.
    for pair in dump.as_bytes().windows(2) {
        if pair[1] == b'\n' {
            assert_eq!(pair[0], b'\r', "a bare LF in the engine's dump: {dump:?}");
        }
    }

    // A never-summoned process writes nothing at the goodbye — the
    // attempts counter is the birth certificate — so the old file
    // stands until the process has lived.
    let _ = post_json(&socket, "/shutdown", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "the daemon never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        std::fs::read_to_string(&snapshot).expect("the snapshot exists"),
        VT100_SNAPSHOT,
        "a never-summoned process's old file is not rewritten"
    );
    drop(daemon);

    // THE SECOND LIFE: the old file restored, the child's verse after
    // it, and the goodbye's own dump writes it all back — the life,
    // the old stamp, the restore edge, the new stamp — one file, the
    // same law.
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["postgres"]);
    let _ = wait_for_dump(&socket, "postgres", "the-new-life-is-up");
    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "the daemon never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    let file = std::fs::read_to_string(&snapshot).expect("the new daemon's snapshot exists");
    for (row, times) in [
        ("database system is ready to accept connections", 1),
        ("restored from snapshot", 1),
        ("the-new-life-is-up", 1),
        ("dumped to snapshot", 2),
    ] {
        assert_eq!(
            file.matches(row).count(),
            times,
            "'{row}' in the file: {file:?}"
        );
    }
    for pair in file.as_bytes().windows(2) {
        if pair[1] == b'\n' {
            assert_eq!(pair[0], b'\r', "a bare LF in the written file: {file:?}");
        }
    }

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
