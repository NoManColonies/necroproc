use super::*;

#[tokio::test]
async fn a_clean_self_exit_lands_crashed_with_the_exit_code() {
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    let (event, _) = adoptable(&meta, "echo doomed-out; exit 7");
    tx.send(event).expect("watchdog alive");

    wait_for_async(|| matches!(*meta.state.borrow(), State::Crashed(_))).await;
    assert_eq!(
        *meta.state.borrow(),
        State::Crashed(crate::entity::CrashReason::Exited(Some(7))),
        "a clean exit carries its code"
    );

    // The death banner speaks the ending, BELOW the last child
    // byte — the pump drain before the banner is the ordering.
    wait_for_async(|| {
        let text = screen_text(&meta);
        match (
            text.find("doomed-out"),
            text.find("crashed #1 (exited (code 7))"),
        ) {
            (Some(out), Some(banner)) => out < banner,
            _ => false,
        }
    })
    .await;
}

#[tokio::test]
async fn the_healthcheck_verdict_ends_a_live_attempt_as_a_corpse() {
    // The check never passed within its window: the evaluator's
    // verdict arrives at a RISING attempt — the checked attempt
    // waits there, since alive means ready and the check never
    // passed. The ladder ends it, the banner speaks the daemon's
    // own reason — `healthcheck-failed` — and the corpse keeps
    // everything a self-exit's corpse keeps: the selection (revive
    // target), the deps, the handle.
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    meta.selection.send_replace(Some(instruction("/bin/sh")));
    meta.health.send_replace(crate::entity::Health::Pending);
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    let (event, _) = adoptable(&meta, "trap '' TERM; while :; do :; done");
    tx.send(event).expect("watchdog alive");
    meta.state.send_replace(State::Rising);

    tx.send(WatchEvent::Healthcheck).expect("watchdog alive");
    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Crashed(crate::entity::CrashReason::HealthcheckFailed)
        )
    })
    .await;
    assert_eq!(
        *meta.state.borrow(),
        State::Crashed(crate::entity::CrashReason::HealthcheckFailed),
        "the daemon's own verdict, not the child's exit"
    );
    assert!(
        meta.selection.borrow().is_some(),
        "the corpse keeps its revive target"
    );
    assert_eq!(
        *meta.health.borrow(),
        crate::entity::Health::None,
        "the fact speaks only for a live attempt"
    );
    // The banner: the shared vocabulary composes the daemon's
    // verdict into the death grammar.
    wait_for_async(|| screen_text(&meta).contains("crashed #1 (healthcheck-failed)")).await;
    // The twin record: the summary row can never disagree with
    // the banner.
    let death = *meta.last_death.lock();
    assert!(
        matches!(
            death,
            Some(crate::entity::LastDeath {
                attempt: 1,
                reason: crate::entity::DeathReason::Crashed(
                    crate::entity::CrashReason::HealthcheckFailed
                ),
            })
        ),
        "{death:?}"
    );
}

#[tokio::test]
async fn a_late_healthcheck_verdict_is_silent() {
    // The verdict only owns a LIVE attempt: if the poll already
    // reaped a self-exit, the ending is spoken — a second banner
    // would be noise (exactly one banner per death).
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    let (event, _) = adoptable(&meta, "exit 3");
    tx.send(event).expect("watchdog alive");

    wait_for_async(|| screen_text(&meta).contains("crashed #1 (exited (code 3))")).await;

    tx.send(WatchEvent::Healthcheck).expect("watchdog alive");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let text = screen_text(&meta);
    assert!(
        !text.contains("healthcheck-failed"),
        "the late verdict stays silent: {text:?}"
    );
    assert_eq!(
        text.matches("crashed #1").count(),
        1,
        "exactly one banner per death: {text:?}"
    );
}

#[tokio::test]
async fn a_signal_death_is_crashed_without_a_code() {
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    // The child kills ITSELF with SIGKILL — the status reports the
    // signal, not a code.
    let (event, _) = adoptable(&meta, "kill -9 $$");
    tx.send(event).expect("watchdog alive");

    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Crashed(CrashReason::Exited(None))
        )
    })
    .await;
    wait_for_async(|| screen_text(&meta).contains("crashed #1 (killed by signal)")).await;
}

#[tokio::test]
async fn a_self_exit_while_dying_leaves_the_ending_to_the_kill() {
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    // Adopted, then the kill lands while the child is still alive:
    // whether the ladder TERMs it or the child self-exits first, the
    // kill owns the ending — the poll must write NOTHING under
    // `Dying`, and exactly one banner speaks.
    let (event, _) = adoptable(&meta, "sleep 0.3");
    tx.send(event).expect("watchdog alive");
    tokio::time::sleep(Duration::from_millis(200)).await;

    meta.state.send_replace(State::Dying);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let text = screen_text(&meta);
    assert!(
        text.contains("stopped #1 (unpin)"),
        "the kill's banner speaks the ending: {text:?}"
    );
    assert!(
        !text.contains("crashed #1 (exited (code 0))")
            && !text.contains("crashed #1 (killed by signal)"),
        "the poll stayed silent under `Dying` — one banner per death: {text:?}"
    );
}

#[tokio::test]
async fn a_dying_state_is_never_overwritten_back_to_crashed() {
    // Death racing a claim: the child dies while `Dying` — the kill
    // owns the ending; the wreckage must not resurrect as `Crashed`.
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    let (event, _) = adoptable(&meta, "sleep 0.4");
    tx.send(event).expect("watchdog alive");
    tokio::time::sleep(Duration::from_millis(200)).await; // adopted, alive

    meta.state.send_replace(State::Dying);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    assert_eq!(
        *meta.state.borrow(),
        State::Banished,
        "no Crashed resurrection after the Dying claim"
    );
    assert!(
        !screen_text(&meta).contains("crashed #1 (exited (code 0))"),
        "the poll wrote nothing under Dying: {text:?}",
        text = screen_text(&meta)
    );
}
