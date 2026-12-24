//! The secrets field's load law (132): the placement routes (the
//! shorthand's carriage, each preset's own), the hooks' own lists
//! with the teardown's refusal, the field checks (empty, reserved) —
//! and the ruled silence: two references naming one env var stand.

use super::*;

fn secret(name: &str, env: &str) -> crate::entity::SecretRef {
    crate::entity::SecretRef {
        namespace: "default".into(),
        name: name.to_string(),
        env: env.to_string(),
    }
}

/// The placement routes: the shorthand's list IS the implicit default
/// preset's; each explicit preset's is its own (a swap swaps it); a
/// process-level list beside explicit presets is the conflict every
/// preset-owned field speaks.
#[test]
fn the_secrets_land_by_every_route() {
    // The shorthand route.
    let config = Config {
        processes: vec![Process {
            name: "redis".to_string(),
            cmd: Some("redis-server".to_string()),
            secrets: vec![secret("db-pass", "DB_PASS")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid shorthand");
    let node = &resolved.processes[&ProcessName::new("redis")];
    let values: Vec<_> = node.presets.values().collect();
    let [instruction] = values.as_slice() else {
        panic!("shorthand yields exactly one preset");
    };
    assert_eq!(
        instruction.secrets,
        vec![secret("db-pass", "DB_PASS")],
        "the shorthand carries the references into the implicit default preset"
    );

    // The explicit-preset route: each preset owns its list.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            presets: vec![
                Preset {
                    name: "development".to_string(),
                    cmd: "node".to_string(),
                    secrets: vec![secret("dev-pass", "DB_PASS")],
                    ..Preset::default()
                },
                preset("staging", "kubectl"),
            ],
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid presets");
    let node = &resolved.processes[&ProcessName::new("api")];
    assert_eq!(
        node.presets[&PresetName::new("development")].secrets,
        vec![secret("dev-pass", "DB_PASS")],
        "the preset's own list"
    );
    assert!(
        node.presets[&PresetName::new("staging")].secrets.is_empty(),
        "the other preset's list stays its own"
    );

    // The conflict.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            secrets: vec![secret("db-pass", "DB_PASS")],
            presets: vec![preset("production", "node")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("the shorthand conflict fires");
    assert!(
        matches!(err, crate::error::config::ConfigError::ShorthandConflict { ref field, .. } if field == &"secrets"),
        "secrets is a preset-owned field: {err:?}"
    );
}

/// THE HOOKS' OWN LISTS: a `pre_spawn` and a `before_init` hook each
/// carry theirs where they live; a teardown hook (`postmortem`,
/// `post_cleanup`) carrying any refuses the config — the list, the
/// hook's index and its cmd named.
#[test]
fn the_birth_walks_take_secrets_and_teardown_refuses_them() {
    // The birth walks take their own.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            cmd: Some("node".to_string()),
            pre_spawn: vec![crate::entity::HookScript {
                cmd: "feeder".to_string(),
                secrets: vec![secret("hook-pass", "HOOK_PASS")],
                ..crate::entity::HookScript::default()
            }],
            before_init: vec![crate::entity::LifecycleHook {
                cmd: "gate".to_string(),
                secrets: vec![secret("gate-pass", "GATE_PASS")],
                ..crate::entity::LifecycleHook::default()
            }],
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("the birth walks take their own");
    let node = &resolved.processes[&ProcessName::new("api")];
    let values: Vec<_> = node.presets.values().collect();
    let [instruction] = values.as_slice() else {
        panic!("shorthand yields exactly one preset");
    };
    assert_eq!(
        instruction.pre_spawn[0].secrets,
        vec![secret("hook-pass", "HOOK_PASS")],
        "the walk hook's own references ride"
    );
    assert_eq!(
        instruction.before_init[0].secrets,
        vec![secret("gate-pass", "GATE_PASS")],
        "the book-end hook's own references ride"
    );

    // Teardown refuses: postmortem.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            cmd: Some("node".to_string()),
            postmortem: vec![crate::entity::HookScript {
                cmd: "requiem".to_string(),
                secrets: vec![secret("hook-pass", "HOOK_PASS")],
                ..crate::entity::HookScript::default()
            }],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("the teardown refusal fires");
    assert!(
        matches!(err, crate::error::config::ConfigError::SecretRef { ref defect, .. }
            if defect.process.as_str() == "api"
                && defect.site.contains("postmortem hook #1 `requiem`")
                && defect.reason.contains("teardown hooks load no secrets")),
        "the verdict names the list and the hook: {err:?}"
    );

    // Teardown refuses: post_cleanup too.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            cmd: Some("node".to_string()),
            post_cleanup: vec![crate::entity::LifecycleHook {
                cmd: "sweep".to_string(),
                secrets: vec![secret("hook-pass", "HOOK_PASS")],
                ..crate::entity::LifecycleHook::default()
            }],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("the teardown refusal fires");
    assert!(
        matches!(err, crate::error::config::ConfigError::SecretRef { ref defect, .. }
            if defect.process.as_str() == "api"
                && defect.site.contains("post_cleanup hook #1 `sweep`")
                && defect.reason.contains("teardown hooks load no secrets")),
        "the verdict names the list and the hook: {err:?}"
    );
}

#[test]
fn restart_and_readiness_hooks_reject_secrets_in_shorthand_and_presets() {
    for phase in ["on_restart", "on_healthy"] {
        let hooks = format!(
            "{phase}: [{{cmd: first, secrets: []}}, {{cmd: second, secrets: [{{name: token, env: TOKEN}}]}}]"
        );
        for body in [
            format!("cmd: node, {hooks}"),
            format!("presets: [{{name: dev, cmd: node, {hooks}}}]"),
        ] {
            let yaml = format!("processes: [{{name: api, {body}}}]");
            let config = yaml_serde::from_str(&yaml).unwrap();
            let err = normalize_of(config).expect_err("hook secrets must fail at load");
            assert!(
                matches!(err, crate::error::config::ConfigError::SecretRef { ref defect, .. }
                if defect.process.as_str() == "api"
                    && defect.site.contains(&format!("{phase} hook #2 `second`"))
                    && defect.reason.contains("load no secrets")),
                "{err:?}"
            );
        }
    }
}

#[test]
fn namespace_defaults_at_load_and_refuses_empty() {
    let parse = |json| serde_json::from_str::<crate::entity::SecretRef>(json).unwrap();
    let omitted = parse(r#"{"name":"db","env":"KEY"}"#);
    assert_eq!(
        omitted,
        parse(r#"{"name":"db","env":"KEY","namespace":"default"}"#)
    );
    let config = Config {
        processes: vec![Process {
            name: "api".into(),
            cmd: Some("node".into()),
            secrets: vec![crate::entity::SecretRef {
                namespace: String::new(),
                ..omitted
            }],
            ..Process::default()
        }],
        ..Config::default()
    };
    assert!(
        normalize_of(config)
            .unwrap_err()
            .to_string()
            .contains("empty `namespace`")
    );
}

/// THE FIELD CHECKS: an empty `name` or `env` refuses — on the
/// preset's list and on a hook's (the site named in the verdict); a
/// reserved env (`PWD`, `DAEMON_PWD`, the `NECROPROC_*` facts)
/// refuses, the name spoken — the stroke would otherwise win the
/// daemon's facts silently.
#[test]
fn empty_and_reserved_fields_refuse() {
    // The preset list: empty name, then empty env.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            cmd: Some("node".to_string()),
            secrets: vec![secret("", "DB_PASS")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("the empty refusal fires");
    assert!(
        matches!(err, crate::error::config::ConfigError::SecretRef { ref defect, .. }
            if defect.site.is_empty() && defect.reason.contains("empty `name`")),
        "the verdict names the field: {err:?}"
    );

    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            cmd: Some("node".to_string()),
            secrets: vec![secret("db-pass", "")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("the empty refusal fires");
    assert!(
        matches!(err, crate::error::config::ConfigError::SecretRef { ref defect, .. }
            if defect.site.is_empty() && defect.reason.contains("empty `env`")),
        "the verdict names the field: {err:?}"
    );

    // A hook's list: the site words name the hook.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            cmd: Some("node".to_string()),
            pre_spawn: vec![crate::entity::HookScript {
                cmd: "feeder".to_string(),
                secrets: vec![secret("", "HOOK_PASS")],
                ..crate::entity::HookScript::default()
            }],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("the empty refusal fires");
    match err {
        crate::error::config::ConfigError::SecretRef { defect, .. } => {
            assert!(
                defect.site.contains("pre_spawn hook #1 `feeder`"),
                "the site words: {}",
                defect.site
            );
            assert!(
                defect.reason.contains("empty `name`"),
                "the reason words: {}",
                defect.reason
            );
        }
        err => panic!("the empty refusal fires: {err:?}"),
    }

    // The reserved names, one row each.
    for reserved in [
        "PWD",
        "DAEMON_PWD",
        "NECROPROC_PROCESS",
        "NECROPROC_ATTEMPT",
        "NECROPROC_DEATH_REASON",
    ] {
        let config = Config {
            processes: vec![Process {
                name: "api".to_string(),
                cmd: Some("node".to_string()),
                secrets: vec![secret("db-pass", reserved)],
                ..Process::default()
            }],
            ..Config::default()
        };
        let err = normalize_of(config).expect_err("the reserved refusal fires");
        assert!(
            matches!(err, crate::error::config::ConfigError::SecretRef { ref defect, .. }
                if defect.reason.contains(&format!("reserved env `{reserved}`"))),
            "the reserved env {reserved} refuses, named: {err:?}"
        );
    }
}

/// THE RULED SILENCE: two references at one site naming one env var
/// stand — the later wins at the stroke, no warning, no refusal. A
/// literal, a file value or a hook bequest of the same name is the
/// stroke's business, never the load's.
#[test]
fn duplicate_env_names_stand() {
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            cmd: Some("node".to_string()),
            secrets: vec![secret("db-pass", "DB_PASS"), secret("api-token", "DB_PASS")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("duplicates stand");
    let node = &resolved.processes[&ProcessName::new("api")];
    let values: Vec<_> = node.presets.values().collect();
    let [instruction] = values.as_slice() else {
        panic!("shorthand yields exactly one preset");
    };
    assert_eq!(
        instruction.secrets.len(),
        2,
        "both references ride, the later winning at the stroke"
    );
}
