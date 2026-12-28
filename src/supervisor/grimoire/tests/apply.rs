use super::*;

/// THE APPLY's law: the diff runs over the catalog
/// keyed by NAME. A kept process's view syncs wholesale; a
/// dropped process is RELEASED (the catalog entry gone); an added
/// name is INSTALLED fresh `Idle`. The diff DTO names all three.
#[tokio::test]
async fn the_apply_diff_runs_over_the_catalog() {
    let grimoire = Arc::new(grimoire_from_yaml(TWO_PROCESSES));
    let fresh = resolved_from_yaml(
        "
processes:
  - name: postgres
    cmd: postgres-16
  - name: added
    cmd: newcomer
",
    );

    let diff = grimoire.apply_diff(&fresh, Duration::from_secs(1));

    // The name-level facts: api released, added installed, nothing
    // running so nothing restarted.
    let released: Vec<_> = diff.released.iter().map(|n| n.as_str()).collect();
    let added: Vec<_> = diff.added.iter().map(|n| n.as_str()).collect();
    assert_eq!(released, vec!["api"], "the removed name is released");
    assert_eq!(added, vec!["added"], "the added name is installed");
    assert!(diff.restarted.is_empty(), "nothing was running");

    // The removed process left the catalog entirely.
    assert!(
        !grimoire
            .metadata
            .read()
            .contains_key(&ProcessName::new("api")),
        "released: the catalog no longer speaks the name"
    );

    // The kept process's view speaks new.
    let postgres = grimoire
        .metadata
        .read()
        .get(&ProcessName::new("postgres"))
        .expect("kept")
        .clone();
    assert_eq!(
        postgres.default_pin().cmd,
        "postgres-16",
        "the view synced to the new body"
    );

    // The added process is INSTALLED but stays IDLE — the config is
    // the catalog's truth, not a command: it rises when a verb
    // claims it, the same lazy law as every boot-time node.
    let newcomer = grimoire
        .metadata
        .read()
        .get(&ProcessName::new("added"))
        .expect("installed")
        .clone();
    assert_eq!(
        newcomer.default_pin().cmd,
        "newcomer",
        "its body is the new config's"
    );
    assert_eq!(
        *newcomer.state.borrow(),
        State::Idle,
        "installed idle — no verb has claimed it"
    );
    assert!(
        grimoire.handle(&ProcessName::new("added")).is_none(),
        "no handle: nothing raised it"
    );
}

/// HOT-ADDED RELAY PARITY: a process installed by `apply_diff` must arm
/// its state + selection relays onto `grimoire.events` identically to a
/// boot-time process, and re-invoking `relay_state_changes` must never
/// double-relay it.
#[tokio::test]
async fn an_added_process_relays_state_and_selection_changes() {
    let grimoire = Arc::new(grimoire_from_yaml(TWO_PROCESSES));
    grimoire.relay_state_changes();
    let mut events = grimoire.events.subscribe();

    let fresh = resolved_from_yaml(
        "
processes:
  - name: postgres
    cmd: /usr/bin/true
  - name: newcomer
    cmd: /usr/bin/true
",
    );
    let diff = grimoire.apply_diff(&fresh, Duration::from_secs(1));
    assert_eq!(diff.added, vec![ProcessName::new("newcomer")]);

    // Idempotence guard: calling relay_state_changes again must not spawn
    // duplicate relay tasks for either kept or hot-added processes.
    grimoire.relay_state_changes();

    // Give the freshly-spawned relay tasks one beat to park on `changed()`.
    tokio::task::yield_now().await;
    tokio::time::sleep(Duration::from_millis(20)).await;

    let newcomer = grimoire
        .metadata(&ProcessName::new("newcomer"))
        .expect("installed");
    let body = newcomer.default_pin();
    newcomer.selection.send_replace(Some(body));
    newcomer.state.send_replace(State::Alive);

    tokio::time::sleep(Duration::from_millis(30)).await;

    let mut state_count = 0usize;
    let mut selection_count = 0usize;
    while let Ok(event) = events.try_recv() {
        match event {
            LifecycleEvent::State { name, state }
                if name == ProcessName::new("newcomer") && state == State::Alive =>
            {
                state_count += 1;
            }
            LifecycleEvent::Selection { name, preset }
                if name == ProcessName::new("newcomer")
                    && preset == Some(crate::entity::PresetName::new("default")) =>
            {
                selection_count += 1;
            }
            _ => {}
        }
    }
    assert_eq!(state_count, 1, "hot-added process relays State once");
    assert_eq!(
        selection_count, 1,
        "hot-added process relays Selection once"
    );
}

/// HOT-RELOAD CYCLIC MARK SYNC: an already-wired edge (`a -> b`, originally
/// acyclic so `is_cyclic == false`) whose target later gains `b -> a` via
/// `apply_diff` refreshes its `is_cyclic` bit on the live `deps` edge.
#[tokio::test]
async fn sync_config_refreshes_cyclic_flag_on_live_edges() {
    let grimoire = Arc::new(grimoire_from_yaml(
        "
processes:
  - name: a
    cmd: /usr/bin/true
    depends_on: [b]
  - name: b
    cmd: /usr/bin/true
",
    ));
    let meta_a = grimoire.metadata(&ProcessName::new("a")).unwrap();
    let meta_b = grimoire.metadata(&ProcessName::new("b")).unwrap();
    grimoire.ensure_watchdog(&ProcessName::new("b"), Arc::clone(&meta_b));
    let handle_b = grimoire.ensure_handle(&ProcessName::new("b"), &meta_b);
    *meta_a.deps.lock() = vec![crate::entity::DependencyEdge::direct(handle_b, false)];
    assert!(!meta_a.deps.lock()[0].is_cyclic, "starts acyclic");

    let fresh = resolved_from_yaml(
        "
processes:
  - name: a
    cmd: /usr/bin/true
    depends_on: [b]
  - name: b
    cmd: /usr/bin/true
    depends_on: [a]
",
    );
    let _ = grimoire.apply_diff(&fresh, Duration::from_secs(1));

    assert!(
        meta_a.deps.lock()[0].is_cyclic,
        "live wired edge refreshes is_cyclic after hot-reload creates cycle"
    );
}

/// REWIRE SELECTION SYNC + BIRTH LAW: a `depends_on`-only `apply_diff`
/// raises a newly-added dep, updates `meta.selection.depends_on` while
/// preserving birth-only fields (like `stop_timeout`), drops the dep
/// when removed, and re-raises it if re-added later — all without
/// restarting the live parent.
#[tokio::test]
async fn rewire_updates_selection_depends_on_and_preserves_birth_fields() {
    let _cell = crate::test_resources::server().await;
    let grimoire = Arc::new(grimoire_from_yaml(
        "
processes:
  - name: root
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    stop_timeout: 2s
  - name: dep
    cmd: /bin/sh
    args: [-c, 'sleep 30']
",
    ));
    grimoire
        .pin(
            &ProcessName::new("root"),
            None,
            Duration::from_secs(5),
            None,
        )
        .await
        .expect("pin root");
    let root_meta = grimoire.metadata(&ProcessName::new("root")).unwrap();
    let dep_meta = grimoire.metadata(&ProcessName::new("dep")).unwrap();
    assert_eq!(*root_meta.state.borrow(), State::Alive);
    assert_eq!(*dep_meta.state.borrow(), State::Idle);

    // Apply 1: add `dep` AND change sync-only `stop_timeout` (2s -> 9s).
    let added = resolved_from_yaml(
        "
processes:
  - name: root
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    stop_timeout: 9s
    depends_on: [dep]
  - name: dep
    cmd: /bin/sh
    args: [-c, 'sleep 30']
",
    );
    let diff = grimoire.apply_diff(&added, Duration::from_secs(5));
    assert!(diff.restarted.is_empty(), "edge-only change never restarts");

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if *dep_meta.state.borrow() == State::Alive
            && root_meta
                .selection
                .borrow()
                .as_ref()
                .is_some_and(|s| s.depends_on == vec![ProcessName::new("dep")])
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        *dep_meta.state.borrow(),
        State::Alive,
        "new dep auto-initializes without restarting root"
    );
    let sel = root_meta.selection.borrow().clone().expect("selected");
    assert_eq!(sel.depends_on, vec![ProcessName::new("dep")]);
    assert_eq!(
        sel.stop_timeout,
        Duration::from_secs(2),
        "birth-only fields stay untouched (birth law)"
    );
    assert_eq!(
        root_meta
            .attempts
            .load(std::sync::atomic::Ordering::Relaxed),
        1,
        "root never restarted"
    );

    // Apply 2: remove `dep` -> `dep` banishes AND `root.selection.depends_on` clears.
    let removed = resolved_from_yaml(
        "
processes:
  - name: root
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    stop_timeout: 9s
  - name: dep
    cmd: /bin/sh
    args: [-c, 'sleep 30']
",
    );
    let _ = grimoire.apply_diff(&removed, Duration::from_secs(5));
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if *dep_meta.state.borrow() == State::Banished
            && root_meta
                .selection
                .borrow()
                .as_ref()
                .is_some_and(|s| s.depends_on.is_empty())
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(*dep_meta.state.borrow(), State::Banished);
    assert!(
        root_meta
            .selection
            .borrow()
            .as_ref()
            .expect("selected")
            .depends_on
            .is_empty()
    );

    // Apply 3: re-add `dep` -> `dep` auto-initializes AGAIN without restarting root.
    let _ = grimoire.apply_diff(&added, Duration::from_secs(5));
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if *dep_meta.state.borrow() == State::Alive
            && root_meta
                .selection
                .borrow()
                .as_ref()
                .is_some_and(|s| s.depends_on == vec![ProcessName::new("dep")])
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        *dep_meta.state.borrow(),
        State::Alive,
        "re-added dep auto-initializes on subsequent apply"
    );
    assert_eq!(
        root_meta
            .attempts
            .load(std::sync::atomic::Ordering::Relaxed),
        1,
        "root still never restarted"
    );

    grimoire.unpin(&ProcessName::new("root")).await.unwrap();
}

/// REMOVING A CYCLIC BACK-EDGE VIA APPLY: on `a -> b -> c -> a` pinned at `a`,
/// dropping `c -> a` clears `c.deps`, clears `c.selection.depends_on`, clears
/// `c.cyclic()`, and keeps `a`, `b`, and `c` alive untouched.
#[tokio::test]
async fn removing_a_cyclic_back_edge_via_apply_updates_selection_and_drops_edge() {
    let _cell = crate::test_resources::server().await;
    let grimoire = Arc::new(grimoire_from_yaml(
        "
processes:
  - name: a
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    depends_on: [b]
  - name: b
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    depends_on: [c]
  - name: c
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    depends_on: [a]
",
    ));
    grimoire
        .pin(&ProcessName::new("a"), None, Duration::from_secs(5), None)
        .await
        .expect("pin a");
    let meta_a = grimoire.metadata(&ProcessName::new("a")).unwrap();
    let meta_b = grimoire.metadata(&ProcessName::new("b")).unwrap();
    let meta_c = grimoire.metadata(&ProcessName::new("c")).unwrap();
    assert_eq!(
        meta_c.selection.borrow().as_ref().unwrap().depends_on,
        vec![ProcessName::new("a")]
    );

    let broken = resolved_from_yaml(
        "
processes:
  - name: a
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    depends_on: [b]
  - name: b
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    depends_on: [c]
  - name: c
    cmd: /bin/sh
    args: [-c, 'sleep 30']
",
    );
    let _ = grimoire.apply_diff(&broken, Duration::from_secs(5));

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if meta_c.deps.lock().is_empty()
            && meta_c
                .selection
                .borrow()
                .as_ref()
                .is_some_and(|s| s.depends_on.is_empty())
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(meta_c.deps.lock().is_empty(), "c.deps dropped a");
    assert!(
        meta_c
            .selection
            .borrow()
            .as_ref()
            .unwrap()
            .depends_on
            .is_empty(),
        "c.selection.depends_on dropped a"
    );
    assert!(meta_c.cyclic().is_empty(), "cyclic mark cleared");
    assert_eq!(*meta_a.state.borrow(), State::Alive);
    assert_eq!(*meta_b.state.borrow(), State::Alive);
    assert_eq!(*meta_c.state.borrow(), State::Alive);

    grimoire.unpin(&ProcessName::new("a")).await.unwrap();
}

/// DETACHED UNROOTED CYCLE COLLAPSE: when an unrooted pair `{b, c}` has
/// `c -> b` (`Direct`) and `b -> c` (`Weak`), `unrooted_direct_sources(b)`
/// walks upstream to `c` so releasing `b` still cascades through `c`.
#[test]
fn unrooted_direct_sources_finds_upstream_source_of_detached_cycle() {
    let grimoire = grimoire_from_yaml(
        "
processes:
  - name: a
    cmd: /usr/bin/true
  - name: b
    cmd: /usr/bin/true
    depends_on: [c]
  - name: c
    cmd: /usr/bin/true
    depends_on: [b]
",
    );
    let meta_b = grimoire.metadata(&ProcessName::new("b")).unwrap();
    let meta_c = grimoire.metadata(&ProcessName::new("c")).unwrap();
    let (tx_b, _rx_b) = tokio::sync::mpsc::unbounded_channel();
    let (tx_c, _rx_c) = tokio::sync::mpsc::unbounded_channel();
    let handle_b = Arc::new(crate::entity::ProcessHandle {
        name: ProcessName::new("b"),
        state: meta_b.state.clone(),
        pid: std::sync::atomic::AtomicU32::new(0),
        spawned_at_ms: std::sync::atomic::AtomicU64::new(0),
        master: parking_lot::Mutex::new(None),
        kill_tx: tx_b,
        state_lock: parking_lot::Mutex::new(()),
        probe: parking_lot::Mutex::new(None),
    });
    let handle_c = Arc::new(crate::entity::ProcessHandle {
        name: ProcessName::new("c"),
        state: meta_c.state.clone(),
        pid: std::sync::atomic::AtomicU32::new(0),
        spawned_at_ms: std::sync::atomic::AtomicU64::new(0),
        master: parking_lot::Mutex::new(None),
        kill_tx: tx_c,
        state_lock: parking_lot::Mutex::new(()),
        probe: parking_lot::Mutex::new(None),
    });
    grimoire
        .handles
        .write()
        .insert(ProcessName::new("b"), Arc::downgrade(&handle_b));
    grimoire
        .handles
        .write()
        .insert(ProcessName::new("c"), Arc::downgrade(&handle_c));
    *meta_c.deps.lock() = vec![crate::entity::DependencyEdge::direct(
        Arc::clone(&handle_b),
        true,
    )];
    *meta_b.deps.lock() = vec![crate::entity::DependencyEdge::cyclic(&handle_c)];

    let sources: Vec<ProcessName> = grimoire
        .unrooted_direct_sources(&ProcessName::new("b"))
        .into_iter()
        .map(|h| h.name.clone())
        .collect();
    assert_eq!(sources, vec![ProcessName::new("c")]);
}

/// THE APPLY'S SECRETS LAW (132): a `secrets` change on the RUNNING
/// preset restarts in place; another preset's and a hook's never do —
/// the restart is the process/preset list's alone. The bodies sit on
/// a faked `Alive` selection: the classification only — the flip
/// lands, and with no watchdog seated nothing walks.
#[tokio::test]
async fn a_secrets_change_restarts_the_running_preset_alone() {
    let dev_secrets = |env: &str| {
        format!(
            "
processes:
  - name: app
    presets:
      - name: dev
        cmd: /usr/bin/true
        secrets:
          - name: db-pass
            env: {env}
        pre_spawn:
          - cmd: /usr/bin/true
            secrets:
              - name: hook-pass
                env: HOOK_PASS
      - name: prod
        cmd: /usr/bin/true
        secrets:
          - name: db-pass
            env: DB_PASS
"
        )
    };
    let hook_secrets = |env: &str| {
        format!(
            "
processes:
  - name: app
    presets:
      - name: dev
        cmd: /usr/bin/true
        secrets:
          - name: db-pass
            env: DB_PASS
        pre_spawn:
          - cmd: /usr/bin/true
            secrets:
              - name: hook-pass
                env: {env}
      - name: prod
        cmd: /usr/bin/true
        secrets:
          - name: db-pass
            env: DB_PASS
"
        )
    };
    let grimoire = Arc::new(grimoire_from_yaml(&dev_secrets("DB_PASS")));
    let meta = grimoire.metadata(&ProcessName::new("app")).unwrap();
    // The faked life: `Alive` with the dev body as the birth — the
    // classification's two watches. The birth body is captured BEFORE
    // any apply: the flip rewrites the selection, the view syncs.
    let from = meta.default_pin();
    assert_eq!(from.preset.as_str(), "dev");
    assert_eq!(from.secrets[0].env, "DB_PASS");
    meta.selection.send_replace(Some(from.clone()));
    meta.state.send_replace(State::Alive);

    // The hook's list edited: SYNC ONLY — the diff never reads the
    // four hook lists.
    let diff = grimoire.apply_diff(
        &resolved_from_yaml(&hook_secrets("HOOK_URL")),
        Duration::from_secs(1),
    );
    assert!(
        diff.restarted.is_empty(),
        "a hook's secrets edit syncs only: {:?}",
        diff.restarted
    );

    // Another preset's list edited: silent until that preset is
    // selected — only the RUNNING preset's body is compared.
    let prod_edited = "
processes:
  - name: app
    presets:
      - name: dev
        cmd: /usr/bin/true
        secrets:
          - name: db-pass
            env: DB_PASS
        pre_spawn:
          - cmd: /usr/bin/true
            secrets:
              - name: hook-pass
                env: HOOK_PASS
      - name: prod
        cmd: /usr/bin/true
        secrets:
          - name: db-pass
            env: DB_URL
";
    let diff = grimoire.apply_diff(&resolved_from_yaml(prod_edited), Duration::from_secs(1));
    assert!(
        diff.restarted.is_empty(),
        "another preset's secrets edit restarts nothing: {:?}",
        diff.restarted
    );

    // The RUNNING preset's list edited: the in-place restart — the
    // `config-apply` voice's classification, the flip visible here.
    let diff = grimoire.apply_diff(
        &resolved_from_yaml(&dev_secrets("DB_URL")),
        Duration::from_secs(1),
    );
    assert_eq!(
        diff.restarted,
        vec![ProcessName::new("app")],
        "the running preset's secrets edit restarts in place"
    );

    // THE PIN'S CLOSURE: two bodies differing only in `secrets`
    // EXECUTE differently — a swap between them moves the attempt.
    // The twin silence: a hook-only swap never is.
    let dev_body = |yaml: &str| -> ProcessInstruction {
        resolved_from_yaml(yaml)
            .processes
            .get(&ProcessName::new("app"))
            .and_then(|node| node.presets.get(&PresetName::new("dev")))
            .expect("the dev body")
            .clone()
    };
    let to = dev_body(&dev_secrets("DB_URL"));
    assert!(
        super::super::restart::bodies_differ(&from, &to),
        "a secrets-only swap is an execution change"
    );
    let to_hook = dev_body(&hook_secrets("HOOK_URL"));
    assert!(
        !super::super::restart::bodies_differ(&from, &to_hook),
        "a hook-only swap moves no attempt"
    );
}

/// THE APPLY'S PREFIX LAW: an entry's `prefix` edited is an execution
/// change — the derived compare carries the edit (no new clause), the
/// running attempt restarts in place, the fresh raise reading the
/// renamed names.
#[test]
fn a_prefix_edit_restarts_the_running_attempt_in_place() {
    let prefixed = |name: &str| {
        format!(
            "
processes:
  - name: app
    cmd: /usr/bin/true
    env_files:
      - path: ./app.env
        prefix: {name}
"
        )
    };
    let grimoire = Arc::new(grimoire_from_yaml(&prefixed("P_")));
    let meta = grimoire.metadata(&ProcessName::new("app")).unwrap();
    let from = meta.default_pin();
    meta.selection.send_replace(Some(from.clone()));
    meta.state.send_replace(State::Alive);

    // THE EDIT: the prefix renamed — the diff restarts in place.
    let diff = grimoire.apply_diff(&resolved_from_yaml(&prefixed("Q_")), Duration::from_secs(1));
    assert_eq!(
        diff.restarted,
        vec![ProcessName::new("app")],
        "a prefix edit is an execution change"
    );

    // THE PIN'S CLOSURE: two bodies differing only in a prefix
    // EXECUTE differently — a swap between them moves the attempt.
    let body = |yaml: &str| -> ProcessInstruction {
        resolved_from_yaml(yaml)
            .processes
            .get(&ProcessName::new("app"))
            .and_then(|node| node.presets.get(&PresetName::new("default")))
            .expect("the body")
            .clone()
    };
    let to = body(&prefixed("Q_"));
    assert!(
        super::super::restart::bodies_differ(&from, &to),
        "a prefix-only swap is an execution change"
    );
}

/// THE APPLY'S GATE LAW (134): an `env_whitelist` edit is an execution
/// change — the running preset's own (or the process-level list,
/// riding every preset's instruction) restarts the attempt in place;
/// ANOTHER preset's edit is silent (its raise carries it); a
/// filters-only swap between two bodies EXECUTES differently.
#[tokio::test]
async fn a_filters_edit_restarts_the_running_attempt_alone() {
    let body_of = |yaml: &str, preset: &str| -> ProcessInstruction {
        resolved_from_yaml(yaml)
            .processes
            .get(&ProcessName::new("app"))
            .and_then(|node| node.presets.get(&PresetName::new(preset)))
            .expect("the body")
            .clone()
    };
    let gated = |pattern: &str| {
        format!(
            "
processes:
  - name: app
    presets:
      - name: dev
        cmd: /usr/bin/true
        env_whitelist: [{pattern}]
      - name: prod
        cmd: /usr/bin/true
        env_whitelist: [OTHER_.*]
"
        )
    };
    // The EDITED-ELSEWHERE shape: `dev`'s list identical, `prod`'s
    // renamed — the silent arm's incoming config.
    let gated2 = |pattern: &str| {
        format!(
            "
processes:
  - name: app
    presets:
      - name: dev
        cmd: /usr/bin/true
        env_whitelist: [{pattern}]
      - name: prod
        cmd: /usr/bin/true
        env_whitelist: [RENAMED_.*]
"
        )
    };
    let grimoire = Arc::new(grimoire_from_yaml(&gated("APP_.*")));
    let meta = grimoire.metadata(&ProcessName::new("app")).unwrap();
    // THE RUNNING PRESET: `dev` holds the selection.
    let from = body_of(&gated("APP_.*"), "dev");
    meta.selection.send_replace(Some(from.clone()));
    meta.state.send_replace(State::Alive);

    // THE RUNNING PRESET'S EDIT: the gate's list renamed — the diff
    // restarts in place.
    let diff = grimoire.apply_diff(
        &resolved_from_yaml(&gated("ONE_.*")),
        Duration::from_secs(1),
    );
    assert_eq!(
        diff.restarted,
        vec![ProcessName::new("app")],
        "the running preset's gate edit is an execution change"
    );

    // ANOTHER PRESET'S EDIT: `prod`'s list renamed while `dev` runs —
    // the diff is silent (the swap carries it at prod's raise).
    let grimoire = Arc::new(grimoire_from_yaml(&gated("APP_.*")));
    let meta = grimoire.metadata(&ProcessName::new("app")).unwrap();
    let from = body_of(&gated("APP_.*"), "dev");
    meta.selection.send_replace(Some(from.clone()));
    meta.state.send_replace(State::Alive);
    let diff = grimoire.apply_diff(
        &resolved_from_yaml(&gated2("APP_.*")),
        Duration::from_secs(1),
    );
    assert!(
        diff.restarted.is_empty(),
        "another preset's gate edit is silent: {:?}",
        diff.restarted
    );

    // THE PIN'S CLOSURE: a filters-only swap between two bodies
    // EXECUTES differently.
    let body = |yaml: &str, preset: &str| -> ProcessInstruction {
        resolved_from_yaml(yaml)
            .processes
            .get(&ProcessName::new("app"))
            .and_then(|node| node.presets.get(&PresetName::new(preset)))
            .expect("the body")
            .clone()
    };
    let to = body(&gated("ONE_.*"), "dev");
    assert!(
        super::super::restart::bodies_differ(&from, &to),
        "a filters-only swap is an execution change"
    );
}

/// THE PROCESS-LEVEL GATE RIDES EVERY PRESET: editing the
/// process-level `env_whitelist` (legal beside explicit presets — the
/// env layers' exemption) is an execution change for the running
/// preset, whatever it is.
#[test]
fn a_process_level_filters_edit_restarts_the_running_preset() {
    let body_of = |yaml: &str, preset: &str| -> ProcessInstruction {
        resolved_from_yaml(yaml)
            .processes
            .get(&ProcessName::new("app"))
            .and_then(|node| node.presets.get(&PresetName::new(preset)))
            .expect("the body")
            .clone()
    };
    let gated = |pattern: &str| {
        format!(
            "
processes:
  - name: app
    env_whitelist: [{pattern}]
    presets:
      - name: dev
        cmd: /usr/bin/true
      - name: prod
        cmd: /usr/bin/true
"
        )
    };
    let grimoire = Arc::new(grimoire_from_yaml(&gated("APP_.*")));
    let meta = grimoire.metadata(&ProcessName::new("app")).unwrap();
    let from = body_of(&gated("APP_.*"), "prod");
    meta.selection.send_replace(Some(from.clone()));
    meta.state.send_replace(State::Alive);

    let diff = grimoire.apply_diff(
        &resolved_from_yaml(&gated("ONE_.*")),
        Duration::from_secs(1),
    );
    assert_eq!(
        diff.restarted,
        vec![ProcessName::new("app")],
        "the process-level list rides every preset — its edit restarts"
    );
}

/// THE APPLY'S CUT LAW (135): a `strip_env_prefixes` edit is an
/// execution change — the running preset's own (or the process-level
/// list, riding every preset's instruction) restarts the attempt in
/// place; ANOTHER preset's edit is silent (its raise carries it); a
/// strip-only swap between two bodies EXECUTES differently; absent
/// and `[]` are ONE fact — the derived equality keeps the diff
/// silent between them.
#[tokio::test]
async fn a_strip_edit_restarts_the_running_attempt_alone() {
    let body_of = |yaml: &str, preset: &str| -> ProcessInstruction {
        resolved_from_yaml(yaml)
            .processes
            .get(&ProcessName::new("app"))
            .and_then(|node| node.presets.get(&PresetName::new(preset)))
            .expect("the body")
            .clone()
    };
    let stripped = |list: &str| {
        format!(
            "
processes:
  - name: app
    presets:
      - name: dev
        cmd: /usr/bin/true
        strip_env_prefixes: [{list}]
      - name: prod
        cmd: /usr/bin/true
        strip_env_prefixes: [OTHER_]
"
        )
    };
    // The EDITED-ELSEWHERE shape: `dev`'s list identical, `prod`'s
    // renamed — the silent arm's incoming config.
    let stripped2 = |list: &str| {
        format!(
            "
processes:
  - name: app
    presets:
      - name: dev
        cmd: /usr/bin/true
        strip_env_prefixes: [{list}]
      - name: prod
        cmd: /usr/bin/true
        strip_env_prefixes: [RENAMED_]
"
        )
    };
    let grimoire = Arc::new(grimoire_from_yaml(&stripped("APP_")));
    let meta = grimoire.metadata(&ProcessName::new("app")).unwrap();
    // THE RUNNING PRESET: `dev` holds the selection.
    let from = body_of(&stripped("APP_"), "dev");
    meta.selection.send_replace(Some(from.clone()));
    meta.state.send_replace(State::Alive);

    // THE RUNNING PRESET'S EDIT: the cut's list renamed — the diff
    // restarts in place.
    let diff = grimoire.apply_diff(
        &resolved_from_yaml(&stripped("ONE_")),
        Duration::from_secs(1),
    );
    assert_eq!(
        diff.restarted,
        vec![ProcessName::new("app")],
        "the running preset's cut edit is an execution change"
    );

    // ANOTHER PRESET'S EDIT: `prod`'s list renamed while `dev` runs —
    // the diff is silent (the swap carries it at prod's raise).
    let grimoire = Arc::new(grimoire_from_yaml(&stripped("APP_")));
    let meta = grimoire.metadata(&ProcessName::new("app")).unwrap();
    let from = body_of(&stripped("APP_"), "dev");
    meta.selection.send_replace(Some(from.clone()));
    meta.state.send_replace(State::Alive);
    let diff = grimoire.apply_diff(
        &resolved_from_yaml(&stripped2("APP_")),
        Duration::from_secs(1),
    );
    assert!(
        diff.restarted.is_empty(),
        "another preset's cut edit is silent: {:?}",
        diff.restarted
    );

    // THE PIN'S CLOSURE: a strip-only swap between two bodies
    // EXECUTES differently.
    let to = body_of(&stripped("ONE_"), "dev");
    assert!(
        super::super::restart::bodies_differ(&from, &to),
        "a strip-only swap is an execution change"
    );

    // ABSENT AND `[]` ARE ONE FACT: a body without the field and a
    // body with the empty list are equal — the diff silent between
    // them.
    let bare = "
processes:
  - name: app
    cmd: /usr/bin/true
";
    let emptied = "
processes:
  - name: app
    cmd: /usr/bin/true
    strip_env_prefixes: []
";
    let bare_body = body_of(bare, "default");
    let empty_body = body_of(emptied, "default");
    assert!(
        !super::super::restart::bodies_differ(&bare_body, &empty_body),
        "absent and `[]` are one fact — the diff silent"
    );
}

/// THE PROCESS-LEVEL CUT RIDES EVERY PRESET: editing the
/// process-level `strip_env_prefixes` (legal beside explicit presets
/// — the env layers' exemption) is an execution change for the
/// running preset, whatever it is.
#[test]
fn a_process_level_strip_edit_restarts_the_running_preset() {
    let stripped = |list: &str| {
        format!(
            "
processes:
  - name: app
    strip_env_prefixes: [{list}]
    presets:
      - name: dev
        cmd: /usr/bin/true
      - name: prod
        cmd: /usr/bin/true
"
        )
    };
    let grimoire = Arc::new(grimoire_from_yaml(&stripped("APP_")));
    let meta = grimoire.metadata(&ProcessName::new("app")).unwrap();
    let from = resolved_from_yaml(&stripped("APP_"))
        .processes
        .get(&ProcessName::new("app"))
        .and_then(|node| node.presets.get(&PresetName::new("prod")))
        .expect("the body")
        .clone();
    meta.selection.send_replace(Some(from.clone()));
    meta.state.send_replace(State::Alive);

    let diff = grimoire.apply_diff(
        &resolved_from_yaml(&stripped("ONE_")),
        Duration::from_secs(1),
    );
    assert_eq!(
        diff.restarted,
        vec![ProcessName::new("app")],
        "the process-level cut rides every preset — its edit restarts"
    );
}
