//! The bare window's life: the tree alone on the glass — the full
//! window's chrome absent — the footer speaking the rules' grammar
//! (`─══ q quit · ↑/↓ scroll ══─`), the wheel scrolling the
//! overflowing grove, `q` restoring the shell.

use std::io::Write as _;

use crate::common::*;
use crate::helpers::*;

/// THE TREE OPENS BARE: the grove's rows needled, the full window's
/// chrome absent (no strip, no horde census), the footer speaking
/// the rules' grammar (`─══ q quit · ↑/↓ scroll ══─`); the wheel
/// scrolls the
/// overflow (the window saturating at the clamp); `q` restores the
/// shell. The splash dwell waits itself out, as ever.
///
/// The grove is summoned FIRST — the tree is the living story, and
/// the never-summoned render nowhere — one pin invocation for all
/// twenty-six, waited alive on the wire, so the window opens on a
/// settled world.
#[test]
fn the_tree_opens_bare_and_the_wheel_scrolls_it() {
    let dir = temp_dir("bare-tree");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_grove(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");
    let grove: Vec<String> = (1..=26).map(|index| format!("t{index:02}")).collect();
    let names: Vec<&str> = grove.iter().map(String::as_str).collect();
    pin_alive_all(&dir, &socket, &names);

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tree(&dir, &[], &[]);

    // THE BARE GLASS: the grove's first row and the footer — the
    // rules' own grammar, the `═` fill running the row — with NO
    // chrome beside them: the strip's labels and the horde's census
    // exist only in the full window.
    wait_until(&captured, &["t01", "─══ q quit · ↑/↓ scroll ══"]);
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("[1] dashboard"),
        "no strip on the bare glass: {screen:?}"
    );
    assert!(
        !screen.contains("[2] monitor"),
        "no strip label on the bare glass"
    );
    assert!(
        !screen.contains("● 26 alive"),
        "no horde census on the bare glass: {screen:?}"
    );
    // THE OVERFLOW: twenty-six rows over a twenty-three-row body —
    // the first row at the top, the last waiting below the fold.
    assert!(screen.contains("t01"), "the grove's first row: {screen:?}");
    assert!(
        !screen.contains("t26"),
        "the last row waits below the fold: {screen:?}"
    );

    // THE WHEEL SCROLLS: one notch is three rows, and the window's
    // whole slack is three (26 rows, 23 visible) — the full scroll
    // lands in one gesture: the first rows away, the last row up.
    let mut writer = master.take_writer().expect("take the pty writer");
    wheel(&mut writer, 1, false);
    wait_until(&captured, &["t26"]);
    let scrolled = screen_text(&captured);
    assert!(
        !scrolled.contains("t01"),
        "the first rows scrolled away: {scrolled:?}"
    );

    // And the wheel back up returns the top.
    wheel(&mut writer, 1, true);
    wait_until(&captured, &["t01"]);

    // `q` restores the shell: the window exits, the reader thread
    // survives to the end.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
