//! The spawner's tests: the raise's screen edges, the layered
//! expansion's laws, the refusal shapes — the env-file pins live in
//! the child [`env_files`] topic (the file law), the env-resolving
//! law's walk pins in the child [`law`] (120).

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use super::RaiseReason;
use super::filter_delivered_env;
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

mod env_files;
mod filters;
mod law;
mod strip;

const NAME: &str = "testling";

fn instruction(cmd: &str, args: &[&str]) -> ProcessInstruction {
    ProcessInstruction {
        process: ProcessName::new(NAME),
        preset: PresetName::new("default"),
        implicit_default: true,
        summary: None,
        description: None,
        cmd: cmd.to_string(),
        args: args.iter().map(|arg| arg.to_string()).collect(),
        cwd: None,
        // A REAL directory (121): the opening writes `PWD` from it,
        // so a cwd-less instruction's effective cwd — the chain's
        // fallback — must be a directory the raise's WorkingDir gate
        // accepts.
        config_dir: std::env::temp_dir()
            .canonicalize()
            .expect("the temp dir canonicalizes"),
        env: EnvLayers {
            process_env_files: Vec::new(),
            process_env: Default::default(),
            preset_env_files: Vec::new(),
            preset_env: Default::default(),
            process_env_whitelist: None,
            preset_env_whitelist: None,
            process_strip_env_prefixes: Vec::new(),
            preset_strip_env_prefixes: Vec::new(),
        },
        depends_on: Vec::new(),
        deferred: false,
        stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
        conflict_with: Vec::new(),
        clear_on_start: false,
        preserve_scrollback: false,
        snapshot_file: None,
        pre_spawn: Vec::new(),
        postmortem: Vec::new(),
        before_init: Vec::new(),
        post_cleanup: Vec::new(),
        on_restart: Vec::new(),
        on_healthy: Vec::new(),
        secrets: Vec::new(),
        check: None,
        seals: Vec::new(),
        watches: crate::entity::WatchLayers::default(),
    }
}

fn metadata() -> Arc<ProcessMetadata> {
    let mut presets = HashMap::new();
    presets.insert(
        PresetName::new("default"),
        instruction("/usr/bin/true", &[]),
    );
    Arc::new(ProcessMetadata::new(
        &ProcessName::new(NAME),
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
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
fn spawn_clear_is_one_message_and_preserves_saved_lines() {
    let meta = metadata();
    let mut body = instruction("/bin/true", &[]);
    let old = format!("saved-marker\r\n{}visible-marker", "line\r\n".repeat(25));
    assert!(meta.screen.feed(old.as_bytes().to_vec()));
    let (mut rx, _) = meta.screen.subscribe_and_snapshot();
    assert!(meta.screen.text().contains("visible-marker"));
    assert!(!meta.screen.text().contains("saved-marker"));
    body.clear_on_start = true;
    body.preset = PresetName::new("fresh");
    super::write_separator(&meta, &body, 2, RaiseReason::PresetSwap);
    assert_eq!(meta.screen.cursor(), (1, 0));
    let chunk = rx.try_recv().unwrap();
    let line = std::str::from_utf8(chunk.as_slice()).unwrap();
    assert!(line.starts_with("\x1b[22J\x1b[H\x1b[2m─── "));
    assert!(line.ends_with(" · [fresh] · spawn #2 (preset-swap) ───\x1b[0m\r\n"));
    assert!(rx.is_empty());
    let text = meta.screen.text();
    assert!(
        text.starts_with("─── ") && !text.contains("visible-marker"),
        "{text}"
    );
    let history = meta.screen.dump(true);
    for marker in ["saved-marker", "visible-marker", "spawn #2"] {
        assert_eq!(history.matches(marker).count(), 1, "{history:?}");
    }
    assert!(history.starts_with(&format!("{old}\r\n")), "{history:?}");
    assert!(history.ends_with(&meta.screen.dump(false)));

    body.clear_on_start = false;
    super::write_separator(&meta, &body, 3, RaiseReason::ManualRestart);
    assert!(meta.screen.text().contains("spawn #2"));
    assert!(rx.try_recv().unwrap().as_slice().starts_with(b"\x1b[2m"));
}

#[test]
fn spawn_clear_saves_only_written_rows() {
    let meta = metadata();
    let mut body = instruction("/bin/true", &[]);
    body.clear_on_start = true;
    super::write_separator(&meta, &body, 1, RaiseReason::Spawn);
    assert_eq!(meta.screen.dump(true), meta.screen.dump(false));

    assert!(meta.screen.feed(b"one\r\n\r\ntwo\r\n".to_vec()));
    super::write_separator(&meta, &body, 2, RaiseReason::ManualRestart);
    let viewport = meta.screen.dump(false);
    let history = meta.screen.dump(true);
    let saved = history.strip_suffix(&viewport).unwrap();
    assert!(saved.contains("spawn #1"));
    assert!(saved.ends_with("one\r\n\r\ntwo\r\n"), "{saved:?}");
    assert!(viewport.contains("spawn #2") && !viewport.contains("two"));
    assert_eq!(meta.screen.cursor(), (1, 0));
}

#[test]
fn a_raised_attempt_feeds_the_separator_then_the_child_output() {
    let _cell = crate::test_resources::server_sync();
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
        let text = meta.screen_text();
        text.contains("spawn #1") && text.contains("born")
    });

    // The separator precedes the child's output on the screen.
    let text = meta.screen_text();
    let separator = text.find("spawn #1").expect("separator on screen");
    let output = text.find("born").expect("child output on screen");
    assert!(separator < output, "separator marks the attempt's start");

    drop(raised);
}

#[test]
fn a_missing_cwd_is_a_working_dir_error_not_a_silent_home_spawn() {
    let _cell = crate::test_resources::server_sync();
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
    let text = meta.screen_text();
    assert!(
        text.contains("spawn #1 (spawn) failed (") && text.contains("/definitely/not/a/place"),
        "a missing-cwd refusal speaks on screen: {text:?}"
    );
}

#[test]
fn an_existing_cwd_is_honored_by_the_child() {
    let _cell = crate::test_resources::server_sync();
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
    wait_for(|| meta.screen_text().contains(tmp.to_string_lossy().as_ref()));
    drop(raised);
}

#[test]
fn an_unreadable_env_file_fails_the_attempt() {
    let _cell = crate::test_resources::server_sync();
    let meta = metadata();
    let mut instruction = instruction("/usr/bin/true", &[]);
    instruction.env.process_env_files = vec![crate::config::EnvFile::Path(PathBuf::from(
        "/definitely/not/an/env/file",
    ))];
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
    let text = meta.screen_text();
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
    let _cell = crate::test_resources::server_sync();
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
    wait_for(|| meta.screen_text().contains("spawn #3"));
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

/// The refusal names the variable, the field, and the pattern as
/// written, speaks the spawn-failed banner on the eager screen (never
/// leaving a silent blank pane beside `crashed — spawn failed`), and
/// leaves `last_death` untouched — nothing exec'd (no bare raise
/// separator).
#[test]
fn an_undefined_reference_refuses_the_attempt_with_the_variable_named() {
    let _cell = crate::test_resources::server_sync();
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
    let text = meta.screen_text();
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
    let _cell = crate::test_resources::server_sync();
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
    let text = meta.screen_text();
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
    let _cell = crate::test_resources::server_sync();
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
    let text = meta.screen_text();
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
    let _cell = crate::test_resources::server_sync();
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
        let text = meta.screen_text();
        text.contains("spawn #2")
    });
    let text = meta.screen_text();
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
    let text = meta.screen_text();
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
    let _cell = crate::test_resources::server_sync();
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
    let text = meta.screen_text();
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

/// THE CHAIN'S OPENING FEEDS THE CWD STEP (121): `PWD` opens at the
/// declaring config's directory — so a `cwd: ../..` collapses
/// lexically from THERE (the config-dir anchor), and `$DAEMON_PWD` in
/// a `cwd` names the daemon's own directory (the chain's second
/// variable, rule 3). The resolved cwd then becomes `PWD` for
/// `cmd`/`args` — an included process with `cwd: ../..` and `"$PWD"`
/// in args expands to the clean effective cwd whatever the daemon env
/// carried.
#[test]
fn the_cwd_reads_the_chain_s_opening_and_daemon_pwd_names_the_daemon_s() {
    let mut included = instruction("/bin/echo", &["--msg", "at \"$PWD\""]);
    included.config_dir = PathBuf::from("/repo/examples/configs");
    included.cwd = Some(PathBuf::from("../.."));
    // Empty daemon env — no `PWD` inherited from a shell, and none
    // needed: the opening writes the variable itself.
    let plan = spawn_plan_with(&included, daemon_env(&[]), None).expect("the plan builds");
    assert_eq!(plan.cwd, Some(PathBuf::from("/repo")));
    assert_eq!(plan.args, ["--msg", "at \"/repo\""]);

    // `$DAEMON_PWD` in the cwd names the daemon's own directory — the
    // variable the chain hands every field (the daemon's real
    // directory, never the inherited `$PWD`). And the TWO VARIABLES
    // STAY DISTINCT in one walk: the cmd's `$DAEMON_PWD` reads the
    // daemon's, the arg's `$PWD` the resolved cwd.
    let mut chained = instruction("$DAEMON_PWD/bin/app", &["--dir=$PWD"]);
    chained.config_dir = PathBuf::from("/cfg");
    chained.cwd = Some(PathBuf::from("$DAEMON_PWD/sub/../work"));
    let plan = spawn_plan_with(&chained, daemon_env(&[]), Some(Path::new("/base")))
        .expect("the plan builds");
    assert_eq!(plan.cwd, Some(PathBuf::from("/base/work")));
    assert_eq!(
        plan.cmd, "/base/bin/app",
        "the cmd's `$DAEMON_PWD` read the daemon's own directory"
    );
    assert_eq!(plan.args, ["--dir=/base/work"]);
}

/// The live child receives `PWD` equal to its clean effective `cwd`
/// (shell `cd` parity — 121's last-word rewrite at exec), whatever
/// the daemon env inherited.
#[test]
fn a_spawned_child_sees_pwd_matching_its_configured_cwd() {
    let _cell = crate::test_resources::server_sync();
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
    wait_for(|| meta.screen_text().contains(&expected));
    drop(raised);
    std::fs::remove_dir_all(&root).expect("clean temp dir");
}
