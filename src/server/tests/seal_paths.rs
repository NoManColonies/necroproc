use super::*;

const YAML: &str = r#"
processes:
  - name: api
    cmd: /bin/true
    seals: [./script]
  - name: web
    cmd: /bin/true
    seals: [tree]
  - name: idle
    seals: ["${FILE}", "$UNSET_SEAL_PATH"]
    env: {FILE: input}
    presets:
      - {name: a, cmd: x, cwd: first}
      - {name: b, cmd: x, cwd: second, env: {FILE: ignored}}
"#;

#[tokio::test]
async fn seals_cover_idle_presets_and_recheck_before_bypass() {
    let f = Fixture::configured(YAML, |reason, _| reason == "Seal configuration").await;
    let api = &f.api;
    let dir = f.socket.parent().unwrap();
    for cwd in ["first", "second"] {
        std::fs::create_dir(dir.join(cwd)).unwrap();
    }
    let idle = ProcessName::new("idle");
    let pin = [(idle.clone(), PresetName::new("a"))];
    let swap = [(idle.clone(), PresetName::new("b"))];
    let web = ProcessName::new("web");
    f.handles[1].state.send_replace(State::DepsFailed);
    let scopes = [
        (idle.clone(), Scope::Pin(&pin)),
        (ProcessName::new("api"), Scope::Restart),
        (web, Scope::Revive),
    ];
    for phase in 0..3 {
        if phase == 1 {
            f.request("/config/seal", "", "200").await;
            let paths = api.config.seal_paths();
            assert_eq!(paths.len(), 4, "{paths:?}");
            for cwd in ["first", "second"] {
                assert!(paths.contains(&dir.join(cwd).join("input")));
            }
        }
        if phase == 2 {
            // No watcher runs in this fixture. The first operation must catch the edit.
            std::fs::write(dir.join("second/input"), "created").unwrap();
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
            assert_eq!(plan.is_ok(), phase == 1, "{phase} {name:?}");
        }
        let meta = api.grimoire.metadata(&idle).unwrap();
        meta.selection.send_replace(Some(meta.default_pin()));
        meta.state.send_replace(State::Alive);
        let plan = api
            .approve(
                api.config.current(),
                "Swap",
                std::slice::from_ref(&idle),
                Scope::Pin(&swap),
            )
            .await;
        assert_eq!(plan.is_ok(), phase == 1);
        meta.selection.send_replace(None);
        meta.state.send_replace(State::Idle);
    }
}

#[tokio::test]
async fn broken_seals_survive_restore_and_apply_until_explicit_reseal() {
    let _cell = crate::test_resources::server().await;
    let reasons = Arc::new(Mutex::new(Vec::new()));
    let seen = reasons.clone();
    let f = Fixture::configured(YAML, move |reason, _| {
        seen.lock().push(reason);
        true
    })
    .await;
    let config = &f.api.config;
    let script = f.socket.parent().unwrap().join("script");
    std::fs::write(&script, "one").unwrap();
    f.request("/config/seal", "", "200").await;
    std::fs::write(&script, "two").unwrap();
    config.verify_seal(None).await.unwrap();
    assert!(!config.seal_state().1);
    std::fs::write(&script, "one").unwrap();
    std::fs::write(config.path(), YAML.replace("[tree]", "[tree, other]")).unwrap();
    config.observe();
    f.request("/config/apply", "", "200").await;
    assert_eq!(reasons.lock()[1], "Apply configuration");
    assert!(!config.seal_state().1);
    f.request("/config/seal", "", "200").await;
    assert!(config.seal_state().1);
    assert!(
        config
            .seal_paths()
            .contains(&script.with_file_name("other"))
    );
}

#[tokio::test]
async fn apply_checks_old_entries_and_takes_new_paths_from_the_incoming_server_layer() {
    let _cell = crate::test_resources::server().await;
    let f = Fixture::configured(YAML, |_, _| true).await;
    let config = &f.api.config;
    let dir = f.socket.parent().unwrap();
    let script = dir.join("script");
    std::fs::write(&script, "one").unwrap();
    f.request("/config/seal", "", "200").await;
    let incoming = format!(
        "server:\n  env: {{NEW_ENTRY: extra}}\n{}",
        YAML.replace("[tree]", "[\"$NEW_ENTRY\"]")
    );
    std::fs::write(config.path(), &incoming).unwrap();
    config.observe();
    f.request("/config/apply", "", "200").await;
    assert!(config.seal_state().1);
    let paths = config.seal_paths();
    assert!(paths.contains(&dir.join("extra")));
    assert!(!paths.contains(&dir.join("tree")));
    // No watcher event: a sync-only apply must not accept the changed file.
    std::fs::write(&script, "two").unwrap();
    std::fs::write(config.path(), format!("{YAML}\n# again")).unwrap();
    config.observe();
    f.request("/config/apply", "", "200").await;
    assert!(!config.seal_state().1);
}

#[tokio::test]
async fn unsealed_consuming_apply_asks_for_seals_without_secrets() {
    let f = Fixture::configured(YAML, |reason, _| {
        assert!(reason.starts_with("Apply configuration"));
        false
    })
    .await;
    let config = &f.api.config;
    std::fs::write(config.path(), YAML.replace("/bin/true", "/bin/echo")).unwrap();
    config.observe();
    f.request("/config/apply", "", "403").await;
}
