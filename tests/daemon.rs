//! Black-box suite (docs/development.md's conventions): the real daemon
//! binary against a
//! scrubbed env (`env_clear` + minimal PATH/HOME/TMPDIR), probed with raw
//! HTTP over its Unix socket. The suites walk up the whole surface: the
//! barebone boot + the
//! `NECROPROC_*` env layering; the read surface; the
//! supervisor under the temporary dev trigger; the REAL
//! verb surface: `POST /pin` walks the dependency closure (gated topo
//! spawn), unpin latches and cascades, preset swaps respawn the root and
//! prune abandoned deps, restart revives, a killed dep heralds
//! `LostDependency` — all through the wire, with poltergeist children on
//! real PTYs and the no-input guarantee re-proved. Then the
//! REAL client (`rpc::Client`): JSON round-trips + `ApiError` mapping,
//! the lifecycle SSE stream parsed into wire events, the connect
//! ritual's retry window, and auto-summon raising a daemon from nothing
//! (cleaned up via the pid file it publishes). The CLI suite drives the
//! REAL CLI verbs (`status`/`tail`/`dump`/`attach`) as child processes
//! with scrubbed HOME — the same path resolution a user hits — asserting
//! rendered trees, streamed bytes, alt-screen discipline, and the
//! summon-from-nothing chain through the XDG fallback config. The daemon
//! under test gets its own process group, so the harness can lay it to
//! rest gracefully (SIGINT — children pruned) with a SIGKILL fallback.

use std::io::Read;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use necroproc::entity::PresetName;
use necroproc::entity::ProcessName;
use necroproc::entity::State;
use necroproc::error::client::ClientError;
use necroproc::rpc::Client;
use necroproc::rpc::ConnectOptions;
use necroproc::rpc::SummonSpec;
use necroproc::rpc::connect;
use necroproc::wire::LifecycleEvent;
use necroproc::wire::ScreenGeometry;
use portable_pty::Child;
use portable_pty::CommandBuilder;
use portable_pty::MasterPty;
use portable_pty::PtySize;
use portable_pty::native_pty_system;
use serde_json::Value;
use tokio_stream::StreamExt;

mod common;
use common::Daemon;
use common::spawn_daemon;
use common::wait_for_socket;
use common::write_config;

/// Raw `GET /health` over the UDS — no HTTP client crate (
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

/// A full POST with a JSON body; returns (status line, body).
fn post_json(socket: &Path, route: &str, body: &str) -> (String, String) {
    post_json_with_timeout(socket, route, body, Duration::from_secs(15))
}

/// The same call with a longer read window — the pin against a gate
/// whose own timeout (30s) bounds the wait; the read must outlast it.
fn post_json_with_timeout(
    socket: &Path,
    route: &str,
    body: &str,
    read_timeout: Duration,
) -> (String, String) {
    let mut stream = UnixStream::connect(socket).expect("connect to the daemon socket");
    let request = format!(
        "POST {route} HTTP/1.1\r\nHost: necroproc\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .expect("write the request");
    let mut raw = Vec::new();
    stream
        .set_read_timeout(Some(read_timeout))
        .expect("set a read timeout");
    stream.read_to_end(&mut raw).expect("read the response");
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text
        .split_once("\r\n\r\n")
        .expect("HTTP response has a header/body split");
    (head.to_string(), body.to_string())
}

/// `GET /processes`, parsed — the assertions work on the real shapes.
/// THE LAZY WORLD's verb: pin the named roots and wait for every one
/// to land `alive` (the walk raises the closure). The batch reply is
/// asserted 200 — a refusal here is the test's bug, not the subject.
fn pin_and_wait(socket: &Path, names: &[&str]) {
    let list = serde_json::json!({ "names": names }).to_string();
    let (head, body) = post_json(socket, "/pin", &list);
    assert!(
        head.starts_with("HTTP/1.1 2"),
        "the pin verb lands: {head} {body}"
    );
    for name in names {
        wait_for_process(socket, name, |p| p["state"] == "alive");
    }
}

fn processes(socket: &Path) -> Value {
    let (_, body) = get(socket, "/processes");
    serde_json::from_str(&body).expect("the snapshot parses")
}

/// One process's summary object out of the snapshot.
fn summary<'a>(snapshot: &'a Value, name: &str) -> &'a Value {
    summary_opt(snapshot, name).unwrap_or_else(|| panic!("{name} is in the snapshot"))
}

/// The fallible variant — a process may legitimately be missing while the
/// harness is still waiting for it.
fn summary_opt<'a>(snapshot: &'a Value, name: &str) -> Option<&'a Value> {
    snapshot["processes"]
        .as_array()
        .expect("processes array")
        .iter()
        .find(|process| process["name"] == name)
}

/// Poll until `predicate` holds for the named process's summary, or
/// panic. Boot/spawn/death are fast but not instant. Returns the last
/// body text (for raw-string assertions).
fn wait_for_process(socket: &Path, name: &str, predicate: impl Fn(&Value) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut last = Value::Null;
    while Instant::now() < deadline {
        let snapshot = processes(socket);
        last = snapshot.clone();
        if summary_opt(&snapshot, name).is_some_and(&predicate) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{name} never satisfied the predicate; last snapshot: {last}");
}

/// Poll `GET /screen?process={name}` until the process's OWN stored
/// geometry holds (rows, cols) — the resize seat's posts take a few
/// round trips (claim → grant → verb write → the apply task's landing),
/// and a single GET races them.
fn wait_for_screen(socket: &Path, name: &str, rows: u16, cols: u16) -> ScreenGeometry {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut last = String::new();
    while Instant::now() < deadline {
        let (_, body) = get(socket, &format!("/screen?process={name}"));
        last = body;
        let geometry: ScreenGeometry = serde_json::from_str(&last).expect("parse the geometry");
        if geometry.rows == rows && geometry.cols == cols {
            return geometry;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the geometry never reached {rows}×{cols}; last: {last}");
}

/// The visible text of one dump line: the escape sequences (SGR runs,
/// cursor restores) stripped — what a human reads on that line.
/// The row's text with any leading ANSI escape sequences stripped —
/// the vt100 render carries SGR state (the previous row's dim reset)
/// at row starts, and the column-0 assertions below care only about
/// where the TEXT begins.
fn flush_left(row: &str) -> &str {
    let mut text = row;
    while text.starts_with('\u{1b}') {
        let Some(end) = text.find('m') else { break };
        text = &text[end + 1..];
    }
    text.trim_start_matches(' ')
}

fn visible_text(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // CSI form: ESC + `[` intro, parameter bytes (0x20..=0x3F),
            // then a final byte (0x40..=0x7E) closes the sequence.
            if chars.peek() == Some(&'[') {
                chars.next();
            }
            for next in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&next) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Poll the output dump until it contains the marker (the first bytes
/// land ~100ms after spawn — a single GET races them).
fn wait_for_dump(socket: &Path, name: &str, marker: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut dump = String::new();
    while Instant::now() < deadline {
        let (_, fresh) = get(socket, &format!("/processes/{name}/output"));
        dump = fresh;
        if dump.contains(marker) {
            return dump;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{name}'s dump never contained {marker:?}; last: {dump}");
}

/// Open an SSE route and keep the stream open: consumes the HTTP head
/// (headers are `\r\n`), then reads one bare-`\n` SSE frame.
fn open_sse_and_read_frame(socket: &Path, route: &str) -> (UnixStream, String, String) {
    let (mut stream, head) = open_sse(socket, route);
    let frame = read_one_sse_frame(&mut stream);
    (stream, head, frame)
}

/// Open an SSE route and keep the stream open, consuming ONLY the
/// HTTP head — for routes with no opening frame (`/sse/events` is
/// pure broadcast; `/sse/output` speaks an opening snapshot).
fn open_sse(socket: &Path, route: &str) -> (UnixStream, String) {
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
    (stream, head)
}

/// The `data:` payload of a captured SSE frame (the raw stream may carry
/// HTTP chunk framing around it — search, don't prefix-strip).
fn sse_data(frame: &str) -> &str {
    let start = frame.find("data: ").expect("data line") + "data: ".len();
    let rest = &frame[start..];
    let end = rest.find('\n').expect("data line ends");
    &rest[..end]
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

/// Read one SSE frame, TOLERATING SILENCE: `None` — nothing arrived
/// within the timeout (the stream idles; keep waiting); `Some("")` —
/// the body ENDED (the chunked terminator — or a raw EOF; a released
/// process's source is gone); `Some(frame)` — a frame. The release
/// proof's reader.
fn read_frame_tolerant(stream: &mut UnixStream) -> Option<String> {
    stream
        .set_read_timeout(Some(Duration::from_millis(400)))
        .expect("set the read timeout");
    let mut frame = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => return Some(String::new()),
            Ok(_) => {
                frame.push(byte[0]);
                if frame.ends_with(b"\n\n") {
                    return Some(String::from_utf8_lossy(&frame).into_owned());
                }
                // The body's END: HTTP/1.1 keep-alive holds the socket
                // open past a finished response, so the terminating
                // chunk IS the EOF.
                if frame.ends_with(b"0\r\n\r\n") {
                    return Some(String::new());
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => return None,
            Err(err) => panic!("frame byte: {err}"),
        }
    }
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

#[test]
fn the_daemon_serves_health_over_the_configured_socket() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-health-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);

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

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_env_layer_overrides_the_yaml_socket() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-env-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let yaml_socket = dir.join("from-yaml.sock");
    let env_socket = dir.join("from-env.sock");
    let config = write_config(&dir, &yaml_socket);

    let mut command = spawn_daemon(
        &config,
        &[(
            "NECROPROC_SOCKET",
            env_socket.to_str().expect("utf8 temp path"),
        )],
    );
    let _daemon = Daemon::spawn(&mut command);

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

    std::fs::remove_dir_all(&dir).ok();
}

/// The pin verb, end to end over the real binary: `POST /pin` raises a
/// poltergeist through a real PTY, the read surface reports live-attempt
/// facts (pid, uptime, cwd) and the pin itself, the SSE output stream
/// carries the pump's REAL bytes (snapshot → live chunks in order), the
/// death watcher lands the crash on the wire, and unpin lays the corpse
/// to rest through the cascade.
#[test]
fn pin_raises_a_process_and_the_lifecycle_runs_end_to_end() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config_path = dir.join("necroproc.yaml");
    std::fs::write(
        &config_path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: haunt\n    cmd: {}\n    args: [--stdout-text, boo, --stdout-every, 100, --exit-after, 3]\n    cwd: {}\n",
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

/// The no-input guarantee, end to end: the child's stdin is the pty slave and the daemon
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
    let config_path = dir.join("necroproc.yaml");
    std::fs::write(
        &config_path,
        format!(
            "server:\n  socket: {}\n\nprocesses:\n  - name: haunt\n    cmd: {}\n    args: [--read-stdin]\n    cwd: {}\n",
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
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["haunt"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "haunt", |haunt| haunt["state"] == "alive");

    // A completed stdin read prints `stdin: …` and exits — the process
    // must show neither: no completion marker, still alive.
    std::thread::sleep(Duration::from_millis(1500));
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "haunt")["state"],
        "alive",
        "the stdin reader finished early: {snapshot}"
    );
    let (_, dump) = get(&socket, "/processes/haunt/output");
    assert!(
        !dump.contains("stdin:"),
        "poltergeist completed its stdin read: {dump}"
    );
}

/// A name that is not in the grimoire is a 404 — the daemon keeps
/// serving, nothing was raised (the dev trigger's logged-refusal
/// behavior, now a proper status code).
#[test]
fn the_pin_refuses_an_unknown_process_and_the_daemon_still_serves() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-bogus-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);

    assert!(
        wait_for_socket(&socket),
        "the daemon never bound its socket"
    );
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["ghost"]}"#);
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    assert!(body.contains("no such process: ghost"), "{body}");
    let (head, _) = get(&socket, "/health");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let snapshot = processes(&socket);
    assert!(
        snapshot["processes"].as_array().expect("array").is_empty(),
        "no process was raised: {snapshot}"
    );
}

#[test]
fn the_read_surface_reports_the_grimoire_over_the_socket() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-read-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config_path = dir.join("necroproc.yaml");
    std::fs::write(
        &config_path,
        format!(
            "server:\n  socket: {}\n\nprocesses:\n  - name: postgres\n    cmd: postgres\n  - name: api\n    presets:\n      - name: production\n        cmd: node\n        depends_on: [postgres]\n      - name: debug\n        cmd: node\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config_path, &[]);
    let _daemon = Daemon::spawn(&mut command);

    assert!(
        wait_for_socket(&socket),
        "the daemon never bound its socket"
    );

    // The list: every configured process, with its preset catalog. THE
    // PINS build the broken world: postgres's cmd does not exec — its
    // own pin lands the corpse — and THEN api's pin walks: the gate
    // refuses on the corpse and api holds.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| {
        p["state"].get("crashed") == Some(&serde_json::json!("spawn_failed"))
    });
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");
    let (head, body) = get(&socket, "/processes");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.contains("\"name\":\"api\""), "{body}");
    assert!(body.contains("\"name\":\"postgres\""), "{body}");
    assert!(
        body.contains("deps-failed"),
        "the birth hold is on the wire: {body}"
    );
    assert!(
        body.contains("\"presets\":[\"debug\",\"production\"]"),
        "{body}"
    );

    // The output dump of a HELD process: 200, plain text (the screen
    // exists from birth, the hold's gate-refusal history in it).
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
}

/// A config where api's production preset depends on postgres (both
/// poltergeist streamers — real PTY children with identifiable output).
fn write_forest_config(dir: &Path, socket: &Path) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, wal-flush, --stdout-every, 200]\n  - name: redis\n    cmd: {poltergeist}\n    args: [--stdout-text, cache-warm, --stdout-every, 200]\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n      - name: debug\n        cmd: {poltergeist}\n        args: [--stdout-text, debug-verse, --stdout-every, 200]\n        depends_on: [redis]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// The gated topological spawn, black-box: ONE pin of the root raises the
/// whole closure — postgres first (the gate), api after — with only the
/// root pinned.
#[test]
fn pin_walks_the_dependency_closure_gated() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-forest-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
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

// === The verb progress streams: the control verbs' streamed face. ===
// The same POST with `Accept: text/event-stream` follows the walk —
// `validated` names the targets, the stages land as the walk passes
// them, and the terminal carries the verb's own reply (or the failure's
// verdict). The plain JSON faces above are untouched.

/// Open a control verb's streamed face: `POST` + the stream Accept, the
/// head consumed, the body left open for frames.
fn open_progress(socket: &Path, route: &str, body: &str) -> (UnixStream, String) {
    let mut stream = UnixStream::connect(socket).expect("connect for the progress stream");
    let request = format!(
        "POST {route} HTTP/1.1\r\nHost: necroproc\r\nContent-Type: application/json\r\nAccept: text/event-stream\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .expect("write the request");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set the read timeout");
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
    (stream, head)
}

/// One progress frame decoded to its wire WORD: the stage frames are
/// bare hyphenated strings (`"waiting-kill"`), the payload frames are
/// objects keyed by their variant (`{"validated": …}` / `{"success": …}`
/// / `{"failure": …}`) — the house dialect.
fn progress_word(frame: &str) -> String {
    let data = sse_data(frame);
    let value: Value = serde_json::from_str(data).expect("the frame's payload parses as JSON");
    if let Some(word) = value.as_str() {
        return word.to_owned();
    }
    if let Some(object) = value.as_object() {
        for key in ["validated", "success", "failure"] {
            if object.contains_key(key) {
                return key.to_owned();
            }
        }
    }
    panic!("unrecognizable progress frame: {data}");
}

/// The `validated` frame's directly-affected set, in request order.
fn progress_targets(frame: &str) -> Vec<String> {
    let data = sse_data(frame);
    let value: Value = serde_json::from_str(data).expect("the frame's payload parses as JSON");
    value["validated"]
        .as_array()
        .expect("validated carries the target list")
        .iter()
        .map(|name| name.as_str().expect("a target name").to_owned())
        .collect()
}

/// The terminal frame's payload object (`{"success": …}` /
/// `{"failure": {node, reason}}`), parsed.
fn progress_terminal(frame: &str) -> Value {
    let data = sse_data(frame);
    let value: Value = serde_json::from_str(data).expect("the frame's payload parses as JSON");
    value
        .as_object()
        .filter(|object| object.contains_key("success") || object.contains_key("failure"))
        .map(|object| Value::Object(object.clone()))
        .expect("the terminal frame carries its payload object")
}

/// Read progress frames until the terminal, returning the wire words in
/// order (the terminal included) and the terminal frame itself (its
/// payload decodes to the verb's receipt).
fn read_to_terminal(stream: &mut UnixStream) -> (Vec<String>, String) {
    let mut words = Vec::new();
    loop {
        let frame = read_one_sse_frame(stream);
        let word = progress_word(&frame);
        let terminal = word == "success" || word == "failure";
        words.push(word);
        if terminal {
            return (words, frame);
        }
    }
}

/// The pin walk, streamed: the golden transition sequence — validated
/// (the target named), the walk's stages (the dep gate, the pre-spawn
/// liturgy, the spawn), then the terminal whose payload IS the pin
/// reply. Under the lazy law the pin IS the raise, so the full golden
/// dialog rides one stream.
#[test]
fn pin_streams_the_golden_from_validated_to_the_receipt() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-stream-pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (mut stream, head) = open_progress(&socket, "/pin", r#"{"names":["api"]}"#);
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "the streamed face answers with the stream content type: {head}"
    );

    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");
    assert_eq!(progress_targets(&first), vec!["api".to_owned()]);

    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-healthy-deps".to_owned(),
            "waiting-pre-spawn".to_owned(),
            "waiting-spawn".to_owned(),
            "success".to_owned(),
        ],
        "the walk's golden dialog: the cast, the stages, the receipt: {words:?}"
    );
    // The terminal carries the verb's own reply — one definition, two
    // faces: the success payload is the pin response, receipt-shaped.
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({
            "success": { "pin": { "pinned": [
                { "name": "api", "preset": "production" }
            ]}}
        }),
        "the receipt IS the reply DTO: {terminal}"
    );
    std::mem::drop(stream);

    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "api")["pinned"], true);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The restart rite, streamed: kill, postmortem, pre-spawn, spawn,
/// receipt — the walk's whole tempo, the attempt number arriving as the
/// terminal's payload.
#[test]
fn restart_streams_the_rite_from_the_kill_to_the_receipt() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-stream-restart-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The plain face stands the world up; the stream face walks the rite.
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");

    let (mut stream, head) = open_progress(&socket, "/processes/api/restart", "{}");
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "{head}"
    );
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");
    assert_eq!(progress_targets(&first), vec!["api".to_owned()]);

    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-kill".to_owned(),
            "waiting-postmortem".to_owned(),
            "waiting-pre-spawn".to_owned(),
            "waiting-spawn".to_owned(),
            "success".to_owned(),
        ],
        "the rite's tempo, frame by frame: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({ "success": { "restart": { "name": "api", "attempt": 2 } } }),
        "the receipt IS the reply DTO: {terminal}"
    );
    drop(stream);

    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The hold's restart, streamed: the flip is the verb, but the stream
/// follows the cascade — `validated` names the affected cast (the
/// target AND the dep its cascade will flip), the merged dep stage
/// speaks, the target's own raise speaks its stages, and the receipt
/// lands only once both legs settle. A flip-only receipt (today's
/// shape) would still the dialog before a single cascade frame.
#[test]
fn restart_streams_the_holds_cascade_from_validated_to_the_verdict() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-stream-hold-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    // The crash-once wrapper (the batch rite's own fixture): the first
    // attempt dies instantly, the revive runs the real service.
    let marker = dir.join("postgres-lived");
    let marker_display = marker.display();
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: /bin/sh\n    args: [-c, \"if [ -e {marker_display} ]; then exec {poltergeist} --stdout-text wal-now --stdout-every 200; else touch {marker_display}; sleep 0.5; exit 1; fi\"]\n    check:\n      log:\n        pattern: wal-now\n        timeout: \"5s\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE ARC, by verb: postgres's first attempt dies instantly (the
    // crash-once wrapper), and THEN api's pin walks — the gate refuses
    // on the corpse and the hold lands. Nothing revives on its own.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");

    let (mut stream, head) = open_progress(&socket, "/processes/api/restart", "{}");
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "{head}"
    );
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");
    assert_eq!(
        progress_targets(&first),
        vec!["api".to_owned(), "postgres".to_owned()],
        "the affected cast: the target and the dep its cascade flips"
    );

    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-healthy-deps".to_owned(),
            "waiting-pre-spawn".to_owned(),
            "waiting-spawn".to_owned(),
            "success".to_owned(),
        ],
        "the cascade's tempo, frame by frame: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({ "success": { "restart": { "name": "api", "attempt": 1 } } }),
        "the receipt IS the reply DTO — attempt 1: api had never risen before the flip"
    );
    drop(stream);

    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The hold's restart, streamed, the gate's refusal: the dep's check
/// never passes — the cascade flips it, its attempt rises and burns
/// the verdict, the gate refuses, the hold stands. The stream speaks
/// the dep stage and then the failure frame naming the TARGET with
/// the settle watch's own verdict words; the world is back where it
/// started (both retryable).
#[test]
fn restart_streams_the_holds_gate_refusal_as_the_failure() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-stream-refusal-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    presets:\n      - name: default\n        cmd: /bin/sh\n        args: [-c, \"sleep 30\"]\n        check:\n          log:\n            pattern: never-appears-anywhere\n            timeout: \"2s\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE ARC, by verb: postgres's check burns its window (the corpse
    // by verdict), and THEN api's pin walks — the gate refuses on the
    // corpse and the hold lands.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");

    let (mut stream, head) = open_progress(&socket, "/processes/api/restart", "{}");
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "{head}"
    );
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");
    assert_eq!(
        progress_targets(&first),
        vec!["api".to_owned(), "postgres".to_owned()],
    );

    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-healthy-deps".to_owned(),
            "failure".to_owned(),
        ],
        "the gate's tempo: the dep stage, then the refusal: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({ "failure": {
            "node": "api",
            "reason": "the walk landed deps-failed — the prior shape stands, still retryable"
        }}),
        "the failure names the target with the settle watch's verdict: {terminal}"
    );
    drop(stream);

    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");
    wait_for_process(&socket, "postgres", |p| p["state"].get("crashed").is_some());
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The preset swap, streamed: the OLD attempt dies first (the kill
/// under the seated birth grace, the postmortem settling it), the NEW
/// preset's closure proves itself (the merged `waiting-new-deps` —
/// redis rises beneath it, silently), and the fresh body raises.
/// THE WALK'S OWN ORDER — the previously-pinned shape, the shared
/// body's stages: kill → gate the new deps → drop the old deps →
/// spawn the new child. The stream reports the walk as it passes each
/// point.
#[test]
fn the_preset_swap_streams_the_new_closure_then_the_kill() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-stream-swap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (head, _) = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");

    let (mut stream, head) =
        open_progress(&socket, "/pin", r#"{"names":["api"],"preset":"debug"}"#);
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "{head}"
    );
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");

    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-kill".to_owned(),
            "waiting-postmortem".to_owned(),
            "waiting-new-deps".to_owned(),
            "waiting-pre-spawn".to_owned(),
            "waiting-spawn".to_owned(),
            "success".to_owned(),
        ],
        "the swap's walk: the kill first, then the new closure's tempo: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({ "success": { "pin": { "pinned": [
            { "name": "api", "preset": "debug" }
        ]}}}),
        "the swap's receipt resolves the NEW preset: {terminal}"
    );
    drop(stream);

    wait_for_process(&socket, "redis", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    assert_eq!(
        summary(&processes(&socket), "api")["active_preset"],
        "debug",
        "the swap took"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The batch rite, streamed: the kicked set named at `validated`, then
/// the walks' stages MERGED — the corpse's rite (pre-spawn, spawn) and
/// the hold's cascade (one `waiting-healthy-deps`, the failed dep's own
/// raise silent beneath it) interleave as independent walks, and the
/// batch's terminal is the receipt once every walk lands. The kill
/// family's stages never appear: a revive takes down nothing, and a
/// hold has no child.
#[test]
fn restart_crashed_streams_the_batch_to_the_receipt() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-stream-batch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    // The crash-once wrapper: postgres's FIRST attempt dies instantly
    // (the corpse the sweep claims); its REVIVE takes the marker branch
    // and runs the real service — the hold's cascade has something to
    // gate on.
    let marker = dir.join("postgres-lived");
    let marker_display = marker.display();
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: /bin/sh\n    args: [-c, \"if [ -e {marker_display} ]; then exec {poltergeist} --stdout-text wal-now --stdout-every 200; else touch {marker_display}; sleep 0.5; exit 1; fi\"]\n    check:\n      log:\n        pattern: wal-now\n        timeout: \"5s\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE ARC, by verb: postgres's first attempt dies instantly (the
    // crash-once wrapper touches its marker and exits 1) — the corpse
    // the sweep claims — and THEN api's pin walks: the gate refuses on
    // the corpse and the deps-failed hold lands. The herald cannot race
    // the hold: it strikes LIVE dependents only, and api was gating.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");

    let (mut stream, head) = open_progress(&socket, "/processes/restart-crashed", "{}");
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "{head}"
    );
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");
    assert_eq!(
        progress_targets(&first),
        vec!["api".to_owned(), "postgres".to_owned()],
        "the kicked set, catalog order"
    );

    let (words, terminal_frame) = read_to_terminal(&mut stream);
    // The anchors are deterministic; the two walks' stages interleave
    // freely between them (independent walks, one merged stream): the
    // corpse's rite runs on its own task while the hold's cascade wakes
    // on the watchdog's poll, so their pre-spawn frames race. What IS
    // pinned: the cascade's stage precedes the HOLD's own raise (its
    // gate cannot open before the corpse's rite lands the dep alive —
    // a wait the stage beats by the watchdog's poll).
    assert_eq!(
        words
            .iter()
            .filter(|word| *word == "waiting-healthy-deps")
            .count(),
        1,
        "the hold's cascade stage, merged once: {words:?}"
    );
    let prespawn_positions: Vec<usize> = words
        .iter()
        .enumerate()
        .filter(|(_, word)| *word == "waiting-pre-spawn")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        prespawn_positions.len(),
        2,
        "the corpse's rite and the hold's raise each speak their liturgy: {words:?}"
    );
    let deps_position = words
        .iter()
        .position(|word| word == "waiting-healthy-deps")
        .expect("the cascade's stage");
    assert!(
        deps_position < prespawn_positions[1],
        "the cascade's stage leads the hold's own raise: {words:?}"
    );
    assert_eq!(
        words.iter().filter(|word| *word == "waiting-spawn").count(),
        2,
        "two attempt windows: {words:?}"
    );
    for absent in ["waiting-kill", "waiting-postmortem", "waiting-new-deps"] {
        assert!(
            !words.contains(&absent.to_owned()),
            "{absent} never appears in a batch of revives and holds: {words:?}"
        );
    }
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({ "success": { "restart-crashed": {
            "kicked": ["api", "postgres"]
        }}}),
        "the receipt IS the reply DTO: {terminal}"
    );
    drop(stream);

    // Every walk landed: the corpse revived, the hold's retry rose.
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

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

/// THE LIVE ROW, END TO END: a live bounce whose dep dies MID-WALK
/// (the kill stage holds the walk while the dep's group is signalled)
/// lands the hold — `deps-failed`, the killed dep's keep-alive intact —
/// and the retry cascade COMPLETES THE ARC: the hold's restart flips
/// the cascade, the dep re-raises, the root lands alive. Nothing ever
/// reverted: the walk killed the old child, kept the fresh closure,
/// and the retry finished what the refusal started.
#[test]
fn a_live_bounce_over_a_killed_dep_lands_the_hold_and_the_retry_completes_it() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-live-hold-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: dep\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-up, --stdout-every, \"200\"]\n  - name: root\n    cmd: {poltergeist}\n    args: [--ignore-term]\n    depends_on: [dep]\n    stop_timeout: 1500ms\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "dep", |p| p["state"] == "alive");
    wait_for_process(&socket, "root", |p| p["state"] == "alive");
    // THE CHILD SETTLES (see the stubborn test — the verb's TERM must
    // hit an installed ignore, never a startup race).
    std::thread::sleep(Duration::from_millis(300));
    let snapshot = processes(&socket);
    let root_pid = summary(&snapshot, "root")["pid"]
        .as_u64()
        .expect("the live child");

    // THE COMMAND, THEN THE MID-WALK KILL: the walk holds `restarting`
    // through its own kill ladder; the dep's group dies inside that
    // window — the gate (stage 4) will see a corpse.
    let (head, _) = post_json(&socket, "/processes/root/restart", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let snapshot = processes(&socket);
    let dep_pid = summary(&snapshot, "dep")["pid"]
        .as_u64()
        .expect("the dep child");
    necroproc::util::signal::signal_group(dep_pid as u32, libc::SIGKILL);

    // THE REFUSAL TABLE'S LIVE ROW: killed (stage 3) → `deps-failed`.
    // The old child is gone (a fresh pid when the retry lands), the
    // fresh closure stays wired.
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");
    wait_for_process(&socket, "dep", |p| {
        p["state"].is_object() && p["state"]["crashed"]["exited"].is_null()
    });
    let snapshot = processes(&socket);
    let held = summary(&snapshot, "root");
    // NO RAISE EVER SPOKE: the walk killed the live attempt (the old
    // child is gone, pid null) and the gate refused before any raise —
    // the counter still says one lived attempt.
    assert_eq!(held["restarts"], 0, "{held}");
    assert_eq!(
        held["pid"].as_u64(),
        None,
        "the walk's kill took the old child; nothing was adopted: {held}"
    );

    // THE RETRY COMPLETES THE ARC: the hold's restart flips the
    // cascade — the dep re-raises, the gate opens, the root lands
    // alive on the same slot (the receipt predicts attempt 2 — the
    // only raise of the whole story beyond the first).
    let (head, body) = post_json(&socket, "/processes/root/restart", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.contains("\"attempt\":2"), "{body}");
    wait_for_process(&socket, "dep", |p| p["state"] == "alive");
    wait_for_process(&socket, "root", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "root");
    assert_eq!(row["restarts"], 1, "{row}");
    assert_ne!(
        row["pid"].as_u64(),
        Some(root_pid),
        "a fresh child on the same slot: {row}"
    );
    wait_for_dump(&socket, "root", "spawn #2 (deps-retry)");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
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
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-parallel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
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
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: root\n    cmd: {poltergeist}\n    args: [--stdout-text, root-up, --stdout-every, 200]\n    depends_on: [dep-a, dep-b, dep-c]\n{}{}{}",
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
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-stream-faildep-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: broken\n    cmd: /nonexistent/definitely-missing\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [broken]\n",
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

/// The other failure transition: a pre-spawn hook that fails crashes
/// the raise, and the stream's failure names the node with the hook's
/// verdict — after the pre-spawn stage it died in.
#[test]
fn the_failing_pre_spawn_hook_fails_the_stream_at_the_liturgy() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-stream-failhook-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, alive-now, --stdout-every, \"200\"]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"exit 7\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PIN dies in the liturgy (off-thread — the reply is the
    // settled arc): the corpse is on record, its hook separators on
    // the screen.
    let mortal_socket = socket.clone();
    let mortal_pin = std::thread::spawn(move || {
        let _ = post_json(&mortal_socket, "/pin", r#"{"names":["mortal"]}"#);
    });
    wait_for_process(&socket, "mortal", |p| {
        p["state"]["crashed"] == "pre_spawn_failed"
    });
    mortal_pin.join().expect("the mortal pin thread");
    wait_for_dump(&socket, "mortal", "pre-spawn #1");

    // THE STREAMED RESTART re-walks the liturgy and dies in it again —
    // the failure frame names the node with the hook's verdict, after
    // the pre-spawn stage it died in.
    let (mut stream, head) = open_progress(&socket, "/processes/mortal/restart", "{}");
    assert!(head.contains("200"), "{head}");
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");

    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-pre-spawn".to_owned(),
            "failure".to_owned()
        ],
        "the walk died in the liturgy: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    let failure = &terminal["failure"];
    assert_eq!(failure["node"], "mortal", "{terminal}");
    let reason = failure["reason"].as_str().expect("the verdict rides");
    assert!(
        reason.contains("pre-spawn"),
        "the verdict names the liturgy: {reason}"
    );
    drop(stream);

    // The corpse stands again — the rite failed in the liturgy once
    // more, and the pin that raised mortal KEEPS it pinned (the state
    // is the outcome; the retry verb owns the arc).
    wait_for_process(&socket, "mortal", |p| {
        p["state"]["crashed"] == "pre_spawn_failed"
    });
    assert_eq!(summary(&processes(&socket), "mortal")["pinned"], true);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A client that disconnects mid-walk changes nothing for the daemon:
/// the walk concludes anyway (the kill ladder finishes, the fresh
/// attempt rises), and the world speaks it through the ordinary
/// surfaces — the snapshot's attempt counter.
#[test]
fn a_client_that_disconnects_mid_walk_leaves_the_walk_concluding() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-stream-disconnect-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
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

/// The checked forest: postgres echoes the magic line one second into
/// its attempt; api depends on it. The gate holds api's pin until the
/// line LANDS — spawned-is-not-ready, the whole point of the check.
fn write_checked_config(
    dir: &Path,
    socket: &Path,
    magic: &str,
    delay: bool,
    timeout: Option<u64>,
) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let postgres_args = if delay {
        format!("-c, \"sleep 1; echo {magic}; exec sleep 60\"")
    } else {
        "-c, \"exec sleep 60\"".to_string()
    };
    let timeout_line = match timeout {
        Some(secs) => format!("\n        timeout: {secs}"),
        None => String::new(),
    };
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: /bin/sh\n    args: [{postgres_args}]\n    check:\n      log:\n        pattern: \"{magic}\"{timeout_line}\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// The log-line watch, black-box: the check gates BOTH the dep's
/// readiness and its dependents' gates. Postgres executes `rising` —
/// not `alive` — until the magic line lands: the check IS the
/// rising → alive transition, and api's birth gate (the birth law —
/// the catalog rises with the daemon) holds through the whole window,
/// walking the moment the latch flips. The implicit default is also on
/// the row: api has no check, so its fact stays `none` — byte-for-byte
/// yesterday's world.
#[test]
fn a_log_check_holds_the_gate_until_the_line_lands() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_checked_config(&dir, &socket, "database system is ready", true, None);

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PINS claim the pair — off-thread (the reply is the settled
    // arc). postgres's pending phase is observable while ITS gate
    // holds; api's walk gates on postgres — the dep gate WAITS through
    // the pending phase and opens at the latch.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });
    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert_eq!(
        api["health"], "none",
        "no check configured: the quiet default"
    );

    // The HOLD: postgres is up, its line is not yet spoken — the gate
    // must keep api out of `Alive` for the whole window (the echo is a
    // full second away; an early spawn is a broken gate).
    let hold = Instant::now();
    while Instant::now().duration_since(hold) < Duration::from_millis(600) {
        let snapshot = processes(&socket);
        let api = summary(&snapshot, "api");
        assert!(
            api["state"] != "alive",
            "the gate held through the pending window: {api}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // The line lands (~1s), the latch flips rising → alive (the
    // check GATES the transition — alive means ready), the gate
    // opens, api walks.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    wait_for_dump(&socket, "api", "server-up");
    pin.join().expect("the pin thread");
    api_pin.join().expect("the api pin thread");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The verdict, black-box: a check that never passes burns ITS OWN
/// verdict window (two seconds, explicit), and the DAEMON declares it —
/// the attempt is killed and lands a corpse speaking
/// `healthcheck-failed`. The birth raises run the whole arc — no pin
/// needed: api's gate aborts on the crash (Never — no 30s burn) and
/// lands the initial-raise hold, the crashed dep HELD beneath it.
#[test]
fn a_check_that_never_passes_kills_the_attempt_as_healthcheck_failed() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-check-refusal-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_checked_config(&dir, &socket, "never spoken", false, Some(2));

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PIN claims postgres — off-thread (the reply is the settled
    // arc); the check arms pending at the raise.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });

    // Mid-window: the gate still holds — api is not alive, the check
    // still pending.
    std::thread::sleep(Duration::from_millis(800));
    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert!(
        api["state"] != "alive",
        "the gate still holds mid-window: {api}"
    );

    // THE VERDICT: the two-second window burns out, the daemon kills
    // the attempt, and the death speaks its own reason — the banner's
    // words land on the screen, the twin record rides the wire, and
    // the fact retires with the attempt.
    wait_for_dump(&socket, "postgres", "crashed #1 (healthcheck-failed)");
    wait_for_process(&socket, "postgres", |p| {
        p["last_death"]["reason"]["crashed"] == "healthcheck_failed"
    });
    pin.join().expect("the pin thread");
    let snapshot = processes(&socket);
    let postgres = summary(&snapshot, "postgres");
    assert_eq!(
        postgres["last_death"]["attempt"], 1,
        "the witnessed ending, in the banner's vocabulary: {postgres}"
    );
    assert_eq!(
        postgres["health"], "none",
        "the fact speaks only for a live attempt: {postgres}"
    );

    // THE RETENTION LAW: api's pin walks against the CORPSE — the
    // gate refuses on sight and the hold lands. api keeps its
    // announced selection and HOLDS the crashed dep; restart is the
    // retry verb that completes the arc.
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");
    api_pin.join().expect("the api pin thread");
    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert_eq!(api["state"], "deps-failed", "the hold, not a revert: {api}");
    assert_eq!(
        api["active_preset"], "production",
        "the raise target is kept: {api}"
    );
    // The corpse is HELD, not released: it stays `crashed` — a released
    // corpse would have banished the moment the walk's refs dropped.
    let snapshot = processes(&socket);
    let postgres = summary(&snapshot, "postgres");
    assert!(
        postgres["state"].get("crashed").is_some(),
        "the held corpse stands: {postgres}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The survival proxy, black-box: a PURE sleeper — silent, nothing to
/// scan — proves itself by still running when its window closes. The
/// check gates BOTH the transition and the dependent's gate: postgres
/// executes `rising` with `health: pending` for the whole window, and
/// healthy lands exactly at the deadline, where api's gate opens.
#[test]
fn a_survival_check_holds_the_gate_until_the_deadline() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-survive-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: /bin/sh\n    args: [-c, \"exec sleep 60\"]\n    check:\n      timeout: \"2s\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PINS claim the pair — off-thread (the reply is the settled
    // arc): the sleeper's pending window and api's gated walk.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });

    // The pending phase: the sleeper executes but is not ready — the
    // clock alone decides, and it is two seconds away.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });

    // The HOLD: through the pending window the gate keeps api out of
    // `Alive` (the deadline is more than a second away; an early
    // spawn is a broken gate).
    let hold = Instant::now();
    while Instant::now().duration_since(hold) < Duration::from_millis(600) {
        let snapshot = processes(&socket);
        let api = summary(&snapshot, "api");
        assert!(
            api["state"] != "alive",
            "the gate held through the pending window: {api}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // The deadline lands, the latch flips rising → alive (survival
    // IS readiness — the cheap proxy), the gate opens, api walks.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    pin.join().expect("the pin thread");
    api_pin.join().expect("the api pin thread");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The survival proxy's other half, black-box: a script that exits at
/// the two-second mark never meets its ten-second deadline, and the
/// crash path's ending aborts the gate — no verdict is named (the
/// `healthcheck-failed` ending draws nothing for a survival check),
/// and the gate never opens on a corpse.
#[test]
fn a_death_before_the_survival_deadline_never_opens_the_gate() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-survive-refusal-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: /bin/sh\n    args: [-c, \"sleep 2\"]\n    check:\n      timeout: 10\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PIN claims postgres — off-thread, because the pin's reply is
    // the SETTLED arc: the pending phase is observable only while the
    // walk runs. The check arms pending at the raise — the clock
    // starts, and the script's own two-second life ends first.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });

    // THE DEATH: a clean exit is still an ending — the attempt never
    // met its deadline, the death speaks the crash path's reason (no
    // healthcheck-failed verdict: a survival check names nothing),
    // and the fact retires with the attempt.
    wait_for_dump(&socket, "postgres", "crashed #1 (exited (code 0))");
    wait_for_process(&socket, "postgres", |p| {
        p["last_death"]["reason"]["crashed"]["exited"] == 0
    });
    pin.join().expect("the pin thread");
    let snapshot = processes(&socket);
    let postgres = summary(&snapshot, "postgres");
    assert_eq!(
        postgres["last_death"]["attempt"], 1,
        "the witnessed ending: {postgres}"
    );
    assert_eq!(
        postgres["health"], "none",
        "the fact speaks only for a live attempt: {postgres}"
    );

    // THE RETENTION LAW: api's pin walks against the CORPSE — the gate
    // refuses on sight and the hold lands. api keeps its announced
    // selection and HOLDS the crashed dep; restart is the retry verb
    // that completes the arc.
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");
    api_pin.join().expect("the api pin thread");
    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert_eq!(api["state"], "deps-failed", "the hold, not a revert: {api}");
    assert_eq!(
        api["active_preset"], "production",
        "the raise target is kept: {api}"
    );
    // The corpse is HELD, not released: it stays `crashed` — a released
    // corpse would have banished the moment the walk's refs dropped.
    let snapshot = processes(&socket);
    let postgres = summary(&snapshot, "postgres");
    assert!(
        postgres["state"].get("crashed").is_some(),
        "the held corpse stands: {postgres}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The unpin latch, black-box: unpinning a depended-on process keeps
/// it Alive (the dependent's deps vec holds it); unpinning the dependent
/// cascades both.
#[test]
fn the_unpin_latch_and_cascade_over_the_wire() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-latch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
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
    // is gone) — both die, and the SIGTERM trail lands in the dumps.
    let (head, _) = post_json(&socket, "/unpin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "api", |p| p["state"] == "banished");
    wait_for_process(&socket, "postgres", |p| p["state"] == "banished");

    // The forensic trail: poltergeist reported SIGTERM before dying.
    let dump = wait_for_dump(&socket, "postgres", "received SIGTERM (15)");
    assert!(dump.contains("wal-flush"), "its own stream: {dump}");
    let dump = wait_for_dump(&socket, "api", "received SIGTERM (15)");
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
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-swap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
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
        dump.contains("· debug · spawn #2 (preset-swap)"),
        "the fresh separator speaks the NEW preset: {dump:?}"
    );
    match (
        dump.find("server-up"),
        dump.find("· debug · spawn #2 (preset-swap)"),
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
    let dump = wait_for_dump(&socket, "postgres", "· default · stopped #1 (unpin)");
    match (
        dump.find("wal-flush"),
        dump.find("· default · stopped #1 (unpin)"),
    ) {
        (Some(out), Some(banner)) => assert!(
            out < banner,
            "postgres's death banner lands below its stream: {dump:?}"
        ),
        _ => panic!("postgres's dump lost its story: {dump:?}"),
    }
}

/// THE BANISHED-DEP LAW, raced — the swap-back shape: A depends on B &
/// C; swapping A to a DEP-LESS preset prunes both (B's kill ladder
/// hangs on the ignored TERM — the `dying` window is real), and
/// swapping A BACK lands while that ladder is still in flight. The
/// parent's initialization WAITS THE LADDER OUT and RE-RAISES the deps
/// fresh: the swap-back completes, all alive, no `deps-failed`
/// anywhere, no hold to retry out of. The dep-LESS intermediate is the
/// sharp edge: the swap-away must swap the keep-alive vec to EMPTY (a
/// stale Arc would husk past its own banish and poison every later
/// acquisition).
#[test]
fn a_swap_back_over_dying_deps_awaits_the_ladder_and_reraises_them() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-swapback-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: dep-b\n    cmd: /bin/sh\n    args: [-c, \"trap '' TERM; echo b-verse; sleep 60\"]\n    stop_timeout: \"1s\"\n  - name: dep-c\n    cmd: {poltergeist}\n    args: [--stdout-text, c-verse, --stdout-every, 200]\n  - name: svc\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [dep-b, dep-c]\n      - name: bare\n        cmd: {poltergeist}\n        args: [--stdout-text, bare-verse, --stdout-every, 200]\n",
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
    // ladder hangs on the ignored TERM for its full 1s grace). The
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
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-restart-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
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

/// `POST /processes/restart-crashed`: ONE sweep claims every
/// crashed corpse and kicks each rite as its own walk. The receipt
/// names the corpses ALONE — the alive child keeps its pid, the idle
/// process is never claimed — the walks land (fresh pids, restarts
/// bumped), and a settled world refuses 409. The CLI verb rides the
/// same wire: the receipt line, then the refusal.
#[test]
fn restart_crashed_walks_every_corpse_and_refuses_a_settled_world() {
    let dir = std::env::temp_dir().join(format!(
        // The tag stays short: the socket gains `.necroproc/daemon.sock`
        // (23 cells) under it, and macOS's sockaddr_un caps a path at
        // SUN_LEN (~104) — the long e2e tags do not fit.
        "necroproc-e2e-batch-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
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
    let (head, body) = post_json(&socket, "/processes/restart-crashed", "");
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
    let refused = run_cli(&dir, &["restart-crashed"]);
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

    let walked = run_cli(&dir, &["restart-crashed"]);
    assert!(
        walked.status.success(),
        "the batch walks: {}",
        String::from_utf8_lossy(&walked.stderr)
    );
    let stdout = String::from_utf8_lossy(&walked.stdout);
    assert!(
        stdout.contains("^ monk kicked (reviving)") && stdout.contains("1 walk kicked"),
        "the receipt rides the styled stream: {stdout:?}"
    );
    wait_for_process(&socket, "monk", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });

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
/// direct dependent `Crashed(LostDependency)` — and restarting the
/// dependent over a still-dead dep refuses and stays
/// `Crashed(RestartFailed)`.
#[test]
fn a_killed_dependency_heralds_lost_dependency_and_gates_the_restart() {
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
    // pgid == pid): the watcher reaps, the herald fires.
    necroproc::util::signal::signal_group(postgres_pid as u32, libc::SIGKILL);
    wait_for_process(&socket, "postgres", |p| {
        p["state"].is_object() && p["state"]["crashed"]["exited"].is_null()
    });
    wait_for_process(&socket, "api", |p| {
        p["state"].is_object() && p["state"]["crashed"] == "lost_dependency"
    });

    // The daemon speaks postgres's ending; api is only MARKED by
    // the herald (dependents keep running), so its screen carries
    // no death banner at all. The state speaks that story; the screen
    // is the child's alone.
    wait_for_dump(&socket, "postgres", "crashed #1 (killed by signal)");
    let api_dump = wait_for_dump(&socket, "api", "server-up");
    assert!(
        !api_dump.contains("stopped #") && !api_dump.contains("crashed #"),
        "the herald marks the state, never the screen: {api_dump:?}"
    );

    // The dependent's restart gates on the dead dep: the verb
    // COMMANDS (the receipt answers at once), the walk on the
    // watchdog refuses, and the refusal table lands the corpse row —
    // the verdict keeps its record.
    let (head, body) = post_json(&socket, "/processes/api/restart", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.contains("attempt"), "{body}");
    wait_for_process(&socket, "api", |p| {
        p["state"].is_object() && p["state"]["crashed"] == "restart_failed"
    });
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

// === The rpc client — JSON round-trips, SSE parsing, the
// === connect ritual (retry/backoff), and auto-summon.

/// Drive the async rpc client from the sync harness bodies: a private
/// current-thread runtime per call, torn down when the future completes.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build the test runtime")
        .block_on(future)
}

#[test]
fn the_rpc_client_round_trips_json_and_maps_api_errors() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-rpc-json-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let client = Client::bind(&socket).expect("bind the client");
    block_on(client.health()).expect("health answers");
    let snapshot: Value = block_on(client.get_json("/processes")).expect("snapshot decodes");
    assert!(
        snapshot["processes"]
            .as_array()
            .expect("processes array")
            .is_empty(),
        "the empty grimoire: {snapshot}"
    );

    // The read surface's only error is 404, carrying the ApiError body.
    let err = block_on(client.get_json::<Value>("/processes/ghost/output"))
        .expect_err("ghost is refused");
    match err {
        ClientError::Api {
            status, message, ..
        } => {
            assert_eq!(status, 404);
            assert!(
                message.contains("ghost"),
                "the body names the cause: {message}"
            );
        }
        other => panic!("expected Api, got {other:?}"),
    }
}

#[test]
fn the_rpc_client_parses_the_lifecycle_stream_into_wire_events() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-rpc-sse-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let client = Client::bind(&socket).expect("bind the client");
    block_on(async {
        // Subscribe FIRST, then pin: the events that the ritual emits
        // must flow through the client's parser, decoded into the wire
        // enum (no exact-order assertions — the lifecycle stream is a
        // latest-value notification channel; clients resync via
        // GET /processes).
        let mut stream = client.sse("/sse/events").await.expect("subscribe");
        let reply: Value = client
            .post_json("/pin", &serde_json::json!({"names": ["api"]}))
            .await
            .expect("the pin answers");
        assert_eq!(reply["pinned"][0]["name"], "api", "{reply}");

        let deadline = Instant::now() + Duration::from_secs(8);
        let (mut saw_pin, mut saw_alive) = (false, false);
        while Instant::now() < deadline && !(saw_pin && saw_alive) {
            let event = match tokio::time::timeout(Duration::from_secs(3), stream.next()).await {
                Ok(Some(Ok(event))) => event,
                Ok(other) => panic!("the stream ended early: {other:?}"),
                Err(_elapsed) => continue, // a quiet gap — keep waiting
            };
            assert_eq!(
                event.name,
                necroproc::wire::sse::LIFECYCLE_EVENT,
                "every lifecycle frame is named"
            );
            let decoded: LifecycleEvent =
                serde_json::from_str(&event.data).expect("the data decodes to the wire enum");
            match decoded {
                LifecycleEvent::Pinned { name, preset } if name == ProcessName::new("api") => {
                    assert_eq!(preset, PresetName::new("production"));
                    saw_pin = true;
                }
                LifecycleEvent::State { name, state } if name == ProcessName::new("api") => {
                    // A LATEST-VALUE channel: the relay legally coalesces
                    // (an intermediate state can be swallowed) and
                    // delivers whatever stood at its wake — any
                    // lifecycle state may ride. The law the loop pins
                    // is that ALIVE arrives; the closing assert holds it.
                    assert!(
                        matches!(
                            state,
                            State::Idle | State::Summoning | State::Rising | State::Alive
                        ),
                        "api's states are its own lifecycle: {state:?}"
                    );
                    saw_alive |= state == State::Alive;
                }
                _ => {}
            }
        }
        assert!(
            saw_pin && saw_alive,
            "the pin's events flowed through the client parser (pin: {saw_pin}, alive: {saw_alive})"
        );
    });

    wait_for_process(&socket, "api", |p| p["state"] == "alive");
}

#[test]
fn the_connect_ritual_waits_out_a_late_daemon_without_a_summon() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-rpc-late-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);

    // The daemon rises late; the ritual must still be probing.
    let (sender, receiver) = std::sync::mpsc::channel();
    let late_config = config.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(600));
        let mut command = spawn_daemon(&late_config, &[]);
        let _ = sender.send(Daemon::spawn(&mut command));
    });

    let started = Instant::now();
    let client = block_on(connect(
        &socket,
        &ConnectOptions {
            window: Duration::from_secs(6),
            summon: None,
        },
    ))
    .expect("the ritual waits out the late boot");
    assert!(
        started.elapsed() >= Duration::from_millis(500),
        "the retry loop actually waited: {:?}",
        started.elapsed()
    );
    block_on(client.health()).expect("the daemon is alive");

    // Hold the guard to the end so the daemon is laid to rest cleanly.
    let daemon = receiver.recv().expect("the thread raised the daemon");
    drop(daemon);
}

#[test]
fn the_connect_ritual_gives_up_when_the_window_closes() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-rpc-dead-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");

    // No daemon, no summon: the window closes and the ritual reports
    // Connect — without ever creating the socket file itself.
    let err = block_on(connect(
        &socket,
        &ConnectOptions {
            window: Duration::from_millis(300),
            summon: None,
        },
    ))
    .expect_err("nothing answers");
    assert!(matches!(err, ClientError::Connect { .. }), "{err:?}");
    assert!(!socket.exists(), "the ritual never creates the socket");
}

#[test]
fn the_connect_ritual_summons_the_daemon_and_the_pid_file_tells_the_tale() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-rpc-summon-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);

    // NOTE: the summoned daemon inherits THIS process's env (re-exec
    // semantics), so its pid file lands in the real `~/.necroproc`
    // and its log appends to the real `daemon.log`. If a personal daemon
    // is running, its pid file is transiently clobbered — dev-machine
    // hygiene, not a wire contract.
    let spec = SummonSpec {
        exe: PathBuf::from(env!("CARGO_BIN_EXE_necroproc")),
        config: Some(config.clone()),
        env_files: Vec::new(),
    };
    let client = block_on(connect(
        &socket,
        &ConnectOptions {
            window: Duration::from_secs(10),
            summon: Some(spec),
        },
    ))
    .expect("the summoned daemon answered");

    // The pid file is the operator's handle — published BEFORE the
    // first /health answers (bind → pid → serve).
    let pid_path = necroproc::util::paths::pid_path();
    let pid: u32 = std::fs::read_to_string(&pid_path)
        .expect("the pid file exists")
        .trim()
        .parse()
        .expect("the pid file holds a pid");
    assert!(
        necroproc::util::signal::pid_alive(pid),
        "the published pid is live"
    );

    let snapshot: Value = block_on(client.get_json("/processes")).expect("snapshot");
    assert!(
        snapshot["processes"]
            .as_array()
            .expect("processes array")
            .is_empty(),
        "the empty grimoire over the summoned daemon"
    );

    // Lay the summoned daemon to rest via the pid file's handle. It is
    // its own group leader (summon uses process_group(0)), so the signal
    // lands like the harness's SIGINT. The child is deliberately
    // unwaited — a zombie of this test process — so liveness polls lie;
    // the GRACEFUL exit is proven by the corpses being unlinked.
    necroproc::util::signal::signal_group(pid, libc::SIGINT);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && pid_path.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!pid_path.exists(), "the pid file was unlinked on exit");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && socket.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!socket.exists(), "the socket was unlinked on exit");
}

// === The read-only CLI verbs — the REAL binary as a child
// === process (scrubbed HOME, own group), against the REAL daemon.

/// A CLI child: scrubbed env (same skeleton as [`spawn_daemon`] — the
/// HOME anchor is what points the client's config discovery at the
/// test's config file), its own process group so tests can signal it
/// like a user's ctrl-c.
fn spawn_cli(home: &Path, args: &[&str], env_overrides: &[(&str, &str)]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_necroproc"));
    command
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", home)
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in env_overrides {
        command.env(key, value);
    }
    command
}

/// Run a short-lived verb to completion.
fn run_cli(home: &Path, args: &[&str]) -> std::process::Output {
    spawn_cli(home, args, &[])
        .output()
        .expect("run the CLI verb")
}

/// Incrementally-readable piped stdout: a reader thread drains the pipe
/// into a shared buffer, so assertions can poll while the verb streams.
struct Pipe(Arc<Mutex<String>>);

impl Pipe {
    fn take(child: &mut std::process::Child) -> Pipe {
        let mut stdout = child.stdout.take().expect("piped stdout");
        let buffer = Arc::new(Mutex::new(String::new()));
        let shared = Arc::clone(&buffer);
        std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            loop {
                match stdout.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let mut buffer = shared.lock().expect("pipe lock");
                        buffer.push_str(&String::from_utf8_lossy(&chunk[..n]));
                    }
                }
            }
        });
        Pipe(buffer)
    }

    fn text(&self) -> String {
        self.0.lock().expect("pipe lock").clone()
    }

    fn contains(&self, needle: &str) -> bool {
        self.0.lock().expect("pipe lock").contains(needle)
    }
}

/// Poll the pipe until `needle` arrives — or panic with what did.
fn wait_pipe(pipe: &Pipe, needle: &str, secs: u64) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if pipe.contains(needle) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{needle} never arrived; got: {}", pipe.text());
}

/// Poll a CLI child to exit within `secs` — a follower only ends when
/// signaled, so a hang here is the test's own bug.
fn wait_exit(child: &mut std::process::Child, secs: u64) -> std::process::ExitStatus {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            return status;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the CLI child never exited");
}

/// The tail/dump/attach testbed: monk chants three lines then goes
/// silent (settled screen for history assertions); herald chants
/// forever — both rise with the daemon (the birth law).
fn write_monk_config(dir: &Path, socket: &Path) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: monk\n    cmd: {poltergeist}\n    args: [--stdout-text, monk-rune, --stdout-every, 100, --stdout-count, 3]\n  - name: herald\n    cmd: {poltergeist}\n    args: [--stdout-text, herald-verse, --stdout-every, 200]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// Pin monk and wait for its three lines to reach the server screen.
fn settle_monk(socket: &Path) {
    post_json(socket, "/pin", r#"{"names":["monk"]}"#);
    wait_for_process(socket, "monk", |p| p["state"] == "alive");
    wait_for_dump(socket, "monk", "monk-rune");
    // The dump contains the FIRST line; the remaining two land within a
    // couple of --stdout-every ticks. Wait them out so "silent" is true
    // silence, not mid-chant.
    std::thread::sleep(Duration::from_millis(400));
}

#[test]
fn status_renders_the_forest_tree() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-cli-status-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    // The CLI never reads the config: it probes the home-anchored
    // default socket, so the daemon must bind exactly there.
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Pin the api root: the walk raises api and its closure (postgres);
    // redis stays a stray — IDLE, never claimed.
    post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");

    // The nerd-font run: `--nerd-font` opts the palette up (ASCII is the
    // default), and the Nerd glyphs ride through the real binary.
    let output = run_cli(&dir, &["status", "--nerd-font"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    // The one-line header carries the health digest: two running, one
    // idle stray.
    assert!(
        stdout.contains("3 processes — 2 healthy · 1 not running"),
        "{stdout}"
    );
    // The pinned root, its preset, and the nested dep — postgres drawn
    // exactly once (inside the tree, never as a stray root).
    assert!(
        stdout.contains("\u{f08d} \u{f21e}  api · alive"),
        "{stdout}"
    );
    assert!(stdout.contains("· production"), "{stdout}");
    assert!(stdout.contains("└─ \u{f21e}  postgres · alive"), "{stdout}");
    assert_eq!(stdout.matches("postgres").count(), 1, "{stdout}");
    // The unpinned stray — IDLE under the lazy law — with the explicit
    // word and what a pin would choose; the unselected preset is
    // invisible (the server owns the catalog).
    assert!(
        stdout.contains("redis · idle")
            && stdout.contains("· unpinned · pin would use preset \"default\""),
        "{stdout}"
    );
    assert!(
        stdout.contains("pin would use preset \"default\""),
        "{stdout}"
    );
    assert!(!stdout.contains("debug"), "{stdout}");
}

/// The pin-less half of the digest: strays are full roots — a pin-less forest
/// still renders as a tree, with the would-be closure nested beneath
/// each stray and the digest in the header.
#[test]
fn status_expands_a_pin_less_forest() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-cli-strays-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    // The CLI never reads the config: it probes the home-anchored
    // default socket, so the daemon must bind exactly there.
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    // api FIRST in config order, so its dep nests beneath it as a real
    // subtree instead of referencing an earlier stray root.
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, wal-flush, --stdout-every, 200]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // NO pins: every root is a stray — and under the lazy law an
    // unclaimed catalog is IDLE. The summary still carries the
    // default-pin preset's edges, so api's would-be closure renders.
    let output = run_cli(&dir, &["status"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    // Both idle: the digest names the class.
    assert!(stdout.contains("2 processes — 2 not running"), "{stdout}");
    // The stray root, idle and unpinned, with its explicit word (the
    // would-be preset sits between the state and the word)…
    assert!(
        stdout.contains("api · idle") && stdout.contains("unpinned"),
        "{stdout}"
    );
    assert!(
        stdout.contains("pin would use preset \"production\""),
        "{stdout}"
    );
    // …and the would-be closure nested beneath it as a real subtree —
    // postgres drawn exactly once, never re-rooted.
    assert!(stdout.contains("└─ . postgres · idle"), "{stdout}");
    assert_eq!(stdout.matches("postgres").count(), 1, "{stdout}");
}

/// The glyph theme layers, black-box: config's `ui.glyphs`, the
/// `NECROPROC_GLYPHS` env var, and the `--nerd-font` flag stack per the
/// crate's chain — flag > env > YAML > ascii, the same law as the
/// socket.
#[test]
fn glyphs_layer_flag_over_env_over_config() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-glyphs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    // A pin-less stray pair with the CONFIG layer set to nerd-font. The
    // file sits in the XDG slot under the CLI's HOME — the config search
    // must FIND it for the config layer to reach the client (the daemon
    // is pointed at the very same file explicitly).
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the config dir");
    let config = config_dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\nui:\n  glyphs: nerd-font\n\nprocesses:\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, wal-flush, --stdout-every, 200]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The lazy world: raise api — postgres rises INSIDE the closure (a
    // nested dep), and the glyph layers render the ALIVE glyphs.
    pin_and_wait(&socket, &["api"]);

    let stdout = |args: &[&str], env: &[(&str, &str)]| {
        let output = spawn_cli(&dir, args, env)
            .output()
            .expect("run the CLI verb");
        assert!(output.status.success(), "{:?}", output.status);
        String::from_utf8_lossy(&output.stdout).into_owned()
    };

    // YAML layer alone: the config says nerd-font, so the nerd moon
    // renders with no flag and no env.
    let out = stdout(&["status"], &[]);
    assert!(out.contains("└─ \u{f21e}  postgres · alive"), "{out}");

    // Env beats YAML: NECROPROC_GLYPHS=ascii pulls it back down.
    let out = stdout(&["status"], &[("NECROPROC_GLYPHS", "ascii")]);
    assert!(out.contains("└─ + postgres · alive"), "{out}");

    // The env var alone carries nerd-font (and the alias parses).
    let out = stdout(&["status"], &[("NECROPROC_GLYPHS", "nerd")]);
    assert!(out.contains("└─ \u{f21e}  postgres · alive"), "{out}");

    // The flag beats everything: env says ascii, the flag still opts up.
    let out = stdout(&["status", "--nerd-font"], &[("NECROPROC_GLYPHS", "ascii")]);
    assert!(out.contains("└─ \u{f21e}  postgres · alive"), "{out}");

    // An invalid env value ignores the layer: the config's nerd-font
    // applies — a typo never fails a verb.
    let out = stdout(&["status"], &[("NECROPROC_GLYPHS", "nerdfont")]);
    assert!(out.contains("└─ \u{f21e}  postgres · alive"), "{out}");
}

/// The styled chrome follows the terminal's conventions, black-box
/// Styled output: a piped run gets NO codes — `anstream::AutoStream` adapts
/// (NO_COLOR / CLICOLOR / TERM / TTY all fold into the same decision),
/// which is exactly what every piped grep in this file relies on —
/// while `CLICOLOR_FORCE=1` keeps the codes, on the status tree and
/// the stderr error lines alike.
#[test]
fn styled_chrome_follows_the_term_conventions() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-style-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    // One never-started process: the tree names it, nothing more needed.
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: /usr/bin/true\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    let config_arg = config.to_str().expect("utf-8 temp dir");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Default piped run: the codes are stripped — plain bytes only.
    let output = run_cli(&dir, &["status", "--config", config_arg]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains('\u{1b}'), "{stdout}");
    assert!(stdout.contains("postgres"), "{stdout}");

    // CLICOLOR_FORCE=1: the convention forces the codes through the
    // pipe; the words underneath are unchanged.
    let output = spawn_cli(
        &dir,
        &["status", "--config", config_arg],
        &[("CLICOLOR_FORCE", "1")],
    )
    .output()
    .expect("run the CLI verb");
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains('\u{1b}'), "{stdout}");
    assert!(stdout.contains("postgres"), "{stdout}");

    // The error line obeys the same conventions on stderr: plain by
    // default, codes under force — and under force the color runs
    // through the WHOLE diagnostic (glyph, spacing, message: one
    // red+bold span), not just the icon. `tail` of a never-started
    // name fails against the live daemon without summoning anything
    // new.
    let output = run_cli(&dir, &["tail", "ghost", "--config", config_arg]);
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains('\u{1b}'), "{stderr}");
    assert!(
        stderr.contains("x the daemon refused /sse/output/ghost (404): no such process: ghost"),
        "the plain line keeps today's exact bytes: {stderr}"
    );
    let output = spawn_cli(
        &dir,
        &["tail", "ghost", "--config", config_arg],
        &[("CLICOLOR_FORCE", "1")],
    )
    .output()
    .expect("run the CLI verb");
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains('\u{1b}'), "{stderr}");
    assert!(
        stderr
            .contains("\u{1b}[1m\u{1b}[31mx the daemon refused /sse/output/ghost (404): no such process: ghost\u{1b}[0m"),
        "the whole diagnostic — wrapped chain included — rides inside the alarm's span: {stderr}"
    );
}

#[test]
fn tail_follows_history_and_live_bytes() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-cli-tail-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_monk_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    settle_monk(&socket);

    // --history: the snapshot (screen + scrollback, replayable ANSI)
    // prints before the follow settles in.
    let mut tail = spawn_cli(&dir, &["tail", "monk", "--history"], &[])
        .spawn()
        .expect("spawn tail --history");
    let pipe = Pipe::take(&mut tail);
    wait_pipe(&pipe, "monk-rune", 3);
    necroproc::util::signal::signal_group(tail.id(), libc::SIGINT);
    let status = wait_exit(&mut tail, 5);
    assert!(!status.success(), "SIGINT ends a handler-less follower");

    // Without --history on a settled, silent process: no snapshot may
    // leak, and there are no live bytes — the pipe stays empty.
    let mut quiet = spawn_cli(&dir, &["tail", "monk"], &[])
        .spawn()
        .expect("spawn tail");
    let pipe = Pipe::take(&mut quiet);
    std::thread::sleep(Duration::from_millis(900));
    assert!(
        !pipe.contains("monk-rune"),
        "the snapshot leaked without --history: {}",
        pipe.text()
    );
    necroproc::util::signal::signal_group(quiet.id(), libc::SIGINT);
    let _ = wait_exit(&mut quiet, 5);

    // Live-only ordering: subscribe BEFORE the herald ever rises — its
    // first verse rides the stream once the pin summons it.
    let mut herald_tail = spawn_cli(&dir, &["tail", "herald"], &[])
        .spawn()
        .expect("spawn tail");
    let pipe = Pipe::take(&mut herald_tail);
    post_json(&socket, "/pin", r#"{"names":["herald"]}"#);
    wait_pipe(&pipe, "herald-verse", 5);
    necroproc::util::signal::signal_group(herald_tail.id(), libc::SIGINT);
    let _ = wait_exit(&mut herald_tail, 5);
}

/// A CLI verb under a REAL pty of explicit geometry — the
/// cursor-addressing assertions need a terminal, not a pipe: bytes are
/// read back raw and decoded through the same vt100 parser the
/// daemon's screens speak, so assertions read RENDERED cells. A
/// pty master read can answer transiently (empty buffer, interrupt);
/// those retry with a breath — only a true zero-byte read ends the
/// thread.
struct PtyRun {
    child: Box<dyn Child + Send + Sync>,
    captured: Arc<Mutex<Vec<u8>>>,
    master: Box<dyn MasterPty + Send>,
    reader_thread: std::thread::JoinHandle<()>,
}

fn spawn_cli_pty(home: &Path, args: &[&str], rows: u16, cols: u16) -> PtyRun {
    let pair = native_pty_system()
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("open the pty pair");
    let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_necroproc"));
    for arg in args {
        command.arg(arg);
    }
    command.cwd(home);
    command.env_clear();
    command.env("HOME", home);
    command.env("PATH", "/usr/bin:/bin");
    command.env("TMPDIR", home);
    // A real terminal always speaks its type — the scrubbed env leaves
    // TERM unset, and a TERM-less pty is the one thing a terminal
    // detector (indicatif's bars) reads as "no terminal".
    command.env("TERM", "xterm-256color");
    let child = pair
        .slave
        .spawn_command(command)
        .expect("spawn the cli on the pty");
    drop(pair.slave);
    let reader = pair
        .master
        .try_clone_reader()
        .expect("clone the pty reader");
    let captured = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&captured);
    let reader_thread = std::thread::spawn(move || {
        let mut reader = reader;
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => sink
                    .lock()
                    .expect("the capture lock cannot be poisoned")
                    .extend_from_slice(&chunk[..n]),
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => panic!("reading the pty failed: {err}"),
            }
        }
    });
    PtyRun {
        child,
        captured,
        master: pair.master,
        reader_thread,
    }
}

/// The pty's screen as the terminal would show it: the raw capture
/// decoded through a vt100 parser of the SAME geometry, so the
/// assertion reads cells, not bytes.
fn pty_text(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16) -> String {
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let mut parser = vt100::Parser::new(
        rows.try_into().expect("the rows fit"),
        cols.try_into().expect("the cols fit"),
        0,
    );
    parser.process(&guard[..]);
    parser.screen().contents()
}

/// Poll the rendered pty screen until every needle shows — the
/// frame-after-frame poll is the human eyeball, machine-paced.
fn wait_pty(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16, needles: &[&str]) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let screen = pty_text(captured, rows, cols);
        if needles.iter().all(|needle| screen.contains(needle)) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the screen never rendered {needles:?} — so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The tail --history cursor contract, on a REAL terminal of the WRONG
/// height: a 30-line history dumped into a 40-row pty — TALLER than
/// the daemon's 24-row viewport — and a LATE live line arriving after
/// the replay. The dump's cursor restore is RELATIVE (the capture ends
/// on the viewport's bottom row; CUU up to the child's row, then CHA),
/// so the cursor lands where the CONTENT says and the late line
/// APPENDS below the history. The previous absolute CUP counted 24
/// from the screen top — inside the printed block — so the late line
/// REPLACED a history row (the spawn separator shifts the layout by
/// one: the victim was `wal flush ok 22`, garbled to `wal late
/// line22`). Both facts are read off the rendered cells.
#[test]
fn tail_history_replay_appends_live_bytes_below_the_history() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-cli-tail-cursor-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    // Bound at the dir's root: the macOS UDS path cap (~103 bytes)
    // rules out the nested .necroproc spelling for a tag this long.
    // The follow discovers it through the cwd's ./necroproc.yaml (the
    // pty spawn carries the cwd — the config search order).
    let socket = dir.join("daemon.sock");
    // 30 flushes in a burst, one breath (the window in which the
    // follow subscribes and replays), then the LATE line, then silence
    // for the assertion window. The shell child keeps the batch and
    // the pause in one command — the poltergeist flags cannot pause
    // mid-chant. The shell script's `$i` rides the arg as DATA: under
    // the inline-expansion law a literal dollar escapes as `$$`
    // (`$((` opens no reference and stays literal).
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: wal\n    cmd: /bin/sh\n    args: ['-c', 'i=0; while [ $$i -lt 30 ]; do echo \"wal flush ok $$i\"; i=$((i+1)); done; sleep 2; echo \"wal late line\"; sleep 60']\n",
            socket.display()
        ),
    )
    .expect("write the config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    post_json(&socket, "/pin", r#"{"names":["wal"]}"#);
    wait_for_process(&socket, "wal", |p| p["state"] == "alive");
    wait_for_dump(&socket, "wal", "wal flush ok 29");

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["tail", "wal", "--history"], 40, 80);
    wait_pty(&captured, 40, 80, &["wal late line"]);

    // The late line appended BELOW the history — and every history
    // row the absolute CUP would have overwritten is still standing.
    // `wal flush ok 22` is the exact victim: the spawn separator
    // rides the screen's first row, so the dump's 24;1H address lands
    // one row shy of where the naive count puts it — the rendered
    // cells, not arithmetic, are the judge.
    let screen = pty_text(&captured, 40, 80);
    for intact in [
        "wal flush ok 0",
        "wal flush ok 22",
        "wal flush ok 29",
        "wal late line",
    ] {
        assert!(screen.contains(intact), "{intact} must survive: {screen:?}");
    }

    let _ = child.kill();
    let _ = child.wait();
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn dump_prints_the_screen_and_names_unknown_spirits() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-cli-dump-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_monk_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    settle_monk(&socket);

    let output = run_cli(&dir, &["dump", "monk"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("monk-rune"), "{stdout}");

    // The read surface's only refusal, named by the ApiError body.
    let output = run_cli(&dir, &["dump", "ghost"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no such process: ghost"), "{stderr}");
}

// === The streamed verbs' tree face — the REAL binary on a REAL
// === terminal (the pty): the two-stream mirror end to end. The bars
// === ride stderr while stdout stays chrome-free; the same verbs
// === under PIPES meet the plain face (the degradation law).

/// Poll the rendered pty screen until `needle` is GONE — the tree
/// clears at the conclusion, and the poll waits out the clear.
fn wait_pty_gone(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let screen = pty_text(captured, rows, cols);
        if !screen.contains(needle) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the screen never cleared {needle:?} — still: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Poll the RAW capture until every needle has been DRAWN — the bars'
/// own bytes are the ground truth of what the terminal received. (The
/// vt100 decode of a spinner's relative-move redraws drifts across the
/// padded lines; the bytes never lie, and the conclusion's decoded
/// screen — after the bars clear — decodes clean.)
fn wait_pty_raw(captured: &Arc<Mutex<Vec<u8>>>, needles: &[&str]) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let bytes = captured.lock().expect("the capture lock").clone();
        let raw = String::from_utf8_lossy(&bytes).into_owned();
        if needles.iter().all(|needle| raw.contains(needle)) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the pty never received {needles:?} — so far: {raw:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The tree cast: web depends on postgres (a plain poltergeist that
/// lives forever); web itself holds the kill ladder open
/// (`--ignore-term` + the grace) so a restart's `waiting-kill` stage
/// is a real second-and-a-half on the terminal.
fn write_tree_config(dir: &Path, socket: &Path) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-up, --stdout-every, 500]\n  - name: web\n    cmd: {poltergeist}\n    args: [--ignore-term]\n    depends_on: [postgres]\n    stop_timeout: 1500ms\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// The gated cast: postgres holds its TCP bind back 1200ms behind a
/// port check, so a pin of web holds `waiting-healthy-deps` for a
/// real second-plus while the row's live truth stands beneath.
fn write_gated_config(dir: &Path, socket: &Path, port: u16) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--tcp-bind-port, {port}, --tcp-bind-delay, 1200]\n    check:\n      port:\n        host: 127.0.0.1\n        port: {port}\n  - name: web\n    cmd: {poltergeist}\n    args: [--stdout-text, web-up, --stdout-every, 500]\n    depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// The restart's tree, on a REAL terminal: the bar annotates its
/// stage through the dying window while the hub's live row stands
/// beneath it, the receipt lands once the tree clears, and the verb
/// exits clean. The tree is the walk's face; the receipt is the
/// verb's.
#[test]
fn restart_draws_the_tree_and_concludes_on_a_real_terminal() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-tree-restart-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_tree_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The pin (under pipes — the plain face) stands the cast up: web
    // alive, its dependency alive beneath it. The config rides
    // explicitly — the socket's path is the test's own.
    let config_arg = config.to_string_lossy().into_owned();
    let pinned = run_cli(&dir, &["pin", "web", "--config", &config_arg]);
    assert!(pinned.status.success(), "{:?}", pinned.status);
    wait_for_process(&socket, "web", |p| p["state"] == "alive");

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["restart", "web"], 30, 100);
    // THE TREE: the bar carries the walk's stage; the closure's row
    // rides the hub's live truth — the operation plus its living
    // context.
    wait_pty_raw(
        &captured,
        &[
            "restarting web (waiting-kill)",
            "postgres · preset default · alive · pid",
        ],
    );

    let status = child.wait().expect("the verb exits");
    assert_eq!(status.exit_code(), 0, "the restart succeeds");
    // The receipt landed AFTER the tree cleared — the terminal
    // belongs to the receipt at the conclusion.
    let screen = pty_text(&captured, 30, 100);
    assert!(
        screen.contains("web restarted (attempt 2)"),
        "the receipt: {screen:?}"
    );
    assert!(
        !screen.contains("waiting-kill") && !screen.contains("postgres ·"),
        "the tree cleared at the conclusion: {screen:?}"
    );
    // THE DEFAULT'S FACE: not one themed glyph anywhere in the
    // capture — the plain cycle is all the ASCII column offers (the
    // themed arcs share nothing with it).
    let raw = String::from_utf8_lossy(&captured.lock().expect("the capture lock")).into_owned();
    for face in necroproc::cli::glyphs::Glyphs::NERD
        .spinners
        .iter()
        .copied()
        .flat_map(|face| face.glyphs)
    {
        assert!(!raw.contains(face), "the default stays plain: {face:?}");
    }

    let _ = child.kill();
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The pin's tree, gated: `waiting-healthy-deps` holds the bar while
/// postgres's row stands live beneath it — the hub feeding the rows'
/// truth while the walk waits, the receipt landing at the conclusion.
#[test]
fn pin_draws_the_tree_while_the_closure_gates_on_a_real_terminal() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-tree-pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("pick a port")
        .local_addr()
        .expect("the port")
        .port();
    let config = write_gated_config(&dir, &socket, port);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["pin", "web"], 30, 100);
    // The tree: the bar annotated by the walk's gate, the closure's
    // row live beneath it.
    wait_pty_raw(
        &captured,
        &["pinning web", "waiting-healthy-deps", "postgres ·"],
    );

    let status = child.wait().expect("the verb exits");
    assert_eq!(status.exit_code(), 0, "the pin succeeds");
    let screen = pty_text(&captured, 30, 100);
    assert!(
        screen.contains("pinned (") && screen.contains("1 process pinned"),
        "the receipt: {screen:?}"
    );
    wait_pty_gone(&captured, 30, 100, "pinning web");

    let _ = child.kill();
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The themed face: under `--nerd-font` the walk rolls one of the
/// palette's six themed arcs for its bars — the raw capture carries a
/// themed glyph (the roll decides which; the test only demands a
/// member of the set, which shares nothing with the plain cycle) —
/// and the walk concludes on the receipt like any other.
#[test]
fn the_tree_dresses_its_bars_in_a_themed_face_under_nerd_font() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-tree-nerd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("pick a port")
        .local_addr()
        .expect("the port")
        .port();
    let config = write_gated_config(&dir, &socket, port);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["pin", "web", "--nerd-font"], 30, 100);
    // The tree rides its gate — the bars spinning the rolled face.
    wait_pty_raw(
        &captured,
        &["pinning web", "waiting-healthy-deps", "postgres ·"],
    );

    // THE FACE: a themed glyph in the raw capture — any member of the
    // nerd column's arcs, riding IN COLOR: the tick strings carry the
    // face's own codes, so the capture holds a themed glyph AND its
    // SGR sequence. The capture is the byte log, not the screen:
    // conclusion clears change nothing here.
    let raw = String::from_utf8_lossy(&captured.lock().expect("the capture lock")).into_owned();
    assert!(
        necroproc::cli::glyphs::Glyphs::NERD
            .spinners
            .iter()
            .copied()
            .flat_map(|face| face.glyphs)
            .any(|glyph| raw.contains(glyph)),
        "the rolled face rode the bars"
    );
    assert!(
        necroproc::cli::glyphs::Glyphs::NERD
            .spinners
            .iter()
            .copied()
            .flat_map(|face| face.colors)
            .any(|color| raw.contains(
                anstyle::Style::new()
                    .fg_color(Some(*color))
                    .render()
                    .to_string()
                    .as_str()
            )),
        "the face rode in its color"
    );

    let status = child.wait().expect("the verb exits");
    assert_eq!(status.exit_code(), 0, "the pin succeeds");
    let screen = pty_text(&captured, 30, 100);
    assert!(
        screen.contains("pinned (") && screen.contains("1 process pinned"),
        "the receipt: {screen:?}"
    );

    let _ = child.kill();
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The degradation law: the same verb under PIPES meets the plain
/// face — the plain dim lines on stdout, the receipt, and NOT A LINE
/// of tree on stderr.
#[test]
fn the_tree_degrades_to_plain_lines_under_a_pipe() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-tree-pipe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("pick a port")
        .local_addr()
        .expect("the port")
        .port();
    let config = write_gated_config(&dir, &socket, port);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let config_arg = config.to_string_lossy().into_owned();
    let output = run_cli(&dir, &["pin", "web", "--config", &config_arg]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    for expected in [
        "validated: web",
        "waiting-healthy-deps",
        "pinned (",
        "1 process pinned",
    ] {
        assert!(
            stdout.contains(expected),
            "the plain face speaks {expected:?}: {stdout:?}"
        );
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.is_empty(), "a pipe never sees the tree: {stderr:?}");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The disconnect law, on the tree: the daemon ripped away mid-walk
/// clears the bars (a dead walk must not keep spinning) and the verb
/// speaks the same dark story `tail` does, exit non-zero.
#[test]
fn a_dead_daemon_clears_the_tree_and_names_the_dark() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-tree-dark-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_tree_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The pin (under pipes — the plain face) stands the cast up: web
    // alive, its dependency alive beneath it. The config rides
    // explicitly — the socket's path is the test's own.
    let config_arg = config.to_string_lossy().into_owned();
    let pinned = run_cli(&dir, &["pin", "web", "--config", &config_arg]);
    assert!(pinned.status.success(), "{:?}", pinned.status);
    wait_for_process(&socket, "web", |p| p["state"] == "alive");
    // The cast's pids — the walk's group-mates, orphaned the moment
    // the daemon dies without its goodbye; the test takes them at the
    // end so nothing leaks.
    let snapshot = processes(&socket);
    let pid_of = |name: &str| -> u32 {
        summary_opt(&snapshot, name).expect("the cast member")["pid"]
            .as_u64()
            .expect("the pid") as u32
    };
    let web_pid = pid_of("web");
    let postgres_pid = pid_of("postgres");

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["restart", "web"], 30, 100);
    wait_pty_raw(&captured, &["restarting web (waiting-kill)"]);

    // The daemon ripped away mid-kill — SIGKILL, no goodbye.
    necroproc::util::signal::signal_group(daemon.pid(), libc::SIGKILL);

    let status = child.wait().expect("the verb exits");
    assert_ne!(status.exit_code(), 0, "the dark ends the verb");
    let screen = pty_text(&captured, 30, 100);
    assert!(
        !screen.contains("restarting web"),
        "the tree cleared at the dark: {screen:?}"
    );
    // The dark story: SIGKILL rips the body mid-frame — no goodbye, no
    // clean EOF — so the follower speaks the transport's own death
    // (the broke stream, the route named), exit non-zero.
    assert!(
        screen.contains("broke") && screen.contains("/processes/web/restart"),
        "the dark story: {screen:?}"
    );

    // The orphaned cast: the daemon died without its goodbye, so the
    // test takes the children's groups itself.
    for pid in [web_pid, postgres_pid] {
        necroproc::util::signal::signal_group(pid, libc::SIGKILL);
    }

    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The failure's shape, on the tree: a walk that fails mid-air
/// ABANDONS its bar — the line stays where it stood — and the verdict
/// names the liturgy, exit non-zero. The hook holds the walk a full
/// second (`waiting-pre-spawn`), so the bar draws before the verdict.
#[test]
fn a_failed_walk_abandons_the_bar_and_names_the_verdict() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-tree-fail-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: doomed\n    cmd: {poltergeist}\n    args: [--stdout-text, doomed-up, --stdout-every, 500]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"sleep 1; exit 7\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The first raise dies IN THE LITURGY — but the pin itself lands
    // (the raise is the supervisor's own arc; the selection succeeded)
    // and doomed stands as a corpse the corrective rite can target.
    let config_arg = config.to_string_lossy().into_owned();
    let pinned = run_cli(&dir, &["pin", "doomed", "--config", &config_arg]);
    assert!(pinned.status.success(), "the pin lands: {:?}", pinned);
    wait_for_process(&socket, "doomed", |p| {
        p["state"]["crashed"] == "pre_spawn_failed"
    });

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["restart", "doomed"], 30, 100);
    // The bar draws through the liturgy's whole second — then the
    // hook refuses again and the walk fails mid-air.
    wait_pty_raw(&captured, &["restarting doomed (waiting-pre-spawn)"]);

    let status = child.wait().expect("the verb exits");
    assert_ne!(status.exit_code(), 0, "the verdict ends the verb");
    let bytes = captured.lock().expect("the capture lock").clone();
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    assert!(
        raw.contains("pre-spawn"),
        "the verdict names the liturgy: {raw:?}"
    );

    let _ = child.kill();
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn attach_paints_the_alt_screen_and_restores_on_ctrl_c() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-cli-attach-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_monk_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    settle_monk(&socket);

    let mut attach = spawn_cli(&dir, &["attach", "monk"], &[])
        .spawn()
        .expect("spawn attach");
    let pipe = Pipe::take(&mut attach);
    wait_pipe(&pipe, "\x1b[?1049h", 3);
    wait_pipe(&pipe, "monk-rune", 3);
    necroproc::util::signal::signal_group(attach.id(), libc::SIGINT);
    let status = wait_exit(&mut attach, 5);
    assert_eq!(status.code(), Some(0), "ctrl-c is a deliberate quit");
    let text = pipe.text();
    let entered = text.find("\x1b[?1049h").expect("alt screen entered");
    let painted = text.find("monk-rune").expect("snapshot painted");
    let restored = text.rfind("\x1b[?1049l").expect("alt screen restored");
    assert!(
        entered < painted && painted < restored,
        "the vision ran enter → render → restore: {text:?}"
    );
}

#[test]
fn status_summons_the_daemon_when_none_answers() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-cli-summon-{}", std::process::id()));
    // The XDG fallback config is where a summoned server looks when no
    // flags and no ./necroproc.yaml exist — the CLIENT never reads it
    // it exists purely so the raised daemon has a grimoire.
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    // The socket the config names must be the one the client probes —
    // the home-anchored default, both sides agreeing without a flag.
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::write(
        config_dir.join("necroproc.yaml"),
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the xdg config");

    // No daemon: the verb must summon one, connect, and render the
    // empty grimoire — the whole chain from a single read command.
    let output = run_cli(&dir, &["status"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("No processes configured"), "{stdout}");

    // The raised daemon is its own group leader; the CLI that summoned
    // it is long gone. Its published corpses tell the cleanup story:
    // pid file → SIGINT → socket unlinked.
    let pid_path = dir.join(".necroproc").join("daemon.pid");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && !pid_path.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    let pid: u32 = std::fs::read_to_string(&pid_path)
        .expect("the pid file exists")
        .trim()
        .parse()
        .expect("the pid file holds a pid");
    assert!(
        socket.exists(),
        "the daemon bound before publishing the pid"
    );
    necroproc::util::signal::signal_group(pid, libc::SIGINT);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && socket.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!socket.exists(), "the summoned daemon unlinked its socket");
}

// === The auto-exec guard: the summon pre-flight and the boot-death
// === watch. A config fault the discovery peek cannot see is judged
// === before anything execs; a daemon that died before serving fails
// === fast instead of burning the window.

/// No daemon + a broken catalog: the summon pre-flight is the judge.
/// The catalog fault (duplicate names — parses for the peek, invisible
/// to discovery) kills the summon BEFORE the exec: the verdict rides
/// the error surface verbatim, exit non-zero, and fast — no burned
/// window, no `daemon starting` in the log, no socket, no pid file.
#[test]
fn a_broken_catalog_refuses_the_summon_with_the_verdict_and_fast() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-guard-verdict-{}",
        std::process::id()
    ));
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    // No [server] section: the socket is the home-anchored default, and
    // the duplicate catalog is invisible to the peek (it reads only the
    // socket and ui fields) — the pre-flight is the only judge that
    // sees it.
    std::fs::write(
        config_dir.join("necroproc.yaml"),
        "processes:\n  - name: twice\n    cmd: /bin/true\n  - name: twice\n    cmd: /bin/true\n",
    )
    .expect("write the broken catalog");

    let started = Instant::now();
    let output = run_cli(&dir, &["status"]);
    let elapsed = started.elapsed();

    assert!(!output.status.success(), "the verdict fails the verb");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("declared more than once"),
        "the verdict, verbatim: {stderr}"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "the window must not burn on a verdict: {elapsed:?}"
    );
    let runtime = dir.join(".necroproc");
    assert!(
        !runtime.join("daemon.log").exists(),
        "nothing was exec'd — no daemon log"
    );
    assert!(
        !runtime.join("daemon.pid").exists(),
        "nothing was exec'd — no pid file"
    );
    assert!(
        !runtime.join("daemon.sock").exists(),
        "nothing was exec'd — no socket"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The gate law: a RUNNING daemon is the authority. The on-disk catalog
/// breaking after a daemon stands must not block connecting — status
/// still succeeds (the pre-flight is summon-gated; it only judges when
/// a summon is about to exec).
#[test]
fn a_running_daemon_is_the_authority_over_a_broken_catalog() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-guard-gate-{}", std::process::id()));
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    let config = config_dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the good config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Break the on-disk catalog: the daemon's watcher will record a
    // pending ERROR, CURRENT stands, and a client verb must neither
    // care nor re-judge the file.
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: twice\n    cmd: /bin/true\n  - name: twice\n    cmd: /bin/true\n",
            socket.display()
        ),
    )
    .expect("break the on-disk catalog");

    let output = run_cli(&dir, &["status"]);
    assert!(
        output.status.success(),
        "the daemon outranks the file: {output:?}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("No processes configured"), "{stdout}");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The boot-death watch: the socket path occupied by a NON-socket —
/// the summoned daemon refuses at the bind and exits before serving.
/// The connect loop spots the death per retry tick, takes its one
/// final probe (silent — the death is real), and fails fast with the
/// log-pointing line instead of burning the window on a socket that
/// will never answer.
#[test]
fn a_summon_that_dies_at_the_bind_fails_fast_with_the_death_line() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-guard-death-{}", std::process::id()));
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    let runtime = dir.join(".necroproc");
    let socket = runtime.join("daemon.sock");
    std::fs::write(
        config_dir.join("necroproc.yaml"),
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the good config");
    // The occupier: a regular file where the socket must bind.
    std::fs::create_dir_all(&runtime).expect("create the runtime dir");
    std::fs::write(&socket, "not a socket").expect("occupy the socket path");

    let started = Instant::now();
    let output = run_cli(&dir, &["status"]);
    let elapsed = started.elapsed();

    assert!(!output.status.success(), "the death fails the verb");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("the daemon exited during boot") && stderr.contains("daemon.log"),
        "the death line points at the log: {stderr}"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "the window must not burn on a dead daemon: {elapsed:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The rival-bind race stays harmless: two clients racing a summon, one
/// winner. Both clients finish FAST (no burned window — the death watch
/// reads the loser's bind refusal as either the rival's win or the fast
/// death line), at least one verb succeeds, and a daemon stands
/// afterward for a follow-up verb.
#[test]
fn racing_summons_stay_harmless() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-guard-race-{}", std::process::id()));
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    let runtime = dir.join(".necroproc");
    let socket = runtime.join("daemon.sock");
    std::fs::write(
        config_dir.join("necroproc.yaml"),
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the good config");

    let mut first = spawn_cli(&dir, &["status"], &[])
        .spawn()
        .expect("spawn the first status");
    let mut second = spawn_cli(&dir, &["status"], &[])
        .spawn()
        .expect("spawn the second status");
    // Harmless means nobody burns the window: the 5s bound IS the burn
    // detector — a panic here is the regression.
    let first_status = wait_exit(&mut first, 5);
    let second_status = wait_exit(&mut second, 5);

    // At least one client connected to the winner; any that failed did
    // so honestly and fast — the death line (the loser's bind refusal,
    // its final probe silent), never the window timeout.
    assert!(
        first_status.success() || second_status.success(),
        "at least one client connected to the winner"
    );
    for (child, status, name) in [
        (&mut first, &first_status, "first"),
        (&mut second, &second_status, "second"),
    ] {
        if !status.success() {
            let mut stderr = Vec::new();
            child
                .stderr
                .take()
                .expect("piped stderr")
                .read_to_end(&mut stderr)
                .expect("read the stderr");
            let stderr = String::from_utf8_lossy(&stderr);
            assert!(
                stderr.contains("the daemon exited during boot"),
                "{name} client fails fast with the death line: {stderr}"
            );
        }
    }

    // A daemon stands: a follow-up verb answers.
    let output = run_cli(&dir, &["status"]);
    assert!(output.status.success(), "the winner serves: {output:?}");

    // Lay the winner to rest via its published handle.
    let pid_path = runtime.join("daemon.pid");
    let pid: u32 = std::fs::read_to_string(&pid_path)
        .expect("the winner published its pid")
        .trim()
        .parse()
        .expect("the pid file holds a pid");
    necroproc::util::signal::signal_group(pid, libc::SIGINT);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && socket.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!socket.exists(), "the winner unlinked its socket");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn the_client_finds_a_daemon_on_a_custom_socket() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-cli-custom-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    // The drift scenario: the daemon's config binds a CUSTOM socket, far
    // from the home-anchored default. The client reads ONLY the socket
    // section of the same file (the catalog stays server-owned) — and
    // finds the daemon instead of summoning a rival on the default.
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    let socket = dir.join("graveyard").join("custom.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create socket dir");
    let config = config_dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the xdg config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let output = run_cli(&dir, &["status"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("No processes configured"), "{stdout}");

    // No rival daemon rose on the default socket: the client talked to
    // the one that was already listening.
    assert!(
        !dir.join(".necroproc").join("daemon.sock").exists(),
        "the client must never fall back to the default socket"
    );
}

#[test]
fn the_env_socket_layer_moves_the_client_too() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-cli-envsock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    // The env layer sits ABOVE the yaml for the daemon boot; the client
    // shares `layer_socket`, so NECROPROC_SOCKET moves BOTH sides — the
    // config's socket is never even created.
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    let yaml_socket = dir.join("yaml-said.sock");
    let env_socket = dir.join("env-said.sock");
    let config = config_dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            yaml_socket.display()
        ),
    )
    .expect("write the xdg config");

    let overrides = [(
        "NECROPROC_SOCKET",
        env_socket.to_str().expect("utf-8 socket"),
    )];
    let mut command = spawn_daemon(&config, &overrides);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&env_socket));

    let output = spawn_cli(&dir, &["status"], &overrides)
        .output()
        .expect("run the CLI verb");
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("No processes configured"), "{stdout}");

    assert!(
        !yaml_socket.exists(),
        "the yaml layer lost to the env layer"
    );
    assert!(
        !dir.join(".necroproc").join("daemon.sock").exists(),
        "no default-socket summon happened either"
    );
}

#[test]
fn the_config_flag_pins_the_whole_story() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-cli-flag-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    // Two configs, two sockets: the XDG fallback names one socket, the
    // flag names another. The flag must win BOTH sides of the story —
    // discovery (the client probes its socket) and the summon (a raised
    // daemon boots from the flagged file) — never the XDG search.
    let xdg_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&xdg_dir).expect("create the xdg config dir");
    let xdg_socket = dir.join("xdg-said.sock");
    std::fs::write(
        xdg_dir.join("necroproc.yaml"),
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            xdg_socket.display()
        ),
    )
    .expect("write the xdg config");

    let flag_dir = dir.join("elsewhere");
    std::fs::create_dir_all(&flag_dir).expect("create the flag config dir");
    let flag_socket = dir.join("flag-said.sock");
    let flag_config = flag_dir.join("necroproc.yaml");
    std::fs::write(
        &flag_config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            flag_socket.display()
        ),
    )
    .expect("write the flagged config");

    // The daemon boots from the FLAGGED file, binding the flagged socket.
    let mut command = spawn_daemon(&flag_config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&flag_socket));

    let output = run_cli(
        &dir,
        &["status", "--config", flag_config.to_str().expect("utf-8")],
    );
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("No processes configured"), "{stdout}");

    // The flag beat the XDG search: the xdg socket never appeared, and
    // no summon ran on the home-anchored default either.
    assert!(!xdg_socket.exists(), "the flag must bypass the xdg search");
    assert!(
        !dir.join(".necroproc").join("daemon.sock").exists(),
        "no default-socket summon happened"
    );
}

#[test]
fn a_missing_explicit_config_fails_fast_like_the_daemon() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-cli-flagbad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let missing = dir.join("nope.yaml");

    let started = Instant::now();
    let output = run_cli(
        &dir,
        &["status", "--config", missing.to_str().expect("utf-8")],
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("could not read config"), "{stderr}");
    assert!(
        stderr.contains(missing.to_str().expect("utf-8")),
        "the error names the flagged path: {stderr}"
    );
    // Daemon parity means failing at boot time, not after a summon
    // window: the refusal precedes any connect ritual.
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "the flag failed fast: {:?}",
        started.elapsed()
    );
    assert!(
        !dir.join(".necroproc").join("daemon.sock").exists(),
        "no daemon was summoned on the default socket"
    );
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

#[test]
fn the_cli_pin_walks_the_closure() {
    // Short dir prefix on purpose: these tests bind the HOME-anchored
    // default socket, and a UDS path fits 103 bytes — the macOS temp
    // base is 48 of them, so the longest name here leaves margin
    // (the `-e2e` prefixes of older tests run one byte from the cliff).
    let dir = std::env::temp_dir().join(format!("necroproc-cli-pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // One plain line per pinned root — the preset the pin RESOLVED to —
    // and the finish line. The POST awaited the whole gated raise, so
    // when the lines print, the closure is already standing.
    let output = run_cli(&dir, &["pin", "api"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.contains("* api pinned (production)"), "{stdout}");
    assert!(stdout.contains("1 process pinned"), "{stdout}");
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert_eq!(api["pinned"], true, "{api}");

    // The explicit preset beats the default: a swap onto the live root
    // (respawn + the abandoned dep cascades away).
    let output = run_cli(&dir, &["pin", "api", "--preset", "debug"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.contains("* api pinned (debug)"), "{stdout}");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    assert_eq!(
        summary(&processes(&socket), "api")["active_preset"],
        "debug",
        "the swap took"
    );
    wait_for_process(&socket, "postgres", |p| p["state"] == "banished");
}

#[test]
fn the_cli_unpin_severs_pins_and_the_closure_cascades() {
    let dir = std::env::temp_dir().join(format!("necroproc-cli-unpin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let output = run_cli(&dir, &["pin", "api"]);
    assert!(output.status.success(), "{:?}", output.status);
    wait_for_process(&socket, "api", |p| p["state"] == "alive");

    // The sever: one plain line per released pin + the finish line, and
    // the cascade takes the closure — root and solely-held dep fall.
    let output = run_cli(&dir, &["unpin", "api"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.contains("* api unpinned"), "{stdout}");
    assert!(stdout.contains("1 pin released"), "{stdout}");
    wait_for_process(&socket, "api", |p| p["state"] == "banished");
    wait_for_process(&socket, "postgres", |p| p["state"] == "banished");

    // Unpinning an unpinned name is a refusal: error line, exit 1.
    let output = run_cli(&dir, &["unpin", "api"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("api is not pinned"), "{stderr}");
}

#[test]
fn the_cli_restart_walks_again() {
    let dir = std::env::temp_dir().join(format!("necroproc-cli-restart-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n\nprocesses:\n  - name: doomed\n    cmd: {poltergeist}\n    args: [--stdout-text, short-life, --stdout-every, 100, --exit-after, 1]\n  - name: lonely\n    cmd: {poltergeist}\n    args: [--stdout-text, lonely-rune, --stdout-every, 500]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let output = run_cli(&dir, &["pin", "doomed"]);
    assert!(output.status.success(), "{:?}", output.status);
    wait_for_process(&socket, "doomed", |p| p["state"].is_object());
    // The corpse's pid: the server hides a crashed attempt's stale pid
    // (pid ⇒ Alive), so this is often `null` — and `null` never equals a
    // fresh attempt's pid, which is the point of the assertion.
    let corpse_pid = summary(&processes(&socket), "doomed")["pid"].clone();

    // The restart through the CLI: the line names the fresh attempt.
    let output = run_cli(&dir, &["restart", "doomed"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        stdout.contains("^ doomed restarted (attempt 2)"),
        "{stdout}"
    );

    wait_for_process(&socket, "doomed", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    let doomed = summary(&snapshot, "doomed");
    assert_ne!(doomed["pid"], corpse_pid, "a fresh child on the same slot");
    assert_eq!(doomed["restarts"], 1, "{doomed}");

    // Refusals keep the frozen conventions: an unknown name is a 404
    // — one error line and exit 1. (The birth law leaves no
    // never-started name to refuse: every configured process has
    // risen; a restart over a BANISHED name is the never-started
    // refusal, exercised below by unpinning lonely first.)
    let output = run_cli(&dir, &["restart", "ghost"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no such process: ghost"), "{stderr}");

    // Pin + unpin lonely (the birth law keeps it alive unpinned only
    // while a holder exists — lonely has none, so the unpin kills it).
    let output = run_cli(&dir, &["pin", "lonely"]);
    assert!(output.status.success(), "{output:?}");
    wait_for_process(&socket, "lonely", |p| p["state"] == "alive");
    let output = run_cli(&dir, &["unpin", "lonely"]);
    assert!(output.status.success(), "{output:?}");
    wait_for_process(&socket, "lonely", |p| p["state"] == "banished");

    let output = run_cli(&dir, &["restart", "lonely"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("lonely has never been started"),
        "the banished name is the never-started refusal: {stderr}"
    );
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

/// THE GEOMETRY LADDER, first half — the flags are the ladder's default
/// rung. Boot A: a bare config (no rows/cols) plus the launcher's flags
/// serves 17×100. Boot B: a config pinning `rows: 24` beats the flag ON
/// THAT FIELD ONLY — the columns still fall through to the flag's 100.
/// `env < YAML < --default-parser-* < 24×80`, per field.
#[test]
fn the_launchers_flags_fill_the_unconfigured_ladder() {
    let dir = std::env::temp_dir().join(format!("necroproc-parser-flags-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");

    // Boot A: nothing configured — the flags speak.
    let socket_a = dir.join("daemon-a.sock");
    let bare = dir.join("bare.yaml");
    std::fs::write(
        &bare,
        format!(
            "server:\n  socket: {}\n  scrollback: 1000\n\nprocesses: []\n",
            socket_a.display()
        ),
    )
    .expect("write the bare config");
    let mut command_a = spawn_daemon(&bare, &[]);
    command_a.args(["--default-parser-row", "17", "--default-parser-col", "100"]);
    let daemon_a = Daemon::spawn(&mut command_a);
    assert!(wait_for_socket(&socket_a), "the flagged daemon boots");

    let (_, body) = get(&socket_a, "/screen");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse the geometry");
    assert_eq!(geometry.rows, 17, "the launcher's row default");
    assert_eq!(geometry.cols, 100, "the launcher's col default");
    drop(daemon_a);

    // Boot B: `rows: 24` in the YAML outranks the flag on its own
    // field; the unclaimed columns still take the flag's 100.
    let socket_b = dir.join("daemon-b.sock");
    let half = dir.join("half.yaml");
    std::fs::write(
        &half,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  scrollback: 1000\n\nprocesses: []\n",
            socket_b.display()
        ),
    )
    .expect("write the half-pinned config");
    let mut command_b = spawn_daemon(&half, &[]);
    command_b.args(["--default-parser-row", "17", "--default-parser-col", "100"]);
    let daemon_b = Daemon::spawn(&mut command_b);
    assert!(wait_for_socket(&socket_b), "the second daemon boots");

    let (_, body) = get(&socket_b, "/screen");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse the geometry");
    assert_eq!(geometry.rows, 24, "the config's rows outrank the flag");
    assert_eq!(geometry.cols, 100, "unclaimed cols still take the flag");
    drop(daemon_b);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE GEOMETRY LADDER'S SECOND HALF — the auto-exec'er chain: the
/// client verb (`status`, auto-summoning on first use) runs under a
/// REAL 30×100 pty with no daemon up. The summoner scans ITS OWN
/// terminal, subtracts the window's 3-row chrome (borders +
/// footer — the fixed pane retired), and execs the daemon with the
/// flags; the daemon — whose fds are all redirected to the log — never
/// probes a thing, and serves 27×100.
#[test]
fn the_auto_execer_scans_its_terminal_into_the_flags() {
    let dir = std::env::temp_dir().join(format!("necroproc-autoexec-scan-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the bare config");

    let PtyRun {
        mut child,
        master,
        reader_thread,
        ..
    } = spawn_cli_pty(
        &dir,
        &[
            "status",
            "--config",
            config.to_str().expect("utf-8 config path"),
        ],
        30,
        100,
    );
    assert!(wait_for_socket(&socket), "the verb summons the daemon");

    let (_, body) = get(&socket, "/screen");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse the geometry");
    assert_eq!(
        geometry.rows, 26,
        "30 client rows minus the 4-row window chrome (rules, summary, footer)"
    );
    assert_eq!(geometry.cols, 100, "the client's width, as-is");

    // The summoned daemon is its own group leader (summon uses
    // process_group(0)) and its pid file lives under ITS home — the
    // test dir, not this process's real home.
    let pid_path = dir.join(".necroproc").join("daemon.pid");
    let pid: u32 = std::fs::read_to_string(&pid_path)
        .expect("the summoned daemon published its pid")
        .trim()
        .parse()
        .expect("the pid file holds a pid");
    necroproc::util::signal::signal_group(pid, libc::SIGINT);
    let deadline = Instant::now() + Duration::from_secs(10);
    while socket.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!socket.exists(), "the summoned daemon exited cleanly");

    child.wait().expect("reap the verb");
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The simplification guard: the daemon NO LONGER probes terminals.
/// Under a real 30×100 pty with no flags and no config, it serves the
/// hard 24×80 — a geometry rising from its own fds would mean the fd
/// jiggle crept back in; the scan is the auto-exec'er's job alone.
#[test]
fn a_bare_daemon_ignores_its_own_terminal() {
    let dir = std::env::temp_dir().join(format!("necroproc-bare-tty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the bare config");

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(
        &dir,
        &[
            "daemon",
            "--config",
            config.to_str().expect("utf-8 config path"),
        ],
        30,
        100,
    );
    assert!(
        wait_for_socket(&socket),
        "the bare daemon boots under the pty"
    );
    // The boot line states the FINAL resolved size — here the hard
    // floor, since no flag and no config spoke.
    wait_pty(&captured, 30, 100, &["24×80"]);

    let (_, body) = get(&socket, "/screen");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse the geometry");
    assert_eq!(geometry.rows, 24, "the hard floor, NOT the pty's 30");
    assert_eq!(geometry.cols, 80, "the hard floor, NOT the pty's 100");

    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.contains("200"), "the daemon shuts down: {status}");
    child.wait().expect("reap the daemon");
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The per-process seat, end to end: TWO raw claimants hold TWO
/// processes' seats at once (the map grants one holder PER process),
/// each echo gates on its own token+process (one grant never
/// authorizes another's resize), a resize on one process leaves the
/// other's stored truth byte-identical, mixed geometries stand
/// simultaneously (each child's SIGWINCH receipt names its own size), a
/// NEW summon inherits ITS OWN stored geometry (never the other
/// process's), and a release frees ONLY the named process's seat — the
/// other holder keeps holding.
#[test]
fn the_resize_seat_drives_the_children_and_a_new_summon_inherits() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-rseat-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_config(&dir, &socket);
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n  - name: monk\n    cmd: {poltergeist}\n    args: [--stdout-text, monk-rune, --stdout-every, 200]\n  - name: hermit\n    cmd: {poltergeist}\n    args: [--stdout-text, hermit-verse, --stdout-every, 200, --winsize-at-boot]\n",
            socket.display()
        ),
    )
    .expect("write the config");
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // THE CLAIMS: two claimants, two processes, TWO seats — the map
    // grants one holder PER process, and the grants echo their claims.
    let (holder_monk, monk_head, monk_frame) =
        open_sse_and_read_frame(&socket, "/sse/resize-seat?process=monk");
    assert!(
        monk_head.contains("200"),
        "monk's claim opens as an SSE stream: {monk_head}"
    );
    let grant: Value = serde_json::from_str(sse_data(&monk_frame)).expect("the grant parses");
    let monk_token = grant["token"].as_str().expect("monk's token").to_owned();
    assert_eq!(grant["process"].as_str(), Some("monk"));
    let (holder_hermit, hermit_head, hermit_frame) =
        open_sse_and_read_frame(&socket, "/sse/resize-seat?process=hermit");
    assert!(
        hermit_head.contains("200"),
        "hermit's claim wins BESIDE monk's — the seats coexist: {hermit_head}"
    );
    let grant: Value = serde_json::from_str(sse_data(&hermit_frame)).expect("the grant parses");
    let hermit_token = grant["token"].as_str().expect("hermit's token").to_owned();
    assert_eq!(grant["process"].as_str(), Some("hermit"));

    // A simultaneous second claimant for a HELD process is refused at
    // once, and the refusal names the held process.
    let (status, body) = get(&socket, "/sse/resize-seat?process=monk");
    assert!(status.contains("409"), "a held seat refuses: {status}");
    assert!(
        body.contains("the resize seat for monk is held"),
        "the refusal names the held process: {body}"
    );
    let (status, _) = get(&socket, "/sse/resize-seat?process=hermit");
    assert!(
        status.contains("409"),
        "hermit's seat is held too: {status}"
    );

    // A claim naming an unknown process is the frozen 404 grammar.
    let (status, body) = get(&socket, "/sse/resize-seat?process=ghost");
    assert!(
        status.contains("404"),
        "an unknown process refuses: {status}"
    );
    assert!(
        body.contains("no such process: ghost"),
        "the refusal is the unknown-name grammar: {body}"
    );

    // The echo gates on token AND process: a forged token refuses, and
    // MONK's grant does not authorize HERMIT's resize.
    let (status, body) = post_json(
        &socket,
        "/resize",
        r#"{"process":"monk","rows":30,"cols":100,"token":"a-forged-token"}"#,
    );
    assert!(status.contains("409"), "a forged token refuses: {status}");
    assert!(
        body.contains("does not match"),
        "the refusal names the gate: {body}"
    );
    let (status, body) = post_json(
        &socket,
        "/resize",
        &format!(
            r#"{{"process":"hermit","rows":30,"cols":100,"token":{}}}"#,
            serde_json::to_string(&monk_token).unwrap()
        ),
    );
    assert!(
        status.contains("409"),
        "a cross-process echo refuses — one grant is no other's key: {status} {body}"
    );
    assert!(
        body.contains("does not match"),
        "the refusal names the gate: {body}"
    );

    // The shape and the catalog gate behind the token: with the RIGHT
    // token, a resize whose shape lacks the process refuses, and a
    // resize naming an unknown process is the frozen 404. Neither moves
    // the world.
    let (status, body) = post_json(
        &socket,
        "/resize",
        &format!(
            r#"{{"rows":30,"cols":100,"token":{}}}"#,
            serde_json::to_string(&monk_token).unwrap()
        ),
    );
    assert!(
        !status.contains("200") && !status.contains("409"),
        "a process-less resize refuses: {status} {body}"
    );
    let (status, body) = post_json(
        &socket,
        "/resize",
        &format!(
            r#"{{"process":"ghost","rows":30,"cols":100,"token":{}}}"#,
            serde_json::to_string(&monk_token).unwrap()
        ),
    );
    assert!(
        status.contains("404"),
        "an unknown process refuses: {status}"
    );
    assert!(
        body.contains("no such process: ghost"),
        "the refusal is the unknown-name grammar: {body}"
    );

    // THE HOLDERS SPEAK: monk pins and summons (the walk takes a
    // moment), then monk's holder resizes. The resize waits out the
    // child's signal registration — an unhandled SIGWINCH defaults to
    // IGNORE, so a receipt fired in poltergeist's first microseconds
    // would be lost (a lost receipt, not a lost resize: the TIOCSWINSZ
    // already landed). A streamed rune proves the child is up; a breath
    // more and the handler is certain.
    let pinned = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(pinned.status.success(), "monk pins");
    wait_for_process(&socket, "monk", |row| row["state"] == "alive");
    wait_for_dump(&socket, "monk", "monk-rune");
    std::thread::sleep(Duration::from_millis(500));

    // MONK'S holder speaks for MONK: 30×100, the receipt naming monk.
    let (status, body) = post_json(
        &socket,
        "/resize",
        &format!(
            r#"{{"process":"monk","rows":30,"cols":100,"token":{}}}"#,
            serde_json::to_string(&monk_token).unwrap()
        ),
    );
    assert!(
        status.contains("200"),
        "monk's holder's resize lands: {status} {body}"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&body).expect("parse")["resized"],
        serde_json::json!(["monk"]),
        "the receipt narrows to the named process: {body}"
    );

    // The applied truth lands per process: monk's PTY grew (its
    // SIGWINCH receipt names the new size), hermit's stored truth did
    // NOT move — mixed geometries are representable.
    let dump = wait_for_dump(&socket, "monk", "winsize 30x100");
    assert!(
        dump.contains("resized to 30×100"),
        "the boundary rides monk's screen: {dump}"
    );
    let (_, body) = get(&socket, "/screen?process=monk");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse");
    assert_eq!(geometry.rows, 30, "monk's stored truth moved");
    assert_eq!(geometry.cols, 100);
    let (_, body) = get(&socket, "/screen?process=hermit");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse");
    assert_eq!(
        geometry.rows, 24,
        "hermit's stored truth is untouched by monk's resize"
    );
    assert_eq!(geometry.cols, 80);

    // THE INHERITANCE IS PER-PROCESS: hermit rises into ITS OWN stored
    // geometry (the boot seed), never monk's holder's truth.
    let pinned = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "hermit"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(pinned.status.success(), "hermit pins");
    wait_for_process(&socket, "hermit", |row| row["state"] == "alive");
    wait_for_dump(&socket, "hermit", "hermit-verse");
    std::thread::sleep(Duration::from_millis(500));
    let dump = wait_for_dump(&socket, "hermit", "winsize 24x80");
    assert!(
        dump.contains("winsize 24x80"),
        "hermit was BORN at its own stored geometry: {dump}"
    );

    // HERMIT's holder speaks for HERMIT: 34×120 — and the world now
    // stands at MIXED geometries, each child's receipt naming its own
    // size.
    let (status, body) = post_json(
        &socket,
        "/resize",
        &format!(
            r#"{{"process":"hermit","rows":34,"cols":120,"token":{}}}"#,
            serde_json::to_string(&hermit_token).unwrap()
        ),
    );
    assert!(
        status.contains("200"),
        "hermit's holder's resize lands: {status} {body}"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&body).expect("parse")["resized"],
        serde_json::json!(["hermit"]),
        "the receipt names hermit alone: {body}"
    );
    let dump = wait_for_dump(&socket, "hermit", "winsize 34x120");
    assert!(
        dump.contains("resized to 34×120"),
        "the boundary rides hermit's screen: {dump}"
    );
    let (_, body) = get(&socket, "/screen?process=monk");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse");
    assert_eq!(
        (geometry.rows, geometry.cols),
        (30, 100),
        "monk stands at 30×100"
    );
    let (_, body) = get(&socket, "/screen?process=hermit");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse");
    assert_eq!(
        (geometry.rows, geometry.cols),
        (34, 120),
        "hermit stands at 34×120 — mixed geometries, simultaneously"
    );

    // THE SILENT NO-OP: monk's holder re-speaks monk's OWN stored
    // geometry — the receipt answers an empty list and no new boundary
    // line appears (the write landed at the stored size; nothing
    // fired).
    let before = wait_for_dump(&socket, "monk", "monk-rune");
    let monk_boundaries = before.matches("resized to 30×100").count();
    let (status, body) = post_json(
        &socket,
        "/resize",
        &format!(
            r#"{{"process":"monk","rows":30,"cols":100,"token":{}}}"#,
            serde_json::to_string(&monk_token).unwrap()
        ),
    );
    assert!(
        status.contains("200"),
        "the unchanged write lands: {status}"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&body).expect("parse")["resized"],
        serde_json::json!([]),
        "the unchanged write answers an empty receipt: {body}"
    );
    let after = wait_for_dump(&socket, "monk", "monk-rune");
    assert_eq!(
        after.matches("resized to 30×100").count(),
        monk_boundaries,
        "the unchanged write fired nothing — no redundant epoch line"
    );

    // THE RELEASE IS SCOPED: monk's holder's stream drops (the
    // crash-shaped hard drop) and `resize_seat_freed` lands on the
    // lifecycle hub NAMING monk — while hermit's holder KEEPS holding
    // (hermit's seat still refuses).
    let mut events_stream = UnixStream::connect(&socket).expect("connect for events");
    events_stream
        .write_all(b"GET /sse/events HTTP/1.1\r\nHost: necroproc\r\n\r\n")
        .expect("write the events request");
    events_stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        events_stream
            .read_exact(&mut byte)
            .expect("events head byte");
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    assert!(
        String::from_utf8_lossy(&head).contains("200"),
        "the events stream opens"
    );
    // The liveness probe: unpin monk (its death is fine now; the
    // Unpinned receipt is the proof the pipe carries).
    let unpinned = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["unpin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the unpin verb");
    assert!(unpinned.status.success(), "monk unpins");
    let mut events_text = String::new();
    loop {
        events_text.push_str(&read_one_sse_frame(&mut events_stream));
        if events_text.contains("unpinned") {
            break;
        }
    }
    drop(holder_monk);
    // The freed must arrive on the open pipe — and it NAMES the dead
    // lease's process.
    let freed = loop {
        let frame = read_one_sse_frame(&mut events_stream);
        if frame.contains("resize_seat_freed") {
            break frame;
        }
        events_text.push_str(&frame);
    };
    assert!(
        freed.contains("monk"),
        "the freed event names whose lease died: {freed}"
    );

    // HERMIT's seat stands: hermit's holder still holds.
    let (status, _) = get(&socket, "/sse/resize-seat?process=hermit");
    assert!(
        status.contains("409"),
        "monk's release never moved hermit's seat: {status}"
    );

    // The seat is loose for MONK: the next claim wins instantly — and
    // the takeover reconciliation fires nothing (the raw claimant
    // speaks no takeover; the stored truth stands).
    let (holder2, _, frame2) = open_sse_and_read_frame(&socket, "/sse/resize-seat?process=monk");
    assert!(
        frame2.contains("granted"),
        "the freed seat re-grants: {frame2}"
    );
    drop(holder2);
    drop(holder_hermit);

    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.contains("200"), "the daemon shuts down: {status}");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(daemon.exited(), "the daemon reaped");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The CLI viewport: `tail` claims the seat when alone and speaks
/// its OWN geometry — with ZERO chrome rows (raw passthrough: the
/// child's screen IS the window, so 30 tail rows summon a 30-row
/// child, not the TUI's 26) — a SIGWINCH on tail's window re-speaks
/// the truth while following, and a second tail's claim lands nowhere
/// (the seat is taken; the world stands).
#[test]
fn tail_claims_the_seat_and_its_window_drives_the_children() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-tailseat-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_config(&dir, &socket);
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n  - name: monk\n    cmd: {poltergeist}\n    args: [--stdout-text, monk-rune, --stdout-every, 200, --winsize-at-boot]\n",
            socket.display()
        ),
    )
    .expect("write the config");
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // The child rises at the daemon's floor: born 24×80.
    let pinned = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(pinned.status.success(), "monk pins");
    wait_for_process(&socket, "monk", |row| row["state"] == "alive");
    wait_for_dump(&socket, "monk", "winsize 24x80");

    // tail follows on a 30×100 window: the grant posts the viewport's
    // truth VERBATIM (no chrome subtracted) and the child follows.
    let mut tail = spawn_cli_pty(&dir, &["tail", "monk"], 30, 100);
    let geometry = wait_for_screen(&socket, "monk", 30, 100);
    assert_eq!(geometry.rows, 30, "tail's window is monk's truth, verbatim");
    assert_eq!(geometry.cols, 100);
    let dump = wait_for_dump(&socket, "monk", "winsize 30x100");
    assert!(
        dump.contains("resized to 30×100"),
        "the resize speaks its boundary (the separator grammar, boot-line order): {dump}"
    );

    // A SIGWINCH on tail's window re-speaks while following.
    tail.master
        .resize(PtySize {
            rows: 34,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("resize tail's window");
    wait_for_dump(&socket, "monk", "winsize 34x120");
    let dump = wait_for_dump(&socket, "monk", "resized to 34×120");
    assert!(
        dump.contains("winsize 34x120"),
        "the SIGWINCH receipt still rides beside the boundary: {dump}"
    );
    wait_for_screen(&socket, "monk", 34, 120);
    drop(dump);

    // A second tail arrives at a held seat: refused silently — its
    // 26×60 viewport changes nothing.
    let tail2 = spawn_cli_pty(&dir, &["tail", "monk"], 26, 60);
    std::thread::sleep(Duration::from_millis(700));
    let geometry = wait_for_screen(&socket, "monk", 34, 120);
    assert_eq!(
        geometry.rows, 34,
        "the seatless tail's window lands nowhere"
    );
    assert_eq!(geometry.cols, 120);

    // tail1 exits: the seat frees — tail2's takeover speaks ITS window
    // (26×60, verbatim) with no resize at all — MONK's stored geometry
    // moves to the survivor's truth.
    tail.child.kill().expect("kill the first tail");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let (_, body) = get(&socket, "/screen?process=monk");
        let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse the geometry");
        if geometry.rows == 26 && geometry.cols == 60 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the survivor's takeover never spoke: {geometry:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(tail2);
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The http probe, black-box: the daemon GETs the URL and the check
/// gates on the STATUS. Poltergeist's responder answers 404 until
/// the flip file exists, then 200 — postgres executes `rising` with
/// `health: pending` through the whole pre-flip window (a broken
/// probe that answered 200 from boot would open the gate inside the
/// hold), and the gate opens only at the flip, never a probe sooner.
#[test]
fn an_http_check_gates_on_the_flip_not_the_first_probe() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-http-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 20_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PINS claim the pair — off-thread (the reply is the settled
    // arc). Poltergeist serves 404 (the flip file is absent) —
    // postgres executes but is not ready, and the probe keeps saying
    // so; api's walk gates through it.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });

    // The HOLD: through the pre-flip window the gate keeps api out
    // of `Alive` — the responder answers 404 the whole time, and a
    // probe that ignored the status would have opened the gate here.
    let hold = Instant::now();
    while Instant::now().duration_since(hold) < Duration::from_millis(600) {
        let snapshot = processes(&socket);
        let api = summary(&snapshot, "api");
        assert!(
            api["state"] != "alive",
            "the gate held through the pre-flip window: {api}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // THE FLIP: the file appears, the next probe sees 200, the latch
    // flips rising → alive (the answer IS readiness), the gate
    // opens, api walks.
    std::fs::write(&flip, b"ready").expect("create the flip file");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    pin.join().expect("the pin thread");
    api_pin.join().expect("the api pin thread");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The port probe, black-box: the daemon TCP-connects to the address
/// and the check gates on the CONNECT — poltergeist holds its bind
/// back 1000ms (`--tcp-bind-delay`), so the port refuses through
/// the whole pre-bind window (a broken probe that connected to
/// anything would open the gate inside the hold), and the gate
/// opens only once someone is listening, never a probe sooner.
#[test]
fn a_port_check_gates_on_the_bind_not_the_refusal() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-port-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let port: u16 = 21_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--tcp-bind-port, {port}, --tcp-bind-delay, 1000]\n    check:\n      port:\n        host: 127.0.0.1\n        port: {port}\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PINS claim the pair — off-thread (the reply is the settled
    // arc). postgres's pre-bind window is observable while its check
    // pends; api's walk gates on postgres through the whole window.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });

    // The pending phase: postgres executes but the port refuses —
    // nobody is listening for the probe to connect to.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });

    // The HOLD: through the pre-bind window the gate keeps api out
    // of `Alive` — every connect is refused, and a probe that
    // ignored the refusal would have opened the gate here.
    let hold = Instant::now();
    while Instant::now().duration_since(hold) < Duration::from_millis(600) {
        let snapshot = processes(&socket);
        let api = summary(&snapshot, "api");
        assert!(
            api["state"] != "alive",
            "the gate held through the refusal window: {api}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // The bind lands (~1s), the next connect succeeds, the latch
    // flips rising → alive (the connect IS readiness), the gate
    // opens, api walks.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    pin.join().expect("the pin thread");
    api_pin.join().expect("the api pin thread");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The continuous http check's second act — DEGRADED, end to end.
/// The 6.3 flip-file responder gets its frequency: the gate opens at
/// the flip (the latch is the ENTRY), the flip file is REMOVED (the
/// endpoint turns 404 mid-life), and the watch DEGRADES the process
/// — `degraded` + `health: failed` while THE PID STAYS PUT (a
/// degradation is not a death: same pid, same attempt) — then the
/// flip returns and the watch SELF-RECOVERS it (`alive` +
/// `health: healthy`, still the same attempt). No operator action
/// anywhere in the recovery.
#[test]
fn a_degraded_process_keeps_its_pid_and_self_recovers() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-degrade-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 22_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready")
        .expect("the flip starts PRESENT — the endpoint is born healthy");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The latch is the ENTRY: the flip is present, the first probe
    // passes, the gate-less root walks alive.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let alive_pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE SOUR TURN: the flip file vanishes, the endpoint answers
    // 404, the next watch-probe fails — degraded, with the fact
    // riding WITH the state.
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "degraded" && p["health"] == "failed"
    });

    // NOT A DEATH: the pid stays put, the attempt counter does not
    // move.
    let snapshot = processes(&socket);
    let degraded = summary(&snapshot, "postgres");
    assert_eq!(
        degraded["pid"], alive_pid,
        "a degraded child is the same live child: {degraded}"
    );
    assert_eq!(
        degraded["restarts"], 0,
        "a degradation starts no new attempt: {degraded}"
    );

    // THE SELF-RECOVERY: the flip returns, the next passing probe
    // carries BOTH facts home — no operator action.
    std::fs::write(&flip, b"ready").expect("restore the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    assert_eq!(
        summary(&processes(&socket), "postgres")["pid"],
        alive_pid,
        "the recovery keeps the child too"
    );

    // THE SPOKEN BOUNDARIES: each landed transition is a separator
    // line on the process's own screen and fan-out — `degraded`
    // where it soured, `recovered` where it came back, in that
    // order, below the child's last byte.
    let dump = wait_for_dump(&socket, "postgres", "recovered");
    let degraded_at = dump
        .find("· degraded ───")
        .expect("the degrade rides the separator grammar");
    let recovered_at = dump
        .rfind("· recovered ───")
        .expect("the recovery rides the separator grammar");
    assert!(
        degraded_at < recovered_at,
        "the degrade line lands before the recovery line: {dump:?}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The whitelist, end to end: restart from `Degraded` bounces IN
/// PLACE — the degraded claim walks the same restart path an `Alive`
/// claim does (same route, same rite), a fresh attempt latches, and
/// the process is alive again with the attempt counter moved.
#[test]
fn a_restart_bounces_a_degraded_process_in_place() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-degr-restart-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 23_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready").expect("the flip starts present");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");

    // Degraded: the flip gone, the watch sour.
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| p["state"] == "degraded");

    // THE RESTART FROM DEGRADED: the same verb, the same rite — the
    // degraded claim is whitelisted exactly like Alive's.
    let (head, _) = post_json(&socket, "/processes/postgres/restart", "{}");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");

    // The fresh attempt latches only when the endpoint is ready
    // again — restore the flip and the new attempt walks alive: the
    // bounce is IN PLACE (a new attempt, the same slot).
    std::fs::write(&flip, b"ready").expect("restore the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let snapshot = processes(&socket);
    let after = summary(&snapshot, "postgres");
    assert_eq!(
        after["restarts"], 1,
        "the bounce is a new attempt of the same process: {after}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The kill family from `Degraded`, end to end: unpinning a pin
/// whose root is degraded releases the closure and walks the same
/// kill ladder an `Alive` root's release does — signals, reaping,
/// banished — and the auto-raised dep is pruned with it.
#[test]
fn an_unpin_kills_a_degraded_root_and_prunes_the_closure() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-degr-unpin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 24_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready").expect("the flip starts present");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The closure walks: postgres (checked) then api, both alive.
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");

    // The DEP degrades mid-life.
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| p["state"] == "degraded");

    // Unpin from a degraded closure: the release fires the same
    // kill ladder (the whitelist law — Degraded behaves exactly
    // like Alive), and the prune takes the dep with the root.
    let (head, _) = post_json(&socket, "/unpin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "api", |p| p["state"] == "banished");
    wait_for_process(&socket, "postgres", |p| p["state"] == "banished");
    let snapshot = processes(&socket);
    let corpse = summary(&snapshot, "postgres");
    assert_eq!(
        corpse["health"], "none",
        "death retires the fact — degraded or not: {corpse}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The retire law, visible on the wire: a degraded attempt's kill
/// lands banished and STAYS banished — the watch retired at the
/// `Dying` move, so the endpoint's recovery afterwards cannot
/// resurrect the corpse (the recovery stroke is guarded; a dead
/// attempt is nobody's to flip).
#[test]
fn an_attempt_killed_mid_watch_stays_dead_when_the_endpoint_recovers() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-degr-retire-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 25_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready").expect("the flip starts present");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");

    // Degraded (the watch is live and failing), then the kill.
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| p["state"] == "degraded");
    let (head, _) = post_json(&socket, "/unpin", r#"{"names":["postgres"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "postgres", |p| p["state"] == "banished");
    assert_eq!(
        summary(&processes(&socket), "postgres")["health"],
        "none",
        "the dead attempt's fact retired with it"
    );

    // THE TRAP: the endpoint recovers AFTER the death. The watch is
    // gone — the corpse must not flicker back to life.
    std::fs::write(&flip, b"ready").expect("restore the flip");
    let hold = Instant::now();
    while Instant::now().duration_since(hold) < Duration::from_millis(800) {
        let snapshot = processes(&socket);
        let postgres = summary(&snapshot, "postgres");
        assert_eq!(
            postgres["state"], "banished",
            "a recovery stroke never resurrects a banished attempt: {postgres}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The gate over a DEGRADED dep: Degraded is non-terminal and not
/// healthy — a pending gate keeps waiting through the degradation
/// (no `LostDependency`, no abort), and when the dep SELF-RECOVERS
/// the gate opens on its own. The gate's predicate stays
/// HEALTHY = alive-and-latched; degraded is simply not that.
#[test]
fn a_degraded_dep_disturbs_nothing_and_self_recovers() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-degr-gate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 26_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE BIRTH LAW runs the arc: postgres latches at boot (the flip
    // file is present), api's birth gate opens, api rises — then the
    // flip file vanishes and the dep DEGRADES under the RUNNING api.
    std::fs::write(&flip, b"ready").expect("the flip starts present");
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    let api_pid = summary(&processes(&socket), "api")["pid"].clone();

    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| p["state"] == "degraded");

    // THE DEGRADED DEP DISTURBS NOTHING: api keeps running (same pid,
    // no restart, no herald) while postgres sits degraded.
    std::thread::sleep(Duration::from_millis(1200));
    let snapshot = processes(&socket);
    let api = summary(&snapshot, "api");
    assert_eq!(api["pid"], api_pid, "the running attempt is untouched");
    assert_eq!(
        summary(&snapshot, "postgres")["state"],
        "degraded",
        "the degraded dep stands: {api}"
    );

    // THE SELF-RECOVERY: the dep returns to alive + healthy on its own.
    std::fs::write(&flip, b"ready").expect("restore the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FLAP IN ANGER: the blackout flags' reason to exist. The http
/// endpoint blackouts 200ms of every 400ms (`--http-healthcheck-
/// blackout-every/-for`), the watch samples every 300ms — the
/// process FLAPS `alive → degraded → alive → degraded` on its own,
/// the pid never moving, the attempt counter never moving: periodic
/// flapping, not one transition, the whole point the latched checks
/// could never see.
#[test]
fn a_blackout_flap_flaps_degraded_and_alive_in_anger() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-flap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let port: u16 = 27_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-blackout-every, 400, --http-healthcheck-blackout-for, 200]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    // The latch: the first probe may land IN a blackout window (503)
    // — the latch retries until an out-window ask passes; alive
    // within a couple of cycles either way.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE FLAP: down-phase → degraded; up-phase → alive. Two full
    // cycles, observed.
    for cycle in 1..=2 {
        wait_for_process(&socket, "postgres", |p| p["state"] == "degraded");
        assert_eq!(
            summary(&processes(&socket), "postgres")["health"],
            "failed",
            "cycle {cycle}: the fact rides the flap"
        );
        wait_for_process(&socket, "postgres", |p| {
            p["state"] == "alive" && p["health"] == "healthy"
        });
        assert_eq!(
            summary(&processes(&socket), "postgres")["pid"],
            pid,
            "cycle {cycle}: the flap never moved the child"
        );
    }
    assert_eq!(
        summary(&processes(&socket), "postgres")["restarts"],
        0,
        "two flaps, zero new attempts"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DUAL ROLE, end to end: the check's `timeout` is the verdict
/// window during the latch AND the per-probe bound in the watch.
/// The stall pair latches INSTANTLY (the endpoint is fast at boot —
/// the 500ms window never endangered), then the slow-flip file
/// appears and every request thinks 800ms — longer than the 500ms
/// bound — so every watch-probe TIMES OUT: a probe that exceeds the
/// bound is a failed probe, and a failed probe DEGRADES. Removing
/// the stall self-recovers it through the same path.
#[test]
fn a_stalled_responder_degrades_through_the_probe_timeout() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-degr-stall-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let slow = dir.join("slow-me");
    let port: u16 = 28_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-slow-flip, {slow}, --http-healthcheck-slow-ms, 800]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        timeout: \"500ms\"\n        frequency: \"200ms\"\n",
            socket.display(),
            slow = slow.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The latch rides the INSTANT answers (the stall file is
    // absent): alive at once, the 500ms window untroubled.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE STALL: every request now thinks 800ms > the 500ms bound —
    // the timeout IS the failed probe.
    std::fs::write(&slow, b"stall").expect("plant the stall");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "degraded" && p["health"] == "failed"
    });
    assert_eq!(
        summary(&processes(&socket), "postgres")["pid"],
        pid,
        "the stall degrades, it never kills: the child stays put"
    );

    // THE STALL LIFTED: the answers come back instant, the probes
    // pass, the watch self-recovers through the same path.
    std::fs::remove_file(&slow).expect("lift the stall");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The uds probe, black-box: the daemon Unix-stream-connects to the
/// path and the check gates on the CONNECT, never a stat — the
/// exists-but-deaf trap is planted BEFORE the daemon starts (a plain
/// file wearing the socket's name), so the path exists from the
/// first probe (a stat-based broken probe would open the gate
/// immediately), and poltergeist holds its bind back 1000ms
/// (`--uds-bind-delay`, clearing the planted file AT the bind), so
/// the gate opens only once the path accepts a connect, never a
/// probe sooner.
/// The continuous PORT check's second act — the 6.4 listener's
/// flap, driven by the blackout pair. The gate opens at the bind
/// (the latch is the entry), the listener DROPS mid-life (the
/// window's law: connects refuse — the only flap a connect probe
/// can see), and the watch DEGRADES the process while the child
/// lives (`degraded` + `health: failed`, THE PID STAYS PUT — not a
/// death) — then the re-bind and the next passing connect
/// SELF-RECOVER it (`alive` + `healthy`, same pid). Each landed
/// transition rides the separator grammar into the dump: `degraded`
/// where it soured, `recovered` where it came back.
#[test]
fn a_degraded_port_child_keeps_its_pid_and_self_recovers() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-port-degrade-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let port: u16 = 29_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--tcp-bind-port, {port}, --tcp-bind-blackout-every, 1500, --tcp-bind-blackout-for, 600]\n    check:\n      port:\n        host: 127.0.0.1\n        port: {port}\n        frequency: \"300ms\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    // The latch: the bind is immediate (the birth grace serves the
    // first cycle), the first connect lands, the gate opens.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE LISTENER DROPS: inside the first window (t=1500ms) the
    // connects refuse — a refused connect is a failed probe, and a
    // failed probe DEGRADES: the state and the fact move in the
    // same stroke while the child stays put.
    wait_for_process(&socket, "postgres", |p| p["state"] == "degraded");
    let snapshot = processes(&socket);
    let degraded = summary(&snapshot, "postgres");
    assert_eq!(
        degraded["health"], "failed",
        "the twin stroke: degraded carries failed with it"
    );
    assert_eq!(
        degraded["pid"], pid,
        "the listener's flap never moved the child"
    );

    // THE RE-BIND: at the window's end the listener returns, the
    // next passing connect carries BOTH facts home — self-recovery,
    // no operator action.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    assert_eq!(
        summary(&processes(&socket), "postgres")["pid"],
        pid,
        "the recovery keeps the child too"
    );

    // THE SPOKEN BOUNDARIES: each landed transition is a separator
    // line on the process's own screen and fan-out — `degraded`
    // where it soured, `recovered` where it came back, in that
    // order, below the child's last byte.
    let dump = wait_for_dump(&socket, "postgres", "recovered");
    let degraded_at = dump
        .find("· degraded ───")
        .expect("the degrade rides the separator grammar");
    let recovered_at = dump
        .rfind("· recovered ───")
        .expect("the recovery rides the separator grammar");
    assert!(
        degraded_at < recovered_at,
        "the degrade line lands before the recovery line: {dump:?}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE RESTART FROM DEGRADED, through the port check: while the
/// listener is down (degraded), the restart verb bounces the child —
/// the degraded claim is whitelisted exactly like `Alive`'s, the old
/// attempt dies, the new attempt re-evaluates from scratch (its
/// latch waits through the rest of the window), and the re-bind
/// hands the fresh attempt its latch: the bounce is IN PLACE (a new
/// child, the same slot). The kill half of the rite rides here too —
/// the restart's first act is killing the degraded child, and the
/// old watch retires at the `Dying` move without a fight.
#[test]
fn a_restart_bounces_a_degraded_port_child_in_place() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-port-restart-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let port: u16 = 30_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--tcp-bind-port, {port}, --tcp-bind-blackout-every, 1500, --tcp-bind-blackout-for, 900]\n    check:\n      port:\n        host: 127.0.0.1\n        port: {port}\n        frequency: \"300ms\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    // The latch at the bind, then the window degrades it.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let old_pid = summary(&processes(&socket), "postgres")["pid"].clone();
    wait_for_process(&socket, "postgres", |p| p["state"] == "degraded");

    // THE RESTART FROM DEGRADED: the same verb, the same rite — the
    // degraded claim is whitelisted exactly like Alive's. POSTed
    // INSIDE the window: the new attempt's latch waits through the
    // remaining blackout, the re-bind opens the gate.
    let (head, _) = post_json(&socket, "/processes/postgres/restart", "{}");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");

    // The fresh attempt latches once the listener is back — the
    // bounce is IN PLACE (a new child, the same slot).
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let snapshot = processes(&socket);
    let after = summary(&snapshot, "postgres");
    assert_eq!(
        after["restarts"], 1,
        "the bounce is a new attempt of the same process: {after}"
    );
    assert_ne!(
        after["pid"], old_pid,
        "the bounce raised a new child: {after}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The continuous UDS check's second act, flavor one — THE
/// EXISTS-BUT-DEAF TRAP DEGRADES. The blackout window drops the
/// listener mid-life and (the Unix law) the socket FILE STAYS: the
/// path exists, nothing is listening, and every connect refuses.
/// The LATCH would keep the check pending here (the child may
/// merely be slow to bind) — but the WATCH is stricter: a failed
/// probe DEGRADES. Asserted exactly: at the degraded sighting the
/// path STILL EXISTS (flavor pinned — this is deafness, not an
/// unlink). The re-bind clears the stale file and the next passing
/// connect self-recovers; the pid never moves; the dump speaks both
/// separator lines in order.
#[test]
fn a_degraded_uds_child_keeps_its_pid_and_self_recovers() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-uds-degrade-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let sock_path = dir.join("postgres.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--uds-bind-socket, {}, --uds-bind-blackout-every, 1500, --uds-bind-blackout-for, 600]\n    check:\n      uds:\n        path: {}\n        frequency: \"300ms\"\n",
            socket.display(),
            sock_path.display(),
            sock_path.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    // The latch: the bind is immediate (the birth grace serves the
    // first cycle), the first connect lands, the gate opens.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE LISTENER DROPS: inside the first window (t=1500ms) the
    // connects refuse — the file STAYS (the deaf trap), and the
    // watch's stricter law degrades the attempt where the latch
    // would have stayed pending. The child stays put.
    wait_for_process(&socket, "postgres", |p| p["state"] == "degraded");
    assert!(
        sock_path.exists(),
        "THE FLAVOR PIN: the path still exists — this is the \
         exists-but-deaf trap, not an unlink"
    );
    let snapshot = processes(&socket);
    let degraded = summary(&snapshot, "postgres");
    assert_eq!(
        degraded["health"], "failed",
        "the twin stroke: degraded carries failed with it"
    );
    assert_eq!(
        degraded["pid"], pid,
        "the listener's flap never moved the child"
    );

    // THE RE-BIND: at the window's end the stale file is cleared,
    // the listener returns, the next passing connect carries BOTH
    // facts home — self-recovery, no operator action.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    assert_eq!(
        summary(&processes(&socket), "postgres")["pid"],
        pid,
        "the recovery keeps the child too"
    );

    // THE SPOKEN BOUNDARIES: each landed transition rides the
    // separator grammar into the dump, in order.
    let dump = wait_for_dump(&socket, "postgres", "recovered");
    let degraded_at = dump
        .find("· degraded ───")
        .expect("the degrade rides the separator grammar");
    let recovered_at = dump
        .rfind("· recovered ───")
        .expect("the recovery rides the separator grammar");
    assert!(
        degraded_at < recovered_at,
        "the degrade line lands before the recovery line: {dump:?}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The continuous UDS check's second act, flavor two — THE PLAIN
/// UNLINK DEGRADES. The socket file is removed mid-life while the
/// child's listener is still held (between windows: the first
/// window opens at t=2000, the unlink lands long before): every
/// connect gets ENOENT, the watch degrades the live child. Asserted
/// exactly: at the degraded sighting the path is GONE (flavor
/// pinned — this is an unlink, not the deaf trap). The child's own
/// re-bind at the next window's end recovers it. One law, two
/// flavors: the continuous rule is stricter than the latch rule.
#[test]
fn an_unlinked_socket_degrades_and_the_rebind_recovers() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-uds-unlink-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let sock_path = dir.join("postgres.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--uds-bind-socket, {}, --uds-bind-blackout-every, 2000, --uds-bind-blackout-for, 500]\n    check:\n      uds:\n        path: {}\n        frequency: \"300ms\"\n",
            socket.display(),
            sock_path.display(),
            sock_path.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    // The latch at the bind (t≈250ms — well before the first window
    // at t=2000: the birth grace serves).
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE UNLINK: the file vanishes while the listener is held and
    // NO window is open — only the missing path can explain the
    // next refusal.
    std::fs::remove_file(&sock_path).expect("the unlink lands");
    wait_for_process(&socket, "postgres", |p| p["state"] == "degraded");
    assert!(
        !sock_path.exists(),
        "THE FLAVOR PIN: the path is gone — this is the unlink, \
         not the deaf trap"
    );
    let snapshot = processes(&socket);
    let degraded = summary(&snapshot, "postgres");
    assert_eq!(
        degraded["health"], "failed",
        "the twin stroke: degraded carries failed with it"
    );
    assert_eq!(degraded["pid"], pid, "the unlink never moved the child");

    // THE RE-BIND: at the window's end (t=2000) the listener drops
    // (already deaf) and rebinds at t=2500 — the file returns, the
    // next connect carries BOTH facts home.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    assert_eq!(
        summary(&processes(&socket), "postgres")["pid"],
        pid,
        "the recovery keeps the child too"
    );

    // THE SPOKEN BOUNDARIES, both flavors: the unlink's degrade and
    // the re-bind's recovery each ride the separator grammar.
    let dump = wait_for_dump(&socket, "postgres", "recovered");
    let degraded_at = dump
        .find("· degraded ───")
        .expect("the degrade rides the separator grammar");
    let recovered_at = dump
        .rfind("· recovered ───")
        .expect("the recovery rides the separator grammar");
    assert!(
        degraded_at < recovered_at,
        "the degrade line lands before the recovery line: {dump:?}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn a_uds_check_gates_on_the_bind_not_the_deaf_path() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-uds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let sock_path = dir.join("postgres.sock");
    // THE TRAP: a plain file at the socket's path — it exists from
    // the start, nothing listens on it.
    std::fs::write(&sock_path, b"not a socket").expect("plant the deaf file");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--uds-bind-socket, {}, --uds-bind-delay, 1000]\n    check:\n      uds:\n        path: {}\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display(),
            sock_path.display(),
            sock_path.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PINS claim the pair — off-thread (the reply is the settled
    // arc). The raise executes and the path EXISTS (the planted file)
    // — yet the check stays pending; api's walk gates through it.
    let pin_socket = socket.clone();
    let pin = std::thread::spawn(move || {
        let _ = post_json(&pin_socket, "/pin", r#"{"names":["postgres"]}"#);
    });
    let api_socket = socket.clone();
    let api_pin = std::thread::spawn(move || {
        let _ = post_json(&api_socket, "/pin", r#"{"names":["api"]}"#);
    });
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "rising" && p["health"] == "pending"
    });

    // The HOLD: through the pre-bind window the birth gate keeps api
    // out of `Alive` EVEN THOUGH the path exists the whole time —
    // existence alone never opens a gate; the connect is the
    // evidence.
    let hold = Instant::now();
    while Instant::now().duration_since(hold) < Duration::from_millis(600) {
        let snapshot = processes(&socket);
        let api = summary(&snapshot, "api");
        assert!(
            api["state"] != "alive",
            "the gate held through the deaf-path window: {api}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // The bind lands (~1s, the planted file cleared), the next
    // connect succeeds, the latch flips rising → alive (the connect
    // IS readiness), the gate opens, api walks.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    pin.join().expect("the pin thread");
    api_pin.join().expect("the api pin thread");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The settle ritual's tail, end to end: the shutdown dumps every
/// SUMMONED process's screen to its `snapshot_file` — the file is
/// atomically complete (the printed history is in it, the sacrificial
/// tmp consumed by the rename) and ENDING STAMPED (the dump separator
/// is the capture's last line, the screen's last word before the
/// daemon exits). A RELATIVE snapshot path resolves against the config
/// dir; an ABSOLUTE one passes through untouched; a configured but
/// NEVER-SUMMONED process writes nothing (no fabricated history).
#[test]
fn a_shutdown_dumps_each_summoned_screen_to_its_snapshot_file() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-snapshot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    let absolute = dir.join("elsewhere").join("api.snapshot");
    std::fs::create_dir_all(absolute.parent().expect("the parent")).expect("the abs dir");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, the-database-is-up, --stdout-every, 200]\n    snapshot_file: postgres.snapshot\n  - name: api\n    cmd: {poltergeist}\n    args: [--stdout-text, the-api-is-up, --stdout-every, 200]\n    snapshot_file: {}\n  - name: ghost\n    cmd: {poltergeist}\n    args: [--stdout-text, never-seen]\n    snapshot_file: ghost.snapshot\n",
            socket.display(),
            absolute.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE LAZY LAW: nothing runs until a verb says so — the pins claim
    // the PAIR only, and the walks raise them. Ghost is never
    // summoned: it prints its never-seen verse for no one.
    pin_and_wait(&socket, &["api", "postgres"]);
    wait_for_dump(&socket, "postgres", "the-database-is-up");
    wait_for_dump(&socket, "api", "the-api-is-up");

    // THE SHUTDOWN: the reply leaves only after the dump — the settle
    // ritual's tail sits between the kill ladders and the goodbye.
    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");

    // THE RELATIVE PATH: beside the config, the whole life, stamped.
    let relative = dir.join("postgres.snapshot");
    let content = std::fs::read_to_string(&relative).expect("the relative snapshot exists");
    assert!(
        content.contains("the-database-is-up"),
        "the child's printed history is in the file: {content:?}"
    );
    assert!(
        content.contains("· default · dumped to snapshot ───"),
        "the dump edge speaks the separator grammar, preset named: {content:?}"
    );
    // THE STAMP IS SELF-STYLED: the dim header is the stamp's OWN
    // bytes, not a diff-continuation of the banner before it — the
    // capture only emits SGR at attribute transitions, so an
    // inherited dim would leave the file's last line headerless and
    // the next boot's suffix replay would read the boundary bright.
    let stamp_at = content
        .rfind("\x1b[2m─── ")
        .expect("the stamp carries its own dim bytes");
    assert!(
        content[stamp_at..].contains("dumped to snapshot"),
        "the dim-styled line IS the stamp: {content:?}"
    );
    // IN THE FLOW: the stamp rode the parser like any banner — the
    // row right after the screen's last content. The viewport's
    // emptiness TRAILS it; no padding run precedes it.
    assert!(
        !content[..stamp_at].contains("\r\n\r\n"),
        "no padding before the stamp — it lands in the flow: {content:?}"
    );
    assert!(
        content[stamp_at..].contains("\r\n\r\n"),
        "the viewport's emptiness trails the stamp"
    );
    // THE ATOMIC TAIL: the separator is the last VISIBLE line, and
    // the sacrificial tmp was consumed by the rename. (The stamp's
    // own SGR runs and the capture's cursor-restore are invisible by
    // definition; the stamp is the last line carrying text.)
    let last_text = content
        .lines()
        .rev()
        .map(visible_text)
        .find(|line| !line.trim().is_empty())
        .expect("the file ends with text");
    assert!(
        last_text.contains("dumped to snapshot"),
        "the stamp is the file's last word: {last_text:?}"
    );
    assert!(
        !dir.join(".postgres.snapshot.tmp").exists(),
        "the rename consumed the tmp — the file is atomically complete"
    );

    // THE ABSOLUTE PATH: passes through untouched, same law.
    let content = std::fs::read_to_string(&absolute).expect("the absolute snapshot exists");
    assert!(
        content.contains("the-api-is-up") && content.contains("· default · dumped to snapshot ───"),
        "the absolute snapshot is complete and stamped: {content:?}"
    );

    // GHOST WROTE NOTHING: never summoned, never dumped — no
    // fabricated history (the lazy law's third leg).
    assert!(
        !dir.join("ghost.snapshot").exists(),
        "a never-summoned process writes no snapshot"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CONTINUITY SEAM, end to end: a snapshot-configured process's
/// screen survives the DAEMON's own restart. Life 1 prints and dumps at
/// shutdown; life 2 boots with the previous life ALREADY on the screen —
/// `dumped to snapshot` and then `restored from snapshot`, the previous
/// life reading as everything-before-the-line — while the process stays
/// IDLE with fresh counters (a restore brings back SCREEN CONTENT
/// only: no pin,
/// no attempts). The pin's spawn separator continues BELOW the restored
/// content. Life 3 proves the stack accumulates honestly: two dumped
/// separators, two restored separators, ordered.
#[test]
fn a_restored_screen_spans_daemon_restarts_and_the_separators_stack() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-restore-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, the-database-is-up, --stdout-every, 200]\n    snapshot_file: postgres.snapshot\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    // LIFE 1: print, shutdown — the dump lands at the settle tail.
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_dump(&socket, "postgres", "the-database-is-up");
    let _ = post_json(&socket, "/shutdown", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "life 1 never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(daemon);

    // LIFE 2 — THE SCREEN-ONLY RESTORE: the restored history is on the
    // screen, stamped on both sides of the seam, and THE PIN raises the
    // process against it. The counters stay fresh — this daemon's
    // attempts are its own.
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    assert_eq!(
        summary(&processes(&socket), "postgres")["restarts"],
        0,
        "a restore brings back the SCREEN only — this daemon's attempts are its own"
    );
    let dump = wait_for_dump(&socket, "postgres", "restored from snapshot");
    assert!(
        dump.contains("the-database-is-up"),
        "the previous life is on the fresh screen: {dump:?}"
    );
    let dumped_at = dump
        .find("· dumped to snapshot ───")
        .expect("life 1's dump stamp rode the file");
    let restored_at = dump
        .rfind("· restored from snapshot ───")
        .expect("the restore edge speaks at boot");
    assert!(
        dumped_at < restored_at,
        "the previous life reads as everything-before-the-line: {dump:?}"
    );

    // The spawn separator continues BELOW the restored content — one
    // continuous screen, two lives.
    let dump = wait_for_dump(&socket, "postgres", "spawn #1 (spawn)");
    let spawn_at = dump
        .rfind("· spawn #1 (spawn) ───")
        .expect("the fresh attempt's raise separator");
    assert!(
        restored_at < spawn_at,
        "the new life continues below the restored one: {dump:?}"
    );
    let _ = post_json(&socket, "/shutdown", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "life 2 never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(daemon);

    // LIFE 3 — THE STACK: two lives in one file, two dumped and two
    // restored separators, ordered honestly.
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let dump = wait_for_dump(&socket, "postgres", "restored from snapshot");
    // THE PIN raises the restored process.
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head}");
    assert_eq!(
        dump.matches("· dumped to snapshot ───").count(),
        2,
        "two lives, two dump stamps: {dump:?}"
    );
    assert_eq!(
        dump.matches("· restored from snapshot ───").count(),
        2,
        "two boots, two restore edges: {dump:?}"
    );
    let d2_at = dump
        .rfind("· dumped to snapshot ───")
        .expect("life 2's dump stamp");
    let r2_at = dump
        .rfind("· restored from snapshot ───")
        .expect("life 3's restore edge");
    assert!(
        dumped_at < restored_at && restored_at < d2_at && d2_at < r2_at,
        "the seam stacks honestly across the cycles: {dump:?}"
    );
    // The counters are still THIS daemon's (fresh).
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    assert_eq!(
        summary(&processes(&socket), "postgres")["restarts"],
        0,
        "still fresh counters"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FAILURE POSTURE, end to end: a file at `snapshot_file` that
/// carries no dump separator is not ours — warned and skipped, the
/// daemon boots fresh and fully functional: no restore edge, the
/// foreign bytes never render, the process pins and runs normally.
#[test]
fn a_foreign_snapshot_file_boots_fresh_and_never_bricks_the_daemon() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-restore-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    let snapshot = dir.join("postgres.snapshot");
    std::fs::write(&snapshot, b"hello world, not a snapshot at all")
        .expect("plant the foreign file");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, the-database-is-up, --stdout-every, 200]\n    snapshot_file: postgres.snapshot\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(
        wait_for_socket(&socket),
        "the foreign file never blocks the boot"
    );

    // Fresh screen: no restore edge, no foreign garbage. (The screen
    // exists from t=0 — no wait needed; nothing runs until pinned.)
    let (_, dump) = get(&socket, "/processes/postgres/output");
    assert!(
        !dump.contains("restored from snapshot"),
        "a foreign file speaks no restore edge: {dump:?}"
    );
    assert!(
        !dump.contains("hello world"),
        "the foreign bytes never render: {dump:?}"
    );

    // Fully functional: the pin walks, the child lives.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_dump(&socket, "postgres", "the-database-is-up");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE INLINE EXPANSION, end to end: the config's `$VAR` forms become
/// exec vocabulary at spawn time. `cwd: $BASE/dir` seats the child in
/// the RESOLVED directory (its own `cwd` receipt reads the anchored
/// path), `env_file: $CONF/app.env` loads the file at the EXPANDED
/// path (its contribution reaches the child env but could never have
/// fed its own path), and the WIRE speaks the raw config vocabulary —
/// the summary's `cwd` is the `$VAR` form, untouched.
#[test]
fn an_expanded_cwd_and_env_file_land_in_the_child() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-expand-{}", std::process::id()));
    let base = dir.join("base");
    std::fs::create_dir_all(base.join("dir")).expect("create the resolved cwd");
    std::fs::create_dir_all(dir.join("conf")).expect("create the conf dir");
    std::fs::write(dir.join("conf/app.env"), "FROM_FILE=file-loaded\n")
        .expect("write the env file");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: expanded\n    cmd: {poltergeist}\n    args:\n      - --print-cwd\n      - --print-env\n      - --stdout-text\n      - heartbeating\n      - --stdout-every\n      - \"200\"\n    cwd: $BASE/dir\n    env:\n      BASE: {}\n    env_file: $CONF/app.env\n",
            socket.display(),
            base.display()
        ),
    )
    .expect("write the temp config");
    let conf_dir_string = dir.join("conf").display().to_string();

    // THE SEQUENTIAL LAW, demonstrated: the process env_file PATH
    // expands BEFORE the process env map joins, so its `$CONF` rides
    // the DAEMON env (spawn_daemon's overrides); `cwd` expands LAST,
    // after every layer, so its `$BASE` may stay process-level.
    let mut command = spawn_daemon(&config, &[("CONF", &conf_dir_string)]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE WIRE SPEAKS RAW: the summary carries the config's `$VAR`
    // form, not the resolved strings — the expansion is exec-time, the
    // display is config-time.
    let snapshot = processes(&socket);
    let summary = summary(&snapshot, "expanded");
    assert_eq!(
        summary["cwd"], "$BASE/dir",
        "the wire speaks the config's vocabulary: {}",
        summary["cwd"]
    );

    let _ = post_json(&socket, "/pin", r#"{"names":["expanded"]}"#);
    wait_for_process(&socket, "expanded", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "expanded", "heartbeating");

    // THE RESOLVED CWD: the child's own receipt reads the anchored path
    // (canonicalized — macOS answers current_dir with /private/var).
    let resolved = std::fs::canonicalize(base.join("dir")).expect("the resolved cwd exists");
    assert!(
        dump.contains(&format!("cwd {}", resolved.display())),
        "the child sits in the expanded cwd: {dump:?}"
    );
    // THE EXPANDED ENV FILE: its contents reached the child env.
    assert!(
        dump.contains("FROM_FILE=file-loaded"),
        "the file at the expanded path loaded: {dump:?}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FAIL-FAST REFUSAL, end to end: an undefined `$VAR` in a launcher
/// field refuses THE ATTEMPT with the variable named — and the refusal
/// SPEAKS ON THE WIRE (the pin's error body names it, the daemon's log
/// names the pattern as written). The pin walk rolls the never-alive
/// node back to `banished` (a spawn-failed attempt never lived:
/// `restarts` stays 0), the daemon itself stays fully functional — the
/// healthy neighbor pins and lives — and a re-pin re-runs the expansion
/// and refuses again: no cached half-truths.
#[test]
fn a_missing_variable_refuses_the_attempt_and_the_daemon_stays_up() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-missing-var-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: refused\n    cmd: {poltergeist}\n    args: [--stdout-text, never-lands]\n    cwd: $NECRO9_MISSING_VAR/dir\n  - name: healthy\n    cmd: {poltergeist}\n    args: [--stdout-text, still-fine, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PIN fails fast (off-thread — the reply is the settled arc;
    // the corpse on record, restarts 0): the verdict speaks on the
    // wire, the detail rides the daemon's log (asserted at the tail,
    // after the exit).
    let refused_socket = socket.clone();
    let refused_pin = std::thread::spawn(move || {
        let _ = post_json(&refused_socket, "/pin", r#"{"names":["refused"]}"#);
    });
    wait_for_process(&socket, "refused", |p| {
        p["state"].get("crashed") == Some(&serde_json::json!("spawn_failed"))
    });
    refused_pin.join().expect("the refused pin thread");
    let snapshot = processes(&socket);
    let refused = summary(&snapshot, "refused");
    assert_eq!(
        refused["restarts"], 0,
        "a spawn-failed attempt never lived: {refused}"
    );

    // THE DAEMON STAYS UP: the healthy neighbor pins and lives.
    let _ = post_json(&socket, "/pin", r#"{"names":["healthy"]}"#);
    wait_for_process(&socket, "healthy", |p| p["state"] == "alive");
    wait_for_dump(&socket, "healthy", "still-fine");

    // THE RESTART RE-RUNS THE EXPANSION (env resolution is spawn-time):
    // still undefined, still a corpse — the refusal table's spawn row
    // is the walk's own verdict on the wire.
    let _ = post_json(&socket, "/processes/refused/restart", "");
    wait_for_process(&socket, "refused", |p| {
        p["state"].get("crashed") == Some(&serde_json::json!("spawn_failed"))
    });

    // The pattern is named as written in the daemon's own narration.
    let _ = post_json(&socket, "/shutdown", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "the daemon never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut stderr = daemon.stderr();
    let mut stdout = daemon.stdout();
    let mut log = Vec::new();
    std::io::Read::read_to_end(&mut stderr, &mut log).expect("read the daemon log");
    std::io::Read::read_to_end(&mut stdout, &mut log).expect("read the daemon log");
    let log = String::from_utf8_lossy(&log).into_owned();
    assert!(
        log.contains("NECRO9_MISSING_VAR is not set"),
        "the refusal names the variable in the log: {log}"
    );
    assert!(
        log.contains("$NECRO9_MISSING_VAR/dir"),
        "the pattern is spoken as written: {log}"
    );

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE PRESET'S OWN ENV FEEDS ITS OWN FIELDS, end to end: a preset whose `env` defines the variable its own args
/// reference resolves it at spawn — the child receives the RESOLVED
/// text. The preset `env_file` sits beneath the map: its contents feed
/// too, and the map outranks them on the shared key. The map's own
/// values chain SEQUENTIALLY in declaration order (ABC → DEF → GHI).
/// The wire still speaks the raw `$VAR` forms.
#[test]
fn a_preset_env_feeds_its_own_instruction() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-preset-env-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(
        dir.join("dev.env"),
        "PRESET_FROM_FILE=file-loaded\nPRESET_SHARED=from-file\n",
    )
    .expect("write the preset env file");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: development\n    presets:\n      - name: dev\n        cmd: {poltergeist}\n        args:\n          - --stdout-text\n          - \"$PRESET_RESPONSE :: $PRESET_FROM_FILE :: $PRESET_SHARED :: $PRESET_GHI\"\n          - --stdout-every\n          - \"200\"\n        env_file: ./dev.env\n        env:\n          PRESET_RESPONSE: \"GET /v1/wraiths 200\"\n          PRESET_SHARED: from-preset-map\n          PRESET_ABC: \"123\"\n          PRESET_DEF: \"$PRESET_ABC/456\"\n          PRESET_GHI: \"$PRESET_DEF/789\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The pin selects the only preset; the child's line proves the
    // layered resolution.
    let _ = post_json(&socket, "/pin", r#"{"names":["development"]}"#);
    wait_for_process(&socket, "development", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "development", "GET /v1/wraiths 200");
    // The preset env map fed its own arg; the preset file loaded beneath
    // it; the map outranks the file on the shared key; and the map's
    // own values chained SEQUENTIALLY (ABC → DEF → GHI).
    assert!(
        dump.contains("GET /v1/wraiths 200 :: file-loaded :: from-preset-map :: 123/456/789"),
        "the layered + sequential expansion resolved in order: {dump:?}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE HOOK CONTRACT: a flagged
/// `pre_spawn` hook's stdout is the env bequest — parsed as env lines,
/// diffed against what the hook was sent, the DELTAS bequeathed; the
/// deltas OVERLAY the expanded, agg'ed env maps — the config's env
/// layers stand beneath, the delta rides on top. Both pinned at once:
/// the process-env var arrives (the base rule) AND the delta arrives
/// (the bequest).
#[test]
fn a_flagged_hook_bequeaths_its_deltas_over_the_base_rule() {
    let dir = std::env::temp_dir().join(format!("necro10-e2e-bequest-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: hooked\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, ready, --stdout-every, \"300\"]\n    env:\n      NECRO10_HOOKLESS: untouched\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo NECRO10_DELTA=hello\"]\n        stdout_as_env_bequest: true\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["hooked"]}"#);
    wait_for_process(&socket, "hooked", |p| p["state"] == "alive");

    // The delta bequeathed: the child's env print names it.
    // The deltas OVERLAY the agg'ed env maps: the process-env layer
    // stands beneath (the base rule) AND the delta rides on top. The
    // env print is key-sorted, so waiting on the LATER var proves the
    // whole print flushed — DELTA (earlier) is then certain.
    let dump = wait_for_dump(&socket, "hooked", "NECRO10_HOOKLESS=untouched");
    assert!(
        dump.contains("NECRO10_DELTA=hello"),
        "the bequeathed delta rides on top of the base rule: {dump}"
    );
    assert!(
        dump.contains("NECRO10_HOOKLESS=untouched"),
        "the base rule's env layer stands beneath the bequest: {dump}"
    );
    // The liturgy is on the screen: the two separators + the ok line
    // naming the delta count — the hook's stdout is pure protocol (the
    // canonical shape: silences intermediates, pure export lines), so
    // the count is exactly the one export.
    assert!(dump.contains("pre-spawn #1: /bin/sh"), "{dump}");
    assert!(
        dump.contains("pre-spawn #1 ok (exit 0, +1 env deltas)"),
        "the ok separator names the delta count: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A hook with its own `cwd`/`env`/`env_file` runs where it is told
/// and sees its own values — the process's cwd is never its cwd, and
/// its layers shape its execution only.
#[test]
fn a_hook_runs_where_it_is_told_with_its_own_layers() {
    let dir = std::env::temp_dir().join(format!("necro10-e2e-hookplace-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).expect("create the temp dirs");
    std::fs::create_dir_all(dir.join("other")).expect("create the process cwd");
    // macOS /var → /private/var: the hook's `pwd` speaks the canonical
    // form — canonicalize up front so the receipt compares honestly.
    let dir = dir.canonicalize().expect("canonicalize the temp dir");
    std::fs::write(dir.join("hook.env"), "NECRO10_FROM_FILE=file-value\n")
        .expect("write the hook env file");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: placed\n    cmd: {poltergeist}\n    args: [--stdout-text, ready, --stdout-every, \"300\"]\n    cwd: {dir_display}/other\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"pwd; echo V=$NECRO10_OWN F=$NECRO10_FROM_FILE\"]\n        cwd: $NECRO10_BASE/sub\n        env:\n          NECRO10_OWN: own-value\n        env_file: ./hook.env\n",
            socket.display(),
            dir_display = dir.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[("NECRO10_BASE", dir.to_str().expect("utf8"))]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["placed"]}"#);
    wait_for_process(&socket, "placed", |p| p["state"] == "alive");

    // The hook's echo, between its separators: its own cwd (expanded
    // from the daemon env, anchored vs the config dir), its own env
    // map, its own env file.
    let dump = wait_for_dump(&socket, "placed", "ready");
    assert!(
        dump.contains(&format!("{}/sub", dir.display())),
        "the hook ran in ITS cwd: {dump}"
    );
    assert!(
        dump.contains("V=own-value F=file-value"),
        "the hook's own map + file fed its env: {dump}"
    );
    // The hook's layers shape the HOOK only: the child's world keeps
    // the process cwd (receipt via --print-cwd would need an arg; the
    // absence of the hook vars in the child is the displacement-free
    // base rule at work).
    assert!(
        !dump.contains("NECRO10_FROM_FILE=fil"),
        "the hook's env_file never leaks to the child: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A failing hook crashes the WHOLE raise as `pre_spawn_failed` — on
/// the wire, in the rite's refusal body, on the screen — and the
/// corpse is revivable: a revive RE-WALKS the hooks (fails again while
/// the jinx stands, then lives once it is gone).
#[test]
fn a_failing_hook_crashes_the_raise_as_pre_spawn_failed_and_revive_rewalks() {
    let dir = std::env::temp_dir().join(format!("necro10-e2e-jinx-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let jinx = dir.join("jinx");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, alive-now, --stdout-every, \"200\"]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"[ -f {jinx_display} ] && exit 7; true\"]\n",
            socket.display(),
            jinx_display = jinx.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // First raise: no jinx, the hook passes, the process lives.
    let _ = post_json(&socket, "/pin", r#"{"names":["mortal"]}"#);
    wait_for_process(&socket, "mortal", |p| p["state"] == "alive");
    wait_for_dump(&socket, "mortal", "alive-now");

    // The jinx lands; the restart's re-walk hits it. The rite refuses,
    // naming the hook; the corpse is `pre_spawn_failed`.
    std::fs::write(&jinx, b"").expect("lay the jinx");
    // The verb commands (the receipt answers at once); the re-walk's
    // hook failure lands on the state — the screen names the hook.
    let (head, body) = post_json(&socket, "/processes/mortal/restart", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.contains("attempt"), "the receipt: {body}");
    wait_for_process(&socket, "mortal", |p| {
        p["state"]["crashed"] == "pre_spawn_failed"
    });

    // The screen names the failure between the daemon's separators.
    let dump = wait_for_dump(&socket, "mortal", "pre-spawn #1 failed (exit 7)");
    assert!(dump.contains("pre-spawn #1: /bin/sh"), "{dump}");

    // A revive RE-WALKS the hooks: the batch rite detaches the walk —
    // the reply is the claimed names; the re-walk's failure lands on
    // the state watch (still jinxed, still pre_spawn_failed).
    let (head, body) = post_json(&socket, "/processes/restart-crashed", "");
    let reply: Value = serde_json::from_str(&body)
        .unwrap_or_else(|_| panic!("the receipt parses: {head} {body:?}"));
    assert_eq!(
        reply["kicked"],
        serde_json::json!(["mortal"]),
        "the batch rite claimed the corpse: {reply}"
    );
    wait_for_process(&socket, "mortal", |p| {
        p["state"]["crashed"] == "pre_spawn_failed"
    });

    // The jinx lifted: the revive's re-walk passes — alive again.
    std::fs::remove_file(&jinx).expect("lift the jinx");
    let _ = post_json(&socket, "/processes/restart-crashed", "");
    wait_for_process(&socket, "mortal", |p| p["state"] == "alive");
    wait_for_dump(&socket, "mortal", "alive-now");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// Hooks are stdin-dead — the no-input guarantee extends to the
/// liturgy: a hook that reads stdin sees EOF instantly and the raise
/// proceeds.
#[test]
fn hooks_are_stdin_dead() {
    let dir = std::env::temp_dir().join(format!("necro10-e2e-stdin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: reader\n    cmd: {poltergeist}\n    args: [--stdout-text, ready, --stdout-every, \"300\"]\n    pre_spawn:\n      - cmd: /bin/cat\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["reader"]}"#);
    // `cat` on a dead stdin exits 0 at once — alive lands well inside
    // the deadline (a live stdin would hang the walk past it).
    wait_for_process(&socket, "reader", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "reader", "ready");
    assert!(
        dump.contains("pre-spawn #1 ok (exit 0)"),
        "the plain hook's ok separator carries no delta clause: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// An UNFLAGGED hook is a plain script: BOTH channels echo between its
/// separators and nothing is parsed — its stdout never bequeaths (the
/// other kind of hook, unbroken).
#[test]
fn an_unflagged_hook_echoes_but_bequeaths_nothing() {
    let dir = std::env::temp_dir().join(format!("necro10-e2e-plain-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: plain\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, ready, --stdout-every, \"300\"]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo NECRO10_LEAK=1; echo noisy >&2\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["plain"]}"#);
    wait_for_process(&socket, "plain", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "plain", "ready");

    // Both channels echoed — stdout (the leak line) and stderr (the
    // noise) sit between the separators, and each echoed line commits
    // to column 0 (the echo does the tty's ONLCR work: bare pipe LFs
    // would otherwise leave the cursor mid-row and mangle the next
    // separator — the user-found bug).
    // The echoed line is the leak OUTSIDE the separator rows (the
    // start separator legitimately carries it inside the argv).
    let leak_row = dump
        .lines()
        .find(|line| line.contains("NECRO10_LEAK=1") && !line.contains("───"))
        .expect("the stdout echo row");
    assert!(
        flush_left(leak_row).starts_with("NECRO10_LEAK=1"),
        "the echoed line is flush-left: {leak_row:?}"
    );
    let noisy_row = dump
        .lines()
        .find(|line| line.contains("noisy") && !line.contains("───"))
        .expect("the stderr echo row");
    assert!(
        flush_left(noisy_row).starts_with("noisy"),
        "the echoed line is flush-left: {noisy_row:?}"
    );
    let ok_row = dump
        .lines()
        .find(|line| line.contains("pre-spawn #1 ok"))
        .expect("the ok separator row");
    assert!(
        flush_left(ok_row).starts_with("───"),
        "the separator starts at column 0: {ok_row:?}"
    );
    // Nothing parsed: the ok separator names no deltas...
    assert!(
        dump.contains("pre-spawn #1 ok (exit 0)"),
        "the plain ok separator: {dump}"
    );
    // ...and the CHILD's env print (everything after the spawn
    // separator is the child's own voice) carries no leak — the
    // hook's stdout echoed but bequeathed nothing. (The start
    // separator legitimately shows the leak inside the hook's argv —
    // that's the daemon speaking the command, not the env.)
    let child_voice = dump
        .split("spawn #1 (spawn)")
        .nth(1)
        .expect("the spawn separator is on the screen");
    assert!(
        !child_voice.contains("NECRO10_LEAK"),
        "the hook's stdout never bequeaths: {child_voice}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// Chatty junk on a flagged hook's stdout warns in the daemon's log
/// and is skipped — the lines that parse still apply.
#[test]
fn chatty_junk_stdout_warns_without_poisoning_the_deltas() {
    let dir = std::env::temp_dir().join(format!("necro10-e2e-junk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: chatty\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, ready, --stdout-every, \"300\"]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo this line is junk; echo NECRO10_GOOD=yes\"]\n        stdout_as_env_bequest: true\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["chatty"]}"#);
    wait_for_process(&socket, "chatty", |p| p["state"] == "alive");
    // The parseable line bequeathed, the junk gone from the walk.
    let dump = wait_for_dump(&socket, "chatty", "NECRO10_GOOD=yes");
    let child_voice = dump
        .split("spawn #1 (spawn)")
        .nth(1)
        .expect("the spawn separator is on the screen");
    assert!(
        !child_voice.contains("this line is junk"),
        "junk is not bequeathed as a value: {child_voice}"
    );

    // The daemon's own narration warned about the junk line.
    let _ = post_json(&socket, "/shutdown", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "the daemon never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut stderr = daemon.stderr();
    let mut stdout = daemon.stdout();
    let mut log = Vec::new();
    std::io::Read::read_to_end(&mut stderr, &mut log).expect("read the daemon log");
    std::io::Read::read_to_end(&mut stdout, &mut log).expect("read the daemon log");
    let log = String::from_utf8_lossy(&log).to_string();
    assert!(
        log.contains("not KEY=VALUE"),
        "the junk line was warned, not swallowed: {log}"
    );
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// Empty stdout on a flagged hook → no deltas → THE BASE RULE STANDS:
/// the child runs on the full spawn-time env (process layers included),
/// not on a deltas-only contract.
#[test]
fn an_empty_bequest_keeps_the_base_rule() {
    let dir = std::env::temp_dir().join(format!("necro10-e2e-empty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: quiet\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, ready, --stdout-every, \"300\"]\n    env:\n      NECRO10_BASE_RULE: stands\n    pre_spawn:\n      - cmd: /usr/bin/true\n        stdout_as_env_bequest: true\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["quiet"]}"#);
    wait_for_process(&socket, "quiet", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "quiet", "NECRO10_BASE_RULE=stands");
    assert!(
        dump.contains("pre-spawn #1 ok (exit 0, +0 env deltas)"),
        "a flagged hook's ok separator speaks even at zero deltas: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A hook past its `timeout` is GROUP-killed and the walk treats it as
/// the hook's FAILURE: the raise crashes `pre-spawn-failed`, the pin
/// SUCCEEDS with the corpse pinned (the state is the outcome), a
/// re-pin is the idempotent no-op, the screen's end separator names
/// the timeout, and the daemon stays up for a healthy neighbor.
#[test]
fn a_hook_past_its_timeout_is_group_killed_and_the_raise_crashes() {
    let dir = std::env::temp_dir().join(format!("necro10-e2e-timeout-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: sleeper\n    cmd: {poltergeist}\n    args: [--stdout-text, never, --stdout-every, \"300\"]\n    pre_spawn:\n      - cmd: /bin/sleep\n        args: [\"30\"]\n        timeout: 1\n  - name: healthy\n    cmd: {poltergeist}\n    args: [--stdout-text, still-fine, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE PIN walks the liturgy (off-thread — the reply is the settled
    // arc): the hook burns its timeout, the group-kill reaps the
    // sleeper, and the attempt crashes `pre-spawn-failed` — the corpse
    // on record.
    let started = Instant::now();
    let liturgy_socket = socket.clone();
    let liturgy = std::thread::spawn(move || {
        let _ = post_json(&liturgy_socket, "/pin", r#"{"names":["sleeper"]}"#);
    });
    wait_for_process(&socket, "sleeper", |p| {
        p["state"].get("crashed") == Some(&serde_json::json!("pre_spawn_failed"))
    });
    liturgy.join().expect("the liturgy pin thread");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the timeout reaped promptly: {:?}",
        started.elapsed()
    );

    // The pin over the corpse NO-OPS — the same-preset short circuit,
    // the corpse standing exactly as the first pin left it; the screen
    // names the timeout between the separators.
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["sleeper"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "the pin no-ops: {body}");
    assert!(body.contains(r#""pinned""#), "the receipt rides: {body}");
    let dump = get(&socket, "/processes/sleeper/output").1;
    assert!(
        dump.contains("pre-spawn #1 failed (timeout after 1s)"),
        "the end separator names the timeout: {dump}"
    );

    // The daemon stays up: the healthy neighbor pins and lives.
    let _ = post_json(&socket, "/pin", r#"{"names":["healthy"]}"#);
    wait_for_process(&socket, "healthy", |p| p["state"] == "alive");
    wait_for_dump(&socket, "healthy", "still-fine");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A PRESET SWAP SWAPS THE LITURGY: each
/// preset carries its own `pre_spawn` list; raising under `development`
/// walks development's hooks, swapping to `staging` walks staging's —
/// the old preset's hooks never run again for the new attempt.
#[test]
fn a_preset_swap_swaps_the_pre_spawn_liturgy() {
    let dir = std::env::temp_dir().join(format!("necro10-e2e-swaplit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: api\n    default_pin_preset: development\n    presets:\n      - name: development\n        cmd: {poltergeist}\n        args: [--stdout-text, dev-verse, --stdout-every, \"200\"]\n        pre_spawn:\n          - cmd: /bin/sh\n            args: [-c, \"echo DEV-LITURGY\"]\n      - name: staging\n        cmd: {poltergeist}\n        args: [--stdout-text, staging-verse, --stdout-every, \"200\"]\n        pre_spawn:\n          - cmd: /bin/sh\n            args: [-c, \"echo STAGING-LITURGY\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Raise under `development`: its liturgy runs, staging's does not.
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "api", "dev-verse");
    assert!(
        dump.contains("DEV-LITURGY"),
        "the development liturgy ran: {dump}"
    );
    assert!(
        !dump.contains("STAGING-LITURGY"),
        "the other preset's hooks stay out: {dump}"
    );

    // The swap: the fresh attempt walks the NEW preset's liturgy.
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["api"],"preset":"staging"}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "the swap lands");
    wait_for_process(&socket, "api", |p| {
        p["state"] == "alive" && p["active_preset"] == "staging"
    });
    let dump = wait_for_dump(&socket, "api", "staging-verse");
    assert!(
        dump.contains("STAGING-LITURGY"),
        "the staging liturgy ran on the swapped attempt: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A WITNESSED death walks the dead attempt's postmortem liturgy: the
/// crash banner, then hook 1 — whose failure only WARNS (the walk
/// continues) — then hook 2, which reads the death reason from its
/// env. The lifecycle state stays `crashed`, untouched by any hook
/// ending.
#[test]
fn a_crash_walks_the_postmortem_liturgy_and_the_reason_reaches_the_hook() {
    let dir = std::env::temp_dir().join(format!("necro10-e2e-requiem-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, alive-verse, --stdout-every, \"200\", --exit-after, \"1\", --exit-code, \"3\"]\n    postmortem:\n      - cmd: /bin/sh\n        args: [-c, \"echo doomed-hook; exit 7\"]\n      - cmd: /bin/sh\n        args: [-c, \"echo requiem=\\\"$NECROPROC_DEATH_REASON\\\"\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["mortal"]}"#);
    wait_for_process(&socket, "mortal", |p| p["state"] == "alive");
    wait_for_dump(&socket, "mortal", "alive-verse");

    // The crash, then the walk — the reason rides the second hook's
    // env, past the first hook's failure. The wait anchors on the
    // UNQUOTED echo: the separator itself carries the expanded argv
    // (with quotes), so only the echo row proves the hook ran.
    let dump = wait_for_dump(&socket, "mortal", "requiem=exited (code 3)");
    assert!(
        dump.contains("crashed #1 (exited (code 3))"),
        "the death banner speaks the crash: {dump}"
    );
    assert!(
        dump.contains("postmortem #1: /bin/sh -c echo doomed-hook; exit 7")
            && dump.contains("postmortem #1 failed (exit 7)"),
        "the failing hook's separators speak: {dump}"
    );
    assert!(
        dump.contains("requiem=exited (code 3)"),
        "NECROPROC_DEATH_REASON reached the hook — the banner's own words: {dump}"
    );
    assert!(
        dump.contains("postmortem #2 ok"),
        "the walk continued past the failure: {dump}"
    );
    wait_for_process(&socket, "mortal", |p| p["state"].is_object());
    let snapshot = processes(&socket);
    let mortal = summary(&snapshot, "mortal");
    assert!(
        mortal["state"].is_object() && mortal["state"].to_string().contains("exited"),
        "the lifecycle state is untouched by the walk: {mortal}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SHUTDOWN SETTLE runs through the walks: kill ladders, the
/// postmortem walk (a kill-owned ending walks too), at-rest, THEN the
/// snapshot dump — so the snapshot file carries the walk's lines
/// between the spawn banner and the dump separator.
#[test]
fn a_shutdown_settles_through_the_walks_and_the_snapshot_carries_their_lines() {
    let dir = std::env::temp_dir().join(format!("necro10-e2e-settle-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: settled\n    cmd: {poltergeist}\n    args: [--stdout-text, living-verse, --stdout-every, \"200\"]\n    snapshot_file: settled.snapshot\n    postmortem:\n      - cmd: /bin/sh\n        args: [-c, \"echo SHUTDOWN-WALK\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["settled"]}"#);
    wait_for_process(&socket, "settled", |p| p["state"] == "alive");
    wait_for_dump(&socket, "settled", "living-verse");

    // The settle's tail is the dump: the reply leaves only after the
    // walks AND the snapshots.
    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");

    let content =
        std::fs::read_to_string(dir.join("settled.snapshot")).expect("the snapshot exists");
    assert!(
        content.contains("SHUTDOWN-WALK") && content.contains("postmortem #1 ok"),
        "the walk's lines are IN the snapshot: {content:?}"
    );
    let spawn_banner = content.find("spawn #1").expect("the raise banner");
    let death_banner = content.find("stopped #1 (unpin)").expect("the kill banner");
    let walk = content.find("postmortem #1:").expect("the walk separator");
    let dump = content
        .find("dumped to snapshot")
        .expect("the dump separator");
    assert!(
        spawn_banner < death_banner && death_banner < walk && walk < dump,
        "raise, kill, the walk between banner and at-rest, then the dump: {content:?}"
    );

    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

// ── the config ledger: the watcher, pending, apply, discard ──
//
// The law: apply swaps the pointer and runs THE DIFF over the catalog
// (removals RELEASED, additions INSTALLED, kept processes classified —
// execution changes restart IN-PLACE, the sync-only family swaps
// silently); nothing beyond the diff's named actions runs. The manual
// take-effect paths — restart/revive/summon — re-derive from the
// synced views. The birth law: an alive attempt keeps its birth
// instruction — its postmortem requiem and its kill grace speak birth
// until it retires.

/// Poll `GET /config/pending` until it leaves `none` (the watcher's
/// debounce is sub-second, but the fs latency is not ours to assume).
/// Returns the parsed response body.
fn wait_for_pending(socket: &Path) -> Value {
    wait_for_pending_where(socket, |pending| pending["pending"]["status"] != "none")
}

/// The same poll with a caller's predicate — a newer edit's pending
/// lags the file write by the debounce window, and a pending that is
/// ALREADY non-`none` never goes back to `none` between edits, so
/// edits-after-edits wait on CONTENT, not on the status leaving none.
fn wait_for_pending_where(socket: &Path, predicate: impl Fn(&Value) -> bool) -> Value {
    // 10s: the watcher's 250ms debounce plus a full-suite load's
    // scheduling noise — the gate is generous, the failure is real.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (_, body) = get(socket, "/config/pending");
        let parsed: Value = serde_json::from_str(&body).expect("the pending parses");
        if predicate(&parsed) {
            return parsed;
        }
        assert!(
            Instant::now() < deadline,
            "the pending never satisfied the wait; last: {body}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The swap tests' fixture: three processes the edit bends —
/// `runner` (pinned, prints `runner-verse` forever), `idler`
/// (never pinned, prints `idler-verse`), `third` (never pinned).
fn write_ledger_config(dir: &Path, socket: &Path, poltergeist: &str) -> PathBuf {
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: runner\n    cmd: {poltergeist}\n    args: [--stdout-text, runner-verse, --stdout-every, \"200\"]\n  - name: idler\n    cmd: {poltergeist}\n    args: [--stdout-text, idler-verse, --stdout-every, \"200\"]\n  - name: third\n    cmd: {poltergeist}\n    args: [--stdout-text, third-verse, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the ledger config");
    config
}

/// A config edit lands as the PENDING config, announces on the
/// lifecycle stream, and LAST ONE WINS: a second edit replaces the
/// first — one pending, the newest content's digest.
#[test]
fn a_config_edit_becomes_pending_and_the_event_fires() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-pending-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The lifecycle stream opens BEFORE the edit — the announcement
    // must ride it. (`/sse/events` speaks no opening frame; the head
    // only.)
    let (mut stream, _) = open_sse(&socket, "/sse/events");

    // The edit: runner's verse changes.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("runner-verse", "runner-verse-2");
    std::fs::write(&config, edited).expect("rewrite the config");

    let pending = wait_for_pending(&socket);
    assert_eq!(
        pending["pending"]["status"], "pending",
        "appliable: {pending}"
    );
    let first_digest = pending["pending"]["digest"]
        .as_str()
        .expect("the digest is a string")
        .to_string();

    // The announcement rides the stream (drain past any earlier
    // lifecycle frames until the config event lands).
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut announced = false;
    while Instant::now() < deadline {
        let frame = read_one_sse_frame(&mut stream);
        if frame.contains("config_changed") {
            assert!(frame.contains("pending"), "the appliable kind: {frame}");
            assert!(frame.contains(&first_digest), "the digest rides: {frame}");
            announced = true;
            break;
        }
    }
    assert!(announced, "the ConfigChanged event never rode the stream");

    // LAST ONE WINS: the second edit replaces the first — one pending,
    // the newest digest. (The slot never left `pending` between the
    // edits — the wait is on CONTENT, not on the status.)
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("runner-verse-2", "runner-verse-3");
    std::fs::write(&config, edited).expect("rewrite the config");
    let pending = wait_for_pending_where(&socket, |p| {
        p["pending"]["digest"].as_str() != Some(first_digest.as_str())
    });
    let second_digest = pending["pending"]["digest"]
        .as_str()
        .expect("the digest")
        .to_string();
    assert_ne!(
        first_digest, second_digest,
        "the newest content's digest won"
    );
    let (_, body) = get(&socket, "/config/pending");
    assert!(
        body.contains(&second_digest) && !body.contains(&first_digest),
        "one pending — the newest: {body}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE APPLY's teeth — the diff runs over the catalog,
/// keyed by NAME, and every class gets its runtime action: a running
/// process's execution change restarts IN-PLACE under the
/// `config-apply` voice (screen persists, tail stays, pin survives);
/// a removed name is RELEASED surgically (it leaves `status`, its
/// stream ENDS); an added name is INSTALLED fresh `Idle` (pinnable).
/// The response AND the `ConfigApplied` event carry the same diff.
#[test]
fn an_apply_diff_releases_restarts_and_installs() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-apply-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["runner"]}"#);
    wait_for_process(&socket, "runner", |p| p["state"] == "alive");
    wait_for_dump(&socket, "runner", "runner-verse");

    // `third`'s follower: its stream must END when the release fires.
    let (mut doomed, _, _) = open_sse_and_read_frame(&socket, "/sse/output/third");
    // `runner`'s follower: the stream SURVIVES the apply-restart — the
    // fresh attempt's separators and verses ride the same feed.
    let (mut follower, _, first_frame) = open_sse_and_read_frame(&socket, "/sse/output/runner");
    assert!(!first_frame.is_empty(), "the opening frame rode");
    // The lifecycle stream hears the diff.
    let (mut events, _) = open_sse(&socket, "/sse/events");

    // World snapshot before the edit.
    let before = processes(&socket);
    let runner_pid_before = summary(&before, "runner")["pid"].clone();

    // The edit: runner's verse changes (a running execution change),
    // `third` becomes `newcomer` (a release + an install).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("runner-verse", "runner-verse-new");
    let edited = edited.replace(
        "  - name: third\n    cmd: ",
        "  - name: newcomer\n    cmd: ",
    );
    let edited = edited.replace("third-verse", "newcomer-verse");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);

    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");

    // THE DIFF NAMES THE FACTS: released third, restarted runner,
    // added newcomer — on the response.
    assert!(
        body.contains(r#""released":["third"]"#)
            && body.contains(r#""restarted":["runner"]"#)
            && body.contains(r#""added":["newcomer"]"#),
        "the apply response speaks the diff: {body}"
    );

    // The pending is consumed.
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains("\"none\""), "pending → none: {body}");

    // THE EVENT CARRIES THE SAME DIFF.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut spoke = false;
    while Instant::now() < deadline {
        let frame = read_one_sse_frame(&mut events);
        if frame.contains("config_applied")
            && frame.contains(r#""released":["third"]"#)
            && frame.contains(r#""restarted":["runner"]"#)
        {
            spoke = true;
            break;
        }
    }
    assert!(spoke, "the ConfigApplied event spoke the diff");

    // RESTARTED IN-PLACE: a NEW pid, attempt #2, still alive, the pin
    // survives — and the raise voice NAMES THE CAUSE.
    wait_for_process(&socket, "runner", |p| p["state"] == "alive");
    let after = processes(&socket);
    let runner_row = summary(&after, "runner");
    assert_ne!(
        runner_row["pid"], runner_pid_before,
        "the apply-restart raised a fresh attempt"
    );
    assert_eq!(runner_row["restarts"], 1, "exactly one in-place restart");
    assert_eq!(runner_row["state"], "alive");
    assert_eq!(runner_row["pinned"], true, "pinned stays pinned");
    let dump = wait_for_dump(&socket, "runner", "runner-verse-new");
    assert!(
        dump.contains("runner-verse\n") || dump.contains("runner-verse-"),
        "the screen persisted — the old verse still rides: {dump}"
    );
    assert!(
        dump.contains("spawn #2 (config-apply)"),
        "the raise voice names the cause: {dump}"
    );

    // THE RELEASED NAME IS GONE — and its stream ENDED (the source is
    // gone; the session rules bite).
    assert!(
        summary_opt(&after, "third").is_none(),
        "the removed process left status: {after}"
    );
    let (_, body) = get(&socket, "/processes/third/output");
    assert!(
        body.contains("no such process") || body.contains("404"),
        "the released name refuses everything: {body}"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut ended = false;
    while Instant::now() < deadline {
        match read_frame_tolerant(&mut doomed) {
            Some(frame) if frame.is_empty() => {
                ended = true;
                break;
            }
            Some(frame) => assert!(
                !frame.contains("third-verse"),
                "the released process never spoke again: {frame}"
            ),
            None => {}
        }
    }
    assert!(ended, "the released process's stream ended (clean EOF)");
    drop(doomed);

    // THE INSTALLED NAME STAYS IDLE — the config is the catalog's
    // truth, not a command: it rises when a verb claims it.
    let after_all = processes(&socket);
    let newcomer = summary(&after_all, "newcomer");
    assert_eq!(newcomer["state"], "idle", "installed idle: {newcomer}");
    assert_eq!(newcomer["pinned"], false, "never auto-pinned");
    // The pin claims it — the walk raises.
    let (status, body) = post_json(&socket, "/pin", r#"{"names":["newcomer"]}"#);
    assert!(
        status.contains("200"),
        "the added name pins: {status} {body}"
    );
    wait_for_process(&socket, "newcomer", |p| p["state"] == "alive");
    wait_for_dump(&socket, "newcomer", "newcomer-verse");

    // THE TAIL LIVES: the follower's stream still delivers — the
    // apply-restart's fresh verse rides the SAME feed (no disconnect).
    // HTTP chunk framing wraps every frame; the payload speaks base64
    // — search, then decode.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut delivered = false;
    while Instant::now() < deadline {
        let frame = read_one_sse_frame(&mut follower);
        if frame.contains("event: output")
            && String::from_utf8_lossy(&crate_decode(sse_data(&frame))).contains("runner-verse-new")
        {
            delivered = true;
            break;
        }
    }
    assert!(
        delivered,
        "the follower's stream survived the apply-restart"
    );
    drop(follower);
    drop(events);

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A pin AFTER the apply raises the NEW body: the summon re-derives
/// from the synced views (plan_closure reads them), so the idler's
/// fresh attempt prints the new verse — and never the old one.
#[test]
fn a_pin_post_apply_raises_the_new_body() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The edit: the idler's verse changes. Apply (accounting only —
    // the idler sits Idle through it).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("idler-verse", "idler-verse-new");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status}");

    // The pin: the fresh birth re-derives from the synced view.
    let _ = post_json(&socket, "/pin", r#"{"names":["idler"]}"#);
    wait_for_process(&socket, "idler", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "idler", "idler-verse-new");
    assert!(
        !dump.contains("idler-verse\n") || dump.contains("idler-verse-new"),
        "the new body spoke — the old verse never ran: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE BIRTH LAW: an alive attempt keeps its BIRTH instruction at the
/// death edge. The apply changes the postmortem liturgy (sync-only —
/// no restart), the process crashes anyway, and the requiem it walks
/// is the one it was BORN with — the new liturgy waits for the next
/// birth.
#[test]
fn the_birth_law_survives_an_apply() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-birth-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, birth-verse, --stdout-every, \"200\"]\n    postmortem:\n      - cmd: /bin/sh\n        args: [-c, \"echo requiem=\\\"birth\\\"\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["mortal"]}"#);
    wait_for_process(&socket, "mortal", |p| p["state"] == "alive");

    // The apply swaps the liturgy (sync-only — no restart, no death):
    // the hook now echoes the NEW marker.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("echo requiem=\\\"birth\\\"", "echo requiem=\\\"new\\\"");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status}");
    assert_eq!(
        summary(&processes(&socket), "mortal")["restarts"],
        0,
        "the sync restarted nothing"
    );

    // The kill arm: unpin walks the ladder, the death banner, THEN
    // the requiem — the BIRTH one (the selection was never touched).
    // The wait anchors on the UNQUOTED echo row: the separator carries
    // the expanded argv WITH quotes, so only the echo row proves the
    // hook ran.
    let _ = post_json(&socket, "/unpin", r#"{"names":["mortal"]}"#);
    let dump = wait_for_dump(&socket, "mortal", "requiem=birth");
    assert!(
        dump.contains("postmortem #1 ok"),
        "the birth requiem walked: {dump}"
    );
    assert!(
        !dump.contains("requiem=new"),
        "the synced liturgy waits for the next birth: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A BROKEN file is a pending ERROR (the loader's verdict verbatim);
/// the daemon runs on unaffected; a later good edit supersedes it.
#[test]
fn a_broken_config_is_a_pending_error_and_the_daemon_is_unaffected() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-broken-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);

    let mut command = spawn_daemon(&config, &[]);
    command.stderr(Stdio::inherit());
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["runner"]}"#);
    wait_for_process(&socket, "runner", |p| p["state"] == "alive");

    // The broken edit.
    std::fs::write(&config, "processes:\n  - name: runner\n    junk_field: 1\n")
        .expect("write the broken config");
    let pending = wait_for_pending(&socket);
    assert_eq!(
        pending["pending"]["status"], "error",
        "the error kind: {pending}"
    );
    let message = pending["pending"]["message"]
        .as_str()
        .expect("the verbatim message")
        .to_string();
    assert!(
        message.contains("junk_field"),
        "the loader's own words name the field: {message}"
    );

    // The daemon runs on: the alive attempt lives, the read surface
    // answers, the pin machinery works.
    wait_for_process(&socket, "runner", |p| p["state"] == "alive");
    let _ = get(&socket, "/processes");
    let (_h, _b) = post_json(&socket, "/pin", r#"{"names":["idler"]}"#);
    wait_for_process(&socket, "idler", |p| p["state"] == "alive");

    // A good edit supersedes the error pending (the wait is on the
    // STATUS flip — the slot never left non-none). The fixture comes
    // back whole — the broken edit had replaced the file outright.
    write_ledger_config(&dir, &socket, poltergeist);
    let good = std::fs::read_to_string(&config).expect("read");
    let good = good.replace("idler-verse", "idler-verse-2");
    std::fs::write(&config, good).expect("rewrite");
    let pending = wait_for_pending_where(&socket, |p| p["pending"]["status"] == "pending");
    assert!(
        pending["pending"]["digest"].is_string(),
        "the good edit superseded the error: {pending}"
    );

    // And an apply against a (now-consumed) pending works.
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(
        status.contains("200"),
        "the superseding apply landed: {status}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The frozen refusals: apply and discard with NOTHING pending are
/// 409 — and a `[server]` change cannot move the socket (warned,
/// stored wholesale, the apply still lands on the OLD socket).
#[test]
fn the_verbs_refuse_nothing_pending_and_the_socket_cannot_move() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-409-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Nothing pending: both verbs refuse 409.
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("409"), "apply refuses: {status} {body}");
    assert!(
        body.contains("no pending"),
        "the refusal names itself: {body}"
    );
    let (status, body) = post_json(&socket, "/config/discard", "");
    assert!(status.contains("409"), "discard refuses: {status} {body}");

    // The edit moves the SOCKET and a body — the socket cannot move
    // mid-flight, but the apply still lands (warned, stored wholesale).
    let edited = std::fs::read_to_string(&config).expect("read");
    let edited = edited.replace("idler-verse", "idler-verse-3");
    let moved = dir.join("moved.sock");
    let edited = edited.replace(
        socket.to_str().expect("socket path"),
        moved.to_str().expect("moved path"),
    );
    std::fs::write(&config, edited).expect("rewrite");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed anyway: {status}");

    // The daemon STILL answers on the boot socket (it never moved) —
    // and the pending is consumed.
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains("\"none\""), "consumed: {body}");
    assert!(wait_for_socket(&socket), "the boot socket still serves");
    assert!(!moved.exists(), "the daemon never bound the moved socket");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DISCARD: the pending is thrown away — the FILE ON DISK STAYS
/// AS THE USER WROTE IT, and the daemon keeps respecting the old
/// config (the pin raises the OLD body).
#[test]
fn discard_keeps_the_old_config_and_the_disk_untouched() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-discard-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The edit → pending → discard.
    let edited = std::fs::read_to_string(&config).expect("read");
    let edited = edited.replace("idler-verse", "idler-verse-new");
    std::fs::write(&config, edited).expect("rewrite");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/discard", "");
    assert!(
        status.contains("200"),
        "the discard landed: {status} {body}"
    );
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains("\"none\""), "pending → none: {body}");

    // THE DISK IS THE USER'S: the file keeps the edit.
    let on_disk = std::fs::read_to_string(&config).expect("read the config");
    assert!(
        on_disk.contains("idler-verse-new"),
        "the file on disk stays as the user wrote it"
    );

    // The daemon keeps respecting the OLD config: the pin raises the
    // old body.
    let _ = post_json(&socket, "/pin", r#"{"names":["idler"]}"#);
    wait_for_process(&socket, "idler", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "idler", "idler-verse");
    assert!(
        !dump.contains("idler-verse-new"),
        "the discarded body never ran: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CONTINUOUS TURNOVER: a change to the selected-and-running preset's
/// CONTINUOUS healthcheck turns the WATCH over — the attempt is
/// byte-identical (same pid, zero restarts), the turnover speaks its
/// separator line naming the turnover, and the NEW cadence is the
/// live one: a flip that sours the endpoint degrades at the new
/// probe's pace, and a flip back recovers — through the new watch.
#[test]
fn a_continuous_turnover_swaps_the_watch_in_place() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-turnover-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 31_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready").expect("the flip starts present — born healthy");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"10s\"\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let alive_pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE EDIT: the cadence changes (10s → 300ms). Apply.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("frequency: \"10s\"", "frequency: \"300ms\"");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the turnover restarts NOTHING: {body}"
    );

    // THE ATTEMPT IS BYTE-IDENTICAL: same pid, zero restarts.
    let snapshot = processes(&socket);
    let after = summary(&snapshot, "postgres");
    assert_eq!(
        after["pid"], alive_pid,
        "the watch turned, the child didn't"
    );
    assert_eq!(after["restarts"], 0, "no attempt rode the turnover");
    assert_eq!(after["state"], "alive");

    // THE TURNOVER SPEAKS: the separator line names the turnover.
    wait_for_dump(&socket, "postgres", "healthcheck turned over");

    // THE NEW CADENCE IS THE LIVE ONE: sour the endpoint — under the
    // old 10s cadence the degrade would lag; under the new 300ms it
    // lands inside a couple of seconds.
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "degraded" && p["health"] == "failed"
    });
    assert_eq!(
        summary(&processes(&socket), "postgres")["pid"],
        alive_pid,
        "the degrade through the NEW watch still keeps the child"
    );
    // And the recovery too.
    std::fs::write(&flip, b"ready").expect("restore the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CONTINUOUS DIMENSION REMOVED stops the watch. A
/// Degraded latch the old check made CLEARS to `Alive` at the turnover
/// (the new check never made that verdict) — and stays: no watch runs,
/// so a soured endpoint degrades NOTHING. The next raise speaks the
/// latch-only check.
#[test]
fn a_continuous_removal_stops_the_watch_and_clears_the_verdict() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-turnover-off-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 32_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready").expect("the flip starts present");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    let alive_pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // Degraded under the OLD check.
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "degraded" && p["health"] == "failed"
    });

    // THE EDIT: the frequency goes (latch-only) — the watch stops.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("        frequency: \"300ms\"\n", "");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status}");

    // THE VERDICT CLEARS: alive, healthy — the old check's degraded
    // retired with the watch. The child never moved.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let snapshot = processes(&socket);
    let after = summary(&snapshot, "postgres");
    assert_eq!(after["pid"], alive_pid);
    assert_eq!(after["restarts"], 0);

    // THE WATCH IS GONE: the endpoint stays soured, and NOTHING
    // degrades — a latch-only check never re-runs mid-attempt.
    std::thread::sleep(Duration::from_secs(2));
    let snapshot = processes(&socket);
    let still = summary(&snapshot, "postgres");
    assert_eq!(
        still["state"], "alive",
        "no watch runs: the soured endpoint degrades nothing"
    );
    let dump = wait_for_dump(&socket, "postgres", "healthcheck turned over");
    assert!(
        dump.contains("watch removed"),
        "the turnover line names the removal: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DEP ARCS MOVE: a kept dependent whose selected
/// edges dropped a dep releases it under the sole-holder latch — a
/// SOLELY-held dep dies (banished), a CO-held dep survives for its
/// other holder. The dependent itself never restarts.
#[test]
fn a_removed_dep_releases_under_the_sole_holder_latch() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-arcs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: root\n    cmd: {poltergeist}\n    args: [--stdout-text, root-verse, --stdout-every, \"200\"]\n    depends_on: [solo, shared]\n  - name: root2\n    cmd: {poltergeist}\n    args: [--stdout-text, root2-verse, --stdout-every, \"200\"]\n    depends_on: [shared]\n  - name: solo\n    cmd: {poltergeist}\n    args: [--stdout-text, solo-verse, --stdout-every, \"200\"]\n  - name: shared\n    cmd: {poltergeist}\n    args: [--stdout-text, shared-verse, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    let _ = post_json(&socket, "/pin", r#"{"names":["root2"]}"#);
    for name in ["root", "root2", "solo", "shared"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }
    let shared_pid = summary(&processes(&socket), "shared")["pid"].clone();

    // THE EDIT: root drops BOTH its edges; root2 keeps `shared`.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        "    args: [--stdout-text, root-verse, --stdout-every, \"200\"]\n    depends_on: [solo, shared]\n",
        "    args: [--stdout-text, root-verse, --stdout-every, \"200\"]\n",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the dependent never restarts on an arc move: {body}"
    );

    // THE SOLE-HELD DEP DIES: `solo` had only `root` — released with
    // the edge, banished.
    wait_for_process(&socket, "solo", |p| p["state"] == "banished");

    // THE CO-HELD DEP SURVIVES: `shared` still works for `root2` —
    // same live child, same pid, untouched.
    let snapshot = processes(&socket);
    let shared = summary(&snapshot, "shared");
    assert_eq!(shared["state"], "alive", "the co-held dep survives");
    assert_eq!(
        shared["pid"], shared_pid,
        "no second raise: the same child keeps serving"
    );
    // The dependent never moved.
    let root = summary(&snapshot, "root");
    assert_eq!(root["state"], "alive");
    assert_eq!(root["restarts"], 0, "the arc moved, the process didn't");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// AN ADDED DEP, already live → CLAIMED (a second holder, no second
/// raise — under the birth law every configured process rises with the
/// daemon, so the arc move claims the running attempt). The dependent
/// itself never restarts; the dep's pid never moves.
#[test]
fn an_added_dep_is_raised_gated_or_claimed_live() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-addep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: dependent\n    cmd: {poltergeist}\n    args: [--stdout-text, dependent-verse, --stdout-every, \"200\"]\n  - name: dependent2\n    cmd: {poltergeist}\n    args: [--stdout-text, dependent2-verse, --stdout-every, \"200\"]\n  - name: latecomer\n    cmd: {poltergeist}\n    args: [--stdout-text, latecomer-verse, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    // The dependents run; THE LATECOMER IS CLAIMED LIVE — pinned
    // before any edge names it (the lazy law's claimed-live half).
    pin_and_wait(&socket, &["dependent", "dependent2", "latecomer"]);
    let latecomer_pid = summary(&processes(&socket), "latecomer")["pid"].clone();

    // THE EDIT: BOTH dependents add the latecomer dep at once.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        "    args: [--stdout-text, dependent-verse, --stdout-every, \"200\"]\n",
        "    args: [--stdout-text, dependent-verse, --stdout-every, \"200\"]\n    depends_on: [latecomer]\n",
    );
    let edited = edited.replace(
        "    args: [--stdout-text, dependent2-verse, --stdout-every, \"200\"]\n",
        "    args: [--stdout-text, dependent2-verse, --stdout-every, \"200\"]\n    depends_on: [latecomer]\n",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the dependents never restart on an arc move: {body}"
    );

    // CLAIMED LIVE: the latecomer was already running (its own pin
    // raised it) — the arc moves CLAIMED the running attempt on both
    // edges, no second raise anywhere.
    let snapshot = processes(&socket);
    let latecomer = summary(&snapshot, "latecomer");
    assert_eq!(
        latecomer["restarts"], 0,
        "one raise total — the birth raise: {latecomer}"
    );
    assert_eq!(
        latecomer["pid"], latecomer_pid,
        "the claimed attempt is the running one — the pid never moved"
    );
    // The dependents never moved.
    assert_eq!(summary(&snapshot, "dependent")["restarts"], 0);
    assert_eq!(summary(&snapshot, "dependent2")["restarts"], 0);

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE VANISHED PRESET — the running preset's NAME vanished: the process restarts
/// IN-PLACE re-deriving BY ROLE — `default_pin_preset` for a pinned
/// root, `default_dep_preset` for an unpinned dep-role spawn. Both
/// voices speak `config-apply`.
#[test]
fn a_vanished_running_preset_re_derives_by_role() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-rederive-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: service\n    default_pin_preset: production\n    default_dep_preset: production\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, production-verse, --stdout-every, \"200\"]\n      - name: standby\n        cmd: {poltergeist}\n        args: [--stdout-text, standby-verse, --stdout-every, \"200\"]\n  - name: root\n    cmd: {poltergeist}\n    args: [--stdout-text, root-verse, --stdout-every, \"200\"]\n    depends_on: [service]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The PINNED root runs `production`; the DEP-ROLE spawn (unpinned,
    // auto-raised) runs it too.
    let _ = post_json(&socket, "/pin", r#"{"names":["service"]}"#);
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    wait_for_dump(&socket, "service", "production-verse");
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "alive");

    // THE EDIT: `production` vanishes; `standby` becomes BOTH role
    // defaults. (Root keeps its dep edge — the name stayed.)
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace(
            &format!(
                "      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, production-verse, --stdout-every, \"200\"]\n      "
            ),
            "      ",
        )
        .replace("default_pin_preset: production", "default_pin_preset: standby")
        .replace("default_dep_preset: production", "default_dep_preset: standby");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":["service"]"#),
        "the vanished-preset restart is the diff's fact: {body}"
    );

    // BOTH roles re-derived to `standby` — the pinned root (pin
    // default) and the unpinned dep (dep default) — each speaking the
    // config-apply voice, in place.
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    wait_for_dump(&socket, "service", "standby-verse");
    let dump = wait_for_dump(&socket, "service", "spawn #2 (config-apply)");
    assert!(
        dump.contains("production-verse"),
        "the screen persisted across the role re-derivation: {dump}"
    );
    // The unpinned dep-role spawn spoke the dep default too — but it
    // was never restarted (its `production` body came from the SAME
    // vanished preset... it must restart as well). It shares the
    // `service` name — the same process! The dep edge resolved to the
    // SAME entity; one restart covers both roles. Assert the pin
    // survived and the count is exact.
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(service["restarts"], 1, "exactly one in-place restart");
    assert_eq!(service["pinned"], true, "pinned stays pinned");
    assert_eq!(
        service["active_preset"], "standby",
        "the role default speaks"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// PRESET SCOPE: a change confined to an UNSELECTED preset is a swap
/// + re-sync — the running attempt is byte-identical, no arc moves.
///
/// The same change in the SELECTED preset would restart (the headline
/// proves that half).
#[test]
fn an_unselected_preset_change_swaps_only() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-scope-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: service\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, production-verse, --stdout-every, \"200\"]\n      - name: debug\n        cmd: {poltergeist}\n        args: [--stdout-text, debug-verse, --stdout-every, \"200\"]\n  - name: sidecar\n    cmd: {poltergeist}\n    args: [--stdout-text, sidecar-verse, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["service"]}"#);
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    let alive_pid = summary(&processes(&socket), "service")["pid"].clone();

    // THE EDIT: only the UNSELECTED `debug` preset's body changes —
    // and it GAINS a dep edge (the scope rule covers its arcs too).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("debug-verse", "debug-verse-new").replace(
        "      - name: debug\n        cmd: ",
        "      - name: debug\n        depends_on: [sidecar]\n        cmd: ",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "an unselected preset's change runs nothing: {body}"
    );

    // THE ATTEMPT IS BYTE-IDENTICAL; the sidecar never moved either
    // (an unselected preset's depends_on edit moves no arc) — and the
    // sidecar stays IDLE: nothing ever claimed it.
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(service["pid"], alive_pid, "the running attempt untouched");
    assert_eq!(service["restarts"], 0);
    assert_eq!(
        summary(&snapshot, "sidecar")["state"],
        "idle",
        "the unselected arc never wired it — and nothing raised it \
          (the running attempt is untouched, no dep-raise fired)"
    );

    // THE SWAP LANDED: pinning with the explicit `debug` choice now
    // runs the NEW body (the view speaks it).
    let (status, _) = post_json(&socket, "/pin", r#"{"names":["service"],"preset":"debug"}"#);
    assert!(status.contains("200"), "the debug pin landed: {status}");
    wait_for_dump(&socket, "service", "debug-verse-new");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE LATCH CHECK (the sync-only family): a change to it is CONFIG SYNC —
/// no restart, the running attempt keeps its latched verdict — and
/// the NEXT raise speaks the new check (here: a pattern that never
/// matches, whose verdict window burns and the daemon ends the
/// attempt).
#[test]
fn a_latch_check_change_is_sync_only_until_the_next_raise() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-latch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: watchee\n    cmd: {poltergeist}\n    args: [--stdout-text, heartbeat, --stdout-every, \"200\"]\n    check:\n      log:\n        pattern: heartbeat\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["watchee"]}"#);
    wait_for_process(&socket, "watchee", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let alive_pid = summary(&processes(&socket), "watchee")["pid"].clone();

    // THE EDIT: the latch pattern changes to a line the child never
    // speaks, with a short verdict window.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace("pattern: heartbeat", "pattern: never-spoken")
        .replace(
            "      log:\n        pattern: never-spoken\n",
            "      log:\n        pattern: never-spoken\n        timeout: \"2s\"\n",
        );
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the latch check is sync-only: nothing restarts: {body}"
    );

    // The attempt keeps its latched verdict — alive, healthy, same
    // pid, well past the NEW 2s window (the new check never re-ran).
    std::thread::sleep(Duration::from_secs(3));
    let snapshot = processes(&socket);
    let watchee = summary(&snapshot, "watchee");
    assert_eq!(watchee["pid"], alive_pid);
    assert_eq!(watchee["state"], "alive");
    assert_eq!(watchee["restarts"], 0);

    // THE NEXT RAISE SPEAKS THE NEW CHECK: a manual restart latches
    // against `never-spoken` — the 2s window burns, the daemon's
    // verdict ends the attempt.
    let (_, body) = post_json(&socket, "/processes/watchee/restart", "");
    assert!(!body.contains("error"), "the restart landed: {body}");
    wait_for_process(&socket, "watchee", |p| p["state"].get("crashed").is_some());
    let dump = wait_for_dump(&socket, "watchee", "healthcheck-failed");
    assert!(
        dump.contains("crashed #2"),
        "the fresh attempt died under the NEW check: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE HOOKS (the sync-only family): a `pre_spawn` change is CONFIG SYNC —
/// the running attempt keeps its birth liturgy — and the NEXT raise
/// walks the new one.
#[test]
fn a_pre_spawn_change_walks_the_new_liturgy_at_the_next_raise() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-hook-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: watchee\n    cmd: {poltergeist}\n    args: [--stdout-text, watchee-verse, --stdout-every, \"200\"]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, 'echo pre=old']\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["watchee"]}"#);
    wait_for_process(&socket, "watchee", |p| p["state"] == "alive");
    let alive_pid = summary(&processes(&socket), "watchee")["pid"].clone();

    // THE EDIT: the liturgy changes (sync-only).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("echo pre=old", "echo pre=new");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the hooks are sync-only: nothing restarts: {body}"
    );
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "watchee")["pid"], alive_pid);

    // THE NEXT RAISE WALKS THE NEW LITURGY.
    let (_, body) = post_json(&socket, "/processes/watchee/restart", "");
    assert!(!body.contains("error"), "the restart landed: {body}");
    wait_for_process(&socket, "watchee", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "watchee", "pre=new");
    assert!(
        dump.contains("pre=old"),
        "the birth liturgy rode the first raise: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `stop_timeout` ALONE is config sync — no restart — AND THE TEMPO:
/// an apply-restart's KILL walks with the grace the retiring attempt
/// was BORN under (the old 1s, though the config now says 8s), and
/// the NEW grace binds only from the next kill (the unpin waits the
/// full 8s).
#[test]
fn a_stop_timeout_change_is_sync_only_and_the_tempo_holds() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-tempo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: immortal\n    cmd: /bin/sh\n    args: [-c, \"trap '' TERM; echo tempo-verse-old; sleep 60\"]\n    stop_timeout: \"1s\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["immortal"]}"#);
    wait_for_process(&socket, "immortal", |p| p["state"] == "alive");

    // THE EDIT: the grace jumps 1s → 8s AND the verse changes (the
    // execution change forces the apply-restart the TEMPO governs).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace("stop_timeout: \"1s\"", "stop_timeout: \"8s\"")
        .replace("tempo-verse-old", "tempo-verse-new");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);

    // THE KILL WALKS WITH THE OLD GRACE: the apply-restart completes
    // promptly (SIGKILL at ~1s) — had the NEW grace bound the kill,
    // the walk would have hung ~8s and this POST would have blown the
    // deadline.
    let started = Instant::now();
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    let apply_elapsed = started.elapsed();
    assert!(
        apply_elapsed < Duration::from_secs(6),
        "the kill walked the OLD 1s grace, not the new 8s: {apply_elapsed:?}"
    );
    assert!(
        body.contains(r#""restarted":["immortal"]"#),
        "the verse change is the restart's fact: {body}"
    );
    wait_for_process(&socket, "immortal", |p| p["state"] == "alive");
    wait_for_dump(&socket, "immortal", "tempo-verse-new");

    // THE NEW GRACE BINDS FROM THE NEXT KILL: the unpin is
    // flip-and-await now — its reply lands at rest, AFTER the ladder —
    // so the grace's effect is the reply's ELAPSED: ~8s (the ladder
    // waits the full window before the SIGKILL), far past the old 1s.
    let started = Instant::now();
    let (status, _) = post_json_with_timeout(
        &socket,
        "/unpin",
        r#"{"names":["immortal"]}"#,
        Duration::from_secs(20),
    );
    let unpin_elapsed = started.elapsed();
    assert!(status.contains("200"), "the unpin landed: {status}");
    assert!(
        unpin_elapsed >= Duration::from_secs(7),
        "the unpin's ladder walked the NEW 8s grace: {unpin_elapsed:?}"
    );
    wait_for_process(&socket, "immortal", |p| p["state"] == "banished");
    let unpin_elapsed = started.elapsed();
    assert!(
        unpin_elapsed >= Duration::from_secs(8),
        "the unpin walked the NEW 8s grace: {unpin_elapsed:?}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `snapshot_file` ALONE is config sync — and the next shutdown dumps
/// to the NEW path (the view's process-level fact spoke).
#[test]
fn a_snapshot_file_change_dumps_to_the_new_path_at_shutdown() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-snap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let old_snap = dir.join("old-snap.bin");
    let new_snap = dir.join("new-snap.bin");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: watchee\n    cmd: {poltergeist}\n    args: [--stdout-text, snap-verse, --stdout-every, \"200\"]\n    snapshot_file: {}\n",
            socket.display(),
            old_snap.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["watchee"]}"#);
    wait_for_process(&socket, "watchee", |p| p["state"] == "alive");
    wait_for_dump(&socket, "watchee", "snap-verse");

    // THE EDIT: the snapshot moves (sync-only).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        &old_snap.display().to_string(),
        &new_snap.display().to_string(),
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the snapshot path is sync-only: nothing restarts: {body}"
    );

    // THE NEXT SHUTDOWN DUMPS TO THE NEW PATH.
    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    assert!(
        new_snap.exists(),
        "the dump landed at the NEW path: {:?}",
        dir.read_dir()
            .map(|entries| entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name())
                .collect::<Vec<_>>())
            .unwrap_or_default()
    );
    let dump = std::fs::read_to_string(&new_snap).expect("read the new snapshot");
    assert!(
        dump.contains("snap-verse") || dump.contains("dumped to snapshot"),
        "the new snapshot carries the screen: {dump}"
    );
    assert!(!old_snap.exists(), "the old path never received a dump");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE TURNOVER'S FRESH EVALUATION: a Degraded latch the OLD check made
/// clears to `Alive` at the turnover — the new check never made that
/// verdict — and the NEW check then speaks for itself: the endpoint is
/// still soured, so its first failing probe degrades again.
#[test]
fn a_continuous_turnover_clears_a_degraded_latch_until_the_new_check_fails() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-turnover-deg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 33_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready").expect("the flip starts present");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"5s\"\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    let alive_pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // Degraded under the OLD check (slow cadence — the verdict stands).
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "degraded" && p["health"] == "failed"
    });

    // THE EDIT: a NEW cadence on the same endpoint — the turnover
    // fires while the endpoint STAYS soured.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("frequency: \"5s\"", "frequency: \"300ms\"");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status}");

    // THE CLEAR: the degraded verdict retires with the old watch —
    // alive (and healthy) at least once before the new check speaks.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "postgres")["pid"], alive_pid);
    assert_eq!(summary(&snapshot, "postgres")["restarts"], 0);

    // AND THE NEW RULE SPEAKS: the endpoint never recovered — its
    // first failing probe (300ms) degrades again.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "degraded" && p["health"] == "failed"
    });

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE VANISHED-PRESET ARC: a pinned process's
/// running preset vanishes from the config, the role re-derivation
/// restarts it onto the default preset, and (1) the NEW preset's
/// dependencies COME UP with it (the rewire targets the next body's
/// edges: the dropped dep dies under the sole-holder latch, the added
/// dep is raised gated) — and (2) the PIN RECORD follows the
/// re-derivation, so re-pinning the ORIGINAL preset after a config
/// revert is a REAL swap, not an idempotent no-op.
#[test]
fn a_role_re_derivation_brings_the_new_deps_and_the_pin_record_along() {
    let dir =
        std::env::temp_dir().join(format!("necro11-e2e-rederive-deps-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: service\n    default_pin_preset: production\n    default_dep_preset: standby\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      - name: standby\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-standby, --stdout-every, \"200\"]\n        depends_on: [dep-b]\n  - name: dep-a\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-a-verse, --stdout-every, \"200\"]\n  - name: dep-b\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-b-verse, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    // The pin raises the whole closure: dep-a, then service on
    // `production`.
    let _ = post_json(&socket, "/pin", r#"{"names":["service"]}"#);
    for name in ["dep-a", "service"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }
    wait_for_dump(&socket, "service", "verse-prod");

    // THE EDIT: `production` is disabled; `standby` becomes the pin
    // default. THE APPLY.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace(
            &format!(
                "      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      "
            ),
            "      ",
        )
        .replace("default_pin_preset: production", "default_pin_preset: standby")
        .replace("default_dep_preset: production", "default_dep_preset: standby");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":["service"]"#),
        "the role re-derivation is the diff's fact: {body}"
    );

    // (1) THE NEW PRESET'S DEPS CAME UP: the dropped edge's dep died
    // (solely held by service), the added edge's dep was RAISED — the
    // default preset does not run dependency-less.
    wait_for_process(&socket, "dep-a", |p| p["state"] == "banished");
    wait_for_process(&socket, "dep-b", |p| p["state"] == "alive");
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    wait_for_dump(&socket, "service", "verse-standby");
    wait_for_dump(&socket, "service", "spawn #2 (config-apply)");
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(service["active_preset"], "standby");
    assert_eq!(service["restarts"], 1, "one in-place restart");

    // THE REVERT: `production` returns. The apply moves NOTHING — the
    // selection is `standby`, still configured, still running; the
    // rules have no "a preset came back" class.
    let reverted = format!(
        "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: service\n    default_pin_preset: production\n    default_dep_preset: standby\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      - name: standby\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-standby, --stdout-every, \"200\"]\n        depends_on: [dep-b]\n  - name: dep-a\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-a-verse, --stdout-every, \"200\"]\n  - name: dep-b\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-b-verse, --stdout-every, \"200\"]\n",
        socket.display()
    );
    std::fs::write(&config, reverted).expect("revert the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(
        status.contains("200"),
        "the revert apply landed: {status} {body}"
    );
    assert!(
        body.contains(r#""restarted":[]"#),
        "the revert restarts nothing — the process legitimately runs standby: {body}"
    );
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "service")["active_preset"], "standby");

    // (2) THE PIN RECORD MOVED WITH THE RE-DERIVATION: re-pinning the
    // ORIGINAL preset is a REAL swap now (the record says standby —
    // the idempotence check passes it through), the closure's dep
    // re-raises, and service speaks production again.
    let (status, _) = post_json(
        &socket,
        "/pin",
        r#"{"names":["service"],"preset":"production"}"#,
    );
    assert!(status.contains("200"), "the re-pin landed: {status}");
    wait_for_process(&socket, "dep-a", |p| p["state"] == "alive");
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    wait_for_dump(&socket, "service", "verse-prod");
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(service["active_preset"], "production");
    // dep-b: released by the swap (solely held, its edge dropped) —
    // the forest's own law, unchanged by the apply machinery.
    wait_for_process(&socket, "dep-b", |p| p["state"] == "banished");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE APPLY REPLIES BEFORE THE WALKS LAND (the batch rite's law):
/// the diff DTO is complete when the response returns — the walks go
/// DETACHED. With a re-derivation whose new dependency's check latch
/// is held behind a flip file, the apply answers long before any of
/// that (the TUI's note cannot hang on a walk's gates and ladders),
/// the facts are already spoken — and the swap itself still WAITS for
/// the healthy dependency (the command does not start a breath early;
/// the flip's landing is what releases it).
#[test]
fn an_apply_replies_before_the_walks_land() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-detach-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip_b = dir.join("flip-b");
    let port: u16 = 34_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: service\n    default_pin_preset: production\n    default_dep_preset: production\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      - name: standby\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-standby, --stdout-every, \"200\"]\n        depends_on: [dep-b]\n  - name: dep-a\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-a-verse, --stdout-every, \"200\"]\n  - name: dep-b\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n",
            socket.display(),
            flip_b.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["service"]}"#);
    for name in ["dep-a", "service"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }

    // THE EDIT: `production` vanishes; `standby` (whose dep-b's check
    // latch is still flip-locked) becomes the pin default.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace(
            &format!(
                "      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      "
            ),
            "      ",
        )
        .replace("default_pin_preset: production", "default_pin_preset: standby")
        .replace("default_dep_preset: production", "default_dep_preset: standby");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);

    // THE APPLY ANSWERS IN A FRACTION OF THE DEP'S LATCH WINDOW: the
    // diff DTO is complete when the response returns — the walk is
    // still raising dep-b and holding service at its gate.
    let started = Instant::now();
    let (status, body) = post_json(&socket, "/config/apply", "");
    let reply_elapsed = started.elapsed();
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":["service"]"#),
        "the facts were decided before the walks: {body}"
    );
    assert!(
        reply_elapsed < Duration::from_millis(600),
        "the reply did not wait the ~800ms latch: {reply_elapsed:?}"
    );

    // THE GATE HELD: dep-b's latch is flip-locked — no timing window
    // to race. Service has NOT restarted while the walk sits at the
    // closed gate.
    std::thread::sleep(Duration::from_millis(300));
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(
        service["restarts"], 0,
        "the swap waits for the healthy dep: {} at +300ms",
        service["state"]
    );

    // AND THE WALK LANDS: the flip opens dep-b's gate, service
    // restarts onto standby under the config-apply voice.
    std::fs::write(&flip_b, b"healthy").expect("open dep-b's gate");
    wait_for_process(&socket, "dep-b", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    wait_for_dump(&socket, "service", "verse-standby");
    wait_for_dump(&socket, "service", "spawn #2 (config-apply)");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE RETENTION LAW, apply voice: a re-derivation whose new
/// dependency NEVER latches holds the swap — the dep's verdict burns
/// (the daemon ends the unhealthy attempt), the recipe's gate refuses
/// (Never) — and the swap LANDS AS A HOLD: the previous attempt is
/// killed under its birth grace, the new preset is CHOSEN (announced
/// at the death boundary), the abandoned dep prunes away, the failed
/// dep is HELD, and the node marks `deps-failed`. THE PRESET IS KEPT
/// REGARDLESS OF OUTCOME — and the retry verb completes the arc: the
/// cascade flips the held dep, its watchdog raises it (the flip file
/// is present now — the check latches), and the gate opens the
/// chosen preset's raise.
#[test]
fn a_vanished_preset_swap_keeps_the_preset_when_deps_fail() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-gatehold-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: service\n    default_pin_preset: production\n    default_dep_preset: production\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      - name: standby\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-standby, --stdout-every, \"200\"]\n        depends_on: [dep-b]\n  - name: dep-a\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-a-verse, --stdout-every, \"200\"]\n  - name: dep-b\n    cmd: /bin/sh\n    args: [-c, \"until [ -f {flip_path} ]; do sleep 0.1; done; echo dep-b-ready; sleep 30\"]\n    check:\n      log:\n        pattern: dep-b-ready\n        timeout: \"2s\"\n",
            socket.display(),
            flip_path = flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["service"]}"#);
    for name in ["dep-a", "service"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }

    // THE EDIT: production vanishes, standby (whose dep-b cannot latch
    // — the flip file is absent) becomes the pin default. THE APPLY
    // decides the fact — and the swap's CLOSURE cannot come up: dep-b's
    // raise burns its verdict, and NOTHING reverts — the swap's
    // retention keeps the new deps, the old attempt dies under the
    // birth grace, and the hold lands ON THE NEW PRESET.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace(
            &format!(
                "      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, verse-prod, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n      "
            ),
            "      ",
        )
        .replace("default_pin_preset: production", "default_pin_preset: standby")
        .replace("default_dep_preset: production", "default_dep_preset: standby");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(body.contains(r#""restarted":["service"]"#));

    // THE SELECTION REWROTE AT THE FLIP: the fresh body announces
    // immediately — the role re-derivation's answer is visible before
    // any walk has landed anything.
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "service")["active_preset"],
        "standby",
        "the fresh body announced at the flip: {snapshot}"
    );

    // THE HOLD LANDS, THE PRESET IS KEPT: the closure could not come up
    // (dep-b's raise burned its verdict) — no rollback exists. Service
    // marks `deps-failed` on STANDBY (the swap's selection rewrite is
    // the announce), its old production attempt died under the birth
    // grace, the kept closure holds the crashed dep-b; dep-a — whose
    // keep-alive edge the swap dropped — cascades banished (sole-held).
    wait_for_process(&socket, "dep-b", |p| p["state"].get("crashed").is_some());
    wait_for_process(&socket, "service", |p| p["state"] == "deps-failed");
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(
        service["state"], "deps-failed",
        "the hold stands: {service}"
    );
    assert_eq!(
        service["pid"],
        serde_json::Value::Null,
        "the old attempt died under the birth grace: {service}"
    );
    assert_eq!(
        service["active_preset"], "standby",
        "the preset is kept regardless of outcome: {service}"
    );
    assert_eq!(service["pinned"], true, "the hold stays pinned: {service}");
    let dep_b = summary(&snapshot, "dep-b");
    assert!(
        dep_b["state"].get("crashed").is_some(),
        "the failed new dep is a KEPT corpse: {dep_b}"
    );
    // The dropped edge cascades the sole-held old dep — awaited to its
    // landing (the kill walk is the cascade's own beat).
    wait_for_process(&socket, "dep-a", |p| p["state"] == "banished");
    let snapshot = processes(&socket);
    let dep_a = summary(&snapshot, "dep-a");
    assert_eq!(
        dep_a["state"], "banished",
        "the dropped edge cascades the sole-held old dep: {dep_a}"
    );

    // THE ARC COMPLETES, by verb: the flip lands, dep-b's restart
    // revives it (the check latches), and service's restart COMMANDS
    // the hold's retry — the cascade re-derives the vanished slot BY
    // ROLE (the pin default: standby) — its gate opens on the healthy
    // dep and the fresh attempt raises.
    std::fs::write(&flip, b"ready").expect("the flip lands");
    let (status, _) = post_json(&socket, "/processes/dep-b/restart", "");
    assert!(status.contains("200"), "the corpse revives: {status}");
    wait_for_process(&socket, "dep-b", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let (status, _) = post_json(&socket, "/processes/service/restart", "");
    assert!(status.contains("200"), "{status}");
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(
        service["active_preset"], "standby",
        "the preset is kept regardless of outcome: {service}"
    );
    let dump = wait_for_dump(&socket, "service", "verse-standby");
    assert!(
        dump.contains("(deps-retry)"),
        "the retry cascade's raise speaks its token: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DAY'S SCENARIO, apply voice, one arc: a dep-only diff restarts
/// the dep (its fresh body's verse no longer matches its own log
/// check), the check burns — `crashed(healthcheck-failed)` — and the
/// herald marks the LIVE dependent `crashed(lost-dependency)`. The
/// both-changed diff restarts the pair TOGETHER: the dependent's walk
/// kills the live attempt (the previously-pinned shape), its gate
/// reads the dep's fresh corpse, and the refusal table lands
/// `deps-failed` — nothing reverts, the fresh bodies stay announced.
/// The healed config syncs (a corpse is nobody's flip); the retry
/// verb commands the hold's cascade, the flipped dep re-raises on the
/// HEALED view, and the arc completes — both alive again.
#[test]
fn the_days_scenario_dep_burn_herald_both_changed_hold_and_the_retry_arc() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-day-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: service\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, service-v1, --stdout-every, \"200\"]\n        depends_on: [dep-a]\n  - name: dep-a\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-v1, --stdout-every, \"200\"]\n    check:\n      log:\n        pattern: dep-v1\n        timeout: \"2s\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["service"]}"#);
    for name in ["dep-a", "service"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }

    // THE DEP-ONLY DIFF: dep-a's verse moves; its check still expects
    // the old one. The apply restarts DEP-A ALONE (service's body is
    // untouched — the classification's scope rule).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("--stdout-text, dep-v1", "--stdout-text, dep-v2");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":["dep-a"]"#),
        "the dep-only diff restarts the dep alone: {body}"
    );

    // THE CHECK BURNS, THE HERALD STRIKES: dep-a's fresh attempt never
    // speaks `dep-v1` — the daemon ends it — and the live dependent is
    // marked lost-dependency.
    wait_for_process(&socket, "dep-a", |p| {
        p["state"]["crashed"] == "healthcheck_failed"
    });
    wait_for_process(&socket, "service", |p| {
        p["state"]["crashed"] == "lost_dependency"
    });

    // THE WAY BACK IS MANUAL (no auto-recovery): the healed verse is
    // applied (a corpse is nobody's flip — the apply SYNCES ONLY, the
    // healed body sitting in the view for the next raise), the dep is
    // revived by its verb (the fresh raise speaks the healed view —
    // the check latches), and the dependent's revive gate reads the
    // healthy dep and raises. Both alive again.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("--stdout-text, dep-v2", "--stdout-text, dep-v1");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the heal landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "a corpse is nobody's flip — the heal syncs only: {body}"
    );
    let (status, _) = post_json(&socket, "/processes/dep-a/restart", "");
    assert!(status.contains("200"), "the dep revives: {status}");
    wait_for_process(&socket, "dep-a", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let (status, _) = post_json(&socket, "/processes/service/restart", "");
    assert!(status.contains("200"), "the dependent revives: {status}");
    wait_for_process(&socket, "service", |p| p["state"] == "alive");

    // THE BOTH-CHANGED DIFF: service's verse moves AND dep-a's verse
    // moves (still off-check). Both flip `restarting` — the
    // dependent's walk kills the live attempt, the gate reads the
    // dep's fresh corpse, and the refusal table lands `deps-failed`.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("--stdout-text, service-v1", "--stdout-text, service-v2");
    let edited = edited.replace("--stdout-text, dep-v1", "--stdout-text, dep-v3");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    let restarted = body
        .split(r#""restarted":["#)
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .map(|list| list.split(',').collect::<Vec<_>>())
        .expect("the diff names the restarted set");
    assert!(
        restarted.len() == 2
            && restarted.contains(&"\"service\"")
            && restarted.contains(&"\"dep-a\""),
        "the both-changed diff restarts the pair: {body}"
    );
    wait_for_process(&socket, "dep-a", |p| {
        p["state"]["crashed"] == "healthcheck_failed"
    });
    wait_for_process(&socket, "service", |p| p["state"] == "deps-failed");
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(
        service["pid"],
        serde_json::Value::Null,
        "the live attempt was killed at the walk's kill stage: {service}"
    );
    assert_eq!(
        service["active_preset"], "production",
        "the preset is kept regardless of outcome: {service}"
    );
    // THE REFUSAL'S LAP: the walk died at its gate — the fresh body
    // never raised, so the screen holds only the killed attempt's
    // verse (the gate-refusal raise would have spoken service-v2).
    let (_, dump) = get(&socket, "/processes/service/output");
    assert!(
        !dump.contains("service-v2"),
        "the refused walk raised nothing: {dump:?}"
    );
    let dep_a = summary(&snapshot, "dep-a");
    assert!(
        dep_a["state"]["crashed"] == "healthcheck_failed",
        "the dep's fresh body burned its check again: {dep_a}"
    );

    // THE HEALED CONFIG: dep-a's verse matches its check again. A
    // corpse is nobody's flip — the apply SYNCES ONLY, the healed body
    // sitting in the view for the next raise to speak.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("--stdout-text, dep-v3", "--stdout-text, dep-v1");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the heal landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "a corpse is nobody's flip — the heal syncs only: {body}"
    );

    // THE RETRY ARC: the restart verb commands the hold's cascade —
    // the flipped dep re-raises on the healed view (the check latches),
    // service's gate opens on the healthy dep, and the fresh attempt
    // speaks the announced body.
    let (status, _) = post_json(&socket, "/processes/service/restart", "");
    assert!(status.contains("200"), "the retry command landed: {status}");
    wait_for_process(&socket, "dep-a", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    wait_for_dump(&socket, "dep-a", "dep-v1");
    wait_for_dump(&socket, "service", "service-v2");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
// ---- the process watchdog + the retention state machine ----

/// The cascade fixture: root → middle → leaf, where leaf's readiness
/// check latches only once `{flip}` exists — until then every attempt
/// burns its 2s verdict window and the daemon ends it. Three depths,
/// so the retry cascade has a middle to relay through.
fn write_chain_config(dir: &Path, socket: &Path, flip: &Path) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: leaf\n    cmd: /bin/sh\n    args: [-c, \"until [ -f {flip_path} ]; do sleep 0.1; done; echo leaf-ready; sleep 30\"]\n    check:\n      log:\n        pattern: leaf-ready\n        timeout: \"2s\"\n  - name: middle\n    cmd: {poltergeist}\n    args: [--stdout-text, middle-verse, --stdout-every, \"200\"]\n    depends_on: [leaf]\n  - name: root\n    cmd: {poltergeist}\n    args: [--stdout-text, root-verse, --stdout-every, \"200\"]\n    depends_on: [middle]\n",
            socket.display(),
            flip_path = flip.display()
        ),
    )
    .expect("write the chain config");
    config
}

/// One State event's word — the string states verbatim, the object
/// dialects (crashed) by their method key.
fn state_word(event: &Value) -> String {
    if event["state"].is_string() {
        event["state"].as_str().expect("state word").to_string()
    } else {
        event["state"]
            .as_object()
            .and_then(|object| object.keys().next())
            .expect("the object dialect names its method")
            .to_string()
    }
}

/// Collect `State` events from an open `/sse/events` stream until the
/// wanted sequence is complete (or the deadline passes): (name, state)
/// pairs in arrival order — the strictly ordered hub as the cascade's
/// tape.
fn collect_state_frames(
    stream: &mut UnixStream,
    deadline: Duration,
    wanted: &[(&str, &str)],
) -> Vec<(String, String)> {
    let mut frames: Vec<(String, String)> = Vec::new();
    let end = Instant::now() + deadline;
    while Instant::now() < end {
        match read_frame_tolerant(stream) {
            None => continue,                         // an idle gap — keep waiting
            Some(frame) if frame.is_empty() => break, // the body ended
            Some(frame) => {
                let parsed: Value =
                    serde_json::from_str(sse_data(&frame)).expect("the event parses");
                if parsed["type"] == "state" {
                    let name = parsed["name"].as_str().expect("name").to_string();
                    let state = state_word(&parsed);
                    frames.push((name, state));
                    if holds_in_order(&frames, wanted) {
                        break;
                    }
                }
            }
        }
    }
    frames
}

/// Does `frames` carry `wanted` as an (in-order, gappy) subsequence?
fn holds_in_order(frames: &[(String, String)], wanted: &[(&str, &str)]) -> bool {
    let mut cursor = 0;
    for (name, state) in frames {
        if cursor < wanted.len() && name == wanted[cursor].0 && state == wanted[cursor].1 {
            cursor += 1;
        }
    }
    cursor == wanted.len()
}

/// THE CASCADE (the headline): A(deps-failed)→B(deps-failed)→C(crashed)
/// — the retry verb's atomic flip commands A's watchdog, which flips
/// only its unsatisfied dep B, whose watchdog flips C, whose watchdog
/// finds an open gate and raises. THE FLIP WAVE RUNS DOWN THE HUB; THE
/// RAISE WAVE RUNS UP. The pin itself never refused: the closure sits
/// in holds until the verb completes the arc.
#[test]
fn a_deps_retry_cascade_flips_down_and_raises_up() {
    let dir = std::env::temp_dir().join(format!("necro113-cascade-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let config = write_chain_config(&dir, &socket, &flip);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE STAGING, by verb: the flip is absent — leaf burns its
    // verdict (the corpse lands), middle's pin refuses its gate into
    // the hold, root's pin refuses on middle's hold. Every node keeps
    // its own failed closure.
    let _ = post_json(&socket, "/pin", r#"{"names":["leaf"]}"#);
    wait_for_process(&socket, "leaf", |p| {
        p["state"].get("crashed").is_some()
            && p["last_death"]["reason"]["crashed"] == "healthcheck_failed"
    });
    let _ = post_json(&socket, "/pin", r#"{"names":["middle"]}"#);
    wait_for_process(&socket, "middle", |p| p["state"] == "deps-failed");
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");

    // THE RETRY: subscribe FIRST, then flip + restart — the ordered
    // hub records the wave.
    let (mut stream, _) = open_sse(&socket, "/sse/events");
    std::fs::write(&flip, b"ready").expect("the flip lands");
    let (status, _) = post_json(&socket, "/processes/root/restart", "");
    assert!(
        status.contains("200"),
        "the retry command lands detached: {status}"
    );

    let frames = collect_state_frames(&mut stream, Duration::from_secs(10), &[("root", "alive")]);
    // THE FLIP WAVE runs down — all three marks land (the hub's
    // per-node relay tasks race one scheduling window, so the frames'
    // ORDER is not contractual); the raise wave below is gate-ordered.
    for name in ["root", "middle", "leaf"] {
        assert!(
            frames
                .iter()
                .any(|(n, state)| n == name && state == "retrying-deps"),
            "the flip wave reached {name}: {frames:?}"
        );
    }
    assert!(
        holds_in_order(
            &frames,
            &[("leaf", "alive"), ("middle", "alive"), ("root", "alive"),]
        ),
        "the raise wave runs up: {frames:?}"
    );
    for name in ["leaf", "middle", "root"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE BURN-BACK WAVE: a retry whose leaf still cannot latch refuses
/// DOWNWARD — the leaf re-raises, burns again, and every ancestor's
/// gate ends on the terminal dep: the whole chain reverts to holds
/// within one poll of the refusal (fail fast; no window burned). The
/// raises happened (the attempts counted); the holds stand again.
#[test]
fn a_failed_retry_burns_back_to_deps_failed() {
    let dir = std::env::temp_dir().join(format!("necro113-burnback-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let config = write_chain_config(&dir, &socket, &flip);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE STAGING, by verb: leaf burns (the flip is absent), middle's
    // and root's pins land their holds. The holds stand unpinned.
    let _ = post_json(&socket, "/pin", r#"{"names":["leaf"]}"#);
    wait_for_process(&socket, "leaf", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["middle"]}"#);
    wait_for_process(&socket, "middle", |p| p["state"] == "deps-failed");
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");
    let leaf_attempts = summary(&processes(&socket), "leaf")["restarts"].clone();

    // THE RETRY — the flip file never lands: the leaf cannot latch.
    let (mut stream, _) = open_sse(&socket, "/sse/events");
    let (status, _) = post_json(&socket, "/processes/root/restart", "");
    assert!(status.contains("200"), "{status}");

    let frames = collect_state_frames(
        &mut stream,
        Duration::from_secs(10),
        &[("root", "deps-failed")],
    );
    // THE FLIP WAVE runs down the chain in one burst — the per-node
    // relay on the hub is scheduling-raced (presence, not order).
    // THE DESCENT is causal — the leaf's burn reverts each ancestor's
    // gate in turn — and the verdicts land a check-cycle apart, so
    // the hub relays them in order.
    assert!(
        [
            ("root", "retrying-deps"),
            ("middle", "retrying-deps"),
            ("leaf", "retrying-deps"),
        ]
        .iter()
        .all(|want| frames
            .iter()
            .any(|(name, state)| name == want.0 && state == want.1)),
        "the retry flipped the whole chain: {frames:?}"
    );
    assert!(
        holds_in_order(
            &frames,
            &[
                ("leaf", "crashed"),
                ("middle", "deps-failed"),
                ("root", "deps-failed"),
            ]
        ),
        "the burn-back wave, in hub order: {frames:?}"
    );
    // The re-raise HAPPENED (the attempt counted) and the holds stand.
    wait_for_process(&socket, "leaf", |p| {
        p["state"].get("crashed").is_some() && p["restarts"] != leaf_attempts
    });
    wait_for_process(&socket, "middle", |p| p["state"] == "deps-failed");
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// ONLY THE UNSATISFIED: a retry flips the direct deps that are
/// `Crashed`/`deps-failed` — a HEALTHY dep is left untouched (it
/// already opens the gate; flipping one would kill a working process).
/// The healthy dep's pid never changes across the retry.
#[test]
fn a_retry_flips_only_the_unsatisfied_deps() {
    let dir = std::env::temp_dir().join(format!("necro113-mixed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: healthy\n    cmd: {poltergeist}\n    args: [--stdout-text, healthy-verse, --stdout-every, \"200\"]\n  - name: dead\n    cmd: /bin/sh\n    args: [-c, \"until [ -f {flip_path} ]; do sleep 0.1; done; echo dead-ready; sleep 30\"]\n    check:\n      log:\n        pattern: dead-ready\n        timeout: \"2s\"\n  - name: root\n    cmd: {poltergeist}\n    args: [--stdout-text, root-verse, --stdout-every, \"200\"]\n    depends_on: [healthy, dead]\n",
            socket.display(),
            flip_path = flip.display()
        ),
    )
    .expect("write the mixed config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE STAGING, by verb: healthy rises on its pin; dead's check
    // burns (the flip is absent — its pin lands the corpse); root's
    // pin walks and its gate refuses into the hold.
    pin_and_wait(&socket, &["healthy"]);
    let _ = post_json(&socket, "/pin", r#"{"names":["dead"]}"#);
    wait_for_process(&socket, "dead", |p| {
        p["state"].get("crashed").is_some()
            && p["last_death"]["reason"]["crashed"] == "healthcheck_failed"
    });
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");
    let healthy_pid = summary(&processes(&socket), "healthy")["pid"].clone();

    std::fs::write(&flip, b"ready").expect("the flip lands");
    let (status, _) = post_json(&socket, "/processes/root/restart", "");
    assert!(status.contains("200"), "{status}");
    wait_for_process(&socket, "dead", |p| p["state"] == "alive");
    wait_for_process(&socket, "root", |p| p["state"] == "alive");

    // THE HEALTHY DEP WAS NEVER TOUCHED: same pid, zero restarts.
    let snapshot = processes(&socket);
    let healthy = summary(&snapshot, "healthy");
    assert_eq!(
        healthy["pid"], healthy_pid,
        "the healthy dep stands: {healthy}"
    );
    assert_eq!(healthy["restarts"], 0, "no bounce, no flap: {healthy}");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE KILL PREEMPTS THE CASCADE: an unpin racing a running retry
/// tears the whole closure down — the Dying claims reach every node
/// mid-cascade, the retries abort before raising (or the fresh child
/// is reaped by the raise's own post-exec check), and everything
/// lands `banished`. No survivor, no zombie.
#[test]
fn an_unpin_preempts_a_retry_mid_cascade() {
    let dir = std::env::temp_dir().join(format!("necro113-preempt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let config = write_chain_config(&dir, &socket, &flip);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE STAGING, by verb: leaf burns (the flip is absent), middle's
    // and root's pins land their holds — the chain stands unpinned in
    // the holds' vocabulary.
    let _ = post_json(&socket, "/pin", r#"{"names":["leaf"]}"#);
    wait_for_process(&socket, "leaf", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["middle"]}"#);
    wait_for_process(&socket, "middle", |p| p["state"] == "deps-failed");
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");

    // The retry starts (no flip — the leaf cannot latch); the shutdown's
    // dying marks land MID-CASCADE, while the wave is in flight — every
    // node's claim preempts its gate before any raise, and the settle
    // itself waits for the whole chain at rest.
    let (status, _) = post_json(&socket, "/processes/root/restart", "");
    assert!(status.contains("200"), "{status}");
    std::thread::sleep(Duration::from_millis(150));

    // THE GOODBYE: the marks land MID-CASCADE; the settle's reply is the
    // guarantee — nothing rests until every node is terminal (banished),
    // whatever stage the cascade stood at.
    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.contains("200"), "{status}");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut exited = false;
    while Instant::now() < deadline {
        if daemon.exited() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        exited,
        "the daemon process itself must exit after the settle"
    );
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE PIN ALWAYS SUCCEEDS, EVEN AGAINST ITS OWN CHECK: a root whose
/// readiness check burns during the pin answers 200 and stays pinned —
/// the burn lands the standard `crashed` corpse, a re-pin over it is
/// the idempotent no-op (restart is the verb that owns a corpse), and
/// the manual restart completes it once the check can pass.
#[test]
fn a_burned_check_leaves_a_revivable_corpse_the_pin_no_ops_and_the_restart_completes_it() {
    let dir = std::env::temp_dir().join(format!("necro113-loner-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: loner\n    cmd: /bin/sh\n    args: [-c, \"until [ -f {flip_path} ]; do sleep 0.1; done; echo loner-ready; sleep 30\"]\n    check:\n      log:\n        pattern: loner-ready\n        timeout: \"2s\"\n",
            socket.display(),
            flip_path = flip.display()
        ),
    )
    .expect("write the loner config");

    let mut command = spawn_daemon(&config, &[]);
    command.stderr(Stdio::inherit());
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE BURN, by verb: the pin claims loner (off-thread — the reply
    // is the settled arc); the check never passes (the flip file is
    // absent) and the daemon's verdict lands the corpse.
    let burn_socket = socket.clone();
    let burn = std::thread::spawn(move || {
        let _ = post_json(&burn_socket, "/pin", r#"{"names":["loner"]}"#);
    });
    wait_for_process(&socket, "loner", |p| {
        p["state"].get("crashed").is_some()
            && p["last_death"]["reason"]["crashed"] == "healthcheck_failed"
    });
    burn.join().expect("the burn pin thread");

    // THE PIN OVER THE CORPSE NO-OPS — the same-preset short circuit;
    // restart is the verb that owns a corpse, the pin adds nothing.
    let (status, body) = post_json(&socket, "/pin", r#"{"names":["loner"]}"#);
    assert!(
        status.contains("200"),
        "a corpse root's re-pin is a no-op: {status} {body}"
    );
    assert!(body.contains(r#""pinned""#), "the receipt rides: {body}");
    wait_for_process(&socket, "loner", |p| p["state"].get("crashed").is_some());

    // The manual restart completes it.
    std::fs::write(&flip, b"ready").expect("the flip lands");
    let (status, _) = post_json_with_timeout(
        &socket,
        "/processes/loner/restart",
        "",
        Duration::from_secs(12),
    );
    assert!(status.contains("200"), "{status}");
    wait_for_process(&socket, "loner", |p| p["state"] == "alive");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// RE-PINNING A HOLD IS AN IDEMPOTENT NO-OP: the same-preset short
/// circuit fires on a `deps-failed` hold exactly as on any pinned
/// root — restart is the retry verb, the pin verb adds nothing.
#[test]
fn a_pin_over_a_deps_failed_hold_refuses_and_the_retry_verb_owns_the_hold() {
    let dir = std::env::temp_dir().join(format!("necro113-repin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: dead\n    cmd: /bin/sh\n    args: [-c, \"until [ -f {flip_path} ]; do sleep 0.1; done; echo dead-ready; sleep 30\"]\n    check:\n      log:\n        pattern: dead-ready\n        timeout: \"2s\"\n  - name: root\n    cmd: /usr/bin/true\n    depends_on: [dead]\n",
            socket.display(),
            flip_path = flip.display()
        ),
    )
    .expect("write the repin config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE STAGING, by verb: dead's check burns (the flip is absent —
    // its pin lands the corpse), root's pin walks against it and the
    // hold lands.
    let _ = post_json(&socket, "/pin", r#"{"names":["dead"]}"#);
    wait_for_process(&socket, "dead", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");
    let dead_restarts = summary(&processes(&socket), "dead")["restarts"].clone();

    // THE PIN ADDS NOTHING TO A HOLD: the re-pin resolves to the same
    // preset (a no-op registration — the world stands, nothing
    // respawns); the RETRY verb is what moves a hold.
    let (status, body) = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    assert!(
        status.contains("200"),
        "the re-pin lands as a no-op: {status} {body}"
    );
    std::thread::sleep(Duration::from_millis(700));
    let snapshot = processes(&socket);
    let root = summary(&snapshot, "root");
    let dead = summary(&snapshot, "dead");
    assert_eq!(root["state"], "deps-failed", "the hold stands: {root}");
    assert!(
        dead["state"].get("crashed").is_some(),
        "the held corpse stands: {dead}"
    );
    assert_eq!(
        dead["restarts"], dead_restarts,
        "the no-op pin raised nothing: {dead}"
    );

    // THE GOODBYE lays the hold down: the dying marks reach both nodes
    // (the hold childless — the quiet pass), and the settle waits for
    // the rest — the reply IS the banished-everywhere guarantee.
    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.contains("200"), "{status}");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut exited = false;
    while Instant::now() < deadline {
        if daemon.exited() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(exited, "the daemon exits after the settle");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE BATCH RITE SWEEPS THE HOLDS TOO: `restart-crashed` kicks every
/// `Crashed` corpse through the revive rite AND every `deps-failed`
/// hold through the retry command — the holds' own watchdogs run the
/// cascades, fully detached.
#[test]
fn the_batch_rite_sweeps_deps_failed_holds() {
    let dir = std::env::temp_dir().join(format!("necro113-batch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: corpse\n    cmd: /bin/sh\n    args: [-c, \"exit 7\"]\n  - name: dead\n    cmd: /bin/sh\n    args: [-c, \"until [ -f {flip_path} ]; do sleep 0.1; done; echo dead-ready; sleep 30\"]\n    check:\n      log:\n        pattern: dead-ready\n        timeout: \"2s\"\n  - name: root\n    cmd: /usr/bin/true\n    depends_on: [dead]\n",
            socket.display(),
            flip_path = flip.display()
        ),
    )
    .expect("write the batch config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // A pinned corpse (its child self-exits) and a pinned hold (its
    // dep cannot latch): dead's pin lands the burn-corpse FIRST, then
    // root's pin walks against the corpse — the gate refuses into the
    // hold.
    let _ = post_json(&socket, "/pin", r#"{"names":["corpse"]}"#);
    wait_for_process(&socket, "corpse", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["dead"]}"#);
    wait_for_process(&socket, "dead", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");

    // THE SWEEP — both legs kick; the flip lets both arcs complete.
    std::fs::write(&flip, b"ready").expect("the flip lands");
    let (status, body) = post_json(&socket, "/processes/restart-crashed", "");
    assert!(status.contains("200"), "{status} {body}");
    assert!(
        body.contains("\"corpse\"") && body.contains("\"root\""),
        "the receipt names both legs: {body}"
    );
    wait_for_process(&socket, "corpse", |p| p["state"] == "alive");
    wait_for_process(&socket, "dead", |p| p["state"] == "alive");
    wait_for_process(&socket, "root", |p| p["state"] == "alive");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE GHOST-NOTIFY WEDGE, end to end: a checked dep whose verdict the
/// retry's re-raise must be able to speak. `restart-crashed` claims the
/// hold (api) AND the corpse (postgres, through the rite); api's
/// watchdog's cascade flip then finds postgres already `Summoning` and
/// SKIPS — and a skipped `send_modify` still bumped postgres's state
/// version, so the rite's just-armed verdict evaluator saw a
/// "transition", retired, and postgres sat `rising` forever with api's
/// gate burning its whole window behind it. The skip must bump nothing:
/// the verdict burns on schedule and both legs settle.
#[test]
fn a_skipped_cascade_flip_never_stands_down_the_dep_verdict() {
    let dir = std::env::temp_dir().join(format!("necro113-ghost-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: api\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo api-ready; sleep 30\"]\n\
             \x20       depends_on: [postgres]\n\
             \x20 - name: postgres\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"sleep 30\"]\n\
             \x20       check:\n\
             \x20         log:\n\
             \x20           pattern: never-appears-anywhere\n\
             \x20           timeout: \"2s\"\n",
            socket.display()
        ),
    )
    .expect("write the ghost config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The pin: postgres rises and its verdict burns (2s) → crashed;
    // api's gate refuses on the terminal dep → deps-failed.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");

    // THE SWEEP: both legs claim; api's flip skips the already-claimed
    // dep; postgres re-raises through the rite and its verdict must
    // burn AGAIN (2s) instead of standing down.
    let (status, body) = post_json(&socket, "/processes/restart-crashed", "");
    assert!(status.contains("200"), "{status} {body}");

    // The pair may NEVER outlive the verdict window plus a poll-beat
    // of slack: `rising` held past ~8s means the evaluator retired.
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let snapshot = processes(&socket);
        let postgres = summary(&snapshot, "postgres");
        let rising = postgres["state"] == "rising";
        if !rising {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "postgres sat `rising` past its verdict window — the ghost \
             notify stood the evaluator down: {}",
            serde_json::to_string(&snapshot).expect("the snapshot prints")
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    wait_for_process(&socket, "postgres", |p| p["state"].get("crashed").is_some());
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE PIN-PATH TEMPO (the birth-grace capture's observable): the
/// preset announcement lands right after the validation — Phase One
/// populates the swapping root's selection with every other node —
/// but the retiring attempt's ladder walks the grace CAPTURED at that
/// announce (carried by the Retire event), so the kill walks the old
/// 1s though the new preset says 8s, and the NEW grace binds only
/// from the next kill. The announce never binds a grace to a kill.
#[test]
fn a_pin_preset_swap_kills_under_the_birth_grace() {
    let dir = std::env::temp_dir().join(format!("necro113-ptempo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        "server:\n  socket: {socket}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: immortal\n    default_pin_preset: old\n    presets:\n      - name: old\n        cmd: /bin/sh\n        args: [-c, \"trap '' TERM; echo tempo-verse-old; sleep 60\"]\n        stop_timeout: \"1s\"\n      - name: new\n        cmd: /bin/sh\n        args: [-c, \"trap '' TERM; echo tempo-verse-new; sleep 60\"]\n        stop_timeout: \"8s\"\n"
            .replace("{socket}", &socket.display().to_string()),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["immortal"]}"#);
    wait_for_process(&socket, "immortal", |p| p["state"] == "alive");

    // THE SWAP: `pin --preset new`. The kill walks the OLD 1s grace —
    // had the pre-populated selection bound the NEW grace to the kill,
    // the swap would have hung ~8s and blown this bound.
    let started = Instant::now();
    let (status, _) = post_json(&socket, "/pin", r#"{"names":["immortal"],"preset":"new"}"#);
    let swap_elapsed = started.elapsed();
    assert!(status.contains("200"), "the swap landed: {status}");
    assert!(
        swap_elapsed < Duration::from_secs(6),
        "the kill walked the OLD 1s grace, not the new 8s: {swap_elapsed:?}"
    );
    wait_for_process(&socket, "immortal", |p| {
        p["state"] == "alive" && p["active_preset"] == "new"
    });
    wait_for_dump(&socket, "immortal", "tempo-verse-new");

    // THE NEW GRACE BINDS FROM THE NEXT KILL: the unpin is
    // flip-and-await now — its reply lands at rest, AFTER the ladder —
    // so the grace's effect is the reply's ELAPSED: ~8s (the ladder
    // waits the full window before the SIGKILL), far past the old 1s.
    let started = Instant::now();
    let (status, _) = post_json_with_timeout(
        &socket,
        "/unpin",
        r#"{"names":["immortal"]}"#,
        Duration::from_secs(20),
    );
    let unpin_elapsed = started.elapsed();
    assert!(status.contains("200"), "the unpin landed: {status}");
    assert!(
        unpin_elapsed >= Duration::from_secs(7),
        "the unpin's ladder walked the NEW 8s grace: {unpin_elapsed:?}"
    );
    wait_for_process(&socket, "immortal", |p| p["state"] == "banished");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FILE-CHANGE VOICE: the process-level `env_file`
/// feeds the running selection — a settled edit restarts IN PLACE,
/// the fresh raise separator names the cause (`spawn #N
/// (file-change)`), the fresh attempt RE-READS the file at raise (the
/// child prints the NEW value — env resolution is spawn-time), and
/// the retire ruling holds: no death banner, `last_death` untouched —
/// the raise banner IS the boundary.
#[test]
fn an_env_file_edit_restarts_the_running_selection_under_the_file_change_voice() {
    let dir = std::env::temp_dir().join(format!("necro114-voice-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let env_file = dir.join("feeder.env");
    std::fs::write(&env_file, "VERSE=old-verse\n").expect("write the env file");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: feeder\n    cmd: {poltergeist}\n    args: [--stdout-text, \"$VERSE\", --stdout-every, \"200\"]\n    env_file: ./feeder.env\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["feeder"]}"#);
    wait_for_process(&socket, "feeder", |p| p["state"] == "alive");
    wait_for_dump(&socket, "feeder", "old-verse");

    // THE EDIT: the watched file changes under the running attempt.
    std::fs::write(&env_file, "VERSE=new-verse\n").expect("rewrite the env file");
    wait_for_process(&socket, "feeder", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });

    // THE VOICE NAMES THE CAUSE, THE VALUE IS FRESH: the raise
    // separator speaks `file-change`, the child prints the NEW verse
    // (the re-read at raise).
    let dump = wait_for_dump(&socket, "feeder", "new-verse");
    assert!(
        dump.contains("spawn #2 (file-change)"),
        "the raise voice names the cause: {dump}"
    );

    // THE RETIRE RULING: the retiring attempt wrote no death banner
    // and recorded nothing — `last_death` is still `null`.
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "feeder");
    assert_eq!(row["restarts"], 1, "exactly one in-place restart: {row}");
    assert!(
        row["last_death"].is_null(),
        "the file-change retire records no death: {row}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE UNSELECTED FEEDER (the classification's scope): an env_file feeding only
/// UNSELECTED presets does NOTHING at edit time — env resolution is
/// at-spawn, so no restart, the attempt byte-identical — and the
/// later swap reads the fresh file naturally (a note, not even a
/// swap... and not even that on the wire).
#[test]
fn an_unselected_preset_env_file_edit_does_nothing_until_a_swap() {
    let dir = std::env::temp_dir().join(format!("necro114-unsel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let prod_env = dir.join("prod.env");
    let stage_env = dir.join("staging.env");
    std::fs::write(&prod_env, "VERSE=prod-one\n").expect("write prod's env");
    std::fs::write(&stage_env, "VERSE=stage-one\n").expect("write staging's env");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: split\n    default_pin_preset: prod\n    presets:\n      - name: prod\n        cmd: {poltergeist}\n        args: [--stdout-text, \"$VERSE\", --stdout-every, \"200\"]\n        env_file: ./prod.env\n      - name: staging\n        cmd: {poltergeist}\n        args: [--stdout-text, \"$VERSE\", --stdout-every, \"200\"]\n        env_file: ./staging.env\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["split"]}"#);
    wait_for_process(&socket, "split", |p| p["state"] == "alive");
    wait_for_dump(&socket, "split", "prod-one");

    // THE UNSELECTED EDIT: staging's file changes under prod's run.
    std::fs::write(&stage_env, "VERSE=stage-two\n").expect("rewrite staging's env");
    // Longer than the debounce window: nothing classifies.
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "split");
    assert_eq!(
        row["restarts"], 0,
        "no restart from an unselected feed: {row}"
    );
    assert_eq!(row["state"], "alive");
    let dump = get(&socket, "/processes/split/output").1;
    assert!(
        !dump.contains("stage-two"),
        "the running attempt is byte-identical: {dump}"
    );

    // THE SWAP READS FRESH: the preset swap's raise re-resolves and
    // re-reads — the new value flows with no further machinery.
    let (status, _) = post_json(&socket, "/pin", r#"{"names":["split"],"preset":"staging"}"#);
    assert!(status.contains("200"), "the swap landed: {status}");
    wait_for_process(&socket, "split", |p| {
        p["state"] == "alive" && p["restarts"] == 1 && p["active_preset"] == "staging"
    });
    let dump = wait_for_dump(&socket, "split", "stage-two");
    assert!(
        dump.contains("spawn #2 (preset-swap)"),
        "the swap speaks its own voice, not file-change: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FILE-CHANGE TEMPO: the file-change restart is the
/// restart family — the retiring attempt dies under the grace it was
/// BORN under. A silent sync-only edit (stop_timeout 1s → 8s, no
/// restart) moves the FUTURE grace; the first file-change kill still
/// walks the old 1s (fast), and the fresh attempt's birth binds the
/// new 8s — the second file-change kill walks it (slow). The grace
/// never binds backwards.
#[test]
fn a_file_change_restart_kills_under_the_birth_grace() {
    let dir = std::env::temp_dir().join(format!("necro114-tempo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let env_file = dir.join("tempo.env");
    std::fs::write(&env_file, "EDITION=one\n").expect("write the env file");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: immortal\n    cmd: /bin/sh\n    args: [-c, \"trap '' TERM; echo verse-$EDITION; sleep 60\"]\n    env_file: ./tempo.env\n    stop_timeout: \"1s\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["immortal"]}"#);
    wait_for_process(&socket, "immortal", |p| p["state"] == "alive");
    wait_for_dump(&socket, "immortal", "verse-one");

    // THE SILENT SYNC: stop_timeout 1s → 8s is the sync-only
    // family — the apply restarts NOTHING.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    std::fs::write(
        &config,
        edited.replace("stop_timeout: \"1s\"", "stop_timeout: \"8s\""),
    )
    .expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the sync-only family restarts nothing: {body}"
    );

    // THE FIRST FILE-CHANGE RESTART: the kill walks the OLD 1s grace
    // (the child ignores TERM, so the ladder must escalate after it) —
    // had the new 8s bound the kill, the restart would have hung ~8s.
    let started = Instant::now();
    std::fs::write(&env_file, "EDITION=two\n").expect("rewrite the env file");
    wait_for_process(&socket, "immortal", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let first = started.elapsed();
    assert!(
        first < Duration::from_secs(6),
        "the kill walked the OLD 1s grace, not the new 8s: {first:?}"
    );
    wait_for_dump(&socket, "immortal", "verse-two");

    // THE NEW GRACE BINDS FROM THE NEXT KILL: the fresh attempt was
    // born under 8s — the second file-change kill walks it (the child
    // still ignores TERM; the ladder waits the full window).
    let started = Instant::now();
    std::fs::write(&env_file, "EDITION=three\n").expect("rewrite the env file");
    let deadline = Instant::now() + Duration::from_secs(20);
    let second;
    loop {
        let snapshot = processes(&socket);
        let row = summary(&snapshot, "immortal");
        if row["state"] == "alive" && row["restarts"] == 2 {
            second = started.elapsed();
            break;
        }
        assert!(Instant::now() < deadline, "the second restart never landed");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        second >= Duration::from_secs(7),
        "the kill walked the NEW 8s grace: {second:?}"
    );
    wait_for_dump(&socket, "immortal", "verse-three");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DEBOUNCE (one edit = one classification): rapid successive
/// edits fold into ONE settled observe — ONE restart — and the raise
/// re-reads the file at raise time, so the fresh attempt prints the
/// NEWEST verse.
#[test]
fn rapid_env_file_edits_land_one_restart() {
    let dir = std::env::temp_dir().join(format!("necro114-debounce-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let env_file = dir.join("storm.env");
    std::fs::write(&env_file, "VERSE=storm-zero\n").expect("write the env file");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: storm\n    cmd: {poltergeist}\n    args: [--stdout-text, \"$VERSE\", --stdout-every, \"200\"]\n    env_file: ./storm.env\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["storm"]}"#);
    wait_for_process(&socket, "storm", |p| p["state"] == "alive");

    // THE STORM: two edits inside the debounce window.
    std::fs::write(&env_file, "VERSE=storm-one\n").expect("first edit");
    std::thread::sleep(Duration::from_millis(80));
    std::fs::write(&env_file, "VERSE=storm-two\n").expect("second edit");
    wait_for_process(&socket, "storm", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    // Past any second debounce: still exactly one restart.
    std::thread::sleep(Duration::from_millis(700));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "storm");
    assert_eq!(row["restarts"], 1, "one edit batch = one restart: {row}");
    // THE RAISE READS THE NEWEST CONTENT: env resolution is at raise.
    wait_for_dump(&socket, "storm", "storm-two");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FAILURE POSTURE: a DELETED env_file is not an event the
/// watcher acts on — the running attempt is untouched (the deletion
/// surfaces only when it matters, at the next raise) — and the next
/// raise fails through the existing spawn-failure family, the daemon
/// unbothered.
#[test]
fn a_deleted_env_file_surfaces_only_at_the_next_raise() {
    let dir = std::env::temp_dir().join(format!("necro114-del-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let env_file = dir.join("gone.env");
    std::fs::write(&env_file, "VERSE=last-verse\n").expect("write the env file");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: fragile\n    cmd: {poltergeist}\n    args: [--stdout-text, \"$VERSE\", --stdout-every, \"200\"]\n    env_file: ./gone.env\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["fragile"]}"#);
    wait_for_process(&socket, "fragile", |p| p["state"] == "alive");
    wait_for_dump(&socket, "fragile", "last-verse");

    // THE DELETION: no restart — the watcher classifies existing
    // files only; the running attempt keeps its already-loaded env.
    std::fs::remove_file(&env_file).expect("delete the env file");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "fragile");
    assert_eq!(row["restarts"], 0, "a deletion restarts nothing: {row}");
    assert_eq!(row["state"], "alive");

    // THE NEXT RAISE FAILS THROUGH THE EXISTING FAMILY: the user's
    // restart commands the walk, the raise fails (the unreadable
    // env_file is a spawn error), and the refusal table's spawn row
    // lands the corpse. The receipt answers at once; the file's name
    // rides the daemon's own narration (asserted at the tail).
    let (status, body) = post_json(&socket, "/processes/fragile/restart", "");
    assert!(
        status.contains("200"),
        "the verb commands — the receipt answers: {status} {body}"
    );
    wait_for_process(&socket, "fragile", |p| {
        p["state"].get("crashed") == Some(&serde_json::json!("spawn_failed"))
    });

    // THE DAEMON IS UNBOTHERED: the surface still answers.
    let (status, _) = get(&socket, "/processes");
    assert!(status.contains("200"));

    // The spawn error's own narration names the file.
    let _ = post_json(&socket, "/shutdown", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "the daemon never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut log = Vec::new();
    std::io::Read::read_to_end(&mut daemon.stderr(), &mut log).expect("read the daemon log");
    std::io::Read::read_to_end(&mut daemon.stdout(), &mut log).expect("read the daemon log");
    let log = String::from_utf8_lossy(&log).into_owned();
    assert!(
        log.contains("gone.env"),
        "the spawn error names the missing file in the log: {log}"
    );
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE MOVED RESOLUTION: an apply that changes an expansion input
/// (the process env map) moves a resolved env_file path — the
/// classification restarts for the env change itself (the `config-apply` voice), the
/// fresh attempt reads the NEW file (re-resolution at raise), AND the
/// watcher follows: the newly resolved path's edits restart
/// (`file-change`), the abandoned path's edits do nothing.
#[test]
fn an_apply_moving_a_resolved_env_file_path_moves_the_watch_with_it() {
    let dir = std::env::temp_dir().join(format!("necro114-move-{}", std::process::id()));
    let dir1 = dir.join("home-one");
    let dir2 = dir.join("home-two");
    std::fs::create_dir_all(&dir1).expect("create dir one");
    std::fs::create_dir_all(&dir2).expect("create dir two");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(dir1.join("live.env"), "VERSE=base-one\n").expect("write file one");
    std::fs::write(dir2.join("live.env"), "VERSE=base-two\n").expect("write file two");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: mover\n    presets:\n      - name: only\n        cmd: {poltergeist}\n        args: [--stdout-text, \"$VERSE\", --stdout-every, \"200\"]\n        env_file: $ENV_BASE/live.env\n    env:\n      ENV_BASE: {}\n",
            socket.display(),
            dir1.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["mover"]}"#);
    wait_for_process(&socket, "mover", |p| p["state"] == "alive");
    wait_for_dump(&socket, "mover", "base-one");

    // THE MOVE: ENV_BASE points at dir two — an env-map change is an
    // execution change (the restart classification): the apply restarts in place under
    // its own voice, and the raise re-resolves the path (now dir
    // two's file).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    std::fs::write(
        &config,
        edited.replace("ENV_BASE: ", "ENV_BASE_MOVED: ").replace(
            &format!("      ENV_BASE_MOVED: {}", dir1.display()),
            &format!(
                "      ENV_BASE_MOVED: {}\n      ENV_BASE: {}",
                dir1.display(),
                dir2.display()
            ),
        ),
    )
    .expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":["mover"]"#),
        "the env change restarts per the classification: {body}"
    );
    wait_for_process(&socket, "mover", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    // THE RAISE RE-RESOLVED: the fresh attempt reads dir two's file.
    // The apply's walk is detached — under full-suite load its raise
    // can lag; this poll is generous.
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let dump = get(&socket, "/processes/mover/output").1;
        if dump.contains("base-two") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the re-resolved raise never read dir two's file"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // THE WATCH FOLLOWED: the NEWLY resolved path's edit restarts
    // under the file-change voice.
    std::fs::write(dir2.join("live.env"), "VERSE=base-three\n").expect("edit the new path");
    wait_for_process(&socket, "mover", |p| {
        p["state"] == "alive" && p["restarts"] == 2
    });
    let dump = wait_for_dump(&socket, "mover", "base-three");
    assert!(
        dump.contains("spawn #3 (file-change)"),
        "the followed watch speaks the file-change voice: {dump}"
    );

    // THE ABANDONED PATH IS UNWATCHED: dir one's file edits to
    // nothing — the resolution no longer names it.
    std::fs::write(dir1.join("live.env"), "VERSE=stale-verse\n").expect("edit the old path");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "mover");
    assert_eq!(row["restarts"], 2, "the abandoned path is unwatched: {row}");
    let dump = get(&socket, "/processes/mover/output").1;
    assert!(
        !dump.contains("stale-verse"),
        "no stale verse flowed: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

// ---- the `watchs` field (generic watchables) ----

/// THE DEV LOOP (the point of the watchs family): a process-level
/// `watchs` path feeds the running selection — a settled edit to the
/// app's own config restarts it IN PLACE under the `file-change`
/// voice, the raise separator names the cause, and the retire ruling
/// holds (no death banner, `last_death` untouched).
#[test]
fn a_watchs_edit_restarts_the_running_app_under_the_file_change_voice() {
    let dir = std::env::temp_dir().join(format!("necro115-dev-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let app_conf = dir.join("app.conf");
    std::fs::write(&app_conf, "setting=one\n").expect("write the app config");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: app\n    cmd: {poltergeist}\n    args: [--stdout-text, boot-verse, --stdout-every, \"200\"]\n    watchs: [./app.conf]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["app"]}"#);
    wait_for_process(&socket, "app", |p| p["state"] == "alive");
    wait_for_dump(&socket, "app", "boot-verse");

    // THE EDIT: the watched app-config file changes under the run.
    std::fs::write(&app_conf, "setting=two\n").expect("rewrite the app config");
    wait_for_process(&socket, "app", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });

    // THE VOICE NAMES THE CAUSE; THE RETIRE RULING HOLDS.
    let dump = wait_for_dump(&socket, "app", "spawn #2 (file-change)");
    assert!(
        dump.contains("spawn #2 (file-change)"),
        "the dev-loop restart speaks the file-change voice: {dump}"
    );
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "app");
    assert_eq!(row["restarts"], 1, "exactly one in-place restart: {row}");
    assert!(
        row["last_death"].is_null(),
        "the file-change retire records no death: {row}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE UNSELECTED WATCHS (the selection scope): the watcher only
/// follows the SELECTED set — an edit to an unselected preset's
/// `watchs` path does nothing at runtime (the attempt is
/// byte-identical), and the later swap's raise picks the list up
/// naturally.
#[test]
fn an_unselected_preset_watchs_edit_does_nothing_until_a_swap() {
    let dir = std::env::temp_dir().join(format!("necro115-unsel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let side_conf = dir.join("side.conf");
    std::fs::write(&side_conf, "side=one\n").expect("write the side config");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: split\n    default_pin_preset: sel\n    presets:\n      - name: sel\n        cmd: {poltergeist}\n        args: [--stdout-text, sel-verse, --stdout-every, \"200\"]\n      - name: side\n        cmd: {poltergeist}\n        args: [--stdout-text, side-verse, --stdout-every, \"200\"]\n        watchs: [./side.conf]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["split"]}"#);
    wait_for_process(&socket, "split", |p| p["state"] == "alive");
    wait_for_dump(&socket, "split", "sel-verse");

    // THE UNSELECTED EDIT: side's watched file changes under sel's run.
    std::fs::write(&side_conf, "side=two\n").expect("rewrite the side config");
    // Longer than the debounce window: nothing classifies.
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "split");
    assert_eq!(
        row["restarts"], 0,
        "no restart from an unselected list: {row}"
    );
    assert_eq!(row["state"], "alive");
    let dump = get(&socket, "/processes/split/output").1;
    assert!(
        !dump.contains("file-change"),
        "the running attempt is byte-identical: {dump}"
    );

    // THE SWAP FOLLOWS THE NEW SELECTION: side's list takes over, and
    // the SAME file's next edit now restarts under the voice.
    let (status, _) = post_json(&socket, "/pin", r#"{"names":["split"],"preset":"side"}"#);
    assert!(status.contains("200"), "the swap landed: {status}");
    wait_for_process(&socket, "split", |p| {
        p["state"] == "alive" && p["restarts"] == 1 && p["active_preset"] == "side"
    });
    let dump = wait_for_dump(&socket, "split", "side-verse");
    assert!(
        dump.contains("spawn #2 (preset-swap)"),
        "the swap speaks its own voice: {dump}"
    );
    std::fs::write(&side_conf, "side=three\n").expect("rewrite the side config again");
    wait_for_process(&socket, "split", |p| {
        p["state"] == "alive" && p["restarts"] == 2
    });
    let dump = wait_for_dump(&socket, "split", "spawn #3 (file-change)");
    assert!(
        dump.contains("spawn #3 (file-change)"),
        "the swapped-in selection's watchs feed the voice: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FIELD EDIT IS A CONFIG SYNC: editing the `watchs`
/// field itself restarts NOTHING — the running attempt is untouched —
/// and the watcher RE-TARGETS: the new path's edit now restarts under
/// the voice, the old path's no longer does.
#[test]
fn a_watchs_field_edit_retargets_the_watcher_without_a_restart() {
    let dir = std::env::temp_dir().join(format!("necro115-retgt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let old_conf = dir.join("old.conf");
    let new_conf = dir.join("new.conf");
    std::fs::write(&old_conf, "old=one\n").expect("write the old config");
    std::fs::write(&new_conf, "new=one\n").expect("write the new config");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: retarget\n    cmd: {poltergeist}\n    args: [--stdout-text, tgt-verse, --stdout-every, \"200\"]\n    watchs: [./old.conf]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["retarget"]}"#);
    wait_for_process(&socket, "retarget", |p| p["state"] == "alive");
    wait_for_dump(&socket, "retarget", "tgt-verse");

    // THE FIELD EDIT: watchs moves from old.conf to new.conf — a
    // config sync, never a restart (watchs is not an execution field).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    std::fs::write(&config, edited.replace("[./old.conf]", "[./new.conf]"))
        .expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "a watchs field edit restarts nothing (config sync): {body}"
    );
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "retarget");
    assert_eq!(row["restarts"], 0, "the attempt is untouched: {row}");
    assert_eq!(row["state"], "alive");

    // THE RE-TARGET, NEW SIDE: the fresh declaration watches from now
    // on — new.conf's edit restarts under the voice.
    std::fs::write(&new_conf, "new=two\n").expect("rewrite the new config");
    wait_for_process(&socket, "retarget", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let dump = wait_for_dump(&socket, "retarget", "spawn #2 (file-change)");
    assert!(
        dump.contains("spawn #2 (file-change)"),
        "the new path's edit restarts: {dump}"
    );

    // THE RE-TARGET, OLD SIDE: the abandoned path edits to nothing —
    // the declaration no longer names it.
    std::fs::write(&old_conf, "old=two\n").expect("rewrite the old config");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "retarget");
    assert_eq!(row["restarts"], 1, "the abandoned path is unwatched: {row}");
    let dump = get(&socket, "/processes/retarget/output").1;
    assert!(
        !dump.contains("spawn #3"),
        "no restart from the old path: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SWAP RE-TARGETS (the selection scope, both sides): two presets,
/// each with its own `watchs` — the watcher follows the selection, so
/// after the swap the NEW selection's file restarts the process and
/// the abandoned selection's file edits to nothing.
#[test]
fn a_preset_swap_retargets_the_watcher_to_the_new_selection() {
    let dir = std::env::temp_dir().join(format!("necro115-swap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let a_conf = dir.join("a.conf");
    let b_conf = dir.join("b.conf");
    std::fs::write(&a_conf, "a=one\n").expect("write a's config");
    std::fs::write(&b_conf, "b=one\n").expect("write b's config");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: swapper\n    default_pin_preset: alpha\n    watchs: [./shared.conf]\n    presets:\n      - name: alpha\n        cmd: {poltergeist}\n        args: [--stdout-text, a-verse, --stdout-every, \"200\"]\n        watchs: [./a.conf]\n      - name: beta\n        cmd: {poltergeist}\n        args: [--stdout-text, b-verse, --stdout-every, \"200\"]\n        watchs: [./b.conf]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    let shared_conf = dir.join("shared.conf");
    std::fs::write(&shared_conf, "shared=one\n").expect("write the shared config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["swapper"]}"#);
    wait_for_process(&socket, "swapper", |p| p["state"] == "alive");
    wait_for_dump(&socket, "swapper", "a-verse");

    // UNDER ALPHA: beta's file edits to nothing; the process-level
    // shared file restarts (it feeds every selection).
    std::fs::write(&b_conf, "b=two\n").expect("rewrite b's config");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "swapper");
    assert_eq!(row["restarts"], 0, "beta's list is unwatched: {row}");
    std::fs::write(&shared_conf, "shared=two\n").expect("rewrite the shared config");
    wait_for_process(&socket, "swapper", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let dump = wait_for_dump(&socket, "swapper", "spawn #2 (file-change)");
    assert!(
        dump.contains("spawn #2 (file-change)"),
        "the process-level list feeds every selection: {dump}"
    );

    // THE SWAP: beta's list takes over — alpha's file edits to
    // nothing, beta's file now restarts.
    let (status, _) = post_json(&socket, "/pin", r#"{"names":["swapper"],"preset":"beta"}"#);
    assert!(status.contains("200"), "the swap landed: {status}");
    wait_for_process(&socket, "swapper", |p| {
        p["state"] == "alive" && p["restarts"] == 2 && p["active_preset"] == "beta"
    });
    std::fs::write(&a_conf, "a=two\n").expect("rewrite a's config");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "swapper");
    assert_eq!(row["restarts"], 2, "alpha's list is unwatched now: {row}");
    std::fs::write(&b_conf, "b=three\n").expect("rewrite b's config again");
    wait_for_process(&socket, "swapper", |p| {
        p["state"] == "alive" && p["restarts"] == 3
    });
    let dump = wait_for_dump(&socket, "swapper", "spawn #4 (file-change)");
    assert!(
        dump.contains("spawn #4 (file-change)"),
        "the new selection's list feeds the voice: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE RESOLUTION (both levels, their own layers): a process-level
/// watchs path expands against the daemon env + the process env
/// layers, a preset-level one against the completed agg (the preset's
/// own env feeds its own fields) — each file's edit restarts under
/// the voice.
#[test]
fn a_watchs_path_expands_its_env_references_at_both_levels() {
    let dir = std::env::temp_dir().join(format!("necro115-exp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let proc_conf = dir.join("proc.conf");
    let preset_conf = dir.join("preset.conf");
    std::fs::write(&proc_conf, "p=one\n").expect("write the process config");
    std::fs::write(&preset_conf, "q=one\n").expect("write the preset config");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: expand\n    env:\n      PROC_VAR: {}\n    watchs: [$PROC_VAR/proc.conf]\n    presets:\n      - name: only\n        cmd: {poltergeist}\n        args: [--stdout-text, exp-verse, --stdout-every, \"200\"]\n        env:\n          PRESET_VAR: {}\n        watchs: [$PRESET_VAR/preset.conf]\n",
            socket.display(),
            dir.display(),
            dir.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["expand"]}"#);
    wait_for_process(&socket, "expand", |p| p["state"] == "alive");
    wait_for_dump(&socket, "expand", "exp-verse");

    // THE PROCESS-LEVEL PATH: $PROC_VAR resolved through the process
    // env map — its file's edit restarts.
    std::fs::write(&proc_conf, "p=two\n").expect("rewrite the process config");
    wait_for_process(&socket, "expand", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let dump = wait_for_dump(&socket, "expand", "spawn #2 (file-change)");
    assert!(
        dump.contains("spawn #2 (file-change)"),
        "the process-level path resolved and restarts: {dump}"
    );

    // THE PRESET-LEVEL PATH: $PRESET_VAR resolved through the preset's
    // own env map — its file's edit restarts too.
    std::fs::write(&preset_conf, "q=two\n").expect("rewrite the preset config");
    wait_for_process(&socket, "expand", |p| {
        p["state"] == "alive" && p["restarts"] == 2
    });
    let dump = wait_for_dump(&socket, "expand", "spawn #3 (file-change)");
    assert!(
        dump.contains("spawn #3 (file-change)"),
        "the preset-level path resolved and restarts: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE MOVED RESOLUTION (a restart and a config sync in one apply, each on its
/// own subject): an env change that moves a RESOLVED watchs path
/// carries ITS OWN classified restart (the env is an execution field —
/// the `config-apply` voice), and the watcher re-targets onto the
/// newly resolved set with no restart of its own (config sync): the new
/// path's edit now restarts, the old path's no longer does.
#[test]
fn an_env_change_moving_a_resolved_watchs_path_retargets_through_the_apply() {
    let dir = std::env::temp_dir().join(format!("necro115-move-{}", std::process::id()));
    let dir1 = dir.join("home-one");
    let dir2 = dir.join("home-two");
    std::fs::create_dir_all(&dir1).expect("create dir one");
    std::fs::create_dir_all(&dir2).expect("create dir two");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(dir1.join("app.conf"), "a=one\n").expect("write file one");
    std::fs::write(dir2.join("app.conf"), "a=two\n").expect("write file two");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: wmover\n    cmd: {poltergeist}\n    args: [--stdout-text, wm-verse, --stdout-every, \"200\"]\n    watchs: [$BASE/app.conf]\n    env:\n      BASE: {}\n",
            socket.display(),
            dir1.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["wmover"]}"#);
    wait_for_process(&socket, "wmover", |p| p["state"] == "alive");
    wait_for_dump(&socket, "wmover", "wm-verse");

    // THE MOVE: BASE points at dir two — an env-map change is an
    // execution change (the restart classification): the apply restarts in place under
    // its own voice. The WATCHS subject moves silently alongside
    // (config sync): no restart of its own, the watcher re-derives onto
    // dir two's file with the raise's fresh resolution.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    std::fs::write(
        &config,
        edited.replace(
            &format!("BASE: {}", dir1.display()),
            &format!("BASE: {}", dir2.display()),
        ),
    )
    .expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":["wmover"]"#),
        "the env change restarts per the classification: {body}"
    );
    wait_for_process(&socket, "wmover", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let dump = wait_for_dump(&socket, "wmover", "spawn #2 (config-apply)");
    assert!(
        dump.contains("spawn #2 (config-apply)"),
        "the env restart speaks the apply's voice, not file-change: {dump}"
    );

    // THE RE-TARGET, NEW SIDE: dir two's file now feeds the voice.
    std::fs::write(dir2.join("app.conf"), "a=three\n").expect("rewrite file two");
    wait_for_process(&socket, "wmover", |p| {
        p["state"] == "alive" && p["restarts"] == 2
    });
    let dump = wait_for_dump(&socket, "wmover", "spawn #3 (file-change)");
    assert!(
        dump.contains("spawn #3 (file-change)"),
        "the moved-to path's edit restarts: {dump}"
    );

    // THE RE-TARGET, OLD SIDE: dir one's file edits to nothing — the
    // resolution no longer names it.
    std::fs::write(dir1.join("app.conf"), "a=stale\n").expect("edit the old path");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = processes(&socket);
    let row = summary(&snapshot, "wmover");
    assert_eq!(row["restarts"], 2, "the abandoned path is unwatched: {row}");
    let dump = get(&socket, "/processes/wmover/output").1;
    assert!(
        !dump.contains("spawn #4"),
        "no restart from the old path: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

// ── the config verb family: verify, apply, discard, rescan ──
//
// The verbs ride the REAL binary as a child process against the REAL
// daemon (the config endpoints' client face). The daemon-bound four
// share the does-nothing posture: one probe, no summon — no daemon,
// the note, exit 0, nothing rose. `verify` is the family's one
// fallback (the file alone is judged by the boot pipeline). The
// rescan is the accidental-discard rescue: the ledger's discard never
// moves the no-op gate's baseline, so the manual stroke re-derives
// exactly what was dropped.

/// A CLI run of one config-family verb against the test's config.
fn run_config_verb(home: &Path, config: &Path, args: &[&str]) -> std::process::Output {
    let mut argv = vec!["config"];
    argv.extend_from_slice(args);
    argv.push("--config");
    argv.push(config.to_str().expect("utf-8 temp dir"));
    run_cli(home, &argv)
}

/// The family's shared fixture: the ledger config (runner, idler,
/// third) in its own temp dir.
fn config_verb_world(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("necro116-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);
    (dir, socket, config)
}

/// `config verify`'s first two faces against a live daemon: NONE
/// (valid, nothing pending) and PENDING (valid, the digest) — both
/// exit 0, the scriptable law.
#[test]
fn config_verify_reports_the_none_and_pending_faces() {
    let (dir, socket, config) = config_verb_world("verify-faces");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // NONE: the boot config is respected, nothing awaits.
    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("config ok — nothing pending"),
        "the none face: {stdout}"
    );

    // PENDING: the edit lands, the digest rides the face.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("runner-verse", "runner-verse-2");
    std::fs::write(&config, edited).expect("rewrite the config");
    let pending = wait_for_pending(&socket);
    let digest = pending["pending"]["digest"].as_str().expect("the digest");

    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("a change is pending") && stdout.contains(digest),
        "the pending face names the digest {digest}: {stdout}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `config verify`'s ERROR face: a broken file's pending speaks the
/// loader's verdict VERBATIM on stderr and exits NON-ZERO — the same
/// text the `ConfigChanged` event carried.
#[test]
fn config_verify_speaks_the_broken_verdict_verbatim() {
    let (dir, socket, config) = config_verb_world("verify-error");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The break: a junk field in a process (the peekable client
    // surface still resolves the socket, so the verb reaches the
    // daemon and the daemon's ledger holds the full verdict).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        "  - name: runner\n    cmd: ",
        "  - name: runner\n    junk_field: 1\n    cmd: ",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    let pending = wait_for_pending_where(&socket, |p| p["pending"]["status"] == "error");
    let message = pending["pending"]["message"].as_str().expect("the verdict");

    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(message),
        "the verdict verbatim on stderr: {stderr}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `config verify` with NO daemon: the file alone is judged by the
/// boot pipeline — a valid file is the clean face (exit 0), a broken
/// file speaks its verdict and exits non-zero. Nothing summoned.
#[test]
fn config_verify_without_a_daemon_judges_the_file_alone() {
    let (dir, socket, config) = config_verb_world("verify-solo");

    // Valid file, no daemon: the clean face.
    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("config ok — nothing pending"),
        "the file-alone verdict: {stdout}"
    );

    // The broken file: the loader's verdict, exit non-zero.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        "  - name: runner\n    cmd: ",
        "  - name: runner\n    junk_field: 1\n    cmd: ",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown field"), "the verdict: {stderr}");

    // NOTHING rose to answer either run.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!socket.exists(), "verify never summons a daemon");

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `config apply` through the verb: the diff runs over the catalog —
/// the receipt names the digest and every non-empty class, the
/// pending is spent, and a running execution change really restarted
/// in place (the fresh verse on screen).
#[test]
fn config_apply_runs_the_diff_through_the_verb() {
    let (dir, socket, config) = config_verb_world("apply-verb");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["runner"]}"#);
    wait_for_process(&socket, "runner", |p| p["state"] == "alive");
    wait_for_dump(&socket, "runner", "runner-verse");

    // The edit: a running execution change (runner's verse) and a
    // rename (third → newcomer: a release + an install).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("runner-verse", "runner-verse-2");
    let edited = edited.replace("  - name: third\n", "  - name: newcomer\n");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);

    let output = run_config_verb(&dir, &config, &["apply"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("config applied (digest"),
        "the receipt: {stdout}"
    );
    assert!(stdout.contains("released: third"), "the release: {stdout}");
    assert!(
        stdout.contains("restarted: runner"),
        "the restart: {stdout}"
    );
    assert!(stdout.contains("added: newcomer"), "the install: {stdout}");

    // The pending is spent; the restart really happened.
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains(r#""none""#), "the pending spent: {body}");
    wait_for_dump(&socket, "runner", "runner-verse-2");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `config discard` through the verb: the pending is thrown away (the
/// file untouched), and the family's 409s — apply and discard with
/// nothing pending — render as the themed refusal, exit non-zero.
#[test]
fn config_discard_runs_through_the_verb_and_the_refusals_are_themed() {
    let (dir, socket, config) = config_verb_world("discard-verb");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The 409 with nothing pending: the themed refusal, exit 1.
    let output = run_config_verb(&dir, &config, &["apply"]);
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no pending config change"),
        "apply's refusal: {stderr}"
    );

    // The discard through the verb: exit 0, the pending spent.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("idler-verse", "idler-verse-2");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let output = run_config_verb(&dir, &config, &["discard"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("config change discarded"), "{stdout}");
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains(r#""none""#), "the pending spent: {body}");

    // The second discard: the same themed refusal.
    let output = run_config_verb(&dir, &config, &["discard"]);
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no pending config change"),
        "discard's refusal: {stderr}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE ACCIDENTAL-DISCARD RESCUE: a pending discarded by accident is
/// re-derived by `config rescan` — the SAME digest — and the rescued
/// pending is appliable through the verb. The ledger's law end to
/// end: the discard never moves the no-op gate's baseline.
#[test]
fn config_rescan_rescues_a_discarded_pending() {
    let (dir, socket, config) = config_verb_world("rescan-rescue");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The edit, the pending, the accidental discard.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("runner-verse", "runner-verse-2");
    std::fs::write(&config, edited).expect("rewrite the config");
    let pending = wait_for_pending(&socket);
    let digest = pending["pending"]["digest"].as_str().expect("the digest");
    let output = run_config_verb(&dir, &config, &["discard"]);
    assert!(output.status.success(), "{:?}", output.status);
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains(r#""none""#), "discarded: {body}");

    // THE RESCUE: the same pending, the same digest.
    let output = run_config_verb(&dir, &config, &["rescan"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("a change is pending") && stdout.contains(digest),
        "the rescue re-derives {digest}: {stdout}"
    );

    // The rescued pending is appliable — the loop closes.
    let output = run_config_verb(&dir, &config, &["apply"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("config applied"), "{stdout}");
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains(r#""none""#), "the pending spent: {body}");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The in-sync silence: a rescan with nothing new answers the clean
/// face and announces NOTHING on the lifecycle hub — the watcher's
/// own no-op gate, firing for the manual stroke.
#[test]
fn config_rescan_in_sync_is_silent() {
    let (dir, socket, config) = config_verb_world("rescan-silent");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The lifecycle stream listens BEFORE the stroke.
    let (mut stream, _) = open_sse(&socket, "/sse/events");

    let output = run_config_verb(&dir, &config, &["rescan"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("config ok — nothing pending"),
        "the in-sync face: {stdout}"
    );

    // SILENCE: no `config_changed` rode the hub (the daemon respects
    // the file; the gate answers none). The house nothing-happens
    // window, then the tolerant reader.
    std::thread::sleep(Duration::from_millis(900));
    let frame = read_frame_tolerant(&mut stream);
    assert!(
        !matches!(&frame, Some(text) if text.contains("config_changed")),
        "the in-sync rescan announced nothing: {frame:?}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A discarded ERROR pending is rescued verbatim: the rescan
/// re-derives the broken file's verdict — the same loader's words —
/// and the daemon's pending face shows the error again.
#[test]
fn config_rescan_rescues_a_discarded_error_pending() {
    let (dir, socket, config) = config_verb_world("rescan-error");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The break, the error pending, the discard.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        "  - name: runner\n    cmd: ",
        "  - name: runner\n    junk_field: 1\n    cmd: ",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending_where(&socket, |p| p["pending"]["status"] == "error");
    let output = run_config_verb(&dir, &config, &["discard"]);
    assert!(output.status.success(), "{:?}", output.status);
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains(r#""none""#), "discarded: {body}");

    // THE RESCUE: the verdict re-derives — exit non-zero, the loader's
    // words verbatim, the error pending back in the slot.
    let output = run_config_verb(&dir, &config, &["rescan"]);
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown field"), "the verdict: {stderr}");
    let (_, body) = get(&socket, "/config/pending");
    assert!(
        body.contains(r#""error""#) && body.contains("unknown field"),
        "the error pending re-derived: {body}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE ORPHAN TRIPWIRE: apply, discard, rescan, and shutdown with NO
/// daemon all do nothing — the note, exit 0 — and NOTHING is summoned
/// (the socket never appears; the auto-summon is skipped by law).
#[test]
fn the_family_and_shutdown_without_a_daemon_summon_nothing() {
    let (dir, socket, config) = config_verb_world("orphan");

    for args in [["apply"], ["discard"], ["rescan"]] {
        let output = run_config_verb(&dir, &config, &args);
        assert!(output.status.success(), "{args:?}: {:?}", output.status);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("no daemon is running"),
            "{args:?} does nothing, themed: {stdout}"
        );
    }
    // The same shape for shutdown — the verb family's fourth member.
    let output = run_cli(
        &dir,
        &["shutdown", "--config", config.to_str().expect("utf-8")],
    );
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("no daemon is running"),
        "shutdown does nothing, themed: {stdout}"
    );

    // NOTHING rose: the socket never appears after a settle window.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!socket.exists(), "the family never summons a daemon");

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
