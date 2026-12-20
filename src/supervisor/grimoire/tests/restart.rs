use super::*;

#[tokio::test]
async fn lifecycle_hook_updates_sync_and_the_next_birth_uses_the_applied_grace() {
    let old = r#"
processes:
  - name: app
    cmd: /bin/sleep
    args: ['60']
    stop_timeout: 3s
    on_restart:
      - cmd: /bin/false
    on_healthy:
      - cmd: /bin/true
"#;
    let fresh = old
        .replace(
            "cmd: /bin/sleep",
            "cmd: /bin/sleep\n    screen: {clear_on_start: true}",
        )
        .replace("3s", "150ms")
        .replace("/bin/false", "/bin/true");
    let fresh = format!("{fresh}        args: [fresh-health-hook]\n");
    let grimoire = Arc::new(grimoire_from_yaml(old));
    let name = ProcessName::new("app");
    grimoire.pin(&name, None, GATE, None).await.expect("pin");
    let pid = pid_of(&grimoire, "app");
    let meta = grimoire.metadata(&name).expect("configured app");
    let birth = meta.selection.borrow().clone().expect("initial birth");

    let diff = grimoire.apply_diff(&resolved_from_yaml(&fresh), GATE);
    assert!(diff.restarted.is_empty());
    assert_eq!(pid_of(&grimoire, "app"), pid);
    assert_eq!(meta.selection.borrow().as_ref(), Some(&birth));

    grimoire.restart(&name, None).expect("command restart");
    wait_for_named("app restarts with the applied hooks", || {
        state_of(&grimoire, "app") == State::Alive && pid_of(&grimoire, "app") != pid
    })
    .await;
    let fresh_birth = meta.selection.borrow().clone().expect("new birth");
    assert_eq!(fresh_birth.stop_timeout, Duration::from_millis(150));
    assert!(fresh_birth.clear_on_start);
    assert_eq!(fresh_birth.on_restart[0].cmd, "/bin/true");
    assert_eq!(fresh_birth.on_healthy[0].args, ["fresh-health-hook"]);
    grimoire.unpin(&name).await.expect("release app");
}

#[tokio::test]
async fn restart_bounces_a_live_process_in_place() {
    let grimoire = Arc::new(grimoire_from_yaml(FOREST));
    grimoire.relay_state_changes();

    grimoire
        .pin(&ProcessName::new("api"), None, GATE, None)
        .await
        .expect("the pin");
    wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
    let api_pid = pid_of(&grimoire, "api");
    let postgres_pid = pid_of(&grimoire, "postgres");

    let attempt = grimoire
        .restart(&ProcessName::new("api"), None)
        .expect("the bounce");
    assert_eq!(attempt, 2, "the receipt predicts the second attempt");

    wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
    assert_ne!(pid_of(&grimoire, "api"), api_pid, "a fresh child");
    assert_eq!(
        pid_of(&grimoire, "postgres"),
        postgres_pid,
        "dependents' deps are untouched — postgres never bounced"
    );
    assert_eq!(
        grimoire
            .metadata(&ProcessName::new("api"))
            .expect("cataloged")
            .attempts
            .load(std::sync::atomic::Ordering::Relaxed),
        2
    );
    // The screen marks the rite.
    wait_for(|| {
        grimoire
            .metadata(&ProcessName::new("api"))
            .expect("cataloged")
            .screen_text()
            .contains("(manual-restart)")
    })
    .await;
    // The retire ruling: the raise banner IS the boundary — the
    // retire writes NO death banner, so the two attempts' banners are
    // the only daemon lines in the history.
    let text = grimoire
        .metadata(&ProcessName::new("api"))
        .expect("cataloged")
        .screen_text();
    assert!(
        !text.contains("stopped #") && !text.contains("crashed #"),
        "the retire writes no death banner: {text:?}"
    );
    assert_eq!(
        text.matches("· [production] ·").count(),
        2,
        "two attempts, two raise banners, nothing between — both \
             speak the selection's preset: {text:?}"
    );
}

#[tokio::test]
async fn restart_revives_a_crashed_process() {
    let grimoire = Arc::new(grimoire_from_yaml(
        "processes:\n  - name: doomed\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
    ));
    grimoire.relay_state_changes();
    let name = ProcessName::new("doomed");

    grimoire
        .pin(&name, None, GATE, None)
        .await
        .expect("the pin");
    wait_for(|| state_of(&grimoire, "doomed") == State::Alive).await;

    // The child dies on its own: the corpse awaits user action.
    let pid = pid_of(&grimoire, "doomed");
    crate::util::signal::signal_group(pid, libc::SIGKILL);
    wait_for(|| matches!(state_of(&grimoire, "doomed"), State::Crashed(_))).await;
    // The death poll speaks the ending.
    wait_for(|| {
        grimoire
            .metadata(&name)
            .expect("cataloged")
            .screen_text()
            .contains("crashed #1 (killed by signal)")
    })
    .await;

    let attempt = grimoire.restart(&name, None).expect("the revive");
    assert_eq!(attempt, 2, "the receipt predicts the second attempt");
    wait_for(|| state_of(&grimoire, "doomed") == State::Alive).await;
    assert_ne!(pid_of(&grimoire, "doomed"), pid);
    wait_for(|| {
        grimoire
            .metadata(&name)
            .expect("cataloged")
            .screen_text()
            .contains("(revive)")
    })
    .await;
    // One continuous history, daemon-spoken at both edges of attempt
    // #1 and the raise edge of #2 — in that order, nothing wiped.
    let text = grimoire.metadata(&name).expect("cataloged").screen_text();
    let ordered = |needle: &str| text.find(needle);
    match (
        ordered("spawn #1 (spawn)"),
        ordered("crashed #1 (killed by signal)"),
        ordered("(revive)"),
    ) {
        (Some(a), Some(b), Some(c)) => assert!(
            a < b && b < c,
            "raise, death, revive — in history order: {text:?}"
        ),
        (a, b, c) => panic!("a daemon line is missing: {a:?} {b:?} {c:?} — {text:?}"),
    }
}

/// The batch rite: ONE sweep claims every corpse and kicks
/// each rite as its own detached walk. The receipt names the corpse
/// ALONE — the alive sleeper keeps its pid (the claim's atomic step
/// matches corpses only), the never-summoned idler keeps its idle —
/// and the kicked walk LANDS: the fresh attempt rises on the same
/// slot. A settled world refuses.
#[tokio::test]
async fn revive_claims_only_corpses_and_kicks_landing_walks() {
    let grimoire = Arc::new(grimoire_from_yaml(
        "processes:\n  - name: doomed\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n  - name: never\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
    ));
    let doomed = ProcessName::new("doomed");
    let sleeper = ProcessName::new("sleeper");

    // The untouched pair: one real alive summon (strong ref kept —
    // a dropped handle reaps its child), one never-summoned idler.
    let _keeper = grimoire
        .summon(
            &sleeper,
            pin_instruction(&grimoire, "sleeper"),
            RaiseReason::Spawn,
        )
        .await
        .expect("the sleeper rises")
        .handle;
    wait_for(|| state_of(&grimoire, "sleeper") == State::Alive).await;
    let sleeper_pid = pid_of(&grimoire, "sleeper");

    grimoire
        .pin(&doomed, None, GATE, None)
        .await
        .expect("the pin");
    wait_for(|| state_of(&grimoire, "doomed") == State::Alive).await;

    // The crash: the child dies on its own — the corpse awaits
    // user action.
    let corpse_pid = pid_of(&grimoire, "doomed");
    crate::util::signal::signal_group(corpse_pid, libc::SIGKILL);
    wait_for(|| matches!(state_of(&grimoire, "doomed"), State::Crashed(_))).await;

    // THE SWEEP: one pass, the corpse alone claimed.
    let kicked = grimoire.revive().expect("the corpse kickable");
    assert_eq!(
        kicked,
        vec![doomed.clone()],
        "the receipt names the corpse alone, in catalog order"
    );

    // The untouched hold their ground: the sleeper's attempt is
    // exactly the one it was, the idler stays idle (the lazy law —
    // it never rose because no verb ever claimed it).
    assert_eq!(state_of(&grimoire, "sleeper"), State::Alive);
    assert_eq!(pid_of(&grimoire, "sleeper"), sleeper_pid);
    assert_eq!(
        state_of(&grimoire, "never"),
        State::Idle,
        "never driven, never risen — idle stands"
    );

    // The kicked walk LANDS: the detached rite revives the corpse
    // on its own time — a fresh attempt, a fresh pid, same slot.
    // The walk lives on the tokio runtime; the async wait is the
    // only way a current-thread executor can ever observe it.
    wait_for(|| state_of(&grimoire, "doomed") == State::Alive).await;
    assert_ne!(pid_of(&grimoire, "doomed"), corpse_pid);

    // A settled world refuses: zero corpses, nothing to kick.
    let err = grimoire.revive().expect_err("nothing is crashed anymore");
    assert!(matches!(err, ForestError::NothingCrashed { .. }), "{err:?}");
}

#[tokio::test]
async fn a_dep_crash_degrades_the_dependent_and_the_restart_re_kicks() {
    let grimoire = Arc::new(grimoire_from_yaml(FOREST));
    grimoire.relay_state_changes();
    let mut events = grimoire.events.subscribe();
    tokio::time::sleep(Duration::from_millis(50)).await;

    grimoire
        .pin(&ProcessName::new("api"), None, GATE, None)
        .await
        .expect("the pin");
    wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;

    // Postgres dies: the DIRECT dependent lands Degraded(Dependency)
    // via its own watchdog's dependency watch — the child never dies.
    // Both waits need relay/executor beats — async polling, not std
    // sleeps.
    crate::util::signal::signal_group(pid_of(&grimoire, "postgres"), libc::SIGKILL);
    wait_for(|| {
        matches!(
            state_of(&grimoire, "postgres"),
            State::Crashed(CrashReason::Exited(None))
        )
    })
    .await;
    wait_for(|| {
        matches!(
            state_of(&grimoire, "api"),
            State::Degraded(crate::entity::DegradedReason::Dependency)
        )
    })
    .await;

    // THE RE-KICK: the dependency-degraded mark follows the
    // deps-failed shape — the verb's retry cascade flips the dead dep
    // into ITS OWN walk (the corpse revives), the gate opens, and the
    // marked dependent raises. The closure comes up on one verb; the
    // mark clears as the dep reads alive.
    let attempt = grimoire
        .restart(&ProcessName::new("api"), None)
        .expect("the flip — the retry owns the re-kick now");
    assert_eq!(attempt, 2, "the receipt predicts the second attempt");
    wait_for(|| state_of(&grimoire, "postgres") == State::Alive).await;
    wait_for(|| state_of(&grimoire, "api") == State::Alive).await;
    let _ = &mut events;
}

#[tokio::test]
async fn restart_refuses_a_never_summoned_slot() {
    let grimoire = grimoire_from_yaml(FOREST);
    let err = match grimoire.restart(&ProcessName::new("api"), None) {
        Err(err) => err,
        Ok(_) => panic!("an Idle slot has nothing to restart"),
    };
    assert!(matches!(err, ForestError::NotSummoned { .. }), "{err:?}");
}

/// The restart verb's two shapes and the stream's seat: a crashed
/// target walks the rite (`Rite` — the slot never seated, the
/// stages riding the emitter parameter), a hold's flip is the
/// whole verb (`Commanded`) and seats the streamed emitter for
/// the hold's own watchdog to consume, and a flip that loses its
/// race (a rival's claim owns the state) retracts the seat — the
/// busy state refusing, the slot empty.
#[tokio::test]
async fn restart_tells_the_rite_from_the_command_and_seats_the_stream() {
    let grimoire = Arc::new(grimoire_from_yaml(FOREST));
    let postgres = ProcessName::new("postgres");
    let api = ProcessName::new("api");

    // THE STAGING: postgres rises and dies (the corpse), and api's
    // pin holds over it — api never rose, and postgres stays a
    // corpse for now. The pin summons api's own parked watcher,
    // so the flip's assertions below run in microseconds against
    // a 150ms poll.
    grimoire
        .pin(&postgres, None, GATE, None)
        .await
        .expect("the pin");
    wait_for_named("postgres alive", || {
        state_of(&grimoire, "postgres") == State::Alive
    })
    .await;
    crate::util::signal::signal_group(pid_of(&grimoire, "postgres"), libc::SIGKILL);
    wait_for_named("postgres crashed", || {
        matches!(state_of(&grimoire, "postgres"), State::Crashed(_))
    })
    .await;
    // THE HOLD: api's pin walks and its gate refuses on the corpse
    // — the hold lands (the pin verb adds nothing to a hold
    // afterwards; the walk itself carried the claim).
    grimoire
        .pin(&api, None, GATE, None)
        .await
        .expect("the hold lands");
    wait_for_named("api hold", || {
        state_of(&grimoire, "api") == State::DepsFailed
    })
    .await;

    // THE CORPSE SHAPE: the flip lands (the receipt predicts the
    // attempt) and the walk on the watchdog CONSUMES the seat —
    // the raise's stages speak into this walk's channel.
    let (emitter, _rx) = crate::supervisor::progress::Emitter::channel();
    let outcome = grimoire
        .restart(&postgres, Some(&emitter))
        .expect("the revive's flip");
    assert_eq!(outcome, 2, "the receipt predicts the second attempt");
    wait_for_named("postgres alive", || {
        state_of(&grimoire, "postgres") == State::Alive
    })
    .await;
    assert!(
        grimoire.take_progress(&postgres).is_none(),
        "the walk consumed the seat — take-once"
    );

    // THE HOLD SHAPE: the streamed flip lands (the attempt the
    // cascade is expected to start). The seat is consumed by the
    // waking watchdog the instant the mark lands — that is the
    // design, so the assertion is on the STREAM: the cascade's
    // dep stage speaks into this walk's channel (a stranger's
    // emitter would never carry these frames).
    let (stream, mut stream_rx) = crate::supervisor::progress::Emitter::channel();
    let outcome = grimoire.restart(&api, Some(&stream)).expect("the flip");
    assert_eq!(outcome, 1, "the attempt the cascade is expected to start");
    // THE MARK WAS THE COMMAND: the cascade runs (postgres is alive
    // again — the gate opens in a breath) and lands the hold's raise.
    wait_for_named("api alive", || state_of(&grimoire, "api") == State::Alive).await;
    let mut saw_dep_stage = false;
    while let Ok(frame) = stream_rx.try_recv() {
        if matches!(frame, crate::wire::WalkProgress::WaitingHealthyDeps) {
            saw_dep_stage = true;
            break;
        }
    }
    assert!(
        saw_dep_stage,
        "the cascade spoke its dep stage into the seated stream"
    );
    assert!(
        grimoire.take_progress(&api).is_none(),
        "the seat was consumed by the drive — take-once"
    );

    // THE LOST FLIP: a rival's rite owns the state (`Summoning` —
    // the atomic claim no flip can beat) — the verb refuses on
    // the busy state and the slot stays empty (the retract's
    // channel identity took this walk's seat back; a stranger's
    // would have stayed).
    grimoire
        .metadata(&api)
        .expect("configured")
        .state
        .send_replace(State::Summoning);
    let outcome = grimoire.restart(&api, Some(&emitter));
    assert!(
        outcome.is_err(),
        "a busy hold refuses the command: {outcome:?}"
    );
    assert!(
        grimoire.take_progress(&api).is_none(),
        "the lost flip retracts its seat"
    );
}

/// The affected closure: the chain's crashed leaf joins its
/// dependents' cast transitively (each hold carries its selection
/// — the same edges the cascade's flips themselves read), and a
/// satisfied middle is traversed — never collected — so the
/// revived world's cast shrinks to the root alone.
#[tokio::test]
async fn the_retry_closure_names_the_affected_cast() {
    let grimoire = Arc::new(grimoire_from_yaml(
        "processes:\n  - name: leaf\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n  - name: middle\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n    depends_on: [leaf]\n  - name: root\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n    depends_on: [middle]\n",
    ));
    let leaf = ProcessName::new("leaf");
    let middle = ProcessName::new("middle");
    let root = ProcessName::new("root");

    // The corpse and the holds: leaf rises and dies, middle holds
    // over it, root holds over middle — each hold selected (the
    // pin populated it) and never risen.
    grimoire
        .pin(&leaf, None, GATE, None)
        .await
        .expect("the leaf rises");
    wait_for_named("leaf alive", || state_of(&grimoire, "leaf") == State::Alive).await;
    crate::util::signal::signal_group(pid_of(&grimoire, "leaf"), libc::SIGKILL);
    wait_for_named("leaf crashed", || {
        matches!(state_of(&grimoire, "leaf"), State::Crashed(_))
    })
    .await;
    // THE HOLDS come from real walks now: pin middle — its gate
    // refuses on the leaf's corpse and lands the hold — then pin
    // root, whose gate refuses on middle's hold.
    grimoire
        .pin(&middle, None, GATE, None)
        .await
        .expect("middle's hold lands");
    wait_for_named("middle hold", || {
        state_of(&grimoire, "middle") == State::DepsFailed
    })
    .await;
    grimoire
        .pin(&root, None, GATE, None)
        .await
        .expect("root's hold lands");
    wait_for_named("root hold", || {
        state_of(&grimoire, "root") == State::DepsFailed
    })
    .await;

    assert_eq!(
        grimoire.retry_closure(&root),
        vec![root.clone(), middle.clone(), leaf.clone()],
        "BFS: the root, its hold, the corpse beneath — the full affected cast"
    );

    // THE SATISFIED MIDDLE: the leaf revives (the rite), the
    // middle's flip cascade raises it (its own parked watchdog) —
    // and root's cast shrinks to itself: the alive middle is
    // traversed for its edges, collected by nobody.
    grimoire.restart(&leaf, None).expect("the leaf's revive");
    wait_for_named("leaf alive", || state_of(&grimoire, "leaf") == State::Alive).await;
    grimoire.restart(&middle, None).expect("the middle's flip");
    wait_for_named("middle alive", || {
        state_of(&grimoire, "middle") == State::Alive
    })
    .await;
    assert_eq!(
        grimoire.retry_closure(&root),
        vec![root.clone()],
        "a satisfied world is a cast of one"
    );
}
