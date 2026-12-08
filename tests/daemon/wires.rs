//! The wire's records: the mid-walk visibility, the unpin's death
//! record, the lost-dependency degrade and the re-kick, the frozen
//! write refusals.

use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// `restarting` IS A WIRE WORD, VISIBLE MID-WALK: a live bounce whose
/// stop ladder takes the grace window (the child traps TERM, the
/// stop_timeout holds the kill stage) leaves the walk's command state
/// ON the snapshot between the verb's receipt and the fresh attempt's
/// verdict — then the walk lands alive and the receipt's attempt
/// number proves to be the truth.
#[test]
fn restarting_is_visible_mid_walk_on_the_wire() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-restarting-word-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: stubborn\n    cmd: {poltergeist}\n    args: [--ignore-term]\n    stop_timeout: 1500ms\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    post_json(&socket, "/pin", r#"{"names":["stubborn"]}"#);
    wait_for_process(&socket, "stubborn", |p| p["state"] == "alive");
    // THE CHILD SETTLES: the signal handlers register within the
    // process's first milliseconds — the verb's TERM must hit a child
    // whose ignore is installed, never a startup race.
    std::thread::sleep(Duration::from_millis(300));

    // THE VERB COMMANDS: the receipt answers at once; the walk's kill
    // stage holds `restarting` for the grace window.
    let (head, body) = post_json(&socket, "/processes/stubborn/restart", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.contains("\"attempt\":2"), "{body}");

    // THE WORD ON THE WIRE: the snapshot speaks `restarting` while the
    // kill ladder holds the walk (the trapped TERM burns the grace).
    let mut saw_restarting = false;
    let deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < deadline {
        let snapshot = processes(&socket);
        let state = summary(&snapshot, "stubborn")["state"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if state == "restarting" {
            saw_restarting = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        saw_restarting,
        "the command state is visible mid-walk — the grace window is the          snapshot's window"
    );
    // The walk lands: alive, the second attempt, the `manual-restart`
    // voice on the screen.
    wait_for_process(&socket, "stubborn", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "stubborn");
    assert_eq!(row["restarts"], 1, "{row}");
    wait_for_dump(&socket, "stubborn", "spawn #2 (manual-restart)");

    let _ = post_json(&socket, "/shutdown", "");
    let _daemon = _daemon;
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The death record over the wire: the kill family's ending is
/// the banner's twin fact. Pin a sleeper (no death on the books),
/// unpin it — the kill owns the ending, the banner speaks
/// `stopped #1 (unpin)`, and the snapshot carries the structured
/// record: attempt 1, the unpin token. The process is `banished` —
/// the record is exactly what its summary row will speak.
#[test]
fn the_unpins_ending_lands_on_the_wire_as_the_death_record() {
    let dir = std::env::temp_dir().join(format!(
        // Short tag: the socket gains `.necroproc/daemon.sock` under
        // it and macOS caps a UDS path at SUN_LEN (~104).
        "necroproc-e2e-death-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists"))
        .expect("create the runtime dir");
    let config_path = dir.join("necroproc.yaml");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config_path,
        format!(
            "server:\n  socket: {}\n\nprocesses:\n  - name: monk\n    cmd: {poltergeist}\n    args: [--stdout-text, monk-rune, --stdout-every, 100]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config_path, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Never summoned: no death on the books, nothing to report.
    let snapshot = processes(&socket);
    let monk = summary(&snapshot, "monk");
    assert_eq!(monk["restarts"], 0, "{monk}");
    assert!(
        monk["last_death"].is_null(),
        "an unstarted process never died: {monk}"
    );

    // The pin: alive, still no ending witnessed.
    post_json(&socket, "/pin", r#"{"names":["monk"]}"#);
    wait_for_process(&socket, "monk", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    let monk = summary(&snapshot, "monk");
    assert!(
        monk["last_death"].is_null(),
        "a running first attempt has no death: {monk}"
    );

    // The unpin: the kill ladder owns the ending — the record names
    // the attempt and the family token, and outlives the banishment.
    post_json(&socket, "/unpin", r#"{"names":["monk"]}"#);
    wait_for_process(&socket, "monk", |p| p["state"] == "banished");
    let snapshot = processes(&socket);
    let monk = summary(&snapshot, "monk");
    assert_eq!(
        monk["last_death"],
        serde_json::json!({"attempt": 1, "reason": "unpin"}),
        "the kill's ending is on the books: {monk}"
    );
    assert_eq!(
        monk["restarts"], 0,
        "one attempt ran, none restarted: {monk}"
    );

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// Failure semantics over the wire: a killed dep marks its ALIVE
/// direct dependent `Degraded(Dependency)` (the same child keeps
/// running) — and the dependent's restart follows the DEPS-FAILED
/// shape: the re-kick flips the dead dep into its own walk, the
/// corpse revives, the gate opens, and the marked dependent raises
/// again — one verb, the whole closure up.
#[test]
fn a_killed_dependency_degrades_the_dependent_and_the_restart_re_kicks() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-lost-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    let postgres_pid = summary(&processes(&socket), "postgres")["pid"]
        .as_u64()
        .expect("alive pid");

    // External SIGKILL to postgres's group (it is a session leader —
    // pgid == pid): the watcher reaps, the dep-watchdog fires.
    necroproc::util::signal::signal_group(postgres_pid as u32, libc::SIGKILL);
    wait_for_process(&socket, "postgres", |p| {
        p["state"].is_object() && p["state"]["crashed"]["exited"].is_null()
    });
    wait_for_process(&socket, "api", |p| is_degraded(p, "dependency"));
    let api_pid = summary(&processes(&socket), "api")["pid"].clone();

    // The daemon speaks postgres's ending; api is only MARKED by
    // the dep-watchdog (dependents keep running), so its screen
    // carries no death banner at all. The state speaks that story;
    // the screen is the child's alone.
    wait_for_dump(&socket, "postgres", "crashed #1 (killed by signal)");
    let api_dump = wait_for_dump(&socket, "api", "server-up");
    assert!(
        !api_dump.contains("stopped #") && !api_dump.contains("crashed #"),
        "the mark lands on the state, never the screen: {api_dump:?}"
    );

    // THE RE-KICK (the new entry row): the dependent's restart
    // follows the deps-failed shape — the retry cascade flips the
    // dead dep into ITS OWN walk (the corpse revives), awaits the
    // gate, and raises the marked dependent. One verb, the closure
    // up, the mark cleared by the recovery as the dep reads alive.
    let (head, body) = post_json(&socket, "/processes/api/restart", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.contains("attempt"), "{body}");
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    let fresh_pid = summary(&processes(&socket), "api")["pid"].clone();
    assert_ne!(
        fresh_pid, api_pid,
        "the marked attempt is REPLACED by the re-kick's raise: {fresh_pid} vs {api_pid}"
    );
}

/// The frozen status convention: 404 unknown names, 409 refused
/// rites — and refusals never disturb the daemon.
#[test]
fn the_write_endpoints_refuse_with_the_frozen_statuses() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-refuse-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Unknown name → 404 (pin AND unpin).
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["ghost"]}"#);
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    assert!(body.contains("no such process: ghost"), "{body}");
    let (head, _) = post_json(&socket, "/unpin", r#"{"names":["ghost"]}"#);
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");

    // Restart on a never-summoned slot → 409.
    let (head, body) = post_json(&socket, "/processes/api/restart", "");
    assert!(head.starts_with("HTTP/1.1 409"), "{head}");
    assert!(body.contains("never been started"), "{body}");

    // Pin + unpin + unpin again → the second unpin is 409.
    post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    let (head, _) = post_json(&socket, "/unpin", r#"{"names":["postgres"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "postgres", |p| p["state"] == "banished");
    let (head, body) = post_json(&socket, "/unpin", r#"{"names":["postgres"]}"#);
    assert!(head.starts_with("HTTP/1.1 409"), "{head}");
    assert!(body.contains("not pinned"), "{body}");

    // A pin over a BANISHED process re-summons it (fresh attempt #2).
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.contains("\"preset\":\"default\""), "{body}");
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    assert_eq!(
        summary(&processes(&socket), "postgres")["restarts"],
        1,
        "the re-pin was the second attempt"
    );

    // The daemon never wobbled.
    let (head, _) = get(&socket, "/health");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
}
