//! The env-file gate at the normalize edge (118's anchor law): a
//! relative entry is existence-checked at LOAD only under a DECLARED,
//! `$`-free `cwd` — there, with the anchor teaching in the refusal's
//! words; undeclared (or `$VAR`-bearing, either field), the entry
//! rides RAW and unchecked, its absence surfacing at the raise.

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
    .expect("common.env exists beside the config");
    let instruction =
        &resolved.processes[&ProcessName::new("redis")].presets[&PresetName::new("default")];
    assert_eq!(
        instruction.env.process_env_file.as_deref(),
        Some(Path::new("./common.env")),
        "carried RAW — the spawn path anchors it fresh every attempt"
    );

    // THE REFUSAL, TAUGHT: a missing file under a declared cwd — the
    // anchored path named, the anchor teaching riding the words.
    let mut missing = shorthand("api", "node");
    missing.cwd = Some(PathBuf::from("."));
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
    undeclared.env_file = Some(PathBuf::from("./also-ghosts.env"));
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
        instruction.env.process_env_file.as_deref(),
        Some(Path::new("./also-ghosts.env")),
        "the raw form rides to spawn time, unchecked at load"
    );

    // A `$VAR`-BEARING PATH: the variable may legitimately be unset for
    // THIS boot — normalize passes it through unchecked.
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

    // A `$VAR`-BEARING CWD: the anchor itself unresolvable at load —
    // the entry rides unchecked the same way.
    let mut anchored = shorthand("drifter", "node");
    anchored.cwd = Some(PathBuf::from("$NECRO9_APP/work"));
    anchored.env_file = Some(PathBuf::from("./also-ghosts.env"));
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
        instruction.env.process_env_file.as_deref(),
        Some(Path::new("./also-ghosts.env")),
        "the raw form rides, the anchor unknown at load"
    );

    // THE QUOTED TILDE: 117's taught home form is `$`-free — the
    // entry checks under the HOME the load was handed (the fake one
    // proves the anchor).
    let mut homeform = shorthand("homesigner", "node");
    homeform.cwd = Some(PathBuf::from("~"));
    homeform.env_file = Some(PathBuf::from("./also-ghosts.env"));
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
