//! The env-resolving law's pins (120/121): the four walks in order —
//! Law 1's shorthand, Law 3's preset, the hook layer (Law 2's seat is
//! the hooks' own tests), the cutoff — `$PWD` riding the cwd step
//! (Delta 2), and the chain's own variables (121): the opening's
//! `PWD`/`DAEMON_PWD`, the fallback that reads them. The parent
//! file's child topic (the file law).

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use super::*;

use crate::config::EnvFile;

/// LAW 1 — THE SHORTHAND WALK IN ORDER: the `cwd` expands FIRST
/// (against the daemon env alone), then the env_files entries load IN
/// ORDER (expand then load, one at a time — the second file's PATH
/// reads a variable the first file defined), then the env map
/// (sequential), then `cmd`, then `args`. ONE instruction, the whole
/// chain — the plan reads the chain's end.
#[test]
fn law_one_the_shorthand_walk_in_order() {
    let dir = std::env::temp_dir().join(format!("necro120-law1-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("app")).expect("create the app dir");
    std::fs::write(
        dir.join("app/one.env"),
        format!("FROM_ONE=first\nTWO_DIR={}\n", dir.join("app").display()),
    )
    .expect("write the first file");
    std::fs::write(dir.join("app/two.env"), "FROM_TWO=second\n").expect("write the second file");

    let mut raw = instruction("/bin/$B/z", &["$A"]);
    raw.config_dir = dir.clone();
    raw.cwd = Some(PathBuf::from("$ROOT/app")); // the daemon env's ROOT
    raw.env.process_env_files = vec![
        EnvFile::Path(PathBuf::from("./one.env")), // RELATIVE — anchored under the cwd
        EnvFile::Path(PathBuf::from("$TWO_DIR/two.env")), // the first file's variable
    ];
    raw.env.process_env.set("A", "$FROM_TWO/x");
    raw.env.process_env.set("B", "$A/y");

    let plan = spawn_plan_with(
        &raw,
        daemon_env(&[("ROOT", dir.to_string_lossy().as_ref())]),
        None,
    )
    .expect("the plan builds");

    // THE CHAIN'S END: the map's A read the second file's FROM_TWO,
    // B read A, cmd and args read B and A.
    assert_eq!(
        plan.cmd, "/bin/second/x/y/z",
        "cmd reads the chain: {}",
        plan.cmd
    );
    assert_eq!(plan.args, vec!["second/x"], "args read the chain");
    assert_eq!(
        plan.cwd,
        Some(dir.join("app")),
        "the cwd expanded FIRST, against the daemon env"
    );
    // BOTH files loaded where the walk says: the first anchored under
    // the resolved cwd, the second read the first's variable.
    assert_eq!(
        plan.process_file,
        BTreeMap::from([
            ("FROM_ONE".to_string(), "first".to_string()),
            (
                "TWO_DIR".to_string(),
                dir.join("app").to_string_lossy().into_owned()
            ),
            ("FROM_TWO".to_string(), "second".to_string()),
        ]),
        "both files loaded in order"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// LAW 3 — THE PRESET WALK IN ORDER: the process `env` map OPENS the
/// walk (the preset's `cwd` expands against it), the preset's
/// RELATIVE file anchors under the resolved cwd and feeds the
/// preset's map. The process FILE slot is empty and never walked.
#[test]
fn law_three_the_preset_walk_in_order() {
    let dir = std::env::temp_dir().join(format!("necro120-law3-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("p")).expect("create the preset dir");
    std::fs::write(dir.join("p/own.env"), "PRESET_FILE=yes\n").expect("write the preset file");

    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.implicit_default = false; // THE PRESET SHAPE
    raw.cwd = Some(PathBuf::from("$ROOT/p")); // the process map's ROOT
    raw.env
        .process_env
        .set("ROOT", dir.to_string_lossy().as_ref());
    raw.env.preset_env_files = vec![EnvFile::Path(PathBuf::from("./own.env"))];
    raw.env.preset_env.set("FROM_MAP", "$PRESET_FILE/landed");
    let plan = spawn_plan_with(&raw, daemon_env(&[]), None).expect("the plan builds");

    assert_eq!(
        plan.cwd,
        Some(dir.join("p")),
        "the cwd read the process map"
    );
    assert!(
        plan.process_file.is_empty(),
        "the process file slot is empty and unwalked"
    );
    assert_eq!(
        plan.preset_file.get("PRESET_FILE").map(String::as_str),
        Some("yes"),
        "the preset's relative file anchored under the resolved cwd"
    );
    assert_eq!(
        plan.preset_env.get("FROM_MAP").map(String::as_str),
        Some("yes/landed"),
        "the preset's map read its own file"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CUTOFF — a `cwd` naming a variable its OWN layers define
/// refuses, the variable named: under the shorthand the feeder is the
/// process `env` map or the process env FILE (the daemon env alone is
/// there when the step runs); under the preset shape the feeder is
/// the preset's own map.
#[test]
fn the_cutoff_a_cwd_names_nothing_its_own_layers_define() {
    let dir = std::env::temp_dir().join(format!("necro120-cutoff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    std::fs::write(dir.join("app.env"), "APP_DIR=from-the-file\n").expect("write the env file");

    // ARM 1 — the shorthand, the feeder in the process `env` map.
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.cwd = Some(PathBuf::from("$APP_DIR/work"));
    raw.env.process_env.set("APP_DIR", "from-the-map");
    let err = spawn_plan_with(&raw, daemon_env(&[]), None).unwrap_err();
    match err {
        SpawnError::MissingVar { field, var, .. } => {
            assert_eq!(field, "cwd");
            assert_eq!(var, "APP_DIR");
        }
        other => panic!("the map-fed cwd refuses: {other:?}"),
    }

    // ARM 2 — the shorthand, the feeder in the process env FILE.
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.cwd = Some(PathBuf::from("$APP_DIR/work"));
    raw.env
        .process_env_files
        .push(EnvFile::Path(PathBuf::from("./app.env")));
    let err = spawn_plan_with(&raw, daemon_env(&[]), None).unwrap_err();
    match err {
        SpawnError::MissingVar { field, var, .. } => {
            assert_eq!(field, "cwd");
            assert_eq!(var, "APP_DIR");
        }
        other => panic!("the file-fed cwd refuses: {other:?}"),
    }

    // ARM 3 — the preset shape, the feeder in the preset's own map.
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.implicit_default = false;
    raw.cwd = Some(PathBuf::from("$APP_DIR/work"));
    raw.env.preset_env.set("APP_DIR", "from-the-preset");
    let err = spawn_plan_with(&raw, daemon_env(&[]), None).unwrap_err();
    match err {
        SpawnError::MissingVar { field, var, .. } => {
            assert_eq!(field, "cwd");
            assert_eq!(var, "APP_DIR");
        }
        other => panic!("the preset-fed cwd refuses: {other:?}"),
    }
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// DELTA 2 — `$PWD` RIDES THE CWD STEP: the declared cwd rewrites
/// `PWD` before the layers load, so a file value's `$PWD`, a map
/// value's `$PWD`, and an arg's `$PWD` all read the child's own
/// directory — and the delivered child `PWD` is the same.
#[test]
fn pwd_follows_the_cwd_step() {
    let dir = std::env::temp_dir().join(format!("necro120-pwd-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("web")).expect("create the declared cwd");
    std::fs::write(dir.join("web/own.env"), "HERE=$PWD\n").expect("write the env file");

    let mut raw = instruction("/bin/true", &["$PWD/serve"]);
    raw.config_dir = dir.clone();
    raw.cwd = Some(PathBuf::from("./web"));
    raw.env.process_env_files = vec![EnvFile::Path(PathBuf::from("./own.env"))];
    raw.env.process_env.set("THERE", "$PWD/x");

    let plan =
        spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).expect("the plan builds");
    let web = dir.join("web");
    assert_eq!(plan.cwd, Some(web.clone()), "the declared cwd anchors");
    assert_eq!(
        plan.process_file.get("HERE").map(String::as_str),
        Some(web.to_string_lossy().as_ref()),
        "the file's `$PWD` read the child's directory"
    );
    assert_eq!(
        plan.process_env.get("THERE").map(String::as_str),
        Some(format!("{}/x", web.display()).as_str()),
        "the map's `$PWD` read the child's directory"
    );
    assert_eq!(
        plan.args,
        vec![format!("{}/serve", web.display())],
        "the arg's `$PWD` read the child's directory"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE OPENING (121, rule 2): `PWD` is set FIRST to the declaring
/// config FILE's directory — a cwd-less shorthand's effective cwd AND
/// its agg `PWD` are `<config_dir>`, an env file value's `$PWD` reads
/// it, and the base handed in carrying another `PWD` is OVERWRITTEN
/// (the opening owns the variable before any expansion — a shell's
/// stale export never survives).
#[test]
fn pwd_opens_at_the_declaring_config_s_directory() {
    let dir = std::env::temp_dir().join(format!("necro121-open-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the config dir");
    std::fs::write(dir.join("app.env"), "HERE=$PWD\n").expect("write the env file");

    let mut raw = instruction("/bin/true", &["$PWD/greet"]);
    raw.config_dir = dir.clone();
    raw.env.process_env_files = vec![EnvFile::Path(PathBuf::from("./app.env"))];
    raw.env.process_env.set("THERE", "$PWD/x");

    // The base handed in carries a shell's stale `PWD` — the opening
    // owns the variable.
    let plan = spawn_plan_with(
        &raw,
        daemon_env(&[("PWD", "/shell-said")]),
        Some(Path::new("/daemon-home")),
    )
    .expect("the plan builds");

    assert_eq!(
        plan.cwd,
        Some(dir.clone()),
        "the cwd-less shorthand runs at the config dir — never the daemon's, never the shell's"
    );
    assert_eq!(
        plan.process_file.get("HERE").map(String::as_str),
        Some(dir.to_string_lossy().as_ref()),
        "the file's `$PWD` read the opening, not the base's stale export"
    );
    assert_eq!(
        plan.process_env.get("THERE").map(String::as_str),
        Some(format!("{}/x", dir.display()).as_str()),
        "the map's `$PWD` read the opening too"
    );
    assert_eq!(
        plan.args,
        vec![format!("{}/greet", dir.display())],
        "the arg's `$PWD` read the opening"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `DAEMON_PWD` NAMES THE DAEMON'S OWN DIRECTORY (121, rule 3): the
/// real directory handed in, delivered beside `PWD`, untouched by a
/// declared `cwd`; a failed read of the daemon's directory injects
/// none — a field naming it refuses `MissingVar`, the standing law
/// for an absent variable.
#[test]
fn daemon_pwd_names_the_daemon_s_own_directory() {
    let dir = std::env::temp_dir().join(format!("necro121-dpwd-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("web")).expect("create the declared cwd");

    // Declared cwd: `DAEMON_PWD` stays the daemon's; the cwd rewrite
    // touches `PWD` alone.
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.cwd = Some(PathBuf::from("./web"));
    raw.env.process_env.set("FROM_DAEMON", "$DAEMON_PWD/heard");
    let plan = spawn_plan_with(&raw, daemon_env(&[]), Some(Path::new("/daemon-home")))
        .expect("the plan builds");
    assert_eq!(
        plan.cwd,
        Some(dir.join("web")),
        "the declared cwd is the child's directory"
    );
    assert_eq!(
        plan.process_env.get("FROM_DAEMON").map(String::as_str),
        Some("/daemon-home/heard"),
        "DAEMON_PWD stayed the daemon's own, beside the declared cwd"
    );

    // A failed read: no `DAEMON_PWD` — the naming field refuses,
    // the variable named.
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir;
    raw.env.process_env.set("FROM_DAEMON", "$DAEMON_PWD/heard");
    let err = spawn_plan_with(&raw, daemon_env(&[]), None).unwrap_err();
    match err {
        SpawnError::MissingVar { field, var, .. } => {
            assert_eq!(var, "DAEMON_PWD");
            assert_eq!(field, "env");
        }
        other => panic!("the absent DAEMON_PWD refuses: {other:?}"),
    }
}

/// A CWD-LESS PRESET RUNS WHERE `PWD` SAYS (121, rule 4, the preset
/// shape): the process map opens the walk, the preset declares no
/// `cwd` — the effective cwd is the `PWD` the chain holds (the
/// opening's, the config dir), and the preset's relative env-file
/// entry anchors there.
#[test]
fn a_cwdless_preset_runs_where_pwd_says() {
    let dir = std::env::temp_dir().join(format!("necro121-preset-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the config dir");
    std::fs::write(dir.join("own.env"), "PRESET_FILE=yes\n").expect("write the preset file");

    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.implicit_default = false; // THE PRESET SHAPE
    raw.env.preset_env_files = vec![EnvFile::Path(PathBuf::from("./own.env"))];
    let plan = spawn_plan_with(&raw, daemon_env(&[]), Some(Path::new("/daemon-home")))
        .expect("the plan builds");

    assert_eq!(
        plan.cwd,
        Some(dir.clone()),
        "the cwd-less preset's effective cwd is the opening's `PWD`"
    );
    assert_eq!(
        plan.preset_file.get("PRESET_FILE").map(String::as_str),
        Some("yes"),
        "the preset's relative entry anchored at the chain's `PWD`"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A DECLARED `cwd` IS ITS LAYER'S TRUTH (121, rule 4, arm a): beside
/// a map's own `PWD` write, the child's directory (and the delivered
/// `PWD`) stay the declared one's — the map's write feeds the later
/// expansions only.
#[test]
fn a_declared_cwd_is_its_layer_s_truth_over_a_pwd_write() {
    let dir = std::env::temp_dir().join(format!("necro121-truth-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("web")).expect("create the declared cwd");
    std::fs::create_dir_all(dir.join("elsewhere")).expect("create the map's directory");

    let mut raw = instruction("/bin/true", &["--at=$PWD"]);
    raw.config_dir = dir.clone();
    raw.cwd = Some(PathBuf::from("./web"));
    raw.env
        .process_env
        .set("PWD", dir.join("elsewhere").to_string_lossy().as_ref());

    let plan =
        spawn_plan_with(&raw, daemon_env(&[]), Some(Path::new("/daemon-home"))).expect("builds");
    assert_eq!(
        plan.cwd,
        Some(dir.join("web")),
        "the declared cwd rules the child's directory"
    );
    assert_eq!(
        plan.args,
        vec![format!("--at={}", dir.join("elsewhere").display())],
        "the map's `PWD` write fed the expansions only"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A LAYER'S OWN `PWD` WRITE IS THE FALLBACK CWD (121, rule 4, arm
/// b): no declared `cwd`, and the map naming an existing directory —
/// the child's directory is the map's, whoever wrote the variable:
/// the opening, an earlier cwd step, or the layer itself.
#[test]
fn a_layer_s_pwd_write_is_the_fallback_cwd() {
    let dir = std::env::temp_dir().join(format!("necro121-write-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("chosen")).expect("create the map's directory");

    let mut raw = instruction("/bin/true", &["$PWD/serve"]);
    raw.config_dir = dir.clone();
    raw.env
        .process_env
        .set("PWD", dir.join("chosen").to_string_lossy().as_ref());

    let plan =
        spawn_plan_with(&raw, daemon_env(&[]), Some(Path::new("/daemon-home"))).expect("builds");
    assert_eq!(
        plan.cwd,
        Some(dir.join("chosen")),
        "the map's `PWD` write moved the cwd-less layer's fallback"
    );
    assert_eq!(
        plan.args,
        vec![format!("{}/serve", dir.join("chosen").display())],
        "the arg's `$PWD` read the same write"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

// === THE SERVER LAYER (122): the base's new rung, the root-dir
// `PWD`, the walk's failures. ===

/// THE CELL'S TEST LOCK (122): the pins that install the daemon-wide
/// layer share one mutex — the cell is a process-global, and a
/// sibling's clear must never race an assert.
static SERVER_CELL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// THE SERVER LAYER OPENS THE WALK (122): the base handed in — the
/// inherited environment with the server layer folded — IS the
/// child's floor. The process layers read it: a shorthand's `cmd` and
/// map, a preset's process files and map, all expand against server
/// values; what the server layer names, the children receive.
#[test]
fn the_server_layer_opens_the_walk() {
    let dir = std::env::temp_dir().join(format!("necro122-opens-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the fixture dir");
    std::fs::write(dir.join("proc.env"), "FROM_FILE=yes\n").expect("write the process file");

    // THE SHORTHAND: `cmd` and the map read the server values.
    let mut raw = instruction("/bin/serve-$PORT", &["$LOG"]);
    raw.config_dir = dir.clone();
    raw.env.process_env.set("EXTRA", "$PORT/plus");
    let base = super::daemon_env(&[
        ("PORT", "4000"),      // the server layer's
        ("LOG", "quiet"),      // the server layer's
        ("SHELL", "/bin/zsh"), // the inherited survivor
    ]);
    let plan = spawn_plan_with(&raw, base, None).expect("the plan builds");
    assert_eq!(plan.cmd, "/bin/serve-4000", "cmd reads the server layer");
    assert_eq!(plan.args, vec!["quiet"], "args read the server layer");
    assert_eq!(
        plan.process_env.get("EXTRA").map(String::as_str),
        Some("4000/plus"),
        "the process map expands against the server layer"
    );

    // THE PRESET SHAPE: the process FILES load after the server layer
    // — a file value may reference a server value, and the map
    // follows the files.
    let mut preset = instruction("/bin/serve-$FROM_FILE", &[]);
    preset.implicit_default = false;
    preset.config_dir = dir.clone();
    preset.env.process_env_files = vec![EnvFile::Path(PathBuf::from("./proc.env"))];
    preset.env.process_env.set("JOINED", "$PORT-and-$FROM_FILE");
    let base = super::daemon_env(&[("PORT", "4000")]);
    let plan = spawn_plan_with(&preset, base, None).expect("the preset plan builds");
    assert_eq!(
        plan.cmd, "/bin/serve-yes",
        "the preset's cmd reads the process file's value over the server layer"
    );
    assert_eq!(
        plan.process_env.get("JOINED").map(String::as_str),
        Some("4000-and-yes"),
        "the map sees the server layer and the file together"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SERVER LAYER'S `PWD` IS THE ROOT CONFIG'S DIRECTORY (122): a
/// server value's `$PWD` reads the ROOT's directory — for a process
/// declared in an INCLUDED file too — while the process's own
/// `cwd: ./x` anchors at the DECLARING file's directory (the second
/// stroke's rewrite). The pure core resolves the layer; the walk
/// proves the two directories apart.
#[test]
fn the_server_pwd_is_the_root_config_s_directory() {
    let root = std::env::temp_dir().join(format!("necro122-root-{}", std::process::id()));
    let included = root.join("included");
    std::fs::create_dir_all(&included).expect("create the declaring dir");
    std::fs::create_dir_all(included.join("x")).expect("create the cwd dir");

    // The pure core: a server value's `$PWD` reads the ROOT dir.
    let layer = crate::config::ServerLayer {
        root_dir: root.clone(),
        env_files: Vec::new(),
        env: crate::config::EnvMap::from([("AT_ROOT", "$PWD/here")]),
    };
    let base = crate::config::resolve_server_layer(&layer, &super::daemon_env(&[]), None)
        .expect("the layer resolves");
    assert_eq!(
        base.get("AT_ROOT").map(String::as_str),
        Some(&*format!("{}/here", root.display())),
        "a server value's `$PWD` names the root config's directory"
    );

    // THE WALK: the declaring file is the INCLUDED dir — the process's
    // own `cwd: ./x` anchors THERE, never at the root the server
    // layer's `PWD` spoke.
    let mut raw = instruction("/bin/run", &[]);
    raw.implicit_default = false;
    raw.config_dir = included.clone();
    raw.cwd = Some(PathBuf::from("./x"));
    let plan = spawn_plan_with(&raw, base, None).expect("the plan builds");
    assert_eq!(
        plan.cwd,
        Some(included.join("x")),
        "the process's own `cwd` anchors at the declaring file's directory"
    );
    std::fs::remove_dir_all(&root).expect("clean the temp dir");
}

/// A MISSING REQUIRED SERVER ENTRY FAILS THE WALK, NAMED (122): the
/// base resolution refuses with the path spoken — the raise's
/// `spawn failed`, the ending's own ending, the watcher's warn all
/// sit on this one refusal.
#[test]
fn a_missing_required_server_entry_fails_the_walk_named() {
    let _cell = SERVER_CELL_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let layer = crate::config::ServerLayer {
        root_dir: PathBuf::from("/nonexistent-necro122"),
        env_files: vec![EnvFile::Path(PathBuf::from("./ghosts.env"))],
        env: crate::config::EnvMap::default(),
    };
    crate::config::install_server_layer(Some(layer));
    let err = crate::supervisor::spawn::daemon_env().expect_err("the missing entry fails the walk");
    match &err {
        SpawnError::EnvFile { path, .. } => {
            assert!(
                path.to_string_lossy().contains("ghosts.env"),
                "the path named: {err}"
            );
        }
        other => panic!("the env-file error speaks: {other:?}"),
    }
    crate::config::install_server_layer(None);
}

/// A MISSING OPTIONAL SERVER ENTRY IS SKIPPED (122): the walk goes on,
/// the base carrying neither the entry nor an error — 119's one
/// excuse, the server layer's own.
#[test]
fn a_missing_optional_server_entry_is_skipped() {
    let _cell = SERVER_CELL_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let layer = crate::config::ServerLayer {
        root_dir: PathBuf::from("/nonexistent-necro122"),
        env_files: vec![EnvFile::Spec {
            path: PathBuf::from("./ghosts.env"),
            optional: true,
            prefix: String::new(),
        }],
        env: crate::config::EnvMap::from([("PRESENT", "yes")]),
    };
    crate::config::install_server_layer(Some(layer));
    let base = crate::supervisor::spawn::daemon_env().expect("the optional miss is excused");
    assert_eq!(
        base.get("PRESENT").map(String::as_str),
        Some("yes"),
        "the walk went on to the map"
    );
    assert!(
        !base.contains_key("FROM_GHOST"),
        "the absent entry folded nothing"
    );
    crate::config::install_server_layer(None);
}
