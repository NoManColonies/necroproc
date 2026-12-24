use crate::common::*;
use crate::helpers::*;
use std::io::Write;
use std::process::Stdio;

#[test]
fn tasks_pipe_the_last_init_hook_into_a_stdin_closed_behind_it() {
    let dir = temp_e2e_dir("tasks-pipe-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("config.yaml");
    std::fs::write(
        &config,
        format!(
            r#"
server: {{socket: {}}}
tasks:
  - name: redirecter
    cmd: cat
    cwd: "~"
    before_init: [{{cmd: /bin/echo, args: ["Hello world!"], stdout_piped_to: stdin}}]
  - name: chain
    before_init:
      - {{cmd: /bin/echo, args: [TASK_COLOR=blue], stdout_piped_to: stdin}}
      - {{cmd: /bin/cat, stdout_piped_to: env_bequest}}
      - {{cmd: /bin/echo, args: ["hook-$TASK_COLOR"], stdout_piped_to: stdin}}
    cmd: /bin/sh
    args: ["-c", 'read line; printf "got:%s:%s\n" "$$TASK_COLOR" "$$line"; exit 3']
  - name: long
    cmd: wc
    args: [-c]
    before_init: [{{cmd: /bin/sh, args: [-c, "printf 'x%.0s' $$(seq 6000)"], stdout_piped_to: stdin}}]
"#,
            socket.display()
        ),
    )
    .unwrap();
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let path = config.to_str().unwrap();

    // The executor's stdin stays OPEN: only the hook's EOF can end `cat`.
    // The value shows twice — the hook's banner, then `cat`'s copy — never
    // a third time as the terminal's echo of "typed" bytes.
    let mut child = spawn_cli(&dir, &["exec", "redirecter", "--config", path], &[])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let held = child.stdin.take().unwrap();
    let status = wait_exit(&mut child, 8);
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(status.success(), "{text}");
    assert_eq!(text.matches("Hello world!").count(), 2, "{text}");
    drop(held);

    // A bequest before the pipe; the executor's typed line never joins.
    let mut child = spawn_cli(&dir, &["exec", "chain", "--config", path], &[])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"typed-by-executor\n")
        .unwrap();
    let status = wait_exit(&mut child, 8);
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(status.code(), Some(3), "{text}");
    assert!(
        text.contains("got:blue:hook-blue") && !text.contains("typed-by-executor"),
        "{text}"
    );
    assert!(
        text.contains("before-init #3") && !text.contains("pre-spawn"),
        "{text}"
    );

    // Past the terminal's line cap: no canonical buffer trims a pipe.
    let out = run_cli(&dir, &["exec", "long", "--config", path]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("6000"), "{text}");

    post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
}

#[test]
fn tasks_take_terminal_geometry_and_receive_ctrl_c() {
    let dir = temp_e2e_dir("tasks-tty-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("config.yaml");
    let tool = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(&config, format!("server: {{socket: {}}}\ntasks: [{{name: term, cmd: {tool}, args: [--winsize-at-boot]}}]\n",socket.display())).unwrap();
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let mut run = spawn_cli_pty(
        &dir,
        &["exec", "term", "--config", config.to_str().unwrap()],
        33,
        111,
    );
    let mut writer = run.master.take_writer().unwrap();
    wait_pty_raw(&run.captured, &["winsize 33x111"]);
    run.master
        .resize(portable_pty::PtySize {
            rows: 39,
            cols: 117,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    wait_pty_raw(&run.captured, &["winsize 39x117"]);
    writer.write_all(&[3]).unwrap();
    wait_pty_raw(&run.captured, &["received SIGINT", "crashed #1"]);
    assert!(!run.child.wait().unwrap().success());
    run.reader_thread.join().unwrap();
    let (_seat, head) = open_sse(&socket, "/sse/resize-seat?process=term");
    assert!(head.contains("200"), "{head}");
    post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
}

#[test]
fn tasks_apply_edits_on_the_next_run_and_stop_on_removal_and_shutdown() {
    let dir = temp_e2e_dir("tasks-sync-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("config.yaml");
    let env = dir.join("task.env");
    let tool = env!("CARGO_BIN_EXE_poltergeist");
    let yaml = |name: &str, value: &str| {
        format!(
            "server: {{socket: {}}}\ntasks:\n  - name: {name}\n    cmd: {tool}\n    env_files: [task.env]\n    env: {{FLAG: {value}}}\n    args: [--print-env]\n",
            socket.display()
        )
    };
    std::fs::write(&env, "COLOR=red\n").unwrap();
    std::fs::write(&config, yaml("job", "first")).unwrap();
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let apply = |name, value| {
        std::fs::write(&config, yaml(name, value)).unwrap();
        wait_for_pending_where(&socket, |p| p["pending"]["status"] == "pending");
        assert!(post_json(&socket, "/config/apply", "").0.contains("200"));
    };
    let exec = |name| {
        let mut owner = spawn_cli(
            &dir,
            &["exec", name, "--config", config.to_str().unwrap()],
            &[],
        )
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
        let pipe = Pipe::take(&mut owner);
        wait_pipe(&pipe, "FLAG=", 5);
        (owner, pipe)
    };
    let (mut first, old) = exec("job");
    wait_pipe(&old, "COLOR=red", 3);
    std::fs::write(&env, "COLOR=blue\n").unwrap();
    apply("job", "second");
    assert!(first.try_wait().unwrap().is_none());
    assert!(!old.contains("FLAG=second") && !old.contains("COLOR=blue"));
    post_json(&socket, "/tasks/job/abort", "");
    assert!(!wait_exit(&mut first, 8).success());
    let (mut second, new) = exec("job");
    wait_pipe(&new, "FLAG=second", 3);
    wait_pipe(&new, "COLOR=blue", 3);
    apply("replacement", "third");
    assert!(!wait_exit(&mut second, 8).success());
    wait_pipe(&new, "stopped #1 (abort)", 3);
    assert!(get(&socket, "/tasks/job/trail").0.contains("404"));
    let (mut last, _) = exec("replacement");
    post_json(&socket, "/shutdown", "");
    assert!(!wait_exit(&mut last, 8).success());
    let _ = daemon.exited();
}

#[test]
fn tasks_forward_stdin_return_the_exit_code_and_replace_the_trail() {
    let dir = temp_e2e_dir("tasks-run-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("config.yaml");
    let tool = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            r#"
server: {{socket: {}}}
tasks:
  - name: read
    cmd: {tool}
    args: [--read-stdin, --exit-after, "0"]
    before_init: [{{cmd: /bin/echo, args: [prepared]}}]
    post_cleanup: [{{cmd: /bin/echo, args: [cleaned]}}]
  - name: fail
    cmd: {tool}
    args: [--exit-after, "0", --exit-code, "7"]
"#,
            socket.display()
        ),
    )
    .unwrap();
    let path = config.to_str().unwrap();
    assert!(
        run_cli(&dir, &["config", "verify", "--config", path])
            .status
            .success()
    );
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let inspect =
        || String::from_utf8(run_cli(&dir, &["inspect", "read", "--config", path]).stdout).unwrap();
    assert!(inspect().contains("read has never run"));
    for text in ["first-input", "next"] {
        let mut child = spawn_cli(&dir, &["exec", "read", "--config", path], &[])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        let status = wait_exit(&mut child, 8);
        let out = child.wait_with_output().unwrap();
        assert!(status.success(), "{out:?}");
        let output = String::from_utf8_lossy(&out.stdout);
        let trail = inspect();
        for marker in [
            "spawn #1",
            "prepared",
            "cleaned",
            "done #1",
            &format!("stdin: EOF ({} bytes)", text.len()),
        ] {
            assert!(
                output.contains(marker) && trail.contains(marker),
                "{marker}: {output:?} {trail:?}"
            );
        }
        if text == "next" {
            assert!(!trail.contains("first-input"));
        }
    }
    let fail = run_cli(&dir, &["exec", "fail", "--config", path]);
    assert_eq!(fail.status.code(), Some(7), "{fail:?}");
    assert!(String::from_utf8_lossy(&fail.stdout).contains("exited (code 7)"));
    post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
}

#[test]
fn tasks_are_exclusive_hidden_and_stop_on_abort_or_owner_disconnect() {
    let dir = temp_e2e_dir("tasks-stop-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("config.yaml");
    std::fs::write(
        &config,
        format!(
            "server: {{socket: {}}}\ntasks: [{{name: hidden, cmd: /bin/sleep, args: ['60']}}]\n",
            socket.display()
        ),
    )
    .unwrap();
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let command = |verb| {
        spawn_cli(
            &dir,
            &[verb, "hidden", "--config", config.to_str().unwrap()],
            &[],
        )
    };
    assert!(
        post_json(&socket, "/tasks/hidden/input", "")
            .0
            .contains("409")
    );
    for abort in [true, false] {
        let mut owner = command("exec").stdin(Stdio::null()).spawn().unwrap();
        let pipe = Pipe::take(&mut owner);
        wait_pipe(&pipe, "spawn #1", 5);
        let mut viewer = command("inspect").spawn().unwrap();
        let trail = Pipe::take(&mut viewer);
        wait_pipe(&trail, "spawn #1", 5);
        assert!(
            post_json(&socket, "/tasks/hidden/input", "")
                .0
                .contains("409")
        );
        assert!(!processes(&socket).to_string().contains("hidden"));
        assert!(
            !String::from_utf8_lossy(
                &run_cli(&dir, &["status", "--config", config.to_str().unwrap()]).stdout
            )
            .contains("hidden")
        );
        for verb in ["exec", "dump", "tail", "pin", "unpin"] {
            let result = command(verb).output().unwrap();
            assert!(!result.status.success(), "{verb}: {result:?}");
        }
        if abort {
            assert!(command("abort").output().unwrap().status.success());
        } else {
            owner.kill().unwrap();
        }
        assert!(!wait_exit(&mut owner, 8).success());
        assert!(wait_exit(&mut viewer, 8).success());
        wait_pipe(&trail, "stopped #1 (abort)", 3);
    }
    let reply = command("abort").output().unwrap();
    assert!(
        reply.status.success() && String::from_utf8_lossy(&reply.stdout).contains("is not running")
    );
    post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
}
