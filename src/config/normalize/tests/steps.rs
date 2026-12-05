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
fn a_cycle_reports_the_full_chain() {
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

    let err = normalize_of(config).expect_err("a → b → c → a");
    assert!(matches!(err, ConfigError::Cycle { .. }), "{err:?}");
    assert!(err.to_string().contains("a → b → c → a"), "{err}");
}

#[test]
fn a_self_dependency_is_a_cycle() {
    let mut a = shorthand("a", "cmd-a");
    a.depends_on = vec!["a".to_string()];
    let config = Config {
        processes: vec![a],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("a → a");
    assert!(err.to_string().contains("a → a"), "{err}");
}

#[test]
fn acyclic_edges_pass_the_sanity_pass() {
    let mut a = shorthand("a", "cmd-a");
    let b = shorthand("b", "cmd-b");
    a.depends_on = vec!["b".to_string()];
    let config = Config {
        processes: vec![a, b],
        ..Config::default()
    };
    assert!(normalize_of(config).is_ok(), "a → b is not a cycle");
}

#[test]
fn preset_specific_edges_participate_through_their_defaults() {
    // Edges are preset-dependent. `debug` breaks the loop, but the
    // default dep preset is `production`, whose edge closes it.
    let mut a = shorthand("a", "cmd-a");
    let b = Process {
        name: "b".to_string(),
        default_dep_preset: Some("production".to_string()),
        presets: vec![
            Preset {
                name: "production".to_string(),
                cmd: "cmd-b".to_string(),
                depends_on: vec!["a".to_string()],
                ..Preset::default()
            },
            Preset {
                name: "debug".to_string(),
                cmd: "cmd-b".to_string(),
                depends_on: vec![],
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

    let err = normalize_of(config).expect_err("the default edges still close the loop");
    assert!(err.to_string().contains("a → b → a"), "{err}");
}
