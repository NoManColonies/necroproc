//! The shutdown's whole walk: `s` opens the confirm glass (cursor
//! born on cancel), Esc closes without a wire, and the confirm's
//! Enter fires the goodbye — the window exits clean, prints the
//! CLI's finish line on the ordinary terminal, and the daemon
//! process itself dies (the shutdown tests' poll pattern).

use std::io::Write as _;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

#[test]
fn s_confirms_then_shuts_the_daemon_down_and_the_window_follows() {
    let dir = temp_dir("shutdown");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // Startup: the dashboard's footer speaks the goodbye's leg (the
    // reserved slot claiming itself).
    wait_until(&captured, &["q quit", "s shutdown"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // `s` opens the confirm: the question as title, the two rows,
    // and the arrow BORN ON CANCEL — the bare Enter is always the
    // safe close.
    writer.write_all(b"s").expect("type s into the window");
    wait_until(&captured, &[" shut down the daemon? ", "> cancel"]);

    // Esc closes without a wire: the glass leaves, the window
    // stands (the footer back, the daemon alive beneath).
    writer.write_all(b"\x1b").expect("type esc into the window");
    wait_until_gone(&captured, " shut down the daemon? ");
    wait_until(&captured, &["q quit", "s shutdown"]);
    assert!(
        !daemon.exited(),
        "the cancel closed without firing the wire"
    );

    // Again — this time the walk plus the Enter: the cursor born on
    // cancel steps up to confirm, and the goodbye fires.
    writer.write_all(b"s").expect("type s into the window");
    wait_until(&captured, &[" shut down the daemon? ", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");

    // The window exits clean, and the ordinary terminal receives the
    // finish line — the CLI's exact wording rides the raw capture
    // (printed after the shell restored, on the main screen).
    wait_for_exit(&mut child, &captured);
    let _ = reader_thread.join();
    let raw = captured.lock().expect("the capture lock").clone();
    let goodbye = String::from_utf8_lossy(&raw).into_owned();
    assert!(
        goodbye.contains("daemon shut down"),
        "the finish line lands on the ordinary terminal: {goodbye:?}"
    );

    // THE DAEMON DIES: the shutdown tests' poll — the goodbye's
    // arrival IS the settle, so the process is already on its way
    // out; the poll only proves it arrived.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut exited = false;
    while Instant::now() < deadline {
        if daemon.exited() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(exited, "the daemon process itself must exit");

    let _ = std::fs::remove_dir_all(&dir);
}
