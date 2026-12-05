use super::*;

#[tokio::test]
async fn a_resize_command_lands_the_screen_truth_and_broadcast() {
    // The verb writes the geometry fact, then sends the command; the
    // drive applies it — screen first, then the `Resized` broadcast.
    // No live attempt: no PTY to poke.
    let meta = metadata();
    let registry = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&registry, &meta).await;
    let mut events = registry.events.subscribe();
    // Drain the birth raise's chatter.
    tokio::time::sleep(Duration::from_millis(50)).await;

    meta.geometry.send_replace(crate::wire::ScreenGeometry {
        rows: 30,
        cols: 100,
        scrollback: 1000,
    });
    tx.send(WatchEvent::Resize).expect("watchdog alive");

    wait_for_async(|| {
        meta.screen.lock().screen().size()
            == (
                std::num::NonZeroU16::new(30).unwrap(),
                std::num::NonZeroU16::new(100).unwrap(),
            )
    })
    .await;
    let mut resized = None;
    let deadline = Instant::now() + Duration::from_secs(2);
    while resized.is_none() && Instant::now() < deadline {
        if let Ok(event) = events.try_recv()
            && let LifecycleEvent::Resized { .. } = event
        {
            resized = Some(event);
        } else if events.is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    assert!(
        matches!(
            resized,
            Some(LifecycleEvent::Resized { ref process, rows: 30, cols: 100 })
                if process == &ProcessName::new(NAME)
        ),
        "the broadcast names the moved process: {resized:?}"
    );
    assert!(
        screen_text(&meta).contains("resized to 30×100"),
        "the boundary speaks on the new grid"
    );

    // THE SILENT NO-OP: the same geometry again — the drive's
    // comparison fires nothing.
    tx.send(WatchEvent::Resize).expect("watchdog alive");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut spoke = false;
    while let Ok(event) = events.try_recv() {
        if matches!(event, LifecycleEvent::Resized { .. }) {
            spoke = true;
        }
    }
    assert!(
        !spoke,
        "an unchanged write fires nothing — no boundary, no broadcast"
    );
}
