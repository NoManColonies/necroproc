use crate::common::*;
use crate::helpers::*;

#[test]
fn concurrent_conflicts_with_one_declaration_admit_only_one_stream() {
    let dir = temp_e2e_dir("conflict-race-");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let yaml = std::fs::read_to_string(&config).unwrap().replace(
        "processes: []",
        "processes:
  - {name: a, cmd: /bin/sleep, args: ['60'], conflict_with: [b]}
  - {name: b, cmd: /bin/sleep, args: ['60']}",
    );
    std::fs::write(&config, yaml).unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let barrier = std::sync::Barrier::new(2);
    let start = |name: &str| {
        barrier.wait();
        let (_, head) = open_progress(&socket, "/pin", &format!(r#"{{"names":["{name}"]}}"#));
        head.split_whitespace().nth(1).unwrap().to_owned()
    };
    let mut codes = std::thread::scope(|s| {
        let a = s.spawn(|| start("a"));
        let b = start("b");
        [a.join().unwrap(), b]
    });
    codes.sort();
    assert_eq!(codes, ["200", "409"]);
}

#[test]
fn one_declaration_blocks_reverse_starts_but_not_reuse_after_force() {
    let dir = temp_e2e_dir("conflict-reuse-");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let yaml = std::fs::read_to_string(&config).unwrap().replace(
        "processes: []",
        "processes:
  - {name: app, cmd: /bin/sleep, args: ['60'], depends_on: [db]}
  - {name: db, cmd: /bin/sleep, args: ['60'], conflict_with: [peer]}
  - {name: peer, cmd: /bin/sleep, args: ['60']}",
    );
    std::fs::write(&config, yaml).unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["db"]);
    let peer = r#"{"names":["peer"]}"#;
    let (head, reason) = post_json(&socket, "/pin", peer);
    assert!(
        head.contains("409") && reason.contains("peer (default) blocked by db"),
        "{head} {reason}"
    );
    assert!(
        post_json(&socket, "/pin?force=true", peer)
            .0
            .contains("200")
    );
    pin_and_wait(&socket, &["app"]);
}

#[test]
fn conflicts_precede_streams_hooks_and_batch_claims_and_force_is_local() {
    let dir = temp_e2e_dir("conflict-");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let yaml = std::fs::read_to_string(&config).unwrap().replace(
        "processes: []",
        r#"processes:
  - {name: peer, cmd: /bin/sleep, args: ['60']}
  - {name: other, cmd: /bin/sleep, args: ['60']}
  - {name: api, cmd: /bin/sleep, args: ['60'], depends_on: [db]}
  - {name: db, cmd: /bin/sleep, args: ['60'], conflict_with: [peer]}
  - name: web
    presets:
      - {name: dev, cmd: /bin/sleep, args: ['60']}
      - name: prod
        cmd: /bin/sleep
        args: ['60']
        on_restart: [{cmd: /usr/bin/touch, args: [ran]}]
        conflict_with: [peer]
"#,
    );
    std::fs::write(&config, &yaml).unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let pid = |name| summary(&processes(&socket), name)["pid"].as_u64().unwrap();
    let batch = r#"{"names":["other","api","peer"]}"#;
    for body in [batch, r#"{"names":["peer","api"]}"#] {
        let (head, reason) = post_json(&socket, "/pin", body);
        assert!(
            head.contains("409") && reason.contains("db (default) blocked by peer"),
            "{head} {reason}"
        );
        assert!(open_progress(&socket, "/pin", body).1.contains("409"));
    }
    for name in ["peer", "db", "api", "other"] {
        assert_eq!(summary(&processes(&socket), name)["state"], "idle");
    }
    // The inactive prod preset does not block a reverse start.
    pin_and_wait(&socket, &["web"]);
    pin_and_wait(&socket, &["peer"]);
    let peer = pid("peer");
    let web = pid("web");
    let swap = r#"{"names":["web"],"preset":"prod"}"#;
    for body in [swap, r#"{"names":["api"]}"#] {
        let (head, reason) = post_json(&socket, "/pin?force=false", body);
        assert!(
            head.contains("409") && reason.contains("conflict_with"),
            "{head} {reason}"
        );
        let head = open_progress(&socket, "/pin", body).1;
        assert!(
            head.contains("409") && !head.contains("event-stream"),
            "{head}"
        );
    }
    assert!(!dir.join("ran").exists());
    assert_eq!(pid("web"), web);
    let cli = run_cli(&dir, &["--config", config.to_str().unwrap(), "pin", "api"]);
    assert!(
        !cli.status.success() && String::from_utf8_lossy(&cli.stderr).contains("blocked by peer"),
        "{cli:?}"
    );
    assert!(
        post_json(&socket, "/pin?force=true", batch)
            .0
            .contains("200")
    );
    assert_eq!(pid("peer"), peer);
    assert!(post_json(&socket, "/pin", swap).0.contains("409"));
    pin_and_wait(&socket, &["api"]);
    let db = pid("db");
    assert!(
        post_json(&socket, "/processes/db/restart", "")
            .0
            .contains("200")
    );
    wait_for_process(&socket, "db", |p| p["state"] == "alive" && p["pid"] != db);
    let status = std::process::Command::new("kill")
        .args(["-KILL", &pid("db").to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    wait_for_process(&socket, "db", |p| !p["state"]["crashed"].is_null());
    assert!(
        post_json(&socket, "/processes/revive", "{}")
            .0
            .contains("200")
    );
    wait_for_process(&socket, "db", |p| p["state"] == "alive");
    assert_eq!(pid("peer"), peer);
}

#[test]
fn conflicts_sync_without_eviction_and_invalid_or_blocked_apply_stays_pending() {
    let dir = temp_e2e_dir("conflict-sync-");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let yaml = std::fs::read_to_string(&config).unwrap().replace(
        "processes: []",
        r#"processes:
  - {name: app, cmd: /bin/sleep, args: ['60']}
  - {name: peer, cmd: /bin/sleep, args: ['60']}
  - {name: db, cmd: /bin/sleep, args: ['60'], conflict_with: [peer]}"#,
    );
    std::fs::write(&config, &yaml).unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["app", "peer"]);
    let pid = || summary(&processes(&socket), "app")["pid"].clone();
    let initial = pid();
    let edit = |field: &str| {
        std::fs::write(
            &config,
            yaml.replace("name: app,", &format!("name: app, {field},")),
        )
        .unwrap();
        wait_for_pending(&socket)
    };
    edit("conflict_with: [peer, db]");
    assert!(post_json(&socket, "/config/apply", "").0.contains("200"));
    assert_eq!(pid(), initial);
    let (head, reason) = post_json(&socket, "/pin", r#"{"names":["db"]}"#);
    assert!(
        head.contains("409") && reason.contains("blocked by app, peer"),
        "{head} {reason}"
    );
    // In this pending edit only the running peer declares the conflict.
    let next = yaml
        .replace("name: app,", "name: app, depends_on: [db],")
        .replace("name: peer,", "name: peer, conflict_with: [db],")
        .replace(", conflict_with: [peer]", "");
    std::fs::write(&config, next).unwrap();
    wait_for_pending(&socket);
    let (head, reason) = post_json(&socket, "/config/apply", "");
    assert!(
        head.contains("409") && reason.contains("blocked by peer"),
        "{head} {reason}"
    );
    assert_eq!(summary(&processes(&socket), "db")["state"], "idle");
    assert!(post_json(&socket, "/config/discard", "").0.contains("200"));
    let pending = edit("depends_on: [peer], conflict_with: [peer]");
    assert_eq!(pending["pending"]["status"], "error", "{pending}");
    assert!(
        post_json(&socket, "/config/apply?force=true", "")
            .0
            .contains("409")
    );
    assert_eq!(pid(), initial);
    let app = r#"{"names":["app"]}"#;
    assert!(post_json(&socket, "/unpin", app).0.contains("200"));
    assert!(post_json(&socket, "/pin", app).0.contains("409"));
}
