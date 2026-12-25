use super::*;

#[test]
fn task_parameters_fill_in_order_without_skipping_defaults() {
    use crate::config::task::Parameter::*;
    use crate::server::tasks::fill;
    let params = [
        Required("first".into()),
        Defaulted("second".into(), "fallback".into()),
        Optional("third".into()),
        Wildcard("rest".into()),
    ];
    let args = |values: &[&str]| values.iter().map(|s| s.to_string()).collect();
    assert!(fill(&params, vec![]).unwrap_err().contains("first"));
    assert_eq!(fill(&params, args(&[""])).unwrap(), ["", "fallback"]);
    assert_eq!(fill(&params, args(&["a", ""])).unwrap(), ["a", ""]);
    let all = ["a", "b", "c", "d", "e"];
    assert_eq!(fill(&params, args(&all)).unwrap(), all);
    assert!(
        fill(&params[..3], args(&all))
            .unwrap_err()
            .contains("at most 3, got 5")
    );
    assert!(
        fill(&[], args(&[""]))
            .unwrap_err()
            .contains("at most 0, got 1")
    );
    assert!(fill(&params[3..], vec![]).unwrap().is_empty());
    assert!(
        fill(
            &[Defaulted("x".into(), "f".into()), Required("y".into())],
            args(&["a"])
        )
        .unwrap_err()
        .contains("`y`")
    );
}

#[tokio::test]
async fn task_parameters_refuse_before_approval_and_keep_the_sealed_bypass() {
    let yaml = format!(
        "{CONFIG}\ntasks:
  - name: deploy
    cmd: /bin/echo
    seals: [./deploy.sh]
    parameters: [{{name: target, spec: required}}]"
    );
    let seen = Arc::new(Mutex::new(Vec::new()));
    let prompts = seen.clone();
    let f = Fixture::configured(&yaml, move |reason, _| {
        prompts.lock().push(reason.clone());
        reason == "Seal configuration"
    })
    .await;
    for query in ["", "?arg=x&arg=y"] {
        let (head, _) = get(&f.socket, &format!("/tasks/deploy/exec{query}")).await;
        assert!(head.contains("409"), "{head}");
    }
    assert!(seen.lock().is_empty());
    assert!(
        get(&f.socket, "/tasks/deploy/trail")
            .await
            .1
            .contains("has never run")
    );
    let route = "/tasks/deploy/exec?arg=staging";
    assert!(get(&f.socket, route).await.0.contains("403"));
    assert_eq!(*seen.lock(), ["Execute task: deploy"]);
    f.request("/config/seal", "", "200").await;
    let (head, text) = get(&f.socket, route).await;
    assert!(
        head.contains("200") && text.contains("staging"),
        "{head} {text}"
    );
    assert_eq!(seen.lock().len(), 2);
}

#[tokio::test]
async fn tasks_refresh_dismisses_only_finished_rows_and_keeps_the_trail() {
    use crate::wire::LifecycleEvent;
    use crate::wire::TasksSnapshot;
    let yaml = format!(
        "{CONFIG}
categories: [ops]
tasks:
  - {{name: ok, categories: [ops], cmd: /bin/echo, args: [retained]}}
  - {{name: failed, cmd: /bin/false}}
  - {{name: live, cmd: /bin/sleep, args: ['30']}}"
    );
    let f = Fixture::configured(&yaml, |_, _| false).await;
    let list = || async {
        serde_json::from_str::<TasksSnapshot>(&get(&f.socket, "/tasks").await.1)
            .unwrap()
            .tasks
    };
    let initial = list().await;
    assert_eq!(
        initial
            .iter()
            .map(|t| t.name.to_string())
            .collect::<Vec<_>>(),
        ["failed", "live", "ok"]
    );
    assert!(
        initial
            .iter()
            .all(|t| t.state == State::Idle && t.pid.is_none())
    );
    assert_eq!(initial[2].categories[0].to_string(), "ops");
    f.request("/tasks/refresh", "", "409").await;
    let mut events = f.api.grimoire.events.subscribe();
    get(&f.socket, "/tasks/ok/exec").await;
    for expected in [State::Summoning, State::Rising, State::Alive, State::Done] {
        assert_eq!(
            events.try_recv().unwrap(),
            LifecycleEvent::TaskState {
                name: ProcessName::new("ok"),
                state: expected
            }
        );
    }
    get(&f.socket, "/tasks/failed/exec").await;
    let client = reqwest::Client::builder()
        .unix_socket(f.socket.clone())
        .build()
        .unwrap();
    let _live = client
        .get("http://necroproc/tasks/live/exec")
        .send()
        .await
        .unwrap();
    let run = f
        .api
        .grimoire
        .tasks
        .get(&ProcessName::new("live"))
        .unwrap()
        .unwrap();
    drop(
        tokio::time::timeout(
            Duration::from_secs(5),
            run.meta.state.subscribe().wait_for(|s| *s == State::Alive),
        )
        .await
        .unwrap()
        .unwrap(),
    );
    let mut events = f.api.grimoire.events.subscribe();
    f.request("/tasks/refresh", "", "204").await;
    let mut names = Vec::new();
    while let Ok(event) = events.try_recv() {
        let LifecycleEvent::TaskState {
            name,
            state: State::Idle,
        } = event
        else {
            panic!("{event:?}")
        };
        names.push(name.to_string());
    }
    names.sort();
    assert_eq!(names, ["failed", "ok"]);
    let rows = list().await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, State::Alive);
    assert!(rows[0].pid.is_some());
    f.request("/tasks/refresh", "", "409").await;
    assert!(
        get(&f.socket, "/tasks/ok/trail")
            .await
            .1
            .contains("retained")
    );
    assert!(
        f.request("/tasks/ok/abort", "", "200")
            .await
            .contains("done")
    );
    f.request("/tasks/live/abort", "", "200").await;
    get(&f.socket, "/tasks/ok/exec").await;
    let rows = list().await;
    assert_eq!(rows[0].state, State::Banished);
    assert_eq!(rows[1].state, State::Done);
}

#[tokio::test]
async fn tasks_abort_while_gating_and_ignore_a_later_dependency_crash() {
    let yaml = format!(
        "{CONFIG}
  - name: waiting
    cmd: /bin/sleep
    args: ['30']
    check: {{log: {{pattern: never}}}}
  - name: transient
    cwd: .
    cmd: /bin/sh
    args: [-c, 'while [ ! -e go ]; do sleep 0.05; done; exit 7']
tasks:
  - {{name: early, cmd: /bin/false, depends_on: [waiting]}}
  - {{name: late, cmd: /bin/sleep, args: ['30'], depends_on: [transient]}}"
    );
    let f = Fixture::configured(&yaml, |_, _| false).await;
    let dir = f.socket.parent().unwrap();
    let client = reqwest::Client::builder()
        .unix_socket(f.socket.clone())
        .build()
        .unwrap();
    let g = &f.api.grimoire;
    for (task, dep) in [("early", "waiting"), ("late", "transient")] {
        let response = client
            .get(format!("http://necroproc/tasks/{task}/exec"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let run = g.tasks.get(&ProcessName::new(task)).unwrap().unwrap();
        let name = ProcessName::new(dep);
        let meta = g.metadata(&name).unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            if task == "early" {
                drop(
                    meta.state
                        .subscribe()
                        .wait_for(|s| *s == State::Rising)
                        .await
                        .unwrap(),
                );
                assert_eq!(*run.meta.state.borrow(), State::Summoning);
            } else {
                drop(
                    run.meta
                        .state
                        .subscribe()
                        .wait_for(|s| *s == State::Alive)
                        .await
                        .unwrap(),
                );
                std::fs::write(dir.join("go"), "").unwrap();
                drop(
                    meta.state
                        .subscribe()
                        .wait_for(|s| matches!(s, State::Crashed(_)))
                        .await
                        .unwrap(),
                );
                assert_eq!(*run.meta.state.borrow(), State::Alive);
            }
            assert!(g.is_pin_rooted(&name) && !g.is_pinned(&name));
            f.request(&format!("/tasks/{task}/abort"), "", "200").await;
        })
        .await
        .unwrap();
        assert_eq!(*run.meta.state.borrow(), State::Banished);
        assert_eq!(*meta.state.borrow(), State::Banished);
        assert!(!g.is_pin_rooted(&name));
    }
}

#[tokio::test]
async fn tasks_check_transitive_approval_and_conflicts_before_claiming() {
    let yaml = format!(
        "{CONFIG}
  - {{name: middle, cmd: /bin/true, depends_on: [locked]}}
  - {{name: left, cmd: /bin/true, conflict_with: [right]}}
  - {{name: right, cmd: /bin/true}}
tasks:
  - {{name: gated, cmd: /bin/true, depends_on: [middle]}}
  - {{name: blocked, cmd: /bin/true, depends_on: [left, right]}}"
    );
    let f = Fixture::configured(&yaml, |reason, _| {
        assert_eq!(reason, "Execute task: gated");
        false
    })
    .await;
    for (task, status) in [("gated", "403"), ("blocked", "409")] {
        let (head, text) = get(&f.socket, &format!("/tasks/{task}/exec")).await;
        assert!(head.contains(status), "{head} {text}");
        if status == "409" {
            assert!(text.contains("conflict_with:"), "{text}");
        }
        assert!(
            f.api
                .grimoire
                .tasks
                .get(&ProcessName::new(task))
                .unwrap()
                .is_none()
        );
    }
}

#[tokio::test]
async fn tasks_release_on_every_exit_and_skip_init_on_gate_failure() {
    let yaml = format!(
        "{CONFIG}
  - {{name: service, cmd: /bin/sleep, args: ['30']}}
  - {{name: broken, cmd: /bin/false, check: {{log: {{pattern: never}}}}}}
tasks:
  - {{name: ok, cmd: /bin/true, depends_on: [service]}}
  - {{name: bad, cmd: /bin/false, depends_on: [service]}}
  - name: refused
    depends_on: [broken, service]
    before_init: [{{cmd: /bin/echo, args: [unexpected]}}]
    cmd: /bin/true"
    );
    let f = Fixture::configured(&yaml, |_, _| false).await;
    let g = &f.api.grimoire;
    for (task, expected) in [
        ("ok", State::Done),
        (
            "bad",
            State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
        ),
        ("refused", State::DepsFailed),
    ] {
        let (head, text) = get(&f.socket, &format!("/tasks/{task}/exec")).await;
        assert!(head.contains("200"), "{head} {text}");
        let run = g.tasks.get(&ProcessName::new(task)).unwrap().unwrap();
        assert_eq!(*run.meta.state.borrow(), expected, "{text}");
        assert!(run.meta.deps.lock().is_empty());
        f.request("/tasks/refresh", "", "204").await;
        assert!(
            !g.tasks
                .snapshot()
                .tasks
                .iter()
                .any(|t| t.name == ProcessName::new(task))
        );
        if task == "refused" {
            assert!(
                text.contains("deps-failed") && !text.contains("unexpected"),
                "{text}"
            );
            assert_eq!(
                *g.metadata(&ProcessName::new("broken"))
                    .unwrap()
                    .state
                    .borrow(),
                State::Banished
            );
        }
        assert_eq!(
            *g.metadata(&ProcessName::new("service"))
                .unwrap()
                .state
                .borrow(),
            State::Banished
        );
    }
}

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
    assert_eq!(first.headers()["x-task-stdin"], "executor");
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

#[tokio::test]
async fn tasks_with_a_piped_stdin_refuse_executor_input_and_echo_nothing() {
    let yaml = format!(
        "{CONFIG}\ntasks:\n  - {{name: fed, cmd: /bin/cat, before_init: [{{cmd: /bin/echo, args: [ONLY-ONCE-7f3a], stdout_piped_to: stdin}}]}}\n"
    );
    let f = Fixture::configured(&yaml, |_, _| false).await;
    let client = reqwest::Client::builder()
        .unix_socket(f.socket.clone())
        .build()
        .unwrap();
    let url = "http://necroproc/tasks/fed";
    let response = client.get(format!("{url}/exec")).send().await.unwrap();
    assert_eq!(response.headers()["x-task-stdin"], "hook");
    let token = response.headers()["x-task-input"].clone();
    let text = String::from_utf8_lossy(&response.bytes().await.unwrap()).into_owned();
    // The hook's banner, then `cat`'s copy — never a terminal echo between.
    assert_eq!(text.matches("ONLY-ONCE-7f3a").count(), 2, "{text}");
    let status = client
        .post(format!("{url}/input"))
        .header("x-task-input", token)
        .body("typed")
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, 409);
}

#[tokio::test]
async fn task_seals_join_the_daemon_seal_and_exec_asks_once_one_breaks() {
    let yaml =
        format!("{CONFIG}\ntasks:\n  - {{name: deploy, cmd: /bin/true, seals: [./deploy.sh]}}\n");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let prompts = seen.clone();
    let f = Fixture::configured(&yaml, move |reason, _| {
        prompts.lock().push(reason.clone());
        reason == "Seal configuration"
    })
    .await;
    let script = f.socket.parent().unwrap().join("deploy.sh");
    std::fs::write(&script, "one").unwrap();
    // Unsealed: a task with seals consumes, so `exec` asks — and refuses.
    assert!(get(&f.socket, "/tasks/deploy/exec").await.0.contains("403"));
    assert_eq!(*seen.lock(), ["Execute task: deploy"]);
    f.request("/config/seal", "", "200").await;
    assert!(
        f.api.config.seal_paths().contains(&script),
        "the task's path is the daemon seal's"
    );
    assert!(get(&f.socket, "/tasks/deploy/exec").await.0.contains("200"));
    assert_eq!(seen.lock().len(), 2, "the intact seal bypassed the exec");
    // The sealed script changes: the next exec rechecks, finds the seal
    // broken and asks again.
    std::fs::write(&script, "two").unwrap();
    assert!(get(&f.socket, "/tasks/deploy/exec").await.0.contains("403"));
    assert_eq!(seen.lock().last().unwrap(), "Execute task: deploy");
    assert!(!f.api.config.seal_state().1);
}
