//! Validation + normalization: the DTO conversion IS the
//! validation. [`normalize`] turns a parsed [`Loaded`] into a validated
//! [`ResolvedConfig`] — one [`ProcessInstruction`] per (process, preset),
//! preset defaults resolved (explicit or first-in-declaration-order),
//! paths anchored absolute, env_files existence-checked at load (fail fast
//! on typos).
//!
//! Cycle rejection: the EXACT check runs over the resolved closure at
//! pin time (`forest.rs`); here a sanity pass runs over the
//! default-resolution graph — each process's edges are the union of its
//! `default_pin_preset` and `default_dep_preset` `depends_on`.
//!
//! Structure: pure helpers, values in → values out; the
//! only disk access is the env_file check, at the [`normalize`] edge.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;
use std::path::PathBuf;

use serde::Serialize;
use snafu::prelude::*;

use super::Loaded;
use super::Preset;
use super::Process;
use super::Server;
use super::env;
use crate::config::EnvMap;
use crate::entity::DEFAULT_STOP_TIMEOUT;
use crate::entity::EnvLayers;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessName;
use crate::error::config::ConfigError;
use crate::error::config::CycleSnafu;
use crate::error::config::DuplicatePresetSnafu;
use crate::error::config::DuplicateProcessSnafu;
use crate::error::config::EnvFileSnafu;
use crate::error::config::NoSpawnInstructionSnafu;
use crate::error::config::ShorthandConflictSnafu;
use crate::error::config::UnknownDefaultPresetSnafu;
use crate::error::config::UnknownDependencySnafu;

/// The preset name the process-level launcher shorthand expands to.
const IMPLICIT_PRESET: &str = "default";

/// The validated, normalized grimoire: what the daemon registers
/// and the supervisor serves. Raw config DTOs never cross this line (the
/// DTO rule: they exist for human friendliness only).
#[derive(Debug, Serialize)]
pub struct ResolvedConfig {
    /// Flat daemon settings, passed through — envy env-var layering and the
    /// socket's tilde expansion happen at boot.
    pub server: Option<Server>,
    /// One entry per declared process, keyed by name (unique — checked).
    pub processes: BTreeMap<ProcessName, ResolvedProcess>,
}

/// One process's resolved node: defaults plus the full preset catalog (
/// `presets: HashMap` shape, ordered by name here — declaration order's only
/// remaining effect is the first-in-list default, resolved below).
#[derive(Debug, Serialize)]
pub struct ResolvedProcess {
    /// Preset used when this process is pinned as a root.
    pub default_pin_preset: PresetName,
    /// Preset used when this process is spawned as a dependency.
    pub default_dep_preset: PresetName,
    /// The full catalog: one instruction per declared preset (TUI dropdown,
    /// preset swap).
    pub presets: BTreeMap<PresetName, ProcessInstruction>,
}

/// Validate + map a parsed config: unique names, preset references valid,
/// dependency targets exist, cycle sanity over the default-resolution graph
/// Every failure names the offending process; cycles name the chain.
pub fn normalize(loaded: Loaded, home: &Path) -> Result<ResolvedConfig, ConfigError> {
    let Loaded { config, dir } = loaded;
    check_unique_names(&config.processes)?;

    let mut processes = BTreeMap::new();
    for process in &config.processes {
        let normalized = normalize_process(process, &dir, home)?;
        processes.insert(ProcessName::new(process.name.clone()), normalized);
    }

    check_dependencies(&processes)?;
    check_cycles(&processes)?;

    Ok(ResolvedConfig {
        server: config.server,
        processes,
    })
}

/// Unique process names — identity would otherwise be ambiguous for
/// pins, tails, and every graph edge.
fn check_unique_names(processes: &[Process]) -> Result<(), ConfigError> {
    let mut seen = HashSet::new();
    for process in processes {
        if !seen.insert(process.name.as_str()) {
            return DuplicateProcessSnafu {
                name: ProcessName::new(process.name.clone()),
            }
            .fail();
        }
    }
    Ok(())
}

/// Validate one process and map it to its resolved node.
fn normalize_process(
    process: &Process,
    config_dir: &Path,
    home: &Path,
) -> Result<ResolvedProcess, ConfigError> {
    let name = ProcessName::new(process.name.clone());

    // Preset names must be unique within the process.
    let mut seen = HashSet::new();
    for preset in &process.presets {
        if !seen.insert(preset.name.as_str()) {
            return DuplicatePresetSnafu {
                process: name.clone(),
                preset: PresetName::new(preset.name.clone()),
            }
            .fail();
        }
    }

    // The launcher shorthand only applies without explicit presets; the env
    // layers are exempt — they sit in `EnvLayers` alongside every preset.
    if !process.presets.is_empty() {
        for (field, present) in [
            ("cmd", process.cmd.is_some()),
            ("args", !process.args.is_empty()),
            ("cwd", process.cwd.is_some()),
            ("depends_on", !process.depends_on.is_empty()),
            ("stop_timeout", process.stop_timeout.is_some()),
            ("check", process.check.is_some()),
            ("pre_spawn", !process.pre_spawn.is_empty()),
            ("postmortem", !process.postmortem.is_empty()),
        ] {
            if present {
                return ShorthandConflictSnafu {
                    process: name.clone(),
                    field,
                }
                .fail();
            }
        }
    } else if process.cmd.is_none() {
        // Shorthand with no cmd: the implicit preset would have nothing to run.
        return NoSpawnInstructionSnafu {
            process: name.clone(),
        }
        .fail();
    }

    let expanded = expand_presets(process);

    let default_pin_preset = resolve_default(
        &name,
        "default_pin_preset",
        process.default_pin_preset.as_ref(),
        &expanded,
    )?;
    let default_dep_preset = resolve_default(
        &name,
        "default_dep_preset",
        process.default_dep_preset.as_ref(),
        &expanded,
    )?;

    let presets = expanded
        .iter()
        .map(|preset| {
            Ok((
                PresetName::new(preset.name.clone()),
                build_instruction(process, preset, config_dir, home)?,
            ))
        })
        .collect::<Result<BTreeMap<_, _>, ConfigError>>()?;

    Ok(ResolvedProcess {
        default_pin_preset,
        default_dep_preset,
        presets,
    })
}

/// The process's presets, with the implicit `default` synthesized from the
/// launcher shorthand when no explicit presets are declared. Always
/// yields at least one preset.
fn expand_presets(process: &Process) -> Vec<Preset> {
    if process.presets.is_empty() {
        vec![Preset {
            name: IMPLICIT_PRESET.to_string(),
            cmd: process
                .cmd
                .clone()
                .expect("shorthand cmd is checked before expansion"),
            args: process.args.clone(),
            cwd: process.cwd.clone(),
            // The process-level env layers stay PROCESS-level: they are
            // the instruction's `EnvLayers.process_*` slots alone. The
            // child env is unchanged (the old copy here merged the same
            // values twice); the SEQUENTIAL expansion needs the single
            // carriage — each layer loads once, path before contents,
            // and a copied layer would re-expand the same env_file path
            // against a larger agg.
            env_file: None,
            env: EnvMap::default(),
            depends_on: process.depends_on.clone(),
            stop_timeout: process.stop_timeout,
            check: process.check.clone(),
            // The hook shorthands ride the same route as the check:
            // the process-level lists ARE the implicit default
            // preset's liturgies.
            pre_spawn: process.pre_spawn.clone(),
            postmortem: process.postmortem.clone(),
            // The watchs shorthand follows the env layers' law: the
            // process-level list stays PROCESS-level (the instruction's
            // `WatchLayers.process` slot alone) — copying it into the
            // preset slot would re-watch the same paths twice.
            watchs: Vec::new(),
        }]
    } else {
        process.presets.clone()
    }
}

/// Preset-default resolution: an explicit reference must name a
/// declared preset (the implicit `default` included); unset falls back to
/// the first preset in declaration order.
fn resolve_default(
    process: &ProcessName,
    field: &'static str,
    explicit: Option<&String>,
    expanded: &[Preset],
) -> Result<PresetName, ConfigError> {
    if let Some(chosen) = explicit {
        if expanded.iter().any(|preset| preset.name == *chosen) {
            return Ok(PresetName::new(chosen.clone()));
        }
        return UnknownDefaultPresetSnafu {
            process: process.clone(),
            field,
            preset: PresetName::new(chosen.clone()),
        }
        .fail();
    }
    let first = expanded
        .first()
        .map(|preset| PresetName::new(preset.name.clone()))
        .expect("expand_presets always yields at least one preset");
    Ok(first)
}

/// Map one (process, preset) pair to its instruction — launcher
/// fields carried RAW (the config's vocabulary: relative paths and
/// inline `$VAR` references intact; the spawn path expands + anchors
/// them per attempt), edges typed, the grace window defaulted.
fn build_instruction(
    process: &Process,
    preset: &Preset,
    config_dir: &Path,
    home: &Path,
) -> Result<ProcessInstruction, ConfigError> {
    let process_env_file = resolve_env_file(process.env_file.as_deref(), config_dir, home)?;
    let preset_env_file = resolve_env_file(preset.env_file.as_deref(), config_dir, home)?;
    // The hooks' env_file paths follow the same law: a path with no
    // inline `$VAR` reference is existence-checked HERE (a typo fails
    // the boot), while a `$VAR`-bearing path is re-expanded + re-read
    // fresh at every walk. Either way the RAW form rides the
    // instruction — the spawn path owns the expansion.
    for hook in preset.pre_spawn.iter().chain(&preset.postmortem) {
        resolve_env_file(hook.env_file.as_deref(), config_dir, home)?;
    }

    Ok(ProcessInstruction {
        process: ProcessName::new(process.name.clone()),
        preset: PresetName::new(preset.name.clone()),
        cmd: preset.cmd.clone(),
        args: preset.args.clone(),
        cwd: preset.cwd.clone(),
        config_dir: config_dir.to_path_buf(),
        env: EnvLayers {
            process_env_file,
            process_env: process.env.clone(),
            preset_env_file,
            preset_env: preset.env.clone(),
        },
        // The watchs layers ride AS WRITTEN (the config's vocabulary) —
        // no load-time existence check (watching is robustness, not
        // liveness: a missing path never fails the boot; the watcher's
        // parent-dir watch catches a file created later). The file
        // watcher owns the expansion.
        watchs: crate::entity::WatchLayers {
            process: process.watchs.clone(),
            preset: preset.watchs.clone(),
        },
        depends_on: preset
            .depends_on
            .iter()
            .map(|dep| ProcessName::new(dep.clone()))
            .collect(),
        stop_timeout: preset.stop_timeout.unwrap_or(DEFAULT_STOP_TIMEOUT),
        // The PROCESS-level snapshot path, resolved vs the config dir
        // at load — the `cwd`/`env_file` convention — and carried by
        // EVERY preset's instruction: one file per process, whatever
        // the preset count. Unchecked here: a snapshot is runtime
        // data, not config — a missing parent fails the dump (warned),
        // never the boot. (The snapshot path takes no `$VAR` expansion:
        // it is the daemon's own plumbing, not a launcher field.)
        snapshot_file: process
            .snapshot_file
            .as_deref()
            .map(|path| resolve_path(path, config_dir, home)),
        // THIS preset's hook scripts, carried AS WRITTEN — a preset
        // swap swaps the liturgy (the check's own law).
        pre_spawn: preset.pre_spawn.clone(),
        postmortem: preset.postmortem.clone(),
        check: preset.check.clone(),
    })
}

/// env_file paths are carried RAW (the spawn path re-expands and
/// re-reads them fresh every attempt) — but a path with no inline
/// `$VAR` reference is still existence-checked HERE, anchored: a typo
/// fails the daemon start, not every later spawn attempt. A
/// `$VAR`-bearing path cannot be checked at load (the variable may
/// legitimately be unset for THIS boot) — its failures land at spawn
/// time, in the attempt: a missing variable named, or the existing
/// unreadable-env-file attempt failure.
fn resolve_env_file(
    path: Option<&Path>,
    config_dir: &Path,
    home: &Path,
) -> Result<Option<PathBuf>, ConfigError> {
    let Some(path) = path else {
        return Ok(None);
    };
    let raw = path.to_path_buf();
    if path.to_string_lossy().contains('$') {
        return Ok(Some(raw));
    }
    let absolute = resolve_path(path, config_dir, home);
    env::read_env_file(&absolute).context(EnvFileSnafu {
        path: absolute.clone(),
    })?;
    Ok(Some(raw))
}

/// Tilde-expand, then anchor relative paths against the config dir.
/// Already-absolute paths pass through untouched. `.` components are
/// dropped so an anchored `./common.env` reads `/cfg/common.env`.
/// `pub(crate)`: the `[server]` env-layer resolution (`server_env`) anchors
/// socket paths with the same convention.
pub(crate) fn resolve_path(path: &Path, config_dir: &Path, home: &Path) -> PathBuf {
    let expanded = expand_tilde(path, home);
    if expanded.is_absolute() {
        return expanded;
    }
    config_dir.join(expanded).components().collect()
}

/// Expand a leading `~` / `~/…` against the given home dir; `~user` is left
/// untouched (other users' homes are out of scope). Config paths are YAML
/// strings, so the lossy text conversion loses nothing in practice.
/// `pub(crate)`: shared with `server_env`'s socket resolution.
pub(crate) fn expand_tilde(path: &Path, home: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if text == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = text.strip_prefix("~/") {
        return home.join(rest);
    }
    path.to_path_buf()
}

/// Every `depends_on` edge must name a declared process — across ALL
/// presets, since any preset can become live through a pin or dep role.
fn check_dependencies(
    processes: &BTreeMap<ProcessName, ResolvedProcess>,
) -> Result<(), ConfigError> {
    for (name, node) in processes {
        for instruction in node.presets.values() {
            for dep in &instruction.depends_on {
                if !processes.contains_key(dep) {
                    return UnknownDependencySnafu {
                        process: name.clone(),
                        dep: dep.clone(),
                    }
                    .fail();
                }
            }
        }
    }
    Ok(())
}

/// Cycle sanity pass over the default-resolution graph: DFS with
/// three-color marking; the first back-edge reports the full chain
/// (`A → B → C → A`). Deterministic — processes iterate in name order.
fn check_cycles(processes: &BTreeMap<ProcessName, ResolvedProcess>) -> Result<(), ConfigError> {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        Unvisited,
        InProgress,
        Done,
    }

    fn visit<'a>(
        name: &'a ProcessName,
        processes: &'a BTreeMap<ProcessName, ResolvedProcess>,
        marks: &mut HashMap<&'a ProcessName, Mark>,
        stack: &mut Vec<&'a ProcessName>,
    ) -> Result<(), ConfigError> {
        match marks.get(name).copied().unwrap_or(Mark::Unvisited) {
            Mark::Done => return Ok(()),
            Mark::InProgress => {
                let start = stack
                    .iter()
                    .position(|on_stack| *on_stack == name)
                    .expect("an in-progress node is always on the current stack");
                let mut chain: Vec<ProcessName> = stack[start..]
                    .iter()
                    .map(|on_stack| (*on_stack).clone())
                    .collect();
                chain.push(name.clone());
                return CycleSnafu { chain }.fail();
            }
            Mark::Unvisited => {}
        }

        marks.insert(name, Mark::InProgress);
        stack.push(name);
        let node = &processes[name];
        for dep in default_edges(node) {
            visit(dep, processes, marks, stack)?;
        }
        stack.pop();
        marks.insert(name, Mark::Done);
        Ok(())
    }

    let mut marks: HashMap<&ProcessName, Mark> = processes
        .keys()
        .map(|name| (name, Mark::Unvisited))
        .collect();
    let mut stack = Vec::new();
    for name in processes.keys() {
        visit(name, processes, &mut marks, &mut stack)?;
    }
    Ok(())
}

/// A process's edges for the sanity graph: the union of its default pin
/// preset's and default dep preset's `depends_on` — both roles a node can
/// take at pin time (the exact per-closure check is the forest's).
fn default_edges(node: &ResolvedProcess) -> impl Iterator<Item = &ProcessName> {
    let pin = &node.presets[&node.default_pin_preset];
    let dep = &node.presets[&node.default_dep_preset];
    pin.depends_on.iter().chain(dep.depends_on.iter())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::time::Duration;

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

    /// Phase 10.2: the postmortem hooks inherit the SAME placement law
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
            resolved.processes[&ProcessName::new("redis")].presets[&PresetName::new("default")]
                .check,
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
    fn duplicate_process_names_are_an_error() {
        let config = Config {
            processes: vec![
                shorthand("redis", "redis-server"),
                shorthand("redis", "redis-cli"),
            ],
            ..Config::default()
        };
        let err = normalize_of(config).expect_err("duplicate identity");
        assert!(
            matches!(err, ConfigError::DuplicateProcess { .. }),
            "{err:?}"
        );
    }

    #[test]
    fn duplicate_preset_names_are_an_error() {
        let config = Config {
            processes: vec![Process {
                name: "api".to_string(),
                presets: vec![preset("same", "node"), preset("same", "node")],
                ..Process::default()
            }],
            ..Config::default()
        };
        let err = normalize_of(config).expect_err("duplicate preset name");
        assert!(
            matches!(err, ConfigError::DuplicatePreset { .. }),
            "{err:?}"
        );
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
    fn an_unknown_dependency_target_is_an_error() {
        let mut process = shorthand("api", "node");
        process.depends_on = vec!["postgres".to_string()];
        let config = Config {
            processes: vec![process],
            ..Config::default()
        };
        let err = normalize_of(config).expect_err("postgres is not declared");
        assert!(
            matches!(err, ConfigError::UnknownDependency { .. }),
            "{err:?}"
        );
        assert!(err.to_string().contains("postgres"), "{err}");
    }

    #[test]
    fn a_cycle_reports_the_full_chain() {
        let mut a = shorthand("a", "cmd-a");
        let mut b = shorthand("b", "cmd-b");
        let mut c = shorthand("c", "cmd-c");
        a.depends_on = vec!["b".to_string()];
        b.depends_on = vec!["c".to_string()];
        c.depends_on = vec!["a".to_string()];
        let config = Config {
            processes: vec![a, b, c],
            ..Config::default()
        };

        let err = normalize_of(config).expect_err("a → b → c → a");
        assert!(matches!(err, ConfigError::Cycle { .. }), "{err:?}");
        assert!(err.to_string().contains("a → b → c → a"), "{err}");
    }

    #[test]
    fn a_self_dependency_is_a_cycle() {
        let mut a = shorthand("a", "cmd-a");
        a.depends_on = vec!["a".to_string()];
        let config = Config {
            processes: vec![a],
            ..Config::default()
        };
        let err = normalize_of(config).expect_err("a → a");
        assert!(err.to_string().contains("a → a"), "{err}");
    }

    #[test]
    fn acyclic_edges_pass_the_sanity_pass() {
        let mut a = shorthand("a", "cmd-a");
        let b = shorthand("b", "cmd-b");
        a.depends_on = vec!["b".to_string()];
        let config = Config {
            processes: vec![a, b],
            ..Config::default()
        };
        assert!(normalize_of(config).is_ok(), "a → b is not a cycle");
    }

    #[test]
    fn preset_specific_edges_participate_through_their_defaults() {
        // Edges are preset-dependent. `debug` breaks the loop, but the
        // default dep preset is `production`, whose edge closes it.
        let mut a = shorthand("a", "cmd-a");
        let b = Process {
            name: "b".to_string(),
            default_dep_preset: Some("production".to_string()),
            presets: vec![
                Preset {
                    name: "production".to_string(),
                    cmd: "cmd-b".to_string(),
                    depends_on: vec!["a".to_string()],
                    ..Preset::default()
                },
                Preset {
                    name: "debug".to_string(),
                    cmd: "cmd-b".to_string(),
                    depends_on: vec![],
                    ..Preset::default()
                },
            ],
            ..Process::default()
        };
        a.depends_on = vec!["b".to_string()];
        let config = Config {
            processes: vec![a, b],
            ..Config::default()
        };

        let err = normalize_of(config).expect_err("the default edges still close the loop");
        assert!(err.to_string().contains("a → b → a"), "{err}");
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
}
