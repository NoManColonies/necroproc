use super::*;

const HOLD: &str = r#"
processes:
  - name: app
    presets:
      - {name: old, cmd: /bin/sleep, args: ['60'], depends_on: [peer]}
      - {name: new, cmd: /bin/sh, args: [-c, 'echo FRESH; sleep 60'], depends_on: [shared, added]}
      - {name: via, cmd: /bin/sh, args: [-c, 'echo FRESH; sleep 60'], depends_on: [added]}
      - {name: plain, cmd: /bin/sleep, args: ['60']}
  - name: peer
    cmd: /bin/sh
    args: [-c, "trap '' INT TERM; echo READY; sleep 60"]
    check: {log: {pattern: READY, timeout: 3s}}
    stop_timeout: 700ms
    depends_on: [shared]
  - {name: shared, cmd: /bin/sleep, args: ['60']}
  - {name: added, cmd: /bin/sh, args: [-c, 'echo ADDED; sleep 60'], conflict_with: [peer], depends_on: [shared]}
"#;

fn hold_config(yaml: &str) -> crate::config::ResolvedConfig {
    let dir = std::env::temp_dir();
    let loaded = crate::config::parse_loaded(yaml, &dir.join("hold.yaml")).unwrap();
    crate::config::normalize(loaded, &dir).unwrap()
}

async fn held_forest() -> Arc<Grimoire> {
    let dir = std::env::temp_dir();
    let server = crate::config::resolve_server(None, &dir, &dir, (None, None)).unwrap();
    let g = Arc::new(Grimoire::from_resolved(&hold_config(HOLD), &server));
    g.pin(&ProcessName::new("app"), None, Duration::from_secs(5), None)
        .await
        .unwrap();
    g
}

#[tokio::test]
async fn named_retirement_precedes_the_first_birth_and_keeps_the_shared_pid() {
    use crate::wire::WalkProgress;
    use std::sync::atomic::Ordering;
    for action in ["swap", "via", "kill", "quiet", "plain"] {
        let g = held_forest().await;
        let app = ProcessName::new("app");
        let peer = g.metadata(&ProcessName::new("peer")).unwrap();
        let added = g.metadata(&ProcessName::new("added")).unwrap();
        let pid = |name| {
            g.handle(&ProcessName::new(name))
                .unwrap()
                .pid
                .load(Ordering::Acquire)
        };
        let before = pid("shared");
        let parent = pid("app");
        let (emitter, mut frames) = crate::supervisor::progress::Emitter::channel();
        let walk = if action == "quiet" {
            let next = HOLD.replace("depends_on: [peer]", "depends_on: [shared, added]");
            let diff = g.apply_diff(&hold_config(&next), Duration::from_secs(5));
            assert!(diff.restarted.is_empty());
            None
        } else {
            let g = g.clone();
            let app = app.clone();
            let target = PresetName::new(match action {
                "plain" | "via" => action,
                _ => "new",
            });
            Some(tokio::spawn(async move {
                g.pin(&app, Some(&target), Duration::from_secs(5), Some(&emitter))
                    .await
            }))
        };
        wait_for_async(|| matches!(*peer.state.borrow(), State::Dying)).await;
        if action == "plain" {
            walk.unwrap().await.unwrap().unwrap();
            assert_eq!(
                *peer.state.borrow(),
                State::Dying,
                "unnamed peers exit independently"
            );
            assert!(
                !std::iter::from_fn(|| frames.try_recv().ok())
                    .any(|stage| matches!(stage, WalkProgress::WaitingNewDeps))
            );
        } else {
            assert_eq!(added.attempts.load(Ordering::Relaxed), 0);
            if let Some(walk) = walk {
                assert!(!walk.is_finished());
                assert!(
                    std::iter::from_fn(|| frames.try_recv().ok())
                        .any(|stage| matches!(stage, WalkProgress::WaitingNewDeps))
                );
                if action == "kill" {
                    g.unpin(&app).await.unwrap();
                    walk.await.unwrap().unwrap();
                    assert_eq!(*g.metadata(&app).unwrap().state.borrow(), State::Banished);
                    wait_for_async(|| matches!(*peer.state.borrow(), State::Banished)).await;
                    assert_eq!(added.attempts.load(Ordering::Relaxed), 0);
                    continue;
                }
                walk.await.unwrap().unwrap();
                wait_for_async(|| screen_text(&g.metadata(&app).unwrap()).contains("FRESH")).await;
            } else {
                wait_for_async(|| matches!(*added.state.borrow(), State::Alive)).await;
                assert_eq!(pid("app"), parent);
            }
            assert_eq!(*peer.state.borrow(), State::Banished);
            assert_eq!(pid("shared"), before);
            wait_for_async(|| screen_text(&added).contains("ADDED")).await;
        }
        g.unpin(&app).await.unwrap();
        wait_for_async(|| matches!(*peer.state.borrow(), State::Banished)).await;
    }
}

#[tokio::test]
async fn retirement_expiry_proceeds_but_a_lost_mark_preempts() {
    let g = grimoire(metadata());
    let (tx, state) = tokio::sync::watch::channel(State::Dying);
    let hold = crate::supervisor::admission::Hold {
        peers: [(ProcessName::new("peer"), state)].into(),
        ..Default::default()
    };
    assert!(g.await_retired(&hold, || true, Duration::ZERO).await);
    assert!(!g.await_retired(&hold, || false, Duration::ZERO).await);
    assert_eq!(*tx.borrow(), State::Dying);
}

#[tokio::test]
async fn gate_uses_the_applied_policy_without_raising_the_dependency() {
    use super::super::walk::GateRefusal;
    use super::super::walk::GateVerdict;
    use super::super::walk::walk_gate;

    let parent = metadata();
    let registry = grimoire(parent.clone());
    let dep = metadata();
    let name = ProcessName::new("worker");
    registry.metadata.write().insert(name.clone(), dep.clone());
    parent.state.send_replace(State::Summoning);
    dep.state.send_replace(State::DepsFailed);
    dep.announce_selection(&dep.default_dep());
    for deferred in [true, false] {
        let mut next = dep.default_dep();
        next.deferred = deferred;
        let preset = next.preset.clone();
        dep.sync_config(
            &[(preset.clone(), next)].into(),
            &preset,
            &preset,
            true,
            vec![],
        );
        let verdict = walk_gate(
            &registry,
            &ProcessName::new(NAME),
            &parent,
            std::slice::from_ref(&name),
            InFlight::Raise,
        )
        .await;
        assert!(matches!(
            (deferred, verdict),
            (true, GateVerdict::Opened) | (false, GateVerdict::Refused(GateRefusal::Terminal))
        ));
    }
}

#[tokio::test]
async fn the_gate_accepts_both_degradations_but_waits_for_an_alive_deps_latch() {
    use super::super::walk::GateVerdict;
    use super::super::walk::walk_gate;
    use crate::entity::DegradedReason;
    use crate::entity::Health;

    let parent = metadata();
    let registry = grimoire(parent.clone());
    let dep = metadata();
    let deps = [ProcessName::new("worker")];
    registry
        .metadata
        .write()
        .insert(deps[0].clone(), dep.clone());
    parent.state.send_replace(State::Summoning);
    let name = ProcessName::new(NAME);
    let gate = || walk_gate(&registry, &name, &parent, &deps, InFlight::Raise);
    for (cause, health) in [
        (DegradedReason::Check, Health::Failed),
        (DegradedReason::Dependency, Health::None),
    ] {
        dep.health.send_replace(health);
        dep.state.send_replace(State::Degraded(cause));
        assert!(matches!(
            tokio::time::timeout(Duration::from_secs(1), gate()).await,
            Ok(GateVerdict::Opened)
        ));
    }

    dep.health.send_replace(Health::Pending);
    dep.state.send_replace(State::Alive);
    let pending = gate();
    tokio::pin!(pending);
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut pending)
            .await
            .is_err()
    );
    dep.health.send_replace(Health::Healthy);
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(1), pending).await,
        Ok(GateVerdict::Opened)
    ));
}

/// THE GHOST-NOTIFY LAW, the retry's own half: `abort_retry` on a
/// non-command state bumps nothing (a refusal's notify IS a
/// transition to every receiver — see the grimoire claims' test),
/// while the real revert speaks.
#[test]
fn abort_retry_bumps_only_on_a_real_revert() {
    let meta = metadata();
    let mut rx = meta.state.subscribe();

    meta.state.send_replace(State::Alive);
    rx.borrow_and_update();
    abort_retry(&meta);
    assert!(
        !rx.has_changed().expect("the watch is open"),
        "abort_retry on a live attempt bumped the watch"
    );
    assert_eq!(
        *meta.state.borrow(),
        State::Alive,
        "the live attempt stands"
    );

    meta.state.send_replace(State::RetryingDeps);
    rx.borrow_and_update();
    abort_retry(&meta);
    assert!(
        rx.has_changed().expect("the watch is open"),
        "the abort's revert is a real write and spoke"
    );
    assert_eq!(*meta.state.borrow(), State::DepsFailed, "back to the hold");
}

/// THE RE-ENTRY GUARD under async, verified at the consumption
/// cycle itself: a mark standing + the frame's `in_flight` seat
/// means a raise was dispatched (or a drive is mid-gate) — every
/// intervening wake must NOT re-drive (the flip leg would put a
/// second cascade on the dep; the dispatch would double-spawn).
/// The raise's handoff (`Rising`, raise_attempt's guarded flip on
/// the blocking thread) is what clears the seat. One mark, one
/// drive — for both marks.
#[tokio::test]
async fn one_mark_one_drive_the_in_flight_seat_holds_until_the_handoff() {
    let mut with_dep = instruction("/usr/bin/true");
    with_dep.depends_on = vec![ProcessName::new("dep")];
    let mut presets = HashMap::new();
    presets.insert(PresetName::new("default"), with_dep);
    let meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new(NAME),
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    // A crashed dep: the observable wrong of a re-drive is the flip
    // leg pulling it into the cascade.
    let mut dep_presets = HashMap::new();
    dep_presets.insert(PresetName::new("default"), instruction("/usr/bin/true"));
    let dep_meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new("dep"),
        dep_presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    dep_meta
        .state
        .send_replace(State::Crashed(CrashReason::Exited(None)));
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    grimoire
        .metadata
        .write()
        .insert(ProcessName::new(NAME), Arc::clone(&meta));
    grimoire
        .metadata
        .write()
        .insert(ProcessName::new("dep"), Arc::clone(&dep_meta));
    let name = ProcessName::new(NAME);
    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel::<WatchEvent>();
    drop(cmd_tx); // no commands ever arrive — the wake is the mark's
    let mut child = ChildGuard(None);
    let mut pump = None;
    let mut raise = None;
    let mut birth = None;
    let mut state_rx = meta.state.subscribe();

    // THE RETRY MARK, mid-flight: the seat holds, nothing re-drives.
    meta.state.send_replace(State::RetryingDeps);
    state_rx.borrow_and_update();
    let mut in_flight = Some(InFlight::Retry);
    consume_marks(
        &mut state_rx,
        &mut cmd_rx,
        &mut in_flight,
        &name,
        &meta,
        &grimoire,
        &mut child,
        &mut pump,
        &mut raise,
        &mut birth,
    )
    .await;
    assert_eq!(in_flight, Some(InFlight::Retry), "the seat holds");
    assert!(
        matches!(*dep_meta.state.borrow(), State::Crashed(_)),
        "no re-drive ran the flip leg — the crashed dep was never pulled into a second cascade"
    );
    assert_eq!(
        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "no raise ever dispatched behind the seat"
    );
    // THE HANDOFF: the raise's guarded flip lands — the cycle closes.
    meta.state.send_replace(State::Rising);
    consume_marks(
        &mut state_rx,
        &mut cmd_rx,
        &mut in_flight,
        &name,
        &meta,
        &grimoire,
        &mut child,
        &mut pump,
        &mut raise,
        &mut birth,
    )
    .await;
    assert_eq!(in_flight, None, "the handoff cleared the seat");

    // THE RESTART MARK, the same law: the seat holds through the
    // intervening wakes (the drive never ran — the seat consumption
    // in the grimoire is the proof), the handoff clears it.
    meta.state.send_replace(State::Restarting);
    state_rx.borrow_and_update();
    let mut in_flight = Some(InFlight::Restart);
    consume_marks(
        &mut state_rx,
        &mut cmd_rx,
        &mut in_flight,
        &name,
        &meta,
        &grimoire,
        &mut child,
        &mut pump,
        &mut raise,
        &mut birth,
    )
    .await;
    assert_eq!(in_flight, Some(InFlight::Restart), "the seat holds");
    assert!(
        grimoire.take_restart(&name).is_none(),
        "the plan was never consumed — the walk never ran"
    );
    assert_eq!(
        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "no raise ever dispatched behind the seat"
    );
    // The restart's handoff is its own flip (`summoning`) — and with
    // the seat cleared, a SUMMONING without a birth token still
    // drives nothing.
    meta.state.send_replace(State::Summoning);
    consume_marks(
        &mut state_rx,
        &mut cmd_rx,
        &mut in_flight,
        &name,
        &meta,
        &grimoire,
        &mut child,
        &mut pump,
        &mut raise,
        &mut birth,
    )
    .await;
    assert_eq!(in_flight, None, "the handoff cleared the seat");
    assert_eq!(
        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "a summoning with no birth token drives nothing"
    );
}

/// THE REFUSAL TABLE, the live row: a live prior whose dep-gate
/// refuses lands `deps-failed` — the node was KILLED by its own
/// walk (stage 3 precedes the gate), the fresh closure stays wired
/// (the failed dep included), and the retry cascade is the way
/// out. No raise ever spoke.
#[tokio::test]
async fn a_live_bounce_over_a_dead_dep_lands_the_hold() {
    let mut with_dep = instruction("/usr/bin/true");
    with_dep.depends_on = vec![ProcessName::new("dep")];
    let mut presets = HashMap::new();
    presets.insert(PresetName::new("default"), with_dep);
    let meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new(NAME),
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    // The dep is a CORPSE: the gate refuses fast, no window burned.
    let dep_meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new("dep"),
        {
            let mut presets = HashMap::new();
            presets.insert(PresetName::new("default"), instruction("/usr/bin/true"));
            presets
        },
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    // THE CORPSE'S OWN HANDLE: retained through the failed shape —
    // the acquisition upgrades it (never a re-claim) and the
    // keep-alive wires the failed dep itself.
    dep_meta.state.send_replace(State::Summoning);
    grimoire.ensure_watchdog(&ProcessName::new("dep"), Arc::clone(&dep_meta));
    let _keep_dep = grimoire.ensure_handle(&ProcessName::new("dep"), &dep_meta);
    dep_meta
        .state
        .send_replace(State::Crashed(CrashReason::Exited(Some(1))));
    grimoire
        .metadata
        .write()
        .insert(ProcessName::new("dep"), Arc::clone(&dep_meta));
    // THE VERB'S SHAPE: seat the plan, flip `restarting`.
    grimoire.seat_restart(
        &ProcessName::new(NAME),
        Arc::new(crate::supervisor::grimoire::RestartPlan {
            prior: State::Alive,
            reason: crate::supervisor::spawn::RaiseReason::ManualRestart,
            birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
            retiring: None,
            swap_refusal: None,
            hold: Default::default(),
        }),
    );
    // THE CONSTRUCT LAW: the claim (summoning) precedes the
    // construct — then the settled world the verb classified
    // returns before the mark lands.
    meta.state.send_replace(State::Summoning);
    grimoire.ensure_watchdog(&ProcessName::new(NAME), Arc::clone(&meta));
    // THE KEEP-ALIVE: the test holds the claim's Arc — a dropped
    // strong ref fires `dying` and the weak dies under the walk.
    let _keep_handle = grimoire.ensure_handle(&ProcessName::new(NAME), &meta);
    // THE SETTLED WORLD: a restarted node always carries its
    // selection (retained through every failed shape).
    meta.selection
        .send_replace(Some(instruction("/usr/bin/true")));
    meta.state.send_replace(State::Alive);
    let tx = grimoire
        .watchdogs
        .lock()
        .get(&ProcessName::new(NAME))
        .expect("the seat")
        .cmd
        .clone();
    meta.state.send_replace(State::Restarting);

    wait_for_async(|| matches!(*meta.state.borrow(), State::DepsFailed)).await;
    assert_eq!(
        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "the synthetic live mark has no child and the gate never raised"
    );
    assert_eq!(
        meta.deps.lock().len(),
        1,
        "the fresh closure stays wired — the failed dep included"
    );
    // The seat says Alive, but there was no actual attempt in the frame.
    wait_for_async(|| {
        screen_text(&meta).contains("spawn #1 (manual-restart) refused (deps-failed)")
    })
    .await;
    assert_eq!(*meta.last_death.lock(), None);
    let _ = tx;
}

/// THE REFUSAL TABLE, the corpse row: a corpse prior whose dep-gate
/// refuses STANDS a corpse — `crashed(restart-failed)`, the
/// revivable shape. The quiet pass took nothing (no child was in
/// the frame to kill).
#[tokio::test]
async fn a_corpse_restart_over_a_dead_dep_stands_restart_failed() {
    let mut with_dep = instruction("/usr/bin/true");
    with_dep.depends_on = vec![ProcessName::new("dep")];
    let mut presets = HashMap::new();
    presets.insert(PresetName::new("default"), with_dep);
    let meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new(NAME),
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let dep_meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new("dep"),
        {
            let mut presets = HashMap::new();
            presets.insert(PresetName::new("default"), instruction("/usr/bin/true"));
            presets
        },
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    dep_meta
        .state
        .send_replace(State::Crashed(CrashReason::Exited(Some(1))));
    grimoire
        .metadata
        .write()
        .insert(ProcessName::new("dep"), Arc::clone(&dep_meta));
    grimoire.seat_restart(
        &ProcessName::new(NAME),
        Arc::new(crate::supervisor::grimoire::RestartPlan {
            prior: State::Crashed(CrashReason::Exited(Some(9))),
            reason: crate::supervisor::spawn::RaiseReason::Revive,
            birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
            retiring: None,
            swap_refusal: None,
            hold: Default::default(),
        }),
    );
    meta.state.send_replace(State::Summoning);
    grimoire.ensure_watchdog(&ProcessName::new(NAME), Arc::clone(&meta));
    // THE KEEP-ALIVE: the test holds the claim's Arc — a dropped
    // strong ref fires `dying` and the weak dies under the walk.
    let _keep_handle = grimoire.ensure_handle(&ProcessName::new(NAME), &meta);
    // THE SETTLED WORLD: a restarted node always carries its
    // selection (retained through every failed shape).
    meta.selection
        .send_replace(Some(instruction("/usr/bin/true")));
    meta.state
        .send_replace(State::Crashed(CrashReason::Exited(Some(9))));
    let tx = grimoire
        .watchdogs
        .lock()
        .get(&ProcessName::new(NAME))
        .expect("the seat")
        .cmd
        .clone();
    meta.state.send_replace(State::Restarting);

    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Crashed(CrashReason::RestartFailed)
        )
    })
    .await;
    assert_eq!(
        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "the corpse row never raises"
    );
    let _ = tx;
}

/// THE REFUSAL TABLE, the spawn row: the gate opens (no deps) and
/// the raise fails — every prior lands `crashed(spawn-failed)`,
/// the attempt counter speaks the raise that was attempted.
#[tokio::test]
async fn a_spawn_failure_lands_the_spawn_row() {
    let mut presets = HashMap::new();
    presets.insert(
        PresetName::new("default"),
        instruction("/nonexistent/binary"),
    );
    let meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new(NAME),
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    grimoire.seat_restart(
        &ProcessName::new(NAME),
        Arc::new(crate::supervisor::grimoire::RestartPlan {
            prior: State::Alive,
            reason: crate::supervisor::spawn::RaiseReason::ManualRestart,
            birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
            retiring: None,
            swap_refusal: None,
            hold: Default::default(),
        }),
    );
    // THE CONSTRUCT LAW: the claim (summoning) precedes the
    // construct — then the settled world the verb classified
    // returns before the mark lands.
    meta.state.send_replace(State::Summoning);
    grimoire.ensure_watchdog(&ProcessName::new(NAME), Arc::clone(&meta));
    // THE KEEP-ALIVE: the test holds the claim's Arc — a dropped
    // strong ref fires `dying` and the weak dies under the walk.
    let _keep_handle = grimoire.ensure_handle(&ProcessName::new(NAME), &meta);
    // THE SETTLED WORLD: a restarted node always carries its
    // selection (retained through every failed shape).
    meta.selection
        .send_replace(Some(instruction("/nonexistent/binary")));
    meta.state.send_replace(State::Alive);
    let tx = grimoire
        .watchdogs
        .lock()
        .get(&ProcessName::new(NAME))
        .expect("the seat")
        .cmd
        .clone();
    meta.state.send_replace(State::Restarting);

    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Crashed(CrashReason::SpawnFailed)
        )
    })
    .await;
    assert_eq!(
        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "the attempt never lived — the counter counts lived attempts only"
    );
    let _ = tx;
}

/// THE GATE'S SELF-SEQUENCING: a dep mid-`restarting` (a rival
/// walk owns it) is unsatisfied-but-never-terminal — the
/// dependent's gate WAITS OUT the dep's real verdict instead of
/// failing fast on the mark, and the walk never flips the dep
/// (the restart's dep policy: gate current health, never flip).
#[tokio::test]
async fn the_gate_waits_a_restarting_dep_s_real_verdict() {
    let mut with_dep = instruction("/usr/bin/true");
    with_dep.depends_on = vec![ProcessName::new("dep")];
    let mut presets = HashMap::new();
    presets.insert(PresetName::new("default"), with_dep);
    let meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new(NAME),
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let dep_meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new("dep"),
        {
            let mut presets = HashMap::new();
            presets.insert(PresetName::new("default"), instruction("/usr/bin/true"));
            presets
        },
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    // The dep mid-`restarting` — a rival walk's command mark.
    dep_meta.state.send_replace(State::Restarting);
    grimoire
        .metadata
        .write()
        .insert(ProcessName::new("dep"), Arc::clone(&dep_meta));
    grimoire.seat_restart(
        &ProcessName::new(NAME),
        Arc::new(crate::supervisor::grimoire::RestartPlan {
            prior: State::Alive,
            reason: crate::supervisor::spawn::RaiseReason::ManualRestart,
            birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
            retiring: None,
            swap_refusal: None,
            hold: Default::default(),
        }),
    );
    // THE CONSTRUCT LAW: the claim (summoning) precedes the
    // construct — then the settled world the verb classified
    // returns before the mark lands.
    meta.state.send_replace(State::Summoning);
    grimoire.ensure_watchdog(&ProcessName::new(NAME), Arc::clone(&meta));
    // THE KEEP-ALIVE: the test holds the claim's Arc — a dropped
    // strong ref fires `dying` and the weak dies under the walk.
    let _keep_handle = grimoire.ensure_handle(&ProcessName::new(NAME), &meta);
    // THE SETTLED WORLD: a restarted node always carries its
    // selection (retained through every failed shape).
    meta.selection
        .send_replace(Some(instruction("/usr/bin/true")));
    meta.state.send_replace(State::Alive);
    let tx = grimoire
        .watchdogs
        .lock()
        .get(&ProcessName::new(NAME))
        .expect("the seat")
        .cmd
        .clone();
    meta.state.send_replace(State::Restarting);

    // The gate holds while the dep's mark stands (no fail-fast).
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        *meta.state.borrow(),
        State::Restarting,
        "a restarting dep is unsatisfied-but-never-terminal — the gate waits"
    );
    assert!(
        !matches!(*dep_meta.state.borrow(), State::RetryingDeps),
        "the restart's dep policy never flips a dep"
    );

    // THE DEP'S REAL VERDICT: the rival walk lands alive — the
    // gate opens and this walk raises.
    dep_meta.state.send_replace(State::Alive);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Alive)).await;
    assert_eq!(
        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "the walk raised after the dep's real verdict"
    );
    let _ = tx;
}

/// THE SWAP ARC's first half, at the drive itself: a preset-swap seat
/// carrying the RETIRING body — its `post_cleanup` walks between the
/// old attempt's death (a corpse prior takes the quiet pass) and the
/// fresh birth, reading the SEAT's layers even though the announce
/// has already rewritten the selection to the fresh body. The gate's
/// refusal (a dead dep) lands the corpse row regardless — the era's
/// ending spoke before the word landed.
#[tokio::test]
async fn a_preset_swap_walks_the_retiring_cleanup_before_the_fresh_birth() {
    // THE FRESH BODY — what the swap moves TO; its own layer names
    // the new era (the walk must never read it). The dep edge rides
    // INTO the swap: the gate must have something to REFUSE (the
    // corpse row) — the retiring walk sits before that gate.
    let mut fresh = instruction("/usr/bin/env");
    fresh.env.process_env.set("RETIRING_LAYER", "new-body");
    fresh.depends_on = vec![ProcessName::new("dep")];
    let mut presets = HashMap::new();
    presets.insert(PresetName::new("default"), fresh);
    let meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new(NAME),
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    // A dead dep: the gate refuses — the retiring walk must ALREADY
    // have spoken (it sits before the gate in the drive).
    let dep_meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new("dep"),
        {
            let mut presets = HashMap::new();
            presets.insert(PresetName::new("default"), instruction("/usr/bin/true"));
            presets
        },
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    dep_meta
        .state
        .send_replace(State::Crashed(CrashReason::Exited(Some(1))));
    grimoire
        .metadata
        .write()
        .insert(ProcessName::new("dep"), Arc::clone(&dep_meta));
    // THE RETIRING BODY — what the attempt ran BEFORE the swap; its
    // own layer names the old era.
    let mut retiring = instruction("/usr/bin/true");
    retiring.env.process_env.set("RETIRING_LAYER", "old-body");
    retiring.post_cleanup = vec![crate::entity::LifecycleHook {
        cmd: "/bin/sh".to_string(),
        args: vec![String::from("-c"), String::from("echo era=$RETIRING_LAYER")],
        ..Default::default()
    }];
    // THE VERB'S SHAPE: seat the swap plan (the retiring body
    // aboard), flip `swapping-preset` over a corpse prior.
    grimoire.seat_restart(
        &ProcessName::new(NAME),
        Arc::new(crate::supervisor::grimoire::RestartPlan {
            prior: State::Crashed(CrashReason::Exited(Some(9))),
            reason: crate::supervisor::spawn::RaiseReason::PresetSwap,
            birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
            retiring: Some(retiring),
            swap_refusal: None,
            hold: Default::default(),
        }),
    );
    meta.state.send_replace(State::Summoning);
    grimoire.ensure_watchdog(&ProcessName::new(NAME), Arc::clone(&meta));
    // THE KEEP-ALIVE: the test holds the claim's Arc — a dropped
    // strong ref fires `dying` and the weak dies under the walk.
    let _keep_handle = grimoire.ensure_handle(&ProcessName::new(NAME), &meta);
    // THE SETTLED WORLD: the selection still names the OLD body (the
    // pin captured it at the seat) — the announce rewrites it at the
    // drive's entry.
    meta.selection
        .send_replace(Some(instruction("/usr/bin/true")));
    meta.state
        .send_replace(State::Crashed(CrashReason::Exited(Some(9))));
    let tx = grimoire
        .watchdogs
        .lock()
        .get(&ProcessName::new(NAME))
        .expect("the seat")
        .cmd
        .clone();
    meta.state
        .send_replace(State::SwappingPreset(PresetName::new("default")));

    wait_for_async(|| {
        matches!(
            *meta.state.borrow(),
            State::Crashed(CrashReason::RestartFailed)
        )
    })
    .await;
    let screen = screen_text(&meta);
    assert!(
        screen.contains("post-cleanup #1: /bin/sh -c echo era=") && screen.contains("era=old-body"),
        "the retiring era's ending spoke the seat's layers: {screen:?}"
    );
    assert!(
        !screen.contains("era=new-body"),
        "the fresh body's layer stayed unread: {screen:?}"
    );
    assert_eq!(
        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "the corpse row never raised — the ending spoke regardless"
    );
    assert!(
        meta.selection
            .borrow()
            .as_ref()
            .is_some_and(|selected| selected.cmd == "/usr/bin/env"),
        "the announce landed — the selection names the fresh body"
    );
    let _ = tx;
}
