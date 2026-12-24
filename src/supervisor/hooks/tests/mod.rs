use super::*;

use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use crate::entity::HookFailureMode;
use crate::entity::HookScript;
use crate::entity::LifecycleHook;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::State;

use super::build::bequest_deltas;
use super::build::parse_bequest;

mod bookends;
mod build;
mod failure;
mod lifecycle;
mod run;
mod secrets;

/// A bare metadata for the walk's banner voice + state watch:
/// `Idle` by birth — the walk polls for `Rising`, so tests SET the
/// state they need before running.
fn bare_meta() -> Arc<ProcessMetadata> {
    let instruction = instruction();
    let mut presets = HashMap::new();
    presets.insert(PresetName::new("default"), instruction);
    Arc::new(ProcessMetadata::new(
        &ProcessName::new("hooked"),
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).expect("24 rows"),
        std::num::NonZeroU16::new(80).expect("80 cols"),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ))
}

/// A minimal instruction carrying the hooks under test. The plan
/// facts (`cmd`/`cwd`) are never exec'd by the runner — only the
/// hooks are — so dummies suffice.
fn instruction() -> ProcessInstruction {
    ProcessInstruction {
        process: ProcessName::new("hooked"),
        preset: PresetName::new("default"),
        implicit_default: true,
        summary: None,
        description: None,
        cmd: String::from("/usr/bin/true"),
        args: Vec::new(),
        cwd: None,
        config_dir: std::env::temp_dir(),
        env: crate::entity::EnvLayers {
            process_env_files: Vec::new(),
            process_env: crate::config::EnvMap::default(),
            preset_env_files: Vec::new(),
            preset_env: crate::config::EnvMap::default(),
            process_env_whitelist: None,
            preset_env_whitelist: None,
            process_strip_env_prefixes: Vec::new(),
            preset_strip_env_prefixes: Vec::new(),
        },
        depends_on: Vec::new(),
        deferred: false,
        stop_timeout: Duration::from_secs(5),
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

fn make_hook(cmd: &str, args: &[&str]) -> HookScript {
    HookScript {
        cmd: cmd.to_string(),
        args: args.iter().map(|arg| arg.to_string()).collect(),
        ..HookScript::default()
    }
}

/// A metadata whose selection carries the postmortem hooks under
/// test — the walk reads the dead attempt's instruction from the
/// selection (the corpse keeps its revive target).
fn selected_meta(hooks: Vec<HookScript>) -> Arc<ProcessMetadata> {
    let meta = bare_meta();
    let mut instruction = instruction();
    instruction.postmortem = hooks;
    meta.selection.send_replace(Some(instruction));
    meta
}

fn echo_hook(script: &str) -> HookScript {
    HookScript {
        cmd: "/bin/sh".to_string(),
        args: vec![String::from("-c"), script.to_string()],
        ..HookScript::default()
    }
}

/// A spawn plan carrying only what the walk reads: the process
/// base layers and the resolved cwd.
fn plan_with(process_env: &[(&str, &str)], cwd: Option<&str>) -> SpawnPlan {
    SpawnPlan {
        cmd: String::from("/usr/bin/true"),
        args: Vec::new(),
        cwd: cwd.map(PathBuf::from),
        process_file: BTreeMap::new(),
        process_env: process_env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        preset_file: BTreeMap::new(),
        preset_env: BTreeMap::new(),
    }
}

fn daemon(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}
