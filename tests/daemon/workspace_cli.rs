use std::io::Write;
use std::path::Path;

use crate::common::*;
use crate::helpers::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn workspace_cli_only_fetches_for_bare_names_and_preserves_legacy_operands() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;
    let dir = temp_e2e_dir("workspace-wire-");
    let socket = dir.join("fixture.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let count = reads.clone();
    let cwd = dir.canonicalize().unwrap();
    let router = axum::Router::new()
        .route(
            "/health",
            axum::routing::get(|| async {
                axum::Json(necroproc::wire::HealthFrame {
                    sealed: false,
                    version: Some(env!("CARGO_PKG_VERSION").into()),
                })
            }),
        )
        .route(
            "/workspaces",
            axum::routing::get(move || {
                let hit = count.fetch_add(1, Ordering::SeqCst);
                let cwd = cwd.clone();
                async move {
                    if hit == 2 {
                        Err(axum::http::StatusCode::NOT_FOUND)
                    } else {
                        Ok(axum::Json(
                            serde_json::json!({"workspaces":[{"name":"default","cwd":cwd}]}),
                        ))
                    }
                }
            }),
        )
        .route(
            "/processes/{name}/output",
            axum::routing::get(
                |axum::extract::Path(name): axum::extract::Path<String>| async move { name },
            ),
        );
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    for (path, operand, expected, hits) in [
        (dir.as_path(), "A/api", "A/api", 0),
        (dir.as_path(), "api", "default/api", 1),
        (dir.parent().unwrap(), "api", "api", 2),
        (dir.as_path(), "api", "api", 3),
    ] {
        let out = spawn_cli(
            &dir,
            &["dump", operand],
            &[("NECROPROC_SOCKET", socket.to_str().unwrap())],
        )
        .current_dir(path)
        .output()
        .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(String::from_utf8(out.stdout).unwrap(), expected);
        assert_eq!(reads.load(Ordering::SeqCst), hits);
    }
    server.abort();
}

#[test]
fn workspace_cli_selects_deepest_directory_for_processes_and_tasks() {
    let dir = temp_e2e_dir("workspace-cli-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("config.yaml");
    std::fs::create_dir_all(dir.join("a/b/c")).unwrap();
    std::fs::write(&config, format!(
        "server: {{socket: {}}}\nincludes: [a.yaml, b.yaml]\nprocesses: [{{name: root, cmd: /bin/true}}]\n",
        socket.display()
    )).unwrap();
    for (name, cwd, file) in [("A", "a", "a.yaml"), ("B", "$DAEMON_SCOPE", "b.yaml")] {
        std::fs::write(dir.join(file), format!(
            "workspace: {{name: {name}, cwd: {cwd}}}\nprocesses: [{{name: api, cmd: /bin/sleep, args: ['60']}}]\ntasks: [{{name: job, cmd: /bin/echo, args: [task-{name}]}}]\n"
        )).unwrap();
    }
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[("DAEMON_SCOPE", "a/b")]));
    assert!(wait_for_socket(&socket));
    // Local validation lacks the daemon-only variable. Connected verify
    // and bare operands both follow the daemon's applied catalog.
    let verify = run_cli(
        &dir,
        &["config", "verify", "--config", config.to_str().unwrap()],
    );
    assert!(verify.status.success(), "{verify:?}");
    let run = |cwd: &Path, args: &[&str]| {
        spawn_cli(&dir, args, &[("DAEMON_SCOPE", "elsewhere")])
            .arg("--config")
            .arg(&config)
            .current_dir(cwd)
            .output()
            .unwrap()
    };
    let ok = |cwd: &Path, args: &[&str], needle: &str| {
        let out = run(cwd, args);
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains(needle),
            "{args:?}: {out:?}"
        );
    };
    ok(&dir, &["status", "root"], "root");
    for (path, name) in [("a", "A"), ("a/b/c", "B")] {
        let cwd = dir.join(path);
        let api = format!("{name}/api");
        ok(&cwd, &["pin", "api"], &api);
        assert_eq!(summary(&processes(&socket), &api)["pinned"], true);
        ok(&cwd, &["restart", "api"], &api);
        ok(&cwd, &["status", "api"], &api);
        ok(&cwd, &["describe", "job"], &format!("{name}/job"));
        ok(&cwd, &["exec", "job"], &format!("task-{name}"));
        ok(&cwd, &["inspect", "job"], &format!("task-{name}"));
        ok(&cwd, &["abort", "job"], &format!("{name}/job"));
        ok(&cwd, &["unpin", "api"], &api);
    }
    let missing = run(&dir.join("a/b"), &["dump", "root"]);
    assert!(
        !missing.status.success() && String::from_utf8_lossy(&missing.stderr).contains("B/root"),
        "{missing:?}"
    );
    let outside = run(dir.parent().unwrap(), &["status", "root"]);
    assert!(
        !outside.status.success()
            && String::from_utf8_lossy(&outside.stderr).contains("<workspace>/<name>")
    );
}

#[test]
fn workspace_cli_tie_refuses_a_pipe_and_prompts_once_for_a_mixed_batch() {
    let dir = temp_e2e_dir("workspace-tie-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("config.yaml");
    std::fs::write(&config, format!(
        "server: {{socket: {}}}\nworkspace: {{name: Z}}\nincludes: [app.yaml]\nprocesses: [{{name: other, cmd: /bin/sleep, args: ['60']}}]\n",
        socket.display()
    )).unwrap();
    std::fs::write(dir.join("app.yaml"), "workspace: {name: A}\nprocesses: [{name: api, cmd: /bin/sleep, args: ['60']}, {name: db, cmd: /bin/sleep, args: ['60']}]\n").unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let args = [
        "pin",
        "Z/other",
        "api",
        "db",
        "--config",
        config.to_str().unwrap(),
    ];
    let out = spawn_cli(&dir, &args, &[])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let message = String::from_utf8_lossy(&out.stderr);
    for needle in ["api", "A, Z", dir.to_str().unwrap(), "<workspace>/<name>"] {
        assert!(message.contains(needle), "{message}");
    }
    assert_eq!(summary(&processes(&socket), "Z/other")["pinned"], false);
    let mut run = spawn_cli_pty(&dir, &args, 35, 130);
    let mut writer = run.master.take_writer().unwrap();
    wait_pty_raw(&run.captured, &["Workspace for", "A", "Z"]);
    // The first row (A) starts highlighted. Visit Z and return to A.
    writer.write_all(b"\x1b[B\x1b[A\r").unwrap();
    wait_pty_raw(&run.captured, &["A/api", "A/db", "Z/other"]);
    assert!(run.child.wait().unwrap().success());
    run.reader_thread.join().unwrap();
    for name in ["A/api", "A/db", "Z/other"] {
        assert_eq!(summary(&processes(&socket), name)["pinned"], true);
    }
}

#[test]
fn workspace_implicit_root_is_the_only_row_without_declarations() {
    let dir = temp_e2e_dir("workspace-default-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("config.yaml");
    std::fs::create_dir(dir.join("sub")).unwrap();
    std::fs::write(
        &config,
        format!(
            "server: {{socket: {}}}\nincludes: [sub/app.yaml]\n",
            socket.display()
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("sub/app.yaml"),
        "processes: [{name: api, cmd: /bin/true}]\n",
    )
    .unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let rows: serde_json::Value = serde_json::from_str(&get(&socket, "/workspaces").1).unwrap();
    assert_eq!(
        rows,
        serde_json::json!({"workspaces":[{"name":"default","cwd":dir.canonicalize().unwrap()}]})
    );
    for cwd in [dir.as_path(), dir.parent().unwrap()] {
        let out = spawn_cli(
            &dir,
            &["status", "api", "--config", config.to_str().unwrap()],
            &[],
        )
        .current_dir(cwd)
        .output()
        .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
}
