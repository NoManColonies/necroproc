//! The validation steps behind [`super::normalize`]: unique names,
//! the shorthand's implicit-preset expansion, default resolution,
//! the instruction build (raw carriers, the env_files existence gate,
//! THE SHAPE FLAG — Law 1's shorthand vs Law 3's preset walk, rule 4's
//! `env_files`-beside-presets refusal), the dependency + cycle sanity
//! passes, and the path anchoring the rest of the config shares.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;
use std::path::PathBuf;

use snafu::prelude::*;

use super::ResolvedProcess;

use crate::config::EnvMap;
use crate::config::Preset;
use crate::config::Process;
use crate::config::env;
use crate::entity::DEFAULT_STOP_TIMEOUT;
use crate::entity::EnvLayers;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessName;
use crate::error::config::ConfigError;
use crate::error::config::DeferredCycleSnafu;
use crate::error::config::EnvFileSnafu;
use crate::error::config::ForeignCategorySnafu;
use crate::error::config::HiddenDependencySnafu;
use crate::error::config::NoSpawnInstructionSnafu;
use crate::error::config::ShorthandConflictSnafu;
use crate::error::config::UnknownDefaultPresetSnafu;
use crate::error::config::UnknownDependencySnafu;

/// The preset name the process-level launcher shorthand expands to.
const IMPLICIT_PRESET: &str = "default";

/// Validate one process and map it to its resolved node. Unique
/// process and preset names are the composer's guarantee (the name
/// map's birthplace names the prior declaring file); this step owns
/// the semantics. `startup_key` is the config's name for the hooks on
/// the `pre_spawn` list — a process's own, or a task's `before_init`,
/// which rides that list — and names their secret defects' site.
pub(super) fn normalize_process(
    process: &Process,
    config_dir: &Path,
    home: &Path,
    startup_key: &'static str,
) -> Result<ResolvedProcess, ConfigError> {
    let name = ProcessName::new(process.name.clone());

    // The launcher shorthand only applies without explicit presets; the env
    // layers are exempt — they sit in `EnvLayers` alongside every preset.
    // RULE 4 (122) FALLS: a top-level `env_files` beside explicit presets
    // is LEGAL again — the list rides `EnvLayers.process_env_files` for
    // BOTH shapes, its relative entries anchored at the declaring file's
    // directory (the `PWD` the walks' second stroke wrote; the process
    // layer has no `cwd` of its own under presets). 120's refusal — one
    // item old — is gone; the conflict list is otherwise untouched.
    if !process.presets.is_empty() {
        for (field, present) in [
            ("summary", process.summary.is_some()),
            ("description", process.description.is_some()),
            ("cmd", process.cmd.is_some()),
            ("args", !process.args.is_empty()),
            ("cwd", process.cwd.is_some()),
            ("depends_on", !process.depends_on.is_empty()),
            ("conflict_with", !process.conflict_with.is_empty()),
            ("deferred", process.deferred.is_some()),
            ("stop_timeout", process.stop_timeout.is_some()),
            ("check", process.check.is_some()),
            ("pre_spawn", !process.pre_spawn.is_empty()),
            ("postmortem", !process.postmortem.is_empty()),
            ("before_init", !process.before_init.is_empty()),
            ("post_cleanup", !process.post_cleanup.is_empty()),
            ("on_restart", !process.on_restart.is_empty()),
            ("on_healthy", !process.on_healthy.is_empty()),
            ("secrets", !process.secrets.is_empty()),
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
                build_instruction(process, preset, config_dir, home, startup_key)?,
            ))
        })
        .collect::<Result<BTreeMap<_, _>, ConfigError>>()?;

    Ok(ResolvedProcess {
        default_pin_preset,
        default_dep_preset,
        // THE GATE'S OWN TRUTH: the absence of explicit presets — never
        // the preset name (an explicit preset named `default` is legal).
        implicit_default: process.presets.is_empty(),
        categories: process
            .categories
            .iter()
            .map(|category| crate::entity::CategoryName::new(category.clone()))
            .collect(),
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
            // The prose shorthand rides with the launcher shorthand:
            // the process-level pair IS the implicit default preset's
            // prose (the describe surface's top-level voice).
            summary: process.summary.clone(),
            description: process.description.clone(),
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
            // and a copied layer would re-expand the same env file
            // paths against a larger agg.
            env_files: Vec::new(),
            env: EnvMap::default(),
            // The gate's shorthand: the process-level list stays
            // PROCESS-level (the instruction's
            // `EnvLayers.process_env_whitelist` slot alone) — the
            // implicit preset's own slot is empty (the `env_files`
            // law).
            env_whitelist: None,
            // The cut's shorthand rides the gate's law: the
            // process-level list stays PROCESS-level (the
            // instruction's `EnvLayers.process_strip_env_prefixes`
            // slot alone) — the implicit preset's own slot is empty
            // (the `env_files` law).
            strip_env_prefixes: Vec::new(),
            depends_on: process.depends_on.clone(),
            conflict_with: process.conflict_with.clone(),
            deferred: process.deferred.unwrap_or(false),
            stop_timeout: process.stop_timeout,
            screen: Default::default(),
            check: process.check.clone(),
            // The hook shorthands ride the same route as the check:
            // the process-level lists ARE the implicit default
            // preset's liturgies — the raised pair beside the two
            // book-ends.
            pre_spawn: process.pre_spawn.clone(),
            postmortem: process.postmortem.clone(),
            before_init: process.before_init.clone(),
            post_cleanup: process.post_cleanup.clone(),
            on_restart: process.on_restart.clone(),
            on_healthy: process.on_healthy.clone(),
            // The watches shorthand follows the env layers' law: the
            // process-level list stays PROCESS-level (the instruction's
            // `WatchLayers.process` slot alone) — copying it into the
            // preset slot would re-watch the same paths twice.
            watches: Vec::new(),
            // The secrets shorthand rides the hooks' route: the
            // process-level list IS the implicit default preset's —
            // isolated at the preset's site, never merged beside an
            // explicit preset's (the shorthand conflict refuses
            // before this runs).
            secrets: process.secrets.clone(),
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
    startup_key: &'static str,
) -> Result<ProcessInstruction, ConfigError> {
    // THE LOAD CHECK'S ANCHOR — WHERE THE WALK WILL READ (122's law,
    // the user's find): each static entry is checked at the anchor its
    // own walk gives it. Beside EXPLICIT presets the process list
    // OPENS the walk (Law 3's head — files before the `cwd` step), so
    // its anchor is the declaring file's directory (the `PWD` the
    // second stroke wrote; the list has no `cwd` of its own) — and
    // that directory is always config knowledge, so every static
    // entry is checkable. The shorthand's list, the preset's list and
    // the hooks load UNDER a `cwd` (Law 1's order, the preset's own,
    // the hook's) — their anchor is that cwd, checked only when it is
    // itself `$`-free config knowledge.
    let cwd_anchor = |cwd: Option<&Path>| -> Option<PathBuf> {
        cwd.filter(|cwd| !cwd.to_string_lossy().contains('$'))
            .map(|cwd| resolve_path(cwd, config_dir, home))
    };
    let process_env_files = if process.presets.is_empty() {
        resolve_env_files(
            &process.env_files,
            cwd_anchor(preset.cwd.as_deref()).as_deref(),
            true,
            home,
        )?
    } else {
        resolve_env_files(&process.env_files, Some(config_dir), false, home)?
    };
    let preset_env_files = resolve_env_files(
        &preset.env_files,
        cwd_anchor(preset.cwd.as_deref()).as_deref(),
        true,
        home,
    )?;
    // The hooks' env_files entries follow the same law: a path with no
    // inline `$VAR` reference is existence-checked HERE under the
    // hook's own effective cwd — its declared one, else the
    // instruction's — when that cwd is `$`-free, while a `$VAR`-bearing
    // path (or an undeclared cwd) rides unchecked, re-expanded + re-read
    // fresh at every walk. Either way the RAW form rides the
    // instruction — the spawn path owns the expansion.
    for hook in preset.pre_spawn.iter().chain(&preset.postmortem) {
        resolve_env_files(
            &hook.env_files,
            cwd_anchor(hook.cwd.as_deref().or(preset.cwd.as_deref())).as_deref(),
            true,
            home,
        )?;
    }
    // The plain lifecycle hooks obey the same load-time check: their env
    // files anchor identically, and a typo'd path fails the boot.
    for hook in preset
        .before_init
        .iter()
        .chain(&preset.post_cleanup)
        .chain(&preset.on_restart)
        .chain(&preset.on_healthy)
    {
        resolve_env_files(
            &hook.env_files,
            cwd_anchor(hook.cwd.as_deref().or(preset.cwd.as_deref())).as_deref(),
            true,
            home,
        )?;
    }
    // THE PIPING WALK BOUND: `stdout_piped_to: stdin` is pre-spawn
    // only — a postmortem hook has no next process to feed (nothing
    // follows a dead child), so the config refuses at load, the hook
    // named.
    for (index, hook) in preset.postmortem.iter().enumerate() {
        if matches!(hook.stdout_piped_to, crate::entity::StdoutPipe::Stdin) {
            return crate::error::config::StdinPostmortemSnafu {
                process: ProcessName::new(process.name.clone()),
                index: index + 1,
                cmd: hook.cmd.clone(),
            }
            .fail();
        }
    }

    // THE SECRETS' LOAD CHECKS (132): every reference on the preset's
    // own list — and on each hook's — is checked where it stands. An
    // empty `name` or `env` refuses; an `env` naming a variable the
    // daemon's facts or the chain own (`PWD`, `DAEMON_PWD`, the
    // `NECROPROC_*` facts) refuses — the secrets' stroke lands LAST
    // and would win them silently. NO DUPLICATE REFUSAL (ruled): two
    // refs naming one env var stand, the later winning at the stroke.
    // THE VALUE IS NEVER TOUCHED HERE: a missing name refuses at the
    // raise (the validation read), a rotated one simply arrives.
    check_secret_refs(process, &preset.secrets, None)?;
    for (index, hook) in preset.pre_spawn.iter().enumerate() {
        check_secret_refs(
            process,
            &hook.secrets,
            Some((startup_key, index + 1, &hook.cmd)),
        )?;
    }
    for (index, hook) in preset.before_init.iter().enumerate() {
        check_secret_refs(
            process,
            &hook.secrets,
            Some(("before_init", index + 1, &hook.cmd)),
        )?;
    }
    // TEARDOWN REFUSES: the ending loads nothing — a `postmortem` or
    // `post_cleanup` entry carrying `secrets` names the defect here,
    // the `StdinPostmortem` seat's neighbour.
    for (index, hook) in preset.postmortem.iter().enumerate() {
        if !hook.secrets.is_empty() {
            return crate::error::config::SecretRefSnafu {
                defect: Box::new(crate::error::config::SecretRefDefect {
                    process: ProcessName::new(process.name.clone()),
                    site: format!(" (postmortem hook #{} `{}`)", index + 1, hook.cmd),
                    reason: String::from("declares `secrets` — teardown hooks load no secrets"),
                }),
            }
            .fail();
        }
    }
    // Restart and readiness hooks must never trigger a later vault prompt.
    for (field, hooks, reason) in [
        (
            "post_cleanup",
            &preset.post_cleanup,
            "teardown hooks load no secrets",
        ),
        (
            "on_restart",
            &preset.on_restart,
            "restart hooks load no secrets",
        ),
        (
            "on_healthy",
            &preset.on_healthy,
            "readiness hooks load no secrets",
        ),
    ] {
        if let Some((index, hook)) = hooks
            .iter()
            .enumerate()
            .find(|(_, hook)| !hook.secrets.is_empty())
        {
            return crate::error::config::SecretRefSnafu {
                defect: Box::new(crate::error::config::SecretRefDefect {
                    process: ProcessName::new(process.name.clone()),
                    site: format!(" ({field} hook #{} `{}`)", index + 1, hook.cmd),
                    reason: format!("declares `secrets` — {reason}"),
                }),
            }
            .fail();
        }
    }

    Ok(ProcessInstruction {
        process: ProcessName::new(process.name.clone()),
        preset: PresetName::new(preset.name.clone()),
        // THE PROSE, AS WRITTEN — the config author's words ride
        // verbatim (no escaping, no validation): the describe surface
        // speaks them back.
        summary: preset.summary.clone(),
        description: preset.description.clone(),
        cmd: preset.cmd.clone(),
        args: preset.args.clone(),
        cwd: preset.cwd.clone(),
        config_dir: config_dir.to_path_buf(),
        // THE SHAPE (120): the gate's own truth — the shorthand walks
        // Law 1 (the `cwd` first, then the process layers), explicit
        // presets walk Law 3 (the process map first, then the `cwd`,
        // then the preset's layers).
        implicit_default: process.presets.is_empty(),
        env: EnvLayers {
            process_env_files,
            process_env: process.env.clone(),
            preset_env_files,
            preset_env: preset.env.clone(),
            process_env_whitelist: process.env_whitelist.clone(),
            preset_env_whitelist: preset.env_whitelist.clone(),
            process_strip_env_prefixes: process.strip_env_prefixes.clone(),
            preset_strip_env_prefixes: preset.strip_env_prefixes.clone(),
        },
        // The watches layers ride AS WRITTEN (the config's vocabulary) —
        // no load-time existence check (watching is robustness, not
        // liveness: a missing path never fails the boot; the watcher's
        // parent-dir watch catches a file created later). The file
        // watcher owns the expansion.
        seals: process.seals.clone(),
        watches: crate::entity::WatchLayers {
            process: process.watches.clone(),
            preset: preset.watches.clone(),
        },
        depends_on: preset
            .depends_on
            .iter()
            .map(|dep| ProcessName::new(dep.clone()))
            .collect(),
        conflict_with: preset
            .conflict_with
            .iter()
            .cloned()
            .map(ProcessName::new)
            .collect(),
        deferred: preset.deferred,
        stop_timeout: preset.stop_timeout.unwrap_or(DEFAULT_STOP_TIMEOUT),
        clear_on_start: preset
            .screen
            .clear_on_start
            .or(process.screen.clear_on_start)
            .unwrap_or(false),
        preserve_scrollback: preset
            .screen
            .preserve_scrollback
            .or(process.screen.preserve_scrollback)
            .unwrap_or(false),
        // The PROCESS-level snapshot path, resolved vs the config dir
        // at load — the `cwd`/`env_files` convention — and carried by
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
        // swap swaps the liturgy (the check's own law). The book-end
        // walks ride beside the raised pair.
        pre_spawn: preset.pre_spawn.clone(),
        postmortem: preset.postmortem.clone(),
        before_init: preset.before_init.clone(),
        post_cleanup: preset.post_cleanup.clone(),
        on_restart: preset.on_restart.clone(),
        on_healthy: preset.on_healthy.clone(),
        check: preset.check.clone(),
        // THIS preset's secret references, AS WRITTEN — the birth
        // snapshot carries them (an edited `secrets` restarts in
        // place, the apply law).
        secrets: preset.secrets.clone(),
    })
}

/// One site's secret references, checked where they stand: an empty
/// `name` or `env` refuses, a reserved `env` refuses. `hook` names
/// the carrying hook (`Some((list, index, cmd))`) or is `None` for
/// the preset's own list — the verdict's site words.
fn check_secret_refs(
    process: &Process,
    refs: &[crate::entity::SecretRef],
    hook: Option<(&'static str, usize, &str)>,
) -> Result<(), ConfigError> {
    let process = ProcessName::new(process.name.clone());
    let site = match hook {
        Some((list, index, cmd)) => format!(" ({list} hook #{index} `{cmd}`)"),
        None => String::new(),
    };
    let defect = |reason: String| crate::error::config::SecretRefDefect {
        process: process.clone(),
        site: site.clone(),
        reason,
    };
    for reference in refs {
        if reference.namespace.is_empty() {
            return crate::error::config::SecretRefSnafu {
                defect: Box::new(defect("a secret declares an empty `namespace`".into())),
            }
            .fail();
        }
        if reference.name.is_empty() {
            return crate::error::config::SecretRefSnafu {
                defect: Box::new(defect(String::from(
                    "a secret declares an empty `name` — both `name` and `env` are required",
                ))),
            }
            .fail();
        }
        if reference.env.is_empty() {
            return crate::error::config::SecretRefSnafu {
                defect: Box::new(defect(String::from(
                    "a secret declares an empty `env` — both `name` and `env` are required",
                ))),
            }
            .fail();
        }
        if matches!(
            reference.env.as_str(),
            "PWD"
                | "DAEMON_PWD"
                | "NECROPROC_PROCESS"
                | "NECROPROC_ATTEMPT"
                | "NECROPROC_DEATH_REASON"
        ) {
            return crate::error::config::SecretRefSnafu {
                defect: Box::new(defect(format!(
                    "secret `{}` injects the reserved env `{}` — `PWD`, `DAEMON_PWD` \
                     and the `NECROPROC_*` facts outrank every stroke",
                    reference.key(),
                    reference.env
                ))),
            }
            .fail();
        }
    }
    Ok(())
}

/// env_files entries are carried RAW (the spawn path re-expands and
/// re-reads them fresh every attempt) — but a path with no inline
/// `$VAR` reference is still existence-checked HERE at the anchor the
/// caller hands in — WHERE THE ENTRY'S OWN WALK WILL READ IT (the
/// presets-shape process list: the declaring file's directory, always
/// config knowledge; the cwd-anchored lists: a declared, `$`-free
/// `cwd` the caller resolved via `resolve_path` — a quoted `"~"` is
/// one, tilde-expanded against the home): a typo fails the daemon
/// start, not every later spawn attempt. A `$VAR`-bearing path cannot
/// be checked at load (the variable may legitimately be unset for
/// THIS boot), and neither can a cwd-anchored entry under an
/// UNDECLARED or `$VAR`-bearing cwd — the daemon's directory is not a
/// config fact (`config verify` runs in the client's directory; the
/// daemon boots in its own). Both ride through unchecked; their
/// failures land at spawn time, in the attempt: a missing variable
/// named, or the existing unreadable-env-file attempt failure.
/// `cwd_teaching` keys the refusal's clause — true only where the
/// anchor truly IS a cwd (118's anchor teaching, 117's warning beside
/// it), false where the entry was sought beside the config (the
/// declaring dir — the path named teaches alone). PER ENTRY, 118's
/// reach: a missing OPTIONAL entry passes (carried raw, re-judged at
/// the raise — `NotFound` alone is the excuse); a malformed one fails
/// the load whatever `optional` says.
fn resolve_env_files(
    entries: &[crate::config::EnvFile],
    anchor: Option<&Path>,
    cwd_teaching: bool,
    home: &Path,
) -> Result<Vec<crate::config::EnvFile>, ConfigError> {
    for entry in entries {
        let path = entry.path();
        // Uncheckable at load: no anchor handed in (the cwd-anchored
        // lists', undeclared or `$VAR`-bearing), or the path names a
        // variable — carried raw and unchecked.
        let Some(anchor) = anchor else {
            continue;
        };
        if path.to_string_lossy().contains('$') {
            continue;
        }
        let absolute = resolve_path(path, anchor, home);
        match env::read_env_file(&absolute) {
            Ok(_) => {}
            // THE ONE EXCUSE: a missing OPTIONAL entry rides raw, its
            // posture re-judged at the raise.
            Err(crate::config::EnvFileError::Io {
                kind: std::io::ErrorKind::NotFound,
                ..
            }) if entry.optional() => {}
            Err(err) => {
                return Err(err).context(EnvFileSnafu {
                    path: absolute.clone(),
                    cwd_anchored: cwd_teaching,
                });
            }
        }
    }
    Ok(entries.to_vec())
}

/// THE SERVER LAYER'S LOAD GATE (122): the root `[server]` section's
/// `env_files` entries are read at EVERY load — the boot, `config
/// verify`, a pending parse — as a process's own `$`-free entries are
/// ([`resolve_env_files`]'s law): a missing REQUIRED entry or a
/// malformed one fails the load; an absent OPTIONAL one passes; the
/// load still carries the RAW list. THE ONE DIFFERENCE: the anchor is
/// always the ROOT config's directory (the section is root-only —
/// there is no `cwd` question), so every static entry is checkable.
/// A `$VAR`-bearing path rides unchecked (the variable may
/// legitimately be unset for THIS boot); its failures land at the
/// walks. A CHECK whose result is discarded, not a cache. The
/// refusal's words carry NO cwd clause — the section anchors at no
/// cwd; the path named beside the root config teaches alone.
pub(super) fn gate_server_env_files(
    entries: &[crate::config::EnvFile],
    config_dir: &Path,
    home: &Path,
) -> Result<(), ConfigError> {
    for entry in entries {
        let path = entry.path();
        // Uncheckable at load: the path names a variable — carried
        // raw and unchecked, the walks re-expand + re-read it fresh.
        if path.to_string_lossy().contains('$') {
            continue;
        }
        let absolute = resolve_path(path, config_dir, home);
        match env::read_env_file(&absolute) {
            Ok(_) => {}
            // THE ONE EXCUSE: a missing OPTIONAL entry passes the load.
            Err(crate::config::EnvFileError::Io {
                kind: std::io::ErrorKind::NotFound,
                ..
            }) if entry.optional() => {}
            Err(err) => {
                return Err(err).context(EnvFileSnafu {
                    path: absolute.clone(),
                    // The section anchors at the ROOT config's
                    // directory — no cwd, no cwd teaching.
                    cwd_anchored: false,
                });
            }
        }
    }
    Ok(())
}

/// Tilde-expand, anchor relative paths against the config dir, and
/// lexically normalize `.` and `..` components so anchored paths stay
/// clean (`/repo/examples/configs/../..` → `/repo`, `./common.env` →
/// `/cfg/common.env`). Pure lexical work (no filesystem access — works
/// for paths that do not exist yet).
/// `pub(crate)`: the `[server]` env-layer resolution (`server_env`) anchors
/// socket paths with the same convention.
pub(crate) fn resolve_path(path: &Path, config_dir: &Path, home: &Path) -> PathBuf {
    let expanded = expand_tilde(path, home);
    if expanded.is_absolute() {
        return normalize_lexical(&expanded);
    }
    normalize_lexical(&config_dir.join(expanded))
}

/// Lexically collapse `.` and `..` components without touching disk:
/// normal components pop on `..`, `..` at `/` stays at `/` (POSIX),
/// leading `..` on a relative path is preserved, and a non-empty path
/// that collapses to empty returns `.`.
fn normalize_lexical(path: &Path) -> PathBuf {
    use std::path::Component;

    let mut out: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(component),
            },
            other => out.push(other),
        }
    }
    if out.is_empty() && !path.as_os_str().is_empty() {
        return PathBuf::from(".");
    }
    out.into_iter().collect()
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
pub(super) fn check_dependencies(
    processes: &BTreeMap<ProcessName, ResolvedProcess>,
) -> Result<(), ConfigError> {
    for (name, node) in processes {
        for instruction in node.presets.values() {
            for peer in &instruction.conflict_with {
                if !processes.contains_key(peer) {
                    return crate::error::config::ConflictSnafu {
                        message: format!(
                            "{name} ({}) lists undeclared process `{peer}`",
                            instruction.preset
                        ),
                    }
                    .fail();
                }
            }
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

/// THE VISIBILITY LAW (the composition's): each `depends_on` edge —
/// process-level AND preset-level, any preset can go live — must name
/// a process declared in the edge's own file, or in a file that file
/// includes directly or through nesting (closure over the DECLARED
/// edges, not the resolution order). The refusal names both absolute
/// paths. The root's closure is everything composed, so the law only
/// bites non-root files; a process the composition does not track (a
/// hand-built config) has no declaring file — vacuous. Existence is
/// [`check_dependencies`]' verdict, unchanged: this pass only bites
/// DECLARED targets the declaring file cannot see.
pub(super) fn check_visibility(
    processes: &BTreeMap<ProcessName, ResolvedProcess>,
    composition: &crate::config::compose::Composition,
) -> Result<(), ConfigError> {
    for (name, node) in processes {
        for instruction in node.presets.values() {
            for dep in instruction
                .depends_on
                .iter()
                .chain(&instruction.conflict_with)
            {
                let (Some(file), Some(dep_file)) =
                    (composition.files.get(name), composition.files.get(dep))
                else {
                    // Untracked by the composition (hand-built): vacuous.
                    continue;
                };
                if file == dep_file || composition.visible_from(file).contains(dep_file) {
                    continue;
                }
                if instruction.conflict_with.contains(dep) {
                    return crate::error::config::ConflictSnafu {
                        message: format!(
                            "{name} ({}) in {} cannot see `{dep}` in {}",
                            instruction.preset,
                            file.display(),
                            dep_file.display()
                        ),
                    }
                    .fail();
                }
                return HiddenDependencySnafu {
                    edge: Box::new(crate::error::config::HiddenEdge {
                        process: name.clone(),
                        dep: dep.clone(),
                        file: file.clone(),
                        dep_file: dep_file.clone(),
                    }),
                }
                .fail();
            }
        }
    }
    Ok(())
}

/// The categories' usage law: a process's `categories:` membership
/// names a category its OWN file's registry must declare — no
/// cross-import, not even from a file the process's file includes
/// (stricter than the dependency visibility law's closure: categories
/// are each file's local vocabulary, the presets precedent). The
/// refusal names the process, the category, and — where the category
/// lives in another file — that file too. Untracked by the
/// composition (a hand-built config): vacuous.
pub(super) fn check_categories(
    processes: &[crate::config::Process],
    composition: &crate::config::compose::Composition,
) -> Result<(), ConfigError> {
    for process in processes {
        if process.categories.is_empty() {
            continue;
        }
        let name = ProcessName::new(process.name.clone());
        let Some(file) = composition.files.get(&name) else {
            continue;
        };
        let Some(registry) = composition.categories.get(file) else {
            continue;
        };
        for category in &process.categories {
            let category = crate::entity::CategoryName::new(category.clone());
            if registry.contains(&category) {
                continue;
            }
            let home = composition
                .categories
                .iter()
                .find_map(|(other, registry)| registry.contains(&category).then(|| other.clone()));
            return ForeignCategorySnafu {
                edge: Box::new(crate::error::config::ForeignCategoryEdge {
                    process: name,
                    category,
                    file: file.clone(),
                    home,
                }),
            }
            .fail();
        }
    }
    Ok(())
}

/// NO CYCLES WITH DEFERRED PROCESSES: if any process `P` declares
/// `deferred: true` on ANY preset AND participates in a cycle in the
/// catalog's union dependency graph (`!cyclic_marks[P].is_empty()`),
/// refuse at normalize time (covering boot, `config verify`, and hot
/// reload). Acyclic chains of deferred deps and deferred processes
/// outside a cycle are allowed.
pub(super) fn check_deferred_cycles(
    processes: &BTreeMap<ProcessName, ResolvedProcess>,
) -> Result<(), ConfigError> {
    let marks = cyclic_marks(processes);
    for (name, node) in processes {
        if !node
            .presets
            .values()
            .any(|instruction| instruction.deferred)
        {
            continue;
        }
        if let Some(cycle_dep) = marks.get(name).and_then(|deps| deps.first()) {
            return DeferredCycleSnafu {
                process: name.clone(),
                cycle_dep: cycle_dep.clone(),
            }
            .fail();
        }
    }
    Ok(())
}

/// THE UNION-GRAPH CYCLIC MARK (daemon-side, one truth): for each
/// process `P`, a dep `D` of `P` is cyclic iff `D` transitively reaches
/// `P` through the UNION of all `depends_on` edges (top-level shorthand
/// and every explicit preset's `depends_on`). Every cycle member marks its
/// in-cycle dep (`A→B→C→A`: A marks B, B marks C, C marks A); a self-dep
/// `A→A` marks itself; unknown deps (absent from the graph keys) are
/// never cyclic. Returned per process in deterministic sorted order.
pub(crate) fn cyclic_marks(
    processes: &BTreeMap<ProcessName, ResolvedProcess>,
) -> HashMap<ProcessName, Vec<ProcessName>> {
    let edges: BTreeMap<ProcessName, BTreeSet<ProcessName>> = processes
        .iter()
        .map(|(name, node)| {
            let union: BTreeSet<ProcessName> = node
                .presets
                .values()
                .flat_map(|instruction| instruction.depends_on.iter().cloned())
                .collect();
            (name.clone(), union)
        })
        .collect();
    cyclic_marks_from_edges(&edges)
}

/// Pure graph core behind [`cyclic_marks`]: given each known process's
/// union dep set, returns for every process the sorted list of deps `D`
/// that transitively reach that process (self-dep `P→P` included;
/// unknown deps not in `edges` never mark).
pub(crate) fn cyclic_marks_from_edges(
    edges: &BTreeMap<ProcessName, BTreeSet<ProcessName>>,
) -> HashMap<ProcessName, Vec<ProcessName>> {
    let mut marks = HashMap::with_capacity(edges.len());
    for (owner, deps) in edges {
        let mut cyclic = Vec::new();
        for dep in deps {
            // Unknown deps are never cyclic (config validation refuses
            // them anyway; the pure helper stays total on partial maps).
            if !edges.contains_key(dep) {
                continue;
            }
            if dep == owner || reaches(edges, dep, owner) {
                cyclic.push(dep.clone());
            }
        }
        marks.insert(owner.clone(), cyclic);
    }
    marks
}

/// Whether `target` is reachable from `start` over one or more directed
/// edges in `edges`.
fn reaches(
    edges: &BTreeMap<ProcessName, BTreeSet<ProcessName>>,
    start: &ProcessName,
    target: &ProcessName,
) -> bool {
    let mut visited: HashSet<&ProcessName> = HashSet::new();
    let mut stack: Vec<&ProcessName> = vec![start];
    while let Some(node) = stack.pop() {
        if !visited.insert(node) {
            continue;
        }
        let Some(neighbors) = edges.get(node) else {
            continue;
        };
        for next in neighbors {
            if next == target {
                return true;
            }
            if edges.contains_key(next) && !visited.contains(next) {
                stack.push(next);
            }
        }
    }
    false
}
