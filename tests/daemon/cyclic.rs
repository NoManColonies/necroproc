//! CYCLIC DEPENDENCIES (item 102), end-to-end against the real daemon
//! binary and real poltergeist children on PTYs:
//!
//! 1. `cyclic_pair_pins_rises_reports_mark_and_renders_deduped`:
//!    `a ↔ b` pins without deadlocking, both rise `alive`, `/processes`
//!    serves the union-graph `cyclic` mark, and `necroproc status`
//!    renders the return edge with `· (deduped)`.
//! 2. `unpinning_the_last_pin_kills_the_whole_cycle`:
//!    `a → b → c → a` pinned at `a`, then `unpin a` — every member walks
//!    its full death path (`banished`, `last_death.reason == "unpin"`),
//!    no member is immortal, and re-pinning raises fresh handles cleanly.
//! 3. `pinned_survivor_and_rotation_keep_the_cycle_alive_until_last_unpin`:
//!    `a → b → c → a` pinned at `a` → pin `b` & unpin `a` (chain stays
//!    alive, same PIDs!) → pin `c` & unpin `b` (THE ROTATION: chain
//!    stays alive, same PIDs!) → unpin `c` (whole chain dies cleanly!).

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use crate::common::*;
use crate::helpers::*;

/// Write a 3-node cycle `a → b → c → a` using real poltergeist children.
fn write_three_cycle_config(dir: &Path, socket: &Path) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: a\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, a-tick, --stdout-every, 200]\n\
             \x20   depends_on: [b]\n\
             \x20 - name: b\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, b-tick, --stdout-every, 200]\n\
             \x20   depends_on: [c]\n\
             \x20 - name: c\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, c-tick, --stdout-every, 200]\n\
             \x20   depends_on: [a]\n",
            socket.display()
        ),
    )
    .expect("write three-cycle config");
    config
}

/// Real `a ↔ b` config pins without deadlocking, serves `cyclic` marks
/// on `GET /processes`, and renders `· (deduped)` in `necroproc status`.
#[test]
fn cyclic_pair_pins_rises_reports_mark_and_renders_deduped() {
    let dir = temp_e2e_dir("necroproc-e2e-cyc-pair-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: alpha\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, alpha-up, --stdout-every, 200]\n\
             \x20   depends_on: [beta]\n\
             \x20 - name: beta\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, beta-up, --stdout-every, 200]\n\
             \x20   depends_on: [alpha]\n",
            socket.display()
        ),
    )
    .expect("write cyclic pair config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (head, body) = post_json(&socket, "/pin", r#"{"names":["alpha"]}"#);
    assert!(
        head.starts_with("HTTP/1.1 2"),
        "cyclic pin succeeds without deadlock: {head} {body}"
    );
    wait_for_process(&socket, "alpha", |p| p["state"] == "alive");
    wait_for_process(&socket, "beta", |p| p["state"] == "alive");

    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "alpha")["cyclic"],
        serde_json::json!(["beta"]),
        "alpha marks beta cyclic"
    );
    assert_eq!(
        summary(&snapshot, "beta")["cyclic"],
        serde_json::json!(["alpha"]),
        "beta marks alpha cyclic"
    );

    let output = run_cli(&dir, &["status", "--nerd-font"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.contains("● alpha · alive"), "{stdout}");
    assert!(stdout.contains("└─ ● beta · alive"), "{stdout}");
    assert!(
        stdout.contains("   └─ ● alpha · alive") && stdout.contains("· (deduped)"),
        "return edge speaks (deduped): {stdout}"
    );
}

/// UNPIN-THE-LAST-PIN (the immortality regression pin):
/// `a → b → c → a` pinned at `a`, then `unpin a` → the entire chain
/// dies (`banished`), every member walks its full death path (`unpin`),
/// and every handle drops (verified by a clean re-pin afterwards).
#[test]
fn unpinning_the_last_pin_kills_the_whole_cycle() {
    let dir = temp_e2e_dir("necroproc-e2e-cyc-unpin-");
    let socket = dir.join("daemon.sock");
    let config = write_three_cycle_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (head, body) = post_json(&socket, "/pin", r#"{"names":["a"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    for name in ["a", "b", "c"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }

    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["a"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");

    for name in ["a", "b", "c"] {
        wait_for_process(&socket, name, |p| p["state"] == "banished");
    }
    let snapshot = processes(&socket);
    for name in ["a", "b", "c"] {
        let proc = summary(&snapshot, name);
        assert_eq!(proc["pinned"], false, "{name} unpinned: {proc}");
        assert!(proc["pid"].is_null(), "{name} has no live pid: {proc}");
        assert_eq!(
            proc["last_death"]["reason"], "unpin",
            "{name} walked its full unpin death path: {proc}"
        );
    }

    // Re-pinning afterwards proves every old handle dropped cleanly.
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["a"]}"#);
    assert!(
        head.starts_with("HTTP/1.1 2"),
        "re-pin succeeds: {head} {body}"
    );
    for name in ["a", "b", "c"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }
}

/// PINNED-SURVIVOR + THE ROTATION:
/// `a → b → c → a` pinned at `a` → pin `b` & unpin `a` (chain lives,
/// zero drops!) → pin `c` & unpin `b` (ownership rotates to
/// `pin → c → a → b` strong, `b → c` weak — chain lives, zero drops!)
/// → unpin `c` (last pin gone — whole chain dies cleanly!).
#[test]
fn pinned_survivor_and_rotation_keep_the_cycle_alive_until_last_unpin() {
    let dir = temp_e2e_dir("necroproc-e2e-cyc-rot-");
    let socket = dir.join("daemon.sock");
    let config = write_three_cycle_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Initial pin at A.
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["a"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    for name in ["a", "b", "c"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }
    let initial = processes(&socket);
    let pid_a = summary(&initial, "a")["pid"].as_u64().expect("a pid");
    let pid_b = summary(&initial, "b")["pid"].as_u64().expect("b pid");
    let pid_c = summary(&initial, "c")["pid"].as_u64().expect("c pid");

    // PINNED-SURVIVOR: pin B, then unpin A — chain stays alive, same PIDs.
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["b"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["a"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    std::thread::sleep(Duration::from_millis(250));

    let after_survivor = processes(&socket);
    assert_eq!(summary(&after_survivor, "a")["pinned"], false);
    assert_eq!(summary(&after_survivor, "b")["pinned"], true);
    assert_eq!(summary(&after_survivor, "c")["pinned"], false);
    assert_eq!(summary(&after_survivor, "a")["state"], "alive");
    assert_eq!(summary(&after_survivor, "b")["state"], "alive");
    assert_eq!(summary(&after_survivor, "c")["state"], "alive");
    assert_eq!(summary(&after_survivor, "a")["pid"].as_u64(), Some(pid_a));
    assert_eq!(summary(&after_survivor, "b")["pid"].as_u64(), Some(pid_b));
    assert_eq!(summary(&after_survivor, "c")["pid"].as_u64(), Some(pid_c));

    // THE ROTATION: pin C, then unpin B — ownership rotates to C → A → B,
    // whole chain stays alive with the exact same PIDs (no drops!).
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["c"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["b"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    std::thread::sleep(Duration::from_millis(250));

    let after_rotation = processes(&socket);
    assert_eq!(summary(&after_rotation, "a")["pinned"], false);
    assert_eq!(summary(&after_rotation, "b")["pinned"], false);
    assert_eq!(summary(&after_rotation, "c")["pinned"], true);
    assert_eq!(summary(&after_rotation, "a")["state"], "alive");
    assert_eq!(summary(&after_rotation, "b")["state"], "alive");
    assert_eq!(summary(&after_rotation, "c")["state"], "alive");
    assert_eq!(summary(&after_rotation, "a")["pid"].as_u64(), Some(pid_a));
    assert_eq!(summary(&after_rotation, "b")["pid"].as_u64(), Some(pid_b));
    assert_eq!(summary(&after_rotation, "c")["pid"].as_u64(), Some(pid_c));

    // FINAL COLLAPSE: unpin C — the last rotated pin leaves, whole chain dies.
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["c"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    for name in ["a", "b", "c"] {
        wait_for_process(&socket, name, |p| p["state"] == "banished");
    }
}
