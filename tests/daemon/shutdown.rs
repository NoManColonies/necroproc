//! The shutdown paths: the whole crypt laid to rest, the ctrl-c
//! verbs path, the follower's end.

use std::io::Read;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// Poll until the pid is no longer signalable — dead AND reaped (a
/// zombie still answers `kill(pid, 0)`, and the point of the shutdown
/// story is that nothing of the cascade lingers).
fn wait_pid_gone(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        // Safety: kill(2) with signal 0 is the existence probe.
        if unsafe { libc::kill(pid as i32, 0) } != 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{pid} still lives");
}

/// The goodbye end-to-end: `necroproc shutdown` releases
/// the pins, the cascade runs to its end, and the reply only arrives
/// once nothing lingers — children dead and reaped, then the daemon's
/// socket, pid file, and process itself gone.
#[test]
fn shutdown_lays_the_whole_crypt_to_rest() {
    let dir = std::env::temp_dir().join(format!("necroproc-cli-shutdown-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let output = run_cli(&dir, &["pin", "api"]);
    assert!(output.status.success(), "{:?}", output.status);
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    let pids: Vec<u32> = ["api", "postgres"]
        .iter()
        .map(|name| {
            summary(&processes(&socket), name)["pid"]
                .as_u64()
                .expect("alive pid") as u32
        })
        .collect();

    // The goodbye. The pinned tree lays down — the marks reach the
    // running nodes (the idle strays were never alive) — and the
    // finish line is the daemon's own farewell.
    let output = run_cli(&dir, &["shutdown"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        stdout.contains("1 pin released — daemon shut down"),
        "{stdout}"
    );

    // The endpoint waits for the settle BEFORE replying, so by the time
    // the CLI printed its line, the children were already dead and
    // reaped — no orphans, no lingerers.
    for pid in pids {
        wait_pid_gone(pid);
    }

    // The daemon exits right after the reply: socket + pid file
    // unlinked, process reaped.
    let pid_path = dir.join(".necroproc").join("daemon.pid");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut gone = false;
    while Instant::now() < deadline {
        if !socket.exists() && !pid_path.exists() {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(gone, "the socket and pid file must not outlive the goodbye");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut exited = false;
    while Instant::now() < deadline {
        if daemon.exited() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(exited, "the daemon process itself must exit");
}

/// The daemon's OWN terminal interrupt walks the verb's path: SIGINT
/// delivered straight to the daemon process (no endpoint call) still
/// releases the pins, walks the kill ladders to their end, and only
/// then lets the daemon die — children reaped before the exit, socket
/// and pid file unlinked after. The orphan tripwire the shutdown
/// verb's E2E runs, now against the ctrl-c entry.
#[test]
fn ctrl_c_walks_the_shutdown_verbs_path() {
    let dir = std::env::temp_dir().join(format!("necroproc-cli-sigint-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let output = run_cli(&dir, &["pin", "api"]);
    assert!(output.status.success(), "{:?}", output.status);
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    let pids: Vec<u32> = ["api", "postgres"]
        .iter()
        .map(|name| {
            summary(&processes(&socket), name)["pid"]
                .as_u64()
                .expect("alive pid") as u32
        })
        .collect();

    // The daemon's own ctrl-c: the harness signals the group leader
    // exactly as a terminal interrupt would (the PTY children live in
    // their own groups — the signal lands on the daemon alone).
    necroproc::util::signal::signal_group(daemon.pid(), libc::SIGINT);

    // The cascade runs BEFORE the exit: children dead and reaped (the
    // orphan tripwire — an interrupted daemon must not orphan the
    // horde), then the epilogue unlinks socket + pid file, then the
    // process itself is gone.
    for pid in pids {
        wait_pid_gone(pid);
    }
    let pid_path = dir.join(".necroproc").join("daemon.pid");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut gone = false;
    while Instant::now() < deadline {
        if !socket.exists() && !pid_path.exists() {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        gone,
        "the socket and pid file must not outlive the interrupt"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut exited = false;
    while Instant::now() < deadline {
        if daemon.exited() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(exited, "the daemon process itself must exit");
}

/// The follower-hang regression, end to end: `tail` follows a live
/// stream while the daemon shuts down — the follower must END (the
/// daemon's goodbye ends its SSE bodies, so the graceful shutdown
/// completes and the client sees EOF), never hang for a manual kill.
#[test]
fn a_follower_ends_when_the_daemon_shuts_down() {
    let dir = std::env::temp_dir().join(format!("necroproc-cli-follow-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_monk_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Herald chants forever: a stream that stays genuinely live.
    post_json(&socket, "/pin", r#"{"names":["herald"]}"#);
    wait_for_process(&socket, "herald", |p| p["state"] == "alive");

    let mut follower = spawn_cli(&dir, &["tail", "herald"], &[]);
    let mut child = follower.spawn().expect("spawn the tail follower");
    let pipe = Pipe::take(&mut child);
    wait_pipe(&pipe, "herald-verse", 5);

    // The goodbye, while the follower is attached.
    let output = run_cli(&dir, &["shutdown"]);
    assert!(output.status.success(), "{:?}", output.status);

    // The follower terminates ON ITS OWN — the old behavior hung here
    // until a manual SIGTERM (the daemon's graceful shutdown waited
    // forever on a body that never completed, so the client never saw
    // EOF).
    let status = wait_exit(&mut child, 10);
    assert_eq!(
        status.code(),
        Some(1),
        "the shutdown is reported, not silent"
    );
    let mut stderr = Vec::new();
    child
        .stderr
        .take()
        .expect("piped stderr")
        .read_to_end(&mut stderr)
        .expect("read the follower's stderr");
    let stderr = String::from_utf8_lossy(&stderr).into_owned();
    assert!(stderr.contains("shut down"), "{stderr}");

    // The daemon-side half: the graceful exit COMPLETED despite the
    // attached stream — socket unlinked, process reaped.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut gone = false;
    while Instant::now() < deadline {
        if !socket.exists() && daemon.exited() {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        gone,
        "the daemon must complete its exit with a follower attached"
    );
}
