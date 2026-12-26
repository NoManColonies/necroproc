use super::*;
use crate::config::parse_loaded;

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
    for (body, cwd) in [
        (instruction("db", "default"), "work"),
        (instruction("api", "default"), "custom"),
        (instruction("app", "prod"), "work"),
        (instruction("app", "dev"), "dev"),
        (&config.tasks[&name("job")], "work"),
        (&config.tasks[&name("local")], "task"),
    ] {
        assert_eq!(body.cwd.as_deref(), Some(Path::new(cwd)));
        if body.process != name("db") {
            assert_eq!(body.config_dir, dir.join("sub").canonicalize().unwrap());
        }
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
