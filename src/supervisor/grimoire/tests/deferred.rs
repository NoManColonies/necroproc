//! Supervisor unit pins for `deferred: true` dependencies:
//! - direct `pin` of a deferred process starts immediately (`N == 0`);
//! - `pin A` on `A -> C(deferred)` skips `C` in `A`'s gate, returns when
//!   `A` settles without waiting on `C`, and starts `C` only after `A`'s
//!   readiness check latches;
//! - a parent spawn failure still releases its permit so `C` rises;
//! - multi-hop fan-in `A -> C(deferred) -> D -> E(deferred)` +
//!   `A -> E(deferred)` starts `D` immediately and holds `E` until BOTH
//!   `A` and `D` resolve;
//! - mid-raise `unpin A` banishes solely-held `C(deferred)` without
//!   spawning it (`attempts == 0`);
//! - `config apply` toggling `deferred` is sync-only (zero restarts).

use std::sync::atomic::Ordering;

use super::*;

#[tokio::test]
async fn direct_pin_of_a_deferred_process_starts_immediately() {
    let _cell = crate::test_resources::server().await;
    let yaml = "
processes:
  - name: sidecar
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    deferred: true
";
    let grimoire = Arc::new(grimoire_from_yaml(yaml));
    grimoire.relay_state_changes();

    grimoire
        .pin(&ProcessName::new("sidecar"), None, GATE, None)
        .await
        .expect("direct pin of deferred process succeeds");
    assert_eq!(state_of(&grimoire, "sidecar"), State::Alive);
    assert!(grimoire.is_pinned(&ProcessName::new("sidecar")));

    grimoire
        .unpin(&ProcessName::new("sidecar"))
        .await
        .expect("unpin");
    wait_for_named("sidecar banished", || {
        state_of(&grimoire, "sidecar") == State::Banished
    })
    .await;
}

#[tokio::test]
async fn deferred_dep_waits_for_parent_check_and_pin_returns_before_deferred_lands() {
    let _cell = crate::test_resources::server().await;
    // `app` waits 600ms (`check: { timeout: 600ms }`) before landing
    // `Alive`; `sidecar` is `deferred: true` and waits 1200ms after
    // starting (`check: { timeout: 1200ms }`).
    // Guarantees:
    // 1. While `app` is `Rising`, `sidecar` sits `Summoning` (0 attempts).
    // 2. `pin app` returns as soon as `app` lands `Alive`, BEFORE
    //    `sidecar` reaches `Alive`.
    // 3. `sidecar` spawns strictly AFTER `app` resolves and lands `Alive`.
    let yaml = "
processes:
  - name: sidecar
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    deferred: true
    check:
      timeout: 1200ms
  - name: app
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    depends_on: [sidecar]
    check:
      timeout: 600ms
";
    let grimoire = Arc::new(grimoire_from_yaml(yaml));
    grimoire.relay_state_changes();

    let sidecar_meta = grimoire.metadata(&ProcessName::new("sidecar")).unwrap();
    let pin_task = {
        let grimoire = Arc::clone(&grimoire);
        tokio::spawn(async move {
            grimoire
                .pin(&ProcessName::new("app"), None, GATE, None)
                .await
        })
    };

    // Wait until `app` is `Rising` (check pending); `sidecar` must still
    // be parked at `Summoning` with zero attempts started.
    wait_for_named("app rising", || state_of(&grimoire, "app") == State::Rising).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        state_of(&grimoire, "app"),
        State::Rising,
        "app is still proving its check"
    );
    assert_eq!(
        state_of(&grimoire, "sidecar"),
        State::Summoning,
        "deferred sidecar waits behind rising app"
    );
    assert_eq!(
        sidecar_meta.attempts.load(Ordering::Relaxed),
        0,
        "sidecar has not spawned yet"
    );

    // `pin app` returns once `app` lands `Alive`, BEFORE `sidecar` (1200ms
    // check) has finished rising.
    pin_task.await.expect("pin task").expect("pin app succeeds");
    assert_eq!(state_of(&grimoire, "app"), State::Alive);
    assert_ne!(
        state_of(&grimoire, "sidecar"),
        State::Alive,
        "pin returned on root landing without waiting for deferred sidecar"
    );

    // Sidecar then finishes rising and lands `Alive` strictly after `app`.
    wait_for_named("sidecar alive", || {
        state_of(&grimoire, "sidecar") == State::Alive
    })
    .await;
    assert!(
        spawn_at(&grimoire, "sidecar") >= spawn_at(&grimoire, "app"),
        "sidecar spawned after app"
    );

    grimoire
        .unpin(&ProcessName::new("app"))
        .await
        .expect("unpin");
    wait_for_named("sidecar banished", || {
        state_of(&grimoire, "sidecar") == State::Banished
    })
    .await;
}

#[tokio::test]
async fn deferred_dep_still_starts_when_parent_fails_spawn() {
    let _cell = crate::test_resources::server().await;
    let yaml = "
processes:
  - name: sidecar
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    deferred: true
  - name: broken
    cmd: /nonexistent/necroproc-deferred-test-binary
    depends_on: [sidecar]
";
    let grimoire = Arc::new(grimoire_from_yaml(yaml));
    grimoire.relay_state_changes();

    grimoire
        .pin(&ProcessName::new("broken"), None, GATE, None)
        .await
        .expect("pin returns on settled corpse");
    assert!(
        matches!(state_of(&grimoire, "broken"), State::Crashed(_)),
        "broken landed crashed"
    );

    // Regardless of `broken`'s failed outcome, its permit dropped and
    // `sidecar` still rises `Alive`.
    wait_for_named("sidecar alive after parent crash", || {
        state_of(&grimoire, "sidecar") == State::Alive
    })
    .await;

    grimoire
        .unpin(&ProcessName::new("broken"))
        .await
        .expect("unpin");
    wait_for_named("sidecar banished", || {
        state_of(&grimoire, "sidecar") == State::Banished
    })
    .await;
}

#[tokio::test]
async fn multi_hop_fan_in_holds_final_deferred_until_all_dependees_resolve() {
    let _cell = crate::test_resources::server().await;
    // Topology: `a -> c(deferred) -> d -> e(deferred)` AND `a -> e(deferred)`.
    // - `a` resolves at 350ms (`timeout: 350ms`).
    // - `d` is a NORMAL dep of `c`: starts immediately (Step 0) and
    //   resolves at 900ms (`timeout: 900ms`), well AFTER `a`!
    // - Because `(d, e)` was pre-claimed before `a` kicked, when `a`
    //   resolves at 350ms `e` MUST STILL WAIT for `d` (900ms), and `c`
    //   must ALSO wait for `d` via `walk_gate(d)`.
    let yaml = "
processes:
  - name: e
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    deferred: true
  - name: d
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    depends_on: [e]
    check:
      timeout: 900ms
  - name: c
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    deferred: true
    depends_on: [d]
  - name: a
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    depends_on: [c, e]
    check:
      timeout: 350ms
";
    let grimoire = Arc::new(grimoire_from_yaml(yaml));
    grimoire.relay_state_changes();

    let e_meta = grimoire.metadata(&ProcessName::new("e")).unwrap();
    let c_meta = grimoire.metadata(&ProcessName::new("c")).unwrap();

    grimoire
        .pin(&ProcessName::new("a"), None, GATE, None)
        .await
        .expect("pin a lands once a resolves at 350ms");
    assert_eq!(state_of(&grimoire, "a"), State::Alive);

    // Immediately after `a` resolves (~350ms), `d` (900ms check) is still
    // `Rising`, so BOTH `c` (normal dep gate on `d`) and `e` (deferred
    // permit held by `d`) must still be `Summoning` with 0 attempts!
    wait_for_named("d rising", || state_of(&grimoire, "d") == State::Rising).await;
    assert_eq!(
        state_of(&grimoire, "c"),
        State::Summoning,
        "c waits for its normal dep d"
    );
    assert_eq!(
        state_of(&grimoire, "e"),
        State::Summoning,
        "e holds behind d even after a settled"
    );
    assert_eq!(c_meta.attempts.load(Ordering::Relaxed), 0);
    assert_eq!(e_meta.attempts.load(Ordering::Relaxed), 0);

    // Once `d` resolves (~900ms), both `c` and `e` rise `Alive`.
    for name in ["d", "c", "e"] {
        wait_for_named(&format!("{name} alive"), || {
            state_of(&grimoire, name) == State::Alive
        })
        .await;
    }
    assert!(
        spawn_at(&grimoire, "e") >= spawn_at(&grimoire, "d"),
        "e started after d"
    );
    assert!(
        spawn_at(&grimoire, "c") >= spawn_at(&grimoire, "d"),
        "c started after d"
    );

    grimoire
        .unpin(&ProcessName::new("a"))
        .await
        .expect("unpin a");
    for name in ["a", "c", "d", "e"] {
        wait_for_named(&format!("{name} banished"), || {
            state_of(&grimoire, name) == State::Banished
        })
        .await;
    }
}

#[tokio::test]
async fn mid_raise_unpin_banishes_solely_held_deferred_dep_without_spawning_it() {
    let _cell = crate::test_resources::server().await;
    let yaml = "
processes:
  - name: sidecar
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    deferred: true
  - name: app
    cmd: /bin/sh
    args: [-c, 'sleep 30']
    depends_on: [sidecar]
    check:
      timeout: 10s
";
    let grimoire = Arc::new(grimoire_from_yaml(yaml));
    grimoire.relay_state_changes();

    let sidecar_meta = grimoire.metadata(&ProcessName::new("sidecar")).unwrap();
    let pin_task = {
        let grimoire = Arc::clone(&grimoire);
        tokio::spawn(async move {
            grimoire
                .pin(&ProcessName::new("app"), None, GATE, None)
                .await
        })
    };

    // Wait until `app` is `Rising` and `sidecar` is parked at `Summoning`.
    wait_for_named("app rising", || state_of(&grimoire, "app") == State::Rising).await;
    wait_for_named("sidecar summoning", || {
        state_of(&grimoire, "sidecar") == State::Summoning
    })
    .await;

    // Unpin `app` mid-raise: `banish(app)` must flip solely-held `sidecar`
    // to `Dying` BEFORE releasing `app`'s deferred permit, so `sidecar`
    // banishes with zero attempts ever executed.
    grimoire
        .unpin(&ProcessName::new("app"))
        .await
        .expect("unpin mid-raise");
    pin_task
        .await
        .expect("pin task")
        .expect("banished mid-raise concludes cleanly");

    wait_for_named("sidecar banished", || {
        state_of(&grimoire, "sidecar") == State::Banished
    })
    .await;
    assert_eq!(
        sidecar_meta.attempts.load(Ordering::Relaxed),
        0,
        "solely-held deferred dep must NEVER spawn during mid-raise teardown"
    );
}

#[tokio::test]
async fn config_apply_toggling_deferred_is_sync_only_without_restarting() {
    let _cell = crate::test_resources::server().await;
    let before = "
processes:
  - name: worker
    cmd: /bin/sh
    args: [-c, 'sleep 30']
";
    let after = format!(
        "{before}    deferred: true\n    stop_timeout: 9s\n    on_restart: [{{cmd: /bin/true}}]\n"
    );
    let grimoire = Arc::new(grimoire_from_yaml(before));
    grimoire.relay_state_changes();

    grimoire
        .pin(&ProcessName::new("worker"), None, GATE, None)
        .await
        .expect("pin worker");
    assert_eq!(state_of(&grimoire, "worker"), State::Alive);
    let pid_before = pid_of(&grimoire, "worker");

    let worker_meta = grimoire.metadata(&ProcessName::new("worker")).unwrap();
    let mut expected = worker_meta.selection.borrow().clone().unwrap();
    for (yaml, deferred) in [(after.as_str(), true), (before, false)] {
        let diff = grimoire.apply_diff(&resolved_from_yaml(yaml), GATE);
        assert!(diff.restarted.is_empty(), "{diff:?}");
        assert_eq!(pid_of(&grimoire, "worker"), pid_before);
        assert_eq!(worker_meta.default_dep().deferred, deferred);
        assert_eq!(worker_meta.is_deferred(), deferred);
        expected.deferred = deferred;
        assert_eq!(worker_meta.selection.borrow().as_ref(), Some(&expected));
    }

    grimoire
        .unpin(&ProcessName::new("worker"))
        .await
        .expect("unpin");
}

#[tokio::test]
async fn second_root_preclaims_the_synced_selection_only() {
    let yaml = "
processes:
  - name: worker
    presets:
      - {name: main, cmd: /bin/true, deferred: false}
      - {name: alt, cmd: /bin/true, deferred: false}
  - {name: second, cmd: /bin/true, depends_on: [worker]}
";
    let grimoire = Arc::new(grimoire_from_yaml(yaml));
    let worker = ProcessName::new("worker");
    let second = ProcessName::new("second");
    let dep = grimoire.metadata(&worker).unwrap();
    let root = grimoire.metadata(&second).unwrap();
    // A first walk has selected main and is still summoning it.
    dep.announce_selection(&dep.preset(&PresetName::new("main")).unwrap());
    dep.state.send_replace(State::Summoning);
    let alt = yaml.replace(
        "alt, cmd: /bin/true, deferred: false",
        "alt, cmd: /bin/true, deferred: true",
    );
    let both = alt.replace("false", "true");
    for (config, expected) in [(&alt, false), (&both, true), (&alt, false)] {
        grimoire.apply_diff(&resolved_from_yaml(config), GATE);
        assert_eq!(dep.is_deferred(), expected);
        let plan =
            crate::supervisor::forest::plan_closure(&grimoire.metadata.read(), &second, None)
                .unwrap();
        let _guard = grimoire.preclaim_deferred(&[(&plan, &second, false)]).await;
        assert_eq!(root.holds_deferred(&worker, &dep.deferred_gate()), expected);
        drop(root.release_deferred_holds());
    }
}

#[tokio::test]
async fn restart_announcing_after_apply_keeps_the_applied_gate_policy() {
    let _cell = crate::test_resources::server().await;
    let latch = write_temp("");
    let entered = latch.with_extension("entered");
    let yaml = format!(
        "
processes:
  - name: app
    cmd: /bin/sleep
    args: ['60']
    on_restart:
      - cmd: /bin/sh
        args: [-c, 'touch {}; while test -f {}; do sleep 0.02; done']
",
        entered.display(),
        latch.display()
    );
    let grimoire = Arc::new(grimoire_from_yaml(&yaml));
    let name = ProcessName::new("app");
    grimoire.pin(&name, None, GATE, None).await.unwrap();
    let meta = grimoire.metadata(&name).unwrap();
    grimoire.restart(&name, None).unwrap();
    wait_for_named("restart captured its body", || entered.exists()).await;
    let after = format!("{yaml}    deferred: true\n    stop_timeout: 9s\n");
    let captured = meta.selection.borrow().clone().unwrap();
    let diff = grimoire.apply_diff(&resolved_from_yaml(&after), GATE);
    assert!(diff.restarted.is_empty());
    std::fs::remove_file(latch).unwrap();
    wait_for_named("restart landed", || {
        state_of(&grimoire, "app") == State::Alive
    })
    .await;
    assert!(meta.is_deferred());
    assert_eq!(
        meta.selection.borrow().as_ref().unwrap().stop_timeout,
        captured.stop_timeout
    );
    grimoire.unpin(&name).await.unwrap();
    std::fs::remove_file(entered).unwrap();
}
