//! The operations registry's unit pins: insert-after-a-valid-task, the
//! id/kind/targets/stage view, the stages forwarding, the conclusion's
//! single broadcast + the entry's exit, and the no-gaps subscription.

use super::*;
use crate::entity::PresetName;
use crate::supervisor::progress::Emitter;
use crate::wire::OperationEvent;
use crate::wire::OperationKind;
use crate::wire::PinOutcome;
use crate::wire::PinResponse;
use crate::wire::ValidatedTarget;
use crate::wire::WalkProgress;
use crate::wire::WalkReceipt;
use std::time::Duration;

/// Drain every event currently standing in a feed receiver.
fn drain(rx: &mut tokio::sync::broadcast::Receiver<OperationEvent>) -> Vec<OperationEvent> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

/// Wait for the forwarding pump to settle the registry — the stage (or
/// the exit) the frames should have produced, polled with yields.
async fn until(what: &str, mut seen: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !seen() {
        assert!(
            std::time::Instant::now() < deadline,
            "the registry never {what}"
        );
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

#[tokio::test]
async fn a_registered_operation_is_on_the_record_with_its_view() {
    let operations = Operations::new();
    let (emitter, _nobody) = Emitter::channel();
    let id = operations.register(
        OperationKind::Restart,
        vec![ValidatedTarget {
            name: ProcessName::new("api"),
            preset: None,
        }],
        emitter.tap(),
    );
    let (mut rx, snapshot) = operations.subscribe_and_snapshot();
    assert_eq!(snapshot.len(), 1, "the entry is in flight");
    let view = &snapshot[0];
    assert_eq!(view.id, id);
    assert_eq!(view.kind, OperationKind::Restart);
    assert_eq!(
        view.targets,
        vec![ValidatedTarget {
            name: ProcessName::new("api"),
            preset: None,
        }]
    );
    assert_eq!(view.stage, None, "no stage until the walk speaks");
    // The stamp is the separator's format: ISO-8601 UTC at second
    // precision — a real calendar word, parseable back.
    view.registered_at
        .parse::<jiff::Timestamp>()
        .expect("the registered stamp is a real ISO-8601 instant");

    // The `registered` event spoke; the fresh subscriber's buffer was
    // drained of it (the snapshot already carries the fact).
    assert!(
        drain(&mut rx).is_empty(),
        "no raced events survive the snapshot"
    );

    // The id counter is a daemon-lifetime monotone: the next operation
    // never reuses it.
    let (emitter_two, _nobody_two) = Emitter::channel();
    let id_two = operations.register(OperationKind::Pin, vec![], emitter_two.tap());
    assert!(id_two > id, "ids increase forever");
}

#[tokio::test]
async fn every_stage_updates_the_entry_and_lands_on_the_feed_in_order() {
    let operations = Operations::new();
    let (emitter, _nobody) = Emitter::channel();
    let id = operations.register(
        OperationKind::Pin,
        vec![ValidatedTarget {
            name: ProcessName::new("api"),
            preset: Some(PresetName::new("default")),
        }],
        emitter.tap(),
    );

    // A feed subscriber attached BEFORE the walk speaks: it hears
    // `registered` (already spoken) plus every stage, in walk order.
    let (mut rx, _) = operations.subscribe_and_snapshot();

    emitter.validated(vec![ValidatedTarget {
        name: ProcessName::new("api"),
        preset: Some(PresetName::new("default")),
    }]);
    emitter.waiting_healthy_deps();
    emitter.waiting_pre_spawn();
    until("advanced the stage to pre-spawn", || {
        matches!(
            &operations.subscribe_and_snapshot().1[0].stage,
            Some(WalkProgress::WaitingPreSpawn)
        )
    })
    .await;

    // The entry's stage is the LATEST frame; the feed heard the whole
    // sequence, registered first, stages verbatim.
    let (_, snapshot) = operations.subscribe_and_snapshot();
    assert!(matches!(
        snapshot[0].stage,
        Some(WalkProgress::WaitingPreSpawn)
    ));
    let events = drain(&mut rx);
    // NO `registered` replay: that event predates this subscription —
    // its fact already stood in the snapshot; only the stages follow.
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, OperationEvent::Registered { .. })),
        "no replay of a pre-subscription event: {events:?}"
    );
    let stages: Vec<WalkProgress> = events
        .iter()
        .filter_map(|event| match event {
            OperationEvent::Progress { stage, .. } => Some(stage.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        stages,
        vec![
            WalkProgress::Validated(vec![ValidatedTarget {
                name: ProcessName::new("api"),
                preset: Some(PresetName::new("default")),
            }]),
            WalkProgress::WaitingHealthyDeps,
            WalkProgress::WaitingPreSpawn,
        ],
        "the feed hears every frame, in walk order"
    );
    let _ = id;
}

#[tokio::test]
async fn the_conclusion_broadcasts_once_and_the_entry_leaves_the_snapshot() {
    let operations = Operations::new();
    let (emitter, _nobody) = Emitter::channel();
    let id = operations.register(
        OperationKind::Revive,
        vec![ValidatedTarget {
            name: ProcessName::new("api"),
            preset: None,
        }],
        emitter.tap(),
    );
    let (mut rx, _) = operations.subscribe_and_snapshot();

    // The walk's tail: one stage, then the terminal — the payload IS
    // the reply DTO.
    emitter.waiting_spawn();
    emitter.success(WalkReceipt::Pin(PinResponse {
        pinned: vec![PinOutcome {
            name: ProcessName::new("api"),
            preset: crate::entity::PresetName::new("default"),
        }],
    }));
    until("concluded the operation", || {
        operations.subscribe_and_snapshot().1.is_empty()
    })
    .await;

    // The snapshot is in-flight only: the settled operation is gone.
    let (_, snapshot) = operations.subscribe_and_snapshot();
    assert!(snapshot.is_empty(), "late subscribers see what still runs");

    // The feed's tail: the stage, then the conclusion — exactly once,
    // the terminal verbatim.
    let events = drain(&mut rx);
    let concluded: Vec<&OperationEvent> = events
        .iter()
        .filter(|event| matches!(event, OperationEvent::Concluded { .. }))
        .collect();
    assert_eq!(
        concluded.len(),
        1,
        "one conclusion per operation: {events:?}"
    );
    assert!(matches!(
        concluded[0],
        OperationEvent::Concluded {
            terminal: WalkProgress::Success(_),
            ..
        }
    ));
    let stages: Vec<WalkProgress> = events
        .iter()
        .filter_map(|event| match event {
            OperationEvent::Progress { stage, .. } => Some(stage.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(stages, vec![WalkProgress::WaitingSpawn]);
    let _ = id;
}

#[tokio::test]
async fn a_channel_closed_without_a_terminal_still_concludes_the_entry() {
    let operations = Operations::new();
    let id = {
        // The emitter dies with this scope: every sender drops, the
        // tap's channel closes — no terminal ever spoken.
        let (emitter, _nobody) = Emitter::channel();
        operations.register(OperationKind::Restart, vec![], emitter.tap())
    };
    let (mut rx, _) = operations.subscribe_and_snapshot();
    until("reaped the vanished walk", || {
        operations.subscribe_and_snapshot().1.is_empty()
    })
    .await;
    let events = drain(&mut rx);
    match events.last() {
        Some(OperationEvent::Concluded {
            terminal: WalkProgress::Failure { reason, .. },
            ..
        }) => assert!(
            reason.contains("closed without a terminal"),
            "the synthetic verdict concludes: {reason}"
        ),
        other => panic!("the synthetic verdict concludes: {other:?}"),
    }
    let _ = id;
}

#[tokio::test]
async fn the_no_gaps_subscription_drops_only_pre_snapshot_events() {
    let operations = Operations::new();
    let (emitter, _nobody) = Emitter::channel();
    let id = operations.register(
        OperationKind::Restart,
        vec![ValidatedTarget {
            name: ProcessName::new("api"),
            preset: None,
        }],
        emitter.tap(),
    );
    // A stage spoken BEFORE the subscription — its fact lands in the
    // snapshot (the entry's stage), its event in nobody's buffer.
    emitter.validated(vec![ValidatedTarget {
        name: ProcessName::new("api"),
        preset: None,
    }]);
    until("advanced the stage to validated", || {
        operations.subscribe_and_snapshot().1[0].stage.is_some()
    })
    .await;

    let (mut rx, snapshot) = operations.subscribe_and_snapshot();
    assert!(matches!(
        snapshot[0].stage,
        Some(WalkProgress::Validated(_))
    ));
    assert!(
        drain(&mut rx).is_empty(),
        "the raced event was drained — its fact is already in the snapshot"
    );

    // A stage spoken AFTER the subscription streams — it was not in
    // the snapshot, so it must arrive.
    emitter.waiting_kill();
    until("advanced the stage to waiting-kill", || {
        matches!(
            &operations.subscribe_and_snapshot().1[0].stage,
            Some(WalkProgress::WaitingKill)
        )
    })
    .await;
    let events = drain(&mut rx);
    assert_eq!(
        events,
        vec![OperationEvent::Progress {
            id,
            stage: WalkProgress::WaitingKill,
        }],
        "post-snapshot events stream, pre-snapshot events never replay"
    );
}
