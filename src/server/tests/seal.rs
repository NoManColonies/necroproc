use super::*;

#[tokio::test]
async fn seal_health_and_events_follow_the_applied_record() {
    let _cell = crate::test_resources::server().await;
    let yaml = CONFIG.replace("  - name: idle", "  - name: idle\n    seals: [script]");
    let f = Fixture::configured(&yaml, |_, _| true).await;
    let client = crate::rpc::Client::bind(&f.socket).unwrap();
    let health = || async {
        let body = get(&f.socket, "/health").await.1;
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["sealed"]
            .as_bool()
            .unwrap()
    };
    let mut events = f.api.grimoire.events.subscribe();
    assert!(!health().await);
    assert!(client.set_seal(true).await.unwrap().is_some());
    assert!(health().await);
    let config = &f.api.config;
    std::fs::write(config.path(), format!("{yaml}\n# edited")).unwrap();
    config.observe();
    f.request("/config/apply", "", "200").await;
    assert!(health().await);
    std::fs::write(f.socket.parent().unwrap().join("script"), "changed").unwrap();
    config.verify_seal(None).await.unwrap();
    config.verify_seal(None).await.unwrap();
    assert!(!health().await);
    f.request("/config/seal", "", "200").await;
    assert_eq!(client.set_seal(false).await.unwrap(), None);
    assert!(!health().await);
    let mut states = vec![];
    while let Ok(event) = events.try_recv() {
        if let crate::wire::LifecycleEvent::ConfigSealChanged { sealed } = event {
            assert!(
                serde_json::to_string(&event)
                    .unwrap()
                    .contains("config_seal_changed")
            );
            states.push(sealed);
        }
    }
    assert_eq!(states, [true, true, false, true, false]);
}

#[tokio::test]
async fn unguarded_router_has_no_seal_routes() {
    let socket = spawn_server(shared().0).await;
    for path in ["/config/seal", "/config/unseal"] {
        assert!(post(&socket, path, "").await.0.contains("404"));
    }
}

#[tokio::test]
async fn pending_or_invalid_config_refuses_before_authentication() {
    let f = Fixture::serve(|_, _| panic!("unexpected dialog")).await;
    for edit in [format!("{CONFIG}\n# edit"), "processes: [".into()] {
        std::fs::write(f.api.config.path(), edit).unwrap();
        f.api.config.observe();
        assert!(
            f.request("/config/seal", "", "409")
                .await
                .contains("apply or discard")
        );
        assert!(!f.api.config.seal_state().1);
        f.request("/config/discard", "", "200").await;
    }
}

#[tokio::test]
async fn refusal_and_concurrent_unseal_leave_no_grant() {
    let f = Fixture::serve(|reason, _| {
        assert_eq!(reason, "Seal configuration");
        false
    })
    .await;
    let ledger = &f.api.config;
    let rev = ledger.seal_state().0;
    f.request("/config/seal", "", "403").await;
    assert!(!ledger.seal_state().1);
    for _ in 0..2 {
        assert_eq!(f.request("/config/unseal", "", "200").await, "{}");
    }
    assert!(ledger.seal(rev, Default::default()).is_none());
}

#[tokio::test]
async fn seal_covers_operations_only_and_unseal_invalidates_waiting_plans() {
    let yaml = format!(
        "{CONFIG}  - name: choice
    presets:
      - {{name: plain, cmd: x}}
      - {{name: private, cmd: x, secrets: [{{name: k, env: K}}]}}
"
    );
    let f = Fixture::configured(&yaml, |reason, _| reason == "Seal configuration").await;
    let api = &f.api;
    let choice = ProcessName::new("choice");
    let meta = api.grimoire.metadata(&choice).unwrap();
    meta.selection.send_replace(Some(meta.default_pin()));
    meta.state.send_replace(State::Alive);
    let locked = ProcessName::new("locked");
    let pin = [(
        locked.clone(),
        api.grimoire.metadata(&locked).unwrap().default_pin_name(),
    )];
    let swap = [(choice.clone(), PresetName::new("private"))];
    let web = ProcessName::new("web");
    f.handles[1].state.send_replace(State::DepsFailed);
    let scopes = [
        (locked, Scope::Pin(&pin)),
        (choice, Scope::Pin(&swap)),
        (ProcessName::new("api"), Scope::Restart),
        (web, Scope::Revive),
    ];
    for sealed in [false, true, false] {
        if sealed {
            f.request("/config/seal", "", "200").await;
            std::fs::write(api.config.path(), format!("{yaml}\n# pending")).unwrap();
            api.config.observe();
        }
        for (name, scope) in &scopes {
            let plan = api
                .approve(
                    api.config.current(),
                    "Operation",
                    std::slice::from_ref(name),
                    *scope,
                )
                .await;
            assert_eq!(plan.is_ok(), sealed, "{name:?}");
        }
        if sealed {
            f.request("/config/discard", "", "200").await;
            // web is in DepsFailed for the revive case, leaving only api live.
            f.request("/secrets/token/approve", r#"["api"]"#, "403")
                .await;
            let plan = api
                .approve(
                    api.config.current(),
                    "Restart",
                    &[ProcessName::new("api")],
                    Scope::Restart,
                )
                .await
                .ok()
                .unwrap();
            f.request("/config/unseal", "", "200").await;
            assert!(api.commit(&plan).is_err());
        }
    }
}

#[tokio::test]
async fn edit_during_a_sealed_sync_only_apply_requires_fresh_approval() {
    let path = Arc::new(Mutex::new(PathBuf::new()));
    let edit = path.clone();
    let f = Fixture::serve(move |reason, _| {
        if reason == "Apply configuration" {
            std::fs::write(&*edit.lock(), format!("{CONFIG}\n# newer")).unwrap();
        }
        true
    })
    .await;
    let config = &f.api.config;
    *path.lock() = config.path().to_owned();
    f.request("/config/seal", "", "200").await;
    let current = config.current();
    std::fs::write(config.path(), format!("{CONFIG}\n# first")).unwrap();
    config.observe();
    let pending = config.pending_config().unwrap();
    f.request("/config/apply", "", "409").await;
    assert!(Arc::ptr_eq(&current, &config.current()));
    assert!(!Arc::ptr_eq(&pending, &config.pending_config().unwrap()));
    assert!(config.seal_state().1);
}

#[tokio::test]
async fn sealed_apply_asks_once_and_reseals_even_for_an_empty_diff() {
    let _cell = crate::test_resources::server().await;
    for restart in [false, true] {
        let reasons = Arc::new(Mutex::new(Vec::new()));
        let seen = reasons.clone();
        let f = Fixture::serve(move |reason, _| {
            seen.lock().push(reason);
            true
        })
        .await;
        let config = &f.api.config;
        let first = f.request("/config/seal", "", "200").await;
        let edit = if restart {
            CONFIG.replace("/bin/true", "/bin/echo")
        } else {
            format!("{CONFIG}\n# comment")
        };
        std::fs::write(config.path(), edit).unwrap();
        let pending = config.observe().unwrap();
        assert!(!first.contains(&pending.digest));
        let reply = f.request("/config/apply", "", "200").await;
        assert!(reply.contains(&pending.digest));
        assert!(config.seal_state().1);
        assert_eq!(reasons.lock().len(), 2);
        assert!(reasons.lock()[1].starts_with("Apply configuration"));
        assert!(
            f.request("/config/seal", "", "200")
                .await
                .contains(&pending.digest)
        );
    }
}

#[tokio::test]
async fn refused_sealed_apply_preserves_pending_and_current() {
    let f = Fixture::serve(|reason, _| reason == "Seal configuration").await;
    f.request("/config/seal", "", "200").await;
    let config = &f.api.config;
    let current = config.current();
    std::fs::write(config.path(), format!("{CONFIG}\n# comment")).unwrap();
    config.observe();
    let pending = config.pending_config().unwrap();
    f.request("/config/apply", "", "403").await;
    assert!(Arc::ptr_eq(&current, &config.current()));
    assert!(Arc::ptr_eq(&pending, &config.pending_config().unwrap()));
    assert!(config.seal_state().1);
}
