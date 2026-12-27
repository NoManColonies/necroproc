use super::*;

#[tokio::test]
async fn the_snapshot_drain_drops_only_pre_snapshot_chunks() {
    let (_grimoire, meta) = shared();

    // Bytes already on the screen when the snapshot renders.
    meta.restore_screen(b"on-screen");
    // A chunk broadcast BEFORE the subscription — buffered by nobody.
    meta.output_tx
        .send(OutputChunk::from(b"early".to_vec()))
        .ok();

    let (mut rx, snapshot) = subscribe_and_snapshot(&meta).await;
    assert!(
        snapshot.contains("on-screen"),
        "the snapshot must contain the screen content"
    );
    // The receiver is born at subscribe time, on the owning thread,
    // after every earlier chunk was broadcast — nothing stale can be
    // buffered in it.
    assert!(rx.try_recv().is_err(), "the buffer must be empty on return");

    // Post-subscription chunks flow live — including one that raced the
    // snapshot from the OUTSIDE (broadcast-only, screen untouched):
    // it was not in the snapshot, so it must stream.
    meta.output_tx
        .send(OutputChunk::from(b"late".to_vec()))
        .ok();
    assert_eq!(
        rx.try_recv()
            .expect("post-snapshot chunk arrives")
            .as_slice(),
        b"late"
    );
}

/// The snapshot contract: the initial SSE payload seeds the WHOLE content —
/// scrollback + viewport. 30 lines over a 24-row viewport scroll the
/// first lines into history; the snapshot must carry a scrolled-off
/// line AND the live tail, ending at the daemon's cursor position.
#[tokio::test]
async fn the_sse_snapshot_seeds_scrollback_with_the_viewport() {
    let (grimoire, meta) = shared();
    let path = spawn_server(grimoire).await;

    // Drive the metadata exactly like the pump: one message a line —
    // the owning thread parses it, then broadcasts it — so line 1
    // leaves the 24-row viewport long before line 30 lands.
    for i in 1..=30 {
        assert!(
            meta.screen
                .feed(format!("history line {i}\r\n").into_bytes()),
            "the screen takes the line"
        );
    }

    let mut stream = get_stream(&path, "/sse/output/api").await;
    read_http_head(&mut stream).await;
    let frame = read_sse_frame(&mut stream).await;
    assert!(frame.contains("event: snapshot"), "{frame}");
    let seed = String::from_utf8_lossy(&decode_base64(sse_data(&frame))).into_owned();
    assert!(
        seed.contains("history line 1"),
        "the scrolled-off head must be seeded: {seed}"
    );
    assert!(seed.contains("history line 30"), "the live tail: {seed}");
    // The seed hands back the cursor: its final escape is a CHA
    // (column restore). The row restore rides above it as a
    // RELATIVE CUU — never an absolute CUP, whose row counts from
    // the consumer's SCREEN TOP and mis-seats any terminal that is
    // not the viewport's exact height (the tail --history report).
    let tail = &seed[seed.rfind('\x1b').expect("a final escape sequence")..];
    assert!(
        tail.ends_with('G'),
        "cursor seed must end on the CHA restore: {tail:?}"
    );
}

#[tokio::test]
async fn the_output_stream_is_snapshot_then_live_chunks_in_order() {
    let (grimoire, meta) = shared();
    meta.restore_screen(b"historic");
    let path = spawn_server(grimoire).await;

    let mut stream = get_stream(&path, "/sse/output/api").await;
    read_http_head(&mut stream).await;
    let snapshot_frame = read_sse_frame(&mut stream).await;
    assert!(
        snapshot_frame.contains("event: snapshot"),
        "first frame is the snapshot: {snapshot_frame}"
    );
    let snapshot_bytes =
        super::sse::decode_output(sse_data(&snapshot_frame)).expect("base64 decodes");
    assert!(
        String::from_utf8_lossy(snapshot_bytes.as_slice()).contains("historic"),
        "the snapshot carries the screen history"
    );

    // Live chunks arrive in broadcast order, after the snapshot.
    meta.output_tx.send(OutputChunk::from(b"one".to_vec())).ok();
    meta.output_tx.send(OutputChunk::from(b"two".to_vec())).ok();
    let first = read_sse_frame(&mut stream).await;
    let second = read_sse_frame(&mut stream).await;
    assert!(first.contains("event: output"), "{first}");
    assert_eq!(
        super::sse::decode_output(sse_data(&first))
            .expect("chunk decodes")
            .as_slice(),
        b"one"
    );
    assert_eq!(
        super::sse::decode_output(sse_data(&second))
            .expect("chunk decodes")
            .as_slice(),
        b"two"
    );
}

#[tokio::test]
async fn the_lifecycle_stream_delivers_json_events() {
    let (grimoire, _meta) = shared();
    let path = spawn_server(grimoire.clone()).await;

    let mut stream = get_stream(&path, "/sse/events").await;
    // Consuming the head guarantees the handler ran and its broadcast
    // subscriber is registered — only then may we feed the hub.
    read_http_head(&mut stream).await;
    // The hub is fed directly (the state-relay has its own grimoire
    // test); this pins the stream + JSON envelope.
    grimoire
        .events
        .send(LifecycleEvent::State {
            name: ProcessName::new("api"),
            state: State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
        })
        .expect("one subscriber");
    let frame = read_sse_frame(&mut stream).await;
    assert!(frame.contains("event: lifecycle"), "{frame}");
    let json = sse_data(&frame);
    assert!(
        json.contains("\"type\":\"state\"") && json.contains("\"crashed\":{\"exited\":1}"),
        "the tagged event renders with its reason: {json}"
    );
}

/// THE follower hang, pinned at the stream level: an SSE body must
/// END when the goodbye fires. A body that never completes holds
/// axum's graceful shutdown open forever — the daemon (and every
/// attached client) would hang until a manual kill. Both SSE routes
/// ride the same watch; `/sse/events` stands in for the pair. The
/// goodbye goes through the real endpoint.
#[tokio::test]
async fn an_sse_body_ends_itself_when_the_goodbye_fires() {
    let (grimoire, _meta) = shared();
    let (path, _going_down) = spawn_server_farewell(grimoire.clone()).await;
    let hub = grimoire.events.clone();

    // Attach with Connection: close, so the body's end is the
    // socket's EOF — readable as read_to_end.
    let mut stream = connect(&path).await;
    stream
        .write_all(b"GET /sse/events HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n")
        .await
        .expect("write the request");
    read_http_head(&mut stream).await;

    // Prove the stream is LIVE before the goodbye: a lifecycle event
    // flows through.
    hub.send(LifecycleEvent::State {
        name: ProcessName::new("api"),
        state: State::Alive,
    })
    .expect("one subscriber");
    let frame = read_sse_frame(&mut stream).await;
    assert!(frame.contains("event: lifecycle"), "{frame}");

    // The goodbye, through the real endpoint. The body must end —
    // and the read must NOT hang: the timeout is the assertion.
    let (head, body) = post(&path, "/shutdown", "").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(body, r#"{"unpinned":0}"#);
    let mut remainder = Vec::new();
    tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut remainder))
        .await
        .expect("the SSE body ended when the goodbye fired (no graceful-shutdown hang)")
        .expect("read the body's end");
    let tail = String::from_utf8_lossy(&remainder);
    assert_eq!(
        tail.matches(r#"{"type":"shutting_down","unpinned":0}"#)
            .count(),
        1,
        "{tail}"
    );
}

/// THE QUIET WINDOW ON THE OLD ROUTE (124): the SSE face arms the same
/// window the tape does — one law, two routes. A lagged subscriber's
/// ring pushes through; only true quiet (a settle push restarting the
/// clock, then the full span) ends the body — an old client reads that
/// as a dark daemon (`StreamEnded`), the price chosen over a silently
/// gapped screen. The clock walks in 1 ms steps (every read carries a
/// 1 ms timer, so auto-advance never leaps past the window's deadline).
#[tokio::test(start_paused = true)]
async fn the_sse_route_ends_a_lagged_subscriber_after_the_quiet_window() {
    let (grimoire, meta) = shared();
    let path = spawn_server(grimoire).await;

    // Connection: close — the body's end is the socket's EOF, so the
    // window's expiry reads as `read_to_end` completing.
    let mut stream = connect(&path).await;
    stream
        .write_all(b"GET /sse/output/api HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n")
        .await
        .expect("write the request");
    read_http_head(&mut stream).await;
    let snapshot_frame = read_sse_frame_paused(&mut stream, "snapshot").await;
    assert!(
        snapshot_frame.contains("event: snapshot"),
        "first frame is the snapshot: {snapshot_frame}"
    );

    // THE LAG: 1040 one-byte chunks through a 1024 ring — 16 are
    // skipped, the window arms, and the ring's 1024 survivors push
    // through as output events. The payloads ride single bytes so the
    // wire backlog stays inside the socket buffer (a full buffer would
    // park the pump on writability, and a paused-time advance never
    // polls I/O — the drain would starve).
    for _ in 0..1040 {
        let _ = meta.output_tx.send(OutputChunk::from(vec![b'x']));
    }

    // THE SETTLE: the last byte the pump will ever be handed (FIFO —
    // its arrival IS the drain-proof); the window expires 500 ms from
    // THIS push. The frames before it tell the lag: EXACTLY 1024
    // survivors, then the settle — no more, no fewer.
    tokio::task::yield_now().await;
    let _ = meta
        .output_tx
        .send(OutputChunk::from(b"settler\n".to_vec()));

    let mut survivors = 0usize;
    let mut settled = false;
    for _ in 0..1100 {
        let frame = read_sse_frame_paused(&mut stream, "backlog").await;
        let bytes = super::sse::decode_output(sse_data(&frame)).expect("the chunk decodes");
        if String::from_utf8_lossy(bytes.as_slice()).contains("settler") {
            settled = true;
            break;
        }
        survivors += 1;
    }
    assert!(settled, "the settle push landed");
    assert_eq!(
        survivors, 1024,
        "the ring's survivors pushed through ahead of the settle"
    );

    // Alive at 497: the probe's own timer (2 ms) fires before the
    // window's (500).
    tokio::time::sleep(Duration::from_millis(494)).await;
    alive_probe(&mut stream).await;

    // Ended AT the span: 1 ms reads walk the clock to 500 — the
    // window's deadline is the earliest timer, it fires, the pump ends
    // the body, and the read sees the EOF.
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
    assert!(ended, "the quiet window never ended the SSE body");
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

/// One SSE frame under paused time, with a 1 ms timer: data flows
/// without advancing the clock, and an idle step (a socket-buffer
/// boundary — the reader outran the body) advances it ONE millisecond,
/// giving the pump its turn. The budget forbids the walk from reaching
/// the window's span.
async fn read_sse_frame_paused(stream: &mut UnixStream, label: &str) -> String {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    let mut idle_steps = 0u32;
    loop {
        match tokio::time::timeout(Duration::from_millis(1), stream.read(&mut byte)).await {
            Err(_idle) => {
                idle_steps += 1;
                assert!(idle_steps <= 300, "no byte within 300 idle steps ({label})");
            }
            Ok(n) => {
                let n = n.expect("stream readable");
                if n == 0 {
                    panic!("stream closed before a frame ({label})");
                }
                buf.push(byte[0]);
                if buf.ends_with(b"\n\n") {
                    return String::from_utf8_lossy(&buf).into_owned();
                }
            }
        }
    }
}
