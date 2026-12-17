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
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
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
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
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

/// Interlocking 5-node cyclic topology:
/// `A3 -> B3`, `B3 -> C3 & D3`, `C3 -> A3 & E3`, `D3 -> A3`, `E3 -> B3`.
/// Pins cleanly, renders the focused status tree with promoted `B3` and
/// `· (deduped)` return edges, and unpins cleanly to `banished`.
#[test]
fn interlocking_five_node_cycle_pins_and_unpins_without_deadlock() {
    let dir = temp_e2e_dir("necroproc-e2e-cyc-a3-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: A3\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n\
             \x20   depends_on: [B3]\n\
             \x20 - name: B3\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n\
             \x20   depends_on: [C3, D3]\n\
             \x20 - name: C3\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n\
             \x20   depends_on: [A3, E3]\n\
             \x20 - name: D3\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n\
             \x20   depends_on: [A3]\n\
             \x20 - name: E3\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n\
             \x20   depends_on: [B3]\n",
            socket.display()
        ),
    )
    .expect("write A3 config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let pin_out = run_cli(&dir, &["pin", "A3"]);
    assert!(pin_out.status.success(), "{:?}", pin_out.status);

    for name in ["A3", "B3", "C3", "D3", "E3"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }

    let status_after = run_cli(&dir, &["status", "A3", "--nerd-font"]);
    assert!(status_after.status.success(), "{:?}", status_after.status);
    let stdout = String::from_utf8_lossy(&status_after.stdout);
    assert!(stdout.contains("A3 · alive"), "{stdout}");
    assert!(stdout.contains("B3 · alive"), "{stdout}");
    assert!(stdout.contains("· (deduped)"), "{stdout}");

    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["A3"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    for name in ["A3", "B3", "C3", "D3", "E3"] {
        wait_for_process(&socket, name, |p| p["state"] == "banished");
    }
}

/// HOT-ADDED CYCLIC TREE ON `/sse/events`:
/// Boot the daemon WITHOUT the cyclic processes, add them via
/// `POST /config/apply`, open `/sse/events`, pin `A3`, and verify
/// `/sse/events` delivers `state: alive` for EVERY member (`A3..E3`)
/// — never going silent after `pinned`/`summoning` — and later delivers
/// `state: banished` for EVERY member on `unpin`.
#[test]
fn hot_added_cyclic_tree_relays_every_state_transition_on_sse_events() {
    use std::collections::BTreeSet;
    use std::time::Instant;

    let dir = temp_e2e_dir("necroproc-e2e-cyc-apply-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    // Boot with an unrelated seed process only — none of A3..E3 exist yet.
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: seed\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n",
            socket.display()
        ),
    )
    .expect("write initial seed config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Hot-add the 5-node interlocking cyclic tree via config apply.
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: seed\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n\
             \x20 - name: A3\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n\
             \x20   depends_on: [B3]\n\
             \x20 - name: B3\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n\
             \x20   depends_on: [C3, D3]\n\
             \x20 - name: C3\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n\
             \x20   depends_on: [A3, E3]\n\
             \x20 - name: D3\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n\
             \x20   depends_on: [A3]\n\
             \x20 - name: E3\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: []\n\
             \x20   depends_on: [B3]\n",
            socket.display()
        ),
    )
    .expect("rewrite config with cyclic tree");
    wait_for_pending(&socket);
    let (head, body) = post_json(&socket, "/config/apply", "");
    assert!(
        head.starts_with("HTTP/1.1 2"),
        "apply landed: {head} {body}"
    );

    // Subscribe to `/sse/events` BEFORE pinning A3.
    let (mut events, _) = open_sse(&socket, "/sse/events");

    let (head, body) = post_json(&socket, "/pin", r#"{"names":["A3"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "pin landed: {head} {body}");

    // Every hot-added cycle member MUST report `state: alive` on `/sse/events`.
    let expected: BTreeSet<&str> = ["A3", "B3", "C3", "D3", "E3"].into_iter().collect();
    let mut alive_seen: BTreeSet<String> = BTreeSet::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && alive_seen.len() < expected.len() {
        if let Some(frame) = read_frame_tolerant(&mut events)
            && !frame.is_empty()
            && frame.contains("data: ")
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(sse_data(&frame))
            && val["type"] == "state"
            && val["state"] == "alive"
            && let Some(name) = val["name"].as_str()
            && expected.contains(name)
        {
            alive_seen.insert(name.to_owned());
        }
    }
    assert_eq!(
        alive_seen.len(),
        expected.len(),
        "every hot-added cyclic member must emit state=alive on /sse/events; saw {alive_seen:?}"
    );

    // Unpin A3 and verify every member reports `state: banished` on `/sse/events`.
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["A3"]}"#);
    assert!(
        head.starts_with("HTTP/1.1 2"),
        "unpin landed: {head} {body}"
    );

    let mut banished_seen: BTreeSet<String> = BTreeSet::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && banished_seen.len() < expected.len() {
        if let Some(frame) = read_frame_tolerant(&mut events)
            && !frame.is_empty()
            && frame.contains("data: ")
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(sse_data(&frame))
            && val["type"] == "state"
            && val["state"] == "banished"
            && let Some(name) = val["name"].as_str()
            && expected.contains(name)
        {
            banished_seen.insert(name.to_owned());
        }
    }
    assert_eq!(
        banished_seen.len(),
        expected.len(),
        "every hot-added cyclic member must emit state=banished on /sse/events; saw {banished_seen:?}"
    );
}

/// CONFIG APPLY `depends_on` ADD / REMOVE / RE-ADD WITHOUT RESTART:
/// pinning `a` (`a -> b`), adding idle `c` via `config apply` auto-inits
/// `c` AND attaches it under `a` in `/processes` and `status` without
/// restarting `a`; removing `c` banishes `c` and drops it from `a`'s
/// `depends_on`; re-adding `c` auto-inits `c` AGAIN without restarting `a`.
#[test]
fn config_apply_inits_new_dep_and_re_inits_removed_dep_without_restart() {
    let dir = temp_e2e_dir("necroproc-e2e-apply-dep-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    let write_cfg = |a_deps: &str| {
        std::fs::write(
            &config,
            format!(
                "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
                 processes:\n\
                 \x20 - name: a\n\
                 \x20   cmd: {poltergeist}\n\
                 \x20   args: []\n\
                 {a_deps}\
                 \x20 - name: b\n\
                 \x20   cmd: {poltergeist}\n\
                 \x20   args: []\n\
                 \x20 - name: c\n\
                 \x20   cmd: {poltergeist}\n\
                 \x20   args: []\n",
                socket.display()
            ),
        )
        .expect("write config");
    };

    write_cfg("    depends_on: [b]\n");
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (head, body) = post_json(&socket, "/pin", r#"{"names":["a"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    wait_for_process(&socket, "a", |p| p["state"] == "alive");
    wait_for_process(&socket, "b", |p| p["state"] == "alive");
    assert_eq!(summary(&processes(&socket), "c")["state"], "idle");
    let a_pid = summary(&processes(&socket), "a")["pid"].clone();

    // Apply 1: add idle dep `c` to `a` (`depends_on: [b, c]`).
    write_cfg("    depends_on: [b, c]\n");
    wait_for_pending(&socket);
    let (head, body) = post_json(&socket, "/config/apply", "");
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    assert!(body.contains(r#""restarted":[]"#), "{body}");

    wait_for_process(&socket, "c", |p| p["state"] == "alive");
    wait_for_process(&socket, "a", |p| {
        p["depends_on"] == serde_json::json!(["b", "c"])
    });
    let snap = processes(&socket);
    assert_eq!(summary(&snap, "a")["pid"], a_pid, "a never restarted");
    assert_eq!(summary(&snap, "a")["restarts"], 0);
    let out = run_cli(&dir, &["status", "a", "--nerd-font"]);
    assert!(out.status.success(), "{:?}", out.status);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("├─ ● b · alive") && stdout.contains("└─ ● c · alive"),
        "c nests under a immediately: {stdout}"
    );

    // Apply 2: remove `c` (`depends_on: [b]`).
    write_cfg("    depends_on: [b]\n");
    wait_for_pending(&socket);
    let (head, body) = post_json(&socket, "/config/apply", "");
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");

    wait_for_process(&socket, "c", |p| p["state"] == "banished");
    wait_for_process(&socket, "a", |p| {
        p["depends_on"] == serde_json::json!(["b"])
    });
    let out = run_cli(&dir, &["status", "a", "--nerd-font"]);
    assert!(out.status.success(), "{:?}", out.status);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.contains("● c") && !stdout.contains("○ c"),
        "removed dep drops from status a: {stdout}"
    );

    // Apply 3: re-add `c` (`depends_on: [b, c]`) -> must auto-init AGAIN!
    write_cfg("    depends_on: [b, c]\n");
    wait_for_pending(&socket);
    let (head, body) = post_json(&socket, "/config/apply", "");
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");

    wait_for_process(&socket, "c", |p| p["state"] == "alive");
    wait_for_process(&socket, "a", |p| {
        p["depends_on"] == serde_json::json!(["b", "c"])
    });
    let snap = processes(&socket);
    assert_eq!(summary(&snap, "a")["pid"], a_pid, "a still never restarted");
    assert_eq!(summary(&snap, "a")["restarts"], 0);
    assert_eq!(summary(&snap, "c")["restarts"], 1, "c rose a second time");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean temp dir");
}

/// CONFIG APPLY REMOVING & RE-ADDING CYCLIC DEPS:
/// 1. `a -> b -> c -> a` pinned at `a`, remove `c -> a` via `config apply`:
///    `a, b, c` stay alive (same PIDs), `c.depends_on` & `c.cyclic` clear,
///    and `status a` no longer renders `a` under `c`.
/// 2. Remove `a -> b` (`a: []`, `b -> c -> a`): `b` and `c` banish,
///    `a.depends_on` clears, `status a` renders only `a`.
/// 3. Re-add full cycle (`a -> b`, `c -> a`): `b` and `c` auto-init without
///    restarting `a`, `status a` renders `a -> b -> c -> a · (deduped)`,
///    and `unpin a` banishes all three cleanly.
#[test]
fn config_apply_drops_removed_cyclic_dep_and_re_adds_cyclic_edge_cleanly() {
    let dir = temp_e2e_dir("necroproc-e2e-cyc-cfg-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    let write_cfg = |a_deps: &str, c_deps: &str| {
        std::fs::write(
            &config,
            format!(
                "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
                 processes:\n\
                 \x20 - name: a\n\
                 \x20   cmd: {poltergeist}\n\
                 \x20   args: []\n\
                 {a_deps}\
                 \x20 - name: b\n\
                 \x20   cmd: {poltergeist}\n\
                 \x20   args: []\n\
                 \x20   depends_on: [c]\n\
                 \x20 - name: c\n\
                 \x20   cmd: {poltergeist}\n\
                 \x20   args: []\n\
                 {c_deps}",
                socket.display()
            ),
        )
        .expect("write config");
    };

    write_cfg("    depends_on: [b]\n", "    depends_on: [a]\n");
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (head, body) = post_json(&socket, "/pin", r#"{"names":["a"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    for name in ["a", "b", "c"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }
    let initial = processes(&socket);
    let pid_a = summary(&initial, "a")["pid"].clone();
    let pid_b = summary(&initial, "b")["pid"].clone();
    let pid_c = summary(&initial, "c")["pid"].clone();

    // Apply 1: drop cyclic back-edge `c -> a`.
    write_cfg("    depends_on: [b]\n", "");
    wait_for_pending(&socket);
    let (head, body) = post_json(&socket, "/config/apply", "");
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");

    wait_for_process(&socket, "c", |p| p["depends_on"] == serde_json::json!([]));
    let snap = processes(&socket);
    assert_eq!(summary(&snap, "a")["pid"], pid_a);
    assert_eq!(summary(&snap, "b")["pid"], pid_b);
    assert_eq!(summary(&snap, "c")["pid"], pid_c);
    assert_eq!(summary(&snap, "c")["cyclic"], serde_json::json!([]));
    let out = run_cli(&dir, &["status", "a", "--nerd-font"]);
    assert!(out.status.success(), "{:?}", out.status);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.matches("● a · alive").count(),
        1,
        "dropped cyclic back-edge must not linger under c: {stdout}"
    );

    // Apply 2: drop `a -> b` (with `b -> c -> a` left unrooted).
    write_cfg("", "    depends_on: [a]\n");
    wait_for_pending(&socket);
    let (head, body) = post_json(&socket, "/config/apply", "");
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");

    wait_for_process(&socket, "b", |p| p["state"] == "banished");
    wait_for_process(&socket, "c", |p| p["state"] == "banished");
    wait_for_process(&socket, "a", |p| p["depends_on"] == serde_json::json!([]));
    assert_eq!(summary(&processes(&socket), "a")["pid"], pid_a);

    // Apply 3: restore full cycle `a -> b -> c -> a` -> b and c auto-init!
    write_cfg("    depends_on: [b]\n", "    depends_on: [a]\n");
    wait_for_pending(&socket);
    let (head, body) = post_json(&socket, "/config/apply", "");
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");

    wait_for_process(&socket, "b", |p| p["state"] == "alive");
    wait_for_process(&socket, "c", |p| p["state"] == "alive");
    wait_for_process(&socket, "a", |p| {
        p["depends_on"] == serde_json::json!(["b"]) && p["cyclic"] == serde_json::json!(["b"])
    });
    assert_eq!(
        summary(&processes(&socket), "a")["pid"],
        pid_a,
        "a never restarted across all 3 applies"
    );
    let out = run_cli(&dir, &["status", "a", "--nerd-font"]);
    assert!(out.status.success(), "{:?}", out.status);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("· (deduped)"),
        "restored cycle renders (deduped): {stdout}"
    );

    // Unpinning `a` after hot-reloaded cycle restoration must still banish all 3.
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["a"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    for name in ["a", "b", "c"] {
        wait_for_process(&socket, name, |p| p["state"] == "banished");
    }

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean temp dir");
}

/// CONFIG APPLY + DEPENDENCY WATCH (`dep.rs`): attaching an already-crashed
/// dep to a running process via `config apply` immediately degrades the parent
/// (`degraded(dependency)`), and detaching it immediately recovers to `alive`.
#[test]
fn config_apply_attaching_and_detaching_a_crashed_dep_degrades_and_recovers_parent() {
    let dir = temp_e2e_dir("necroproc-e2e-apply-deg-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    let write_cfg = |a_deps: &str| {
        std::fs::write(
            &config,
            format!(
                "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
                 processes:\n\
                 \x20 - name: a\n\
                 \x20   cmd: {poltergeist}\n\
                 \x20   args: []\n\
                 {a_deps}\
                 \x20 - name: broken\n\
                 \x20   cmd: {poltergeist}\n\
                 \x20   args: [--exit-code, \"1\", --exit-after, \"0\"]\n",
                socket.display()
            ),
        )
        .expect("write config");
    };

    write_cfg("");
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (head, body) = post_json(&socket, "/pin", r#"{"names":["a"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    wait_for_process(&socket, "a", |p| p["state"] == "alive");

    let _ = post_json(&socket, "/pin", r#"{"names":["broken"]}"#);
    wait_for_process(&socket, "broken", |p| p["state"].get("crashed").is_some());

    // Apply 1: attach the already-crashed `broken` to `a` -> immediate degrade.
    write_cfg("    depends_on: [broken]\n");
    wait_for_pending(&socket);
    let (head, body) = post_json(&socket, "/config/apply", "");
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    wait_for_process(&socket, "a", |p| is_degraded(p, "dependency"));

    // Apply 2: detach `broken` from `a` -> immediate recovery to `alive`.
    write_cfg("");
    wait_for_pending(&socket);
    let (head, body) = post_json(&socket, "/config/apply", "");
    assert!(head.starts_with("HTTP/1.1 2"), "{head} {body}");
    wait_for_process(&socket, "a", |p| p["state"] == "alive");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean temp dir");
}
