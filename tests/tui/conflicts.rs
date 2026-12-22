use std::io::Write;

use crate::common::*;
use crate::helpers::*;

#[test]
fn preset_swap_shows_the_named_peer_wait_in_the_footer() {
    let dir = temp_dir("conflict-hold");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let yaml = std::fs::read_to_string(&config).unwrap().replace(
        "processes: []",
        r#"processes:
  - name: app
    presets:
      - {name: shared, cmd: /bin/sleep, args: ['60'], depends_on: [peer]}
      - {name: solo, cmd: /bin/sh, args: [-c, 'echo SOLO-LIVE; sleep 60'], conflict_with: [peer]}
  - name: peer
    cmd: /bin/sleep
    args: ['60']
    post_cleanup:
      - cmd: /bin/sh
        args: [-c, 'until test -f go; do sleep 0.05; done']
        timeout: 10s"#,
    );
    std::fs::write(&config, yaml).unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    pin_alive(&dir, &socket, "app");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "app"], &[]);
    wait_until(&captured, &["shared"]);
    let mut writer = master.take_writer().unwrap();
    writer.write_all(b" ").unwrap();
    wait_until(&captured, &["presets · app"]);
    writer.write_all(b"\x1b[B\r").unwrap();
    wait_footer(&captured, "waiting-new-deps");
    std::fs::write(dir.join("go"), "").unwrap();
    wait_process(&socket, "app", |p| {
        p["active_preset"] == "solo" && p["state"] == "alive"
    });
    // The live output can already be visible behind the dialog.
    // Wait for Esc to dismiss it before sending the next key.
    wait_until(&captured, &["pin · app", "SOLO-LIVE"]);
    writer.write_all(b"\x1b").unwrap();
    wait_until_gone(&captured, "pin · app");
    writer.write_all(b"q").unwrap();
    wait_for_exit(&mut child, &captured);
    reader_thread.join().unwrap();
}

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
