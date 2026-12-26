use crate::common::*;
use crate::helpers::*;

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
    assert_eq!(summary(&snapshot, api)["cwd"], "work");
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
    let (_, reply) = post_json(&socket, "/config/apply", "");
    let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["diff"]["released"], serde_json::json!(["ops/api"]));
    assert_eq!(reply["diff"]["added"], serde_json::json!(["green/api"]));
    assert_eq!(processes(&socket)["workspace_required"], true);
}

#[test]
fn workspace_cwd_apply_restarts_only_inheriting_members() {
    let dir = temp_e2e_dir("workspace-cwd-");
    let socket = dir.join("daemon.sock");
    let root = dir.join("necroproc.yaml");
    let write = |cwd: &str| {
        std::fs::create_dir(dir.join(cwd)).unwrap();
        std::fs::write(
            &root,
            format!(
                r#"
server: {{socket: {}}}
workspace: {{name: ops, cwd: {cwd}}}
processes:
  - {{name: fixed, cmd: /bin/sleep, args: ['60'], cwd: .}}
  - name: inherited
    presets:
      - name: dev
        cmd: /bin/sh
        args: ['-c', 'pwd; exec /bin/sleep 60']
"#,
                socket.display()
            ),
        )
        .unwrap();
    };
    write("before");
    let _daemon = Daemon::spawn(&mut spawn_daemon(&root, &[]));
    assert!(wait_for_socket(&socket));
    post_json(&socket, "/pin", r#"{"names":["fixed","inherited"]}"#);
    wait_for_dump(&socket, "ops%2Finherited", "/before");
    wait_for_process(&socket, "ops/fixed", |p| p["state"] == "alive");
    let before = processes(&socket);
    write("after");
    wait_for_pending(&socket);
    let (_, reply) = post_json(&socket, "/config/apply", "");
    let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(
        reply["diff"]["restarted"],
        serde_json::json!(["ops/inherited"])
    );
    wait_for_dump(&socket, "ops%2Finherited", "/after");
    let after = processes(&socket);
    assert_eq!(
        summary(&after, "ops/fixed")["pid"],
        summary(&before, "ops/fixed")["pid"]
    );
    assert_eq!(summary(&after, "ops/inherited")["pinned"], true);
}
