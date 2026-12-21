use super::*;

fn resolve(rows: &str) -> Result<ResolvedConfig, ConfigError> {
    normalize_of(yaml_serde::from_str(&format!("processes:\n{rows}")).unwrap())
}

#[test]
fn conflict_paths_include_both_selected_presets_and_shared_ancestors() {
    let yaml = "- {name: app, presets: [{name: dev, cmd: x}, {name: prod, cmd: x, depends_on: [db, cache]}]}
- {name: db, default_dep_preset: primary, presets: [{name: other, cmd: x}, {name: primary, cmd: x, depends_on: [disk]}]}
- {name: cache, cmd: x}
- {name: disk, cmd: x, conflict_with: [PEER]}";
    for peer in ["app", "db", "cache", "disk", "missing"] {
        let err = resolve(&yaml.replace("PEER", peer))
            .unwrap_err()
            .to_string();
        for needle in ["conflict_with", "disk (default)", peer] {
            assert!(err.contains(needle), "{err}");
        }
        if matches!(peer, "app" | "cache") {
            assert!(
                err.contains("app (prod) -> db (primary) -> disk (default)"),
                "{err}"
            );
        }
    }
    let forward = yaml.replace(", conflict_with: [PEER]", "").replace(
        "cmd: x, depends_on: [db",
        "cmd: x, conflict_with: [disk], depends_on: [db",
    );
    assert!(resolve(&forward).is_err());
}

#[test]
fn conflicts_never_merge_exclusive_presets_or_recurse_through_non_edges() {
    let yaml = "- {name: a, presets: [{name: first, cmd: x, depends_on: [b, c]}, {name: second, cmd: x, conflict_with: [b]}]}
- {name: b, cmd: x, depends_on: [d]}
- {name: c, cmd: x, depends_on: [d]}
- {name: d, cmd: x, depends_on: [a], conflict_with: [e]}
- {name: e, cmd: x, conflict_with: [d]}";
    resolve(yaml).unwrap();
    let err = resolve(&yaml.replace("conflict_with: [b]", "conflict_with: [ghost]"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("a (second)") && err.contains("ghost"), "{err}");
}
