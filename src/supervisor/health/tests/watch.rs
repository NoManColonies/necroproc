use super::*;

/// THE GATE'S LAW: the check passes and the attempt moves
/// `Rising → Alive` — alive means READY, not merely executing —
/// with the health fact latching healthy in the same stroke. The
/// raise path arms `Rising` + pending; the evaluator's latch is
/// the transition.
#[tokio::test]
async fn the_latch_flips_a_rising_attempt_alive() {
    let meta = metadata();
    meta.state.send_replace(crate::entity::State::Rising);
    meta.health.send_replace(Health::Pending);
    let feed = meta.output_tx.subscribe();
    let state = meta.state.subscribe();
    let health = meta.health.clone();
    let check = log_check("database system is ready");
    let (kill_tx, _kill_rx) = kill_channel();
    tokio::spawn(super::watch_log(
        feed,
        state,
        meta.state.clone(),
        health.clone(),
        kill_tx,
        check,
    ));

    assert_eq!(*meta.health.borrow(), Health::Pending);
    assert_eq!(*meta.state.borrow(), crate::entity::State::Rising);
    meta.output_tx
        .send(crate::entity::OutputChunk::from(
            b"2026-01-01 LOG:  database system is ready to accept connections\r\n".to_vec(),
        ))
        .expect("the subscriber is live");
    wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
    assert_eq!(
        *meta.health.borrow(),
        Health::Healthy,
        "the transition and the latch are one stroke"
    );
}

/// The flip is GUARDED: only a `Rising` attempt moves. A kill may
/// have claimed `Dying` in the instant between the match and the
/// flip — a `Dying` claim must never be overwritten (the
/// counterpart of Drop's atomic claim), and a dying attempt
/// latches nothing: its ending owns the fact.
#[tokio::test]
async fn the_latch_never_overwrites_a_dying_claim() {
    let meta = metadata();
    meta.state.send_replace(crate::entity::State::Dying);
    meta.health.send_replace(Health::Pending);
    let feed = meta.output_tx.subscribe();
    let state = meta.state.subscribe();
    let health = meta.health.clone();
    let check = log_check("database system is ready");
    let (kill_tx, _kill_rx) = kill_channel();
    let task = tokio::spawn(super::watch_log(
        feed,
        state,
        meta.state.clone(),
        health.clone(),
        kill_tx,
        check,
    ));

    meta.output_tx
        .send(crate::entity::OutputChunk::from(
            b"database system is ready\r\n".to_vec(),
        ))
        .expect("the subscriber is live");
    wait_for(|| task.is_finished()).await;
    assert_eq!(
        *meta.state.borrow(),
        crate::entity::State::Dying,
        "the claim stands"
    );
    assert_eq!(
        *meta.health.borrow(),
        Health::Pending,
        "the task latched nothing — the ending owns the fact"
    );
}

#[tokio::test]
async fn a_pattern_split_across_chunks_still_latches() {
    // The pump's chunk boundaries are read-timing dependent — the
    // evaluator must carry the partial line across chunks.
    let meta = metadata();
    meta.state.send_replace(crate::entity::State::Rising);
    meta.health.send_replace(Health::Pending);
    let feed = meta.output_tx.subscribe();
    let state = meta.state.subscribe();
    let health = meta.health.clone();
    let check = log_check("ready to accept");
    let (kill_tx, _kill_rx) = kill_channel();
    tokio::spawn(super::watch_log(
        feed,
        state,
        meta.state.clone(),
        health.clone(),
        kill_tx,
        check,
    ));

    meta.output_tx
        .send(crate::entity::OutputChunk::from(
            b"LOG:  database system is ready to".to_vec(),
        ))
        .expect("the subscriber is live");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(*meta.health.borrow(), Health::Pending, "no premature latch");
    assert_eq!(*meta.state.borrow(), crate::entity::State::Rising);
    meta.output_tx
        .send(crate::entity::OutputChunk::from(
            b" accept connections\r\n".to_vec(),
        ))
        .expect("the subscriber is live");
    wait_for(|| *meta.health.borrow() == Health::Healthy).await;
    assert_eq!(
        *meta.state.borrow(),
        crate::entity::State::Alive,
        "the split match still gates the transition"
    );
}

#[tokio::test]
async fn an_unspoken_pattern_stays_pending_and_the_task_retires_on_death() {
    let meta = metadata();
    meta.state.send_replace(crate::entity::State::Rising);
    meta.health.send_replace(Health::Pending);
    let feed = meta.output_tx.subscribe();
    let state = meta.state.subscribe();
    let health = meta.health.clone();
    let check = log_check("never spoken");
    let (kill_tx, mut kill_rx) = kill_channel();
    let task = tokio::spawn(super::watch_log(
        feed,
        state,
        meta.state.clone(),
        health.clone(),
        kill_tx,
        check,
    ));

    // Noise that does not match: nothing moves — the task
    // itself never writes facts (the raise path armed pending;
    // this watch only ever latches, and only on a match).
    meta.output_tx
        .send(crate::entity::OutputChunk::from(
            b"starting up\r\n".to_vec(),
        ))
        .expect("the subscriber is live");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(*meta.health.borrow(), Health::Pending);
    assert_eq!(*meta.state.borrow(), crate::entity::State::Rising);

    // The attempt ends: the state moves, the watch retires (the
    // watcher — not this task — owns the fact's reset in prod).
    meta.state.send_replace(crate::entity::State::Crashed(
        crate::entity::CrashReason::Exited(Some(1)),
    ));
    wait_for(|| task.is_finished()).await;
    assert_eq!(
        *meta.health.borrow(),
        Health::Pending,
        "the task never touched the fact on death — the watcher owns the reset"
    );
    assert!(
        matches!(
            *meta.state.borrow(),
            crate::entity::State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
        ),
        "the task flipped nothing — the ending stands"
    );
    assert!(
        {
            tokio::time::sleep(Duration::from_millis(100)).await;
            kill_rx.try_recv().is_err()
        },
        "a death retirement names no verdict — the ending was not ours"
    );
}

#[tokio::test]
async fn the_burned_window_names_the_verdict_through_the_kill_channel() {
    // The method's timeout is the verdict window: a check that
    // never passes within it hands `WatchEvent::Healthcheck` to
    // the attempt's kill channel — the watcher's ending, not this
    // task's (the task only names it and retires). An absolute
    // deadline armed at birth bounds the wait.
    let meta = metadata();
    meta.state.send_replace(crate::entity::State::Rising);
    meta.health.send_replace(Health::Pending);
    let feed = meta.output_tx.subscribe();
    let state = meta.state.subscribe();
    let health = meta.health.clone();
    let (kill_tx, mut kill_rx) = kill_channel();
    let check = log_check_with_timeout("never spoken", 0);
    let task = tokio::spawn(super::watch_log(
        feed,
        state,
        meta.state.clone(),
        health.clone(),
        kill_tx,
        check,
    ));

    wait_for(|| task.is_finished()).await;
    assert_eq!(
        *meta.state.borrow(),
        crate::entity::State::Rising,
        "the task names the verdict; the WATCHER ends the attempt"
    );
    assert_eq!(
        *meta.health.borrow(),
        Health::Pending,
        "the task does not touch the fact"
    );
    assert!(
        matches!(
            kill_rx.try_recv(),
            Ok(crate::entity::WatchEvent::Healthcheck)
        ),
        "the burned window names the verdict"
    );
}

/// THE SURVIVAL LAW: the attempt that is alive to meet the
/// deadline has proved itself — the pass IS the transition, and
/// the health fact latches healthy in the same stroke. No feed,
/// no verdict: the clock alone decides.
#[tokio::test]
async fn the_survival_deadline_flips_a_survivor_alive() {
    let meta = metadata();
    meta.state.send_replace(crate::entity::State::Rising);
    meta.health.send_replace(Health::Pending);
    let state = meta.state.subscribe();
    let health = meta.health.clone();
    let check = Check::Timeout(Duration::ZERO);
    tokio::spawn(super::watch_survival(
        state,
        meta.state.clone(),
        health.clone(),
        check,
    ));

    wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
    assert_eq!(
        *meta.health.borrow(),
        Health::Healthy,
        "the transition and the latch are one stroke"
    );
}

/// A death before the deadline is the crash path's ending: the
/// watch retires silently, the flip never lands, and the fact
/// stays as the raise armed it — the gate never opens on a
/// corpse.
#[tokio::test]
async fn a_death_before_the_deadline_retires_the_survival_watch_silently() {
    let meta = metadata();
    meta.state.send_replace(crate::entity::State::Rising);
    meta.health.send_replace(Health::Pending);
    let state = meta.state.subscribe();
    let health = meta.health.clone();
    let check = Check::Timeout(Duration::from_secs(60));
    let task = tokio::spawn(super::watch_survival(
        state,
        meta.state.clone(),
        health.clone(),
        check,
    ));

    meta.state.send_replace(crate::entity::State::Crashed(
        crate::entity::CrashReason::Exited(Some(0)),
    ));
    wait_for(|| task.is_finished()).await;
    assert!(
        matches!(
            *meta.state.borrow(),
            crate::entity::State::Crashed(crate::entity::CrashReason::Exited(Some(0))),
        ),
        "the crash path's ending stands"
    );
    assert_eq!(
        *meta.health.borrow(),
        Health::Pending,
        "the watch latched nothing — the ending owns the fact"
    );
}

/// The flip is guarded here too: a stop claiming `Dying` in the
/// deadline's instant is never overwritten, and a dying attempt
/// latches nothing — the same counterpart of Drop's atomic claim
/// the log watch honors.
#[tokio::test]
async fn the_survival_flip_never_overwrites_a_dying_claim() {
    let meta = metadata();
    meta.state.send_replace(crate::entity::State::Dying);
    meta.health.send_replace(Health::Pending);
    let state = meta.state.subscribe();
    let health = meta.health.clone();
    let check = Check::Timeout(Duration::ZERO);
    let task = tokio::spawn(super::watch_survival(
        state,
        meta.state.clone(),
        health.clone(),
        check,
    ));

    wait_for(|| task.is_finished()).await;
    assert_eq!(
        *meta.state.borrow(),
        crate::entity::State::Dying,
        "the claim stands"
    );
    assert_eq!(
        *meta.health.borrow(),
        Health::Pending,
        "the deadline latched nothing — the ending owns the fact"
    );
}
