#[cfg(not(target_os = "macos"))]
#[test]
fn config_open_is_bold_and_inert_in_both_themes() {
    use crate::common::*;
    use crate::helpers::*;
    use std::io::Write;
    let dir = temp_dir("seal-footer");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    for (theme, icon) in [("ascii", "\u{25cb}"), ("nerd-font", "\u{f2fc}")] {
        let mut tui = spawn_tui_at(&dir, 24, 80, &[], &[("NECROPROC_GLYPHS", theme)]);
        let mut keys = tui.master.take_writer().unwrap();
        let tail = format!("{icon} Config open    v{}", env!("CARGO_PKG_VERSION"));
        wait_until(&tui.captured, &[&tail]);
        let col = 80 - 16 - (env!("CARGO_PKG_VERSION").len() as u16 + 3);
        let screen = decode::screen(&tui.captured.lock().unwrap(), 24, 80);
        assert!(crate::screen::bold_at(&screen, 23, col));
        assert!(!crate::screen::bold_at(&screen, 23, col + 2));
        write!(keys, "\x1b[<0;{};24M\x1b[<0;{};24M2", col + 1, col + 5).unwrap();
        wait_until(&tui.captured, &[&tail, "tab procs"]);
        keys.write_all(b"q").unwrap();
        wait_for_exit(&mut tui.child, &tui.captured);
        tui.reader_thread.join().unwrap();
    }
}
