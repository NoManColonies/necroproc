use crate::common::*;
use crate::helpers::*;

#[test]
fn a_path_in_both_seals_and_watches_still_restarts_once() {
    let dir = temp_e2e_dir("seal-watch-");
    let socket = dir.join("daemon.sock");
    let config = write_ledger_config(&dir, &socket, env!("CARGO_BIN_EXE_poltergeist"));
    let file = dir.join("x");
    std::fs::write(&file, "one").unwrap();
    let yaml = std::fs::read_to_string(&config).unwrap().replace(
        "name: runner",
        "name: runner\n    seals: [./x]\n    watches: [./x]",
    );
    std::fs::write(&config, yaml).unwrap();
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    post_json(&socket, "/pin", r#"{"names":["runner"]}"#);
    wait_for_dump(&socket, "runner", "runner-verse");
    std::fs::write(&file, "two").unwrap();
    wait_for_dump(&socket, "runner", "spawn #2 (file-change)");
    wait_for_process(&socket, "runner", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
}

#[test]
fn preset_seals_fail_verify_and_become_a_pending_error() {
    let dir = temp_e2e_dir("seal-error-");
    let socket = dir.join("daemon.sock");
    let config = write_ledger_config(&dir, &socket, env!("CARGO_BIN_EXE_poltergeist"));
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let yaml = format!(
        "server:\n  socket: {}\nprocesses:\n  - name: runner\n    presets: [{{name: dev, cmd: x, seals: [./x]}}]\n",
        socket.display()
    );
    std::fs::write(&config, yaml).unwrap();
    let pending = wait_for_pending_where(&socket, |p| p["pending"]["status"] == "error");
    let message = pending["pending"]["message"].as_str().unwrap();
    assert!(
        message.contains("unknown field") && message.contains("seals"),
        "{message}"
    );
    let output = run_cli(
        &dir,
        &["config", "verify", "--config", config.to_str().unwrap()],
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains(message));
    post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
}

#[test]
fn seals_only_edits_and_list_changes_leave_the_running_attempt_alone() {
    let dir = temp_e2e_dir("seal-sync-");
    let socket = dir.join("daemon.sock");
    let config = write_ledger_config(&dir, &socket, env!("CARGO_BIN_EXE_poltergeist"));
    let file = dir.join("x");
    std::fs::write(&file, "one").unwrap();
    std::fs::create_dir(dir.join("tree")).unwrap();
    let yaml = std::fs::read_to_string(&config)
        .unwrap()
        .replace("name: runner", "name: runner\n    seals: [./x, ./tree]");
    std::fs::write(&config, &yaml).unwrap();
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    assert!(
        post_json(&socket, "/pin", r#"{"names":["runner"]}"#)
            .0
            .contains("200")
    );
    wait_for_dump(&socket, "runner", "runner-verse");
    let before = processes(&socket);
    let check = || {
        let snapshot = processes(&socket);
        let row = summary(&snapshot, "runner");
        assert_eq!(row["state"], "alive");
        assert_eq!(row["restarts"], 0);
        assert_eq!(row["pid"], summary(&before, "runner")["pid"]);
    };
    for step in 0..3 {
        match step {
            0 => std::fs::write(&file, "two"),
            1 => std::fs::write(dir.join("tree/leaf"), "three"),
            _ => std::fs::remove_file(&file),
        }
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(800));
        check();
    }
    std::fs::write(&config, yaml.replace("./x", "./other")).unwrap();
    wait_for_pending_where(&socket, |p| p["pending"]["status"] == "pending");
    assert!(post_json(&socket, "/config/apply", "").0.contains("200"));
    let output = run_cli(
        &dir,
        &["describe", "runner", "--config", config.to_str().unwrap()],
    );
    assert!(output.status.success(), "{output:?}");
    check();
    post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
}
