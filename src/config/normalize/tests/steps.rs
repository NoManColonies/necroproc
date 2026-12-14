use super::*;

#[test]
fn an_unknown_dependency_target_is_an_error() {
    let mut process = shorthand("api", "node");
    process.depends_on = vec!["postgres".to_string()];
    let config = Config {
        processes: vec![process],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("postgres is not declared");
    assert!(
        matches!(err, ConfigError::UnknownDependency { .. }),
        "{err:?}"
    );
    assert!(err.to_string().contains("postgres"), "{err}");
}

#[test]
fn a_cycle_is_accepted_and_marks_every_in_cycle_edge() {
    let mut a = shorthand("a", "cmd-a");
    let mut b = shorthand("b", "cmd-b");
    let mut c = shorthand("c", "cmd-c");
    a.depends_on = vec!["b".to_string()];
    b.depends_on = vec!["c".to_string()];
    c.depends_on = vec!["a".to_string()];
    let config = Config {
        processes: vec![a, b, c],
        ..Config::default()
    };

    let resolved = normalize_of(config).expect("a → b → c → a is allowed");
    let marks = super::super::cyclic_marks(&resolved.processes);
    assert_eq!(marks[&ProcessName::new("a")], vec![ProcessName::new("b")]);
    assert_eq!(marks[&ProcessName::new("b")], vec![ProcessName::new("c")]);
    assert_eq!(marks[&ProcessName::new("c")], vec![ProcessName::new("a")]);
}

#[test]
fn a_self_dependency_is_accepted_and_marks_itself() {
    let mut a = shorthand("a", "cmd-a");
    a.depends_on = vec!["a".to_string()];
    let config = Config {
        processes: vec![a],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("a → a is allowed");
    let marks = super::super::cyclic_marks(&resolved.processes);
    assert_eq!(marks[&ProcessName::new("a")], vec![ProcessName::new("a")]);
}

#[test]
fn acyclic_edges_pass_with_no_cyclic_marks() {
    let mut a = shorthand("a", "cmd-a");
    let b = shorthand("b", "cmd-b");
    a.depends_on = vec!["b".to_string()];
    let config = Config {
        processes: vec![a, b],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("a → b is acyclic");
    let marks = super::super::cyclic_marks(&resolved.processes);
    assert!(marks[&ProcessName::new("a")].is_empty());
    assert!(marks[&ProcessName::new("b")].is_empty());
}

#[test]
fn preset_edge_cycles_mark_on_the_union_graph() {
    // Edges are preset-dependent: `debug` breaks the loop, while
    // `production` closes it. The union graph marks every in-cycle
    // edge across ALL presets — even when `debug` is the default.
    let mut a = shorthand("a", "cmd-a");
    let b = Process {
        name: "b".to_string(),
        default_pin_preset: Some("debug".to_string()),
        default_dep_preset: Some("debug".to_string()),
        presets: vec![
            Preset {
                name: "debug".to_string(),
                cmd: "cmd-b".to_string(),
                depends_on: vec![],
                ..Preset::default()
            },
            Preset {
                name: "production".to_string(),
                cmd: "cmd-b".to_string(),
                depends_on: vec!["a".to_string()],
                ..Preset::default()
            },
        ],
        ..Process::default()
    };
    a.depends_on = vec!["b".to_string()];
    let config = Config {
        processes: vec![a, b],
        ..Config::default()
    };

    let resolved = normalize_of(config).expect("preset-edge cycle loads");
    let marks = super::super::cyclic_marks(&resolved.processes);
    assert_eq!(marks[&ProcessName::new("a")], vec![ProcessName::new("b")]);
    assert_eq!(marks[&ProcessName::new("b")], vec![ProcessName::new("a")]);
}

#[test]
fn cyclic_marks_separate_cycle_edges_from_dag_tails_and_unknown_targets() {
    // Union graph: `root → a → b → a`, plus DAG tail `b → db` and an
    // unknown target `a → ghost` (fed straight to the pure helper).
    // Only `a → b` and `b → a` are cyclic; `root → a` (entry edge),
    // `b → db` (exit edge), and `a → ghost` (unknown) stay unmarked.
    let mut edges = std::collections::BTreeMap::new();
    edges.insert(
        ProcessName::new("root"),
        std::collections::BTreeSet::from([ProcessName::new("a")]),
    );
    edges.insert(
        ProcessName::new("a"),
        std::collections::BTreeSet::from([ProcessName::new("b"), ProcessName::new("ghost")]),
    );
    edges.insert(
        ProcessName::new("b"),
        std::collections::BTreeSet::from([ProcessName::new("a"), ProcessName::new("db")]),
    );
    edges.insert(ProcessName::new("db"), std::collections::BTreeSet::new());

    let marks = super::super::cyclic_marks_from_edges(&edges);
    assert!(
        marks[&ProcessName::new("root")].is_empty(),
        "an entry edge into a cycle is not itself cyclic"
    );
    assert_eq!(
        marks[&ProcessName::new("a")],
        vec![ProcessName::new("b")],
        "unknown target ghost never marks"
    );
    assert_eq!(
        marks[&ProcessName::new("b")],
        vec![ProcessName::new("a")],
        "DAG tail db never marks"
    );
    assert!(marks[&ProcessName::new("db")].is_empty());
}
