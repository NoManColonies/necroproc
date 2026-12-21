use std::fs;
use std::path::Path;

use super::*;

fn config(socket: &Path, processes: &str) -> String {
    format!(
        "server:\n  socket: {}\n  rows: 24\n  cols: 100\n  scrollback_capacity: 2MiB\nprocesses:\n{processes}",
        socket.display()
    )
}

#[test]
fn refused_swap_reports_the_hook_on_both_faces_and_can_be_retried() {
    let dir = temp_e2e_dir("swap-hook-");
    let socket = dir.join("daemon.sock");
    let path = dir.join("necroproc.yaml");
    fs::write(
        &path,
        config(
            &socket,
            r#"  - name: app
    presets:
      - {name: a, cmd: /bin/sleep, args: ['60']}
      - name: b
        cmd: /bin/sh
        args: [-c, 'echo body-b; sleep 60']
        on_restart:
          - cmd: /bin/sh
            args: [-c, 'test -f go || exit 127']
"#,
        ),
    )
    .unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&path, &[]));
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["app"]);
    let pid = summary(&processes(&socket), "app")["pid"].clone();
    let ask = r#"{"names":["app"],"preset":"b"}"#;
    let reason = "pin failed: app: on-restart #1 failed (exit 127)";
    let (head, body) = post_json(&socket, "/pin", ask);
    assert!(
        head.contains("409") && body.contains(reason),
        "{head} {body}"
    );
    let (mut stream, _) = open_progress(&socket, "/pin", ask);
    let (_, frame) = read_to_terminal(&mut stream);
    assert_eq!(progress_word(&frame), "failure", "{frame}");
    assert!(frame.contains(reason), "{frame}");
    let row = summary(&processes(&socket), "app").clone();
    assert_eq!(row["pid"], pid);
    assert_eq!(row["active_preset"], "a");
    fs::write(dir.join("go"), "").unwrap();
    assert!(post_json(&socket, "/pin", ask).0.contains("200"));
    wait_for_dump(&socket, "app", "body-b");
    let after = processes(&socket);
    assert_ne!(summary(&after, "app")["pid"], pid);
    assert_eq!(summary(&after, "app")["active_preset"], "b");
    let _ = post_json(&socket, "/shutdown", "");
}

#[test]
fn restart_gate_streams_before_retirement_and_refusal_keeps_the_pid() {
    let dir = temp_e2e_dir("necro-restart-hook-");
    let socket = dir.join("daemon.sock");
    let path = dir.join("necroproc.yaml");
    fs::write(
        &path,
        config(
            &socket,
            r#"  - name: app
    cmd: /bin/sh
    args: [-c, 'while :; do echo body-live; sleep 0.1; done']
    pre_spawn:
      - cmd: /bin/sh
        args: [-c, "printf 'PRESPAWN_%s\n' $$NECROPROC_ATTEMPT"]
    on_restart:
      - cmd: /bin/sh
        args: [-c, "printf 'GATE_%s\n' READY; until [ -f go ]; do sleep 0.05; done; test ! -f deny"]
        timeout: 8s
"#,
        ),
    )
    .expect("write config");
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&path, &[]));
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["app"]);
    wait_for_dump(&socket, "app", "body-live");
    let pid = summary(&processes(&socket), "app")["pid"].clone();

    fs::write(dir.join("deny"), "").expect("deny the first gate");
    let (mut stream, head) = open_progress(&socket, "/processes/app/restart", "{}");
    assert!(head.contains("200"), "{head}");
    let dump = wait_for_dump(&socket, "app", "GATE_READY");
    assert!(!dump.contains("PRESPAWN_2"), "{dump}");
    let running = processes(&socket);
    assert_eq!(summary(&running, "app")["state"], "restarting");
    let (mut feed, _, _) = open_sse_and_read_frame(&socket, "/sse/output/app");
    let bytes = crate_decode(sse_data(&read_one_sse_frame(&mut feed)));
    assert!(
        String::from_utf8_lossy(&bytes).contains("body-live"),
        "the old child still streams"
    );
    drop(feed);
    fs::write(dir.join("go"), "").expect("let the gate finish");
    let (_, terminal) = read_to_terminal(&mut stream);
    assert_eq!(progress_word(&terminal), "failure", "{terminal}");
    assert!(
        terminal.contains("on-restart #1 failed (exit 1)"),
        "{terminal}"
    );
    let running = processes(&socket);
    let app = summary(&running, "app");
    assert_eq!(app["pid"], pid);
    assert_eq!(app["state"], "alive");
    assert_eq!(app["restarts"], 0);

    fs::remove_file(dir.join("deny")).expect("permit the next restart");
    let (mut stream, _) = open_progress(&socket, "/processes/app/restart", "{}");
    let (_, terminal) = read_to_terminal(&mut stream);
    assert_eq!(progress_word(&terminal), "success", "{terminal}");
    let dump = wait_for_dump(&socket, "app", "spawn #2 (manual-restart)");
    let gate = dump.find("on-restart #1 ok").expect("gate passed");
    let pre_spawn = dump.find("PRESPAWN_2").expect("new pre-spawn ran");
    let birth = dump
        .find("spawn #2 (manual-restart)")
        .expect("new child spawned");
    assert!(gate < pre_spawn && pre_spawn < birth, "{dump}");
    assert_ne!(summary(&processes(&socket), "app")["pid"], pid);
    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    fs::remove_dir_all(dir).expect("clean the test directory");
}

#[test]
fn readiness_hook_dumps_after_the_initial_check_and_rearms_on_restart() {
    let dir = temp_e2e_dir("necro-ready-hook-");
    let socket = dir.join("daemon.sock");
    let path = dir.join("necroproc.yaml");
    fs::write(
        &path,
        config(
            &socket,
            r#"  - name: app
    cmd: /bin/sh
    args: [-c, 'echo waiting; until [ -f ready ]; do sleep 0.05; done; echo check-passed; while :; do echo body-live; sleep 0.1; done']
    check:
      log:
        pattern: check-passed
        timeout: 8s
    on_healthy:
      - cmd: /bin/sh
        args: [-c, "printf 'HOOK_%s\n' START; touch hook-running; until [ -f finish ]; do sleep 0.05; done; printf 'HOOK_%s\n' END; printf 'HOOK_%s\n' ERR >&2; exit 7"]
        timeout: 8s
      - cmd: /bin/sh
        args: [-c, "printf 'SECOND_%s\n' $$NECROPROC_ATTEMPT; exit 6"]
        failure_mode: abort
      - cmd: /bin/true
"#,
        ),
    )
    .expect("write config");
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&path, &[]));
    assert!(wait_for_socket(&socket));
    let (mut feed, _, _) = open_sse_and_read_frame(&socket, "/sse/output/app");
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || pin_and_wait(&pin_socket, &["app"]));
    let dump = wait_for_dump(&socket, "app", "waiting");
    assert!(!dump.contains("on-healthy"), "{dump}");
    assert!(!dir.join("hook-running").exists());
    fs::write(dir.join("ready"), "").expect("allow the check to pass");
    pin.join().expect("readiness does not await the hook");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !dir.join("hook-running").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(dir.join("hook-running").exists());
    let dump = wait_for_dump(&socket, "app", "body-live");
    assert!(
        !dump.contains("HOOK_START"),
        "hook output leaked while running: {dump}"
    );
    let pid = summary(&processes(&socket), "app")["pid"].clone();

    fs::write(dir.join("finish"), "").expect("let the hook finish");
    let mut complete = false;
    for _ in 0..100 {
        let bytes = crate_decode(sse_data(&read_one_sse_frame(&mut feed)));
        let text = String::from_utf8_lossy(&bytes);
        if text.contains("HOOK_START") {
            assert!(
                text.contains("HOOK_START\r\nHOOK_END\r\nHOOK_ERR\r\n"),
                "{text}"
            );
            assert!(text.contains("on-healthy #1 failed (exit 7)"), "{text}");
            complete = true;
            break;
        }
    }
    assert!(complete, "the complete dump arrived in one frame");
    let dump = wait_for_dump(&socket, "app", "on-healthy aborted (#2)");
    assert!(!dump.contains("on-healthy #3"), "{dump}");
    let running = processes(&socket);
    assert_eq!(summary(&running, "app")["state"], "alive");
    assert_eq!(summary(&running, "app")["pid"], pid);

    let (_, reply) = post_json(&socket, "/processes/app/restart", "");
    assert!(reply.contains(r#""attempt":2"#), "{reply}");
    let dump = wait_for_dump(&socket, "app", "SECOND_2");
    assert_eq!(dump.matches("HOOK_START").count(), 2, "{dump}");
    drop(feed);
    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    fs::remove_dir_all(dir).expect("clean the test directory");
}

#[test]
fn batch_revive_gates_the_restart_and_runs_readiness_without_a_check() {
    let dir = temp_e2e_dir("necro-revive-hook-");
    let socket = dir.join("daemon.sock");
    let path = dir.join("necroproc.yaml");
    fs::write(
        &path,
        config(
            &socket,
            r#"  - name: app
    cmd: /bin/sh
    args: [-c, 'if [ ! -f revive ]; then exit 8; fi; exec sleep 60']
    on_restart:
      - cmd: /usr/bin/touch
        args: [revive]
    on_healthy:
      - cmd: /bin/sh
        args: [-c, "printf 'READY_%s\n' $$NECROPROC_ATTEMPT"]
"#,
        ),
    )
    .expect("write config");
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&path, &[]));
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["app"]}"#);
    wait_for_process(&socket, "app", |p| p["state"].get("crashed").is_some());
    assert!(
        !dir.join("revive").exists(),
        "initial spawn does not run the restart gate"
    );
    let (mut stream, _) = open_progress(&socket, "/processes/revive", "{}");
    let (_, terminal) = read_to_terminal(&mut stream);
    assert_eq!(progress_word(&terminal), "success", "{terminal}");
    let dump = wait_for_dump(&socket, "app", "READY_2");
    assert!(dump.contains("on-restart #1 ok"), "{dump}");
    assert!(dump.contains("spawn #2 (revive)"), "{dump}");
    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    fs::remove_dir_all(dir).expect("clean the test directory");
}

#[test]
fn an_apply_restart_refused_by_its_hook_keeps_the_running_preset() {
    let dir = temp_e2e_dir("necro-apply-gate-");
    let socket = dir.join("daemon.sock");
    let path = dir.join("necroproc.yaml");
    let write = |preset: &str, gate: &str| {
        fs::write(
            &path,
            config(
                &socket,
                &format!(
                    "  - name: app\n    presets:\n      - name: {preset}\n        cmd: /bin/sleep\n        args: ['60']\n        on_restart:\n          - cmd: {gate}\n"
                ),
            ),
        )
        .expect("write config");
    };
    write("original", "/bin/true");
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&path, &[]));
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["app"]);
    let pid = summary(&processes(&socket), "app")["pid"].clone();

    write("replacement", "/bin/false");
    wait_for_pending(&socket);
    let (status, diff) = post_json(&socket, "/config/apply", "");
    assert!(
        status.contains("200") && diff.contains(r#""restarted":["app"]"#),
        "{status} {diff}"
    );
    wait_for_dump(&socket, "app", "on-restart #1 failed");
    wait_for_process(&socket, "app", |p| p["state"] == "alive");
    let running = processes(&socket);
    let app = summary(&running, "app");
    assert_eq!(app["active_preset"], "original");
    assert_eq!(app["pid"], pid);
    assert_eq!(app["restarts"], 0);

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    fs::remove_dir_all(dir).expect("clean the test directory");
}

#[test]
fn an_unbounded_readiness_hook_does_not_hold_up_shutdown() {
    let dir = temp_e2e_dir("necro-ready-shutdown-");
    let socket = dir.join("daemon.sock");
    let path = dir.join("necroproc.yaml");
    fs::write(
        &path,
        config(
            &socket,
            r#"  - name: app
    cmd: /bin/sleep
    args: ['60']
    on_healthy:
      - cmd: /bin/sh
        args: [-c, 'touch hook-running; exec sleep 60']
"#,
        ),
    )
    .expect("write config");
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&path, &[]));
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["app"]);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !dir.join("hook-running").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(dir.join("hook-running").exists());
    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.contains("200"), "{status}");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        daemon.exited(),
        "the detached hook does not hold the runtime"
    );
    fs::remove_dir_all(dir).expect("clean the test directory");
}
