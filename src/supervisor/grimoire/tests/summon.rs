use super::*;

#[tokio::test]
async fn summon_walks_the_lifecycle_and_lands_alive() {
    let _cell = crate::test_resources::server().await;
    // A real child that outlives the test body until its keeper drops
    // it — the summon's returned Arc is the keep-alive.
    let grimoire = Arc::new(grimoire_from_yaml(
        "processes:\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
    ));
    let mut events = grimoire.events.subscribe();
    grimoire.relay_state_changes();
    // Let the relay tasks reach their first poll — a summon runs
    // synchronously and would otherwise collapse the whole walk into
    // one watch value before any relay is watching (watch keeps only
    // the latest value).
    tokio::time::sleep(Duration::from_millis(50)).await;

    let name = ProcessName::new("sleeper");
    let summoned = grimoire
        .summon(
            &name,
            pin_instruction(&grimoire, "sleeper"),
            RaiseReason::Spawn,
        )
        .await
        .expect("the summon succeeds");
    let handle = summoned.handle;
    summoned.outcome.expect("the attempt ran");

    assert_eq!(*handle.state.borrow(), State::Alive);
    assert!(
        handle.pid.load(std::sync::atomic::Ordering::Acquire) > 0,
        "pid recorded"
    );
    assert!(
        handle
            .spawned_at_ms
            .load(std::sync::atomic::Ordering::Acquire)
            > 0,
        "spawn instant recorded"
    );
    assert!(
        grimoire.handle(&name).is_some(),
        "the weak upgrade now lands"
    );
    assert!(
        handle.master.lock().is_some(),
        "the live attempt owns its pty"
    );
    assert_eq!(
        meta_state(&grimoire, &name),
        State::Alive,
        "the handle's channel IS the metadata channel"
    );

    // The selection watch carries the instruction.
    let meta = grimoire.metadata(&name).expect("configured");
    assert!(
        meta.selection.borrow().is_some(),
        "selected before spawning"
    );

    // The SSE fan-out saw the walk's OUTCOME. Note what watch CAN
    // guarantee: latest-value semantics — a synchronous Idle→Summoning
    // →Rising→Alive walk collapses into one version bump, so the relay
    // (even mid-poll) reports the final state plus the selection, and
    // intermediate states may legitimately coalesce away. Clients
    // resync on gaps via GET /processes (the notification-stream
    // contract; these asserts pin the guaranteed floor, not the best
    // case). The relay tasks live on the tokio runtime, so the wait
    // must be async (std sleeps would starve the executor).
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(2);
    let saw_alive = |seen: &Vec<LifecycleEvent>| {
        seen.iter().any(|event| {
            matches!(
                event,
                LifecycleEvent::State {
                    state: State::Alive,
                    ..
                }
            )
        })
    };
    let saw_selection = |seen: &Vec<LifecycleEvent>| {
        seen.iter().any(|event| {
            matches!(
                event,
                LifecycleEvent::Selection {
                    preset: Some(_),
                    ..
                }
            )
        })
    };
    while Instant::now() < deadline && !(saw_alive(&seen) && saw_selection(&seen)) {
        if let Ok(event) = events.try_recv() {
            seen.push(event);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let states: Vec<_> = seen
        .iter()
        .filter_map(|event| match event {
            LifecycleEvent::State { state, .. } => Some(state.clone()),
            _ => None,
        })
        .collect();
    assert!(
        states.contains(&State::Alive),
        "the final state is always delivered: {states:?}"
    );
    assert!(
        seen.iter().any(|event| matches!(
            event,
            LifecycleEvent::Selection {
                preset: Some(_),
                ..
            }
        )),
        "selection fan-out carries the preset: {seen:?}"
    );
}

#[tokio::test]
async fn the_dying_mark_runs_the_whole_death_path() {
    let _cell = crate::test_resources::server().await;
    // THE KILL IS THE MARK: the catalog's birth handle keeps the
    // node alive (the birth law), so the death is COMMANDED, not
    // dropped — the mark is the whole verb, and the watchdog walks
    // the ladder to the reap.
    let grimoire = Arc::new(grimoire_from_yaml(
        "processes:\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
    ));
    grimoire.relay_state_changes();
    let name = ProcessName::new("sleeper");
    let handle = grimoire
        .summon(
            &name,
            pin_instruction(&grimoire, "sleeper"),
            RaiseReason::Spawn,
        )
        .await
        .expect("the summon succeeds");
    wait_for(|| meta_state(&grimoire, &name) == State::Alive).await;

    // THE COMMAND: the dying claim; the watchdog ladder → Banished →
    // the child reaped.
    let pid = handle.handle.pid.load(std::sync::atomic::Ordering::Acquire);
    grimoire
        .metadata(&name)
        .expect("cataloged")
        .state
        .send_replace(State::Dying);
    wait_for(|| meta_state(&grimoire, &name) == State::Banished).await;

    // The child really died AND was reaped: kill(pid, 0) answers ESRCH
    // only once the watcher's reap removed the zombie (macOS has no
    // /proc to probe).
    wait_for(|| !crate::util::signal::pid_alive(pid)).await;

    // The kill owned the ending, and the death banner speaks it
    // BELOW the attempt's raise banner — one continuous history.
    wait_for(|| {
        let text = grimoire.metadata(&name).expect("cataloged").screen_text();
        match (
            text.find("spawn #1 (spawn)"),
            text.find("stopped #1 (unpin)"),
        ) {
            (Some(raise), Some(stopped)) => raise < stopped,
            _ => false,
        }
    })
    .await;
}

#[tokio::test]
async fn a_second_summon_while_alive_is_refused_by_the_gate() {
    let _cell = crate::test_resources::server().await;
    let grimoire = Arc::new(grimoire_from_yaml(
        "processes:\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
    ));
    let name = ProcessName::new("sleeper");
    let keeper = grimoire
        .summon(
            &name,
            pin_instruction(&grimoire, "sleeper"),
            RaiseReason::Spawn,
        )
        .await
        .expect("first summon");
    keeper.outcome.expect("the attempt ran");
    wait_for(|| meta_state(&grimoire, &name) == State::Alive).await;

    let err = match grimoire
        .summon(
            &name,
            pin_instruction(&grimoire, "sleeper"),
            RaiseReason::Spawn,
        )
        .await
    {
        Err(err) => err,
        Ok(_) => panic!("the gate must refuse a second summon"),
    };
    assert!(matches!(err, SpawnError::Gate { .. }), "{err:?}");
    assert!(err.to_string().contains("Alive"), "{err}");
}

#[tokio::test]
async fn a_failed_spawn_leaves_a_crashed_corpse_and_a_gate_blocked_state() {
    let _cell = crate::test_resources::server().await;
    let grimoire = Arc::new(grimoire_from_yaml(
        "processes:\n  - name: ghost\n    cmd: /definitely/not/executable\n",
    ));
    let name = ProcessName::new("ghost");
    let summoned = grimoire
        .summon(
            &name,
            pin_instruction(&grimoire, "ghost"),
            RaiseReason::Spawn,
        )
        .await
        .expect("the corpse handle still comes back");
    let err = summoned
        .outcome
        .expect_err("exec of a nonexistent binary must fail");
    assert!(
        matches!(err, SpawnError::Landed { .. }),
        "the flip-and-await face carries the landing, not the detail: {err:?}"
    );
    let _keeper = summoned.handle;

    assert_eq!(
        meta_state(&grimoire, &name),
        State::Crashed(crate::entity::CrashReason::SpawnFailed),
        "the wreckage is marked for action"
    );
    assert!(
        grimoire.handle(&name).is_some(),
        "the corpse handle stays for a revive"
    );
    let meta = grimoire.metadata(&name).expect("configured");
    assert!(
        meta.selection.borrow().is_some(),
        "the restart target is retained"
    );
}

#[tokio::test]
async fn an_unknown_process_cannot_be_summoned() {
    let grimoire = Arc::new(grimoire_from_yaml(TWO_PROCESSES));
    let err = match grimoire
        .summon(
            &ProcessName::new("ghost"),
            pin_instruction(&grimoire, "postgres"),
            RaiseReason::Spawn,
        )
        .await
    {
        Err(err) => err,
        Ok(_) => panic!("unknown names are refused"),
    };
    assert!(matches!(err, SpawnError::Unknown { .. }), "{err:?}");
}
