use std::io::Write as _;

use crate::common::*;
use crate::helpers::*;
use crate::screen::bold_at;
use crate::screen::dim_at;

#[test]
fn circles_are_bold_on_the_terminal_including_both_pulse_frames() {
    let dir = temp_dir("bold-circles");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    // Hold api in Rising for both pulse frames, leaving postgres idle.
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\nprocesses:\n\
             \x20 - {{name: api, cmd: /bin/sleep, args: ['60'], check: {{timeout: 2s}}}}\n\
             \x20 - {{name: postgres, cmd: /bin/sleep, args: ['60']}}\n",
            socket.display()
        ),
    )
    .unwrap();
    let daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);
    let mut writer = master.take_writer().unwrap();

    // Keep the text and the attributes on the same frame, even mid-pulse.
    let check = |needle: &str, dim: bool| {
        let start = std::time::Instant::now();
        loop {
            let screen = decode::screen(&captured.lock().unwrap(), 24, 80);
            let text = screen.text();
            for (row, line) in text.lines().enumerate() {
                if let Some((prefix, _)) = line.split_once(needle) {
                    let col = prefix.chars().count() as u16;
                    assert!(bold_at(&screen, row as u16, col), "{needle}: {text}");
                    assert_eq!(dim_at(&screen, row as u16, col), dim, "{needle}: {text}");
                    if needle.ends_with("idle") || needle.ends_with("alive") {
                        assert!(!bold_at(&screen, row as u16, col + 2), "{text}");
                        assert_eq!(dim_at(&screen, row as u16, col + 2), dim, "{text}");
                    }
                    return;
                }
            }
            assert!(start.elapsed() < WAIT_BUDGET, "missing {needle}: {text}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    wait_until(&captured, &["api · idle"]);
    check("○ 2 idle", true);
    writer.write_all(b"\t").unwrap();
    check("◌ postgres", true);
    writer.write_all(b"\x1b").unwrap();
    wait_until_gone(&captured, "◌ postgres");
    writer.write_all(b"p").unwrap();
    wait_until(&captured, &["pin \"api\"?"]);
    writer.write_all(b"\x1b[A\r").unwrap();
    wait_until(&captured, &["pin · api", " · rising"]);
    check("○ api", false);
    check("◉ api", false);
    wait_until(&captured, &["● 1 alive"]);
    writer.write_all(b"\x1b").unwrap();
    wait_until_gone(&captured, "pin · api");
    check("● 1 alive", false);
    check("○ 1 idle", true);
    writer.write_all(b"4").unwrap();
    wait_slide_landed();
    wait_until(&captured, &["theme light: dracula-light"]);
    writer.write_all(b"\x1b[B\x1b[B ").unwrap();
    check("● dracula-light", false);
    check("○ gruvbox-light", false);
    writer.write_all(b"\x1b").unwrap();
    wait_until_gone(&captured, "○ gruvbox-light");
    writer.write_all(b"q").unwrap();
    wait_for_exit(&mut child, &captured);
    reader_thread.join().unwrap();
    drop(daemon);
    std::fs::remove_dir_all(dir).unwrap();
}
