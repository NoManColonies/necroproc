//! The env-file pins: the list's order law, the optional's one
//! excuse, and the anchor laws (118's, seated under 120's eager cwd
//! step) — the parent file's child topic (the file law).

use super::*;

use crate::config::EnvFile;

/// THE ENV FILE'S VALUES EXPAND TOO (the dotenvy replacement's
/// law): each line's value expands against the agg as of its own
/// position — the daemon env is the base and file lines chain —
/// while a reference to the SAME layer's env map refuses (the map
/// joins AFTER the file; no silent empties).
#[test]
fn env_file_values_expand_in_line_order_against_the_agg_so_far() {
    let dir = std::env::temp_dir().join(format!("necro9-fileseq-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(
        dir.join("app.env"),
        "LOGS=$NECRO9_HOME/logs\nBASE=123\nEXT=$BASE/456\n",
    )
    .expect("write the env file");

    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![EnvFile::Path(PathBuf::from("app.env"))];
    let daemon = daemon_env(&[("NECRO9_HOME", "/home/tester")]);
    let plan = spawn_plan_with(&raw, daemon, Some(dir.as_path())).expect("the plan builds");
    assert_eq!(
        plan.process_file,
        BTreeMap::from([
            ("LOGS".to_string(), "/home/tester/logs".to_string()),
            ("BASE".to_string(), "123".to_string()),
            ("EXT".to_string(), "123/456".to_string()),
        ]),
        "daemon-env refs resolve, file lines chain, the child gets expanded values"
    );

    // The same layer's env MAP joins AFTER the file: a file line
    // referencing a map var refuses NAMED — never dotenvy's silent
    // empty.
    std::fs::write(dir.join("late.env"), "X=$NECRO9_MAP_VAR/x\n")
        .expect("write the refusing env file");
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![EnvFile::Path(PathBuf::from("late.env"))];
    raw.env.process_env.set("NECRO9_MAP_VAR", "y");
    let err = spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).unwrap_err();
    match err {
        SpawnError::MissingVar { var, field, .. } => {
            assert_eq!(var, "NECRO9_MAP_VAR");
            assert_eq!(field, "env file");
        }
        other => panic!("the map-after-file reference refuses: {other:?}"),
    }
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A process env FILE's contents join the agg after their own path
/// expands — so they feed every LATER expansion (the launcher
/// fields, the preset layers) but could never feed their own path.
#[test]
fn a_file_s_contents_feed_the_launcher_fields_but_never_its_own_path() {
    let dir = std::env::temp_dir().join(format!("necro9-file-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(dir.join("app.env"), "NECRO9_FROM_FILE=file-loaded\n")
        .expect("write the env file");

    let mut raw = instruction("$NECRO9_FROM_FILE", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![EnvFile::Path(PathBuf::from("app.env"))];
    let plan =
        spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).expect("the plan builds");
    assert_eq!(plan.cmd, "file-loaded");

    // The file-only variable still cannot feed its own path: the
    // path expands BEFORE the contents merge.
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![EnvFile::Path(PathBuf::from("$NECRO9_FROM_FILE/other.env"))];
    let err = spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).unwrap_err();
    match err {
        SpawnError::MissingVar { var, .. } => assert_eq!(var, "NECRO9_FROM_FILE"),
        other => panic!("the file-only variable refuses its own path: {other:?}"),
    }
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// Paths anchor against the config dir AFTER expansion — a variable
/// may hold a relative path and the config-dir rule still spans it;
/// an already-absolute result passes through; a RELATIVE env file
/// anchors under the declared `cwd` (118's law — both entries land
/// under `sub/rel`).
#[test]
fn paths_anchor_after_expansion() {
    let dir = std::env::temp_dir().join(format!("necro9-anchor-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub/rel")).expect("create the temp dir");
    std::fs::write(dir.join("sub/rel/conf.env"), "PROCESS_FILE=yes\n")
        .expect("write the process env file");
    std::fs::write(dir.join("sub/rel/static.env"), "PRESET_FILE=yes\n")
        .expect("write the preset env file");
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.cwd = Some(PathBuf::from("$NECRO9_SUB/rel"));
    raw.env.process_env_files = vec![EnvFile::Path(PathBuf::from("conf.env"))];
    raw.env.preset_env_files = vec![EnvFile::Path(PathBuf::from("static.env"))];

    // The path var rides the DAEMON env — the CWD's `$NECRO9_SUB`
    // proves it: the cwd step opens the walk (120), expanding against
    // the daemon env alone, and both env files are RELATIVE, each
    // anchoring under the resolved cwd (`$NECRO9_SUB/rel` →
    // `<config>/sub/rel`).
    let plan =
        spawn_plan_with(&raw, daemon_env(&[("NECRO9_SUB", "sub")]), None).expect("the plan builds");
    assert_eq!(plan.cwd, Some(dir.join("sub/rel")));
    // The env-file paths resolved to REAL files: their contents
    // landed in the plan (the anchored path is internal — the
    // loaded map is the observable).
    assert_eq!(
        plan.process_file.get("PROCESS_FILE").map(String::as_str),
        Some("yes")
    );
    assert_eq!(
        plan.preset_file.get("PRESET_FILE").map(String::as_str),
        Some("yes")
    );

    // Tilde rides too: `~/…` anchors against the daemon's own home
    // at spawn time (no disk touch — the anchor is pure). The taught
    // home forms land where the warning says: the tilde ALONE is the
    // home directory, and `$HOME` rides the layered env.
    let mut tilde = instruction("/bin/true", &[]);
    tilde.cwd = Some(PathBuf::from("~/somewhere"));
    let plan = spawn_plan_with(&tilde, daemon_env(&[]), None).expect("the plan builds");
    let expected = crate::util::paths::home_dir().join("somewhere");
    assert_eq!(plan.cwd, Some(expected));
    let mut bare = instruction("/bin/true", &[]);
    bare.cwd = Some(PathBuf::from("~"));
    let plan = spawn_plan_with(&bare, daemon_env(&[]), None).expect("the plan builds");
    assert_eq!(plan.cwd, Some(crate::util::paths::home_dir()));
    let mut var = instruction("/bin/true", &[]);
    var.cwd = Some(PathBuf::from("$HOME"));
    let plan = spawn_plan_with(&var, daemon_env(&[("HOME", "/home/tester")]), None)
        .expect("the plan builds");
    assert_eq!(plan.cwd, Some(PathBuf::from("/home/tester")));
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE RELATIVE ENV FILE'S ANCHOR: it resolves against the directory
/// the process is spawned in — its declared `cwd` (here `./app`), a
/// decoy beside the config unheard.
#[test]
fn a_relative_env_file_anchors_against_the_declared_cwd() {
    let dir = std::env::temp_dir().join(format!("necro118-declared-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("app")).expect("create the app dir");
    std::fs::write(dir.join("app/app.env"), "FROM_APP=the-app-one\n")
        .expect("write the anchored env file");
    std::fs::write(dir.join("decoy.env"), "FROM_APP=the-decoy\n")
        .expect("write the decoy beside the config");
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.cwd = Some(PathBuf::from("./app"));
    raw.env.process_env_files = vec![EnvFile::Path(PathBuf::from("./app.env"))];
    let plan = spawn_plan_with(&raw, daemon_env(&[]), None).expect("the plan builds");
    assert_eq!(
        plan.process_file.get("FROM_APP").map(String::as_str),
        Some("the-app-one"),
        "the file under the declared cwd loaded — the decoy unheard"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DECLARING FILE'S DIRECTORY (121's inversion of 118's
/// inherited base): an undeclared `cwd` anchors a relative env file
/// at the config dir — the chain's opening `PWD`, never the daemon's
/// own. The directory handed in (the daemon's, the walk's
/// `DAEMON_PWD`) is a decoy unheard: the file beside the config
/// loads, and one existing ONLY under the daemon's directory is
/// not found — the walk fails the entry, the daemon's directory
/// never consulted.
#[test]
fn an_undeclared_cwd_anchors_a_relative_env_file_at_the_declaring_config_s_directory() {
    let config_dir =
        std::env::temp_dir().join(format!("necro118-inherit-cfg-{}", std::process::id()));
    let base = std::env::temp_dir().join(format!("necro118-inherit-base-{}", std::process::id()));
    std::fs::create_dir_all(&config_dir).expect("create the config dir");
    std::fs::create_dir_all(&base).expect("create the daemon's directory");
    std::fs::write(config_dir.join("side.env"), "FROM_SIDE=the-config-one\n")
        .expect("write the env file beside the config");

    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = config_dir.clone();
    raw.env
        .process_env_files
        .push(EnvFile::Path(PathBuf::from("./side.env")));
    let plan = spawn_plan_with(&raw, daemon_env(&[]), Some(&base)).expect("the plan builds");
    assert_eq!(
        plan.process_file.get("FROM_SIDE").map(String::as_str),
        Some("the-config-one"),
        "the opening's `PWD` — the config dir — anchored the relative file"
    );

    // The daemon's directory is unheard: a file existing ONLY there
    // is not found — the entry fails, the walk never looks there.
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = config_dir.clone(); // the file is NOT beside this config
    raw.env
        .process_env_files
        .push(EnvFile::Path(PathBuf::from("./decoy.env")));
    std::fs::write(base.join("decoy.env"), "FROM_DECOY=the-base-one\n")
        .expect("write the decoy under the daemon's directory");
    let err = spawn_plan_with(&raw, daemon_env(&[]), Some(&base)).unwrap_err();
    assert!(matches!(err, SpawnError::EnvFile { .. }), "{err:?}");
    std::fs::remove_dir_all(&config_dir).expect("clean");
    std::fs::remove_dir_all(&base).expect("clean");
}

/// THE INVERSION (120's eager walk): the cwd STEP opens the walk, so
/// an ABSOLUTE env file can no longer feed it — a `cwd` naming a
/// variable only the file defines refuses at the step itself,
/// `MissingVar { field: "cwd", var: APP_DIR }` — the cutoff. The
/// absolute path still never asks for the cwd (it anchors as
/// written); the cwd it once sheltered is simply gone.
#[test]
fn an_absolute_files_variable_cannot_feed_the_cwd_step() {
    let dir = std::env::temp_dir().join(format!("necro118-abs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let feeder = dir.join("feeder.env");
    std::fs::write(
        &feeder,
        format!("APP_DIR={}\n", dir.join("work-root").display()),
    )
    .expect("write the absolute feeder");
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.cwd = Some(PathBuf::from("$APP_DIR/work"));
    raw.env.process_env_files = vec![EnvFile::Path(feeder)]; // ABSOLUTE — but the step ran first
    let err = spawn_plan_with(&raw, daemon_env(&[]), None).unwrap_err();
    match err {
        SpawnError::MissingVar { field, var, .. } => {
            assert_eq!(field, "cwd");
            assert_eq!(var, "APP_DIR");
        }
        other => panic!("the cutoff refuses at the step: {other:?}"),
    }
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CUTOFF: a RELATIVE file under the same shape — the refusal is
/// the cwd STEP's own, fired before any file loads (the walk opens
/// with the step): `MissingVar { field: "cwd", var: APP_DIR }` —
/// what `cwd` would raise were nothing to define it.
#[test]
fn a_relative_env_file_under_a_cwd_its_own_layer_feeds_refuses_named() {
    let dir = std::env::temp_dir().join(format!("necro118-cutoff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(
        dir.join("app.env"),
        format!("APP_DIR={}\n", dir.join("fed").display()),
    )
    .expect("write the relative feeder");
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.cwd = Some(PathBuf::from("$APP_DIR/work"));
    raw.env.process_env_files = vec![EnvFile::Path(PathBuf::from("./app.env"))]; // relative
    let err = spawn_plan_with(&raw, daemon_env(&[]), None).unwrap_err();
    match err {
        SpawnError::MissingVar { field, var, .. } => {
            assert_eq!(field, "cwd");
            assert_eq!(var, "APP_DIR");
        }
        other => panic!("the cutoff refuses named: {other:?}"),
    }
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE PRESET LEVEL SEES THE PROCESS MAP (120's Law 3): no process
/// file stands beside presets (rule 4's refusal), so the preset's
/// relative env_files entry takes its feeder from the process `env`
/// MAP — the map opens the walk, the `cwd` expands against it, and
/// the preset's file anchors under that directory.
#[test]
fn a_preset_level_relative_env_file_sees_the_process_map() {
    let dir = std::env::temp_dir().join(format!("necro118-preset-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("from-process/x")).expect("create the anchored dir");
    std::fs::write(
        dir.join("from-process/x/preset.env"),
        "FROM_PRESET=landed\n",
    )
    .expect("write the anchored preset file");
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.implicit_default = false; // THE PRESET SHAPE
    raw.cwd = Some(PathBuf::from("$FROM_FILE/x"));
    raw.env.process_env.set(
        "FROM_FILE",
        dir.join("from-process").to_string_lossy().as_ref(),
    );
    raw.env.preset_env_files = vec![EnvFile::Path(PathBuf::from("./preset.env"))]; // relative
    let plan = spawn_plan_with(&raw, daemon_env(&[]), None).expect("the plan builds");
    assert_eq!(
        plan.preset_file.get("FROM_PRESET").map(String::as_str),
        Some("landed"),
        "the preset's entry anchored under the cwd the process map fed"
    );
    assert_eq!(
        plan.cwd,
        Some(dir.join("from-process/x")),
        "the cwd's own step lands the same directory"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

// ---- the list law (119) ----

/// THE LIST LOADS IN ORDER: two files, both defining one key and one
/// key each — the LATER file's value stands over the earlier's for
/// the shared key (the map's own law), and both singles land.
#[test]
fn the_list_loads_in_order_and_the_later_file_wins() {
    let dir = std::env::temp_dir().join(format!("necro119-order-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(dir.join("one.env"), "SHARED=from-one\nONLY_ONE=first\n")
        .expect("write the first file");
    std::fs::write(dir.join("two.env"), "SHARED=from-two\nONLY_TWO=second\n")
        .expect("write the second file");
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![
        EnvFile::Path(PathBuf::from("./one.env")),
        EnvFile::Path(PathBuf::from("./two.env")),
    ];
    let plan =
        spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).expect("the plan builds");
    assert_eq!(
        plan.process_file.get("SHARED").map(String::as_str),
        Some("from-two"),
        "the later file's value stands for the shared key"
    );
    assert_eq!(
        plan.process_file.get("ONLY_ONE").map(String::as_str),
        Some("first"),
        "the earlier file's own key landed"
    );
    assert_eq!(
        plan.process_file.get("ONLY_TWO").map(String::as_str),
        Some("second"),
        "the later file's own key landed"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE ONE EXCUSE: a missing OPTIONAL entry skips to the next entry
/// and the attempt stands — the next file loads, its keys landing.
#[test]
fn a_missing_optional_entry_is_skipped_and_the_attempt_stands() {
    let dir = std::env::temp_dir().join(format!("necro119-skip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(dir.join("real.env"), "FROM_REAL=loaded\n").expect("write the real file");
    let mut raw = instruction("$FROM_REAL", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![
        EnvFile::Spec {
            path: PathBuf::from("./ghosts.env"),
            optional: true,
            prefix: String::new(),
        },
        EnvFile::Path(PathBuf::from("./real.env")),
    ];
    let plan =
        spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).expect("the attempt stands");
    assert_eq!(plan.cmd, "loaded", "the next entry's file fed the fields");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A file PRESENT but MALFORMED fails the attempt even under
/// `optional: true` — the excuse is non-existence, nothing else.
#[test]
fn an_optional_malformed_file_fails_the_attempt() {
    let dir = std::env::temp_dir().join(format!("necro119-malformed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(dir.join("broken.env"), "GOOD=1\nthis line has no equals\n")
        .expect("write the broken file");
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![EnvFile::Spec {
        path: PathBuf::from("./broken.env"),
        optional: true,
        prefix: String::new(),
    }];
    let err = spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).unwrap_err();
    assert!(matches!(err, SpawnError::EnvFile { .. }), "{err:?}");
    assert!(
        err.to_string().contains("line 2"),
        "the malformed line is named: {err}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A file PRESENT but UNREADABLE fails the attempt even under
/// `optional: true` — a directory in the file's place is the pin's
/// unreadable shape; `NotFound` alone is the excuse.
#[test]
fn an_optional_unreadable_file_fails_the_attempt() {
    let dir = std::env::temp_dir().join(format!("necro119-unreadable-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("in-the-way")).expect("create the directory stand-in");
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![EnvFile::Spec {
        path: PathBuf::from("./in-the-way"),
        optional: true,
        prefix: String::new(),
    }];
    let err = spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).unwrap_err();
    assert!(matches!(err, SpawnError::EnvFile { .. }), "{err:?}");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE PREFIXED NAME IS THE NAME: a `prefix` entry renames at load —
/// every variable the file defines joins under prefix + its own name,
/// and under NO other. The prefixed form feeds every later expansion;
/// the raw name is nowhere.
#[test]
fn a_prefixed_file_defines_only_the_prefixed_names() {
    let dir = std::env::temp_dir().join(format!("necro133-prefix-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(dir.join("app.env"), "APP_NAME=necro\n").expect("write the env file");

    let mut raw = instruction("${P_APP_NAME}-bin", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![EnvFile::Spec {
        path: PathBuf::from("./app.env"),
        optional: false,
        prefix: String::from("P_"),
    }];
    let plan =
        spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).expect("the plan builds");
    assert_eq!(
        plan.process_file,
        BTreeMap::from([("P_APP_NAME".to_string(), "necro".to_string())]),
        "the prefixed name is the only name defined"
    );
    assert_eq!(
        plan.cmd, "necro-bin",
        "the prefixed form feeds later expansions"
    );

    // THE RAW NAME IS NOWHERE: a field referencing it refuses, the
    // variable named.
    let mut raw = instruction("$APP_NAME", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![EnvFile::Spec {
        path: PathBuf::from("./app.env"),
        optional: false,
        prefix: String::from("P_"),
    }];
    let err = spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).unwrap_err();
    match err {
        SpawnError::MissingVar { var, .. } => assert_eq!(var, "APP_NAME"),
        other => panic!("the raw name is never defined: {other:?}"),
    }
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CUTOFF LAW, SEEDED: a file line referencing a SIBLING's raw
/// name refuses — the raw name is never defined, so `$A` under `P_`
/// is as lost as any unset variable. `$P_A` (the prefixed form of an
/// earlier line) is the way.
#[test]
fn a_sibling_referencing_the_raw_name_refuses_named() {
    let dir = std::env::temp_dir().join(format!("necro133-cutoff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(dir.join("app.env"), "A=first\nB=$A/tail\n").expect("write the env file");

    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![EnvFile::Spec {
        path: PathBuf::from("./app.env"),
        optional: false,
        prefix: String::from("P_"),
    }];
    let err = spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).unwrap_err();
    match err {
        SpawnError::MissingVar { var, field, .. } => {
            assert_eq!(var, "A", "the RAW name refused — the prefixed one stands");
            assert_eq!(field, "env file");
        }
        other => panic!("the sibling's raw reference refuses: {other:?}"),
    }

    // THE PREFIXED FORM IS THE WAY: the sibling referencing `$P_A`
    // resolves, and the prefixed chain builds.
    std::fs::write(dir.join("chained.env"), "A=first\nB=$P_A/tail\n").expect("rewrite");
    let mut raw = instruction("${P_B}", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![EnvFile::Spec {
        path: PathBuf::from("./chained.env"),
        optional: false,
        prefix: String::from("P_"),
    }];
    let plan =
        spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).expect("the chain builds");
    assert_eq!(
        plan.process_file,
        BTreeMap::from([
            ("P_A".to_string(), "first".to_string()),
            ("P_B".to_string(), "first/tail".to_string()),
        ]),
        "the prefixed chain builds in line order"
    );
    assert_eq!(plan.cmd, "first/tail");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// TWO FILES OF ONE KEY UNDER TWO PREFIXES BOTH STAND: the rename is
/// per entry — the keys collide in the file, never in the map.
#[test]
fn two_files_of_one_key_under_two_prefixes_both_stand() {
    let dir = std::env::temp_dir().join(format!("necro133-pair-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(dir.join("one.env"), "K=from-one\n").expect("write the first file");
    std::fs::write(dir.join("two.env"), "K=from-two\n").expect("write the second file");

    let mut raw = instruction("${X_K}-${Y_K}", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![
        EnvFile::Spec {
            path: PathBuf::from("./one.env"),
            optional: false,
            prefix: String::from("X_"),
        },
        EnvFile::Spec {
            path: PathBuf::from("./two.env"),
            optional: false,
            prefix: String::from("Y_"),
        },
    ];
    let plan =
        spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).expect("the plan builds");
    assert_eq!(
        plan.process_file,
        BTreeMap::from([
            ("X_K".to_string(), "from-one".to_string()),
            ("Y_K".to_string(), "from-two".to_string()),
        ]),
        "both prefixed names stand — the keys never collide"
    );
    assert_eq!(plan.cmd, "from-one-from-two");

    // THE MAP AFTER THE FILES references the prefixed forms too —
    // the map expands against everything beneath it.
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![EnvFile::Spec {
        path: PathBuf::from("./one.env"),
        optional: false,
        prefix: String::from("X_"),
    }];
    raw.env.process_env.set("MAPPED", "${X_K}/tail");
    let plan =
        spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).expect("the plan builds");
    assert_eq!(
        plan.process_env.get("MAPPED").map(String::as_str),
        Some("from-one/tail"),
        "the map references the prefixed form"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A PREFIXED `PWD=` LINE TOUCHES NOTHING OF THE CHAIN'S: the rename
/// isolates the write — the chain's `PWD` (the cwd step's product)
/// stands, the prefixed name is just another variable.
#[test]
fn a_prefixed_pwd_line_never_touches_the_chain_s() {
    let dir = std::env::temp_dir().join(format!("necro133-pwd-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("real")).expect("create the real directory");
    std::fs::write(dir.join("pwd.env"), "PWD=/nowhere-at-all\n").expect("write the env file");

    let mut raw = instruction("/bin/true", &["--cwd-check"]);
    raw.config_dir = dir.clone();
    raw.cwd = Some(PathBuf::from("."));
    raw.env.process_env_files = vec![EnvFile::Spec {
        path: PathBuf::from("./pwd.env"),
        optional: false,
        prefix: String::from("P_"),
    }];
    let plan =
        spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).expect("the plan builds");
    assert_eq!(
        plan.process_file,
        BTreeMap::from([("P_PWD".to_string(), "/nowhere-at-all".to_string())]),
        "the prefixed name lands, just another variable"
    );
    assert_eq!(
        plan.cwd.as_deref(),
        Some(dir.as_path()),
        "the chain's own PWD (the cwd step's product) stands untouched"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
