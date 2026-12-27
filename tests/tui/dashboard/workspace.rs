use super::*;
use crate::common::decode::Paint;

#[test]
fn workspace_markers_share_the_cursor_and_keep_folds_across_tabs() {
    let dir = temp_dir("workspace-dashboard");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    std::fs::write(
        &config,
        format!(
            "server: {{socket: {}}}\nincludes: [app.yaml]\n\
         processes: [{{name: root, cmd: /bin/sleep, args: ['60']}}]\n",
            socket.display()
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("app.yaml"),
        "workspace: {name: cool}\nprocesses: [{name: api, cmd: /bin/sleep, args: ['60']}]\n",
    )
    .unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let mut refused = spawn_tui(&dir, &["--process", "root"], &[]);
    wait_until(&refused.captured, &["Workspace for", "cool", "default"]);
    refused
        .master
        .take_writer()
        .unwrap()
        .write_all(b"q")
        .unwrap();
    wait_for_failure(&mut refused.child);
    refused.reader_thread.join().unwrap();
    let output = refused.captured.lock().unwrap();
    let output = String::from_utf8_lossy(&output);
    assert!(output.contains("<workspace>/<name>"));
    assert!(!output.contains("\x1b[?1049h"));
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    let mut writer = master.take_writer().unwrap();
    wait_until(&captured, &["▼ cool", " api ", "root"]);
    let row = line_row_of(&captured, "▼ cool");
    let wait_color = |color: u8, hovered: bool| {
        let start = Instant::now();
        loop {
            let text = screen_text(&captured);
            let line = text.lines().nth(usize::from(row - 1)).unwrap();
            if line.contains('>')
                && line.contains('<') == hovered
                && ['>', '▼', 'c', '<']
                    .into_iter()
                    .filter(|c| hovered || *c != '<')
                    .all(|c| {
                        line.chars().position(|ch| ch == c).is_some_and(|x| {
                            fg_at(&captured, 24, 80, row - 1, x as u16) == Paint::Idx(color)
                        })
                    })
            {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "marker color {color}: {line:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    right_click_at(&mut writer, 10, row);
    wait_until(&captured, &["enter collapse"]);
    wait_color(3, false);
    move_at(&mut writer, 12, row);
    wait_color(6, true);
    click_at(&mut writer, 12, row);
    wait_until(&captured, &["▶\u{fe0e} cool", "enter expand"]);
    assert!(
        !screen_text(&captured)
            .lines()
            .skip(usize::from(row))
            .any(|line| line.contains(" api "))
    );
    writer.write_all(b" pr2").unwrap();
    wait_slide_landed();
    wait_until(&captured, &["live tail"]);
    writer.write_all(b"1").unwrap();
    wait_slide_landed();
    wait_until(&captured, &["enter expand"]);
    writer.write_all(b"\r").unwrap();
    wait_until(&captured, &["▼ cool", "enter collapse"]);
    click_at(&mut writer, 12, row);
    wait_until(&captured, &["enter expand"]);
    click_at(&mut writer, 12, row);
    wait_until(&captured, &["enter collapse"]);
    writer.write_all(b"q").unwrap();
    wait_for_exit(&mut child, &captured);
    reader_thread.join().unwrap();
}

#[test]
fn workspace_streams_share_the_implicit_process_and_resize_seat() {
    let dir = temp_dir("workspace-streams");
    std::fs::create_dir(dir.join("elsewhere")).unwrap();
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    std::fs::write(
        &config,
        format!(
            r#"
server: {{socket: {}, rows: 20, cols: 80}}
includes: [app.yaml]
processes:
  - name: api
    cmd: /bin/sh
    args: ['-c', 'echo root-output; exec /bin/sleep 60']
"#,
            socket.display()
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("app.yaml"),
        r#"
workspace: {name: 'ops & dev', cwd: elsewhere}
processes:
  - name: api
    cmd: /bin/sh
    args: ['-c', 'echo workspace-output; exec /bin/sleep 60']
"#,
    )
    .unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let (status, body) = post_json(
        &socket,
        "/pin",
        r#"{"names":["default/api","ops & dev/api"]}"#,
    );
    assert!(status.contains("200"), "{status}: {body}");
    let mut attach = spawn_window_at(&dir, 24, 80, &["attach", "ops & dev/api"], &[]);
    wait_until(&attach.captured, &["workspace-output"]);
    attach
        .master
        .take_writer()
        .unwrap()
        .write_all(b"q")
        .unwrap();
    wait_for_exit(&mut attach.child, &attach.captured);
    attach.reader_thread.join().unwrap();

    let tail = spawn_tail(&dir, &["default/api", "--history"], &[]);
    wait_until(&tail.captured, &["root-output"]);
    wait_process(&socket, "api", |row| row["geometry"]["rows"] == 24);
    let mut monitor = spawn_tui_at(&dir, 42, 115, &["--process", "api"], &[]);
    wait_screen_at(
        &monitor.captured,
        42,
        115,
        "Warning: Other session is holding",
    );
    wait_screen_at(&monitor.captured, 42, 115, "root-output");
    drop(tail);
    wait_process(&socket, "api", |row| row["geometry"]["cols"] == 115);
    wait_screen_gone_at(&monitor.captured, 42, 115, "Warning");
    monitor
        .master
        .take_writer()
        .unwrap()
        .write_all(b"q")
        .unwrap();
    wait_for_exit(&mut monitor.child, &monitor.captured);
    monitor.reader_thread.join().unwrap();
}
