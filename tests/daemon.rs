//! Black-box seeds (§14 conventions): the real daemon binary against a
//! scrubbed env (`env_clear` + minimal PATH/HOME/TMPDIR), probed with raw
//! HTTP over its Unix socket. Phase 7 pinned the barebone boot + the
//! `NECROPROC_*` env layering; phase 8 added the read surface; phase 9
//! runs the whole supervisor through the dev-only auto-summon trigger —
//! real PTY child, live wire facts, real pump bytes on the SSE stream,
//! the death watcher's verdict on the wire, and the §1 no-input guarantee
//! (a stdin-reading child blocks — no master writer is ever taken). The
//! full suite (processes + curl) begins at phase 10.

use std::io::Read;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;

/// Spawn `necroproc daemon` with a temp config and a scrubbed env.
fn spawn_daemon(config_path: &Path, env_overrides: &[(&str, &str)]) -> (Command, PathBuf) {
    let dir = config_path
        .parent()
        .expect("config lives in a temp dir")
        .to_path_buf();
    let mut command = Command::new(env!("CARGO_BIN_EXE_necroproc"));
    command
        .args(["daemon", "--config"])
        .arg(config_path)
        .arg("--log-format")
        .arg("compact")
        .env_clear()
        // §14: the scrubbed env keeps a minimal skeleton — HOME for path
        // resolution, PATH/TMPDIR for any child the daemon may ever raise.
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", &dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in env_overrides {
        command.env(key, value);
    }
    (command, dir)
}

/// A running daemon that is laid to rest (SIGKILL + reap) on drop — no
/// zombies or strays when an assertion fires mid-test.
struct Daemon(std::process::Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A config that points the socket at a temp path — nothing else, so boot
/// exercises the defaults + layering without env files or processes.
fn write_config(dir: &Path, socket: &Path) -> PathBuf {
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// Poll for the socket file with a deadline — boot is fast but not instant.
fn wait_for_socket(path: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if path.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Raw `GET /health` over the UDS — no HTTP client crate yet (phase 11
/// brings reqwest). Returns the full response bytes.
fn get_health(socket: &Path) -> Vec<u8> {
    let mut stream = UnixStream::connect(socket).expect("connect to the daemon socket");
    stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n")
        .expect("write the request");
    let mut response = Vec::new();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    stream
        .read_to_end(&mut response)
        .expect("read the response");
    response
}

#[test]
fn the_daemon_serves_health_over_the_configured_socket() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-health-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);

    let (mut command, dir) = spawn_daemon(&config, &[]);
    let mut daemon = Daemon(command.spawn().expect("spawn the daemon"));

    assert!(
        wait_for_socket(&socket),
        "the daemon never bound its socket"
    );
    let response = get_health(&socket);
    let text = String::from_utf8_lossy(&response);
    assert!(
        text.starts_with("HTTP/1.1 200"),
        "expected 200, got: {text}"
    );
    assert!(
        text.contains("\"status\":\"ok\""),
        "expected the health body, got: {text}"
    );

    daemon.0.kill().expect("lay the daemon to rest");
    daemon.0.wait().expect("reap the daemon");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_env_layer_overrides_the_yaml_socket() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-env-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let yaml_socket = dir.join("from-yaml.sock");
    let env_socket = dir.join("from-env.sock");
    let config = write_config(&dir, &yaml_socket);

    let (mut command, dir) = spawn_daemon(
        &config,
        &[(
            "NECROPROC_SOCKET",
            env_socket.to_str().expect("utf8 temp path"),
        )],
    );
    let mut daemon = Daemon(command.spawn().expect("spawn the daemon"));

    assert!(
        wait_for_socket(&env_socket),
        "the env override never took effect"
    );
    assert!(
        !yaml_socket.exists(),
        "the yaml socket must stay unbound when the env layer wins"
    );
    let response = get_health(&env_socket);
    assert!(String::from_utf8_lossy(&response).contains("\"status\":\"ok\""));

    daemon.0.kill().expect("lay the daemon to rest");
    daemon.0.wait().expect("reap the daemon");
    std::fs::remove_dir_all(&dir).ok();
}

/// A config with two processes so `GET /processes` has a horde to report.
fn write_two_process_config(dir: &Path, socket: &Path) -> PathBuf {
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n\nprocesses:\n  - name: postgres\n    cmd: postgres\n  - name: api\n    presets:\n      - name: production\n        cmd: node\n        depends_on: [postgres]\n      - name: debug\n        cmd: node\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// A full GET that closes the connection; returns (status line, body).
fn get(socket: &Path, route: &str) -> (String, String) {
    let mut stream = UnixStream::connect(socket).expect("connect to the daemon socket");
    stream
        .write_all(
            format!("GET {route} HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .expect("write the request");
    let mut raw = Vec::new();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    stream.read_to_end(&mut raw).expect("read the response");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text
        .split_once("\r\n\r\n")
        .expect("HTTP response has a header/body split");
    (head.to_string(), body.to_string())
}

/// Open an SSE route and keep the stream open: consumes the HTTP head
/// (headers are `\r\n`), then reads one bare-`\n` SSE frame. The head must
/// land first — it proves the handler ran, i.e. the broadcast subscriber
/// is registered — before any frame content is judged.
fn open_sse_and_read_frame(socket: &Path, route: &str) -> (UnixStream, String, String) {
    let mut stream = UnixStream::connect(socket).expect("connect for SSE");
    stream
        .write_all(format!("GET {route} HTTP/1.1\r\nHost: necroproc\r\n\r\n").as_bytes())
        .expect("write the request");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte).expect("head byte");
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let mut frame = Vec::new();
    loop {
        stream.read_exact(&mut byte).expect("frame byte");
        frame.push(byte[0]);
        if frame.ends_with(b"\n\n") {
            break;
        }
    }
    (stream, head, String::from_utf8_lossy(&frame).into_owned())
}

/// The `data:` payload of a captured SSE frame (the raw stream may carry
/// HTTP chunk framing around it — search, don't prefix-strip).
fn sse_data(frame: &str) -> &str {
    let start = frame.find("data: ").expect("data line") + "data: ".len();
    let rest = &frame[start..];
    let end = rest.find('\n').expect("data line ends");
    &rest[..end]
}

/// Poll `GET /processes` until the named process's JSON body satisfies
/// `predicate`, or panic. Boot/spawn/death are fast but not instant.
fn wait_for_process(socket: &Path, name: &str, predicate: impl Fn(&str) -> bool) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut body = String::new();
    while Instant::now() < deadline {
        let (_, fresh) = get(socket, "/processes");
        body = fresh;
        if predicate(&body) {
            return body;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{name} never satisfied the predicate; last body: {body}");
}

/// The §15 phase-9 dev trigger, end to end over the real binary:
/// `NECROPROC_DEV_SUMMON` raises a poltergeist through a real PTY, the
/// read surface reports live-attempt facts (pid, uptime, cwd), the SSE
/// output stream carries the pump's REAL bytes (snapshot → live chunks in
/// order — the phase-8 note finally provable), and the death watcher lands
/// the crash on the wire.
#[test]
fn the_dev_summon_raises_and_buries_a_process_end_to_end() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-summon-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config_path = dir.join("necroproc.yaml");
    std::fs::write(
        &config_path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: haunt\n    cmd: {}\n    args: [--stdout-text, boo, --stdout-every, 100, --stdout-count, 60, --exit-after, 3]\n    cwd: {}\n",
            socket.display(),
            poltergeist,
            dir.display()
        ),
    )
    .expect("write the temp config");

    let (mut command, dir) = spawn_daemon(&config_path, &[("NECROPROC_DEV_SUMMON", "haunt")]);
    let mut daemon = Daemon(command.spawn().expect("spawn the daemon"));

    assert!(
        wait_for_socket(&socket),
        "the daemon never bound its socket"
    );

    // The summon lands Alive with live-attempt facts on the wire.
    let body = wait_for_process(&socket, "haunt", |body| {
        body.contains("\"state\":\"alive\"")
    });
    assert!(body.contains("\"name\":\"haunt\""), "{body}");
    assert!(
        !body.contains("\"pid\":null"),
        "a live attempt reports its pid: {body}"
    );
    assert!(
        !body.contains("\"uptime_ms\":null"),
        "a live attempt reports uptime: {body}"
    );
    assert!(
        body.contains(&format!("\"cwd\":\"{}\"", dir.display())),
        "the configured cwd is on the wire: {body}"
    );
    assert!(body.contains("\"restarts\":0"), "first attempt: {body}");
    assert!(body.contains("\"pinned\":false"), "the pin stub: {body}");
    assert!(
        body.contains("\"active_preset\":\"default\""),
        "the dev trigger selects the default-pin preset: {body}"
    );

    // The output dump carries the §4 separator AND the child's stream.
    // The output dump carries the §4 separator AND the child's stream —
    // polled, not assumed: the first boo lands ~100ms after spawn, so a
    // single GET races it (and lost once, under scheduler jitter).
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut dump = String::new();
    while Instant::now() < deadline {
        let (_, fresh) = get(&socket, "/processes/haunt/output");
        dump = fresh;
        if dump.contains("boo") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        dump.contains("spawn #1 (spawn)"),
        "the separator marks the attempt: {dump}"
    );
    assert!(
        dump.contains("boo"),
        "poltergeist's stream reached the screen: {dump}"
    );

    // The SSE output stream: snapshot FIRST (separator included), then a
    // live chunk with REAL pump bytes, in that order — the §4 no-gaps rule
    // with actual data flowing (phase 8 could only fake this).
    let (mut stream, head, snapshot) = open_sse_and_read_frame(&socket, "/sse/output/haunt");
    assert!(head.contains("text/event-stream"), "{head}");
    assert!(snapshot.contains("event: snapshot"), "{snapshot}");
    let snapshot_bytes = crate_decode(sse_data(&snapshot));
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

    // The death watcher, end to end: --exit-after 3 lands
    // Crashed(Exited(0)) on the wire without any action from us.
    let body = wait_for_process(&socket, "haunt", |body| body.contains("\"crashed\""));
    assert!(
        body.contains("\"exited\":0"),
        "a clean exit carries its code: {body}"
    );

    daemon.0.kill().expect("lay the daemon to rest");
    daemon.0.wait().expect("reap the daemon");
    std::fs::remove_dir_all(&dir).ok();
}

/// Base64 decode for SSE payloads — the same standard-alphabet wire
/// encoding the daemon emits (tests decode with their own tiny table so
/// the assertion needs no external crate).
fn crate_decode(encoded: &str) -> Vec<u8> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut bits = 0u32;
    let mut acc = 0u32;
    for ch in encoded.bytes() {
        if ch == b'=' {
            break;
        }
        let value = TABLE.iter().position(|t| *t == ch).expect("base64 char") as u32;
        acc = (acc << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

/// Read one more SSE frame from an open stream (bare-`\n` framing).
fn read_one_sse_frame(stream: &mut UnixStream) -> String {
    let mut frame = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte).expect("frame byte");
        frame.push(byte[0]);
        if frame.ends_with(b"\n\n") {
            return String::from_utf8_lossy(&frame).into_owned();
        }
    }
}

/// §1, end to end: the child's stdin is the pty slave and the daemon
/// never takes the master writer (taking-and-dropping one would inject
/// `\n` + EOT — portable-pty's `UnixMasterWriter::drop`). A
/// `--read-stdin` child must BLOCK, never EOF: instant EOF would mean a
/// wiring regression (a null stdin) or a stray writer drop (a synthetic
/// EOT).
#[test]
fn a_child_reading_stdin_blocks_with_no_writer_ever_taken() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-stdin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config_path = dir.join("necroproc.yaml");
    std::fs::write(
        &config_path,
        format!(
            "server:\n  socket: {}\n\nprocesses:\n  - name: haunt\n    cmd: {}\n    args: [--read-stdin]\n    cwd: {}\n",
            socket.display(),
            poltergeist,
            dir.display()
        ),
    )
    .expect("write the temp config");

    let (mut command, dir) = spawn_daemon(&config_path, &[("NECROPROC_DEV_SUMMON", "haunt")]);
    let mut daemon = Daemon(command.spawn().expect("spawn the daemon"));

    assert!(
        wait_for_socket(&socket),
        "the daemon never bound its socket"
    );
    wait_for_process(&socket, "haunt", |body| {
        body.contains("\"state\":\"alive\"")
    });

    // A completed stdin read prints `stdin: …` and exits — the process
    // must show neither: no completion marker, still alive.
    std::thread::sleep(Duration::from_millis(1500));
    let (_, body) = get(&socket, "/processes");
    assert!(
        body.contains("\"state\":\"alive\""),
        "the stdin reader finished early: {body}"
    );
    let (_, dump) = get(&socket, "/processes/haunt/output");
    assert!(
        !dump.contains("stdin:"),
        "poltergeist completed its stdin read: {dump}"
    );

    daemon.0.kill().expect("lay the daemon to rest");
    daemon.0.wait().expect("reap the daemon");
    std::fs::remove_dir_all(&dir).ok();
}

/// A name that is not in the grimoire must not take the daemon down — the
/// dev trigger logs the refusal and keeps serving (phase 10's pin will
/// validate names up front instead).
#[test]
fn a_bogus_dev_summon_is_logged_and_the_daemon_still_serves() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-dev-bogus-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);

    let (mut command, dir) = spawn_daemon(&config, &[("NECROPROC_DEV_SUMMON", "ghost")]);
    let mut daemon = Daemon(command.spawn().expect("spawn the daemon"));

    assert!(
        wait_for_socket(&socket),
        "the daemon never bound its socket"
    );
    let (head, _) = get(&socket, "/health");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let (_, body) = get(&socket, "/processes");
    assert!(
        body.contains("\"processes\":[]"),
        "no process was raised: {body}"
    );

    daemon.0.kill().expect("lay the daemon to rest");
    daemon.0.wait().expect("reap the daemon");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_read_surface_reports_the_grimoire_over_the_socket() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-read-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_two_process_config(&dir, &socket);

    let (mut command, dir) = spawn_daemon(&config, &[]);
    let mut daemon = Daemon(command.spawn().expect("spawn the daemon"));

    assert!(
        wait_for_socket(&socket),
        "the daemon never bound its socket"
    );

    // The list: every configured process, born Idle, with its preset catalog.
    let (head, body) = get(&socket, "/processes");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.contains("\"name\":\"api\""), "{body}");
    assert!(body.contains("\"name\":\"postgres\""), "{body}");
    assert!(body.contains("\"state\":\"idle\""), "born idle: {body}");
    assert!(
        body.contains("\"presets\":[\"debug\",\"production\"]"),
        "{body}"
    );

    // The dump of a never-spawned process: 200, plain text.
    let (head, _) = get(&socket, "/processes/api/output");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("text/plain"), "{head}");

    // Unknown process: the ApiError shape.
    let (head, body) = get(&socket, "/processes/ghost/output");
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    assert!(body.contains("no such process: ghost"), "{body}");

    // The output SSE stream opens and delivers its snapshot immediately —
    // first the HTTP head (headers are \r\n), then one bare-\n SSE frame.
    let mut stream = UnixStream::connect(&socket).expect("connect for SSE");
    stream
        .write_all(b"GET /sse/output/api HTTP/1.1\r\nHost: necroproc\r\n\r\n")
        .expect("write the request");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte).expect("head byte");
        buf.push(byte[0]);
        if buf.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    assert!(
        String::from_utf8_lossy(&buf).contains("text/event-stream"),
        "the SSE route answers as an event stream"
    );
    buf.clear();
    loop {
        stream.read_exact(&mut byte).expect("frame byte");
        buf.push(byte[0]);
        if buf.ends_with(b"\n\n") {
            break;
        }
    }
    let frame = String::from_utf8_lossy(&buf);
    assert!(frame.contains("event: snapshot"), "{frame}");
    assert!(frame.contains("data: "), "{frame}");

    daemon.0.kill().expect("lay the daemon to rest");
    daemon.0.wait().expect("reap the daemon");
    std::fs::remove_dir_all(&dir).ok();
}
