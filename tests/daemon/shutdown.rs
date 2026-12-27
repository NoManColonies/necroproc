//! The shutdown paths: the whole crypt laid to rest, the ctrl-c
//! verbs path, the follower's end.

use std::io::Read;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

fn assert_shutdown_tape(mut events: UnixStream) {
    let first = read_one_sse_frame(&mut events);
    let event: serde_json::Value = serde_json::from_str(sse_data(&first)).unwrap();
    assert_eq!(
        event,
        serde_json::json!({"type":"shutting_down","unpinned":1})
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut dying = false;
    loop {
        assert!(
            Instant::now() < deadline,
            "the lifecycle stream stayed open"
        );
        let Some(frame) = read_frame_tolerant(&mut events) else {
            continue;
        };
        if frame.is_empty() {
            break;
        }
        let event: serde_json::Value = serde_json::from_str(sse_data(&frame)).unwrap();
        assert_ne!(event["type"], "shutting_down");
        dying |= event["type"] == "state" && event["state"] == "dying";
    }
    assert!(dying, "the drain follows the announcement");
}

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
    let dir = temp_e2e_dir("necroproc-cli-shutdown-");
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
    let (events, _) = open_sse(&socket, "/sse/events");
    let output = run_cli(&dir, &["shutdown"]);
    assert_shutdown_tape(events);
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
    let dir = temp_e2e_dir("necroproc-cli-sigint-");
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
    let (events, _) = open_sse(&socket, "/sse/events");
    necroproc::util::signal::signal_group(daemon.pid(), libc::SIGINT);
    assert_shutdown_tape(events);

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

/// The rip test's config: postgres ignores SIGINT (`--ignore-int`),
/// so the kill ladder walks its full stop_timeout grace — a seconds-wide
/// settle window the rip lands inside, deterministic without sleeps.
fn write_ignore_term_config(dir: &Path, socket: &Path) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, wal-flush, --stdout-every, 200, --ignore-int]\n    stop_timeout: \"3s\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// A client ripped MID-SHUTDOWN never strands the daemon: the settle
/// runs in a daemon-owned task, so the farewell fires from the settle's
/// own tail and the goodbye completes even though nobody holds the
/// reply pipe. The stranded shape: the endpoint ran the settle inline
/// in the request task, the rip dropped it mid-settle, the farewell
/// never fired, the graceful shutdown never engaged — the daemon kept
/// serving past its own goodbye with its listener still answering.
#[test]
fn a_client_ripped_mid_shutdown_never_strands_the_daemon() {
    let dir = temp_e2e_dir("necroproc-cli-rip-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_ignore_term_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    pin_and_wait(&socket, &["postgres"]);
    let postgres_pid = summary(&processes(&socket), "postgres")["pid"]
        .as_u64()
        .expect("alive pid") as u32;

    // The goodbye over a RAW pipe, held open: the request is out, the
    // reply is never read.
    let mut client = UnixStream::connect(&socket).expect("connect for the shutdown");
    client
        .write_all(
            b"POST /shutdown HTTP/1.1\r\nHost: necroproc\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .expect("write the shutdown request");

    // THE MID-SETTLE GATE, over the wire: the `dying` state means the
    // marks landed and the kill ladder is running — the reply is still
    // unsent, the settle provably mid-flight. The rip lands HERE,
    // inside the settle, not after it. (`--ignore-int` +
    // `stop_timeout` widen the window when the grace holds; whether the
    // fresh child's signal handler beat the SIGINT or not, the dying
    // state is the gate's truth, never a sleep.)
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let state = summary(&processes(&socket), "postgres")["state"]
            .as_str()
            .expect("the state is a string")
            .to_owned();
        if state == "dying" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "postgres never read dying (the rip window is gone); last state: {state}"
        );
        std::thread::sleep(Duration::from_millis(3));
    }

    // THE RIP: drop the client while the settle is waiting the grace
    // out — the reply's pipe is gone from under the goodbye.
    drop(client);

    // The daemon dies ON ITS OWN — no second verb, no INT. The children
    // are reaped first (the cascade walked to its end), then the
    // epilogue unlinks the runtime files, then the process exits.
    wait_pid_gone(postgres_pid);
    let pid_path = dir.join(".necroproc").join("daemon.pid");
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut gone = false;
    while Instant::now() < deadline {
        if !socket.exists() && !pid_path.exists() && daemon.exited() {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        gone,
        "the daemon must complete its own goodbye with the client gone mid-request"
    );
}

/// The follower-hang regression, end to end: `tail` follows a live
/// stream while the daemon shuts down — the follower must END (the
/// daemon's goodbye ends its SSE bodies, so the graceful shutdown
/// completes and the client sees EOF), never hang for a manual kill.
#[test]
fn a_follower_ends_when_the_daemon_shuts_down() {
    let dir = temp_e2e_dir("necroproc-cli-follow-");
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
