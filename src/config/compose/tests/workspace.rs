use super::*;
use crate::config::parse_loaded;

#[test]
fn workspace_expansion_uses_each_file_and_one_candidate_server_layer() {
    let dir = temp_dir("workspace-expansion");
    let root = dir.join("root.yaml");
    write(
        &dir.join("sub/jobs.yaml"),
        "tasks: [{name: job, cmd: run}]\n",
    );
    write(&dir.join("first.env"), "NEXT=second.env\nBASE=old\n");
    write(&dir.join("second.env"), "PART=app\n");
    write(
        &root,
        r#"
server:
  env_files: [first.env, {path: '$NEXT', prefix: 'P_'}, {path: absent, optional: true}]
  env: {BASE: '${P_PART}/$$LITERAL', ROOT_DIR: '$PWD', PWD: wrong, DAEMON_PWD: wrong}
workspace: {name: ops, cwd: '$PWD/${BASE}'}
includes: [sub/jobs.yaml]
processes: [{name: api, cmd: run, env: {BASE: wrong}}]
"#,
    );
    let config = normalize(load(&root).unwrap(), &dir).unwrap();
    let here = dir.canonicalize().unwrap();
    assert_eq!(config.workspaces.len(), 1);
    assert_eq!(config.workspaces[0].cwd, here.join("app/$LITERAL"));
    let job = &config.tasks[&ProcessName::new("ops/job")];
    assert_eq!(job.config_dir, here.join("sub/app/$LITERAL"));
    assert_eq!(job.cwd.as_deref(), Some(Path::new(".")));
    let text = std::fs::read_to_string(&root).unwrap();
    for (expression, expected) in [
        ("$ROOT_DIR", here),
        ("$DAEMON_PWD", std::env::current_dir().unwrap()),
    ] {
        let loaded = parse_loaded(&text.replace("$PWD/${BASE}", expression), &root).unwrap();
        assert_eq!(
            normalize(loaded, &dir).unwrap().tasks[&ProcessName::new("ops/job")].config_dir,
            expected
        );
    }
}

#[test]
fn workspace_literals_escapes_tilde_and_raw_declarations() {
    let dir = temp_dir("workspace-literal");
    let root = dir.join("root.yaml");
    for cwd in ["plain", "$$DOLLAR", "${bad-name}"] {
        let text = format!(
            "server: {{env: {{BAD: '$NECRO_MISSING_195'}}}}\nworkspace: {{name: ops, cwd: '{cwd}'}}\n"
        );
        let config = normalize(parse_loaded(&text, &root).unwrap(), &dir).unwrap();
        assert_eq!(
            config.workspaces[0].cwd,
            dir.canonicalize().unwrap().join(cwd.replace("$$", "$"))
        );
    }
    let text = "server: {env: {BASE: '~/app'}}\nworkspace: {name: ops, cwd: '$BASE'}\n";
    let config = normalize(parse_loaded(text, &root).unwrap(), &dir).unwrap();
    assert_eq!(
        config.workspaces[0].cwd,
        crate::util::paths::home_dir().join("app")
    );
    write(
        &dir.join("other.yaml"),
        "workspace: {name: ops, cwd: '${BASE}'}\n",
    );
    assert!(
        parse_loaded(&format!("{text}includes: [other.yaml]\n"), &root)
            .unwrap_err()
            .to_string()
            .contains("different settings")
    );
}

#[test]
fn workspace_validation_names_missing_variables_without_values() {
    let dir = temp_dir("workspace-missing");
    let root = dir.join("root.yaml");
    for body in [
        "",
        "processes: [{name: api, cmd: run, env: {NECRO_MISSING_195: hidden}}]",
        "tasks: [{name: task, cmd: run, env: {NECRO_MISSING_195: hidden}}]",
        "server: {env: {OTHER: 'hidden/$NECRO_MISSING_195'}}",
    ] {
        let text = format!("workspace: {{name: ops, cwd: '$PWD/$NECRO_MISSING_195'}}\n{body}\n");
        let message = parse_loaded(&text, &root).unwrap_err().to_string();
        for part in ["root.yaml", "workspace.cwd", "NECRO_MISSING_195"] {
            assert!(message.contains(part), "{message}");
        }
        assert!(!message.contains("hidden"));
    }
}

#[test]
fn workspace_summon_preflight_uses_forwarded_seeds_locally() {
    let dir = temp_dir("workspace-summon");
    let root = dir.join("root.yaml");
    write(&root, "workspace: {name: ops, cwd: '$NECRO_SEED_195'}\n");
    let seed = dir.join("seed.env");
    write(&seed, "NECRO_SEED_195=from-seed\n");
    crate::config::boot_pipeline_seeded(&root, &[seed]).unwrap();
    assert!(crate::config::boot_pipeline(&root).is_err());
}

#[test]
fn workspace_directories_follow_declarations_even_without_members() {
    let dir = temp_dir("workspace-directories");
    let root = dir.join("root.yaml");
    write(&root, "includes: [z/app.yaml, a/app.yaml, a/db.yaml]\n");
    for file in ["z/app.yaml", "a/app.yaml", "a/db.yaml"] {
        write(&dir.join(file), "workspace: {name: blue}\n");
    }
    let config = normalize(load(&root).unwrap(), &dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let rows: Vec<_> = config
        .workspaces
        .iter()
        .map(|row| (row.name.as_str(), row.cwd.clone()))
        .collect();
    assert_eq!(
        rows,
        [
            ("blue", dir.join("a")),
            ("blue", dir.join("z")),
            ("default", dir)
        ]
    );
}

#[test]
fn root_workspace_supplies_names_and_per_file_fallbacks() {
    let dir = temp_dir("inherited");
    let root = dir.join("root.yaml");
    write(
        &root,
        "workspace: {name: ops, cwd: work}\nincludes: [sub/jobs.yaml]\nprocesses: [{name: db, cmd: x}]\n",
    );
    write(
        &dir.join("sub/jobs.yaml"),
        r#"
processes:
  - name: app
    presets:
      - {name: prod, cmd: run, depends_on: [db]}
      - {name: dev, cmd: run, cwd: dev, depends_on: [current/db]}
  - {name: api, cmd: run, cwd: custom, conflict_with: [ops/db]}
tasks:
  - {name: job, cmd: run, depends_on: [ops/db]}
  - {name: local, cmd: run, cwd: task}
"#,
    );
    let loaded = load(&root).unwrap();
    assert!(loaded.deprecations.is_empty(), "{:?}", loaded.deprecations);
    let config = normalize(loaded, &dir).unwrap();
    let name = |s: &str| ProcessName::new(format!("ops/{s}"));
    assert_eq!(config.naming.resolve("api").unwrap(), name("api"));
    assert!(!config.naming.workspace_required);
    let instruction = |process: &str, preset: &str| {
        &config.processes[&name(process)].presets[&PresetName::new(preset)]
    };
    // The carried spelling stays the member's own; the base is the anchor.
    for (body, cwd) in [
        (instruction("db", "default"), "."),
        (instruction("api", "default"), "custom"),
        (instruction("app", "prod"), "."),
        (instruction("app", "dev"), "dev"),
        (&config.tasks[&name("job")], "."),
        (&config.tasks[&name("local")], "task"),
    ] {
        assert_eq!(body.cwd.as_deref(), Some(Path::new(cwd)));
        // Each file's base is its own workspace cwd, anchored at that file.
        let expected = if body.process == name("db") {
            dir.canonicalize().unwrap()
        } else {
            dir.join("sub").canonicalize().unwrap()
        };
        assert_eq!(body.config_dir, expected.join("work"));
    }
    for body in [
        instruction("app", "prod"),
        instruction("app", "dev"),
        &config.tasks[&name("job")],
    ] {
        assert_eq!(body.depends_on, [name("db")]);
    }
    assert_eq!(instruction("api", "default").conflict_with, [name("db")]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn workspace_parent_is_the_base_for_relative_member_paths() {
    let dir = temp_dir("workspace-parent");
    let root = dir.join("config/root.yaml");
    write(&dir.join("common.env"), "VALUE=1\n");
    write(
        &root,
        r#"
workspace: {name: root, cwd: ..}
processes:
  - {name: postgres, cmd: ./target/debug/poltergeist, cwd: ., snapshot_file: postgres.log}
  - {name: sibling, cmd: run, cwd: services/api}
  - {name: home, cmd: run, cwd: "~/bin"}
  - {name: absolute, cmd: run, cwd: /opt}
  - {name: dynamic, cmd: run, cwd: $ROOT/app}
  - name: layered
    env_files: ['$FILE', common.env]
    presets: [{name: dev, cmd: run}]
"#,
    );
    let loaded = load(&root).unwrap();
    // Nothing is joined at load: the spawn expands first and anchors a
    // relative result at the base, so an absolute variable stands.
    let layered = loaded
        .config
        .processes
        .iter()
        .find(|process| process.name == "root/layered")
        .unwrap();
    let files: Vec<_> = layered.env_files.iter().map(|file| file.path()).collect();
    assert_eq!(files, [Path::new("$FILE"), Path::new("common.env")]);
    let config = normalize(loaded, &dir).unwrap();
    let base = dir.canonicalize().unwrap();
    let body = |name: &str, preset: &str| {
        &config.processes[&ProcessName::new(format!("root/{name}"))].presets
            [&PresetName::new(preset)]
    };
    assert_eq!(
        body("postgres", "default").snapshot_file,
        Some(base.join("postgres.log"))
    );
    for (name, preset, cwd) in [
        ("postgres", "default", "."),
        ("sibling", "default", "services/api"),
        ("home", "default", "~/bin"),
        ("absolute", "default", "/opt"),
        ("dynamic", "default", "$ROOT/app"),
        ("layered", "dev", "."),
    ] {
        let body = body(name, preset);
        assert_eq!(body.cwd.as_deref(), Some(Path::new(cwd)));
        assert_eq!(body.config_dir, base, "{name}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn includes_and_server_keep_the_file_directory_under_a_workspace() {
    let dir = temp_dir("workspace-exempt");
    let root = dir.join("config/root.yaml");
    write(
        &dir.join("config/nested.yaml"),
        "processes: [{name: api, cmd: run, cwd: .}]\n",
    );
    write(
        &root,
        r#"
workspace: {name: root, cwd: ..}
includes: [nested.yaml]
server: {socket: local.sock}
"#,
    );
    let loaded = load(&root).unwrap();
    let nested = dir.join("config/nested.yaml").canonicalize().unwrap();
    assert_eq!(
        loaded.composition.paths(),
        vec![root.canonicalize().unwrap(), nested]
    );
    assert_eq!(
        loaded.config.server.as_ref().unwrap().socket.as_deref(),
        Some(Path::new("local.sock"))
    );
    let config = normalize(loaded, &dir).unwrap();
    assert_eq!(
        config.processes[&ProcessName::new("root/api")].presets[&PresetName::new("default")]
            .config_dir,
        dir.canonicalize().unwrap()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn merged_files_share_a_namespace_and_keep_their_anchors() {
    let dir = temp_dir("merged");
    let root = dir.join("root.yaml");
    write(
        &root,
        "includes: [one/a, two/b, three/c]\nprocesses: [{name: api, cmd: x, depends_on: [green/api]}]\n",
    );
    write(
        &dir.join("one/a"),
        "workspace: {name: blue}\nprocesses: [{name: api, cmd: x, depends_on: [db, default/api]}]\n",
    );
    write(
        &dir.join("two/b"),
        "workspace: {name: blue}\nprocesses: [{name: db, cmd: x}]\n",
    );
    write(
        &dir.join("three/c"),
        "workspace: {name: green}\nprocesses: [{name: api, cmd: x}]\ntasks: [{name: db, cmd: x}]\n",
    );
    let config = normalize(load(&root).unwrap(), &dir).unwrap();
    let body = |name: &str| {
        &config.processes[&ProcessName::new(name)].presets[&PresetName::new("default")]
    };
    assert_eq!(
        body("blue/api").depends_on,
        [ProcessName::new("blue/db"), ProcessName::new("api")]
    );
    for (name, sub) in [
        ("blue/api", "one"),
        ("blue/db", "two"),
        ("green/api", "three"),
    ] {
        assert_eq!(body(name).config_dir, dir.join(sub).canonicalize().unwrap());
        assert_eq!(body(name).cwd, None);
    }
    assert_eq!(config.tasks[&ProcessName::new("green/db")].cwd, None);
    assert!(
        config
            .naming
            .resolve("api")
            .unwrap_err()
            .contains("<workspace>/<name>")
    );
    assert_eq!(
        config.naming.resolve("default/api").unwrap().as_str(),
        "api"
    );
    for kind in ["processes", "tasks"] {
        write(
            &dir.join("two/b"),
            &format!("workspace: {{name: blue}}\n{kind}: [{{name: api, cmd: x}}]\n"),
        );
        let error = load(&root).unwrap_err().to_string();
        assert!(
            error.contains("blue/api") && error.contains("one/a"),
            "{error}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mixed_nested_includes_and_conflicting_settings_name_both_files() {
    let dir = temp_dir("mixed");
    let root = dir.join("root.yaml");
    write(
        &root,
        "workspace: {name: blue, cwd: work}\nincludes: [a.yaml]\n",
    );
    let declared = "workspace: {name: blue, cwd: work}\n";
    for (a, b) in [(declared, "{}"), ("", declared)] {
        write(&dir.join("a.yaml"), &format!("{a}includes: [b.yaml]\n"));
        write(&dir.join("b.yaml"), b);
        let err = load(&root).unwrap_err().to_string();
        assert!(err.contains("a.yaml") && err.contains("b.yaml"), "{err}");
    }
    write(&dir.join("a.yaml"), declared);
    assert!(load(&root).unwrap().composition.workspace_required);
    for cwd in ["", ", cwd: other", ", cwd: work/"] {
        write(
            &dir.join("a.yaml"),
            &format!("workspace: {{name: blue{cwd}}}"),
        );
        let err = load(&root).unwrap_err().to_string();
        assert!(
            err.contains("blue") && err.contains("root.yaml") && err.contains("a.yaml"),
            "{err}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn invalid_names_and_unknown_workspace_fields_refuse_in_every_file() {
    let dir = temp_dir("reserved");
    let root = dir.join("root.yaml");
    for text in [
        "workspace: {name: default}",
        "workspace: {name: current}",
        "workspace: {name: ''}",
        "workspace: {name: a/b}",
        "workspace: {cwd: .}",
        "workspace: {name: a, extra: 1}",
        "processes: [{name: a/b, cmd: x}]",
        "tasks: [{name: a/b, cmd: x}]",
    ] {
        write(&root, text);
        assert!(load(&root).unwrap_err().to_string().contains("root.yaml"));
        write(&root, "includes: [bad.yaml]");
        write(&dir.join("bad.yaml"), text);
        assert!(load(&root).unwrap_err().to_string().contains("bad.yaml"));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn malformed_references_cannot_escape_their_scope() {
    let dir = temp_dir("bad-edge");
    for target in [
        "current/a/api",
        "default/a/api",
        "/api",
        "a/",
        "current/",
        "default/",
        "b/api",
    ] {
        let text = format!(
            "workspace: {{name: a}}\nprocesses: [{{name: api, cmd: x, depends_on: ['{target}']}}]"
        );
        let err = normalize(parse_loaded(&text, &dir.join("root")).unwrap(), &dir).unwrap_err();
        assert!(
            matches!(err,ConfigError::UnknownDependency {ref dep,..} if dep.as_str()==target),
            "{err}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
