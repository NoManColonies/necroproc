use super::*;

#[tokio::test]
async fn a_preset_swap_prunes_the_abandoned_dep_and_rises_with_the_new_one() {
    let _cell = crate::test_resources::server().await;
    let grimoire = Arc::new(grimoire_from_yaml(FOREST));
    grimoire.relay_state_changes();
    let mut events = grimoire.events.subscribe();
    tokio::time::sleep(Duration::from_millis(50)).await;

    grimoire
        .pin(&ProcessName::new("api"), None, GATE, None)
        .await
        .expect("production pin");
    wait_for_named("postgres alive", || {
        state_of(&grimoire, "postgres") == State::Alive
    })
    .await;
    let api_pid = pid_of(&grimoire, "api");

    // The swap: same handle, fresh attempt, postgres abandoned (sole
    // holder = api's old deps vec), redis raised in its place.
    let resolved = grimoire
        .pin(
            &ProcessName::new("api"),
            Some(&crate::entity::PresetName::new("debug")),
            GATE,
            None,
        )
        .await
        .expect("the swap");
    assert_eq!(resolved.as_str(), "debug");

    wait_for_named("redis alive", || {
        state_of(&grimoire, "redis") == State::Alive
    })
    .await;
    wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
    wait_for_named("postgres banished", || {
        eprintln!("POLL postgres {:?}", state_of(&grimoire, "postgres"));
        state_of(&grimoire, "postgres") == State::Banished
    })
    .await;
    assert_ne!(
        pid_of(&grimoire, "api"),
        api_pid,
        "a fresh attempt on the SAME handle"
    );
    let selection = grimoire
        .metadata(&ProcessName::new("api"))
        .expect("cataloged")
        .selection
        .borrow()
        .clone()
        .expect("the swap target is on record");
    assert_eq!(selection.preset.as_str(), "debug");
    assert_eq!(
        grimoire
            .metadata(&ProcessName::new("api"))
            .expect("cataloged")
            .attempts
            .load(std::sync::atomic::Ordering::Relaxed),
        2,
        "the swap was the second attempt"
    );

    // Hub story: the swap re-announced Pinned with the new preset, and
    // the abandoned dep was attributed to the prune.
    let mut saw_pinned_debug = false;
    let mut saw_pruned_postgres = false;
    let deadline = Instant::now() + Duration::from_secs(2);
    while !(saw_pinned_debug && saw_pruned_postgres) && Instant::now() < deadline {
        match events.try_recv() {
            Ok(LifecycleEvent::Pinned { name, preset }) => {
                saw_pinned_debug = name.as_str() == "api" && preset.as_str() == "debug";
            }
            Ok(LifecycleEvent::Pruned { name }) => {
                saw_pruned_postgres = name.as_str() == "postgres";
            }
            _ => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
    assert!(saw_pinned_debug, "the swap re-announces the pin");
    assert!(saw_pruned_postgres, "the abandoned dep was pruned");
}

#[tokio::test]
async fn the_same_preset_swap_mark_is_refused_and_restores_the_prior() {
    let _cell = crate::test_resources::server().await;
    // THE SAME-PRESET REJECT, defense in depth: the mark's preset
    // compared against the ATTEMPT'S birth preset (the frame's
    // capture, one per raise, retained through the corpse). The
    // issuer's pins-record no-op is bypassed here — the mark lands
    // raw — and the drive refuses it: the seat's prior restores,
    // NO walk runs (the attempt stands, the attempts count still).
    let grimoire = Arc::new(grimoire_from_yaml(FOREST));
    grimoire.relay_state_changes();
    tokio::time::sleep(Duration::from_millis(50)).await;

    grimoire
        .pin(&ProcessName::new("api"), None, GATE, None)
        .await
        .expect("production pin");
    wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
    let api = ProcessName::new("api");
    let api_meta = grimoire.metadata(&api).expect("cataloged");
    let api_pid = pid_of(&grimoire, "api");

    // THE REFUSED MARK: the birth preset's own name (the raise's
    // capture is what the drive compares).
    grimoire.seat_restart(
        &api,
        Arc::new(RestartPlan {
            prior: State::Alive,
            reason: RaiseReason::PresetSwap,
            birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
            retiring: None,
            swap_refusal: None,
            hold: Default::default(),
        }),
    );
    api_meta
        .state
        .send_replace(State::SwappingPreset(PresetName::new("production")));
    wait_for_named("api restored to alive", || {
        state_of(&grimoire, "api") == State::Alive
    })
    .await;
    assert_eq!(
        pid_of(&grimoire, "api"),
        api_pid,
        "no walk ran — the attempt stands"
    );
    assert_eq!(
        api_meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "the refused mark raised nothing"
    );
    assert_eq!(
        api_meta
            .selection
            .borrow()
            .as_ref()
            .map(|instruction| instruction.preset.as_str()),
        Some("production"),
        "the birth body keeps its slot"
    );

    // THE ACCEPTED MARK: a different preset drives the shared walk
    // — the fresh body re-derives for the named preset (the
    // announce inside), the new closure's dep rises beneath it, the
    // swap lands the second attempt on the same handle.
    grimoire.seat_restart(
        &api,
        Arc::new(RestartPlan {
            prior: State::Alive,
            reason: RaiseReason::PresetSwap,
            birth_grace: crate::entity::DEFAULT_STOP_TIMEOUT,
            retiring: None,
            swap_refusal: None,
            hold: Default::default(),
        }),
    );
    api_meta
        .state
        .send_replace(State::SwappingPreset(PresetName::new("debug")));
    wait_for_named("api alive on debug", || {
        state_of(&grimoire, "api") == State::Alive
            && api_meta
                .selection
                .borrow()
                .as_ref()
                .is_some_and(|instruction| instruction.preset.as_str() == "debug")
    })
    .await;
    assert_eq!(
        api_meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
        2,
        "the accepted mark raised the second attempt"
    );
    assert_ne!(
        pid_of(&grimoire, "api"),
        api_pid,
        "a fresh attempt on the SAME handle"
    );
    let deps = api_meta.deps.lock();
    assert_eq!(
        deps.iter()
            .filter_map(|edge| edge.direct_handle().map(|held| held.name.as_str()))
            .collect::<Vec<_>>(),
        vec!["redis"],
        "the fresh closure's keep-alive wired the named preset's edges"
    );
}
