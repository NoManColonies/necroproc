//! THE PIN SWARM (item 54): the per-name arming sweep — a pinned name
//! keeps its armed preset, an unpinned one arms its default — the
//! concurrent join (two gates walked together, not one-then-other),
//! the ride-to-end failure law (the aggregate names the refused, the
//! landed stay pinned), and the aim law (`--preset` seats only on the
//! single-name pin; the multi-name drop is spoken by the CLI and
//! armed around by the daemon, the `validated` frame speaking each
//! target's own resolved preset).

use serde_json::Value;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The swarm world: two slow-gate roots (3-second log checks), a
/// never-passing check (the refused walk), an instant root, and a
/// two-preset process (the aim law's seat/drop/keep face).
fn write_swarm_config(dir: &Path, socket: &Path) -> PathBuf {
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: gate-a\n    cmd: /bin/sh\n    args: [-c, \"sleep 3; echo gate-a-ready; exec sleep 60\"]\n    check:\n      log:\n        pattern: \"gate-a-ready\"\n  - name: gate-b\n    cmd: /bin/sh\n    args: [-c, \"sleep 3; echo gate-b-ready; exec sleep 60\"]\n    check:\n      log:\n        pattern: \"gate-b-ready\"\n  - name: swift\n    cmd: /bin/sh\n    args: [-c, 'exec sleep 60']\n  - name: picky\n    presets:\n      - name: production\n        cmd: /bin/sh\n        args: [-c, 'exec sleep 60']\n      - name: debug\n        cmd: /bin/sh\n        args: [-c, 'exec sleep 60']\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// THE SWARM WALKS TOGETHER: two 3-second gates pinned in ONE request
/// land inside one gate window — a sequential walk would burn six
/// seconds on the same request.
#[test]
fn the_swarm_walks_two_roots_together_not_one_then_the_other() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-swarm-together-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_swarm_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let start = Instant::now();
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["gate-a","gate-b"]}"#);
    let elapsed = start.elapsed();
    assert!(
        head.starts_with("HTTP/1.1 2"),
        "the swarm lands: {head} {body}"
    );
    assert!(
        elapsed < Duration::from_secs(6),
        "two 3s gates walked TOGETHER (a sequential pair burns six): {elapsed:?}"
    );
    for name in ["gate-a", "gate-b"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }
    // The rows speak in the armed set's order, each its own resolved
    // preset (the shorthand worlds' implicit `default`).
    let reply: Value = serde_json::from_str(&body).expect("the reply parses");
    let pinned = reply["pinned"].as_array().expect("the rows");
    assert_eq!(pinned.len(), 2, "both roots landed: {body}");
    assert_eq!(pinned[0]["name"], "gate-a");
    assert_eq!(pinned[0]["preset"], "default");
    assert_eq!(pinned[1]["name"], "gate-b");
    assert_eq!(pinned[1]["preset"], "default");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SWEEP'S WHOLE REFUSAL: an explicit preset one target does not
/// hold refuses the whole request BEFORE anything arms — nothing
/// THE WHOLE-REFUSAL FACES: nothing armed, nothing walked. The
/// unknown NAME refuses a multi-name request before the swarm (the
/// peer never raised); the unknown PRESET refuses the single-name aim
/// at the sweep (the flag seats only there — a multi-name request
/// drops it and arms defaults instead).
#[test]
fn the_refusals_walk_nothing() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-swarm-refuse-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_swarm_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE UNKNOWN NAME: a multi-name request with one stranger refuses
    // whole — the innocent peer never raised.
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["picky","ghost"]}"#);
    assert!(head.contains("404"), "the stranger refuses: {head} {body}");
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "picky")["state"],
        "idle",
        "the peer never walked: {body}"
    );

    // THE UNKNOWN PRESET, single-name: the flag seats only here, and
    // the sweep refuses whole — nothing armed, nothing pinned.
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["picky"],"preset":"staging"}"#);
    assert!(
        head.contains("409"),
        "the unknown preset refuses whole: {head} {body}"
    );
    assert!(
        body.contains("picky has no preset `staging`"),
        "the refusal names the process and the preset: {body}"
    );
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "picky")["pinned"],
        false,
        "nothing armed, nothing pinned"
    );

    // AND THE MULTI-NAME FACE DROPS THE SAME FLAG: the request that
    // would have refused lands — each name its own default.
    let (head, body) = post_json(
        &socket,
        "/pin",
        r#"{"names":["picky","swift"],"preset":"staging"}"#,
    );
    assert!(
        head.starts_with("HTTP/1.1 2"),
        "the dropped flag arms defaults instead: {head} {body}"
    );
    wait_for_process(&socket, "picky", |p| p["state"] == "alive");
    wait_for_process(&socket, "swift", |p| p["state"] == "alive");
    let reply: Value = serde_json::from_str(&body).expect("the reply parses");
    let rows = reply["pinned"].as_array().expect("the rows");
    assert_eq!(rows[0]["preset"], "production");
    assert_eq!(rows[1]["preset"], "default");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
/// THE AIM LAW: `--preset` seats only on the single-name pin. The
/// multi-name request DROPS it (the sweep arms each name its own
/// default, the `validated` frame speaking the resolved pairs), the
/// single-name request SEATS it (the swap), and the pinned name KEEPS
/// its armed preset through a bare multi-name pin.
#[test]
fn the_preset_seats_only_on_the_single_name_aim() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-swarm-aim-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");

    let config = write_swarm_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE MULTI-NAME DROP, streamed: the validated frame carries the
    // resolved pairs — `debug` was NOT applied to picky; each name
    // armed its own default-pin preset.
    let (mut stream, head) = open_progress(
        &socket,
        "/pin",
        r#"{"names":["picky","swift"],"preset":"debug"}"#,
    );
    assert!(head.contains("200"), "the streamed pin rides: {head}");
    let validated = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&validated), "validated");
    assert_eq!(
        progress_targets_full(&validated),
        vec![
            ("picky".to_owned(), Some("production".to_owned())),
            ("swift".to_owned(), Some("default".to_owned())),
        ],
        "the drop armed each name its own default; the frame speaks the pairs"
    );
    let (words, terminal) = read_to_terminal(&mut stream);
    assert_eq!(words.last().expect("the terminal"), "success");
    let receipt = progress_terminal(&terminal);
    let rows = receipt["success"]["pin"]["pinned"]
        .as_array()
        .expect("the rows");
    assert_eq!(rows[0]["name"], "picky");
    assert_eq!(rows[0]["preset"], "production");
    assert_eq!(rows[1]["name"], "swift");
    assert_eq!(rows[1]["preset"], "default");
    wait_for_process(&socket, "picky", |p| p["state"] == "alive");
    wait_for_process(&socket, "swift", |p| p["state"] == "alive");

    // THE SINGLE-NAME SEAT: the same flag lands — the swap to debug.
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["picky"],"preset":"debug"}"#);
    assert!(
        head.starts_with("HTTP/1.1 2"),
        "the single-name pin seats the preset: {head} {body}"
    );
    wait_for_process(&socket, "picky", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "picky")["active_preset"],
        "debug",
        "the swap walked: {body}"
    );
    let pid = summary(&snapshot, "picky")["pid"].clone();

    // THE KEEP THROUGH THE WIRE: a bare multi-name pin never
    // re-configures the pinned name — picky's row keeps its armed
    // `debug`, the attempt is reused (no swap), swift arms its default.
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["picky","swift"]}"#);
    assert!(
        head.starts_with("HTTP/1.1 2"),
        "the keep lands: {head} {body}"
    );
    let reply: Value = serde_json::from_str(&body).expect("the reply parses");
    let rows = reply["pinned"].as_array().expect("the rows");
    assert_eq!(rows[0]["name"], "picky");
    assert_eq!(
        rows[0]["preset"], "debug",
        "the armed preset kept, not the default: {body}"
    );
    assert_eq!(rows[1]["preset"], "default");
    wait_for_process(&socket, "picky", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "picky")["pid"],
        pid,
        "the keep reused the attempt — no swap"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CLI SPEAKS THE DROP: a multi-name `pin --preset` announces the
/// ignored flag on stderr and pins anyway — each root its own default.
#[test]
fn the_cli_speaks_the_multi_name_preset_drop() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-swarm-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_swarm_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let config_arg = config.to_str().expect("the config path").to_owned();
    let output = run_cli(
        &dir,
        &[
            "pin",
            "picky",
            "swift",
            "--preset",
            "debug",
            "--config",
            &config_arg,
        ],
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--preset debug ignored — pinning 2 processes"),
        "the drop is spoken: {stderr}"
    );
    assert!(
        output.status.success(),
        "the pin lands despite the dropped flag: {stderr}"
    );
    for (name, preset) in [("picky", "production"), ("swift", "default")] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
        let snapshot = processes(&socket);
        assert_eq!(
            summary(&snapshot, name)["active_preset"],
            preset,
            "{name} armed its own default, never the dropped flag"
        );
    }

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
