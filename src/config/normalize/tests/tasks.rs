use super::*;

#[test]
fn tasks_only_allow_stdout_routing_during_init() {
    let yaml =
        "tasks: [{name: job, cmd: x, before_init: [{cmd: prepare, stdout_piped_to: env_bequest}]}]";
    assert!(yaml_serde::from_str::<Config>(yaml).is_ok());
    for bad in [
        yaml.replace("before_init", "post_cleanup"),
        yaml.replace("tasks:", "processes:"),
        yaml.replace("env_bequest", "unknown"),
        yaml.replace("env_bequest", "stdin, stdout_as_env_bequest: true"),
    ] {
        assert!(yaml_serde::from_str::<Config>(&bad).is_err(), "{bad}");
    }
}

#[test]
fn tasks_refuse_process_only_keys() {
    for key in [
        "presets",
        "pre_spawn",
        "postmortem",
        "on_restart",
        "on_healthy",
        "check",
        "watches",
        "screen",
        "snapshot_file",
        "stop_timeout",
        "deferred",
        "conflict_with",
        "description",
        "summary",
        "depend_on",
    ] {
        let yaml = format!("tasks: [{{name: job, cmd: x, {key}: []}}]");
        let err = yaml_serde::from_str::<Config>(&yaml)
            .unwrap_err()
            .to_string();
        assert!(err.contains("unknown field") && err.contains(key), "{err}");
    }
}

#[test]
fn tasks_use_the_declaring_files_categories_and_shorthand_rules() {
    let home = std::env::temp_dir().join(format!("task-config-{}", std::process::id()));
    let nested = home.join("sub");
    std::fs::create_dir_all(&nested).unwrap();
    let root = home.join("root.yaml");
    let leaf = nested.join("leaf.yaml");
    std::fs::write(
        &root,
        "includes: [sub/leaf.yaml]\ncategories: [root]\nprocesses: [{name: app, cmd: x}]\n",
    )
    .unwrap();
    let yaml = r#"
categories: [local]
processes: [{name: db, cmd: x}, {name: cache, cmd: y}]
tasks:
  - name: job
    depends_on: [db, cache]
    cmd: tool
    args: ["$ARG"]
    cwd: .
    env: {ARG: value}
    env_filters: [PATH]
    env_file: vars
    strip_env_prefixes: [CI_]
    secrets: [{name: password, env: PASSWORD}]
    seals: [seal-me]
    before_init: [{cmd: prepare, stdout_piped_to: stdin}]
    post_cleanup: [{cmd: tidy}]
    categories: [local]
"#;
    std::fs::write(nested.join("vars"), "VAR=value\n").unwrap();
    let load = |text: &str| {
        std::fs::write(&leaf, text).unwrap();
        normalize(crate::config::load(&root)?, &home)
    };
    let resolved = load(yaml).unwrap();
    let task = &resolved.tasks[&ProcessName::new("job")];
    assert_eq!(task.config_dir, nested.canonicalize().unwrap());
    assert!(task.implicit_default && task.preset.as_str() == "default");
    assert_eq!(
        task.pre_spawn[0].stdout_piped_to,
        crate::entity::StdoutPipe::Stdin
    );
    assert_eq!(task.post_cleanup.len(), 1);
    assert_eq!(task.seals, [std::path::PathBuf::from("seal-me")]);
    assert_eq!(resolved.processes.len(), 3);
    assert_eq!(
        task.depends_on,
        [ProcessName::new("db"), ProcessName::new("cache")]
    );
    for target in ["job", "missing"] {
        assert!(matches!(
            load(&yaml.replace("[db, cache]", &format!("[{target}]"))),
            Err(ConfigError::UnknownDependency { .. })
        ));
    }
    assert!(matches!(
        load(&yaml.replace("cmd: x", "cmd: x, depends_on: [job]")),
        Err(ConfigError::UnknownDependency { .. })
    ));
    assert!(matches!(
        load(&yaml.replace("[db, cache]", "[app]")),
        Err(ConfigError::HiddenDependency { .. })
    ));
    for (from, to) in [
        ("name: job", "name: app"),
        ("    categories: [local]", "    categories: [root]"),
        ("env_file: vars", "env_file: missing"),
        ("env: PASSWORD", "env: PWD"),
    ] {
        let edited = yaml.replace(from, to);
        assert!(load(&edited).is_err(), "{edited}");
    }
    std::fs::remove_dir_all(home).unwrap();
}
