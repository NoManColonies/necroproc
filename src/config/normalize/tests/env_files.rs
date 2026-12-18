//! The env-file gate at the normalize edge (118's anchor law): a
//! relative entry is existence-checked at LOAD only under a DECLARED,
//! `$`-free `cwd` — there, with the anchor teaching in the refusal's
//! words; undeclared (or `$VAR`-bearing, either field), the entry
//! rides RAW and unchecked, its absence surfacing at the raise. 119's
//! list: `optional` excuses a MISSING entry at the gate; a malformed
//! one fails whatever `optional` says.

use super::*;

/// THE ONE IO-TOLERATED UNIT TEST FAMILY: the env_file check is
/// real disk at the normalize edge, no seams. Arms:
/// - a declared `cwd: .` — the static path checked THERE (beside the
///   config, today's meaning), carried RAW into the instruction;
/// - a declared cwd and a missing file — the refusal names the
///   anchored path and carries the anchor teaching;
/// - an UNDECLARED cwd — carried raw and unchecked: a missing file
///   passes the load (the daemon's directory is not a config fact);
/// - a `$VAR`-bearing path — carried raw, as always;
/// - a `$VAR`-bearing cwd — the anchor unresolvable at load, the
///   entry rides unchecked;
/// - the quoted `"~"` — 117's taught home form: checked under the
///   home directory (the fake home proves the anchor).
#[test]
fn env_files_are_carried_raw_and_static_paths_are_still_checked_at_load() {
    let dir = std::env::temp_dir().join(format!("necroproc-normalize-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the fake config dir");
    std::fs::write(dir.join("common.env"), "SHARED=1\n").expect("write the env file");

    // THE DECLARED CWD: `.` anchors beside the config — checked there.
    let config = Config {
        processes: vec![Process {
            name: "redis".to_string(),
            cmd: Some("redis-server".to_string()),
            cwd: Some(PathBuf::from(".")),
            env_files: vec![crate::config::EnvFile::Path(PathBuf::from("./common.env"))],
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
    .expect("common.env exists beside the config");
    let instruction =
        &resolved.processes[&ProcessName::new("redis")].presets[&PresetName::new("default")];
    assert_eq!(
        instruction.env.process_env_files[0].path(),
        Path::new("./common.env"),
        "carried RAW — the spawn path anchors it fresh every attempt"
    );

    // THE REFUSAL, TAUGHT: a missing file under a declared cwd — the
    // anchored path named, the anchor teaching riding the words.
    let mut missing = shorthand("api", "node");
    missing.cwd = Some(PathBuf::from("."));
    missing.env_files = vec![crate::config::EnvFile::Path(PathBuf::from("./ghosts.env"))];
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
    let words = err.to_string();
    assert!(
        words.contains("ghosts.env"),
        "the anchored path named: {words}"
    );
    assert!(
        words.contains("a relative env file anchors against the process's `cwd`"),
        "the refusal teaches the anchor: {words}"
    );

    // THE UNDECLARED CWD: carried raw and UNCHECKED — a missing file
    // passes the load; its absence surfaces at the raise.
    let mut undeclared = shorthand("lone", "node");
    undeclared.env_files = vec![crate::config::EnvFile::Path(PathBuf::from(
        "./also-ghosts.env",
    ))];
    let config = Config {
        processes: vec![undeclared],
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
    .expect("no cwd declared: the load gate stays out of it");
    let instruction =
        &resolved.processes[&ProcessName::new("lone")].presets[&PresetName::new("default")];
    assert_eq!(
        instruction.env.process_env_files[0].path(),
        Path::new("./also-ghosts.env"),
        "the raw form rides to spawn time, unchecked at load"
    );

    // A `$VAR`-BEARING PATH: the variable may legitimately be unset for
    // THIS boot — normalize passes it through unchecked.
    let mut late = shorthand("worker", "worker");
    late.env_files = vec![crate::config::EnvFile::Path(PathBuf::from(
        "$NECRO9_CONF/late.env",
    ))];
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
        instruction.env.process_env_files[0].path(),
        Path::new("$NECRO9_CONF/late.env"),
        "the raw $VAR form rides to spawn time"
    );

    // A `$VAR`-BEARING CWD: the anchor itself unresolvable at load —
    // the entry rides unchecked the same way.
    let mut anchored = shorthand("drifter", "node");
    anchored.cwd = Some(PathBuf::from("$NECRO9_APP/work"));
    anchored.env_files = vec![crate::config::EnvFile::Path(PathBuf::from(
        "./also-ghosts.env",
    ))];
    let config = Config {
        processes: vec![anchored],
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
    .expect("a $VAR-bearing cwd skips the load check");
    let instruction =
        &resolved.processes[&ProcessName::new("drifter")].presets[&PresetName::new("default")];
    assert_eq!(
        instruction.env.process_env_files[0].path(),
        Path::new("./also-ghosts.env"),
        "the raw form rides, the anchor unknown at load"
    );

    // THE QUOTED TILDE: 117's taught home form is `$`-free — the
    // entry checks under the HOME the load was handed (the fake one
    // proves the anchor).
    let mut homeform = shorthand("homesigner", "node");
    homeform.cwd = Some(PathBuf::from("~"));
    homeform.env_files = vec![crate::config::EnvFile::Path(PathBuf::from(
        "./also-ghosts.env",
    ))];
    let config = Config {
        processes: vec![homeform],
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
    .expect_err("the home-anchored file does not exist");
    let words = err.to_string();
    assert!(
        words.contains(&format!("{HOME}/also-ghosts.env")),
        "the entry checked under the home directory: {words}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// THE OPTIONAL AT THE GATE: a missing OPTIONAL entry passes the
/// load (carried raw, re-judged at the raise), while a MALFORMED one
/// fails whatever `optional` says.
#[test]
fn the_gate_passes_a_missing_optional_entry_and_still_refuses_a_malformed_one() {
    let dir = std::env::temp_dir().join(format!("necro119-gate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the fake config dir");
    // The malformed file is PRESENT — its posture is irrelevant.
    std::fs::write(dir.join("broken.env"), "GOOD=1\nno equals here\n")
        .expect("write the broken file");

    // THE MISSING OPTIONAL: the load stands, the raw form riding.
    let mut absent = shorthand("lax", "node");
    absent.cwd = Some(PathBuf::from("."));
    absent.env_files = vec![crate::config::EnvFile::Spec {
        path: PathBuf::from("./ghosts.env"),
        optional: true,
        prefix: String::new(),
    }];
    let config = Config {
        processes: vec![absent],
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
    .expect("a missing optional entry excuses the load");
    let instruction =
        &resolved.processes[&ProcessName::new("lax")].presets[&PresetName::new("default")];
    assert_eq!(
        instruction.env.process_env_files[0].path(),
        Path::new("./ghosts.env"),
        "the raw form rides, its posture re-judged at the raise"
    );
    assert!(
        instruction.env.process_env_files[0].optional(),
        "the optional posture rides the entry"
    );

    // THE MALFORMED OPTIONAL: present but broken — the load refuses
    // whatever `optional` says.
    let mut broken = shorthand("hasty", "node");
    broken.cwd = Some(PathBuf::from("."));
    broken.env_files = vec![crate::config::EnvFile::Spec {
        path: PathBuf::from("./broken.env"),
        optional: true,
        prefix: String::new(),
    }];
    let config = Config {
        processes: vec![broken],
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
    .expect_err("a malformed file fails whatever optional says");
    assert!(matches!(err, ConfigError::EnvFile { .. }), "{err:?}");
    assert!(
        err.to_string().contains("line 2"),
        "the malformed line is named: {err}"
    );

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE REQUIRED ENTRY at the gate: a missing one fails the load
/// exactly as the old singular field did — the bare path form is one
/// REQUIRED item (the alias folds into the same shape before the
/// field is ever seen, serde's arm — pinned at the parse in
/// `config::env`'s tests).
#[test]
fn the_gate_still_refuses_a_missing_required_entry() {
    let dir = std::env::temp_dir().join(format!("necro119-required-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the fake config dir");

    let mut list = shorthand("stern", "node");
    list.cwd = Some(PathBuf::from("."));
    list.env_files = vec![crate::config::EnvFile::Path(PathBuf::from("./ghosts.env"))];
    let config = Config {
        processes: vec![list],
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
    .expect_err("a missing required entry fails the load");
    assert!(matches!(err, ConfigError::EnvFile { .. }), "{err:?}");
    assert!(
        err.to_string().contains("ghosts.env"),
        "the path named: {err}"
    );

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// RULE 4 (122) FALLEN at the gate: a top-level `env_files` beside
/// explicit presets PASSES the load — both spellings (the alias folds
/// into the list first — 119's) — and the list rides EVERY preset's
/// instruction (`EnvLayers.process_env_files`), its relative entries
/// anchored at the walk's second stroke (the declaring file's
/// directory) — the load check reading them THERE (the file beside
/// the config, a real temp dir: the check runs at the same anchor the
/// walk reads). The SHORTHAND'S OWN list stands.
#[test]
fn env_files_beside_explicit_presets_pass_at_load() {
    let dir = std::env::temp_dir().join(format!("necro122-beside-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the fake config dir");
    std::fs::write(dir.join("shared.env"), "SHARED=1\n").expect("write the env file");

    // THE LIST, beside presets — the load carries it into every
    // preset's instruction, RAW.
    let mut list = shorthand("split", "node");
    list.cmd = None;
    list.presets = vec![preset("dev", "node-dev"), preset("prod", "node-prod")];
    list.env_files = vec![crate::config::EnvFile::Path(PathBuf::from("./shared.env"))];
    let resolved = normalize(
        Loaded {
            config: Config {
                processes: vec![list],
                ..Config::default()
            },
            dir: dir.clone(),
            composition: crate::config::compose::Composition::default(),
            deprecations: Vec::new(),
        },
        Path::new(HOME),
    )
    .expect("the list beside presets passes (122, rule 4 fallen)");
    let dev = &resolved.processes[&ProcessName::new("split")].presets[&PresetName::new("dev")];
    let prod = &resolved.processes[&ProcessName::new("split")].presets[&PresetName::new("prod")];
    assert_eq!(
        dev.env.process_env_files[0].path(),
        Path::new("./shared.env"),
        "the dev preset's instruction carries the process list RAW"
    );
    assert_eq!(
        prod.env.process_env_files.len(),
        1,
        "the prod preset's instruction carries the same list"
    );

    // THE ALIAS, beside presets — the same pass (the alias folds into
    // the list before the field is ever seen).
    let aliased = "processes:\n  - name: split\n    presets:\n      - name: dev\n        cmd: node-dev\n      - name: prod\n        cmd: node-prod\n    env_file: ./shared.env\n".to_string();
    let parsed: Config = yaml_serde::from_str(&aliased).expect("the alias parses");
    assert_eq!(
        parsed.processes[0].env_files.len(),
        1,
        "the alias folded into the list"
    );
    let resolved = normalize(
        Loaded {
            config: parsed,
            dir: dir.clone(),
            composition: crate::config::compose::Composition::default(),
            deprecations: Vec::new(),
        },
        Path::new(HOME),
    )
    .expect("the alias beside presets passes too — the same list");
    let dev = &resolved.processes[&ProcessName::new("split")].presets[&PresetName::new("dev")];
    assert_eq!(
        dev.env.process_env_files[0].path(),
        Path::new("./shared.env"),
        "the alias's folded list rides the instruction"
    );

    // THE SHORTHAND'S OWN list stands.
    let mut solo = shorthand("solo", "node");
    solo.env_files = vec![crate::config::EnvFile::Path(PathBuf::from("./shared.env"))];
    normalize(
        Loaded {
            config: Config {
                processes: vec![solo],
                ..Config::default()
            },
            dir: dir.clone(),
            composition: crate::config::compose::Composition::default(),
            deprecations: Vec::new(),
        },
        Path::new(HOME),
    )
    .expect("the shorthand's own list stands");

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE ANCHOR'S OWN LAW — the user's find on 122's tree: the
/// presets-shape process list is checked WHERE ITS WALK READS IT —
/// the declaring file's directory, never a preset's `cwd`. The old
/// check anchored the list at `preset.cwd`: it refused configs whose
/// spawn would succeed (the file beside the config, under a `cwd: ..`
/// preset) and passed those whose spawn would fail — validation
/// diverging from resolution. Arms:
/// - a preset declaring `cwd: sub`, the file BESIDE the config
///   (missing under `sub/`) — the load PASSES, the same file the walk
///   opens the list with;
/// - the file only under `sub/`, missing beside the config — the load
///   REFUSES, the config-dir path named and NO cwd clause (this list
///   anchors at no cwd — the teaching would lie).
#[test]
fn process_files_beside_presets_are_checked_where_the_walk_reads_them() {
    let dir = std::env::temp_dir().join(format!("necro122-anchor-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).expect("create the fake config dir");
    std::fs::write(dir.join("beside.env"), "BESIDE=1\n").expect("write the beside file");
    std::fs::write(dir.join("sub/under.env"), "UNDER=1\n").expect("write the under file");

    // `dev` declares the cwd; `prod` declares none — the mixed case
    // walks both anchors and both read the declaring dir.
    let presets_with_cwd = || -> Vec<Preset> {
        let mut dev = preset("dev", "node-dev");
        dev.cwd = Some(PathBuf::from("sub"));
        vec![dev, preset("prod", "node-prod")]
    };

    // THE PASS: the file beside the config is the walk's own read —
    // the preset's `cwd: sub` never moves this list's anchor.
    let mut list = shorthand("split", "node");
    list.cmd = None;
    list.presets = presets_with_cwd();
    list.env_files = vec![crate::config::EnvFile::Path(PathBuf::from("./beside.env"))];
    normalize(
        Loaded {
            config: Config {
                processes: vec![list],
                ..Config::default()
            },
            dir: dir.clone(),
            composition: crate::config::compose::Composition::default(),
            deprecations: Vec::new(),
        },
        Path::new(HOME),
    )
    .expect("the file beside the config is where the walk reads — the load passes");

    // THE REFUSAL: the file only under the preset's `cwd` stands
    // nowhere the walk reads — the config-dir path named, no cwd
    // clause.
    let mut list = shorthand("seeker", "node");
    list.cmd = None;
    list.presets = presets_with_cwd();
    list.env_files = vec![crate::config::EnvFile::Path(PathBuf::from("./under.env"))];
    let err = normalize(
        Loaded {
            config: Config {
                processes: vec![list],
                ..Config::default()
            },
            dir: dir.clone(),
            composition: crate::config::compose::Composition::default(),
            deprecations: Vec::new(),
        },
        Path::new(HOME),
    )
    .expect_err("the file is missing where the walk reads");
    let words = err.to_string();
    let anchored = dir.join("under.env").to_string_lossy().to_string();
    assert!(
        words.contains(&anchored),
        "the config-dir path named, not the cwd-anchored one: {words}"
    );
    assert!(
        !words.contains("anchors against the process's `cwd`"),
        "no cwd teaching — this list anchors at the declaring dir: {words}"
    );

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SILENT PASS, CLOSED (the same find's other face): beside
/// explicit presets with NO cwd anywhere, the old check had no anchor
/// and rode on — a missing required file sailed through `config
/// verify` only to fail every later spawn attempt. The declaring dir
/// is always config knowledge: the load refuses, the path named, no
/// cwd clause (nothing anchored at a cwd).
#[test]
fn process_files_beside_presets_are_checked_without_a_cwd_too() {
    let dir = std::env::temp_dir().join(format!("necro122-anchorless-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the fake config dir");

    let mut list = shorthand("ghost", "node");
    list.cmd = None;
    list.presets = vec![preset("dev", "node-dev"), preset("prod", "node-prod")];
    list.env_files = vec![crate::config::EnvFile::Path(PathBuf::from("./ghosts.env"))];
    let err = normalize(
        Loaded {
            config: Config {
                processes: vec![list],
                ..Config::default()
            },
            dir: dir.clone(),
            composition: crate::config::compose::Composition::default(),
            deprecations: Vec::new(),
        },
        Path::new(HOME),
    )
    .expect_err("the declaring dir is known — the missing file fails the load");
    let words = err.to_string();
    let anchored = dir.join("ghosts.env").to_string_lossy().to_string();
    assert!(
        words.contains(&anchored),
        "the config-dir path named: {words}"
    );
    assert!(
        !words.contains("anchors against the process's `cwd`"),
        "no cwd teaching: {words}"
    );

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SERVER LAYER'S GATE (122) — a STATIC entry is read at the
/// load: a missing REQUIRED entry fails (`EnvFile`, the anchored path
/// named — the root config's directory is always known, no `cwd`
/// question), a MALFORMED one fails whatever `optional` says.
#[test]
fn the_gate_reads_a_static_server_entry_at_load() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-server-gate-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("create the fake config dir");
    std::fs::write(dir.join("daemon.env"), "PORT=8080\n").expect("write the server env file");

    // THE PRESENT entry passes (checked at the root dir, the anchor
    // no cwd question).
    let config: Config = yaml_serde::from_str(
        "server:\n  socket: /tmp/s.sock\n  env_files: [./daemon.env]\nprocesses: []\n",
    )
    .expect("the section parses");
    let resolved = normalize(
        Loaded {
            config,
            dir: dir.clone(),
            composition: crate::config::compose::Composition::default(),
            deprecations: Vec::new(),
        },
        Path::new(HOME),
    )
    .expect("daemon.env exists beside the root config");
    assert_eq!(
        resolved
            .server
            .as_ref()
            .expect("the section rides")
            .env_files
            .len(),
        1,
        "the RAW list rides the resolved section"
    );

    // THE MISSING REQUIRED entry fails the load, the anchored path
    // named (the root dir — NOT any process's declaring dir).
    let config: Config = yaml_serde::from_str(
        "server:\n  socket: /tmp/s.sock\n  env_files: [./ghosts.env]\nprocesses: []\n",
    )
    .expect("the section parses");
    let err = normalize(
        Loaded {
            config,
            dir: dir.clone(),
            composition: crate::config::compose::Composition::default(),
            deprecations: Vec::new(),
        },
        Path::new(HOME),
    )
    .expect_err("ghosts.env does not exist beside the root config");
    assert!(matches!(err, ConfigError::EnvFile { .. }), "{err:?}");
    assert!(
        err.to_string().contains("ghosts.env"),
        "the path named: {err}"
    );

    // THE MALFORMED entry fails whatever `optional` says.
    std::fs::write(dir.join("broken.env"), "this is not KEY=VALUE\n{{{\n")
        .expect("write the broken file");
    let config: Config = yaml_serde::from_str(
        "server:\n  socket: /tmp/s.sock\n  env_files:\n    - path: ./broken.env\n      optional: true\nprocesses: []\n",
    )
    .expect("the section parses");
    let err = normalize(
        Loaded {
            config,
            dir: dir.clone(),
            composition: crate::config::compose::Composition::default(),
            deprecations: Vec::new(),
        },
        Path::new(HOME),
    )
    .expect_err("a malformed entry fails the load whatever optional says");
    assert!(matches!(err, ConfigError::EnvFile { .. }), "{err:?}");

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SERVER LAYER'S GATE (122) — the ONE excuse: an ABSENT OPTIONAL
/// entry passes the load (carried raw, the walks re-judge its
/// posture at every resolve).
#[test]
fn the_gate_passes_an_absent_optional_server_entry() {
    let config: Config = yaml_serde::from_str(
        "server:\n  socket: /tmp/s.sock\n  env_files:\n    - path: ./ghosts.env\n      optional: true\nprocesses: []\n",
    )
    .expect("the section parses");
    let resolved = normalize_of(config).expect("an absent optional entry passes the load");
    assert_eq!(
        resolved
            .server
            .as_ref()
            .expect("the section rides")
            .env_files
            .len(),
        1,
        "the RAW entry rides — the walks re-judge the posture"
    );
}
