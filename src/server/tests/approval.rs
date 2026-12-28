use super::*;
use crate::entity::ProcessHandle;
use crate::server::ApiState;
use crate::server::Repose;
use crate::server::approval::Gate;
use crate::server::approval::Scope;

#[path = "seal.rs"]
mod seal;
#[path = "seal_paths.rs"]
mod seal_paths;
#[path = "tasks.rs"]
mod tasks;

const CONFIG: &str = r#"
processes:
  - name: api
    cmd: /bin/true
    secrets: [{name: token, env: TOKEN}]
    on_restart: [{cmd: /bin/false}]
  - name: web
    cmd: /bin/true
    secrets: [{name: token, env: TOKEN}]
  - name: idle
    cmd: /bin/true
  - name: locked
    cmd: /bin/true
    secrets: [{name: other, env: OTHER}]
"#;

struct Fixture {
    socket: PathBuf,
    api: ApiState,
    handles: Vec<Arc<ProcessHandle>>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.socket.parent().unwrap());
    }
}

impl Fixture {
    async fn serve(prompt: impl Fn(String, &Grimoire) -> bool + Send + Sync + 'static) -> Self {
        Self::configured(CONFIG, prompt).await
    }

    async fn configured(
        config: &str,
        prompt: impl Fn(String, &Grimoire) -> bool + Send + Sync + 'static,
    ) -> Self {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "approval-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("daemon.sock");
        let path = dir.join("config.yaml");
        std::fs::write(&path, config).unwrap();
        let loaded = crate::config::load(&path).unwrap();
        let resolved = crate::config::normalize(loaded, &dir).unwrap();
        let server = crate::config::resolve_server(None, &dir, &dir, (None, None)).unwrap();
        let g = Arc::new(Grimoire::from_resolved(&resolved, &server));
        let ledger =
            crate::config::reload::ConfigLedger::boot(path, resolved, server, dir, (None, None));
        let mut handles = Vec::new();
        for process in ["api", "web"] {
            let name = ProcessName::new(process);
            let meta = g.metadata(&name).unwrap();
            meta.selection.send_replace(Some(meta.default_pin()));
            meta.state.send_replace(State::Alive);
            let handle = Arc::new(ProcessHandle {
                name: name.clone(),
                state: meta.state.clone(),
                pid: 123.into(),
                spawned_at_ms: 0.into(),
                master: Mutex::new(None),
                kill_tx: tokio::sync::mpsc::unbounded_channel().0,
                state_lock: Mutex::new(()),
                probe: Mutex::new(None),
            });
            g.handles.write().insert(name, Arc::downgrade(&handle));
            handles.push(handle);
        }
        let (tx, rx) = watch::channel(false);
        let mut api = ApiState::new(
            g.clone(),
            Arc::new(ledger),
            Arc::default(),
            tx,
            rx,
            Repose::new(),
        );
        api.approval = Arc::new(Gate {
            prompt: Some(Box::new(move |reason| prompt(reason, &g))),
            ..Default::default()
        });
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let router = crate::server::router(api.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self {
            socket,
            api,
            handles,
        }
    }

    async fn request(&self, route: &str, body: &str, expected: &str) -> String {
        let (head, body) = post(&self.socket, route, body).await;
        assert!(head.contains(expected), "{route}: {head} {body}");
        body
    }
}

#[tokio::test]
async fn mid_walk_pin_refuses_the_batch_before_approval_or_stream_registration() {
    let f = Fixture::serve(|_, _| panic!("unexpected approval")).await;
    let g = &f.api.grimoire;
    let api = ProcessName::new("api");
    g.metadata(&api)
        .unwrap()
        .state
        .send_replace(State::SwappingPreset(PresetName::new("b")));
    let (mut events, snapshot) = f.api.operations.subscribe_and_snapshot();
    assert!(snapshot.is_empty());
    for accept in ["application/json", "text/event-stream"] {
        let (head, body) =
            post_accept(&f.socket, "/pin", r#"{"names":["locked","api"]}"#, accept).await;
        assert!(
            head.contains("409") && !head.contains("text/event-stream"),
            "{head}"
        );
        assert!(
            body.contains("api is swapping to b — ask again when the walk lands"),
            "{body}"
        );
        assert!(g.pins.read().is_empty());
        assert!(events.try_recv().is_err());
    }
}

#[tokio::test]
async fn both_admission_passes_excuse_only_this_requests_prune_cascade() {
    use crate::entity::DependencyEdge;
    use crate::supervisor::grimoire::PinnedRoot;
    let yaml = r#"
processes:
  - name: api
    presets:
      - {name: two, cmd: x, depends_on: [web]}
      - {name: one, cmd: x, conflict_with: [web]}
      - {name: reverse, cmd: x, depends_on: [incoming]}
  - {name: web, cmd: x, conflict_with: [incoming]}
  - {name: incoming, cmd: x}
  - {name: other, cmd: x}
"#;
    let f = Fixture::configured(yaml, |_, _| panic!("no prompt")).await;
    let g = &f.api.grimoire;
    let api = ProcessName::new("api");
    let web = ProcessName::new("web");
    let other = ProcessName::new("other");
    let parent = g.metadata(&api).unwrap();
    let peer = g.metadata(&web).unwrap();
    let coholder = g.metadata(&other).unwrap();
    coholder.state.send_replace(State::Alive);
    g.ensure_watchdog(&other, coholder.clone());
    let bridge = g.ensure_handle(&other, &coholder);
    let held = || DependencyEdge::direct(f.handles[1].clone(), false);
    parent.deps.lock().push(held());
    let pin = |name: &ProcessName| PinnedRoot {
        name: name.clone(),
        preset: g.metadata(name).unwrap().default_pin_name(),
        handle: g.handle(name),
    };
    g.pins.write().push(pin(&api));
    let check = |preset: &str, force, reserve| {
        let armed = [(api.clone(), PresetName::new(preset))];
        f.api.starts(Scope::Pin(&armed), &[], force, reserve)
    };
    for reserve in [false, true] {
        for state in [
            State::Alive,
            State::Crashed(crate::entity::CrashReason::SpawnFailed),
            State::DepsFailed,
        ] {
            peer.state.send_replace(state);
            assert!(check("one", false, reserve).is_ok());
            assert!(check("reverse", false, reserve).is_ok());
        }
        peer.state.send_replace(State::Alive);
        coholder.deps.lock().push(held());
        g.pins.write().push(pin(&other));
        assert!(check("one", false, reserve).is_err());
        assert!(check("reverse", false, reserve).is_err());
        assert!(check("one", true, reserve).is_ok());
        let body = f
            .request("/pin", r#"{"names":["api"],"preset":"one"}"#, "409")
            .await;
        assert!(
            body.contains("conflict_with: api (one) blocked by web"),
            "{body}"
        );
        g.pins.write().pop();
        coholder.deps.lock().clear();
        // The peer is now behind an intermediate owner.
        coholder.deps.lock().push(held());
        *parent.deps.lock() = vec![DependencyEdge::direct(bridge.clone(), false)];
        assert!(check("one", false, reserve).is_ok());
        parent.deps.lock().clear();
        coholder.deps.lock().clear();
        peer.state.send_replace(State::Dying);
        assert!(check("one", false, reserve).is_err());
        peer.state.send_replace(State::Idle);
        let armed = [(web.clone(), PresetName::new("default"))];
        let reservation = f.api.starts(Scope::Pin(&armed), &[], false, true).unwrap();
        parent.deps.lock().push(held());
        peer.state.send_replace(State::Alive);
        assert!(check("one", false, reserve).is_err());
        assert!(check("reverse", false, reserve).is_err());
        drop(reservation);
        assert!(check("one", false, reserve).is_ok());
    }
}

#[tokio::test]
async fn conflict_checks_all_states_and_rechecks_after_owner_approval() {
    use crate::entity::CrashReason;
    use crate::entity::DegradedReason;
    let yaml = CONFIG.replace("name: locked", "name: locked\n    conflict_with: [idle]");
    let f = Fixture::configured(&yaml, |_, g| {
        g.metadata(&ProcessName::new("idle"))
            .unwrap()
            .state
            .send_replace(State::Alive);
        true
    })
    .await;
    let g = &f.api.grimoire;
    let peer = g.metadata(&ProcessName::new("idle")).unwrap();
    for state in [
        State::Summoning,
        State::Rising,
        State::Alive,
        State::Degraded(DegradedReason::Check),
        State::Crashed(CrashReason::SpawnFailed),
        State::DepsFailed,
        State::RetryingDeps,
        State::Restarting,
        State::SwappingPreset(PresetName::new("other")),
        State::Dying,
    ] {
        peer.state.send_replace(state.clone());
        let err = f.request("/pin", r#"{"names":["locked"]}"#, "409").await;
        assert!(
            err.contains("conflict_with") && err.contains("idle"),
            "{err}"
        );
        assert_eq!(*peer.state.borrow(), state, "no prompt before refusal");
    }
    for state in [State::Idle, State::Banished] {
        peer.state.send_replace(state);
        let err = f.request("/pin", r#"{"names":["locked"]}"#, "409").await;
        assert!(err.contains("conflict_with"), "{err}");
        assert_eq!(*peer.state.borrow(), State::Alive);
        assert!(!g.is_pinned(&ProcessName::new("locked")));
    }
}

#[tokio::test]
async fn conflict_reservations_cover_the_gap_before_the_stream_worker_claims() {
    let yaml = CONFIG.replace("name: locked", "name: locked\n    conflict_with: [idle]");
    let f = Fixture::configured(&yaml, |_, _| false).await;
    let arm = |name| {
        f.api
            .grimoire
            .arm_pin(&[ProcessName::new(name)], None)
            .unwrap()
    };
    let idle = arm("idle");
    let locked = arm("locked");
    let claim = || f.api.starts(Scope::Pin(&idle), &[], false, true).unwrap();
    let first = claim();
    let second = claim();
    drop(first);
    assert!(f.api.starts(Scope::Pin(&locked), &[], false, true).is_err());
    f.request("/pin?force=true", r#"{"names":["locked"]}"#, "403")
        .await;
    drop(second);
    let reverse = f.api.starts(Scope::Pin(&locked), &[], false, true).unwrap();
    assert!(f.api.starts(Scope::Pin(&idle), &[], false, true).is_err());
    drop(reverse);
    assert!(f.api.starts(Scope::Pin(&idle), &[], false, true).is_ok());
}

#[tokio::test]
async fn socket_denial_precedes_hooks_pins_and_the_entire_apply() {
    let reasons = Arc::new(Mutex::new(Vec::new()));
    let captured = reasons.clone();
    let f = Fixture::serve(move |reason, _| {
        captured.lock().push(reason);
        false
    })
    .await;
    let config = &f.api.config;
    let applied = config.current();
    std::fs::write(config.path(), CONFIG.replace("/bin/true", "/bin/false")).unwrap();
    config.observe();
    let pending = config.pending_config().unwrap();
    f.request("/config/apply", "", "403").await;
    assert!(Arc::ptr_eq(&pending, &config.pending_config().unwrap()));
    assert!(Arc::ptr_eq(&applied, &config.current()));
    f.request("/pin", r#"{"names":["idle","locked","idle"]}"#, "403")
        .await;
    f.request(
        "/processes/api/restart?origin=watches",
        r#"{"origin":"env_files","approved":true}"#,
        "403",
    )
    .await;
    f.request("/secrets/token/approve", r#"["api","web"]"#, "403")
        .await;
    assert!(f.api.grimoire.pins.read().is_empty());
    assert!(f.api.grimoire.pending_restarts.lock().is_empty());
    assert!(f.api.grimoire.progress.lock().is_empty());
    for handle in &f.handles {
        assert_eq!(handle.pid.load(std::sync::atomic::Ordering::Relaxed), 123);
        assert_eq!(*handle.state.borrow(), State::Alive);
    }
    f.handles[0].state.send_replace(State::DepsFailed);
    f.handles[1]
        .state
        .send_replace(State::Crashed(crate::entity::CrashReason::SpawnFailed));
    f.request("/processes/revive", "", "403").await;
    assert_eq!(f.api.grimoire.revive_candidates().len(), 2);
    let prompts = reasons.lock();
    assert_eq!(prompts.len(), 5);
    assert!(prompts[0].contains("api, web"));
    assert!(prompts[4].contains("api, web"));
}

#[tokio::test]
async fn changed_selection_discards_approval_and_a_new_command_asks_again() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = calls.clone();
    let f = Fixture::serve(move |_, g| {
        if count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
            let meta = g.metadata(&ProcessName::new("api")).unwrap();
            meta.selection
                .send_modify(|body| body.as_mut().unwrap().args.push("changed".into()));
        }
        true
    })
    .await;
    f.request("/processes/api/restart", "", "409").await;
    assert_eq!(*f.handles[0].state.borrow(), State::Alive);
    f.request("/processes/api/restart", "", "200").await;
    assert_eq!(*f.handles[0].state.borrow(), State::Restarting);
    assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 2);
}

#[tokio::test]
async fn secret_approval_binds_the_namespace_even_when_names_match() {
    let config = CONFIG.replacen("name: token", "name: token, namespace: prod", 1);
    let f = Fixture::configured(&config, |reason, _| reason.contains("prod/token")).await;
    let route = "/secrets/token/approve?namespace=prod";
    f.request(route, r#"["web"]"#, "409").await;
    let ticket = f.request(route, r#"["api"]"#, "200").await;
    f.request("/secrets/token/restart", &ticket, "409").await;
    let batch = r#"{"names":["token","unused"],"targets":["api"]}"#;
    f.request("/secrets/token/approve", batch, "409").await;
    let ticket = f.request(route, batch, "200").await;
    f.request("/secrets/token/restart", &ticket, "409").await;
}

#[tokio::test]
async fn import_approval_binds_the_union_of_readers() {
    let config = CONFIG.replacen("name: token", "name: other", 1);
    let f = Fixture::configured(&config, |_, _| true).await;
    let route = "/secrets/other/approve";
    f.request(
        route,
        r#"{"names":["other","token"],"targets":["api"]}"#,
        "409",
    )
    .await;
    let ticket = f
        .request(
            route,
            r#"{"names":["other","token"],"targets":["api","web"]}"#,
            "200",
        )
        .await;
    f.handles[1].state.send_replace(State::Banished);
    f.request("/secrets/other/restart", &ticket, "409").await;
}

#[tokio::test]
async fn secret_approval_requires_exact_readers_and_expires_on_change() {
    let f = Fixture::serve(|_, _| true).await;
    f.request("/secrets/token/approve", r#"["web"]"#, "409")
        .await;
    let ticket = f
        .request("/secrets/token/approve", r#"["api","web"]"#, "200")
        .await;
    f.handles[1].state.send_replace(State::Banished);
    f.request("/secrets/token/restart", &ticket, "409").await;
    f.handles[1].state.send_replace(State::Alive);
    f.request("/secrets/token/restart", &ticket, "409").await;
    assert_eq!(*f.handles[0].state.borrow(), State::Alive);
    assert!(f.api.approval.rotations.lock().is_empty());
}

#[tokio::test]
async fn config_edit_inside_the_prompt_supersedes_the_approved_apply() {
    let path = Arc::new(Mutex::new(PathBuf::new()));
    let edit = path.clone();
    let f = Fixture::serve(move |_, _| {
        std::fs::write(&*edit.lock(), CONFIG.replace("/bin/true", "/bin/echo")).unwrap();
        true
    })
    .await;
    let config = &f.api.config;
    *path.lock() = config.path().to_owned();
    let original = config.current();
    std::fs::write(config.path(), CONFIG.replace("/bin/true", "/bin/false")).unwrap();
    config.observe();
    let old = config.pending_config().unwrap();
    f.request("/config/apply", "", "409").await;
    assert!(Arc::ptr_eq(&original, &config.current()));
    assert!(!Arc::ptr_eq(&old, &config.pending_config().unwrap()));
    assert!(f.api.grimoire.pending_restarts.lock().is_empty());
}

#[tokio::test]
async fn one_approval_runs_the_secret_batch_once_in_order() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = calls.clone();
    let f = Fixture::serve(move |reason, _| {
        assert!(reason.contains("api, web"));
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        true
    })
    .await;
    let ticket = f
        .request("/secrets/token/approve", r#"["api","web"]"#, "200")
        .await;
    let settle = async {
        for handle in &f.handles {
            let mut state = handle.state.subscribe();
            state.wait_for(|s| *s == State::Restarting).await.unwrap();
            handle.state.send_replace(State::Alive);
        }
    };
    let (reply, ()) = tokio::time::timeout(Duration::from_secs(3), async {
        tokio::join!(f.request("/secrets/token/restart", &ticket, "200"), settle)
    })
    .await
    .unwrap();
    assert!(reply.contains(r#""kicked":["api","web"]"#), "{reply}");
    f.request("/secrets/token/restart", &ticket, "409").await;
    assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 1);
}

#[tokio::test]
async fn sync_only_apply_and_internal_file_restart_skip_the_prompt() {
    let _cell = crate::test_resources::server().await;
    let f = Fixture::serve(|_, _| panic!("unexpected approval")).await;
    let config = &f.api.config;
    std::fs::write(config.path(), CONFIG.replace("/bin/false", "/bin/echo")).unwrap();
    config.observe();
    f.request("/config/apply", "", "200").await;
    assert_eq!(*f.handles[0].state.borrow(), State::Alive);
    f.api
        .grimoire
        .restart_for_file(&ProcessName::new("api"))
        .unwrap();
    assert_eq!(*f.handles[0].state.borrow(), State::Restarting);
}

#[tokio::test]
async fn apply_uses_the_proposed_secrets_and_new_dependencies() {
    let _cell = crate::test_resources::server().await;
    let plain = CONFIG.replace("    secrets: [{name: token, env: TOKEN}]\n", "");
    let new_dep = plain.replacen("cmd: /bin/true", "cmd: /bin/echo\n    depends_on: [new]", 1)
        + "  - name: new\n    cmd: /bin/true\n    secrets: [{name: key, env: KEY}]\n";
    let edges_only = new_dep.replace("/bin/echo", "/bin/true");
    for (from, to, status) in [
        (CONFIG, plain.as_str(), "200"),
        (plain.as_str(), CONFIG, "403"),
        (plain.as_str(), new_dep.as_str(), "403"),
        (plain.as_str(), edges_only.as_str(), "403"),
    ] {
        let f = Fixture::configured(from, |_, _| false).await;
        let config = &f.api.config;
        std::fs::write(config.path(), to).unwrap();
        config.observe();
        f.request("/config/apply", "", status).await;
        assert_eq!(config.pending_config().is_some(), status == "403");
    }
}

#[tokio::test]
async fn apply_checks_before_init_against_birth_and_restart_uses_synced_hooks() {
    let _cell = crate::test_resources::server().await;
    let plain = CONFIG.replace("    secrets: [{name: token, env: TOKEN}]\n", "");
    let hook = "[{cmd: /bin/true, secrets: [{name: key, env: KEY}]}]";
    let init = plain.replace(
        "on_restart: [{cmd: /bin/false}]",
        &format!("before_init: {hook}"),
    );
    for (from, status) in [(plain.as_str(), "403"), (init.as_str(), "200")] {
        let f = Fixture::configured(from, |_, _| false).await;
        let meta = f.api.grimoire.metadata(&ProcessName::new("api")).unwrap();
        *meta.birth_before_init.lock() = meta.default_pin().before_init;
        let config = &f.api.config;
        std::fs::write(config.path(), init.replacen("/bin/true", "/bin/echo", 1)).unwrap();
        config.observe();
        f.request("/config/apply", "", status).await;
    }
    let f = Fixture::configured(&plain, |_, _| false).await;
    let config = &f.api.config;
    std::fs::write(config.path(), init.replace("before_init:", "pre_spawn:")).unwrap();
    config.observe();
    f.request("/config/apply", "", "200").await;
    f.request("/processes/api/restart", "", "403").await;
}

#[tokio::test]
async fn restart_and_readiness_secrets_block_apply_before_approval() {
    let f = Fixture::serve(|_, _| panic!("invalid config must not prompt")).await;
    for phase in ["on_restart", "on_healthy"] {
        let edit = CONFIG
            .replace(
                "on_restart: [{cmd: /bin/false}]",
                &format!("{phase}: [{{cmd: /bin/true, secrets: [{{name: k, env: K}}]}}]"),
            )
            .replacen("/bin/true", "/bin/echo", 1);
        std::fs::write(f.api.config.path(), edit).unwrap();
        f.api.config.observe();
        let error = f.request("/config/apply", "", "409").await;
        assert!(error.contains("invalid"), "{error}");
    }
}

#[tokio::test]
async fn hooks_count_only_on_their_execution_paths() {
    for (phase, pin, restart) in [("before_init", true, false), ("pre_spawn", true, true)] {
        let hook = format!("{phase}: [{{cmd: /bin/true, secrets: [{{name: k, env: K}}]}}]");
        let config = CONFIG
            .replace("secrets: [{name: token, env: TOKEN}]", &hook)
            .replace("    on_restart: [{cmd: /bin/false}]\n", "")
            .replace("secrets: [{name: other, env: OTHER}]", &hook);
        let f = Fixture::configured(&config, |_, _| false).await;
        f.request(
            "/pin",
            r#"{"names":["locked"]}"#,
            if pin { "403" } else { "200" },
        )
        .await;
        f.request(
            "/processes/api/restart",
            "",
            if restart { "403" } else { "200" },
        )
        .await;
    }
}

#[tokio::test]
async fn pin_checks_only_the_destination_preset() {
    let config = format!(
        "{CONFIG}  - name: choice
    presets:
      - name: plain
        cmd: /bin/true
      - name: private
        cmd: /bin/true
        secrets: [{{name: k, env: K}}]
"
    );
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let f = Fixture::configured(&config, move |reason, _| {
        seen.lock().push(reason);
        false
    })
    .await;
    let name = ProcessName::new("choice");
    let meta = f.api.grimoire.metadata(&name).unwrap();
    meta.selection.send_replace(Some(meta.default_pin()));
    meta.state.send_replace(State::Alive);
    f.request("/pin", r#"{"names":["choice"],"preset":"private"}"#, "403")
        .await;
    assert_eq!(calls.lock().len(), 1);
    meta.selection.send_replace(Some(
        meta.preset(&crate::entity::PresetName::new("private"))
            .unwrap(),
    ));
    let armed = [(name.clone(), crate::entity::PresetName::new("plain"))];
    f.api
        .approve(f.api.config.current(), "Pin", &[name], Scope::Pin(&armed))
        .await
        .unwrap();
    assert_eq!(calls.lock().len(), 1);
}

#[tokio::test]
async fn failed_secret_consumers_require_approval_only_when_retried() {
    let config = CONFIG
        .replacen(
            "secrets: [{name: token, env: TOKEN}]",
            "depends_on: [web]",
            1,
        )
        .replace("name: idle", "name: idle\n    depends_on: [web]");
    let f = Fixture::configured(&config, |_, _| false).await;
    f.handles[1]
        .state
        .send_replace(State::Crashed(crate::entity::CrashReason::SpawnFailed));
    f.api
        .approve(
            f.api.config.current(),
            "Restart",
            &[ProcessName::new("api")],
            Scope::Restart,
        )
        .await
        .unwrap();
    f.request("/pin", r#"{"names":["idle"]}"#, "403").await;
    f.request("/pin", r#"{"names":["web"]}"#, "403").await;
    assert!(f.api.grimoire.pins.read().is_empty());
    assert!(f.api.grimoire.pending_restarts.lock().is_empty());
}

#[tokio::test]
async fn observed_dependencies_are_silent_but_still_guard_the_plan() {
    let config = CONFIG.replacen(
        "secrets: [{name: token, env: TOKEN}]",
        "depends_on: [web]",
        1,
    );
    let f = Fixture::configured(&config, |_, _| false).await;
    let names = [ProcessName::new("api")];
    let plan = f
        .api
        .approve(f.api.config.current(), "Restart", &names, Scope::Restart)
        .await
        .unwrap();
    f.handles[1].state.send_replace(State::Banished);
    assert!(f.api.commit(&plan).is_err());
    f.request("/processes/api/restart", "", "403").await;
    assert_eq!(*f.handles[0].state.borrow(), State::Alive);
}

#[tokio::test]
async fn plain_batch_is_silent_and_a_selection_change_invalidates_it() {
    let config = CONFIG.replace("secrets: [{name: token, env: TOKEN}]", "secrets: []");
    let f = Fixture::configured(&config, |_, _| panic!("secret-free batch")).await;
    for h in &f.handles {
        h.state.send_replace(State::DepsFailed);
    }
    let names = f.api.grimoire.revive_candidates();
    let plan = f
        .api
        .approve(f.api.config.current(), "Revive", &names, Scope::Revive)
        .await
        .unwrap();
    let meta = f.api.grimoire.metadata(&names[0]).unwrap();
    let private = f
        .api
        .grimoire
        .metadata(&ProcessName::new("locked"))
        .unwrap()
        .default_pin();
    meta.selection.send_replace(Some(private));
    assert!(f.api.commit(&plan).is_err());
    meta.selection.send_replace(Some(meta.default_pin()));
    f.request("/processes/revive", "", "200").await;
}
