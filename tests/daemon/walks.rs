//! The pin / unpin / swap / restart walks over the wire: the
//! dependency closure gated, the unpin latch, the swap ladder, the
//! revived corpses, the disconnect that concludes anyway.

use serde_json::Value;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

#[test]
fn mid_walk_pins_refuse_without_poisoning_the_next_swap() {
    let dir = temp_e2e_dir("pin-flight-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let mut yaml = format!(
        "server:\n  socket: {}\nprocesses:\n  - name: app\n    presets:\n",
        socket.display()
    );
    for preset in ["a", "b", "c"] {
        yaml.push_str(&format!(r#"      - name: {preset}
        cmd: /bin/sh
        args: [-c, "trap '' INT; until test -f ready; do sleep 0.03; done; echo READY-{preset}; sleep 60"]
        check: {{log: {{pattern: READY-{preset}, timeout: 10s}}}}
        stop_timeout: 1s
"#));
    }
    std::fs::write(&config, yaml).unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let ready = dir.join("ready");
    let ask = |p| format!(r#"{{"names":["app"],"preset":"{p}"}}"#);
    let row = || summary(&processes(&socket), "app").clone();
    let refuse = |preset, words: &str| {
        let (head, body) = post_json(&socket, "/pin", &ask(preset));
        assert!(
            head.contains("409") && body.contains(words),
            "{head} {body}"
        );
    };
    let landed = |preset: &str| {
        wait_for_process(&socket, "app", |p| p["state"] == "alive");
        wait_for_dump(&socket, "app", &format!("READY-{preset}"));
        assert_eq!(row()["active_preset"], preset);
        row()["pid"].as_u64().unwrap()
    };
    let (mut first, _) = open_progress(&socket, "/pin", &ask("a"));
    wait_for_process(&socket, "app", |p| p["state"] == "rising");
    refuse("b", "app is rising");
    std::fs::write(&ready, "").unwrap();
    read_to_terminal(&mut first);
    let a = landed("a");
    std::fs::remove_file(&ready).unwrap();
    let (mut swap, _) = open_progress(&socket, "/pin", &ask("b"));
    wait_for_process(&socket, "app", |p| p["state"]["swapping-preset"] == "b");
    refuse("c", "app is swapping to b");
    wait_for_process(&socket, "app", |p| p["state"] == "rising");
    refuse("c", "app is rising");
    std::fs::write(&ready, "").unwrap();
    read_to_terminal(&mut swap);
    assert_ne!(landed("b"), a);
    let (mut restart, _) = open_progress(&socket, "/processes/app/restart", "{}");
    wait_for_process(&socket, "app", |p| p["state"] == "restarting");
    refuse("c", "app is restarting");
    read_to_terminal(&mut restart);
    let b = landed("b");
    post_json(&socket, "/pin", &ask("c"));
    assert_ne!(landed("c"), b);
    let path = socket.clone();
    let kill = std::thread::spawn(move || post_json(&path, "/unpin", r#"{"names":["app"]}"#));
    wait_for_process(&socket, "app", |p| p["state"] == "dying");
    refuse("a", "app is dying");
    kill.join().unwrap();
    assert_eq!(row()["pinned"], false);
    post_json(&socket, "/pin", &ask("a"));
    assert_ne!(landed("a"), a);
    let _ = post_json(&socket, "/shutdown", "");
}

/// The pin verb, end to end over the real binary: `POST /pin` raises a
/// poltergeist through a real PTY, the read surface reports live-attempt
/// facts (pid, uptime, cwd) and the pin itself, the SSE output stream
/// carries the pump's REAL bytes (snapshot → live chunks in order), the
/// death watcher lands the crash on the wire, and unpin lays the corpse
/// to rest through the cascade.
#[test]
fn pin_raises_a_process_and_the_lifecycle_runs_end_to_end() {
    let dir = temp_e2e_dir("necroproc-e2e-pin-");
    let socket = dir.join("daemon.sock");
    let config_path = dir.join("necroproc.yaml");
    std::fs::write(
        &config_path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: haunt\n    cmd: {}\n    args: [--stdout-text, boo, --stdout-every, 100, --exit-after, 3]\n    cwd: {}\n",
            socket.display(),
            env!("CARGO_BIN_EXE_poltergeist"),
            dir.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config_path, &[]);
    let _daemon = Daemon::spawn(&mut command);

    assert!(
        wait_for_socket(&socket),
        "the daemon never bound its socket"
    );

    // THE verb: the pin claims haunt — the walk summons, gates, and
    // raises the default-pin preset.
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["haunt"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(
        body.contains("\"preset\":\"default\""),
        "the resolved preset is echoed: {body}"
    );

    wait_for_process(&socket, "haunt", |haunt| haunt["state"] == "alive");
    let snapshot = processes(&socket);
    let haunt = summary(&snapshot, "haunt");
    assert!(
        haunt["pid"].is_u64(),
        "a live attempt reports its pid: {haunt}"
    );
    assert!(
        haunt["uptime_ms"].is_u64(),
        "a live attempt reports uptime: {haunt}"
    );
    assert_eq!(
        haunt["cwd"],
        Value::String(dir.display().to_string()),
        "the configured cwd is on the wire: {haunt}"
    );
    assert_eq!(haunt["restarts"], 0, "first attempt: {haunt}");
    assert_eq!(haunt["pinned"], true, "the pin is on the wire: {haunt}");
    assert_eq!(haunt["active_preset"], "default", "{haunt}");

    // The output dump carries the separator AND the child's stream
    // (polled — the first boo lands ~100ms after spawn).
    let dump = wait_for_dump(&socket, "haunt", "boo");
    assert!(
        dump.contains("spawn #1 (spawn)"),
        "the separator marks the attempt: {dump}"
    );

    // The SSE output stream: snapshot FIRST (separator included), then a
    // live chunk with REAL pump bytes, in that order — the no-gaps
    // rule with actual data flowing.
    let (mut stream, head, snapshot_frame) = open_sse_and_read_frame(&socket, "/sse/output/haunt");
    assert!(head.contains("text/event-stream"), "{head}");
    assert!(
        snapshot_frame.contains("event: snapshot"),
        "{snapshot_frame}"
    );
    let snapshot_bytes = crate_decode(sse_data(&snapshot_frame));
    let snapshot_text = String::from_utf8_lossy(&snapshot_bytes);
    assert!(
        snapshot_text.contains("spawn #1"),
        "the snapshot seeds with the separator: {snapshot_text}"
    );
    // A live `boo` chunk AFTER the snapshot: real pump ordering.
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut saw_live_boo = false;
    while Instant::now() < deadline {
        let frame = read_one_sse_frame(&mut stream);
        if frame.contains("event: output")
            && crate_decode(sse_data(&frame))
                .windows(3)
                .any(|w| w == b"boo")
        {
            saw_live_boo = true;
            break;
        }
    }
    assert!(saw_live_boo, "a live output chunk carried real bytes");
    drop(stream);

    // The death watcher, end to end: --exit-after 3 lands
    // Crashed(Exited(0)) on the wire without any action from us.
    wait_for_process(&socket, "haunt", |haunt| {
        haunt["state"]["crashed"]["exited"] == 0
    });
    let snapshot = processes(&socket);
    let haunt = summary(&snapshot, "haunt");
    assert_eq!(
        haunt["state"]["crashed"]["exited"], 0,
        "a clean exit carries its code: {haunt}"
    );
    assert_eq!(
        haunt["pinned"], true,
        "the pin survives the crash — the corpse is kept: {haunt}"
    );

    // The death poll speaks the ending on the wire — the banner
    // lands BELOW the attempt's last `boo` byte in the same continuous
    // dump (the pump drains before the banner feeds).
    let dump = wait_for_dump(&socket, "haunt", "crashed #1 (exited (code 0))");
    match (dump.find("boo"), dump.find("crashed #1 (exited (code 0))")) {
        (Some(boo), Some(banner)) => assert!(
            boo < banner,
            "the death banner lands below the last child byte: {dump:?}"
        ),
        _ => panic!("the dump lost its story: {dump:?}"),
    }

    // Unpin: the corpse releases — Drop saw Crashed → Cleanup (no
    // signals) → Banished.
    let (head, _) = post_json(&socket, "/unpin", r#"{"names":["haunt"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "haunt", |haunt| haunt["state"] == "banished");
    assert_eq!(summary(&processes(&socket), "haunt")["pinned"], false);
}

/// The gated topological spawn, black-box: ONE pin of the root raises the
/// whole closure — postgres first (the gate), api after — with only the
/// root pinned.
#[test]
fn pin_walks_the_dependency_closure_gated() {
    let dir = temp_e2e_dir("necroproc-e2e-forest-");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (head, body) = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(
        body.contains("\"name\":\"api\"") && body.contains("\"preset\":\"production\""),
        "{body}"
    );

    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");

    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert_eq!(api["pinned"], true, "the root is pinned: {api}");
    assert_eq!(
        api["active_preset"], "production",
        "the default-pin preset: {api}"
    );
    let postgres = summary(&snapshot, "postgres");
    assert_eq!(
        postgres["pinned"], false,
        "the auto-raised dep is NOT pinned: {postgres}"
    );
    assert_eq!(postgres["state"], "alive");
    assert_eq!(postgres["active_preset"], "default", "{postgres}");

    // The gate honored the order: postgres's stream started before api's
    // (its uptime is at least as long).
    let postgres_uptime = summary(&processes(&socket), "postgres")["uptime_ms"]
        .as_u64()
        .expect("alive uptime");
    let api_uptime = summary(&processes(&socket), "api")["uptime_ms"]
        .as_u64()
        .expect("alive uptime");
    assert!(
        postgres_uptime >= api_uptime.saturating_sub(200),
        "postgres rose first (uptime {postgres_uptime} vs api {api_uptime})"
    );

    // Both streams flowed through real PTYs.
    wait_for_dump(&socket, "postgres", "wal-flush");
    wait_for_dump(&socket, "api", "server-up");
}

/// THE CLOSURE RISES IN PARALLEL, AND NEVER SHOWS IDLE: a pin's drive
/// acquires every direct edge in one stroke (the JoinSet — each
/// construct is the claim's immediate flip) and each constructed dep's
/// own watchdog raises it concurrently. Three deps each needing 600ms
/// of readiness land in ONE raise's worth of time (the sequential floor
/// is three), and the whole closure has left `idle` a beat after the
/// pin — long before the first landing could ever occur.
#[test]
fn the_closure_rises_in_parallel_and_never_shows_idle() {
    let dir = temp_e2e_dir("necroproc-e2e-parallel-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    let dep = |name: &str, verse: &str| {
        format!(
            "  - name: {name}\n    cmd: /bin/sh\n    args: [-c, \"sleep 0.6; exec {poltergeist} --stdout-text {verse} --stdout-every 200\"]\n    check:\n      log:\n        pattern: \"{verse}\"\n        timeout: \"5s\"\n"
        )
    };
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: root\n    cmd: {poltergeist}\n    args: [--stdout-text, root-up, --stdout-every, 200]\n    depends_on: [dep-a, dep-b, dep-c]\n{}{}{}",
            socket.display(),
            dep("dep-a", "a-up"),
            dep("dep-b", "b-up"),
            dep("dep-c", "c-up"),
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PIN, off-thread (the reply is the settled arc): the root's
    // claim flips the moment the verb runs, the root's drive acquires
    // all three edges in one stroke, and the three raises overlap.
    let started = Instant::now();
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["root"]}"#);
    });

    // THE NEVER-IDLE LAW: poll the snapshot — every closure member has
    // left `idle` within the first beat, half a second before the
    // EARLIEST possible landing (the deps need 600ms to become ready).
    let mut flipped_at: Option<Duration> = None;
    let mut alive_at: Option<Duration> = None;
    let deadline = Instant::now() + Duration::from_secs(8);
    while alive_at.is_none() && Instant::now() < deadline {
        let snapshot = processes(&socket);
        let all_risen = ["root", "dep-a", "dep-b", "dep-c"]
            .iter()
            .all(|name| summary(&snapshot, name)["state"] != "idle");
        if all_risen && flipped_at.is_none() {
            flipped_at = Some(started.elapsed());
        }
        if summary_opt(&snapshot, "root").is_some_and(|p| p["state"] == "alive") {
            alive_at = Some(started.elapsed());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    pin.join().expect("the pin thread");
    let flips = flipped_at.expect("the closure left idle under the pin");
    let alive = alive_at.expect("the root landed alive");
    assert!(
        flips < Duration::from_millis(400),
        "the whole closure flipped within a beat of the pin — never a          visible `idle`: {flips:?}"
    );
    assert!(
        alive < Duration::from_millis(1500),
        "three 600ms readinesses overlapped into one raise's worth of          time (the sequential floor is 1.9s): {alive:?}"
    );
    wait_for_process(&socket, "root", |p| {
        p["state"] == "alive" && p["health"] == "none"
    });

    let _ = post_json(&socket, "/shutdown", "");
    let _daemon = _daemon;
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE PIN SUCCEEDS AGAINST ITS OWN CLOSURE'S FAILURE: the dep whose
/// exec never lives lands its spawn-failed corpse, the root's gate
/// refuses into the hold — and the walk SUCCEEDS (the pin law: the
/// state is the outcome). The streamed pin's terminal is the success
/// receipt; the corpse stays unpinned (held by the hold's deps vec),
/// the hold lands pinned, and nothing half-spawned.
#[test]
fn a_pin_over_a_dep_that_fell_succeeds_into_the_hold() {
    let dir = temp_e2e_dir("necroproc-e2e-stream-faildep-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: broken\n    cmd: /nonexistent/definitely-missing\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [broken]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE WALK lands the hold: broken is unraised, so api's streamed
    // pin raises it — the corpse lands, api's gate refuses, and the
    // walk SUCCEEDS into the receipt.

    let (mut stream, head) = open_progress(&socket, "/pin", r#"{"names":["api"]}"#);
    assert!(head.contains("200"), "{head}");
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");

    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-healthy-deps".to_owned(),
            "success".to_owned(),
        ],
        "the gate refusal is an OUTCOME — the walk succeeds into the hold: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({ "success": { "pin": { "pinned": [
            { "name": "api", "preset": "production" }
        ]}}}),
        "the receipt resolves the pin: {terminal}"
    );
    drop(stream);

    // Nothing half-spawned: the hold landed PINNED (the state is the
    // outcome), the corpse stays unpinned — held by the hold's deps
    // vec, revivable by the retry verbs.
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "api")["pinned"], true);
    assert_eq!(summary(&snapshot, "api")["state"], "deps-failed");
    assert_eq!(summary(&snapshot, "broken")["pinned"], false);
    assert!(
        summary(&snapshot, "broken")["state"]
            .get("crashed")
            .is_some()
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A client that disconnects mid-walk changes nothing for the daemon:
/// the walk concludes anyway (the kill ladder finishes, the fresh
/// attempt rises), and the world speaks it through the ordinary
/// surfaces — the snapshot's attempt counter.
#[test]
fn a_client_that_disconnects_mid_walk_leaves_the_walk_concluding() {
    let dir = temp_e2e_dir("necroproc-e2e-stream-disconnect-");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (head, _) = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");

    // Drop the stream the moment the rite is truly underway — inside
    // the kill ladder.
    let (mut stream, head) = open_progress(&socket, "/processes/api/restart", "{}");
    assert!(head.contains("200"), "{head}");
    let mut words = Vec::new();
    loop {
        let frame = read_one_sse_frame(&mut stream);
        let word = progress_word(&frame);
        let mid_walk = word == "waiting-kill";
        words.push(word);
        if mid_walk {
            break;
        }
    }
    assert!(
        words.contains(&"validated".to_owned()) && words.contains(&"waiting-kill".to_owned()),
        "the walk was underway: {words:?}"
    );
    drop(stream);

    // The walk never noticed: the rite concluded, the fresh attempt
    // stands (attempt 2 — the counter says the bounce happened).
    wait_for_process(&socket, "api", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The unpin latch, black-box: unpinning a depended-on process keeps
/// it Alive (the dependent's deps vec holds it); unpinning the dependent
/// cascades both.
#[test]
fn the_unpin_latch_and_cascade_over_the_wire() {
    let dir = temp_e2e_dir("necroproc-e2e-latch-");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    assert!(
        head.starts_with("HTTP/1.1 200"),
        "the dep promotion: {head}"
    );
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");

    // Unpin postgres: it must STAY Alive — api's deps vec latches it.
    let (head, _) = post_json(&socket, "/unpin", r#"{"names":["postgres"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(
        summary(&processes(&socket), "postgres")["state"],
        "alive",
        "the latch holds: a dependent keeps it alive"
    );

    // Unpin api: the last ref chain releases — the cascade takes the
    // auto-raised... this postgres is now held ONLY by api (its own pin
    // is gone) — both die, and the SIGINT trail lands in the dumps.
    let (head, _) = post_json(&socket, "/unpin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "api", |p| p["state"] == "banished");
    wait_for_process(&socket, "postgres", |p| p["state"] == "banished");

    // The forensic trail: poltergeist reported SIGINT before dying.
    let dump = wait_for_dump(&socket, "postgres", "received SIGINT (2)");
    assert!(dump.contains("wal-flush"), "its own stream: {dump}");
    let dump = wait_for_dump(&socket, "api", "received SIGINT (2)");
    assert!(dump.contains("server-up"), "its own stream: {dump}");

    // Every kill-owned ending speaks — api's own unpin AND
    // postgres's prune (the released dep arrives as the same `Kill`
    // event, one token for the family), each banner below its attempt's
    // own stream.
    for (name, stream) in [("postgres", "wal-flush"), ("api", "server-up")] {
        let dump = wait_for_dump(&socket, name, "stopped #1 (unpin)");
        match (dump.find(stream), dump.find("stopped #1 (unpin)")) {
            (Some(out), Some(banner)) => assert!(
                out < banner,
                "{name}'s death banner lands below its stream: {dump:?}"
            ),
            _ => panic!("{name}'s dump lost its story: {dump:?}"),
        }
    }
}

/// The preset-swap recipe, black-box: `pin api --preset debug` on a
/// live production root retires the old attempt on the SAME handle,
/// swaps postgres for redis, and marks the screen `preset-swap`.
#[test]
fn a_preset_swap_respawns_the_root_and_prunes_the_abandoned_dep() {
    let dir = temp_e2e_dir("necroproc-e2e-swap-");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    // Let the first attempt actually produce history before swapping.
    std::thread::sleep(Duration::from_millis(800));
    let old_api_pid = summary(&processes(&socket), "api")["pid"]
        .as_u64()
        .expect("alive pid");

    // The swap.
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["api"],"preset":"debug"}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.contains("\"preset\":\"debug\""), "{body}");

    wait_for_process(&socket, "redis", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    wait_for_process(&socket, "postgres", |p| p["state"] == "banished");

    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    let new_api_pid = api["pid"].as_u64().expect("alive pid");
    assert_ne!(
        old_api_pid, new_api_pid,
        "a fresh attempt on the SAME handle: {api}"
    );
    assert_eq!(api["active_preset"], "debug");
    assert_eq!(api["restarts"], 1, "the swap was the second attempt: {api}");

    // The screen tells the story: the preset-swap separator + the new
    // verse. The old verse stays (screens are never reset). The verse
    // is the wait marker: the interval gates EVERY line now, the
    // first included, so the separator (the attempt's first written
    // row) can land one tick ahead of it.
    let dump = wait_for_dump(&socket, "api", "debug-verse");
    assert!(
        dump.contains("preset-swap"),
        "the swap's separator precedes the verse: {dump}"
    );
    assert!(dump.contains("server-up"), "history persists: {dump}");
    // The separator speaks the attempt's preset: the fresh raise
    // separator names the NEW preset (the swap's selection preceded
    // it), while the old attempt's history — production's verse —
    // stays untouched above the boundary.
    assert!(
        dump.contains("· [debug] · spawn #2 (preset-swap)"),
        "the fresh separator speaks the NEW preset: {dump:?}"
    );
    match (
        dump.find("server-up"),
        dump.find("· [debug] · spawn #2 (preset-swap)"),
    ) {
        (Some(old), Some(new)) => assert!(
            old < new,
            "the old attempt's history stays above the new voice: {dump:?}"
        ),
        _ => panic!("the screen lost its story: {dump:?}"),
    }
    // The retire ruling: the swap's retire writes NO death banner —
    // the fresh attempt's raise banner is the boundary.
    assert!(
        !dump.contains("stopped #") && !dump.contains("crashed #"),
        "the retire adds no death line: {dump:?}"
    );
    // The abandoned dep's prune speaks — the same unpin family
    // (the released dep arrives as the same `Kill` event), the banner
    // below the dep's own stream. Redis is RAISED by the swap (a plain
    // raise banner), postgres is the one taken down.
    wait_for_dump(&socket, "redis", "cache-warm");
    // The death banner speaks the attempt's OWN preset: postgres never
    // swapped, so the selection is stable across this non-swap death —
    // and a preset-less process speaks its resolved default.
    let dump = wait_for_dump(&socket, "postgres", "· [default] · stopped #1 (unpin)");
    match (
        dump.find("wal-flush"),
        dump.find("· [default] · stopped #1 (unpin)"),
    ) {
        (Some(out), Some(banner)) => assert!(
            out < banner,
            "postgres's death banner lands below its stream: {dump:?}"
        ),
        _ => panic!("postgres's dump lost its story: {dump:?}"),
    }
}

/// Swapping away must empty the keep-alive vec. Swapping back while
/// B ignores INT waits for the kill ladder, then raises both deps fresh
/// instead of reusing a stale handle and landing `deps-failed`.
#[test]
fn a_swap_back_over_dying_deps_awaits_the_ladder_and_reraises_them() {
    let dir = temp_e2e_dir("necroproc-e2e-swapback-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: dep-b\n    cmd: /bin/sh\n    args: [-c, \"trap '' INT; echo b-verse; sleep 60\"]\n    stop_timeout: \"1s\"\n  - name: dep-c\n    cmd: {poltergeist}\n    args: [--stdout-text, c-verse, --stdout-every, 200]\n  - name: svc\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [dep-b, dep-c]\n      - name: bare\n        cmd: {poltergeist}\n        args: [--stdout-text, bare-verse, --stdout-every, 200]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (head, _) = post_json(&socket, "/pin", r#"{"names":["svc"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "svc", |p| p["state"] == "alive");
    wait_for_process(&socket, "dep-b", |p| p["state"] == "alive");
    wait_for_process(&socket, "dep-c", |p| p["state"] == "alive");
    let b_attempts_before = summary(&processes(&socket), "dep-b")["restarts"]
        .as_u64()
        .expect("attempts");

    // THE SWAP AWAY, onto the DEP-LESS preset: both deps prune (dep-b's
    // ladder hangs on the ignored INT for its full 1s grace). The
    // reply lands when the walk does — the deps are `dying` or freshly
    // `banished` here.
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["svc"],"preset":"bare"}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "svc", |p| p["state"] == "alive");
    wait_for_process(&socket, "dep-b", |p| p["state"] == "banished");
    wait_for_process(&socket, "dep-c", |p| p["state"] == "banished");

    // THE SWAP BACK: production's closure needs both deps again. The
    // acquisition awaits any in-flight ladder, constructs the deps
    // fresh, gates on their real verdicts, and raises. The reply
    // carries the whole arc.
    let (head, body) = post_json(
        &socket,
        "/pin",
        r#"{"names":["svc"],"preset":"production"}"#,
    );
    assert!(head.starts_with("HTTP/1.1 200"), "{head} {body}");
    wait_for_process(&socket, "svc", |p| p["state"] == "alive");
    wait_for_process(&socket, "dep-b", |p| p["state"] == "alive");
    wait_for_process(&socket, "dep-c", |p| p["state"] == "alive");

    let snapshot = processes(&socket);
    let svc = summary(&snapshot, "svc");
    let dep_b = summary(&snapshot, "dep-b");
    let dep_c = summary(&snapshot, "dep-c");
    assert_eq!(
        svc["active_preset"], "production",
        "the swap-back took: {svc}"
    );
    assert_eq!(
        svc["state"], "alive",
        "the swap-back never landed the hold: {svc}"
    );
    for dep in [dep_b, dep_c] {
        assert_eq!(
            dep["state"], "alive",
            "the dep was re-raised fresh, never refused as failed: {dep}"
        );
    }
    assert!(
        dep_b["restarts"].as_u64().expect("attempts") > b_attempts_before,
        "the re-raise is a fresh attempt on the reconstructed dep: {dep_b}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The corrective rite over the wire: the child crashes on its own →
/// `POST /processes/{name}/restart` revives it in place — new pid,
/// restarts bumped, `revive` separator, the pin intact.
#[test]
fn restart_revives_a_crashed_child_on_the_wire() {
    let dir = temp_e2e_dir("necroproc-e2e-restart-");
    let socket = dir.join("daemon.sock");
    let config_path = dir.join("necroproc.yaml");
    std::fs::write(
        &config_path,
        format!(
            "server:\n  socket: {}\n\nprocesses:\n  - name: doomed\n    cmd: {}\n    args: [--stdout-text, short-life, --stdout-every, 100, --exit-after, 1]\n",
            socket.display(),
            env!("CARGO_BIN_EXE_poltergeist")
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config_path, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    post_json(&socket, "/pin", r#"{"names":["doomed"]}"#);
    wait_for_process(&socket, "doomed", |p| p["state"].is_object());
    let corpse_pid = summary(&processes(&socket), "doomed")["pid"].clone();

    // The rite.
    let (head, body) = post_json(&socket, "/processes/doomed/restart", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(
        body.contains("\"attempt\":2"),
        "the response names the attempt: {body}"
    );

    wait_for_process(&socket, "doomed", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    let doomed = summary(&snapshot, "doomed");
    assert_ne!(
        doomed["pid"], corpse_pid,
        "a fresh child on the same slot: {doomed}"
    );
    assert_eq!(doomed["restarts"], 1, "{doomed}");
    assert_eq!(
        doomed["pinned"], true,
        "the pin survives the rite: {doomed}"
    );

    // The revived attempt's verse is history's SECOND copy — attempt
    // #1 streamed it too, and the interval now gates every line (the
    // first included), so the (revive) separator can land one tick
    // ahead of the new verse. Poll for the second copy.
    let mut dump = wait_for_dump(&socket, "doomed", "(revive)");
    let fresh = Instant::now() + Duration::from_secs(5);
    while dump.matches("short-life").count() < 2 && Instant::now() < fresh {
        std::thread::sleep(Duration::from_millis(50));
        let (_, fresh_dump) = get(&socket, "/processes/doomed/output");
        dump = fresh_dump;
    }
    assert!(
        dump.matches("short-life").count() >= 2,
        "the new attempt streams: {dump}"
    );
    assert!(dump.contains("spawn #1"), "history persists: {dump}");
    // The crash spoke first — the death banner sits between the
    // first attempt's history and the revive banner.
    match (
        dump.find("spawn #1"),
        dump.find("crashed #1 (exited (code 0))"),
        dump.find("(revive)"),
    ) {
        (Some(a), Some(b), Some(c)) => assert!(
            a < b && b < c,
            "raise, death, revive — in history order: {dump:?}"
        ),
        _ => panic!("the dump lost a daemon line: {dump:?}"),
    }
}

/// `POST /processes/revive`: ONE sweep claims every
/// crashed corpse and kicks each rite as its own walk. The receipt
/// names the corpses ALONE — the alive child keeps its pid, the idle
/// process is never claimed — the walks land (fresh pids, restarts
/// bumped), and a settled world refuses 409. The CLI verb rides the
/// same wire: the receipt line, then the refusal.
#[test]
fn revive_walks_every_corpse_and_refuses_a_settled_world() {
    // The tag stays short: the socket gains `.necroproc/daemon.sock`
    // (23 cells) under it, and macOS's sockaddr_un caps a path at
    // SUN_LEN (~104) — the long e2e tags do not fit.
    let dir = temp_e2e_dir("necroproc-e2e-batch-");
    // The CLI children discover their socket HOME-anchored (no
    // --config), so the daemon listens exactly there — the status
    // verb's idiom.
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists"))
        .expect("create the runtime dir");
    let config_path = dir.join("necroproc.yaml");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config_path,
        format!(
            "server:\n  socket: {}\n\nprocesses:\n  - name: doomed-a\n    cmd: {poltergeist}\n    args: [--stdout-text, doom-a, --stdout-every, 100, --exit-after, 2]\n  - name: doomed-b\n    cmd: {poltergeist}\n    args: [--stdout-text, doom-b, --stdout-every, 100, --exit-after, 2]\n  - name: monk\n    cmd: {poltergeist}\n    args: [--stdout-text, monk-rune, --stdout-every, 200]\n  - name: hermit\n    cmd: {poltergeist}\n    args: [--stdout-text, hermit-verse, --stdout-every, 300]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config_path, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // One pin: the doomed pair (exit-after 2 → both corpses) and monk
    // (alive forever) register; hermit stays UNTOUCHED — idle, no
    // handle, nothing for the sweep to claim.
    post_json(
        &socket,
        "/pin",
        r#"{"names":["doomed-a","doomed-b","monk"]}"#,
    );
    wait_for_process(&socket, "doomed-a", |p| p["state"].is_object());
    wait_for_process(&socket, "doomed-b", |p| p["state"].is_object());
    wait_for_process(&socket, "monk", |p| p["state"] == "alive");
    let monk_pid = summary(&processes(&socket), "monk")["pid"].clone();

    // THE SWEEP: the receipt names the corpse pair alone, in catalog
    // order — monk and hermit are alive, never claimed.
    let (head, body) = post_json(&socket, "/processes/revive", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let reply: Value = serde_json::from_str(&body).expect("the receipt parses");
    assert_eq!(
        reply["kicked"],
        serde_json::json!(["doomed-a", "doomed-b"]),
        "the corpses alone: {reply}"
    );

    // The walks LAND: both revive on their own time — fresh pids on
    // the same slots, restarts bumped. (The re-raised children exit
    // again after their own 2s — the window below is read promptly.)
    wait_for_process(&socket, "doomed-a", |p| p["state"] == "alive");
    wait_for_process(&socket, "doomed-b", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    for name in ["doomed-a", "doomed-b"] {
        let row = summary(&snapshot, name);
        assert_eq!(row["restarts"], 1, "the walk's fresh attempt: {row}");
        // The death record rides the wire — the ORIGINAL death
        // (attempt 1, the clean exit poltergeist performs), still on
        // the books after the walk made them alive again. History,
        // not a reset.
        assert_eq!(
            row["last_death"],
            serde_json::json!({"attempt": 1, "reason": {"crashed": {"exited": 0}}}),
            "the witnessed ending stays on the books: {row}"
        );
    }
    // The untouched hold their ground.
    let snapshot_now = processes(&socket);
    let monk = summary(&snapshot_now, "monk");
    assert_eq!(monk["pid"], monk_pid, "the alive attempt untouched: {monk}");
    assert_eq!(monk["restarts"], 0, "{monk}");
    let hermit = summary(&snapshot_now, "hermit");
    assert_eq!(
        hermit["state"], "idle",
        "unclaimed and idle — the lazy law left it alone: {hermit}"
    );
    assert_eq!(hermit["pid"], Value::Null, "{hermit}");

    // A settled world refuses — the CLI speaks the same refusal (the
    // doomed pair's re-raised children are still inside their 2s).
    let refused = run_cli(&dir, &["revive"]);
    assert!(
        !refused.status.success(),
        "nothing is crashed — the verb must fail: {}",
        String::from_utf8_lossy(&refused.stdout)
    );
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.contains("nothing is crashed"),
        "the refusal names its cause: {stderr}"
    );

    // The CLI verb's success ride: monk dies by signal, one call kicks
    // exactly its walk, the receipt line speaks, the child revives.
    let monk_pid_now = summary(&processes(&socket), "monk")["pid"]
        .as_u64()
        .expect("monk alive");
    necroproc::util::signal::signal_group(monk_pid_now as u32, libc::SIGKILL);
    wait_for_process(&socket, "monk", |p| p["state"].is_object());

    let walked = run_cli(&dir, &["revive"]);
    assert!(
        walked.status.success(),
        "the batch walks: {}",
        String::from_utf8_lossy(&walked.stderr)
    );
    let stdout = String::from_utf8_lossy(&walked.stdout);
    assert!(
        stdout.contains("○ monk kicked (reviving)") && stdout.contains("1 walk kicked"),
        "the receipt rides the styled stream: {stdout:?}"
    );
    wait_for_process(&socket, "monk", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE MASS-REVIVAL OVER THE DEGRADE: the dep dies, every live
/// dependent's own watchdog lands `degraded(dependency)` (the
/// children keep running); the sweep's candidates still match
/// `Crashed(_) | DepsFailed` alone — the degraded dependent drops
/// out AUTOMATICALLY, the receipt naming the corpse alone — and the
/// mass-revival story is restored for free: the sweep re-kicks the
/// corpse, the corpse lands alive, and every dependent's watchdog
/// flips the mark back — NO verb touching the parents, the recovery
/// IS the watchdog.
#[test]
fn the_sweep_revives_the_corpse_and_the_dependents_recover_themselves() {
    let dir = temp_e2e_dir("necroproc-e2e-revive-");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The closure up: postgres (the dep) and api (its dependent).
    post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    for name in ["postgres", "api"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }
    let api_pid = summary(&processes(&socket), "api")["pid"].clone();

    // THE DEP DIES: postgres is a corpse, api is MARKED — the same
    // child (pid unchanged), the degraded class on the tree.
    let pg_pid = summary(&processes(&socket), "postgres")["pid"]
        .as_u64()
        .expect("the alive dep's pid");
    necroproc::util::signal::signal_group(pg_pid as u32, libc::SIGKILL);
    wait_for_process(&socket, "postgres", |p| {
        p["state"].is_object() && p["state"]["crashed"]["exited"].is_null()
    });
    wait_for_process(&socket, "api", |p| is_degraded(p, "dependency"));
    assert_eq!(
        summary(&processes(&socket), "api")["pid"],
        api_pid,
        "the marked dependent never died"
    );

    // THE SWEEP: the receipt names the corpse ALONE — the degraded
    // dependent is not a candidate (the match never grew).
    let (head, body) = post_json(&socket, "/processes/revive", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head} {body}");
    let reply: Value = serde_json::from_str(&body).expect("the receipt parses");
    assert_eq!(
        reply["kicked"],
        serde_json::json!(["postgres"]),
        "the corpse alone — the degraded mark never sweeps: {reply}"
    );

    // THE MASS-REVIVAL, RESTORED FOR FREE: the corpse revives, the
    // moment every direct dep reads alive the mark flips back — the
    // dependent's pid NEVER moved, no restart verb ever touched it,
    // and nothing is crashed afterwards (the sweep's settled-world
    // law holds against the recovered world).
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert_eq!(api["pid"], api_pid, "the recovery walks nothing: {api}");
    assert_eq!(api["restarts"], 0, "no new attempt was born: {api}");

    let (head, body) = post_json(&socket, "/processes/revive", "");
    assert!(
        head.starts_with("HTTP/1.1 409"),
        "the recovered world is settled: {head} {body}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
