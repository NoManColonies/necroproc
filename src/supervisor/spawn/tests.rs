//! The spawner's tests: the raise's screen edges, the layered
//! expansion's laws, the refusal shapes — the parent file's child
//! topic (the file law).

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use super::RaiseReason;
use super::raise;
use super::spawn_plan_with;
use crate::config::EnvMap;
use crate::entity::EnvLayers;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::spawn::SpawnError;

const NAME: &str = "testling";

fn instruction(cmd: &str, args: &[&str]) -> ProcessInstruction {
    ProcessInstruction {
        process: ProcessName::new(NAME),
        preset: PresetName::new("default"),
        summary: None,
        description: None,
        cmd: cmd.to_string(),
        args: args.iter().map(|arg| arg.to_string()).collect(),
        cwd: None,
        config_dir: PathBuf::new(),
        env: EnvLayers {
            process_env_file: None,
            process_env: Default::default(),
            preset_env_file: None,
            preset_env: Default::default(),
        },
        depends_on: Vec::new(),
        deferred: false,
        stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
        snapshot_file: None,
        pre_spawn: Vec::new(),
        postmortem: Vec::new(),
        before_init: Vec::new(),
        post_cleanup: Vec::new(),
        check: None,
        watchs: crate::entity::WatchLayers::default(),
    }
}

fn metadata() -> Arc<ProcessMetadata> {
    let mut presets = HashMap::new();
    presets.insert(
        PresetName::new("default"),
        instruction("/usr/bin/true", &[]),
    );
    Arc::new(ProcessMetadata::new(
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        1000,
    ))
}

/// Wait until the predicate holds or the deadline passes.
fn wait_for(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if predicate() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("predicate never held within 3s");
}

#[test]
fn a_raised_attempt_feeds_the_separator_then_the_child_output() {
    let meta = metadata();
    let instruction = instruction("/bin/sh", &["-c", "echo born; sleep 0.3"]);
    let raised = raise(
        &ProcessName::new(NAME),
        &meta,
        &instruction,
        1,
        RaiseReason::Spawn,
        None,
    )
    .expect("the attempt rises");

    assert_eq!(
        raised.pid,
        raised.child.process_id().expect("pid"),
        "pid travels"
    );
    wait_for(|| {
        let text = meta.screen.lock().screen().contents();
        text.contains("spawn #1") && text.contains("born")
    });

    // The separator precedes the child's output on the screen.
    let text = meta.screen.lock().screen().contents();
    let separator = text.find("spawn #1").expect("separator on screen");
    let output = text.find("born").expect("child output on screen");
    assert!(separator < output, "separator marks the attempt's start");

    drop(raised);
}

#[test]
fn a_missing_cwd_is_a_working_dir_error_not_a_silent_home_spawn() {
    let meta = metadata();
    let mut instruction = instruction("/usr/bin/true", &[]);
    instruction.cwd = Some(PathBuf::from("/definitely/not/a/place"));
    let err = match raise(
        &ProcessName::new(NAME),
        &meta,
        &instruction,
        1,
        RaiseReason::Spawn,
        None,
    ) {
        Err(err) => err,
        Ok(_) => panic!("missing cwd must fail the attempt"),
    };
    assert!(
        matches!(err, crate::error::spawn::SpawnError::WorkingDir { .. }),
        "{err:?}"
    );
    assert!(err.to_string().contains("/definitely/not/a/place"), "{err}");
    let text = meta.screen.lock().screen().contents();
    assert!(
        text.contains("spawn #1 (spawn) failed (") && text.contains("/definitely/not/a/place"),
        "a missing-cwd refusal speaks on screen: {text:?}"
    );
}

#[test]
fn an_existing_cwd_is_honored_by_the_child() {
    let meta = metadata();
    // Physical path: /bin/pwd prints through symlinks, and on macOS
    // `std::env::temp_dir` sits under the /var → /private/var one.
    let tmp = std::env::temp_dir()
        .canonicalize()
        .expect("temp dir exists");
    let mut instruction = instruction("/bin/pwd", &[]);
    instruction.cwd = Some(tmp.clone());
    let raised = raise(
        &ProcessName::new(NAME),
        &meta,
        &instruction,
        1,
        RaiseReason::Spawn,
        None,
    )
    .expect("the attempt rises");
    wait_for(|| {
        meta.screen
            .lock()
            .screen()
            .contents()
            .contains(tmp.to_string_lossy().as_ref())
    });
    drop(raised);
}

#[test]
fn an_unreadable_env_file_fails_the_attempt() {
    let meta = metadata();
    let mut instruction = instruction("/usr/bin/true", &[]);
    instruction.env.process_env_file = Some(PathBuf::from("/definitely/not/an/env/file"));
    let err = match raise(
        &ProcessName::new(NAME),
        &meta,
        &instruction,
        1,
        RaiseReason::Spawn,
        None,
    ) {
        Err(err) => err,
        Ok(_) => panic!("missing env_file must fail the attempt"),
    };
    assert!(
        matches!(err, crate::error::spawn::SpawnError::EnvFile { .. }),
        "{err:?}"
    );
    let text = meta.screen.lock().screen().contents();
    assert!(
        text.contains("spawn #1 (spawn) failed (") && text.contains("/definitely/not/an/env/file"),
        "an unreadable env_file refusal speaks on screen: {text:?}"
    );
}

/// The reasons render as the separator's tokens (the roster, one
/// per raise family).
#[test]
fn reasons_render_as_the_separator_tokens() {
    assert_eq!(RaiseReason::Spawn.as_str(), "spawn");
    assert_eq!(RaiseReason::Respawn.as_str(), "respawn");
    assert_eq!(RaiseReason::ManualRestart.as_str(), "manual-restart");
    assert_eq!(RaiseReason::PresetSwap.as_str(), "preset-swap");
    assert_eq!(RaiseReason::Revive.as_str(), "revive");
    assert_eq!(RaiseReason::ConfigApply.as_str(), "config-apply");
    assert_eq!(RaiseReason::DepsRetry.as_str(), "deps-retry");
    assert_eq!(RaiseReason::FileChange.as_str(), "file-change");
}

#[test]
fn attempt_numbers_appear_in_the_separator() {
    let meta = metadata();
    let instruction = instruction("/usr/bin/true", &[]);
    let raised = raise(
        &ProcessName::new(NAME),
        &meta,
        &instruction,
        3,
        RaiseReason::Respawn,
        None,
    )
    .expect("the attempt rises");
    wait_for(|| meta.screen.lock().screen().contents().contains("spawn #3"));
    drop(raised);
}

// ---- the inline env expansion at the spawn boundary ----

fn daemon_env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// THE LAYERED EXPANSION: each layer joins
/// the agg in the child-env merge order, so the env a field sees is
/// the env the child receives. A preset's own env feeds its own
/// fields (`$RESPONSE_MSG` in a preset arg resolves from that
/// preset's env), each map
/// outranks the layers beneath it, and a process env FILE's
/// contents feed every later expansion.
#[test]
fn the_expansion_env_layers_in_merge_order_and_the_preset_env_feeds_its_own_fields() {
    let mut layered = instruction(
        "$NECRO9_RESPONSE/$NECRO9_ONLY_PRESET/$NECRO9_BOTH/$NECRO9_DAEMON",
        &[],
    );
    layered
        .env
        .process_env
        .set("NECRO9_RESPONSE", "from-process");
    layered.env.process_env.set("NECRO9_BOTH", "process");
    layered.env.preset_env.set("NECRO9_ONLY_PRESET", "preset");
    layered.env.preset_env.set("NECRO9_BOTH", "preset");
    let daemon = daemon_env(&[("NECRO9_BOTH", "daemon"), ("NECRO9_DAEMON", "daemon-own")]);
    let plan = spawn_plan_with(&layered, daemon, None).expect("the plan builds");
    assert_eq!(plan.cmd, "from-process/preset/preset/daemon-own");

    // THE PRESET-ONLY CASE: a variable defined ONLY in the preset
    // env resolves — the layered expansion's whole point.
    let mut preset_only = instruction("$NECRO9_PRESET_ONLY", &[]);
    preset_only
        .env
        .preset_env
        .set("NECRO9_PRESET_ONLY", "preset");
    let plan = spawn_plan_with(&preset_only, daemon_env(&[]), None).expect("the plan builds");
    assert_eq!(plan.cmd, "preset");
}

/// THE ENV MAP EXPANDS SEQUENTIALLY (the user's shell-mimic law):
/// each value expands against the agg as of its own position —
/// `DEF: "$ABC/456"` resolves against ABC's value, and a later
/// entry referencing DEF gets the EXPANDED one. The child env
/// carries the resolved strings.
#[test]
fn env_map_values_expand_sequentially_in_declaration_order() {
    let mut chain = instruction("$GHI", &[]);
    chain.env.process_env =
        EnvMap::from([("ABC", "123"), ("DEF", "$ABC/456"), ("GHI", "$DEF/789")]);
    let plan = spawn_plan_with(&chain, daemon_env(&[]), None).expect("the plan builds");
    assert_eq!(plan.cmd, "123/456/789");
    assert_eq!(
        plan.process_env,
        BTreeMap::from([
            ("ABC".to_string(), "123".to_string()),
            ("DEF".to_string(), "123/456".to_string()),
            ("GHI".to_string(), "123/456/789".to_string()),
        ]),
        "the child env carries the EXPANDED values"
    );

    // DECLARATION ORDER IS THE LAW: an entry referencing a key
    // defined LATER in the map refuses named — shell semantics,
    // no fixpoint.
    let mut forward = instruction("$A", &[]);
    forward.env.process_env = EnvMap::from([("Z", "$A/x"), ("A", "123")]);
    let err = spawn_plan_with(&forward, daemon_env(&[]), None).unwrap_err();
    match err {
        SpawnError::MissingVar { var, field, .. } => {
            assert_eq!(var, "A");
            assert_eq!(field, "env");
        }
        other => panic!("the forward reference refuses: {other:?}"),
    }
}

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
    raw.env.process_env_file = Some(PathBuf::from("app.env"));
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
    raw.env.process_env_file = Some(PathBuf::from("late.env"));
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
    raw.env.process_env_file = Some(PathBuf::from("app.env"));
    let plan =
        spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).expect("the plan builds");
    assert_eq!(plan.cmd, "file-loaded");

    // The file-only variable still cannot feed its own path: the
    // path expands BEFORE the contents merge.
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.env.process_env_file = Some(PathBuf::from("$NECRO9_FROM_FILE/other.env"));
    let err = spawn_plan_with(&raw, daemon_env(&[]), Some(dir.as_path())).unwrap_err();
    match err {
        SpawnError::MissingVar { var, .. } => assert_eq!(var, "NECRO9_FROM_FILE"),
        other => panic!("the file-only variable refuses its own path: {other:?}"),
    }
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The refusal names the variable, the field, and the pattern as
/// written, speaks the spawn-failed banner on the eager screen (never
/// leaving a silent blank pane beside `crashed — spawn failed`), and
/// leaves `last_death` untouched — nothing exec'd (no bare raise
/// separator).
#[test]
fn an_undefined_reference_refuses_the_attempt_with_the_variable_named() {
    let meta = metadata();
    let instruction = instruction("/bin/echo", &["--basedir", "$NECRO9_ABSENT/dir"]);
    let err = match raise(
        &ProcessName::new(NAME),
        &meta,
        &instruction,
        1,
        RaiseReason::Spawn,
        None,
    ) {
        Err(err) => err,
        Ok(_) => panic!("the undefined variable must refuse the attempt"),
    };
    let message = err.to_string();
    assert!(
        message.contains("NECRO9_ABSENT") && message.contains("not set"),
        "the variable is named: {message}"
    );
    assert!(message.contains("args"), "the field is named: {message}");
    let text = meta.screen.lock().screen().contents();
    assert!(
        text.contains("spawn #1 (spawn) failed (") && text.contains("NECRO9_ABSENT is not set"),
        "the refusal speaks its failure banner on screen: {text:?}"
    );
    assert!(
        !text.contains("spawn #1 (spawn) ───"),
        "nothing exec'd — no bare raise separator spoke: {text:?}"
    );
    assert!(
        meta.last_death.lock().is_none(),
        "a failed raise leaves LastDeath untouched"
    );
}

/// Per-element expansion: every arg resolves independently; a
/// literal arg passes through byte-for-byte.
#[test]
fn every_arg_expands_independently() {
    let mut instruction = instruction("/bin/echo", &["${NECRO9_BRACED}x", "literal", "$N"]);
    instruction.env.process_env.set("NECRO9_BRACED", "braced");
    instruction.env.process_env.set("N", "bare");
    let plan = spawn_plan_with(&instruction, daemon_env(&[]), None).expect("the plan builds");
    assert_eq!(plan.args, ["bracedx", "literal", "bare"]);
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
    raw.env.process_env_file = Some(PathBuf::from("conf.env"));
    raw.env.preset_env_file = Some(PathBuf::from("static.env"));

    // The path var rides the DAEMON env — the CWD's `$NECRO9_SUB`
    // proves it, expanding at the entry's layer position against the
    // agg as it stands there. Both env files are RELATIVE: each
    // anchors under the resolved cwd (`$NECRO9_SUB/rel` →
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
    raw.env.process_env_file = Some(PathBuf::from("./app.env"));
    let plan = spawn_plan_with(&raw, daemon_env(&[]), None).expect("the plan builds");
    assert_eq!(
        plan.process_file.get("FROM_APP").map(String::as_str),
        Some("the-app-one"),
        "the file under the declared cwd loaded — the decoy unheard"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE INHERITED BASE: an undeclared `cwd` anchors a relative env
/// file against the base handed in — the daemon's own directory at a
/// live raise — never the config dir. A base that cannot be had (the
/// daemon's directory vanished) fails the entry as `EnvFile`, never a
/// panic.
#[test]
fn an_undeclared_cwd_anchors_a_relative_env_file_against_the_inherited_base() {
    let config_dir =
        std::env::temp_dir().join(format!("necro118-inherit-cfg-{}", std::process::id()));
    let base = std::env::temp_dir().join(format!("necro118-inherit-base-{}", std::process::id()));
    std::fs::create_dir_all(&config_dir).expect("create the config dir");
    std::fs::create_dir_all(&base).expect("create the inherited base");
    std::fs::write(base.join("side.env"), "FROM_SIDE=the-base-one\n")
        .expect("write the env file under the base");
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = config_dir.clone(); // the file is NOT here
    raw.env.process_env_file = Some(PathBuf::from("./side.env"));
    let plan = spawn_plan_with(&raw, daemon_env(&[]), Some(&base)).expect("the plan builds");
    assert_eq!(
        plan.process_file.get("FROM_SIDE").map(String::as_str),
        Some("the-base-one"),
        "the base passed in anchored the relative file"
    );
    let err = spawn_plan_with(&raw, daemon_env(&[]), None).unwrap_err();
    assert!(matches!(err, SpawnError::EnvFile { .. }), "{err:?}");
    assert!(
        err.to_string().contains("working directory"),
        "the vanished base is named: {err}"
    );
    std::fs::remove_dir_all(&config_dir).expect("clean");
    std::fs::remove_dir_all(&base).expect("clean");
}

/// THE LAZY LAW: an ABSOLUTE env file never asks for the cwd — `cwd`
/// then expands LAST as today, free to name a variable the absolute
/// file itself defines. (120's eager walk inverts this pin; 118
/// lands it as written.)
#[test]
fn an_absolute_env_file_never_asks_for_the_cwd() {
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
    raw.env.process_env_file = Some(feeder); // ABSOLUTE — never asks
    let plan = spawn_plan_with(&raw, daemon_env(&[]), None).expect("the plan builds");
    assert_eq!(
        plan.cwd,
        Some(dir.join("work-root/work")),
        "the cwd expanded LAST, fed by the absolute file"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CUTOFF: the same shape with a RELATIVE file — the cwd cannot
/// expand at the file's layer position (it names a variable only the
/// file itself defines), and the refusal is the cwd's own:
/// `MissingVar { field: "cwd", var: APP_DIR }` — what `cwd` would
/// raise a moment later were nothing to define it.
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
    raw.env.process_env_file = Some(PathBuf::from("./app.env")); // relative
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

/// THE PRESET LEVEL SEES THE PROCESS LAYERS: the preset's relative
/// env_file entry sits after the process file in the walk, so its
/// anchor cwd (`$FROM_FILE/x`) resolves from the process file's own
/// variable — the preset's file lands under that directory.
#[test]
fn a_preset_level_relative_env_file_sees_the_process_layers() {
    let dir = std::env::temp_dir().join(format!("necro118-preset-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("from-process/x")).expect("create the anchored dir");
    std::fs::write(
        dir.join("feeder.env"),
        format!("FROM_FILE={}\n", dir.join("from-process").display()),
    )
    .expect("write the absolute process feeder");
    std::fs::write(
        dir.join("from-process/x/preset.env"),
        "FROM_PRESET=landed\n",
    )
    .expect("write the anchored preset file");
    let mut raw = instruction("/bin/true", &[]);
    raw.config_dir = dir.clone();
    raw.cwd = Some(PathBuf::from("$FROM_FILE/x"));
    raw.env.process_env_file = Some(dir.join("feeder.env")); // absolute
    raw.env.preset_env_file = Some(PathBuf::from("./preset.env")); // relative
    let plan = spawn_plan_with(&raw, daemon_env(&[]), None).expect("the plan builds");
    assert_eq!(
        plan.preset_file.get("FROM_PRESET").map(String::as_str),
        Some("landed"),
        "the preset's entry anchored under the cwd the process file fed"
    );
    assert_eq!(
        plan.cwd,
        Some(dir.join("from-process/x")),
        "the cwd's own step lands the same directory"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

// ---- the birth gate's laws ----
// `before_init` speaks on the births (Spawn, Respawn) and on an
// apply/preset-swap whose array CHANGED against the birth capture —
// never on any other voice, never on an unchanged body. The capture
// itself is written at every raise (every raise is a new birth).

fn lifecycle_hook(script: &str) -> crate::entity::LifecycleHook {
    crate::entity::LifecycleHook {
        cmd: "/bin/sh".to_string(),
        args: vec![String::from("-c"), script.to_string()],
        ..Default::default()
    }
}

fn unique_marker(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "necro92-{tag}-{}-{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("the marker dir creates");
    dir.join("marker")
}

#[test]
fn the_birth_gate_predicate_speaks_the_births_the_swap_and_changed_applies() {
    let born = vec![lifecycle_hook("true")];
    let other = vec![lifecycle_hook("false")];
    // The two births speak whatever the arrays say — even identical.
    assert!(super::before_init_speaks(RaiseReason::Spawn, &born, &born));
    assert!(super::before_init_speaks(
        RaiseReason::Respawn,
        &born,
        &other
    ));
    // THE SWAP speaks ALWAYS — the era boundary: the same-preset
    // reject upstream means only a real change reaches the raise, and
    // the swap drive has already walked the retiring body's cleanup.
    assert!(super::before_init_speaks(
        RaiseReason::PresetSwap,
        &born,
        &born
    ));
    assert!(super::before_init_speaks(
        RaiseReason::PresetSwap,
        &other,
        &born
    ));
    // The apply speaks only on a difference.
    assert!(super::before_init_speaks(
        RaiseReason::ConfigApply,
        &other,
        &born
    ));
    assert!(
        !super::before_init_speaks(RaiseReason::ConfigApply, &born, &born),
        "an unchanged apply re-rises silent"
    );
    // Every other voice never speaks, whatever the arrays say.
    for reason in [
        RaiseReason::ManualRestart,
        RaiseReason::Revive,
        RaiseReason::DepsRetry,
        RaiseReason::FileChange,
    ] {
        assert!(
            !super::before_init_speaks(reason, &other, &born),
            "{reason:?} never re-speaks the init"
        );
    }
}

#[test]
fn a_spawn_birth_walks_before_init_and_the_marker_lands() {
    let meta = metadata();
    // The attempt's own claim: the gate's abort watch holds `Rising`,
    // exactly as the summon path writes it before the raise.
    meta.state.send_replace(State::Rising);
    let marker = unique_marker("spawn");
    let mut instruction = instruction("/bin/sh", &["-c", "sleep 0.3"]);
    instruction.before_init = vec![lifecycle_hook(&format!("touch {}", marker.display()))];
    let raised = raise(
        &ProcessName::new(NAME),
        &meta,
        &instruction,
        1,
        RaiseReason::Spawn,
        None,
    )
    .expect("the birth rises past its gate");
    wait_for(|| marker.exists());
    let text = meta.screen.lock().screen().contents();
    let init = text.find("before-init #1:").expect("the gate separator");
    let ok = text.find("before-init #1 ok").expect("the ok settle");
    let separator = text.find("spawn #1").expect("the raise separator");
    assert!(
        init < ok && ok < separator,
        "the gate speaks its liturgy BEFORE the raise separator: {text:?}"
    );
    drop(raised);
    std::fs::remove_dir_all(marker.parent().expect("dir")).expect("clean");
}

#[test]
fn a_failing_before_init_hook_crashes_the_birth_before_any_pty() {
    let meta = metadata();
    meta.state.send_replace(State::Rising);
    let mut instruction = instruction("/usr/bin/true", &[]);
    instruction.before_init = vec![lifecycle_hook("echo doomed; exit 7")];
    let err = match raise(
        &ProcessName::new(NAME),
        &meta,
        &instruction,
        1,
        RaiseReason::Spawn,
        None,
    ) {
        Err(err) => err,
        Ok(_) => panic!("the gate must refuse the birth"),
    };
    assert!(
        matches!(err, SpawnError::BeforeInit { .. }),
        "the hooks' own reason family: {err:?}"
    );
    // The walk precedes the pty: the raise separator never spoke.
    let text = meta.screen.lock().screen().contents();
    assert!(
        !text.contains("spawn #1"),
        "the gate crashes before the exec window opens: {text:?}"
    );
    assert!(
        text.contains("before-init #1 failed (exit 7)"),
        "the failure speaks its separator: {text:?}"
    );
}

#[test]
fn an_unchanged_apply_stays_silent_and_a_changed_one_speaks_again() {
    let meta = metadata();
    meta.state.send_replace(State::Rising);
    let birth_marker = unique_marker("birth");
    let changed_marker = unique_marker("changed");
    let birth_hooks = vec![lifecycle_hook(&format!("touch {}", birth_marker.display()))];

    // The birth: Spawn speaks and captures.
    let mut instruction = instruction("/bin/sh", &["-c", "sleep 0.2"]);
    instruction.before_init = birth_hooks.clone();
    let raised = raise(
        &ProcessName::new(NAME),
        &meta,
        &instruction,
        1,
        RaiseReason::Spawn,
        None,
    )
    .expect("the birth rises");
    wait_for(|| birth_marker.exists());
    drop(raised);

    // The UNCHANGED apply: the same array re-rises silent — no second
    // speech, no changed marker (the identical hook would have
    // touched the birth path again, and a second before-init
    // separator would prove the re-speak).
    let raised = raise(
        &ProcessName::new(NAME),
        &meta,
        &instruction,
        2,
        RaiseReason::ConfigApply,
        None,
    )
    .expect("the unchanged apply re-rises");
    wait_for(|| {
        let text = meta.screen.lock().screen().contents();
        text.contains("spawn #2")
    });
    let text = meta.screen.lock().screen().contents();
    assert_eq!(
        text.matches("before-init #1:").count(),
        1,
        "an unchanged body never re-speaks its init: {text:?}"
    );
    drop(raised);

    // The CHANGED apply: the new array speaks its own frame.
    instruction.before_init = vec![lifecycle_hook(&format!(
        "touch {}",
        changed_marker.display()
    ))];
    let raised = raise(
        &ProcessName::new(NAME),
        &meta,
        &instruction,
        3,
        RaiseReason::ConfigApply,
        None,
    )
    .expect("the changed apply re-rises");
    wait_for(|| changed_marker.exists());
    drop(raised);
    let text = meta.screen.lock().screen().contents();
    assert_eq!(
        text.matches("before-init #1:").count(),
        2,
        "a changed body speaks its init again: {text:?}"
    );
    for marker in [birth_marker, changed_marker] {
        std::fs::remove_dir_all(marker.parent().expect("dir")).expect("clean");
    }
}

/// An exec failure (after the raise separator opened the exec window)
/// also speaks its `spawn #N (<reason>) failed (<err>)` banner on
/// screen and keeps `LastDeath` untouched.
#[test]
fn an_exec_failure_speaks_the_spawn_failed_banner_on_screen() {
    let meta = metadata();
    let instruction = instruction("/definitely/not/an/executable/binary", &[]);
    let err = match raise(
        &ProcessName::new(NAME),
        &meta,
        &instruction,
        2,
        RaiseReason::ManualRestart,
        None,
    ) {
        Err(err) => err,
        Ok(_) => panic!("missing binary must fail exec"),
    };
    assert!(matches!(err, SpawnError::Exec { .. }), "{err:?}");
    let text = meta.screen.lock().screen().contents();
    assert!(
        text.contains("spawn #2 (manual-restart) ───"),
        "the raise separator opened the exec window: {text:?}"
    );
    assert!(
        text.contains("spawn #2 (manual-restart) failed (could not exec"),
        "the exec failure speaks its banner on screen: {text:?}"
    );
    assert!(
        meta.last_death.lock().is_none(),
        "a failed raise leaves LastDeath untouched"
    );
}

/// SHELL-FAITHFUL `PWD`: `cwd` expands FIRST against the daemon/layer
/// env (collapsing `..` lexically), then becomes `PWD` for `cmd`/`args`
/// — so an included process with `cwd: ../..` and `"$PWD"` in args
/// expands to the clean effective cwd even when the daemon env carries
/// no `PWD` at all.
#[test]
fn shell_faithful_pwd_tracks_effective_cwd_and_collapses_parent_segments() {
    let mut included = instruction("/bin/echo", &["--msg", "at \"$PWD\""]);
    included.config_dir = PathBuf::from("/repo/examples/configs");
    included.cwd = Some(PathBuf::from("../.."));
    // Empty daemon env — no `PWD` inherited from a shell.
    let plan = spawn_plan_with(&included, daemon_env(&[]), None).expect("the plan builds");
    assert_eq!(plan.cwd, Some(PathBuf::from("/repo")));
    assert_eq!(plan.args, ["--msg", "at \"/repo\""]);

    // `cwd` itself still expands against the daemon's `PWD`, then
    // updates `PWD` to the child's resolved directory for `cmd`/`args`.
    let mut chained = instruction("$PWD/bin/app", &["--dir=$PWD"]);
    chained.config_dir = PathBuf::from("/cfg");
    chained.cwd = Some(PathBuf::from("$PWD/sub/../work"));
    let plan =
        spawn_plan_with(&chained, daemon_env(&[("PWD", "/base")]), None).expect("the plan builds");
    assert_eq!(plan.cwd, Some(PathBuf::from("/base/work")));
    assert_eq!(plan.cmd, "/base/work/bin/app");
    assert_eq!(plan.args, ["--dir=/base/work"]);
}

/// The live child receives `PWD` equal to its clean effective `cwd`
/// (shell `cd` parity), and `daemon_env()` always seeds `PWD` when
/// absent.
#[test]
fn a_spawned_child_sees_pwd_matching_its_configured_cwd() {
    assert!(
        super::daemon_env()
            .get("PWD")
            .is_some_and(|v| !v.is_empty()),
        "daemon_env always carries a non-empty PWD"
    );

    let meta = metadata();
    let root = std::env::temp_dir()
        .canonicalize()
        .expect("temp dir exists")
        .join(format!("necro-pwd-live-{}", std::process::id()));
    let nested = root.join("examples").join("configs");
    std::fs::create_dir_all(&nested).expect("create nested dirs");

    let mut inst = instruction("/bin/sh", &["-c", "echo ARG=$1 ENV=$PWD", "--", "$PWD"]);
    inst.config_dir = nested;
    inst.cwd = Some(PathBuf::from("../.."));
    let raised = raise(
        &ProcessName::new(NAME),
        &meta,
        &inst,
        1,
        RaiseReason::Spawn,
        None,
    )
    .expect("the attempt rises");

    let expected = format!("ARG={} ENV={}", root.display(), root.display());
    wait_for(|| meta.screen.lock().screen().contents().contains(&expected));
    drop(raised);
    std::fs::remove_dir_all(&root).expect("clean temp dir");
}
