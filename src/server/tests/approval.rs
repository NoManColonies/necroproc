use super::*;
use crate::entity::ProcessHandle;
use crate::server::ApiState;
use crate::server::Repose;
use crate::server::approval::Gate;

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
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "approval-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("daemon.sock");
        let path = dir.join("config.yaml");
        std::fs::write(&path, CONFIG).unwrap();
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
    f.request("/pin", r#"{"names":["idle","web","idle"]}"#, "403")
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
