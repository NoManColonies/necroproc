use crate::common::*;
use crate::helpers::*;

#[test]
fn workspace_paths_expand_first_then_merge_with_the_base() {
    let dir = temp_e2e_dir("workspace-paths-");
    let root = dir.join("necroproc.yaml");
    let work = dir.join("work");
    let socket = dir.join("local.sock");
    std::fs::create_dir_all(work.join("service/hook")).unwrap();
    std::fs::create_dir(dir.join("outside")).unwrap();
    // `server` is outside the workspace: its file and socket stay beside
    // the config. Its variables feed the expansions below.
    std::fs::write(
        dir.join("server.env"),
        format!(
            "SERVER_VALUE=server\nPART=r\nBASE=wrong\nREL=service\nREL_FILE=rel.env\nABS={}\nABS_FILE={}\n",
            dir.join("outside").display(),
            work.join("common.env").display()
        ),
    )
    .unwrap();
    for (path, value) in [
        ("rel.env", "FROM_REL=rel"),
        ("common.env", "FROM_ABS=abs"),
        ("service/local.env", "LOCAL_VALUE=local"),
        ("service/hook/setup.env", "SETUP_VALUE=setup"),
    ] {
        std::fs::write(work.join(path), value).unwrap();
    }
    std::fs::write(
        &root,
        r#"
workspace: {name: ops, cwd: '${DAEMON_ONLY}${SEEDED}${PART}$BASE'}
server: {socket: local.sock, env_files: [server.env], env: {BASE: k}}
processes:
  - name: api
    env_files: ['$REL_FILE', '$ABS_FILE']
    presets:
      - name: dev
        cwd: $REL
        env_files: [local.env]
        cmd: /bin/sh
        args: ['-c', 'echo "$SERVER_VALUE/$FROM_REL/$FROM_ABS/$LOCAL_VALUE"; exec /bin/sleep 60']
        pre_spawn:
          - cwd: hook
            env_files: [setup.env]
            cmd: /bin/touch
            args: ['$SETUP_VALUE']
  - name: elsewhere
    cwd: $ABS
    cmd: /bin/sh
    args: ['-c', 'pwd; exec /bin/sleep 60']
  - name: literal
    cwd: service
    cmd: /bin/sh
    args: ['-c', 'pwd; exec /bin/sleep 60']
tasks:
  - {name: report, cwd: service, env_files: [local.env], cmd: /bin/echo, args: ['$LOCAL_VALUE']}
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("first.env"),
        "DAEMON_ONLY=wrong\nSEEDED=o\nPART=wrong\n",
    )
    .unwrap();
    std::fs::write(dir.join("last.env"), "SEEDED=wrong\n").unwrap();
    let _daemon = Daemon::spawn(spawn_daemon(&root, &[("DAEMON_ONLY", "w")]).args([
        "--env-file",
        "first.env",
        "--env-file",
        "last.env",
    ]));
    assert!(wait_for_socket(&socket));
    let cli = |verb: &str, name: &str| {
        let out = run_cli(&dir, &[verb, name, "--config", root.to_str().unwrap()]);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    cli("pin", "api");
    wait_for_dump(&socket, "ops%2Fapi", "server/rel/abs/local");
    assert!(work.join("service/hook/setup").exists());
    // An absolute expansion stands; a relative one merges with the base.
    cli("pin", "elsewhere");
    wait_for_dump(&socket, "ops%2Felsewhere", "/outside");
    cli("pin", "literal");
    wait_for_dump(&socket, "ops%2Fliteral", "/work/service");
    assert!(cli("exec", "report").contains("local"));
}

#[test]
fn workspace_qualified_verbs_and_cross_file_gates() {
    let dir = temp_e2e_dir("workspace-verbs-");
    let socket = dir.join("daemon.sock");
    let root = dir.join("necroproc.yaml");
    std::fs::create_dir(dir.join("work")).unwrap();
    std::fs::write(
        &root,
        format!(
            r#"
server: {{socket: {}}}
includes: [app.yaml, db.yaml, cache.yaml]
processes: [{{name: api, cmd: /bin/sleep, args: ['60']}}]
tasks: [{{name: job, cmd: /bin/echo, args: [implicit]}}]
"#,
            socket.display()
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("app.yaml"),
        r#"
workspace: {name: cool space, cwd: work}
categories: [local]
processes:
  - name: api
    cwd: .
    cmd: /bin/sh
    args: ['-c', 'pwd; exec /bin/sleep 60']
    depends_on: [db, other/cache, default/api]
    categories: [local]
tasks:
  - {name: job, cmd: /bin/pwd, depends_on: [current/db]}
"#,
    )
    .unwrap();
    std::fs::write(dir.join("db.yaml"), "workspace: {name: cool space, cwd: work}\nprocesses: [{name: db, cmd: /bin/sleep, args: ['60']}]\n").unwrap();
    std::fs::write(
        dir.join("cache.yaml"),
        "workspace: {name: other}\nprocesses: [{name: cache, cmd: /bin/sleep, args: ['60']}]\n",
    )
    .unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&root, &[]));
    assert!(wait_for_socket(&socket));
    let cli =
        |verb: &str, name: &str| run_cli(&dir, &[verb, name, "--config", root.to_str().unwrap()]);
    let ok = |verb: &str, name: &str| {
        let out = cli(verb, name);
        assert!(out.status.success(), "{verb} {name}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let snapshot = processes(&socket);
    assert_eq!(snapshot["root_workspace"], "default");
    assert_eq!(snapshot["workspace_required"], true);
    let api = "cool space/api";
    assert_eq!(summary(&snapshot, api)["cwd"], ".");
    assert_eq!(
        summary(&snapshot, api)["depends_on"],
        serde_json::json!(["cool space/db", "other/cache", "api"])
    );
    for verb in [
        "status", "describe", "pin", "unpin", "restart", "dump", "attach", "tail", "exec",
        "inspect", "abort",
    ] {
        let out = cli(
            verb,
            if matches!(verb, "exec" | "inspect" | "abort") {
                "job"
            } else {
                "api"
            },
        );
        assert!(
            !out.status.success()
                && String::from_utf8_lossy(&out.stderr).contains("<workspace>/<name>"),
            "{verb}: {out:?}"
        );
    }
    assert!(!cli("pin", "current/api").status.success());
    assert!(ok("describe", "default/api").contains("necroproc pin default/api"));
    assert!(ok("describe", api).contains("## cool space/api"));
    assert!(ok("describe", api).contains("necroproc pin 'cool space/api'"));
    assert!(ok("status", "default/api").contains("api"));
    assert!(ok("pin", api).contains(api));
    for name in [api, "api", "cool space/db", "other/cache"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }
    wait_for_dump(&socket, "cool%20space%2Fapi", "/work");
    assert!(ok("dump", api).contains("/work"));
    assert!(ok("status", api).contains("other/cache"));
    assert!(ok("restart", api).contains(api));
    assert!(ok("exec", "cool space/job").contains("/work"));
    assert!(ok("inspect", "cool space/job").contains("/work"));
    assert!(ok("abort", "cool space/job").contains("not running"));
    assert!(ok("exec", "default/job").contains("implicit"));
    assert_eq!(ok("abort", "default/job"), "job is not running\n");
    assert!(ok("unpin", api).contains(api));
}

#[test]
fn workspace_root_alias_and_apply_follow_the_respected_config() {
    let dir = temp_e2e_dir("workspace-alias-");
    let socket = dir.join("daemon.sock");
    let root = dir.join("necroproc.yaml");
    std::fs::write(
        &root,
        format!(
            "server: {{socket: {}}}\nworkspace: {{name: ops}}\nincludes: [app.yaml]\n",
            socket.display()
        ),
    )
    .unwrap();
    let app = dir.join("app.yaml");
    let body = "processes: [{name: api, cmd: /bin/sleep, args: ['60']}]\ntasks: [{name: job, cmd: /bin/echo, args: [ready]}]\n";
    std::fs::write(&app, body).unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&root, &[]));
    assert!(wait_for_socket(&socket));
    for (verb, name, needle) in [
        ("describe", "job", "ops/job"),
        ("status", "api", "ops/api"),
        ("exec", "job", "ready"),
        ("abort", "job", "ops/job is not running"),
        ("pin", "api", "ops/api"),
        ("restart", "api", "ops/api"),
        ("unpin", "api", "ops/api"),
    ] {
        let out = run_cli(&dir, &[verb, name, "--config", root.to_str().unwrap()]);
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains(needle),
            "{verb}: {out:?}"
        );
    }
    std::fs::write(app, format!("workspace: {{name: green}}\n{body}")).unwrap();
    wait_for_pending(&socket);
    assert_eq!(processes(&socket)["workspace_required"], false);
    let directories =
        || serde_json::from_str::<serde_json::Value>(&get(&socket, "/workspaces").1).unwrap();
    let cwd = dir.canonicalize().unwrap();
    assert_eq!(
        directories()["workspaces"],
        serde_json::json!([{"name":"ops","cwd":cwd}])
    );
    let (_, reply) = post_json(&socket, "/config/apply", "");
    let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["diff"]["released"], serde_json::json!(["ops/api"]));
    assert_eq!(reply["diff"]["added"], serde_json::json!(["green/api"]));
    assert_eq!(processes(&socket)["workspace_required"], true);
    assert_eq!(
        directories()["workspaces"],
        serde_json::json!([
            {"name":"green","cwd":cwd}, {"name":"ops","cwd":cwd}
        ])
    );
}

#[test]
fn workspace_cwd_apply_restarts_the_members_it_anchors() {
    check_workspace_move(false);
}

#[test]
fn workspace_env_move_waits_for_apply_and_updates_tasks_and_scope() {
    check_workspace_move(true);
}

fn check_workspace_move(dynamic: bool) {
    let dir = temp_e2e_dir(if dynamic {
        "workspace-env-"
    } else {
        "workspace-cwd-"
    });
    let socket = dir.join("daemon.sock");
    let root = dir.join("necroproc.yaml");
    let write = |cwd: &str| {
        std::fs::create_dir_all(dir.join(cwd).join("service")).unwrap();
        if dynamic {
            std::fs::write(dir.join("paths.env"), format!("BASE={cwd}\n")).unwrap();
            if root.exists() {
                return;
            }
        }
        let cwd = if dynamic { "'$BASE'" } else { cwd };
        let files = if dynamic {
            ", env_files: [paths.env]"
        } else {
            ""
        };
        std::fs::write(
            &root,
            format!(
                r#"
server: {{socket: {}{files}}}
workspace: {{name: ops, cwd: {cwd}}}
includes: [other.yaml]
tasks: [{{name: job, cmd: /bin/pwd}}]
processes:
  - {{name: fixed, cmd: /bin/sleep, args: ['60'], cwd: /}}
  - name: inherited
    presets:
      - name: dev
        cwd: service
        cmd: /bin/sh
        args: ['-c', 'pwd; exec /bin/sleep 60']
"#,
                socket.display()
            ),
        )
        .unwrap();
    };
    write("before");
    std::fs::write(
        dir.join("other.yaml"),
        "workspace: {name: other}\nprocesses: [{name: untouched, cmd: /bin/sleep, args: ['60']}]\n",
    )
    .unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&root, &[]));
    assert!(wait_for_socket(&socket));
    post_json(
        &socket,
        "/pin",
        r#"{"names":["ops/fixed","ops/inherited","other/untouched"]}"#,
    );
    wait_for_dump(&socket, "ops%2Finherited", "/before/service");
    for name in ["ops/fixed", "other/untouched"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }
    let before = processes(&socket);
    if dynamic {
        std::fs::write(dir.join("paths.env"), "BASE=before\nOTHER=changed\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert!(get(&socket, "/config/pending").1.contains("\"none\""));
    }
    let check_scope = |base: &str| {
        let cwd = dir.join(base).canonicalize().unwrap();
        let rows: serde_json::Value = serde_json::from_str(&get(&socket, "/workspaces").1).unwrap();
        assert_eq!(rows["workspaces"][0]["cwd"], cwd.to_str().unwrap());
        let out = spawn_cli(&dir, &["exec", "job"], &[("BASE", "wrong")])
            .current_dir(&cwd)
            .arg("--config")
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            out.status.success()
                && String::from_utf8_lossy(&out.stdout).contains(cwd.to_str().unwrap()),
            "{out:?}"
        );
    };
    write("after");
    wait_for_pending(&socket);
    check_scope("before");
    let pending = processes(&socket);
    for name in ["ops/inherited", "ops/fixed", "other/untouched"] {
        assert_eq!(
            summary(&pending, name)["pid"],
            summary(&before, name)["pid"]
        );
    }
    let (_, reply) = post_json(&socket, "/config/apply", "");
    let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
    // The base anchors every member of its workspace, so each one
    // restarts; the other workspace's member never moved.
    let mut restarted: Vec<String> = reply["diff"]["restarted"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap().to_owned())
        .collect();
    restarted.sort();
    assert_eq!(restarted, ["ops/fixed", "ops/inherited"]);
    wait_for_dump(&socket, "ops%2Finherited", "/after/service");
    check_scope("after");
    let after = processes(&socket);
    for name in ["ops/fixed", "ops/inherited"] {
        wait_for_process(&socket, name, |p| {
            p["state"] == "alive" && p["pid"] != summary(&before, name)["pid"]
        });
    }
    assert_eq!(
        summary(&after, "other/untouched")["pid"],
        summary(&before, "other/untouched")["pid"]
    );
    assert_eq!(summary(&after, "ops/inherited")["pinned"], true);
}

#[test]
fn workspace_missing_env_refuses_boot_verify_and_apply_then_recovers() {
    let dir = temp_e2e_dir("workspace-invalid-");
    let root = dir.join("necroproc.yaml");
    let socket = dir.join("local.sock");
    let env = dir.join("paths.env");
    std::fs::write(&root, "server: {socket: local.sock, env_files: [paths.env]}\nworkspace: {name: ops, cwd: '$BASE'}\n").unwrap();
    std::fs::write(&env, "OTHER=private-value\n").unwrap();
    let verify = || {
        run_cli(
            &dir,
            &["config", "verify", "--config", root.to_str().unwrap()],
        )
    };
    let offline = verify();
    assert!(!offline.status.success());
    assert!(String::from_utf8_lossy(&offline.stderr).contains("workspace.cwd"));
    assert!(!spawn_daemon(&root, &[]).status().unwrap().success());
    std::fs::write(&env, "BASE=before\n").unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&root, &[]));
    assert!(wait_for_socket(&socket));
    std::fs::write(&env, "OTHER=private-value\n").unwrap();
    let pending = wait_for_pending_where(&socket, |p| p["pending"]["status"] == "error");
    let message = pending["pending"]["message"].as_str().unwrap();
    assert!(
        message.contains("BASE")
            && message.contains("workspace.cwd")
            && !message.contains("private-value")
    );
    assert!(String::from_utf8_lossy(&verify().stderr).contains(message));
    assert!(post_json(&socket, "/config/apply", "").0.contains("409"));
    assert!(get(&socket, "/workspaces").1.contains("/before"));
    std::fs::write(&env, "BASE=after\n").unwrap();
    wait_for_pending_where(&socket, |p| p["pending"]["status"] == "pending");
    assert!(post_json(&socket, "/config/apply", "").0.contains("200"));
    assert!(get(&socket, "/workspaces").1.contains("/after"));
}
