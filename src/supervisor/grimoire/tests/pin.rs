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

// ---- The early declaration ----

/// The gated closure: the dep's latch only opens after a real 0.5s
/// (the log check waits on the pattern), so the pin walk sits mid-air
/// long enough to observe the declaration and to race it.
const SLOW_CLOSURE: &str = "
processes:
  - name: slowdep
    cmd: /bin/sh
    args: [-c, 'sleep 0.5; echo ready; sleep 30']
    check:
      log:
        pattern: ready
        timeout: 5s
  - name: root
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    depends_on: [slowdep]
";

/// The swap body: the debug preset's latch opens after a real 0.5s —
/// on a word the production attempt never spoke, so the stale screen
/// cannot satisfy it and the swap walk sits mid-air long enough to
/// observe the entry's in-place preset update.
const SWAP_BODY: &str = "
processes:
  - name: api
    presets:
      - name: production
        cmd: /bin/sh
        args: [-c, 'echo up; sleep 30']
      - name: debug
        cmd: /bin/sh
        args: [-c, 'sleep 0.5; echo dbg-up; sleep 30']
        check:
          log:
            pattern: dbg-up
            timeout: 5s
";

/// THE DECLARATION IS EARLY: the glyph flips and the `Pinned` event
/// speaks while the closure still raises — the entry's handle is empty
/// until the walk settles a live root and fills it.
#[tokio::test]
async fn the_entry_declares_while_the_closure_still_rises() {
    let grimoire = Arc::new(grimoire_from_yaml(SLOW_CLOSURE));
    grimoire.relay_state_changes();
    let mut events = grimoire.events.subscribe();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let name = ProcessName::new("root");

    let walk_name = name.clone();
    let walk = {
        let grimoire = Arc::clone(&grimoire);
        tokio::spawn(async move { grimoire.pin(&walk_name, None, GATE, None).await })
    };

    // The glyph flips while the walk is still mid-air — long before the
    // root's own landing (the dep's latch needs its 0.8s).
    wait_for_named("the early entry declared", || grimoire.is_pinned(&name)).await;
    assert_ne!(
        state_of(&grimoire, "root"),
        State::Alive,
        "the walk is still mid-air"
    );
    // The early entry's shape: name + resolved preset, handle empty —
    // the walk owns the root Arc until the settle.
    {
        let pins = grimoire.pins.read();
        let entry = pins
            .iter()
            .find(|pin| pin.name == name)
            .expect("the entry declared");
        assert_eq!(entry.preset.as_str(), "default");
        assert!(
            entry.handle.is_none(),
            "the walk owns the root Arc until the settle fills it"
        );
    }

    // The `Pinned` event spoke at the declaration, not at the
    // conclusion: it precedes the root's alive on the hub.
    let mut pinned_seen = false;
    let mut pinned_before_alive = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        match events.try_recv() {
            Ok(LifecycleEvent::Pinned { name: pinned, .. }) if pinned == name => {
                pinned_seen = true;
            }
            Ok(LifecycleEvent::State { name: spoke, state }) if spoke == name => {
                if state == State::Alive {
                    assert!(
                        pinned_seen,
                        "the Pinned event must speak before the root's alive"
                    );
                    pinned_before_alive = true;
                    break;
                }
            }
            Ok(_) => continue,
            Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
    assert!(pinned_seen, "the Pinned event spoke");
    assert!(pinned_before_alive, "the declaration preceded the landing");

    let resolved = walk.await.expect("joined").expect("the walk succeeds");
    assert_eq!(resolved.as_str(), "default");
    // The settle filled the handle — the keep-alive duty taken.
    let pins = grimoire.pins.read();
    let entry = pins
        .iter()
        .find(|pin| pin.name == name)
        .expect("the entry stays");
    assert!(entry.handle.is_some(), "the settle filled the handle");
}

/// The entry's preset updates IN PLACE — one entry per root, never a
/// second — and the swap-pending root is declared by the same upsert:
/// the record moves at the declaration stroke, while the mark's walk
/// still runs.
#[tokio::test]
async fn an_existing_entry_updates_its_preset_in_place() {
    let grimoire = Arc::new(grimoire_from_yaml(SWAP_BODY));
    grimoire.relay_state_changes();
    let name = ProcessName::new("api");

    grimoire
        .pin(&name, Some(&PresetName::new("production")), GATE, None)
        .await
        .expect("first pin");
    wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
    assert_eq!(grimoire.pins.read().len(), 1, "one entry");

    // The swap: declared early (the record moves NOW), the mark's walk
    // gated by the fresh body's slow latch.
    let walk_name = name.clone();
    let walk = {
        let grimoire = Arc::clone(&grimoire);
        let preset = PresetName::new("debug");
        tokio::spawn(async move { grimoire.pin(&walk_name, Some(&preset), GATE, None).await })
    };
    // THE RECORD MOVES AT THE DECLARATION STROKE — the in-place upsert
    // speaks while the mark's walk is still mid-air. (The mark itself
    // flashes past the polls — the waking watchdog consumes it within
    // one beat — so the observable is the record beside the walk's
    // transients: the fresh body's latch needs its 0.5s.)
    wait_for_named("the record moved while the walk runs", || {
        let moved = grimoire
            .pins
            .read()
            .iter()
            .find(|pin| pin.name == name)
            .is_some_and(|pin| pin.preset.as_str() == "debug");
        moved && state_of(&grimoire, "api") != State::Alive
    })
    .await;
    {
        let pins = grimoire.pins.read();
        let entry = pins
            .iter()
            .find(|pin| pin.name == name)
            .expect("the entry declared");
        assert_eq!(
            entry.preset.as_str(),
            "debug",
            "the record moved with the decision, before the walk landed"
        );
        assert!(
            entry.handle.is_some(),
            "the swap never restructures the handle"
        );
    }

    walk.await.expect("joined").expect("the swap lands");
    wait_for_named("api alive on debug", || {
        state_of(&grimoire, "api") == State::Alive
    })
    .await;
    let pins = grimoire.pins.read();
    assert_eq!(
        pins.len(),
        1,
        "one entry per root — the upsert, never a push"
    );
    assert_eq!(pins[0].preset.as_str(), "debug");
    assert!(pins[0].handle.is_some());
}

#[tokio::test]
async fn pinning_a_raising_dependency_at_its_target_keeps_the_landing() {
    let g = Arc::new(grimoire_from_yaml(SLOW_CLOSURE));
    let root = ProcessName::new("root");
    let dep = ProcessName::new("slowdep");
    let walk = {
        let g = g.clone();
        let root = root.clone();
        tokio::spawn(async move { g.pin(&root, None, GATE, None).await })
    };
    wait_for_named("dep rising", || state_of(&g, "slowdep") == State::Rising).await;
    assert!(!g.is_pinned(&dep));
    g.pin(&dep, None, GATE, None).await.unwrap();
    walk.await.unwrap().unwrap();
    assert!(g.is_pinned(&dep));
    assert_eq!(state_of(&g, "slowdep"), State::Alive);
    g.unpin(&root).await.unwrap();
    g.unpin(&dep).await.unwrap();
}

#[tokio::test]
async fn incompatible_pins_refuse_before_declaration() {
    let g = Arc::new(grimoire_from_yaml(TWO_PROCESSES));
    let name = ProcessName::new("api");
    let meta = g.metadata(&name).unwrap();
    let dep = g.metadata(&ProcessName::new("postgres")).unwrap();
    let birth = meta.default_pin();
    meta.announce_selection(&birth);
    let debug = PresetName::new("debug");
    let mut events = g.events.subscribe();
    for (state, words) in [
        (State::Dying, "dying — ask again when it lands"),
        (
            State::Summoning,
            "summoning — ask again when the walk lands",
        ),
        (State::Rising, "rising — ask again when the walk lands"),
        (
            State::Restarting,
            "restarting — ask again when the walk lands",
        ),
        (
            State::SwappingPreset(birth.preset.clone()),
            "swapping to production — ask again when the walk lands",
        ),
        (
            State::RetryingDeps,
            "retrying its dependencies — ask again when the walk lands",
        ),
    ] {
        meta.state.send_replace(state);
        let prior = g.armed_preset(&name);
        let err = g.pin(&name, Some(&debug), GATE, None).await.unwrap_err();
        assert_eq!(err.to_string(), format!("api is {words}"));
        assert_eq!(g.armed_preset(&name), prior);
        assert_eq!(meta.selection.borrow().as_ref(), Some(&birth));
        assert!(dep.selection.borrow().is_none());
        if prior.is_none() {
            g.pins.write().push(super::super::PinnedRoot {
                name: name.clone(),
                preset: birth.preset.clone(),
                handle: None,
            });
        }
        assert_eq!(
            g.pin(&name, Some(&birth.preset), GATE, None).await.unwrap(),
            birth.preset
        );
        assert!(events.try_recv().is_err());
    }
}

#[tokio::test]
async fn a_refused_swap_restores_the_pin_and_retries_the_hook() {
    let log = write_temp("");
    let g = Arc::new(grimoire_from_yaml(&format!(
        "
processes:
  - name: app
    presets:
      - {{name: a, cmd: /bin/sleep, args: ['60']}}
      - name: b
        cmd: /bin/sleep
        args: ['60']
        on_restart:
          - cmd: /bin/sh
            args: [-c, 'echo tried >> {}; exit 127']
",
        log.display()
    )));
    let name = ProcessName::new("app");
    let a = g.pin(&name, None, GATE, None).await.unwrap();
    let pid = pid_of(&g, "app");
    let meta = g.metadata(&name).unwrap();
    let before = meta.selection.borrow().clone();
    for n in 1..=2 {
        let err = g
            .pin(&name, Some(&PresetName::new("b")), GATE, None)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "on-restart #1 failed (exit 127)");
        assert_eq!(g.armed_preset(&name).as_ref(), Some(&a));
        assert_eq!(*meta.selection.borrow(), before);
        assert_eq!(pid_of(&g, "app"), pid);
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), n);
    }
    g.unpin(&name).await.unwrap();
    std::fs::remove_file(log).unwrap();
}

/// The banished gate's clean exit: an unpin landing before the pin
/// completes flips the root to `Banished`, the settle hold sees it, and
/// the walk concludes cleanly — the resolved preset still the reply, no
/// error — and the entry's removal is the user's unpin speaking, never
/// the walk's.
#[tokio::test]
async fn a_mid_walk_unpin_concludes_the_pin_cleanly() {
    let grimoire = Arc::new(grimoire_from_yaml(SLOW_CLOSURE));
    grimoire.relay_state_changes();
    let name = ProcessName::new("root");

    let walk_name = name.clone();
    let walk = {
        let grimoire = Arc::clone(&grimoire);
        tokio::spawn(async move { grimoire.pin(&walk_name, None, GATE, None).await })
    };
    wait_for_named("the early entry declared", || grimoire.is_pinned(&name)).await;
    wait_for_named("the root mid-raise", || {
        matches!(
            state_of(&grimoire, "root"),
            State::Summoning | State::Rising
        )
    })
    .await;

    // THE USER DROP: the unpin removes the early entry and kills the
    // mid-air raise.
    grimoire.unpin(&name).await.expect("the release");

    let resolved = walk
        .await
        .expect("joined")
        .expect("the walk concludes cleanly — no error");
    assert_eq!(resolved.as_str(), "default", "the decision's preset");
    wait_for_named("root banished", || {
        state_of(&grimoire, "root") == State::Banished
    })
    .await;
    // The entry's removal is the user's unpin, never the walk's.
    assert!(!grimoire.is_pinned(&name), "the walk re-added nothing");
}

/// The mid-walk idempotent re-pin: the identical re-pin reads the EARLY
/// entry and no-ops — no second walk races the first, and the
/// declaration re-speaks nothing.
#[tokio::test]
async fn a_concurrent_identical_pin_no_ops_mid_walk() {
    let grimoire = Arc::new(grimoire_from_yaml(SLOW_CLOSURE));
    grimoire.relay_state_changes();
    let mut events = grimoire.events.subscribe();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let name = ProcessName::new("root");

    let walk_name = name.clone();
    let walk = {
        let grimoire = Arc::clone(&grimoire);
        tokio::spawn(async move { grimoire.pin(&walk_name, None, GATE, None).await })
    };
    wait_for_named("the early entry declared", || grimoire.is_pinned(&name)).await;
    wait_for_named("the root mid-raise", || {
        matches!(
            state_of(&grimoire, "root"),
            State::Summoning | State::Rising
        )
    })
    .await;

    // The identical re-pin: answered from the early entry alone.
    let resolved = grimoire
        .pin(&name, None, GATE, None)
        .await
        .expect("the no-op reply");
    assert_eq!(resolved.as_str(), "default");
    assert!(
        matches!(
            state_of(&grimoire, "root"),
            State::Summoning | State::Rising
        ),
        "the first walk is still mid-air — the re-pin walked nothing"
    );

    let first = walk.await.expect("joined").expect("the walk succeeds");
    assert_eq!(first.as_str(), "default");
    wait_for_named("root alive", || state_of(&grimoire, "root") == State::Alive).await;

    // Exactly ONE Pinned announcement — the declaration's; the no-op
    // re-spoke nothing.
    let deadline = Instant::now() + Duration::from_millis(300);
    let mut pinned = 0usize;
    while Instant::now() < deadline {
        match events.try_recv() {
            Ok(LifecycleEvent::Pinned { name: spoke, .. }) if spoke == name => {
                pinned += 1;
            }
            Ok(_) => continue,
            Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    }
    assert_eq!(pinned, 1, "the declaration spoke once; the no-op silence");
}

/// THE ARMING SWEEP (item 54): every targeted name resolves its OWN
/// preset before any walk — an unpinned name arms its default-pin
/// preset (api's first-declared `production`, the shorthand's implicit
/// `default`), an explicit choice seats after its validation (an
/// unknown refuses whole), and duplicates dedupe in request order.
#[test]
fn the_sweep_arms_each_name_its_own_preset() {
    let grimoire = grimoire_from_yaml(FOREST);

    // THE DEFAULTS: api's default-pin preset is its first declared
    // (production); the shorthand's implicit preset is `default`.
    let armed = grimoire
        .arm_pin(
            &[ProcessName::new("api"), ProcessName::new("postgres")],
            None,
        )
        .expect("the sweep arms");
    assert_eq!(
        armed,
        vec![
            (ProcessName::new("api"), PresetName::new("production")),
            (ProcessName::new("postgres"), PresetName::new("default")),
        ],
        "each name its own default-pin preset"
    );

    // THE DEDUPE: the request's duplicate drops, the first seat keeps.
    let armed = grimoire
        .arm_pin(
            &[
                ProcessName::new("api"),
                ProcessName::new("postgres"),
                ProcessName::new("api"),
            ],
            None,
        )
        .expect("the sweep arms");
    assert_eq!(armed.len(), 2, "the duplicate dropped");
    assert_eq!(armed[0].0.as_str(), "api", "request order kept");

    // THE EXPLICIT seats after its validation: a known preset lands,
    // an unknown refuses the whole sweep — nothing armed.
    let armed = grimoire
        .arm_pin(&[ProcessName::new("api")], Some(&PresetName::new("debug")))
        .expect("the known preset seats");
    assert_eq!(armed[0].1.as_str(), "debug");
    let err = grimoire
        .arm_pin(
            &[ProcessName::new("api"), ProcessName::new("postgres")],
            Some(&PresetName::new("staging")),
        )
        .expect_err("the unknown preset refuses whole");
    assert!(
        matches!(err, ForestError::UnknownPreset { .. }),
        "the refusal names the process and the preset: {err}"
    );
}

/// THE KEEP LAW (item 54, uniform every aim): a name already pinned
/// arms its OWN armed preset — never the default — and the walk on
/// that armed choice is the keep: the attempt is reused, no swap.
#[tokio::test]
async fn a_pinned_name_keeps_its_armed_preset_through_the_sweep() {
    let grimoire = Arc::new(grimoire_from_yaml(FOREST));
    grimoire.relay_state_changes();

    // Pin api onto the NON-default preset — the armed entry says debug.
    grimoire
        .pin(
            &ProcessName::new("api"),
            Some(&PresetName::new("debug")),
            GATE,
            None,
        )
        .await
        .expect("the debug pin");
    wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
    assert_eq!(
        grimoire
            .armed_preset(&ProcessName::new("api"))
            .expect("pinned")
            .as_str(),
        "debug"
    );

    // THE SWEEP'S KEEP: a bare resolution arms the armed preset, NOT
    // the default — the default would drag the pin off debug.
    let armed = grimoire
        .arm_pin(&[ProcessName::new("api")], None)
        .expect("the sweep arms");
    assert_eq!(
        armed[0].1.as_str(),
        "debug",
        "a pinned name arms its own preset, never the default"
    );

    // THE WALK ON THE ARMED CHOICE IS THE KEEP: same attempt, no swap.
    let pid = pid_of(&grimoire, "api");
    let resolved = grimoire
        .pin(
            &ProcessName::new("api"),
            Some(&PresetName::new("debug")),
            GATE,
            None,
        )
        .await
        .expect("the keep");
    assert_eq!(resolved.as_str(), "debug");
    wait_for_named("api still alive", || {
        state_of(&grimoire, "api") == State::Alive
    })
    .await;
    assert_eq!(pid_of(&grimoire, "api"), pid, "the attempt was reused");
}
