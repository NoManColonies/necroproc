use super::*;

#[tokio::test]
async fn the_birth_raise_lands_alive_and_announces_its_body() {
    // THE BIRTH LAW: the constructor claims `summoning`; the
    // watchdog's first wake derives the default-pin body, announces
    // it through the selection, and raises — the state IS the
    // outcome, and the handle exists from here on.
    let mut presets = HashMap::new();
    let mut sleeper = instruction("/bin/sh");
    sleeper.args = vec![String::from("-c"), String::from("sleep 30")];
    presets.insert(PresetName::new("default"), sleeper);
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
    let registry = Arc::new(grimoire(Arc::clone(&meta)));
    let name = ProcessName::new(NAME);

    assert!(meta.selection.borrow().is_none(), "no body yet");
    let (_keep, _tx) = watcher(&registry, &meta).await; // the claim, held
    let _ = _tx;

    assert_eq!(*meta.state.borrow(), State::Alive, "the first raise");
    let handle = registry
        .handle(&name)
        .expect("the claim constructed the handle");
    assert!(
        handle.pid.load(std::sync::atomic::Ordering::Acquire) > 0,
        "a live child"
    );
    let selection = meta.selection.borrow().clone().expect("announced");
    assert_eq!(selection.preset.as_str(), "default");
    assert_eq!(
        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "the birth raise was attempt #1"
    );
    assert!(screen_text(&meta).contains("spawn #1 (spawn)"));
    // The keep-alive edge set wires at materialization (none here).
    assert!(meta.deps.lock().is_empty());
}

#[tokio::test]
async fn a_birth_gate_refusal_lands_the_initial_hold() {
    // The raise's gate refuses on a terminal dep: the initial-raise
    // hold — the claim's handle keeps its closure's deps wired
    // (the keep-alive, the failed dep included), the state marks
    // `deps-failed`, and nothing reverts.
    let dep_meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new("dep"),
        HashMap::new(),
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
    let dep_handle = Arc::new(ProcessHandle {
        name: ProcessName::new("ghost-dep"),
        state: dep_meta.state.clone(),
        pid: std::sync::atomic::AtomicU32::new(0),
        spawned_at_ms: std::sync::atomic::AtomicU64::new(0),
        master: parking_lot::Mutex::new(None),
        kill_tx: tokio::sync::mpsc::unbounded_channel().0,
        state_lock: parking_lot::Mutex::new(()),
        probe: parking_lot::Mutex::new(None),
    });
    // The birth body declares the dep edge.
    let mut with_dep = instruction("/usr/bin/true");
    with_dep.depends_on = vec![ProcessName::new("ghost-dep")];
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
    let registry = Arc::new(grimoire(Arc::clone(&meta)));
    registry
        .metadata
        .write()
        .insert(ProcessName::new("ghost-dep"), Arc::clone(&dep_meta));
    registry
        .handles
        .write()
        .insert(ProcessName::new("ghost-dep"), Arc::downgrade(&dep_handle));
    let name = ProcessName::new(NAME);

    // THE REGISTRY LAW'S STAGING: token, mark, seat, construct —
    // the test holds the claim's Arc across the whole drive.
    let _token = registry.request_raise(&name);
    meta.state.send_replace(State::Summoning);
    registry.ensure_watchdog(&name, Arc::clone(&meta));
    let _keep = registry.ensure_handle(&name, &meta);
    wait_for_async(|| matches!(*meta.state.borrow(), State::DepsFailed)).await;

    let handle = registry
        .handle(&name)
        .expect("the hold keeps the claim's handle");
    assert_eq!(
        meta.deps.lock().len(),
        1,
        "the hold keeps its closure — the failed dep included"
    );
    let _ = handle;
    wait_for_async(|| screen_text(&meta).contains("spawn #1 (spawn) refused (deps-failed)")).await;
    assert_eq!(screen_text(&meta).lines().count(), 1);
    assert_eq!(*meta.last_death.lock(), None);
    assert_eq!(meta.attempts.load(std::sync::atomic::Ordering::Relaxed), 0);
}
