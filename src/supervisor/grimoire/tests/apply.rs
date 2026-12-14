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
