//! The octet route's pins (124): the tape's contract — octet head, raw
//! verbatim bytes, the snapshot ordering, the no-gaps law at route
//! level, the goodbye — and the quiet window's three laws, run under
//! paused time (the splash tests' wheel): the lagless subscriber
//! stands, a flooded lagged subscriber pushes through, and only true
//! quiet ends the body.
//!
//! The raw reads ride the transport's own HTTP chunking: each
//! `OutputChunk` becomes exactly one HTTP chunk, so a needle's bytes
//! are contiguous inside the accumulated raw stream; the search
//! tolerates the chunk-size lines between them.

use super::*;

/// Read raw body bytes until the needle appears; the accumulated
/// buffer (chunk framing included) comes back for further asserts.
/// The reads carry a 1 ms timer under paused time: data flows without
/// advancing the clock, and an idle step (a socket-buffer boundary —
/// the reader outran the body) advances it ONE millisecond, giving the
/// pump its turn. The budget forbids the walk from reaching the
/// window's span; a longer single jump would spend it wholesale.
async fn read_until_contains(stream: &mut UnixStream, needle: &[u8]) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut byte = [0u8; 512];
    let mut idle_steps = 0u32;
    loop {
        match tokio::time::timeout(Duration::from_millis(1), stream.read(&mut byte)).await {
            Err(_idle) => {
                idle_steps += 1;
                assert!(
                    idle_steps <= 300,
                    "no byte within 300 idle steps, waiting for {needle:?}"
                );
            }
            Ok(read) => {
                let n = read.expect("stream readable");
                if n == 0 {
                    panic!("body ended before {needle:?} arrived");
                }
                buf.extend_from_slice(&byte[..n]);
                if buf.windows(needle.len()).any(|w| w == needle) {
                    return buf;
                }
            }
        }
    }
}

/// A GET that keeps the connection open and marks it
/// `Connection: close` — the body's end reads as the socket's EOF.
async fn get_stream_close(path: &std::path::Path, route: &str) -> UnixStream {
    let mut stream = connect(path).await;
    let request = format!("GET {route} HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write request");
    stream
}

/// The route answers `200` `application/octet-stream` (never SSE) and
/// the body is the tape: the chunks arrive verbatim, contiguous, with
/// no SSE fielding and no base64 anywhere.
#[tokio::test]
async fn the_stream_route_answers_octet_with_raw_bytes() {
    let (grimoire, meta) = shared();
    let path = spawn_server(grimoire).await;

    let mut stream = get_stream(&path, "/stream/api/output").await;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut byte))
            .await
            .expect("head arrives")
            .expect("stream readable");
        if n == 0 {
            panic!("stream closed before the head");
        }
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    assert!(head.contains("200"), "{head}");
    assert!(
        head.contains("application/octet-stream"),
        "the tape's media type: {head}"
    );
    assert!(
        !head.contains("text/event-stream"),
        "the tape is not SSE: {head}"
    );

    meta.output_tx
        .send(OutputChunk::from(b"raw-one".to_vec()))
        .ok();
    meta.output_tx
        .send(OutputChunk::from(b"raw-two".to_vec()))
        .ok();
    let body = read_until_contains(&mut stream, b"raw-two").await;
    assert!(
        body.windows(7).any(|w| w == b"raw-one"),
        "the first chunk arrived verbatim: {}",
        String::from_utf8_lossy(&body)
    );
    assert!(
        !body.windows(6).any(|w| w == b"event:"),
        "no SSE fielding on the tape: {}",
        String::from_utf8_lossy(&body)
    );
    assert!(
        !body.windows(5).any(|w| w == b"data:"),
        "no SSE data lines on the tape: {}",
        String::from_utf8_lossy(&body)
    );
}

/// With `?history=true` the body OPENS on the snapshot render — plain
/// bytes, the same content the old route base64s — then the live
/// chunks follow.
#[tokio::test]
async fn history_opens_the_stream_on_the_snapshot_verbatim() {
    let (grimoire, meta) = shared();
    meta.screen.lock().process(b"historic-bytes");
    let path = spawn_server(grimoire).await;

    let mut stream = get_stream(&path, "/stream/api/output?history=true").await;
    read_http_head(&mut stream).await;

    let body = read_until_contains(&mut stream, b"historic-bytes").await;
    let text = String::from_utf8_lossy(&body);
    assert!(
        !text.contains("event: snapshot"),
        "the snapshot rides raw, not as an SSE event: {text}"
    );
    // If the route base64'd, the marker's literal bytes could not
    // appear — their presence IS the verbatim proof.
    assert!(
        !body.windows(6).any(|w| w == b"event:"),
        "no SSE fielding at all: {text}"
    );

    // Live chunks follow the snapshot.
    meta.output_tx
        .send(OutputChunk::from(b"after-history".to_vec()))
        .ok();
    let live = read_until_contains(&mut stream, b"after-history").await;
    assert!(!live.is_empty(), "the live tape flows after the snapshot");
}

/// Without the query the stream opens on the live bytes alone — no
/// screen lock, no render: screen-only content never rides.
#[tokio::test]
async fn without_history_the_stream_opens_on_live_bytes_alone() {
    let (grimoire, meta) = shared();
    meta.screen.lock().process(b"only-on-screen");
    let path = spawn_server(grimoire).await;

    let mut stream = get_stream(&path, "/stream/api/output").await;
    read_http_head(&mut stream).await;

    meta.output_tx
        .send(OutputChunk::from(b"live-solo".to_vec()))
        .ok();
    let body = read_until_contains(&mut stream, b"live-solo").await;
    assert!(
        !body.windows(14).any(|w| w == b"only-on-screen"),
        "no snapshot without history: {}",
        String::from_utf8_lossy(&body)
    );
}

/// The no-gaps law at route level: the subscription happens BEFORE the
/// snapshot renders (`subscribe_and_snapshot` as it stands) — a byte
/// broadcast before any subscriber exists is nowhere (it was not on
/// the screen, so the snapshot does not carry it), the snapshot seeds
/// the screen, and the live tape flows after, once each.
#[tokio::test]
async fn history_subscribes_before_the_snapshot_renders() {
    let (grimoire, meta) = shared();
    meta.screen.lock().process(b"on-screen");
    let path = spawn_server(grimoire).await;

    // Pre-subscriber: nobody holds this chunk — it must appear nowhere.
    meta.output_tx
        .send(OutputChunk::from(b"early".to_vec()))
        .ok();

    let mut stream = get_stream(&path, "/stream/api/output?history=true").await;
    read_http_head(&mut stream).await; // the subscribe+snapshot has run

    meta.output_tx
        .send(OutputChunk::from(b"late".to_vec()))
        .ok();
    let body = read_until_contains(&mut stream, b"late").await;
    let text = String::from_utf8_lossy(&body);
    assert!(
        text.contains("on-screen"),
        "the snapshot seeds the screen: {text}"
    );
    assert!(
        !text.contains("early"),
        "the pre-subscriber byte appears nowhere: {text}"
    );
    assert_eq!(
        text.matches("late").count(),
        1,
        "the live byte streams once — no gap, no echo: {text}"
    );
}

/// The goodbye ends the tape, as it ends every SSE body: a body that
/// never completes would hold the graceful shutdown open forever.
#[tokio::test]
async fn the_stream_body_ends_itself_when_the_goodbye_fires() {
    let (grimoire, meta) = shared();
    let (path, _going_down) = spawn_server_farewell(grimoire.clone()).await;

    let mut stream = get_stream_close(&path, "/stream/api/output").await;
    read_http_head(&mut stream).await;

    // The tape is LIVE before the goodbye.
    meta.output_tx
        .send(OutputChunk::from(b"alive-tape".to_vec()))
        .ok();
    let _ = read_until_contains(&mut stream, b"alive-tape").await;

    let (head, body) = post(&path, "/shutdown", "").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(body, r#"{"unpinned":0}"#);
    let mut remainder = Vec::new();
    tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut remainder))
        .await
        .expect("the tape body ended when the goodbye fired (no graceful-shutdown hang)")
        .expect("read the body's end");
}

/// An unknown process refuses with the old route's 404 `ApiError`.
#[tokio::test]
async fn an_unknown_process_refuses_on_the_stream_route() {
    let (grimoire, _meta) = shared();
    let path = spawn_server(grimoire).await;

    let (head, body) = get(&path, "/stream/ghost/output").await;
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    assert!(body.contains("no such process: ghost"), "{body}");
}

/// THE QUIET WINDOW'S FIRST LAW: a subscriber that never lags has no
/// window — silence far past the span leaves the body standing, and a
/// byte sent after the silence still arrives. The clock is HAND-DRIVEN
/// (`auto_advance` off): tokio's auto-advance would spend the window's
/// own span on any idle moment — the tests hand the clock out
/// explicitly instead, and the reads run on real-time I/O.
#[tokio::test(start_paused = true)]
async fn a_lagless_subscriber_is_never_dropped() {
    let (grimoire, meta) = shared();
    let path = spawn_server(grimoire).await;

    let mut stream = get_stream(&path, "/stream/api/output").await;
    read_http_head(&mut stream).await;

    meta.output_tx
        .send(OutputChunk::from(b"first".to_vec()))
        .ok();
    let _ = read_until_contains(&mut stream, b"first").await;

    // Far past the quiet span, in silence: no lag, no window, no end.
    tokio::time::advance(Duration::from_secs(2)).await;
    meta.output_tx
        .send(OutputChunk::from(b"after-silence".to_vec()))
        .ok();
    let _ = read_until_contains(&mut stream, b"after-silence").await;

    // And the body did not end while nobody pushed: one more byte.
    meta.output_tx
        .send(OutputChunk::from(b"still-standing".to_vec()))
        .ok();
    let _ = read_until_contains(&mut stream, b"still-standing").await;
}

/// THE SECOND LAW: once lagged, the subscriber keeps pushing through —
/// the flood's every push restarts the window, so gaps of 300 ms ride
/// out a span that would have killed a non-restarting one. The body
/// never ends mid-flood: markers 900 ms apart (past the arm + 500)
/// all arrive, and the body still stands after the last.
#[tokio::test(start_paused = true)]
async fn a_lagged_subscriber_in_flood_keeps_receiving() {
    let (grimoire, meta) = shared();
    let path = spawn_server(grimoire).await;

    let mut stream = get_stream(&path, "/stream/api/output").await;
    read_http_head(&mut stream).await;

    // THE LAG: 1040 chunks through a 1024 ring — chunks 0..=15 are
    // skipped, the window arms, the ring's remaining 1024 push through.
    for i in 0..1040 {
        let _ = meta
            .output_tx
            .send(OutputChunk::from(format!("backlog-{i:04}\n").into_bytes()));
    }
    let drained = read_until_contains(&mut stream, b"backlog-1039").await;
    assert!(
        !drained.windows(12).any(|w| w == b"backlog-0000"),
        "the lag skipped the overwritten head: {}",
        String::from_utf8_lossy(&drained)
    );
    assert!(
        drained.windows(12).any(|w| w == b"backlog-0016"),
        "the ring's oldest survivor leads the push: {}",
        String::from_utf8_lossy(&drained)
    );

    // THE FLOOD: 300 ms gaps, three markers. Any single gap is under
    // the span, but the flood OUTLASTS the arm: only push-restarts
    // explain the survivor.
    for round in 0..3 {
        tokio::time::advance(Duration::from_millis(300)).await;
        let marker = format!("flood-{round}");
        let _ = meta
            .output_tx
            .send(OutputChunk::from(marker.clone().into_bytes()));
        read_until_contains(&mut stream, marker.as_bytes()).await;
    }

    // Still standing after the flood — 490 ms past the last push, the
    // probe's own timer (2 ms) fires before the window's (500): the
    // Elapsed IS the liveness proof.
    tokio::time::sleep(Duration::from_millis(490)).await;
    alive_probe(&mut stream).await;
}

/// THE THIRD LAW: only true quiet ends the body. After the lag, the
/// ring's remaining payloads push first; a settle push (arriving only
/// after the FIFO drained — its order IS the drain-proof) restarts the
/// clock, the body stands at 497 ms, and the expiry lands only past
/// the full 500 ms of silence.
#[tokio::test(start_paused = true)]
async fn a_lagged_subscriber_is_dropped_after_the_quiet_window() {
    let (grimoire, meta) = shared();
    let path = spawn_server(grimoire).await;

    let mut stream = get_stream_close(&path, "/stream/api/output").await;
    read_http_head(&mut stream).await;

    // THE LAG, and the ring pushing through.
    for i in 0..1040 {
        let _ = meta
            .output_tx
            .send(OutputChunk::from(format!("backlog-{i:04}\n").into_bytes()));
    }
    let _ = read_until_contains(&mut stream, b"backlog-1039").await;

    // THE SETTLE: the last byte the pump will ever be handed — the
    // window now expires 500 ms from THIS push, and the frozen clock
    // (bare reads never advance) reads the push directly.
    tokio::task::yield_now().await;
    let _ = meta
        .output_tx
        .send(OutputChunk::from(b"settler\n".to_vec()));
    let _ = read_until_contains(&mut stream, b"settler").await;

    // Alive at 497: the probe's own timer (2 ms) fires before the
    // window's (500).
    tokio::time::sleep(Duration::from_millis(494)).await;
    alive_probe(&mut stream).await;

    // Ended AT the span: 1 ms reads walk the clock to 500 — the
    // window's deadline is the earliest timer, it fires, the pump ends
    // the body, and the read sees the EOF. The walk can never leap
    // past the window (each step is 1 ms); the tie at 500 resolves
    // either way to the body's end.
    let mut ended = false;
    for _ in 0..20 {
        let mut buf = [0u8; 64];
        match tokio::time::timeout(Duration::from_millis(1), stream.read(&mut buf)).await {
            Err(_idle) => continue,
            Ok(Ok(0)) => {
                ended = true;
                break;
            }
            // The body's end rides hyper's chunked terminator
            // (`0\r\n\r\n`, 5 bytes) ahead of the socket's EOF.
            Ok(Ok(_terminator)) => continue,
            Ok(Err(err)) => panic!("read error at the expiry: {err}"),
        }
    }
    assert!(ended, "the quiet window never ended the body");
}

/// THE ALIVE PROBE under paused time: a timer read whose own timer
/// (2 ms later) fires BEFORE the window's (500 ms) — auto-advance
/// reaches the probe's timer first, so the `Elapsed` is the liveness
/// proof; an EOF would be the window firing early (the restart law
/// broken).
async fn alive_probe(stream: &mut UnixStream) {
    let raw = tokio::time::timeout(Duration::from_millis(2), async {
        let mut buf = [0u8; 64];
        stream.read(&mut buf).await
    })
    .await;
    match raw {
        Err(_elapsed) => {} // the probe's own timer: silence, and no EOF
        // Anything but EOF is life: trailing chunk plumbing rides
        // behind the last frame.
        Ok(Ok(0)) => panic!("the body ended before the window's full span"),
        Ok(Ok(_)) => {}
        Ok(Err(err)) => panic!("read error: {err}"),
    }
}
