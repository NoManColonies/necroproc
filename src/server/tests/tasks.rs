use super::*;

#[tokio::test]
async fn tasks_ignore_head_and_refuse_a_stale_input_grant() {
    let yaml = format!("{CONFIG}\ntasks: [{{name: probe, cmd: /bin/sleep, args: ['30']}}]");
    let f = Fixture::configured(&yaml, |_, _| false).await;
    let client = reqwest::Client::builder()
        .unix_socket(f.socket.clone())
        .build()
        .unwrap();
    let url = "http://necroproc/tasks/probe";
    let response = client.head(format!("{url}/exec")).send().await.unwrap();
    assert_eq!(response.status(), 405);
    let name = ProcessName::new("probe");
    assert!(f.api.grimoire.tasks.get(&name).unwrap().is_none());
    let first = client.get(format!("{url}/exec")).send().await.unwrap();
    let old = first.headers()["x-task-input"].clone();
    f.request("/tasks/probe/abort", "", "200").await;
    let next = client.get(format!("{url}/exec")).send().await.unwrap();
    assert_ne!(next.headers()["x-task-input"], old);
    let status = client
        .post(format!("{url}/input"))
        .header("x-task-input", old)
        .body("stale")
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, 409);
    f.request("/tasks/probe/abort", "", "200").await;
}

#[tokio::test]
async fn tasks_ask_only_for_execution_and_recheck_the_seal() {
    let yaml = format!(
        "{CONFIG}\ntasks:
  - name: direct
    cmd: /bin/true
    secrets: [{{name: token, env: TOKEN}}]
  - name: hook
    cmd: /bin/true
    before_init: [{{cmd: x, secrets: [{{name: token, env: TOKEN}}]}}]
"
    );
    let seen = Arc::new(Mutex::new(Vec::new()));
    let prompts = seen.clone();
    let f = Fixture::configured(&yaml, move |reason, _| {
        prompts.lock().push(reason.clone());
        reason == "Seal configuration"
    })
    .await;
    for name in ["direct", "hook"] {
        let (head, _) = get(&f.socket, &format!("/tasks/{name}/exec")).await;
        assert!(head.contains("403"), "{head}");
        let (_, trail) = get(&f.socket, &format!("/tasks/{name}/trail")).await;
        assert!(trail.contains("has never run"));
        f.request(&format!("/tasks/{name}/abort"), "", "200").await;
    }
    assert_eq!(*seen.lock(), ["Execute task: direct", "Execute task: hook"]);
    f.request("/config/seal", "", "200").await;
    let config = f.api.config.current();
    for (name, body) in &config.tasks {
        let plan = f
            .api
            .approve(
                config.clone(),
                "Execute task",
                std::slice::from_ref(name),
                Scope::Exec(body),
            )
            .await;
        assert!(plan.is_ok());
    }
    assert_eq!(seen.lock().len(), 3);
    assert!(
        get(&f.socket, "/tasks/unknown/exec")
            .await
            .0
            .contains("404")
    );
    assert!(get(&f.socket, "/tasks/api/exec").await.0.contains("409"));
}

#[tokio::test]
async fn tasks_land_on_done_and_crash_and_keep_the_process_catalog_unchanged() {
    let yaml = format!(
        "{CONFIG}\ntasks:
  - {{name: ok, cmd: /bin/true}}
  - {{name: failed, cmd: /bin/false}}
  - {{name: refused, cmd: /bin/true, before_init: [{{cmd: /bin/false, stdout_piped_to: stdin}}]}}
"
    );
    let f = Fixture::configured(&yaml, |_, _| false).await;
    for (name, state) in [
        ("ok", State::Done),
        (
            "failed",
            State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
        ),
        (
            "refused",
            State::Crashed(crate::entity::CrashReason::BeforeInitFailed),
        ),
        ("ok", State::Done),
    ] {
        let (head, trail) = get(&f.socket, &format!("/tasks/{name}/exec")).await;
        assert!(head.contains("200"), "{head} {trail}");
        let name = ProcessName::new(name);
        let run = f.api.grimoire.tasks.get(&name).unwrap().unwrap();
        assert_eq!(*run.meta.state.borrow(), state, "{trail}");
        assert!(f.api.grimoire.metadata(&name).is_none());
    }
    assert_eq!(serde_json::to_string(&State::Done).unwrap(), "\"done\"");
}
