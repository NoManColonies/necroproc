//! The version dialog on glass: a boot against the stale-daemon
//! fixture (tests/common — a real UDS answering a version that is not
//! the client's own) opens the mismatch's confirm glass as the
//! window's first sight — the fact as title, the rows `restart` /
//! `cancel`, the arrow on cancel. Esc (cancel) ignores the warning and
//! the session proceeds; the restart's dispatch and settle are the
//! unit pins' (the E2E fixture answers the re-raise's probes with the
//! same stale version — the remedy's second half needs the upgraded
//! binary's world, which no single binary can serve).

use std::io::Write as _;

use crate::common::*;
use crate::helpers::*;

/// THE DIALOG AT BOOT, CANCEL'S CONTINUE: the TUI opens against the
/// stale fixture — the glass asks its question as the first sight
/// (the fact naming 0.0.1, the arrow on cancel), Esc ignores the
/// warning, and the session proceeds: the splash yields to the empty
/// world, the window's chrome renders, `q` quits clean.
#[test]
fn the_version_dialog_opens_at_boot_and_cancel_proceeds() {
    let dir = temp_dir("version-dialog");
    let socket = dir.join("fixture.sock");
    spawn_version_fixture(&socket);
    // THE FIXTURE'S BIND: the listener rises on a detached thread, so
    // the gate is a successful connect — a window that beat the bind
    // would find the socket refused, fall into the auto-summon, and
    // die on the missing config (seen once under full-battery load).
    assert!(
        wait_for_socket(&socket),
        "the version fixture binds for the window"
    );

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(
        &dir,
        &[],
        &[("NECROPROC_SOCKET", socket.to_str().expect("utf-8"))],
    );

    // THE GLASS: the mismatch's fact as the title, the two named
    // choices, the arrow on cancel (the ignore is the default).
    wait_until(&captured, &["version mismatch", "restart", "> cancel"]);

    // CANCEL: Esc closes and ignores — the session proceeds on the
    // fixture's empty world.
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until(&captured, &["q quit"]);

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
