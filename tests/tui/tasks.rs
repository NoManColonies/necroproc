use crate::common::*;
use crate::helpers::*;
use std::io::Write;
use std::process::Command;
use std::process::Stdio;

#[test]
fn tasks_refresh_across_windows_and_keep_their_trails() {
    let dir = temp_dir("tree-tasks");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let tool = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            r#"
server: {{socket: {}}}
categories: [ops]
processes:
  - {{name: store, cmd: {tool}}}
  - {{name: db, cmd: {tool}, depends_on: [store]}}
tasks:
  - name: job
    depends_on: [db]
    cmd: {tool}
    args: [--read-stdin, --exit-after, '0']
    categories: [ops]
    before_init: [{{cmd: /bin/echo, args: [retained]}}]
  - {{name: other, cmd: /bin/false}}
  - {{name: unseen, cmd: /bin/true}}
"#,
            socket.display()
        ),
    )
    .unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let bare = spawn_tree(&dir, &[], &[("NECROPROC_GLYPHS", "ascii")]);
    let dash = spawn_tui_at(&dir, 42, 200, &[], &[("NECROPROC_GLYPHS", "nerd-font")]);
    let mut tree_keys = bare.master.take_writer().unwrap();
    let mut dash_keys = dash.master.take_writer().unwrap();
    let both = |needle| {
        wait_until(&bare.captured, &[needle]);
        wait_screen_at(&dash.captured, 42, 200, needle);
    };
    let gone = |needle| {
        wait_until_gone(&bare.captured, needle);
        wait_screen_gone_at(&dash.captured, 42, 200, needle);
    };
    both("── processes ──");
    gone("── tasks ");
    tree_keys.write_all(b"r").unwrap();
    wait_until(&bare.captured, &["no finished tasks to refresh"]);
    tree_keys.write_all(b"\x1b[B").unwrap();
    let cli = |verb, name| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_necroproc"));
        cmd.current_dir(&dir)
            .env_clear()
            .env("HOME", &*dir)
            .env("PATH", "/usr/bin:/bin")
            .args([verb, name, "--config", config.to_str().unwrap()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        cmd
    };
    let mut job = cli("exec", "job").spawn().unwrap();
    both("── tasks ──");
    both("● job · alive · pid ");
    both("  ● db · ");
    both("    ● store · ");
    job.stdin.take().unwrap().write_all(b"finish\n").unwrap();
    assert!(job.wait().unwrap().success());
    both("○ job · done");
    gone("● store · ");
    gone("unseen");
    assert!(!cli("exec", "other").output().unwrap().status.success());
    both("other · crashed");
    // Table -> Categories -> first category -> Tree.
    dash_keys.write_all(b"\t\x1b[B\t").unwrap();
    wait_screen_gone_at(&dash.captured, 42, 200, "other · crashed");
    both("○ job · done");
    both("r refresh");
    dash_keys.write_all(b"r").unwrap();
    gone("── tasks ");
    gone("other · crashed");
    gone("r refresh");
    let trail = cli("inspect", "job").output().unwrap();
    assert!(String::from_utf8_lossy(&trail.stdout).contains("retained"));
    let mut job = cli("exec", "job").spawn().unwrap();
    both("● job · alive");
    // Only the task belongs to ops. Its full branch still follows it.
    both("    ● store · ");
    assert!(cli("abort", "job").output().unwrap().status.success());
    assert!(!job.wait().unwrap().success());
    gone("── tasks ");
    let mut job = cli("exec", "job").spawn().unwrap();
    job.stdin.take().unwrap().write_all(b"again\n").unwrap();
    assert!(job.wait().unwrap().success());
    both("○ job · done");
    tree_keys.write_all(b"r").unwrap();
    gone("── tasks ");
    tree_keys.write_all(b"q").unwrap();
    dash_keys.write_all(b"q").unwrap();
    for mut window in [bare, dash] {
        wait_for_exit(&mut window.child, &window.captured);
        window.reader_thread.join().unwrap();
    }
}
