//! The keybind catalog on glass: `?` raises the active page's
//! listing, the section needles speaking from the static catalog,
//! the footer blank under the read-only glass, the corner naming
//! the close — `?` itself toggling the glass — and Esc returning
//! the live footer.

use std::io::Write as _;

use crate::common::*;
use crate::helpers::*;

/// THE CATALOG'S ARC: `?` opens on the monitor page (the aimed
/// landing) — the listing names its surfaces (Monitor, Output) and
/// speaks a word the live footer NEVER carries at this width (the
/// catalog's `g     category` — the footer's own leg yields at this
/// width, the catalog is unconditional) — with the corner's
/// `esc close` riding and the footer blank (nothing the catalog
/// NAMES answers while the glass owns the keys). `?` itself is the
/// one exception — the toggle: a second press closes the glass, the
/// live footer returning, and a third raises it again. Esc closes;
/// the live footer returns.
#[test]
fn the_keybind_catalog_opens_speaks_and_esc_returns_the_live_footer() {
    let dir = temp_dir("keybind-catalog");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_forest(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);
    wait_until(&captured, &["api · idle", "q quit"]);

    let mut writer = master.take_writer().expect("take the pty writer");
    // `?` OPENS: the catalog rises — the title, both surfaces'
    // headers, and the catalog-only word speaking together.
    writer.write_all(b"?").expect("type ? into the window");
    wait_until(
        &captured,
        &[
            "keybinds",
            "Monitor",
            "Output",
            "g     category",
            "esc close",
        ],
    );

    // THE FOOTER'S TRUTH UNDER THE GLASS: nothing the catalog names
    // answers — the footer blanks whole.
    let footer = footer_text(&captured);
    assert_eq!(footer, "", "the catalog blanks the footer");

    // THE TOGGLE: `?` a second time closes the glass — the live
    // footer returns — and a third raises the catalog again.
    writer
        .write_all(b"?")
        .expect("type ? again to toggle close");
    wait_until_gone(&captured, "keybinds");
    wait_until(&captured, &["q quit"]);
    writer
        .write_all(b"?")
        .expect("type ? a third time to re-open");
    wait_until(&captured, &["keybinds", "esc close"]);

    // ESC CLOSES: the live footer returns, the glass gone.
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "keybinds");
    wait_until(&captured, &["q quit"]);

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
