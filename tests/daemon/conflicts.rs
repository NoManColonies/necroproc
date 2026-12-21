use crate::common::*;
use crate::helpers::*;

#[test]
fn swap_retires_only_its_own_peers_and_waits_before_the_first_birth() {
    let dir = temp_e2e_dir("conflict-swap-");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let yaml = std::fs::read_to_string(&config).unwrap().replace(
        "processes: []",
        r#"processes:
  - name: a
    presets:
      - {name: two, cmd: /bin/sh, args: [-c, 'echo TWO; sleep 60'], depends_on: [b]}
      - {name: one, cmd: /bin/sh, args: [-c, 'echo ONE; sleep 60'], conflict_with: [b]}
      - {name: three, cmd: /bin/sleep, args: ['60'], depends_on: [h]}
      - {name: four, cmd: /bin/sleep, args: ['60'], depends_on: [d]}
  - name: b
    cmd: /bin/sh
    args: [-c, "trap '' INT TERM; echo READY; sleep 60"]
    check: {log: {pattern: READY, timeout: 5s}}
    stop_timeout: 1s
    post_cleanup: [{cmd: /usr/bin/touch, args: [gone]}]
  - {name: c, cmd: /bin/sleep, args: ['60'], depends_on: [b]}
  - {name: h, cmd: /bin/sleep, args: ['60'], depends_on: [b]}
  - {name: d, cmd: /bin/sh, args: [-c, 'test -f gone || touch early; echo FOUR; sleep 60'], conflict_with: [b]}"#,
    );
    std::fs::write(&config, yaml).unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let row = |name| summary(&processes(&socket), name).clone();
    let ask = |preset| format!(r#"{{"names":["a"],"preset":"{preset}"}}"#);
    pin_and_wait(&socket, &["a", "c"]);
    wait_for_dump(&socket, "a", "TWO");
    let before = row("a");
    let blocked = || {
        let (head, body) = post_json(&socket, "/pin", &ask("one"));
        assert!(
            head.contains("409") && body.contains("conflict_with: a (one) blocked by b"),
            "{head} {body}"
        );
        assert_eq!(row("a")["active_preset"], "two");
        assert_eq!(row("a")["pid"], before["pid"]);
        assert_eq!(row("b")["state"], "alive");
    };
    blocked();
    pin_and_wait(&socket, &["b"]);
    assert!(
        post_json(&socket, "/unpin", r#"{"names":["c"]}"#)
            .0
            .contains("200")
    );
    blocked();
    assert!(
        post_json(&socket, "/unpin", r#"{"names":["b"]}"#)
            .0
            .contains("200")
    );
    let (mut stream, head) = open_progress(&socket, "/pin", &ask("one"));
    assert!(head.contains("200"), "{head}");
    wait_for_process(&socket, "b", |p| p["state"] == "dying");
    assert_eq!(row("a")["state"]["swapping-preset"], "one");
    let (stages, terminal) = read_to_terminal(&mut stream);
    assert_eq!(progress_word(&terminal), "success", "{terminal}");
    assert_eq!(
        stages
            .iter()
            .filter(|s| s.contains("waiting-new-deps"))
            .count(),
        1,
        "{stages:?}"
    );
    assert_eq!(row("b")["state"], "banished");
    assert_eq!(row("a")["active_preset"], "one");
    wait_for_dump(&socket, "a", "ONE");

    // A transitive prune, with the conflict declared on the fresh
    // dependency alone. Its command must not overlap the old cleanup.
    assert!(post_json(&socket, "/pin", &ask("three")).0.contains("200"));
    assert_eq!(row("b")["state"], "alive");
    std::fs::remove_file(dir.join("gone")).unwrap();
    assert!(post_json(&socket, "/pin", &ask("four")).0.contains("200"));
    wait_for_dump(&socket, "d", "FOUR");
    assert!(!dir.join("early").exists());
    assert_eq!(row("b")["state"], "banished");
    assert_eq!(row("h")["state"], "banished");
    assert_eq!(row("a")["active_preset"], "four");
}

#[test]
fn apply_projects_vanished_presets_quiet_rewires_and_removed_roots() {
    let dir = temp_e2e_dir("conflict-apply-");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let yaml = std::fs::read_to_string(&config).unwrap().replace(
        "processes: []",
        r#"processes:
  - name: app
    presets:
      - {name: old, cmd: /bin/sleep, args: ['60'], depends_on: [b]}
      - {name: new, cmd: /bin/sh, args: [-c, 'test -f gone || touch early; echo NEW; sleep 60'], conflict_with: [b]}
  - name: b
    cmd: /bin/sh
    args: [-c, "trap '' INT TERM; echo READY; sleep 60"]
    check: {log: {pattern: READY, timeout: 5s}}
    stop_timeout: 1s
    post_cleanup: [{cmd: /usr/bin/touch, args: [gone]}]
  - {name: quiet, cmd: /bin/sleep, args: ['60']}
  - {name: d, cmd: /bin/sh, args: [-c, 'test -f gone || touch early; echo QUIET; sleep 60'], conflict_with: [b]}
  - {name: drop, cmd: /bin/sleep, args: ['60'], depends_on: [b]}
"#,
    );
    std::fs::write(&config, &yaml).unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let apply = |yaml: &str, code: &str| {
        std::fs::write(&config, yaml).unwrap();
        wait_for_pending(&socket);
        let (head, body) = post_json(&socket, "/config/apply", "");
        assert!(head.contains(code), "{head} {body}");
    };
    let row = |name| summary(&processes(&socket), name).clone();
    pin_and_wait(&socket, &["app", "quiet"]);
    let pid = row("quiet")["pid"].clone();
    let new = yaml.replace(
        "      - {name: old, cmd: /bin/sleep, args: ['60'], depends_on: [b]}\n",
        "",
    );
    apply(&new, "200");
    wait_for_dump(&socket, "app", "NEW");
    assert_eq!(row("app")["active_preset"], "new");
    assert_eq!(row("b")["state"], "banished");
    assert!(!dir.join("early").exists());
    assert!(
        post_json(&socket, "/unpin", r#"{"names":["app"]}"#)
            .0
            .contains("200")
    );
    for remove in [false, true] {
        std::fs::remove_file(dir.join("gone")).unwrap();
        if remove {
            pin_and_wait(&socket, &["drop"]);
        } else {
            apply(
                &new.replace("name: quiet,", "name: quiet, depends_on: [b],"),
                "200",
            );
        }
        wait_for_process(&socket, "b", |p| p["state"] == "alive");
        let next = new.replace("name: quiet,", "name: quiet, depends_on: [d],");
        if remove {
            apply(&next, "409");
            assert!(post_json(&socket, "/config/discard", "").0.contains("200"));
            apply(
                &next.replace(
                    "  - {name: drop, cmd: /bin/sleep, args: ['60'], depends_on: [b]}\n",
                    "",
                ),
                "200",
            );
        } else {
            apply(&next, "200");
        }
        wait_for_process(&socket, "d", |p| p["state"] == "alive");
        wait_for_dump(&socket, "d", "QUIET");
        assert_eq!(row("b")["state"], "banished");
        assert!(!dir.join("early").exists());
        assert_eq!(row("quiet")["pid"], pid);
        if !remove {
            apply(&new, "200");
            wait_for_process(&socket, "d", |p| p["state"] == "banished");
        }
    }
}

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
