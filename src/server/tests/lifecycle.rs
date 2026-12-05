use super::*;

/// The goodbye: an idle grimoire is already at rest, so
/// `POST /shutdown` releases nothing, answers the frozen shape, and
/// fires the farewell (`true` — going down) — the signal the serve
/// loop selects and the SSE bodies end themselves on. (The
/// cascade-with-children story is the daemon E2E's: real poltergeists
/// dying + reaping through the whole wire.)
#[tokio::test]
async fn the_shutdown_endpoint_fires_the_farewell() {
    let (grimoire, _meta) = shared();
    let (path, mut going_down) = spawn_server_farewell(grimoire).await;

    let (head, body) = post(&path, "/shutdown", "").await;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    // The running horde lays down: the count is the PINS the rest
    // cleared (an idle world pins nothing).
    assert_eq!(body, r#"{"unpinned":0}"#, "the frozen shape");

    // The trigger resolved with the going-down verdict.
    going_down
        .changed()
        .await
        .expect("the farewell fired before the reply");
    assert!(*going_down.borrow(), "the verdict is: going down");
}
