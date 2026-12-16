//! The output tape, end to end (124): `GET /stream/{name}/output`
//! answers octet and carries a live process's bytes RAW (the
//! de-chunked body is what the child wrote, no base64, no SSE), both
//! routes carry the same bytes, and a follower's body ends when the
//! daemon shuts down — a body that never completes would hang the
//! graceful shutdown.

use std::io::Read;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use crate::common::*;
use crate::helpers::*;

/// THE TAPE, LIVE: the head speaks `application/octet-stream`, and the
/// de-chunked body carries the child's banner VERBATIM — the marker's
/// literal bytes appearing is the raw proof (base64 of it could not).
#[test]
fn the_stream_route_carries_a_live_process_raw() {
    let dir = temp_e2e_dir("necro124-tape-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: tapecast\n    cmd: {poltergeist}\n    args: [--stdout-text, banner124, --stdout-every, 200]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["tapecast"]);
    wait_for_process(&socket, "tapecast", |p| p["state"] == "alive");

    let (mut reader, head) = open_octet(&socket, "/stream/tapecast/output");
    assert!(head.contains("200"), "{head}");
    assert!(
        head.contains("application/octet-stream"),
        "the tape's media type: {head}"
    );
    assert!(
        !head.contains("text/event-stream"),
        "the tape is not SSE: {head}"
    );

    reader.read_until(b"banner124");
    assert!(
        reader.clean().windows(9).any(|w| w == b"banner124"),
        "the banner rides verbatim: {}",
        String::from_utf8_lossy(reader.clean())
    );

    let _ = post_json(&socket, "/shutdown", "");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// ONE LAW, TWO ROUTES: a marker emitted after BOTH routes subscribed
/// arrives base64-decoded on the old face and raw on the new — the
/// same bytes the pump broadcast.
#[test]
fn both_routes_carry_the_same_bytes() {
    let dir = temp_e2e_dir("necro124-twins-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: twincast\n    cmd: {poltergeist}\n    args: [--stdout-text, twin124-marker, --stdout-every, 300]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["twincast"]);
    wait_for_process(&socket, "twincast", |p| p["state"] == "alive");

    // Subscribe the OLD route first (its opening snapshot frame
    // consumed), then the new — both live before the next emission.
    let (mut sse, _head, _snapshot) = open_sse_and_read_frame(&socket, "/sse/output/twincast");
    let (mut reader, _octet_head) = open_octet(&socket, "/stream/twincast/output");

    // THE MARKER, on the old route: frames until one decodes to it.
    let mut old_bytes = Vec::new();
    for _ in 0..20 {
        let frame = read_one_sse_frame(&mut sse);
        old_bytes = crate_decode(sse_data(&frame));
        if old_bytes.windows(14).any(|w| w == b"twin124-marker") {
            break;
        }
    }
    assert!(
        old_bytes.windows(14).any(|w| w == b"twin124-marker"),
        "the old route carried the marker (decoded): {}",
        String::from_utf8_lossy(&old_bytes)
    );

    // THE SAME MARKER, on the new route: raw.
    reader.read_until(b"twin124-marker");
    assert!(
        reader.clean().windows(14).any(|w| w == b"twin124-marker"),
        "the new route carried it raw: {}",
        String::from_utf8_lossy(reader.clean())
    );

    let _ = post_json(&socket, "/shutdown", "");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FOLLOWER'S END: the tape body ends when the daemon shuts down
/// — the goodbye outranks everything. `Connection: close` makes the
/// body's end the socket's EOF, readable as a completed `read_to_end`;
/// a hang would trip the read timeout.
#[test]
fn a_stream_follower_ends_when_the_daemon_shuts_down() {
    let dir = temp_e2e_dir("necro124-follower-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: lastcast\n    cmd: {poltergeist}\n    args: [--stdout-text, last124, --stdout-every, 300]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["lastcast"]);
    wait_for_process(&socket, "lastcast", |p| p["state"] == "alive");

    // The follower, Connection: close — the body's end is the EOF.
    let mut stream = UnixStream::connect(&socket).expect("connect for the tape");
    stream
        .write_all(
            b"GET /stream/lastcast/output HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n",
        )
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
    assert!(
        String::from_utf8_lossy(&head).contains("application/octet-stream"),
        "the tape's head: {}",
        String::from_utf8_lossy(&head)
    );

    // Prove the tape LIVE before the goodbye: a chunk flows.
    let mut live = [0u8; 256];
    let n = stream.read(&mut live).expect("tape bytes flow");
    assert!(n > 0, "the tape streamed before the shutdown");

    // THE GOODBYE: the body must end — a hang trips the read timeout.
    let _ = post_json(&socket, "/shutdown", "");
    let mut remainder = Vec::new();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set the read timeout");
    stream
        .read_to_end(&mut remainder)
        .expect("the tape body ended when the daemon shut down (no graceful-shutdown hang)");
}
