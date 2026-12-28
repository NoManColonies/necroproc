use super::*;

// ---- the postmortem walk's PLACEMENT law ----
// The walk fires at exactly the sites that speak death banners —
// the poll's crashes, the kill drive, the healthcheck verdict — and
// never at a transition (the poll already walked the corpse's
// death; a restart or a preset swap speaks no banner and walks
// nothing — its drive's raise banner is the boundary).

/// A selection carrying one unflagged postmortem hook, so the
/// units can watch the screen for the walk's separators.
fn select_with_postmortem(meta: &Arc<ProcessMetadata>, script: &str) {
    let mut instruction = instruction("/usr/bin/true");
    instruction.postmortem = vec![HookScript {
        cmd: "/bin/sh".to_string(),
        args: vec![String::from("-c"), script.to_string()],
        ..HookScript::default()
    }];
    meta.selection.send_replace(Some(instruction));
}

#[tokio::test]
async fn a_crash_walks_the_postmortem_liturgy_after_its_banner() {
    let _cell = crate::test_resources::server().await;
    let meta = metadata();
    select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    let (event, _) = adoptable(&meta, "exit 7");
    tx.send(event).expect("watchdog alive");

    wait_for_async(|| matches!(*meta.state.borrow(), State::Crashed(_))).await;
    wait_for_async(|| screen_text(&meta).contains("POSTMORTEM-SPOKEN")).await;
    wait_for_async(|| screen_text(&meta).contains("postmortem #1 ok")).await;
    let text = screen_text(&meta);
    let banner = text.find("crashed #1").expect("the death banner");
    let walk = text.find("postmortem #1:").expect("the walk separator");
    let ok = text.find("postmortem #1 ok").expect("the ok separator");
    assert!(
        banner < walk && walk < ok,
        "banner, then the walk, then its ok: {text:?}"
    );
}

#[tokio::test]
async fn a_kill_walks_the_postmortem_liturgy_inside_the_settle() {
    let _cell = crate::test_resources::server().await;
    // The kill owns the ending: its banner, then the walk, THEN
    // `Banished` — so whatever waits for at-rest (the shutdown
    // settle) waits for the walk, and the snapshots carry its
    // lines.
    let meta = metadata();
    select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    let (event, _) = adoptable(&meta, "sleep 30");
    tx.send(event).expect("watchdog alive");
    tokio::time::sleep(Duration::from_millis(200)).await;

    meta.state.send_replace(State::Alive);
    meta.state.send_replace(State::Dying);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    // Banished implies the walk is done (banish runs after it).
    let text = screen_text(&meta);
    let banner = text.find("stopped #1 (unpin)").expect("the kill banner");
    let walk = text.find("postmortem #1:").expect("the walk separator");
    assert!(banner < walk, "banner, then the walk: {text:?}");
    assert!(text.contains("postmortem #1 ok"), "{text:?}");
}

#[tokio::test]
async fn a_kill_of_a_corpse_adds_no_second_walk() {
    let _cell = crate::test_resources::server().await;
    // The corpse's death was walked by the poll that spoke it; the
    // subsequent kill must not walk it again — exactly one walk per
    // witnessed death.
    let meta = metadata();
    select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, _tx) = watcher(&grimoire, &meta).await;
    let (event, _) = adoptable(&meta, "exit 3");
    grimoire
        .watchdogs
        .lock()
        .get(&ProcessName::new(NAME))
        .expect("the seat")
        .cmd
        .send(event)
        .expect("watchdog alive");
    wait_for_async(|| screen_text(&meta).contains("postmortem #1 ok")).await;

    meta.state.send_replace(State::Dying);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        screen_text(&meta).matches("postmortem #1:").count(),
        1,
        "one walk, the poll's: {text:?}",
        text = screen_text(&meta)
    );
}

#[tokio::test]
async fn the_healthcheck_verdict_walks_the_postmortem_liturgy() {
    let _cell = crate::test_resources::server().await;
    // The daemon's own verdict is a witnessed death: banner, state
    // landed, then the walk.
    let meta = metadata();
    select_with_postmortem(&meta, "echo POSTMORTEM-SPOKEN");
    meta.health.send_replace(crate::entity::Health::Pending);
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    let (event, _) = adoptable(&meta, "trap '' INT; while :; do :; done");
    tx.send(event).expect("watchdog alive");
    meta.state.send_replace(State::Rising);

    tx.send(WatchEvent::Healthcheck).expect("watchdog alive");
    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Crashed(CrashReason::HealthcheckFailed)
        )
    })
    .await;
    wait_for_async(|| screen_text(&meta).contains("POSTMORTEM-SPOKEN")).await;
    let text = screen_text(&meta);
    let banner = text
        .find("crashed #1 (healthcheck-failed)")
        .expect("the verdict banner");
    let walk = text.find("postmortem #1:").expect("the walk separator");
    assert!(banner < walk, "banner, then the walk: {text:?}");
}
