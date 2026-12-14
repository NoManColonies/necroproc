//! DEFERRED DEPENDENCIES (item 104) at the normalize layer: the
//! shorthand routes, the `ShorthandConflict`, and the no-cycles-with-
//! deferred refusal (`DeferredCycle`) over the union graph.

use super::*;

/// A shorthand process with `deferred` set on the process level.
fn deferred_shorthand(name: &str, cmd: &str, deps: &[&str]) -> Process {
    Process {
        name: name.to_string(),
        cmd: Some(cmd.to_string()),
        depends_on: deps.iter().map(|dep| dep.to_string()).collect(),
        deferred: Some(true),
        ..Process::default()
    }
}

#[test]
fn the_shorthand_deferred_flag_lands_on_the_implicit_default_preset() {
    let config = Config {
        processes: vec![
            shorthand("api", "node"),
            deferred_shorthand("worker", "node", &["api"]),
        ],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid shorthand");
    let node = &resolved.processes[&ProcessName::new("worker")];
    let values: Vec<_> = node.presets.values().collect();
    let [instruction] = values.as_slice() else {
        panic!("shorthand yields exactly one preset");
    };
    assert!(
        instruction.deferred,
        "the shorthand flag rides the implicit default"
    );
    assert_eq!(instruction.depends_on, [ProcessName::new("api")]);

    // Absent reads as false — the default every existing config keeps.
    let config = Config {
        processes: vec![shorthand("plain", "true")],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid shorthand");
    let node = &resolved.processes[&ProcessName::new("plain")];
    assert!(
        !node.presets[&PresetName::new("default")].deferred,
        "unset is false"
    );
}

#[test]
fn explicit_presets_carry_their_own_deferred_flag() {
    let config = Config {
        processes: vec![Process {
            name: "migrate".to_string(),
            presets: vec![
                Preset {
                    name: "eager".to_string(),
                    cmd: "node".to_string(),
                    ..Preset::default()
                },
                Preset {
                    name: "lazy".to_string(),
                    cmd: "node".to_string(),
                    deferred: true,
                    ..Preset::default()
                },
            ],
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid presets");
    let node = &resolved.processes[&ProcessName::new("migrate")];
    assert!(!node.presets[&PresetName::new("eager")].deferred);
    assert!(node.presets[&PresetName::new("lazy")].deferred);
}

#[test]
fn the_process_level_deferred_flag_beside_explicit_presets_is_the_shorthand_conflict() {
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            deferred: Some(true),
            presets: vec![preset("production", "node")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("the shorthand conflict fires");
    assert!(
        matches!(
            err,
            crate::error::config::ConfigError::ShorthandConflict { ref field, .. } if field == &"deferred"
        ),
        "deferred is a preset-owned field: {err}"
    );
    // `false` is still a written value — the conflict is about PRESENCE.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            deferred: Some(false),
            presets: vec![preset("production", "node")],
            ..Process::default()
        }],
        ..Config::default()
    };
    assert!(
        matches!(
            normalize_of(config),
            Err(crate::error::config::ConfigError::ShorthandConflict { .. })
        ),
        "an explicit false beside presets is still the conflict"
    );
}

/// A config of shorthand processes: `(name, deps, deferred)`.
fn graph(specs: &[(&str, &[&str], bool)]) -> Config {
    Config {
        processes: specs
            .iter()
            .map(|(name, deps, deferred)| Process {
                name: name.to_string(),
                cmd: Some("/usr/bin/true".to_string()),
                depends_on: deps.iter().map(|dep| dep.to_string()).collect(),
                deferred: deferred.then_some(true),
                ..Process::default()
            })
            .collect(),
        ..Config::default()
    }
}

#[test]
fn a_deferred_process_refuses_every_cycle_shape() {
    // SELF-CYCLE: `s → s`.
    let err = normalize_of(graph(&[("s", &["s"], true)])).expect_err("self-cycle refuses");
    assert!(
        matches!(
            err,
            crate::error::config::ConfigError::DeferredCycle { ref process, ref cycle_dep, .. }
                if process.as_str() == "s" && cycle_dep.as_str() == "s"
        ),
        "{err:?}"
    );

    // DIRECT CYCLE: `a ↔ b`, `b` deferred.
    let err = normalize_of(graph(&[("a", &["b"], false), ("b", &["a"], true)]))
        .expect_err("direct cycle refuses");
    assert!(
        matches!(
            err,
            crate::error::config::ConfigError::DeferredCycle { ref process, ref cycle_dep, .. }
                if process.as_str() == "b" && cycle_dep.as_str() == "a"
        ),
        "the DEFERRED member is named: {err:?}"
    );

    // INDIRECT CYCLE: `a → b → c → a`, only `c` deferred.
    let err = normalize_of(graph(&[
        ("a", &["b"], false),
        ("b", &["c"], false),
        ("c", &["a"], true),
    ]))
    .expect_err("indirect cycle refuses");
    assert!(
        matches!(
            err,
            crate::error::config::ConfigError::DeferredCycle { ref process, ref cycle_dep, .. }
                if process.as_str() == "c" && cycle_dep.as_str() == "a"
        ),
        "{err:?}"
    );

    // The words name the fix.
    assert!(
        err.to_string()
            .contains("`deferred: true` and participates in a dependency cycle"),
        "{}",
        err
    );
}

#[test]
fn a_deferred_edge_on_any_preset_refuses_the_union_graph_cycle() {
    // `api` has two presets; only `lazy` closes the cycle through `db →
    // api`. The union graph sees the edge whatever preset declares it.
    let config = Config {
        processes: vec![
            Process {
                name: "api".to_string(),
                presets: vec![
                    preset("eager", "node"),
                    Preset {
                        name: "lazy".to_string(),
                        cmd: "node".to_string(),
                        depends_on: vec!["db".to_string()],
                        deferred: true,
                        ..Preset::default()
                    },
                ],
                ..Process::default()
            },
            deferred_shorthand("db", "postgres", &["api"]),
        ],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("the union-preset cycle refuses");
    assert!(
        matches!(
            err,
            crate::error::config::ConfigError::DeferredCycle { ref process, ref cycle_dep, .. }
                if process.as_str() == "api" && cycle_dep.as_str() == "db"
        ),
        "{err:?}"
    );

    // The same topology with NO deferred member anywhere still loads —
    // the plain cycle law (item 102) is untouched.
    let config = Config {
        processes: vec![
            Process {
                name: "api".to_string(),
                presets: vec![Preset {
                    name: "lazy".to_string(),
                    cmd: "node".to_string(),
                    depends_on: vec!["db".to_string()],
                    ..Preset::default()
                }],
                ..Process::default()
            },
            shorthand_dep("db", &["api"]),
        ],
        ..Config::default()
    };
    assert!(normalize_of(config).is_ok(), "an undeferred cycle loads");
}

/// A shorthand process with deps and no deferred flag.
fn shorthand_dep(name: &str, deps: &[&str]) -> Process {
    Process {
        name: name.to_string(),
        cmd: Some("/usr/bin/true".to_string()),
        depends_on: deps.iter().map(|dep| dep.to_string()).collect(),
        ..Process::default()
    }
}

#[test]
fn acyclic_deferred_chains_and_deferred_neighbors_of_a_cycle_are_allowed() {
    // `a → c(deferred) → d → e(deferred)`: a chain of deferred deps —
    // no cycle anywhere.
    normalize_of(graph(&[
        ("a", &["c"], false),
        ("c", &["d"], true),
        ("d", &["e"], false),
        ("e", &[], true),
    ]))
    .expect("the acyclic deferred chain loads");

    // A cycle elsewhere in the catalog, with a deferred process pointing
    // INTO it (an entry edge) and one the cycle points at (an exit
    // edge): the deferred process is not itself on the cycle.
    normalize_of(graph(&[
        ("a", &["b"], false),
        ("b", &["a"], false),
        ("c", &["a"], true),
        ("d", &[], true),
    ]))
    .expect("a deferred process beside a cycle loads");
    normalize_of(graph(&[
        ("a", &["b", "d"], false),
        ("b", &["a"], false),
        ("d", &[], true),
    ]))
    .expect("a cycle depending on a deferred leaf loads");
}
