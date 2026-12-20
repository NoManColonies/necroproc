use super::*;

#[tokio::test]
async fn kill_runs_the_ladder_and_banishes() {
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    // Adopt a child that would outlive the test un-killed.
    let (event, _) = adoptable(&meta, "sleep 30");
    tx.send(event).expect("watchdog alive");
    tokio::time::sleep(Duration::from_millis(200)).await;

    meta.state.send_replace(State::Alive);
    // THE KILL IS THE MARK: the state flip is the whole command.
    meta.state.send_replace(State::Dying);

    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    // The kill owns the ending and its banner speaks it — one
    // token for the whole unpin family.
    wait_for_async(|| screen_text(&meta).contains("stopped #1 (unpin)")).await;
}

#[tokio::test]
async fn raw_mode_receives_the_literal_ctrl_c_byte() {
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    let (event, _) = adoptable(
        &meta,
        "stty raw -echo; echo raw-ready; set -- $(od -An -tx1 -N1); echo input-$1",
    );
    tx.send(event).expect("watchdog alive");
    wait_for_async(|| screen_text(&meta).contains("raw-ready")).await;
    meta.state.send_replace(State::Alive);
    meta.state.send_replace(State::Dying);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    let text = screen_text(&meta);
    assert!(text.contains("input-03"), "{text:?}");
}

#[tokio::test]
async fn failed_ctrl_c_write_waits_for_grace_without_a_signal_fallback() {
    let meta = metadata();
    meta.selection.send_replace(Some(instruction("/bin/true")));
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    let (mut event, _) = adoptable(&meta, "echo ready-for-stop; exec sleep 30");
    let WatchEvent::Adopt { pump, .. } = &mut event else {
        unreachable!()
    };
    // A read-only descriptor makes the write fail. A signal fallback
    // would end sleep immediately rather than exhausting the grace.
    pump.interrupt = Some(std::fs::File::open("/dev/null").unwrap());
    tx.send(event).expect("watchdog alive");
    wait_for_async(|| screen_text(&meta).contains("ready-for-stop")).await;
    meta.state.send_replace(State::Alive);
    let started = Instant::now();
    meta.state.send_replace(State::Dying);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    assert!(started.elapsed() >= Duration::from_millis(300));
}

#[tokio::test]
async fn a_kill_of_a_corpse_takes_the_quiet_pass() {
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, _tx) = watcher(&grimoire, &meta).await;
    // The birth raise settled into a corpse; its ending was already
    // spoken by the death poll.
    wait_for_async(|| matches!(*meta.state.borrow(), State::Crashed(_))).await;

    meta.state.send_replace(State::Dying);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    // Exactly ONE banner per death: the quiet pass stays silent —
    // the corpse's ending was already spoken by the death poll. The
    // birth raise's separator is the only OTHER daemon line.
    let text = screen_text(&meta);
    assert!(
        !text.contains("stopped #"),
        "the quiet pass adds no banner: {text:?}"
    );
    assert_eq!(
        text.matches("crashed #1").count(),
        1,
        "one banner, the poll's: {text:?}"
    );
}

#[tokio::test]
async fn an_intentional_death_clears_the_selection() {
    let meta = metadata();
    meta.selection
        .send_replace(Some(instruction("/usr/bin/true")));
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    let (event, _) = adoptable(&meta, "sleep 30");
    tx.send(event).expect("watchdog alive");
    tokio::time::sleep(Duration::from_millis(200)).await;

    meta.state.send_replace(State::Alive);
    meta.state.send_replace(State::Dying);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    assert!(
        meta.selection.borrow().is_none(),
        "Banished clears the target"
    );
}

#[tokio::test]
async fn the_grace_ladder_escalates_to_sigkill() {
    // The group leader ignores SIGINT and has no children that would
    // die on its behalf — only the SIGKILL escalation ends it.
    let meta = metadata();
    // The ladder reads the grace from the CURRENT selection (as the
    // raise path always guarantees one by kill time).
    meta.selection.send_replace(Some(instruction("/bin/true")));
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let (_keep, tx) = watcher(&grimoire, &meta).await;
    let (event, _) = adoptable(&meta, "trap '' INT; while :; do :; done");
    tx.send(event).expect("watchdog alive");
    tokio::time::sleep(Duration::from_millis(200)).await;

    meta.state.send_replace(State::Alive);
    let started = Instant::now();
    meta.state.send_replace(State::Dying);

    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(300),
        "the grace window was honored before the SIGKILL: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "escalation must not drag past the ladder: {elapsed:?}"
    );
}

#[tokio::test]
async fn the_watchdog_task_ends_after_banishing() {
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let name = ProcessName::new(NAME);
    // Settle the claim's raise first.
    let (_keep, _tx) = watcher(&grimoire, &meta).await;
    meta.state.send_replace(State::Dying);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    // THE LIFETIME LAW: the watchdog's seat leaves the map with the
    // banish that ended its handle — the task's own cleanup, not
    // the caller's.
    wait_for_async(|| grimoire.watchdogs.lock().get(&name).is_none()).await;
}

#[tokio::test]
async fn a_pruned_sole_held_dep_is_attributed_on_the_hub() {
    // The cascade's victim: at banish, a dep the STRUCTURAL query says
    // is sole-held (no pin, no other live deps vec) gets a Pruned
    // event; a dep another registered process holds does not. The
    // second holder must be visible to the GRAPH — a bare extra Arc in
    // the test would be invisible to it, which is exactly the
    // strong-count-blindness this query buys. The keep-alive vecs
    // live on the catalog entries.
    fn bare_handle(name: &str) -> Arc<ProcessHandle> {
        Arc::new(ProcessHandle {
            name: ProcessName::new(name),
            state: tokio::sync::watch::channel(State::Alive).0,
            pid: std::sync::atomic::AtomicU32::new(0),
            spawned_at_ms: std::sync::atomic::AtomicU64::new(0),
            master: parking_lot::Mutex::new(None),
            kill_tx: tokio::sync::mpsc::unbounded_channel().0,
            state_lock: parking_lot::Mutex::new(()),
            probe: parking_lot::Mutex::new(None),
        })
    }

    let meta = metadata();
    let grimoire = grimoire(Arc::clone(&meta));
    let mut hub_rx = grimoire.events.subscribe();
    // `sole` travels into the metadata's keep-alive vec as the
    // registry's only known holder; `shared` is ALSO held by a
    // registered second process's deps vec.
    let sole = bare_handle("sole");
    let shared = bare_handle("shared");
    let other = bare_handle("other");
    let other_meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new("other"),
        HashMap::new(),
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    *other_meta.deps.lock() = vec![crate::entity::DependencyEdge::direct(
        Arc::clone(&shared),
        false,
    )];
    grimoire
        .metadata
        .write()
        .insert(ProcessName::new("other"), Arc::clone(&other_meta));
    grimoire
        .handles
        .write()
        .insert(ProcessName::new("other"), Arc::downgrade(&other));
    let grimoire = Arc::new(grimoire);

    let name = ProcessName::new(NAME);
    grimoire.ensure_watchdog(&name, Arc::clone(&meta));
    let (_keep, _tx) = watcher(&grimoire, &meta).await; // settle the claim raise

    // Wire the keep-alive edges AFTER the settle — materialization
    // is the wiring point, and the birth raise owns it.
    *meta.deps.lock() = vec![
        crate::entity::DependencyEdge::direct(sole, false),
        crate::entity::DependencyEdge::direct(shared, false),
    ];
    meta.state.send_replace(State::Dying);

    wait_for_async(|| {
        hub_rx.try_recv().is_ok_and(
            |event| matches!(event, LifecycleEvent::Pruned { ref name } if name.as_str() == "sole"),
        )
    })
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
            !hub_rx
                .try_recv()
                .is_ok_and(|event| matches!(event, LifecycleEvent::Pruned { ref name } if name.as_str() == "shared")),
            "a dep with another STRUCTURAL holder is not pruned"
        );
    let _ = other;
}

// ---- the watchdog mono's own laws ----

#[tokio::test]
async fn dying_preempts_a_mid_gate_retry() {
    // The retry cascade's gate is the kill's inferior: a `dying`
    // claim landing mid-gate aborts the retry before any raise —
    // the queued kill owns the flow, and the unsatisfied dep was
    // never flipped into the cascade.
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
    // A dep parked mid-gate forever: THE ACQUISITION kicks it (its
    // own watchdog claims, constructs, raises), and its check pends
    // on a pattern that never lands (a 30s window the test never
    // waits out) — the attempt sits `rising`/pending, so the root's
    // gate holds unsatisfied-but-never-terminal.
    let mut parked = instruction("/bin/sh");
    parked.args = vec![String::from("-c"), String::from("sleep 30")];
    parked.process = ProcessName::new("dep");
    parked.check = Some(crate::entity::Check::Log {
        pattern: String::from("never-lands-anywhere"),
        timeout: Some(std::time::Duration::from_secs(30)),
    });
    let mut dep_presets = HashMap::new();
    dep_presets.insert(PresetName::new("default"), parked);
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
    grimoire
        .metadata
        .write()
        .insert(ProcessName::new("dep"), Arc::clone(&dep_meta));

    // THE BIRTH RAISE drives into its gate and HOLDS there (the dep
    // never satisfies): the state stands `summoning`, the mark is
    // being driven.
    let name = ProcessName::new(NAME);
    let _token = grimoire.request_raise(&name);
    meta.state.send_replace(State::Summoning);
    grimoire.ensure_watchdog(&name, Arc::clone(&meta));
    let _keep = grimoire.ensure_handle(&name, &meta);
    let tx = grimoire
        .watchdogs
        .lock()
        .get(&name)
        .expect("the seat")
        .cmd
        .clone();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        *meta.state.borrow(),
        State::Summoning,
        "the birth gate is holding on the parked dep"
    );
    // THE ACQUISITION KICKED the dep: its own watchdog claimed,
    // constructed, and raised it — the attempt parks `rising` under
    // its never-landing check, and the keep-alive edge wired at
    // acquisition (the catalog entry's vec holds the dep's Arc).
    wait_for_async(|| matches!(*dep_meta.state.borrow(), State::Rising | State::Summoning)).await;
    assert_eq!(
        meta.deps.lock().len(),
        1,
        "the edge wired at acquisition — the dep is held from the first beat"
    );

    // THE COMMAND: the retry mark flips mid-gate — the birth gate
    // yields (its re-check reads the mark) and the retry's own gate
    // waits on the same parked dep.
    meta.state.send_replace(State::RetryingDeps);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        !matches!(*dep_meta.state.borrow(), State::RetryingDeps),
        "an unsatisfied-but-not-terminal dep is never flipped: {:?}",
        *dep_meta.state.borrow()
    );
    assert_eq!(
        *meta.state.borrow(),
        State::RetryingDeps,
        "the retry's gate is holding — no terminal dep to fail fast on"
    );

    // THE PREEMPTION: the kill lands mid-gate — and the CASCADE
    // proves itself: the root's banish drains the wired vec, the
    // dep's last ref drops, its `dying` mark fires, and its own
    // watchdog reaps the parked attempt down to `banished`.
    meta.state.send_replace(State::Dying);
    wait_for_async(|| matches!(*meta.state.borrow(), State::Banished)).await;
    wait_for_async(|| matches!(*dep_meta.state.borrow(), State::Banished)).await;
    assert_eq!(
        meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "no raise ever executed — the birth gate and the retry gate both held, and the kill took the flow"
    );
    assert!(
        !screen_text(&meta).contains("spawn #"),
        "no attempt spoke: {text:?}",
        text = screen_text(&meta)
    );
    let _ = tx;
}

#[tokio::test]
async fn the_no_orphan_guard_reaps_an_abandoned_child() {
    // THE NO-ORPHAN LAW: the child lives in a guard whose Drop kills
    // the group and reaps — aborting the task mid-flight (a runtime
    // collapse, a cancelled drive) can never orphan a child.
    let meta = metadata();
    let grimoire = Arc::new(grimoire(Arc::clone(&meta)));
    let name = ProcessName::new(NAME);
    let _token = grimoire.request_raise(&name);
    meta.state.send_replace(State::Summoning);
    grimoire.ensure_watchdog(&name, Arc::clone(&meta));
    let _keep = grimoire.ensure_handle(&name, &meta);
    let tx = grimoire
        .watchdogs
        .lock()
        .get(&name)
        .expect("the seat")
        .cmd
        .clone();
    // Settle the birth raise on THIS task.
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline
        && !matches!(*meta.state.borrow(), State::Crashed(_) | State::Alive)
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let (event, pid) = adoptable(&meta, "sleep 30");
    tx.send(event).expect("watchdog alive");
    tokio::time::sleep(Duration::from_millis(200)).await;

    // THE ABORT: the frame drops — the guard fires.
    let seat = grimoire
        .watchdogs
        .lock()
        .remove(&name)
        .expect("the seat for the abort");
    seat.task.abort();
    wait_for_async(|| !crate::util::signal::pid_alive(pid)).await;
}
