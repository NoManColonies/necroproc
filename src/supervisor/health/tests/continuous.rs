use super::*;

/// THE CONTINUOUS WATCH'S WHOLE RHYTHM: the latch opens the
/// gates (`frequency` present), the endpoint turns sour, and the
/// watch DEGRADES the attempt — `alive → degraded` with health
/// `failed` in the SAME stroke (the twin-fact law) — then turns
/// healthy again and the watch SELF-RECOVERS (`degraded →
/// alive`, health `healthy`). No verdict ever draws (the kill
/// channel stays empty — Degraded is not death), and the
/// attempt counter never moves (a degraded attempt is the SAME
/// attempt).
#[test]
fn the_continuous_watch_degrades_and_self_recovers_in_twin_strokes() {
    tcp_test(async {
        use std::sync::atomic::AtomicBool;
        use std::sync::atomic::Ordering;
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let healthy = std::sync::Arc::new(AtomicBool::new(true));
        let port = flip_status_server(healthy.clone()).await;
        let state = meta.state.subscribe();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Http {
            url: format!("http://127.0.0.1:{port}/healthz"),
            status: None,
            timeout: Some(Duration::from_secs(2)),
            frequency: Some(Duration::from_millis(50)),
        };
        // The spoken transitions: each LANDED flip speaks — the
        // separator grammar's mid-attempt voices.
        let spoken = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let spoken_tx = spoken.clone();
        tokio::spawn(super::probe_http(
            state,
            meta.clone(),
            None,
            kill_tx,
            check,
            move |body| {
                spoken_tx
                    .lock()
                    .expect("the spoken lock")
                    .push(body.to_string())
            },
        ));

        // The latch: alive + healthy, the gates' opening stroke.
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(*meta.health.borrow(), Health::Healthy);
        let attempts_at_latch = meta.attempts.load(Ordering::Relaxed);

        // The sour turn: the next watch-probe fails → degraded, and
        // the fact rides WITH it — one writer, two facts.
        healthy.store(false, Ordering::Relaxed);
        wait_for(|| {
            *meta.state.borrow()
                == crate::entity::State::Degraded(crate::entity::DegradedReason::Check)
        })
        .await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Failed,
            "the twin stroke: degraded carries failed with it"
        );

        // The recovery: healthy again, the next passing probe
        // returns BOTH facts — self-recovery, no operator action.
        healthy.store(true, Ordering::Relaxed);
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the twin stroke back: alive carries healthy with it"
        );

        // No verdict, no new attempt: Degraded is not death.
        assert!(
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                kill_rx.try_recv().is_err()
            },
            "a failing probe never names the verdict"
        );
        assert_eq!(
            meta.attempts.load(Ordering::Relaxed),
            attempts_at_latch,
            "a degradation is the same attempt"
        );
        // THE SPOKEN WORDS: exactly the two transitions, in order —
        // the latch itself speaks nothing.
        wait_for(|| spoken.lock().expect("the spoken lock").len() == 2).await;
        assert_eq!(
            &*spoken.lock().expect("the spoken lock"),
            &["degraded".to_string(), "recovered".to_string()],
            "each landed flip spoke its word, once, in order"
        );
    });
}

/// THE PORT WATCH: the same twin-stroke law over the connect
/// probe — the listener dropping mid-life degrades (a refused
/// connect is a failed probe), the re-bind self-recovers, the
/// child is never touched, and each landed flip speaks its word.
/// The latch itself speaks nothing.
#[test]
fn the_port_watch_degrades_and_self_recovers_when_the_listener_moves() {
    tcp_test(async {
        use std::sync::atomic::AtomicBool;
        use std::sync::atomic::Ordering;
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let serving = std::sync::Arc::new(AtomicBool::new(true));
        let port = flip_listener_server(serving.clone()).await;
        let state = meta.state.subscribe();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Port {
            host: String::from("127.0.0.1"),
            port,
            timeout: Some(Duration::from_secs(2)),
            frequency: Some(Duration::from_millis(50)),
        };
        // The spoken transitions: each LANDED flip speaks — the
        // separator grammar's mid-attempt voices.
        let spoken = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let spoken_tx = spoken.clone();
        tokio::spawn(super::probe_port(
            state,
            meta.clone(),
            None,
            kill_tx,
            check,
            move |body| {
                spoken_tx
                    .lock()
                    .expect("the spoken lock")
                    .push(body.to_string())
            },
        ));

        // The latch: alive + healthy, the gates' opening stroke.
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(*meta.health.borrow(), Health::Healthy);
        let attempts_at_latch = meta.attempts.load(Ordering::Relaxed);

        // The listener drops: the next watch-connect refuses →
        // degraded, and the fact rides WITH it — one writer, two
        // facts.
        serving.store(false, Ordering::Relaxed);
        wait_for(|| {
            *meta.state.borrow()
                == crate::entity::State::Degraded(crate::entity::DegradedReason::Check)
        })
        .await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Failed,
            "the twin stroke: degraded carries failed with it"
        );

        // The re-bind: the next passing connect returns BOTH facts —
        // self-recovery, no operator action.
        serving.store(true, Ordering::Relaxed);
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the twin stroke back: alive carries healthy with it"
        );

        // No verdict, no new attempt: Degraded is not death.
        assert!(
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                kill_rx.try_recv().is_err()
            },
            "a refused connect never names the verdict"
        );
        assert_eq!(
            meta.attempts.load(Ordering::Relaxed),
            attempts_at_latch,
            "a degradation is the same attempt"
        );
        // THE SPOKEN WORDS: exactly the two transitions, in order —
        // the latch itself speaks nothing.
        wait_for(|| spoken.lock().expect("the spoken lock").len() == 2).await;
        assert_eq!(
            &*spoken.lock().expect("the spoken lock"),
            &["degraded".to_string(), "recovered".to_string()],
            "each landed flip spoke its word, once, in order"
        );
    });
}

/// THE UDS WATCH, both failure flavors: the exists-but-deaf trap
/// (the listener drops, the FILE STAYS — the connect refuses) and
/// the plain unlink (the path vanishes — ENOENT) BOTH degrade,
/// each re-bind recovers, the child is never touched, and each
/// landed flip speaks its word. The continuous rule is STRICTER
/// than the latch rule: a deaf path, granted the pending grace
/// during the latch, is a failed probe in the watch.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_uds_watch_degrades_and_self_recovers_when_the_path_moves() {
    use std::sync::atomic::AtomicBool;
    use std::sync::atomic::Ordering;
    let meta = metadata();
    meta.state.send_replace(crate::entity::State::Rising);
    meta.health.send_replace(Health::Pending);
    let serving = std::sync::Arc::new(AtomicBool::new(true));
    let path = flip_socket_server(serving.clone()).await;
    let state = meta.state.subscribe();
    let (kill_tx, mut kill_rx) = kill_channel();
    let check = Check::Uds {
        path: path.display().to_string(),
        timeout: Some(Duration::from_secs(2)),
        frequency: Some(Duration::from_millis(50)),
    };
    // The spoken transitions: each LANDED flip speaks — the
    // separator grammar's mid-attempt voices.
    let spoken = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let spoken_tx = spoken.clone();
    tokio::spawn(super::probe_uds(
        state,
        meta.clone(),
        None,
        kill_tx,
        check,
        move |body| {
            spoken_tx
                .lock()
                .expect("the spoken lock")
                .push(body.to_string())
        },
    ));

    // The latch: alive + healthy, the gates' opening stroke.
    wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
    assert_eq!(*meta.health.borrow(), Health::Healthy);
    let attempts_at_latch = meta.attempts.load(Ordering::Relaxed);

    // ACT 1 — THE EXISTS-BUT-DEAF TRAP: the listener drops, the
    // file stays, the connect refuses → degraded, the fact rides
    // WITH it — one writer, two facts.
    serving.store(false, Ordering::Relaxed);
    wait_for(|| {
        *meta.state.borrow() == crate::entity::State::Degraded(crate::entity::DegradedReason::Check)
    })
    .await;
    assert_eq!(
        *meta.health.borrow(),
        Health::Failed,
        "the deaf trap degrades: degraded carries failed with it"
    );

    // The re-bind clears the stale file and serves again → the
    // next passing connect returns BOTH facts — self-recovery.
    serving.store(true, Ordering::Relaxed);
    wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
    assert_eq!(
        *meta.health.borrow(),
        Health::Healthy,
        "the twin stroke back: alive carries healthy with it"
    );

    // ACT 2 — THE PLAIN UNLINK: the path vanishes while the
    // listener is still held — the connect's ENOENT degrades.
    std::fs::remove_file(&path).expect("the unlink lands");
    wait_for(|| {
        *meta.state.borrow() == crate::entity::State::Degraded(crate::entity::DegradedReason::Check)
    })
    .await;
    assert_eq!(
        *meta.health.borrow(),
        Health::Failed,
        "the unlink degrades too"
    );

    // The re-bind (the stale-file clear is a no-op here) →
    // recovered. The 30ms gap lets the stage process the drop
    // tick before the re-bind tick (a 10ms poll runs the stage).
    serving.store(false, Ordering::Relaxed);
    tokio::time::sleep(Duration::from_millis(30)).await;
    serving.store(true, Ordering::Relaxed);
    wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
    assert_eq!(
        *meta.health.borrow(),
        Health::Healthy,
        "the recovery after the unlink"
    );

    // No verdict, no new attempt: Degraded is not death.
    assert!(
        {
            tokio::time::sleep(Duration::from_millis(100)).await;
            kill_rx.try_recv().is_err()
        },
        "a failing connect never names the verdict"
    );
    assert_eq!(
        meta.attempts.load(Ordering::Relaxed),
        attempts_at_latch,
        "a degradation is the same attempt"
    );
    // THE SPOKEN WORDS: exactly the four transitions, in order —
    // the latch itself speaks nothing.
    wait_for(|| spoken.lock().expect("the spoken lock").len() == 4).await;
    assert_eq!(
        &*spoken.lock().expect("the spoken lock"),
        &[
            "degraded".to_string(),
            "recovered".to_string(),
            "degraded".to_string(),
            "recovered".to_string(),
        ],
        "each landed flip spoke its word, once, in order"
    );
    let _ = std::fs::remove_file(&path);
}

/// THE RETIRE LAW: the watch lives only while the state is one
/// of the two living shapes it owns. A `Dying` move (a kill in
/// flight) retires it — and a healthy endpoint afterwards must
/// NOT resurrect the dying attempt: the recovery stroke is
/// guarded, `Dying` is nobody's to flip from the watch.
#[test]
fn the_watch_retires_on_a_death_and_never_strokes_a_shape_it_does_not_own() {
    tcp_test(async {
        use std::sync::atomic::AtomicBool;
        use std::sync::atomic::Ordering;
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let healthy = std::sync::Arc::new(AtomicBool::new(false));
        let port = flip_status_server(healthy.clone()).await;
        let state = meta.state.subscribe();
        let (kill_tx, _kill_rx) = kill_channel();
        let check = Check::Http {
            url: format!("http://127.0.0.1:{port}/healthz"),
            status: None,
            timeout: Some(Duration::from_secs(2)),
            frequency: Some(Duration::from_millis(50)),
        };
        // The latch needs a passing probe FIRST — boot healthy, let
        // it latch, then sour.
        healthy.store(true, Ordering::Relaxed);
        let task = tokio::spawn(super::probe_http(
            state,
            meta.clone(),
            None,
            kill_tx,
            check,
            |_| {},
        ));
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        healthy.store(false, Ordering::Relaxed);
        wait_for(|| {
            *meta.state.borrow()
                == crate::entity::State::Degraded(crate::entity::DegradedReason::Check)
        })
        .await;

        // THE KILL IN FLIGHT: Dying lands under the watch.
        meta.state.send_replace(crate::entity::State::Dying);
        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Dying,
            "the watch retired without a stroke"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Failed,
            "the watch never touched the fact on the way out"
        );

        // The endpoint recovers — the dead attempt stays dead.
        healthy.store(true, Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Dying,
            "a recovery stroke never resurrects a dying attempt"
        );
    });
}

/// THE DUAL ROLE: the check's `timeout` is the verdict window
/// during the latch AND the per-probe bound in the watch. The
/// endpoint answers instantly at the latch (the 2s-knob-bounded
/// latch probes ride through), then stalls 400ms — longer than
/// the 300ms `timeout` — and every watch-probe now TIMES OUT:
/// a probe that exceeds the bound is a FAILED probe, and a
/// failed probe DEGRADES.
#[test]
fn a_probe_slower_than_the_timeout_is_a_failed_probe_that_degrades() {
    tcp_test(async {
        use std::sync::atomic::AtomicBool;
        use std::sync::atomic::Ordering;
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let stalled = std::sync::Arc::new(AtomicBool::new(false));
        let port = stalling_status_server(stalled.clone()).await;
        let state = meta.state.subscribe();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Http {
            url: format!("http://127.0.0.1:{port}/healthz"),
            status: None,
            timeout: Some(Duration::from_millis(300)),
            frequency: Some(Duration::from_millis(50)),
        };
        tokio::spawn(super::probe_http(
            state,
            meta.clone(),
            None,
            kill_tx,
            check,
            |_| {},
        ));

        // The latch rides the instant answers: alive before the
        // first stall can land.
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(*meta.health.borrow(), Health::Healthy);

        // THE STALL: 400ms answers against a 300ms bound — the
        // timeout IS the failed probe.
        stalled.store(true, Ordering::Relaxed);
        wait_for(|| {
            *meta.state.borrow()
                == crate::entity::State::Degraded(crate::entity::DegradedReason::Check)
        })
        .await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Failed,
            "a timed-out probe degrades with its fact"
        );
        assert!(
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
                kill_rx.try_recv().is_err()
            },
            "a stalled endpoint in the watch degrades — it never verdicts"
        );
    });
}

// ---- THE TWO CAUSES, the probe's guards ----

use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

/// The probe NEVER overwrites a `Dependency` cause with `Check`: a
/// failing probe against a dependency-degraded attempt strokes
/// nothing — the state, the health fact, and the spoken line all
/// stay put (the mark is the dep-watchdog's verdict, not this
/// probe's to rewrite).
#[test]
fn a_failing_probe_over_a_dependency_cause_strokes_nothing() {
    tcp_test(async {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let serving = std::sync::Arc::new(AtomicBool::new(true));
        let port = flip_listener_server(serving.clone()).await;
        let state = meta.state.subscribe();
        let (kill_tx, mut kill_rx) = kill_channel();
        let check = Check::Port {
            host: String::from("127.0.0.1"),
            port,
            timeout: Some(Duration::from_secs(2)),
            frequency: Some(Duration::from_millis(50)),
        };
        let spoken = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let spoken_tx = spoken.clone();
        tokio::spawn(super::probe_port(
            state,
            meta.clone(),
            None,
            kill_tx,
            check,
            move |body| {
                spoken_tx
                    .lock()
                    .expect("the spoken lock")
                    .push(body.to_string())
            },
        ));

        // The latch, then the DEPENDENCY mark lands over the live attempt
        // (forced: the dep-watchdog's landing, the check's opinion absent).
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        meta.state.send_replace(crate::entity::State::Degraded(
            crate::entity::DegradedReason::Dependency,
        ));

        // The endpoint sours: failing probes rain — and stroke nothing.
        serving.store(false, Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Degraded(crate::entity::DegradedReason::Dependency),
            "the cause keeps its owner: no check rewrite"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the twin-stroke pair is untouched: the fact moves with its stroke"
        );
        assert!(
            spoken.lock().expect("the spoken lock").is_empty(),
            "a stroke that never landed never speaks: {:?}",
            spoken.lock().expect("the spoken lock")
        );
        assert!(
            kill_rx.try_recv().is_err(),
            "degraded is not death — no verdict rides the kill channel"
        );

        // The endpoint heals: a passing probe must not CLEAR the dead
        // dependency either (the dep-watchdog owns that recovery).
        serving.store(true, Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Degraded(crate::entity::DegradedReason::Dependency),
            "the pass never clears a dead dependency"
        );
        assert!(spoken.lock().expect("the spoken lock").is_empty());
    });
}

/// The pass recovers ONLY `Degraded(Check)` — pinned beside the
/// dependency guards: a check-degraded attempt over a HEALTHY
/// endpoint recovers to alive, the twin stroke rides home, and the
/// spoken line names it. (The Check cause's own law, unchanged.)
#[test]
fn the_pass_recovers_only_the_check_cause() {
    tcp_test(async {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let serving = std::sync::Arc::new(AtomicBool::new(true));
        let port = flip_listener_server(serving.clone()).await;
        let state = meta.state.subscribe();
        let (kill_tx, _kill_rx) = kill_channel();
        let check = Check::Port {
            host: String::from("127.0.0.1"),
            port,
            timeout: Some(Duration::from_secs(2)),
            frequency: Some(Duration::from_millis(50)),
        };
        tokio::spawn(super::probe_port(
            state,
            meta.clone(),
            None,
            kill_tx,
            check,
            |_| {},
        ));

        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        // The check's own verdict lands, then the endpoint heals.
        serving.store(false, Ordering::Relaxed);
        wait_for(|| {
            *meta.state.borrow()
                == crate::entity::State::Degraded(crate::entity::DegradedReason::Check)
        })
        .await;
        serving.store(true, Ordering::Relaxed);
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(*meta.health.borrow(), Health::Healthy);
    });
}
