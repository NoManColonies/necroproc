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

// ── 126: the client adopts the tape ──

/// A stderr mirror of [`crate::helpers::Pipe`]: the same reader
/// thread over the child's stderr, for the tests that read the
/// follower's own words (the version warning, the recovery's gap
/// line).
fn take_stderr(child: &mut std::process::Child) -> crate::helpers::Pipe {
    use std::io::Read;
    use std::sync::Mutex;
    let mut stderr = child.stderr.take().expect("piped stderr");
    let buffer = std::sync::Arc::new(Mutex::new(String::new()));
    let shared = std::sync::Arc::clone(&buffer);
    std::thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        loop {
            match stderr.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut buffer = shared.lock().expect("pipe lock");
                    buffer.push_str(&String::from_utf8_lossy(&chunk[..n]));
                }
            }
        }
    });
    crate::helpers::Pipe(buffer)
}

/// THE OLD DAEMON'S WORLD, END TO END: an axum fixture that speaks
/// `/health` (a version, so the mismatch warning speaks its piece)
/// and `/sse/output/{name}` — but NO tape route. The real
/// `necroproc tail` meets the bare 404 and falls back: the fixture's
/// base64 frames arrive on tail's stdout DECODED — the client's own
/// adaptation, live.
#[test]
fn a_client_meeting_a_daemon_without_the_stream_route_falls_back() {
    use std::sync::atomic::AtomicUsize;

    let dir = temp_e2e_dir("necro126-fb-");
    let socket = dir.join("fixture.sock");

    // The stale daemon: health names 0.0.1; the output face speaks
    // the old frames — a snapshot, then a marker every 200ms; the
    // tape route does not exist (a bare 404 answers it).
    let _ = std::fs::remove_file(&socket);
    let socket_for_serve = socket.clone();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("the fixture runtime");
        runtime.block_on(async move {
            let hits = std::sync::Arc::new(AtomicUsize::new(0));
            let router = axum::Router::new()
                .route(
                    "/health",
                    axum::routing::get(|| async {
                        axum::Json(necroproc::wire::HealthFrame {
                            version: Some("0.0.1".to_owned()),
                        })
                    }),
                )
                .route(
                    "/sse/output/{name}",
                    axum::routing::get(move |_p: axum::extract::Path<String>| {
                        let hits = std::sync::Arc::clone(&hits);
                        async move {
                            use tokio_stream::StreamExt;
                            let _ = hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                            let _ = tx.send(Ok(axum::response::sse::Event::default()
                                .event("snapshot")
                                .data(necroproc::wire::sse::encode_snapshot(
                                    "fixture-126-snapshot",
                                ))));
                            std::thread::spawn(move || loop {
                                std::thread::sleep(Duration::from_millis(200));
                                if tx
                                    .send(Ok(axum::response::sse::Event::default()
                                        .event("output")
                                        .data(necroproc::wire::sse::encode_output(
                                            &necroproc::entity::OutputChunk::from(
                                                b"fixture-126-marker\n".to_vec(),
                                            ),
                                        ))))
                                    .is_err()
                                {
                                    break;
                                }
                            });
                            let frames = tokio_stream::wrappers::UnboundedReceiverStream::new(rx);
                            axum::response::sse::Sse::new(frames)
                        }
                    }),
                );
            let listener =
                tokio::net::UnixListener::bind(&socket_for_serve).expect("bind the fixture");
            let _ = axum::serve(listener, router).await;
        });
    });

    // The follower: the socket env names the fixture; the mismatch
    // warning rides stderr (a stale daemon, named), the frames ride
    // stdout decoded.
    let mut tail = crate::helpers::spawn_cli(
        &dir,
        &["tail", "fixture", "--history"],
        &[(
            "NECROPROC_SOCKET",
            socket.to_str().expect("the fixture socket is utf-8"),
        )],
    )
    .spawn()
    .expect("spawn tail against the stale daemon");
    let pipe = crate::helpers::Pipe::take(&mut tail);
    let stderr = take_stderr(&mut tail);
    crate::helpers::wait_pipe(&pipe, "fixture-126-marker", 10);
    assert!(
        pipe.contains("fixture-126-snapshot"),
        "the snapshot frame decoded first: {}",
        pipe.text()
    );
    let spoken = stderr.text();
    assert!(
        spoken.contains("0.0.1"),
        "the version mismatch still speaks its warning: {spoken}"
    );
    necroproc::util::signal::signal_group(tail.id(), libc::SIGINT);
    let _ = crate::helpers::wait_exit(&mut tail, 15);
    std::fs::remove_dir_all(&dir).ok();
}

/// THE STRETCH: a real daemon, a real flood, a real follower wedged
/// on its own stdout pipe. The lag arms the quiet window; the flood
/// ends; the follower un-wedges, the window expires, the body ends —
/// and the recovery speaks: ONE gap line on stderr, the follow
/// continues, the post-gap markers ride stdout.
#[test]
fn tail_speaks_the_gap_on_stderr_and_keeps_following() {
    let dir = temp_e2e_dir("necro126-gap-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    // The flood: ~8MB through the PTY — far past the 64KB stdout
    // pipe and the 1024-chunk ring — then two seconds of quiet (the
    // window's whole span, several times over), then the post-gap
    // markers forever.
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: gapflood\n    cwd: ~\n    cmd: /bin/sh\n    args: [\"-c\", \"yes gapflood-marker-126 | head -c 8000000; sleep 2; while true; do echo post-gap-marker-126; sleep 0.2; done\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["gapflood"]);
    wait_for_process(&socket, "gapflood", |p| p["state"] == "alive");

    // The follower, BEFORE the flood's bulk: it subscribes, then its
    // stdout pipe fills and it wedges — the reader side of the test
    // stays silent through the whole flood.
    let mut tail = crate::helpers::spawn_cli(&dir, &["tail", "gapflood", "--history"], &[])
        .spawn()
        .expect("spawn tail into the flood");
    let pipe = crate::helpers::Pipe::take(&mut tail);
    let stderr = take_stderr(&mut tail);

    // The flood runs, the lag arms, the quiet passes — the recovery
    // cannot land while the follower is wedged (nobody polls the
    // body), so the test stays silent, then un-wedges the follower.
    std::thread::sleep(Duration::from_secs(6));

    // THE GAP, on stderr: one line, and the follow continues.
    crate::helpers::wait_pipe(&stderr, "output stream dropped", 30);
    // THE PROOF OF CONTINUATION: the post-gap markers ride stdout.
    crate::helpers::wait_pipe(&pipe, "post-gap-marker-126", 30);
    assert!(
        !stderr.text().contains("the daemon refused"),
        "the recovery's own refusals never surface: {}",
        stderr.text()
    );

    necroproc::util::signal::signal_group(tail.id(), libc::SIGINT);
    let _ = crate::helpers::wait_exit(&mut tail, 15);
    std::fs::remove_dir_all(&dir).ok();
}
