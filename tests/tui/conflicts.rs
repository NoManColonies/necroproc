use std::io::Write;

use crate::common::*;
use crate::helpers::*;

#[test]
fn conflict_refusal_names_the_blocker_in_the_footer() {
    let dir = temp_dir("conflict");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let yaml = std::fs::read_to_string(&config).unwrap().replace(
        "processes: []",
        "processes:
  - {name: app, cmd: /bin/sleep, args: ['60'], conflict_with: [peer]}
  - {name: peer, cmd: /bin/sleep, args: ['60']}",
    );
    std::fs::write(&config, yaml).unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    pin_alive(&dir, &socket, "peer");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "app"], &[]);
    wait_until(&captured, &["app · idle"]);
    let mut writer = master.take_writer().unwrap();
    writer.write_all(b"p").unwrap();
    wait_until(&captured, &["pin \"app\"?", "> cancel"]);
    writer.write_all(b"\x1b[A").unwrap();
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").unwrap();
    wait_footer(&captured, "blocked by peer");
    writer.write_all(b"q").unwrap();
    wait_for_exit(&mut child, &captured);
    reader_thread.join().unwrap();
}
