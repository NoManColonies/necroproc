use super::*;

use std::path::PathBuf;
use std::time::Duration;

use crate::config::Config;
use crate::config::EnvMap;
use crate::config::Preset;
use crate::config::Process;
use crate::entity::DEFAULT_STOP_TIMEOUT;

mod deferred;
mod steps;

const CFG_DIR: &str = "/cfg";
const HOME: &str = "/home/tester";

/// A shorthand process: launcher fields only, implicit `default` preset.
fn shorthand(name: &str, cmd: &str) -> Process {
    Process {
        name: name.to_string(),
        cmd: Some(cmd.to_string()),
        ..Process::default()
    }
}

fn preset(name: &str, cmd: &str) -> Preset {
    Preset {
        name: name.to_string(),
        cmd: cmd.to_string(),
        ..Preset::default()
    }
}

fn normalize_of(config: Config) -> Result<ResolvedConfig, ConfigError> {
    normalize(
        Loaded {
            config,
            dir: PathBuf::from(CFG_DIR),
            composition: crate::config::compose::Composition::default(),
            deprecations: Vec::new(),
        },
        Path::new(HOME),
    )
}

#[test]
fn an_empty_config_normalizes_to_an_empty_grimoire() {
    let resolved = normalize_of(Config::default()).expect("empty config is valid");
    assert!(resolved.processes.is_empty());
    assert!(resolved.server.is_none());
}

#[test]
fn shorthand_expands_to_the_implicit_default_preset() {
    let config = Config {
        processes: vec![Process {
            name: "redis".to_string(),
            cmd: Some("redis-server".to_string()),
            args: vec!["--save".to_string(), "60".to_string()],
            env: EnvMap::from([("REDIS_ARGS", "--save 60")]),
            stop_timeout: Some(Duration::from_secs(9)),
            ..Process::default()
        }],
        ..Config::default()
    };

    let resolved = normalize_of(config).expect("valid shorthand");
    let node = &resolved.processes[&ProcessName::new("redis")];
    assert_eq!(node.default_pin_preset, PresetName::new("default"));
    assert_eq!(node.default_dep_preset, PresetName::new("default"));

    let values: Vec<_> = node.presets.values().collect();
    let [instruction] = values.as_slice() else {
        panic!("shorthand yields exactly one preset");
    };
    assert_eq!(instruction.preset, PresetName::new("default"));
    assert_eq!(instruction.cmd, "redis-server");
    assert_eq!(instruction.args, ["--save", "60"]);
    assert_eq!(
        instruction
            .env
            .process_env
            .get("REDIS_ARGS")
            .map(String::as_str),
        Some("--save 60")
    );
    assert_eq!(instruction.stop_timeout, Duration::from_secs(9));
}

/// The hook shorthand rides the same route as the check: the
/// process-level `pre_spawn` IS the implicit default preset's
/// liturgy; explicit presets carry their own; and a process-level
/// list beside explicit presets is the shorthand conflict.

#[test]
fn the_hooks_land_on_the_instruction_by_every_route() {
    let hooks = |marker: &str| {
        vec![crate::entity::HookScript {
            cmd: marker.to_string(),
            ..crate::entity::HookScript::default()
        }]
    };

    // The shorthand route: process-level hooks = the implicit
    // default preset's liturgy.
    let config = Config {
        processes: vec![Process {
            name: "redis".to_string(),
            cmd: Some("redis-server".to_string()),
            pre_spawn: hooks("shorthand-hook"),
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
        instruction.pre_spawn[0].cmd, "shorthand-hook",
        "the shorthand carries the hooks into the implicit default preset"
    );

    // The explicit-preset route: each preset carries its OWN list —
    // a preset swap swaps the liturgy.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            presets: vec![
                Preset {
                    name: "development".to_string(),
                    cmd: "node".to_string(),
                    pre_spawn: hooks("dev-hook"),
                    ..Preset::default()
                },
                Preset {
                    name: "staging".to_string(),
                    cmd: "kubectl".to_string(),
                    ..Preset::default()
                },
            ],
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid presets");
    let node = &resolved.processes[&ProcessName::new("api")];
    assert_eq!(
        node.presets[&PresetName::new("development")].pre_spawn[0].cmd,
        "dev-hook",
        "the preset's own liturgy"
    );
    assert!(
        node.presets[&PresetName::new("staging")]
            .pre_spawn
            .is_empty(),
        "the other preset's liturgy stays its own"
    );

    // The conflict: a process-level list beside explicit presets.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            pre_spawn: hooks("shorthand-hook"),
            presets: vec![preset("production", "node")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("the shorthand conflict fires");
    assert!(
        matches!(err, crate::error::config::ConfigError::ShorthandConflict { ref field, .. } if field == &"pre_spawn"),
        "pre_spawn is a preset-owned field: {err:?}"
    );
}

/// The postmortem hooks inherit the SAME placement law
/// — the process-level list is the implicit default preset's
/// liturgy; explicit presets carry their own (a swap swaps it);
/// a process-level list beside explicit presets is the conflict.

#[test]
fn the_postmortem_hooks_land_by_every_route() {
    let hooks = |marker: &str| {
        vec![crate::entity::HookScript {
            cmd: marker.to_string(),
            ..crate::entity::HookScript::default()
        }]
    };

    // The shorthand route.
    let config = Config {
        processes: vec![Process {
            name: "redis".to_string(),
            cmd: Some("redis-server".to_string()),
            postmortem: hooks("shorthand-requiem"),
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
        instruction.postmortem[0].cmd, "shorthand-requiem",
        "the shorthand carries the hooks into the implicit default preset"
    );

    // The explicit-preset route: each preset owns its requiem.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            presets: vec![
                Preset {
                    name: "development".to_string(),
                    cmd: "node".to_string(),
                    postmortem: hooks("dev-requiem"),
                    ..Preset::default()
                },
                Preset {
                    name: "staging".to_string(),
                    cmd: "kubectl".to_string(),
                    ..Preset::default()
                },
            ],
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid presets");
    let node = &resolved.processes[&ProcessName::new("api")];
    assert_eq!(
        node.presets[&PresetName::new("development")].postmortem[0].cmd,
        "dev-requiem",
        "the preset's own liturgy"
    );
    assert!(
        node.presets[&PresetName::new("staging")]
            .postmortem
            .is_empty(),
        "the other preset's liturgy stays its own"
    );

    // The conflict.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            postmortem: hooks("shorthand-requiem"),
            presets: vec![preset("production", "node")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("the shorthand conflict fires");
    assert!(
        matches!(err, crate::error::config::ConfigError::ShorthandConflict { ref field, .. } if field == &"postmortem"),
        "postmortem is a preset-owned field: {err:?}"
    );
}

/// The BOOK-END hooks inherit the SAME placement law, both arrays:
/// the process-level list is the implicit default preset's liturgy;
/// explicit presets carry their own (a swap swaps them); a
/// process-level list beside explicit presets is the conflict.
#[test]
fn the_bookend_hooks_land_by_every_route() {
    let hooks = |marker: &str| {
        vec![crate::entity::LifecycleHook {
            cmd: marker.to_string(),
            ..crate::entity::LifecycleHook::default()
        }]
    };

    // The shorthand route: the process-level lists ARE the implicit
    // default preset's book-ends.
    let config = Config {
        processes: vec![Process {
            name: "redis".to_string(),
            cmd: Some("redis-server".to_string()),
            before_init: hooks("shorthand-gate"),
            post_cleanup: hooks("shorthand-sweep"),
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
        instruction.before_init[0].cmd, "shorthand-gate",
        "the gate's shorthand carries into the implicit default preset"
    );
    assert_eq!(
        instruction.post_cleanup[0].cmd, "shorthand-sweep",
        "the sweep's shorthand carries into the implicit default preset"
    );

    // The explicit-preset route: each preset owns its book-ends.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            presets: vec![
                Preset {
                    name: "development".to_string(),
                    cmd: "node".to_string(),
                    before_init: hooks("dev-gate"),
                    post_cleanup: hooks("dev-sweep"),
                    ..Preset::default()
                },
                Preset {
                    name: "staging".to_string(),
                    cmd: "kubectl".to_string(),
                    ..Preset::default()
                },
            ],
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid presets");
    let node = &resolved.processes[&ProcessName::new("api")];
    let development = &node.presets[&PresetName::new("development")];
    assert_eq!(development.before_init[0].cmd, "dev-gate");
    assert_eq!(development.post_cleanup[0].cmd, "dev-sweep");
    assert!(
        node.presets[&PresetName::new("staging")]
            .before_init
            .is_empty()
            && node.presets[&PresetName::new("staging")]
                .post_cleanup
                .is_empty(),
        "the other preset's book-ends stay its own"
    );

    // The conflict: either process-level list beside explicit presets.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            before_init: hooks("shorthand-gate"),
            presets: vec![preset("production", "node")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("the shorthand conflict fires");
    assert!(
        matches!(err, crate::error::config::ConfigError::ShorthandConflict { ref field, .. } if field == &"before_init"),
        "before_init is a preset-owned field: {err:?}"
    );
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            post_cleanup: hooks("shorthand-sweep"),
            presets: vec![preset("production", "node")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("the shorthand conflict fires");
    assert!(
        matches!(err, crate::error::config::ConfigError::ShorthandConflict { ref field, .. } if field == &"post_cleanup"),
        "post_cleanup is a preset-owned field: {err:?}"
    );
}

/// The check rides every mapping path: the preset's own field is
/// the instruction's gate predicate; the shorthand carries the
/// process-level one; and a process-level check beside explicit
/// presets is the same shorthand conflict every other
/// preset-owned field speaks.

#[test]
fn the_check_lands_on_the_instruction_by_every_route() {
    // Explicit preset route.
    let config = Config {
        processes: vec![Process {
            name: "postgres".to_string(),
            presets: vec![Preset {
                name: "default".to_string(),
                cmd: "postgres".to_string(),
                check: Some(crate::entity::Check::Log {
                    pattern: "database system is ready".to_string(),
                    timeout: None,
                }),
                ..Preset::default()
            }],
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid");
    let instruction =
        &resolved.processes[&ProcessName::new("postgres")].presets[&PresetName::new("default")];
    assert_eq!(
        instruction.check,
        Some(crate::entity::Check::Log {
            pattern: "database system is ready".to_string(),
            timeout: None,
        }),
        "the preset's check is the instruction's gate predicate"
    );

    // Shorthand route: the process-level check IS the implicit
    // default preset's.
    let mut config = Config {
        processes: vec![shorthand("redis", "redis-server")],
        ..Config::default()
    };
    config.processes[0].check = Some(crate::entity::Check::Log {
        pattern: "ready".to_string(),
        timeout: None,
    });
    let resolved = normalize_of(config).expect("valid shorthand");
    assert_eq!(
        resolved.processes[&ProcessName::new("redis")].presets[&PresetName::new("default")].check,
        Some(crate::entity::Check::Log {
            pattern: "ready".to_string(),
            timeout: None,
        }),
        "the shorthand carries the process-level check"
    );

    // The conflict: a process-level check beside explicit presets.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            check: Some(crate::entity::Check::Log {
                pattern: "x".to_string(),
                timeout: None,
            }),
            presets: vec![preset("production", "node")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("the shorthand conflict fires");
    assert!(
        matches!(err, crate::error::config::ConfigError::ShorthandConflict { ref field, .. } if field == &"check"),
        "{err:?}"
    );
}

/// The prose fields inherit the SAME placement law: the process-level
/// pair is the implicit default preset's prose (the shorthand route);
/// explicit presets carry their own; a process-level field beside
/// explicit presets is the conflict, the field named.
#[test]
fn the_prose_fields_land_by_every_route() {
    // The shorthand route: the process-level pair IS the implicit
    // default preset's prose.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            cmd: Some("node".to_string()),
            summary: Some("Short summary of the process.".to_string()),
            description: Some("Longer description.".to_string()),
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid shorthand");
    let node = &resolved.processes[&ProcessName::new("api")];
    let values: Vec<_> = node.presets.values().collect();
    let [instruction] = values.as_slice() else {
        panic!("shorthand yields exactly one preset");
    };
    assert_eq!(
        instruction.summary.as_deref(),
        Some("Short summary of the process."),
        "the shorthand carries the summary into the implicit default preset"
    );
    assert_eq!(
        instruction.description.as_deref(),
        Some("Longer description."),
        "the shorthand carries the description into the implicit default preset"
    );

    // The explicit-preset route: each preset owns its prose.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            presets: vec![
                Preset {
                    name: "development".to_string(),
                    cmd: "node".to_string(),
                    summary: Some("The dev variant.".to_string()),
                    ..Preset::default()
                },
                Preset {
                    name: "staging".to_string(),
                    cmd: "kubectl".to_string(),
                    description: Some("The staging variant.".to_string()),
                    ..Preset::default()
                },
            ],
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid presets");
    let node = &resolved.processes[&ProcessName::new("api")];
    assert_eq!(
        node.presets[&PresetName::new("development")]
            .summary
            .as_deref(),
        Some("The dev variant."),
        "the preset's own summary"
    );
    assert!(
        node.presets[&PresetName::new("development")]
            .description
            .is_none(),
        "an unset field stays absent"
    );
    assert_eq!(
        node.presets[&PresetName::new("staging")]
            .description
            .as_deref(),
        Some("The staging variant."),
        "the preset's own description"
    );
}

/// Each prose field names itself in the shorthand refusal — the same
/// law `cmd`/`depends_on` speak.
#[test]
fn the_prose_shorthand_conflicts_name_the_field() {
    for (expected, build) in [
        (
            "summary",
            (|p: &mut Process| p.summary = Some("prose".to_string())) as fn(&mut Process),
        ),
        (
            "description",
            (|p: &mut Process| p.description = Some("prose".to_string())) as fn(&mut Process),
        ),
    ] {
        let mut process = shorthand("api", "node");
        build(&mut process);
        process.presets = vec![preset("production", "node")];
        let config = Config {
            processes: vec![process],
            ..Config::default()
        };
        let err = normalize_of(config).expect_err("the shorthand conflict fires");
        assert!(
            matches!(err, crate::error::config::ConfigError::ShorthandConflict { ref field, .. } if field == &expected),
            "{expected} is a preset-owned field: {err:?}"
        );
        assert!(
            err.to_string().contains(expected),
            "{expected} named: {err}"
        );
    }
}

/// THE GATE'S OWN TRUTH: `implicit_default` follows the DECLARATION —
/// the absence of explicit presets — never the preset name. An
/// explicit preset named `default` is a legal declaration and must not
/// fool the gate.
#[test]
fn implicit_default_follows_the_declaration_not_the_name() {
    // The shorthand route: one implicit preset, the gate stands.
    let config = Config {
        processes: vec![shorthand("redis", "redis-server")],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid shorthand");
    assert!(
        resolved.processes[&ProcessName::new("redis")].implicit_default,
        "the shorthand process IS implicit-default"
    );

    // Explicit presets (none named `default`): the gate is down.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            presets: vec![preset("production", "node")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid presets");
    assert!(
        !resolved.processes[&ProcessName::new("api")].implicit_default,
        "explicit presets bring the gate down"
    );

    // THE FOOL'S TRAP: an explicit preset NAMED `default` is still an
    // explicit declaration — the gate stays down.
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            presets: vec![preset("default", "node")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("an explicit default-named preset is legal");
    let node = &resolved.processes[&ProcessName::new("api")];
    assert!(
        !node.implicit_default,
        "the name never fools the gate — only the declaration decides"
    );
    assert!(
        node.presets.contains_key(&PresetName::new("default")),
        "the explicit preset keeps its seat in the catalog"
    );
}

#[test]
fn an_unset_stop_timeout_takes_the_default() {
    let config = Config {
        processes: vec![shorthand("redis", "redis-server")],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("valid shorthand");
    let node = &resolved.processes[&ProcessName::new("redis")];
    assert_eq!(
        node.presets[&PresetName::new("default")].stop_timeout,
        DEFAULT_STOP_TIMEOUT
    );
}

#[test]
fn defaults_resolve_explicit_first_then_first_in_declaration_order() {
    let mut process = Process {
        name: "api".to_string(),
        presets: vec![preset("production", "node"), preset("debug", "node")],
        ..Process::default()
    };

    // Both unset ⇒ first in declaration order.
    let resolved = normalize_of(Config {
        processes: vec![process.clone()],
        ..Config::default()
    })
    .expect("valid presets");
    let node = &resolved.processes[&ProcessName::new("api")];
    assert_eq!(node.default_pin_preset, PresetName::new("production"));
    assert_eq!(node.default_dep_preset, PresetName::new("production"));

    // Explicit references win.
    process.default_pin_preset = Some("debug".to_string());
    process.default_dep_preset = Some("debug".to_string());
    let resolved = normalize_of(Config {
        processes: vec![process],
        ..Config::default()
    })
    .expect("valid presets");
    let node = &resolved.processes[&ProcessName::new("api")];
    assert_eq!(node.default_pin_preset, PresetName::new("debug"));
    assert_eq!(node.default_dep_preset, PresetName::new("debug"));
}

#[test]
fn an_unknown_default_preset_reference_is_an_error() {
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            default_pin_preset: Some("production".to_string()),
            presets: vec![preset("debug", "node")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("references an undeclared preset");
    assert!(
        matches!(err, ConfigError::UnknownDefaultPreset { .. }),
        "{err:?}"
    );
    assert!(err.to_string().contains("default_pin_preset"), "{err}");
}

#[test]
fn launcher_shorthand_conflicts_with_explicit_presets() {
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            cmd: Some("node".to_string()),
            presets: vec![preset("only", "node")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("cmd alongside presets");
    assert!(
        matches!(err, ConfigError::ShorthandConflict { .. }),
        "{err:?}"
    );
    assert!(err.to_string().contains("`cmd`"), "{err}");
}

#[test]
fn env_layers_are_exempt_from_the_shorthand_conflict() {
    // env/env_file apply across every preset (the EnvLayers).
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            env: EnvMap::from([("SHARED", "1")]),
            presets: vec![preset("only", "node")],
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize_of(config).expect("env layers are allowed alongside presets");
    let instruction =
        &resolved.processes[&ProcessName::new("api")].presets[&PresetName::new("only")];
    assert_eq!(
        instruction
            .env
            .process_env
            .get("SHARED")
            .map(String::as_str),
        Some("1")
    );
}

#[test]
fn a_process_without_any_spawn_instruction_is_an_error() {
    let config = Config {
        processes: vec![Process {
            name: "ghost".to_string(),
            ..Process::default()
        }],
        ..Config::default()
    };
    let err = normalize_of(config).expect_err("nothing to raise");
    assert!(
        matches!(err, ConfigError::NoSpawnInstruction { .. }),
        "{err:?}"
    );
}

#[test]
fn launcher_paths_are_carried_raw_the_anchor_is_spawn_time() {
    let config = Config {
        processes: vec![Process {
            name: "api".to_string(),
            presets: vec![
                Preset {
                    name: "home".to_string(),
                    cmd: "node".to_string(),
                    cwd: Some(PathBuf::from("~/work/api")),
                    ..Preset::default()
                },
                Preset {
                    name: "rel".to_string(),
                    cmd: "node".to_string(),
                    cwd: Some(PathBuf::from("./apps/./api")),
                    ..Preset::default()
                },
                Preset {
                    name: "abs".to_string(),
                    cmd: "node".to_string(),
                    cwd: Some(PathBuf::from("/usr/share")),
                    ..Preset::default()
                },
            ],
            ..Process::default()
        }],
        ..Config::default()
    };

    let resolved = normalize_of(config).expect("valid paths");
    let node = &resolved.processes[&ProcessName::new("api")];
    // THE CONFIG'S VOCABULARY rides the instruction: paths carried
    // AS WRITTEN — tilde, relative, `$VAR` forms intact. The
    // expansion + anchoring happen at spawn time (`spawn_plan`):
    // the wire speaks this raw form too.
    assert_eq!(
        node.presets[&PresetName::new("home")].cwd,
        Some(PathBuf::from("~/work/api")),
        "~ form carried as written"
    );
    assert_eq!(
        node.presets[&PresetName::new("rel")].cwd,
        Some(PathBuf::from("./apps/./api")),
        "relative form carried as written"
    );
    assert_eq!(
        node.presets[&PresetName::new("abs")].cwd,
        Some(PathBuf::from("/usr/share")),
        "absolute form carried as written"
    );
}

#[test]
fn env_files_are_carried_raw_and_static_paths_are_still_checked_at_load() {
    // The one IO-tolerated unit test family: the env_file check is
    // real disk at the normalize edge, no seams.
    let dir = std::env::temp_dir().join(format!("necroproc-normalize-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the fake config dir");
    std::fs::write(dir.join("common.env"), "SHARED=1\n").expect("write the env file");

    let config = Config {
        processes: vec![Process {
            name: "redis".to_string(),
            cmd: Some("redis-server".to_string()),
            env_file: Some(PathBuf::from("./common.env")),
            ..Process::default()
        }],
        ..Config::default()
    };
    let resolved = normalize(
        Loaded {
            config,
            dir: dir.clone(),
            composition: crate::config::compose::Composition::default(),
            deprecations: Vec::new(),
        },
        Path::new(HOME),
    )
    .expect("common.env exists");
    let instruction =
        &resolved.processes[&ProcessName::new("redis")].presets[&PresetName::new("default")];
    assert_eq!(
        instruction.env.process_env_file.as_deref(),
        Some(Path::new("./common.env")),
        "carried RAW — the spawn path anchors it fresh every attempt"
    );

    // A `$VAR`-bearing path cannot be checked at load (the variable
    // may legitimately be unset for THIS boot) — normalize passes
    // it through unchecked; its failures land at spawn time, in
    // the attempt.
    let mut late = shorthand("worker", "worker");
    late.env_file = Some(PathBuf::from("$NECRO9_CONF/late.env"));
    let config = Config {
        processes: vec![late],
        ..Config::default()
    };
    let resolved = normalize(
        Loaded {
            config,
            dir: dir.clone(),
            composition: crate::config::compose::Composition::default(),
            deprecations: Vec::new(),
        },
        Path::new(HOME),
    )
    .expect("a $VAR-bearing path skips the load check");
    let instruction =
        &resolved.processes[&ProcessName::new("worker")].presets[&PresetName::new("default")];
    assert_eq!(
        instruction.env.process_env_file.as_deref(),
        Some(Path::new("$NECRO9_CONF/late.env")),
        "the raw $VAR form rides to spawn time"
    );

    let mut missing = shorthand("api", "node");
    missing.env_file = Some(PathBuf::from("./ghosts.env"));
    let config = Config {
        processes: vec![missing],
        ..Config::default()
    };
    let err = normalize(
        Loaded {
            config,
            dir: dir.clone(),
            composition: crate::config::compose::Composition::default(),
            deprecations: Vec::new(),
        },
        Path::new(HOME),
    )
    .expect_err("ghosts.env does not exist");
    assert!(matches!(err, ConfigError::EnvFile { .. }), "{err:?}");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_whole_grimoire_normalizes_end_to_end() {
    // The example graph: postgres and redis shorthand, api with presets
    // and defaults — no env_files, so the pass stays pure.
    let config = Config {
        server: Some(Server {
            rows: Some(24),
            ..Server::default()
        }),
        processes: vec![
            shorthand("postgres", "postgres"),
            shorthand("redis", "redis-server"),
            Process {
                name: "api".to_string(),
                default_pin_preset: Some("production".to_string()),
                default_dep_preset: Some("debug".to_string()),
                presets: vec![
                    Preset {
                        name: "production".to_string(),
                        cmd: "node".to_string(),
                        args: vec!["server.js".to_string()],
                        env: EnvMap::from([("PORT", "6666")]),
                        depends_on: vec!["postgres".to_string(), "redis".to_string()],
                        stop_timeout: Some(Duration::from_secs(5)),
                        ..Preset::default()
                    },
                    preset("debug", "node"),
                ],
                ..Process::default()
            },
        ],
        includes: Vec::new(),
        categories: Vec::new(),
        ui: None,
    };

    let resolved = normalize_of(config).expect("the plan's graph is valid");
    assert_eq!(resolved.processes.len(), 3);
    assert_eq!(resolved.server.as_ref().and_then(|s| s.rows), Some(24));

    let api = &resolved.processes[&ProcessName::new("api")];
    assert_eq!(api.default_pin_preset, PresetName::new("production"));
    assert_eq!(api.default_dep_preset, PresetName::new("debug"));

    let production = &api.presets[&PresetName::new("production")];
    assert_eq!(
        production.depends_on,
        [ProcessName::new("postgres"), ProcessName::new("redis")]
    );
    assert_eq!(production.stop_timeout, Duration::from_secs(5));
    assert_eq!(
        production.env.preset_env.get("PORT").map(String::as_str),
        Some("6666")
    );
}

#[test]
fn resolve_path_collapses_parent_and_current_segments_lexically() {
    let home = Path::new("/home/tester");
    assert_eq!(
        super::resolve_path(
            Path::new("../.."),
            Path::new("/repo/examples/configs"),
            home
        ),
        Path::new("/repo")
    );
    assert_eq!(
        super::resolve_path(Path::new("./apps/./api/../web"), Path::new("/cfg"), home),
        Path::new("/cfg/apps/web")
    );
    assert_eq!(
        super::resolve_path(Path::new("/a/b/../c"), Path::new("/cfg"), home),
        Path::new("/a/c")
    );
    assert_eq!(
        super::resolve_path(Path::new("/../.."), Path::new("/cfg"), home),
        Path::new("/")
    );
    assert_eq!(
        super::resolve_path(Path::new("~/work/../api"), Path::new("/cfg"), home),
        Path::new("/home/tester/api")
    );
    assert_eq!(
        super::resolve_path(Path::new("../rel"), Path::new(""), home),
        Path::new("../rel")
    );
    assert_eq!(
        super::resolve_path(Path::new("."), Path::new(""), home),
        Path::new(".")
    );
}
