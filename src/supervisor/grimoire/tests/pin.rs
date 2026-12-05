use super::*;

#[tokio::test]
async fn pin_walks_the_closure_gated_and_lands_the_whole_subtree_alive() {
    let grimoire = Arc::new(grimoire_from_yaml(FOREST));
    grimoire.relay_state_changes();

    let resolved = grimoire
        .pin(&ProcessName::new("api"), None, GATE, None)
        .await
        .expect("the pin succeeds");
    assert_eq!(resolved.as_str(), "production", "the default-pin preset");

    wait_for_named("postgres alive", || {
        state_of(&grimoire, "postgres") == State::Alive
    })
    .await;
    wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
    // The gate honored the topo order: postgres rose first.
    assert!(
        spawn_at(&grimoire, "postgres") <= spawn_at(&grimoire, "api"),
        "deps before dependents"
    );
    assert!(grimoire.is_pinned(&ProcessName::new("api")));
    assert!(
        !grimoire.is_pinned(&ProcessName::new("postgres")),
        "the auto-raised dep is NOT pinned — the keep-alive is api's deps vec"
    );

    // The walk's own refs are gone: the pins entry + api's deps vec
    // (on the catalog entry) are the ONLY strong refs now (the
    // structural latch).
    let api_meta = grimoire
        .metadata(&ProcessName::new("api"))
        .expect("api is cataloged");
    assert_eq!(api_meta.deps.lock().len(), 1, "one direct dep wired");
}

#[tokio::test]
async fn a_repin_with_the_resolved_preset_is_a_no_op() {
    let grimoire = Arc::new(grimoire_from_yaml(FOREST));
    let mut events = grimoire.events.subscribe();
    grimoire.relay_state_changes();
    tokio::time::sleep(Duration::from_millis(50)).await;

    grimoire
        .pin(&ProcessName::new("api"), None, GATE, None)
        .await
        .expect("first pin");
    wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
    let pid = pid_of(&grimoire, "api");
    // Drain the first pin's announcements before judging the re-pin.
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if events.try_recv().is_err() {
            tokio::time::sleep(Duration::from_millis(20)).await;
            if events.try_recv().is_err() {
                break;
            }
        }
    }

    // Second pin, same resolved preset: no respawn, no new Pinned
    // event (watch fires on change; the pin vec is untouched).
    grimoire
        .pin(&ProcessName::new("api"), None, GATE, None)
        .await
        .expect("idempotent re-pin");
    assert_eq!(pid_of(&grimoire, "api"), pid, "the attempt was reused");
    // Give any phantom event a beat, then require silence on Pinned.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !events
            .try_recv()
            .is_ok_and(|event| matches!(event, LifecycleEvent::Pinned { .. })),
        "an idempotent re-pin must not re-announce"
    );
}

#[tokio::test]
async fn pin_promotes_a_live_dependency_without_respawning_it() {
    let grimoire = Arc::new(grimoire_from_yaml(FOREST));
    grimoire.relay_state_changes();

    grimoire
        .pin(&ProcessName::new("api"), None, GATE, None)
        .await
        .expect("api pin raises the closure");
    wait_for_named("postgres alive", || {
        state_of(&grimoire, "postgres") == State::Alive
    })
    .await;
    let postgres_pid = pid_of(&grimoire, "postgres");

    // Promotion: pinning the dep directly reuses the instantiation.
    grimoire
        .pin(&ProcessName::new("postgres"), None, GATE, None)
        .await
        .expect("the promotion");
    assert!(
        grimoire.is_pinned(&ProcessName::new("postgres")),
        "now a root"
    );
    assert_eq!(
        pid_of(&grimoire, "postgres"),
        postgres_pid,
        "one instantiation per name — no respawn"
    );
    assert_eq!(state_of(&grimoire, "postgres"), State::Alive);
}

#[tokio::test]
async fn unpin_latches_while_another_holder_remains() {
    let grimoire = Arc::new(grimoire_from_yaml(FOREST));
    grimoire.relay_state_changes();

    grimoire
        .pin(&ProcessName::new("api"), None, GATE, None)
        .await
        .expect("api pin");
    grimoire
        .pin(&ProcessName::new("postgres"), None, GATE, None)
        .await
        .expect("postgres pin");
    wait_for_named("postgres alive", || {
        state_of(&grimoire, "postgres") == State::Alive
    })
    .await;

    // Unpin the dep: api's deps vec still holds it — Alive-but-unpinned.
    grimoire
        .unpin(&ProcessName::new("postgres"))
        .await
        .expect("the release");
    assert!(!grimoire.is_pinned(&ProcessName::new("postgres")));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        state_of(&grimoire, "postgres"),
        State::Alive,
        "the latch holds: a dependent keeps it alive"
    );

    // Unpin api: the LAST ref chain releases — the cascade takes the
    // dep down with the root. The unpin's await already landed api's
    // banish; the cascade's dep follows on its own watchdog.
    grimoire
        .unpin(&ProcessName::new("api"))
        .await
        .expect("the release");
    wait_for(|| state_of(&grimoire, "api") == State::Banished).await;
    wait_for_named("postgres banished", || {
        eprintln!("POLL postgres {:?}", state_of(&grimoire, "postgres"));
        state_of(&grimoire, "postgres") == State::Banished
    })
    .await;
    assert!(
        grimoire.handle(&ProcessName::new("api")).is_none(),
        "no strong ref survives the cascade"
    );
}

#[tokio::test]
async fn unpin_cascades_the_auto_raised_closure() {
    let grimoire = Arc::new(grimoire_from_yaml(FOREST));
    grimoire.relay_state_changes();
    let mut events = grimoire.events.subscribe();
    tokio::time::sleep(Duration::from_millis(50)).await;

    grimoire
        .pin(&ProcessName::new("api"), None, GATE, None)
        .await
        .expect("the pin");
    wait_for_named("postgres alive", || {
        state_of(&grimoire, "postgres") == State::Alive
    })
    .await;
    let postgres_pid = pid_of(&grimoire, "postgres");

    grimoire
        .unpin(&ProcessName::new("api"))
        .await
        .expect("the release");
    wait_for(|| state_of(&grimoire, "api") == State::Banished).await;
    wait_for_named("postgres banished", || {
        eprintln!("POLL postgres {:?}", state_of(&grimoire, "postgres"));
        state_of(&grimoire, "postgres") == State::Banished
    })
    .await;
    wait_for(|| !crate::util::signal::pid_alive(postgres_pid)).await;

    // The cascade's attribution: the auto-raised dep was Pruned (the
    // Pinned announcement from the walk is drained on the way).
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut pruned = None;
    while Instant::now() < deadline {
        match events.try_recv() {
            Ok(LifecycleEvent::Pruned { name }) if name.as_str() == "postgres" => {
                pruned = Some(name);
                break;
            }
            Ok(_) => continue,
            Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
    assert!(
        pruned.is_some(),
        "the sole-held dep is attributed to the cascade"
    );
}

#[tokio::test]
async fn a_pin_over_a_crashed_dependency_holds_and_marks_deps_failed() {
    // A third root that also needs postgres: pinning it while
    // postgres is a HELD corpse does NOT refuse — the pin always
    // succeeds, and the retention law lands web `deps-failed`
    // holding the crashed dep (restart is the retry verb).
    let yaml = format!(
        "{FOREST}\n  - name: web\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n    depends_on: [postgres]\n"
    );
    let grimoire = Arc::new(grimoire_from_yaml(&yaml));
    grimoire.relay_state_changes();

    // postgres: pinned directly, then crashed — a held corpse.
    grimoire
        .pin(&ProcessName::new("postgres"), None, GATE, None)
        .await
        .expect("postgres pin");
    wait_for_named("postgres alive", || {
        state_of(&grimoire, "postgres") == State::Alive
    })
    .await;
    crate::util::signal::signal_group(pid_of(&grimoire, "postgres"), libc::SIGKILL);
    wait_for_named("postgres crashed", || {
        matches!(state_of(&grimoire, "postgres"), State::Crashed(_))
    })
    .await;

    // THE PIN OVER THE CORPSE LANDS THE HOLD — the retention law:
    // the gate refuses on the corpse and web keeps its selection,
    // holding the crashed dep (restart is the retry verb).
    grimoire
        .pin(&ProcessName::new("web"), None, GATE, None)
        .await
        .expect("the hold lands");
    let web_handle = grimoire
        .handle(&ProcessName::new("web"))
        .expect("the hold materialized the handle");
    assert_eq!(
        *web_handle.state.borrow(),
        State::DepsFailed,
        "the failed gate is a hold, not a revert"
    );
    // The selection is kept (the retry's raise target) and the
    // crashed dep is HELD (the deps vec is the keep-alive — no
    // cascade touched the corpse).
    let web_meta = grimoire
        .metadata(&ProcessName::new("web"))
        .expect("cataloged");
    assert!(
        web_meta.selection.borrow().is_some(),
        "the hold keeps its raise target"
    );
    assert_eq!(web_meta.deps.lock().len(), 1, "the hold keeps its closure");
    assert_eq!(*web_handle.state.borrow(), State::DepsFailed);
    assert!(matches!(state_of(&grimoire, "postgres"), State::Crashed(_)));
}

#[tokio::test]
async fn a_failed_dep_raise_leaves_nothing_half_spawned() {
    // The dep cannot exec: its raise lands the spawn-failed corpse,
    // api's gate refuses into the hold — AND THE PIN SUCCEEDS (the
    // pin law: successful beside validation failure; the state is
    // the outcome). The wreckage is KEPT: the corpse held by the
    // hold's deps vec, the hold held by the pins entry — nothing
    // half-spawned, nothing reverted.
    let yaml = "
processes:
  - name: broken
    cmd: /definitely/not/executable
  - name: api
    presets:
      - name: default
        cmd: /bin/sh
        args: [-c, 'sleep 30']
        depends_on: [broken]
";
    let grimoire = Arc::new(grimoire_from_yaml(yaml));
    grimoire.relay_state_changes();

    let resolved = grimoire
        .pin(&ProcessName::new("api"), None, GATE, None)
        .await
        .expect("the pin succeeds — the state is the outcome");
    assert_eq!(resolved.as_str(), "default");
    wait_for(|| matches!(state_of(&grimoire, "broken"), State::Crashed(_))).await;
    wait_for(|| state_of(&grimoire, "api") == State::DepsFailed).await;

    // THE PINS ENTRY INSTALLED for the hold — the hold is held, and
    // the retry cascade is the way out.
    assert!(
        grimoire
            .pins
            .read()
            .iter()
            .any(|pin| pin.name == ProcessName::new("api")),
        "the hold landed pinned"
    );
    let api = grimoire
        .metadata(&ProcessName::new("api"))
        .expect("cataloged");
    assert_eq!(
        *api.state.borrow(),
        State::DepsFailed,
        "the gate refusal is the hold, not a revert"
    );
    assert_eq!(api.deps.lock().len(), 1, "the hold keeps its closure");

    // The dep: a spawn-failed CORPSE, on record and STAYING.
    assert!(
        grimoire.handle(&ProcessName::new("broken")).is_some(),
        "the corpse's handle stays for the revive"
    );
}

#[tokio::test]
async fn a_banished_process_can_be_re_pinned_as_a_fresh_spawn() {
    let grimoire = Arc::new(grimoire_from_yaml(
        "processes:\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
    ));
    grimoire.relay_state_changes();
    let name = ProcessName::new("sleeper");

    grimoire
        .pin(&name, None, GATE, None)
        .await
        .expect("first pin");
    wait_for(|| state_of(&grimoire, "sleeper") == State::Alive).await;
    let first_pid = pid_of(&grimoire, "sleeper");
    grimoire.unpin(&name).await.expect("release");
    wait_for(|| state_of(&grimoire, "sleeper") == State::Banished).await;

    grimoire.pin(&name, None, GATE, None).await.expect("re-pin");
    wait_for(|| state_of(&grimoire, "sleeper") == State::Alive).await;
    assert_ne!(pid_of(&grimoire, "sleeper"), first_pid, "a fresh entity");
    assert_eq!(
        grimoire
            .metadata(&name)
            .expect("cataloged")
            .attempts
            .load(std::sync::atomic::Ordering::Relaxed),
        2,
        "the re-pin was the second attempt"
    );
}

#[tokio::test]
async fn unpin_refuses_unknown_and_unpinned_names() {
    let grimoire = grimoire_from_yaml(FOREST);
    let err = match grimoire.unpin(&ProcessName::new("ghost")).await {
        Err(err) => err,
        Ok(_) => panic!("unknown names are 404s"),
    };
    assert!(matches!(err, ForestError::Unknown { .. }), "{err:?}");
    let err = match grimoire.unpin(&ProcessName::new("api")).await {
        Err(err) => err,
        Ok(_) => panic!("unpinned names are refused"),
    };
    assert!(matches!(err, ForestError::NotPinned { .. }), "{err:?}");
}
