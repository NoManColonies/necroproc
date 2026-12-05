use super::*;

#[test]
fn the_snapshot_drain_drops_only_pre_snapshot_chunks() {
    let (_grimoire, meta) = shared();

    // Bytes already on the screen when the snapshot renders.
    meta.screen.lock().process(b"on-screen");
    // A chunk broadcast BEFORE the subscription — buffered by nobody.
    meta.output_tx
        .send(OutputChunk::from(b"early".to_vec()))
        .ok();

    let (mut rx, snapshot) = subscribe_and_snapshot(&meta);
    assert!(
        snapshot.contains("on-screen"),
        "the snapshot must contain the screen content"
    );
    // The fn drained its frozen buffer before unlocking; nothing stale
    // remains.
    assert!(rx.try_recv().is_err(), "the buffer must be empty on return");

    // Post-unlock chunks flow live — including one that raced the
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

    // Drive the metadata like a pump: line 1 leaves the 24-row
    // viewport long before line 30 lands.
    for i in 1..=30 {
        let line = format!("history line {i}\r\n");
        meta.screen.lock().process(line.as_bytes());
        let _ = meta.output_tx.send(OutputChunk::from(line.into_bytes()));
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
    meta.screen.lock().process(b"historic");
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
}
