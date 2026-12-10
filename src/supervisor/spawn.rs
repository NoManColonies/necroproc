//! The spawner: one call = one attempt. Expands the launcher fields'
//! inline `$VAR` references (the layered agg — the env layers load in
//! the child-env merge order, so a field expands against the very env
//! the child receives; paths then anchor vs the config dir), resolves
//! the env layers fresh (files re-read every attempt), builds the
//! `CommandBuilder` (cwd, clean-room env, TERM default), opens the pty
//! at the screen's geometry, speaks the daemon banners — the RAISE edge
//! before exec, and the DEATH edge for the endings the watcher
//! witnesses, through [`write_death_banner`] (the screen itself is
//! never reset) — and hands the watcher its `Adopt` payload. The
//! caller — the grimoire's summon path — owns state claims; this
//! module is mechanics only.

use portable_pty::CommandBuilder;
use portable_pty::MasterPty;
use portable_pty::PtySize;
use snafu::ResultExt;

use crate::config::ParsedEnvLayers;
use crate::config::read_env_file;
use crate::config::resolve_env;
use crate::entity::AttemptPump;
use crate::entity::DeathReason;
use crate::entity::LastDeath;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::error::spawn::EnvFileSnafu;
use crate::error::spawn::ExecSnafu;
use crate::error::spawn::MissingVarSnafu;
use crate::error::spawn::PtyOpenSnafu;
use crate::error::spawn::SpawnError;
use crate::error::spawn::WorkingDirSnafu;

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

/// Why this attempt exists — the separator's action reason. Bare summons
/// are always [`RaiseReason::Spawn`]; the rest arrive with the pin verbs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaiseReason {
    /// First raise of the process.
    Spawn,
    /// Re-raise after an intentional death (`Banished`).
    Respawn,
    /// The user's explicit restart (in-place or from `Crashed`).
    ManualRestart,
    /// A preset swap respawning the subtree root.
    PresetSwap,
    /// Restart reviving a `Crashed` process.
    Revive,
    /// A config apply's in-place restart — an execution change in the
    /// selected-and-running preset, or the running preset's name
    /// vanished (the role re-derivation). The cause is the apply,
    /// whatever diffing rule tripped.
    ConfigApply,
    /// The deps-retry cascade: the raise the retry
    /// machinery performs — the node's deps came up (its gate opened)
    /// and the attempt executes. One token for every raise the
    /// cascade performs, the triggering verb's own and the flipped
    /// deps' alike — the mechanism, not the keypress.
    DepsRetry,
    /// A watched file changed under a running attempt:
    /// the per-process file watcher's restart classification landed —
    /// an `env_file` (or a `watchs` entry) feeding the
    /// SELECTED preset of a RUNNING process was edited. ONE token for
    /// the whole watchable family — the separator does not
    /// distinguish which file kind tripped it. The retire ruling
    /// holds: the retiring attempt writes no death banner and records
    /// nothing in `LastDeath` — this raise banner IS the boundary.
    /// Screen content only: `RaiseReason` never rides the wire.
    FileChange,
}

impl RaiseReason {
    /// The separator's reason token (`spawn | respawn |
    /// manual-restart | preset-swap | revive | config-apply |
    /// deps-retry | file-change`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Spawn => "spawn",
            Self::Respawn => "respawn",
            Self::ManualRestart => "manual-restart",
            Self::PresetSwap => "preset-swap",
            Self::Revive => "revive",
            Self::ConfigApply => "config-apply",
            Self::DepsRetry => "deps-retry",
            Self::FileChange => "file-change",
        }
    }
}

/// One completed raise: everything the summon path wires together — the
/// child the watcher adopts, the master the handle owns (its writer is
/// never taken — dropping a taken one injects EOT into the tty),
/// the pump ticket already feeding the screen, and the pid for the
/// summary.
pub struct Raised {
    pub child: Box<dyn portable_pty::Child + Send>,
    pub master: Box<dyn MasterPty + Send>,
    pub pump: AttemptPump,
    pub pid: u32,
}

/// Raise one attempt of `instruction` into `meta`'s screen. The separator
/// lands BEFORE the pump starts (the spawner writes separators only
/// before the pump exists), so ordering on the screen is exact.
///
/// stdin is the pty slave — portable-pty wires it and offers no override
/// (the crate has no stdin knob, and the daemon never takes the
/// master writer, so no input can ever reach a child; a child that reads
/// stdin blocks forever instead of seeing EOF).
pub fn raise(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    attempt: u32,
    reason: RaiseReason,
    progress: Option<&crate::supervisor::progress::Emitter>,
) -> Result<Raised, SpawnError> {
    // THE INLINE EXPANSION — the one
    // moment the config's vocabulary becomes exec vocabulary. Every
    // launcher field's `$VAR`/`${VAR}` references resolve against the
    // layered agg (the env layers load in the child-env merge order, so
    // a preset's own env feeds its own fields); an undefined reference
    // refuses the attempt with the variable NAMED (no empty expansions,
    // no pass-throughs). Then paths anchor against the config dir, and
    // cwd is validated HERE, at attempt time (agreed semantics: a
    // directory that appears later works; a typo surfaces as
    // SpawnFailed). portable-pty would silently fall back to $HOME for
    // a missing dir — never acceptable for a supervisor.
    let plan = spawn_plan(instruction)?;
    if let Some(dir) = plan.cwd.as_deref().filter(|dir| !dir.is_dir()) {
        return WorkingDirSnafu {
            path: dir.to_path_buf(),
        }
        .fail();
    }

    // THE PRE-SPAWN WALK: the process's hook
    // liturgy runs before EVERY raise — bare summon, restart, revive,
    // preset-swap root respawn — and its banners land BEFORE this
    // attempt's spawn separator. The walk returns the bequeathed
    // deltas (empty with no hooks — zero work); a hook failure crashes
    // the whole raise as `PreSpawn`, the `Dying` abort as `Abandoned`.
    // THE SEAM: the liturgy is a streamed walk's `waiting-pre-spawn`
    // stage — a stage the DEP closures never report (their raises run
    // under the merged dep stage; the emitter only rides the target's
    // own raise).
    if let Some(emitter) = progress {
        emitter.waiting_pre_spawn();
    }
    let deltas = super::hooks::run_pre_spawn(
        name,
        meta,
        instruction,
        &plan,
        attempt,
        &std::env::vars().collect(),
    )?;

    // THE DELIVERED ENV: the deltas OVERLAY the
    // expanded, agg'ed env maps — the full spawn-time env ⊕
    // deltas, deltas overriding on shared keys — and THAT runs the
    // final spawn. No displacing: the config's env layers always
    // stand beneath the hooks' contributions, and empty deltas leave
    // the base rule untouched (base ⊕ {} is the base rule). The
    // launcher fields' EXPANSION above used that same agg — one
    // expansion process for every instruction, hooks included.
    let mut env = resolve_attempt_env(&plan)?;
    for (key, value) in deltas {
        env.insert(key, value);
    }

    // Clean-room: the layer stack IS the child env — daemon inherited env
    // as the base, layers merged over it. TERM defaults only when the
    // merged env says nothing; children think they're interactive.
    let mut cmd = CommandBuilder::new(&plan.cmd);
    cmd.args(&plan.args);
    cmd.env_clear();
    for (key, value) in &env {
        cmd.env(key, value);
    }
    if !env.contains_key("TERM") {
        cmd.env("TERM", "xterm-256color");
    }
    if let Some(dir) = plan.cwd.as_deref() {
        cmd.cwd(dir);
    }

    // The spawn stage: the exec window opens — the pty, the separator,
    // the child, the adoption, the check's proof beginning.
    if let Some(emitter) = progress {
        emitter.waiting_spawn();
    }
    let (rows, cols) = {
        // The summon-time inheritance: the process's OWN stored geometry
        // (the watchable the resize verb writes) — a process that has
        // never been resized inherits the layered `[server]` boot
        // default it was seeded with; mixed geometries stay per-process.
        let geometry = meta.geometry.borrow();
        (geometry.rows, geometry.cols)
    };
    let pair = crate::supervisor::pty_alloc::openpty_with_retry(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    })
    .context(PtyOpenSnafu)?;

    write_separator(meta, attempt, reason);

    let mut child =
        crate::supervisor::pty_alloc::exec_with_retry(&*pair.slave, &cmd).context(ExecSnafu {
            cmd: plan.cmd.clone(),
        })?;
    let pid = child
        .process_id()
        .expect("a spawned child always has a pid");

    // The pump owns a reader clone; the handle's master keeps resize
    // rights. THE CHILD IS ALIVE from here: a reader that finally
    // refuses must reap it, not orphan it — the abandoned law (group
    // SIGKILL, reaped, the corpse records spawn_failed with no stray
    // behind it).
    let reader = match crate::supervisor::pty_alloc::reader_with_retry(&*pair.master) {
        Ok(reader) => reader,
        Err(error) => {
            crate::util::signal::signal_group(pid, libc::SIGKILL);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while std::time::Instant::now() < deadline {
                match child.try_wait() {
                    Ok(Some(_)) => break, // reaped
                    Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
                    Err(_) => break,
                }
            }
            return Err(error).context(PtyOpenSnafu);
        }
    };

    // No input path, ever. The master writer is NEVER taken — and
    // this is load-bearing, not an omission: portable-pty's
    // `UnixMasterWriter::drop` injects `\n` + VEOF (Ctrl-D) into the tty,
    // so taking-and-dropping a writer would hand every child a synthetic
    // blank line + EOF on stdin (a shell would exit on it). Never taking
    // one means no write handle exists at all; the master keeps its own
    // fd for resize rights + the teardown SIGHUP.

    let pump = super::pump::start(name, reader, Arc::clone(meta));

    Ok(Raised {
        child,
        master: pair.master,
        pump,
        pid,
    })
}

/// The per-attempt spawn plan: every launcher field expanded and every
/// path anchored. The instruction keeps the config's vocabulary (the
/// wire speaks it); THIS is what actually execs. The env files'
/// PARSED contents ride along — the child-env merge reuses them (one
/// read per attempt, so the expansion env and the child env can never
/// disagree about a file that changed mid-raise).
#[derive(Debug)]
pub(super) struct SpawnPlan {
    pub(super) cmd: String,
    pub(super) args: Vec<String>,
    pub(super) cwd: Option<PathBuf>,
    pub(super) process_file: BTreeMap<String, String>,
    /// The process env map, values EXPANDED (the child receives the
    /// resolved strings, not the `$VAR` forms).
    pub(super) process_env: BTreeMap<String, String>,
    pub(super) preset_file: BTreeMap<String, String>,
    /// The preset env map, values EXPANDED.
    pub(super) preset_env: BTreeMap<String, String>,
}

/// Expand the launcher fields. The expansion env is built IN THE CHILD-ENV MERGE ORDER — each layer
/// joins the agg as it loads, so the env a field sees is the env the
/// child will receive:
///
/// 1. the daemon's inherited env (the agg's base)
/// 2. the process `env_file`: its PATH expands against the agg so far,
///    then its contents join
/// 3. the process `env` map joins
/// 4. the preset `env_file`: path first, then contents — against
///    everything above, so a preset layer feeds its own preset's
///    fields (`$RESPONSE_MSG` in a preset arg resolves from that
///    preset's own env)
/// 5. the preset `env` map joins — the highest layer
/// 6. the launcher fields (`cmd`, every `arg`, `cwd`) expand LAST,
///    against the fully-loaded env
///
/// The path-before-contents rule is what keeps a file from feeding its
/// own path; contents join only LATER expansions (a process file's
/// vars feed the preset layers and the launcher fields, never its own
/// path). Values are taken as-is — no recursive expansion. Paths anchor
/// against the instruction's config dir AFTER expansion.
fn spawn_plan(instruction: &ProcessInstruction) -> Result<SpawnPlan, SpawnError> {
    spawn_plan_with(instruction, std::env::vars().collect())
}

/// [`spawn_plan`] over an explicit daemon env — the pure core, unit-
/// testable without touching the process's own environment.
fn spawn_plan_with(
    instruction: &ProcessInstruction,
    daemon_env: BTreeMap<String, String>,
) -> Result<SpawnPlan, SpawnError> {
    let mut agg = daemon_env;
    let anchor = |field: &'static str,
                  raw: &str,
                  env: &BTreeMap<String, String>|
     -> Result<PathBuf, SpawnError> {
        expand_and_anchor(field, raw, env, &instruction.config_dir)
    };

    // The env layers load in merge order — path, contents, map, layer
    // by layer. The MAPS' values expand SEQUENTIALLY in declaration
    // order (the shell-mimic law): each value sees the agg as of its
    // own position, so `DEF: "$ABC/456"` resolves against ABC's value
    // and a later entry referencing DEF gets the EXPANDED one.
    let process_file = load_env_layer(
        instruction.env.process_env_file.as_deref(),
        &mut agg,
        &anchor,
    )?;
    let process_env = expand_env_map(&instruction.env.process_env, &mut agg)?;
    let preset_file = load_env_layer(
        instruction.env.preset_env_file.as_deref(),
        &mut agg,
        &anchor,
    )?;
    let preset_env = expand_env_map(&instruction.env.preset_env, &mut agg)?;

    // The launcher fields expand LAST — against the child's own env.
    Ok(SpawnPlan {
        cmd: expand_field("cmd", &instruction.cmd, &agg)?,
        args: instruction
            .args
            .iter()
            .enumerate()
            .map(|(index, arg)| expand_field(field_of_args(index), arg, &agg))
            .collect::<Result<Vec<_>, _>>()?,
        cwd: instruction
            .cwd
            .as_deref()
            .map(|raw| anchor("cwd", &raw.to_string_lossy(), &agg))
            .transpose()?,
        process_file,
        process_env,
        preset_file,
        preset_env,
    })
}

/// The path-expansion step the env layers share: expand a field
/// against the given agg, then anchor vs the config dir.
/// Expand one path-bearing field, then anchor the result against the
/// config dir — the shared path rule (launcher fields and hook layers
/// alike: a `$VAR` may hold a relative path; the config-dir rule spans
/// it).
pub(super) fn expand_and_anchor(
    field: &'static str,
    raw: &str,
    env: &BTreeMap<String, String>,
    config_dir: &Path,
) -> Result<PathBuf, SpawnError> {
    let expanded = expand_field(field, raw, env)?;
    Ok(crate::config::anchor_path(
        Path::new(&expanded),
        config_dir,
        &crate::util::paths::home_dir(),
    ))
}

pub(super) type Anchor<'a> =
    dyn Fn(&'static str, &str, &BTreeMap<String, String>) -> Result<PathBuf, SpawnError> + 'a;

/// One env-FILE layer of the sequential expansion: the raw path
/// expands against the agg SO FAR and anchors; the file reads + parses
/// (values RAW, line order — dotenvy's substitution-against-the-daemon-
/// env with silent empties is gone); then every value expands against
/// the agg as of its own line, the EXPANDED result joining both the agg
/// and the returned map. So a file's `$HOME/logs` resolves (the daemon
/// env is the base), file lines chain (a later line may reference an
/// earlier one), and a file value referencing its own layer's env MAP
/// refuses named — the map joins AFTER the file, the sequential law's
/// position order. The path expands BEFORE the contents load — a file
/// cannot feed its own path.
pub(super) fn load_env_layer(
    raw: Option<&Path>,
    agg: &mut BTreeMap<String, String>,
    anchor: &Anchor,
) -> Result<BTreeMap<String, String>, SpawnError> {
    let Some(raw) = raw else {
        return Ok(BTreeMap::new());
    };
    let anchored = anchor("env file", &raw.to_string_lossy(), agg)?;
    let parsed = read_env_file(&anchored).context(EnvFileSnafu {
        path: anchored.clone(),
    })?;
    let mut expanded = BTreeMap::new();
    for (key, raw_value) in parsed.iter() {
        let value = expand_field("env file", raw_value, agg)?;
        expanded.insert(key.clone(), value.clone());
        agg.insert(key.clone(), value);
    }
    Ok(expanded)
}

/// One env MAP layer of the sequential expansion: every value expands
/// against the agg as of its own position (declaration order), the
/// EXPANDED result joins both the agg and the returned map — the child
/// receives resolved strings, and later entries (and layers) reference
/// the expanded form.
pub(super) fn expand_env_map(
    map: &crate::config::EnvMap,
    agg: &mut BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, SpawnError> {
    let mut expanded = BTreeMap::new();
    for (key, raw) in map.iter() {
        let value = expand_field("env", raw, agg)?;
        expanded.insert(key.clone(), value.clone());
        agg.insert(key.clone(), value);
    }
    Ok(expanded)
}

/// The args error names the element (`args[3]`), not just the field.
pub(super) fn field_of_args(index: usize) -> &'static str {
    // The leak-free bound: args lists are config-bounded and small; the
    // common indices (0..=8) cover every real invocation and stay
    // 'static.
    const SMALL: [&str; 9] = [
        "args[0]", "args[1]", "args[2]", "args[3]", "args[4]", "args[5]", "args[6]", "args[7]",
        "args[8]",
    ];
    SMALL.get(index).copied().unwrap_or("args")
}

/// One field's expansion; a failure names the field, the pattern as
/// written, and the first missing variable.
pub(super) fn expand_field(
    field: &'static str,
    raw: &str,
    env: &BTreeMap<String, String>,
) -> Result<String, SpawnError> {
    match crate::config::expand(raw, env) {
        Ok(value) => Ok(value),
        Err(missing) => MissingVarSnafu {
            field,
            pattern: raw.to_string(),
            var: missing.var,
        }
        .fail(),
    }
}

/// The child env, resolved fresh: the SAME parsed file maps the
/// expansion agg loaded (one read per attempt — the env the fields
/// expanded against is the env the child receives), merged over the
/// daemon's current inherited env by [`resolve_env`]'s documented
/// order.
fn resolve_attempt_env(plan: &SpawnPlan) -> Result<BTreeMap<String, String>, SpawnError> {
    let daemon_env: BTreeMap<String, String> = std::env::vars().collect();
    Ok(resolve_env(
        &ParsedEnvLayers {
            process_file: plan.process_file.clone(),
            process_env: plan.process_env.clone(),
            preset_file: plan.preset_file.clone(),
            preset_env: plan.preset_env.clone(),
        },
        &daemon_env,
    ))
}

/// The spawn separator (the RAISE edge): a dimmed boundary line fed
/// through the NORMAL parser path under one lock hold (feed + broadcast
/// — the pump's contract), so every SSE client receives it with zero
/// protocol changes and the no-gaps rule holds for banners too. The
/// screen itself is never reset. The DEATH edge is
/// [`write_death_banner`] — the daemon talks at both ends of an attempt,
/// never inside one. The voice itself is [`ProcessMetadata::write_banner`]
/// (the screen is the metadata's, and so is the speech
/// onto it — the resize edge speaks through the same mouth).
fn write_separator(meta: &Arc<ProcessMetadata>, attempt: u32, reason: RaiseReason) {
    meta.write_banner(&format!("spawn #{attempt} ({})", reason.as_str()));
}

/// The death banner: the daemon's closing edge for an attempt
/// it WITNESSED ending. Same dim line, same feed path, same lock hold —
/// `attach` and the TUI see it with zero protocol change. The caller
/// owns the ordering — the pump is JOINED first, so the banner lands
/// after the last child byte — and the two sites partition every death
/// ([`crate::supervisor::watcher`]'s `detect_death` speaks the
/// self-exits, its `Kill` arm the kill-owned endings), so exactly ONE
/// banner lands per death. A restart or a preset swap — a transition,
/// not a death — writes NOTHING here: the fresh attempt's raise banner
/// is the boundary, and two daemon lines back-to-back is noise. The
/// banner's twin
/// record — [`LastDeath`] on the metadata — is written by this same
/// stroke, so the summary row's `last death` fact is the banner the
/// operator saw, never a rival telling.
pub(super) fn write_death_banner(meta: &Arc<ProcessMetadata>, attempt: u32, reason: DeathReason) {
    *meta.last_death.lock() = Some(LastDeath { attempt, reason });
    meta.write_banner(&reason.body(attempt));
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;
    use std::time::Instant;

    use super::RaiseReason;
    use super::raise;
    use crate::entity::EnvLayers;
    use crate::entity::PresetName;
    use crate::entity::ProcessInstruction;
    use crate::entity::ProcessMetadata;
    use crate::entity::ProcessName;

    const NAME: &str = "testling";

    fn instruction(cmd: &str, args: &[&str]) -> ProcessInstruction {
        ProcessInstruction {
            process: ProcessName::new(NAME),
            preset: PresetName::new("default"),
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
            stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
            snapshot_file: None,
            pre_spawn: Vec::new(),
            postmortem: Vec::new(),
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

    use super::spawn_plan_with;
    use crate::config::EnvMap;
    use crate::error::spawn::SpawnError;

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
        let plan = spawn_plan_with(&layered, daemon).expect("the plan builds");
        assert_eq!(plan.cmd, "from-process/preset/preset/daemon-own");

        // THE PRESET-ONLY CASE: a variable defined ONLY in the preset
        // env resolves — the layered expansion's whole point.
        let mut preset_only = instruction("$NECRO9_PRESET_ONLY", &[]);
        preset_only
            .env
            .preset_env
            .set("NECRO9_PRESET_ONLY", "preset");
        let plan = spawn_plan_with(&preset_only, daemon_env(&[])).expect("the plan builds");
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
        let plan = spawn_plan_with(&chain, daemon_env(&[])).expect("the plan builds");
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
        let err = spawn_plan_with(&forward, daemon_env(&[])).unwrap_err();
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
        let plan = spawn_plan_with(&raw, daemon).expect("the plan builds");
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
        let err = spawn_plan_with(&raw, daemon_env(&[])).unwrap_err();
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
        let plan = spawn_plan_with(&raw, daemon_env(&[])).expect("the plan builds");
        assert_eq!(plan.cmd, "file-loaded");

        // The file-only variable still cannot feed its own path: the
        // path expands BEFORE the contents merge.
        let mut raw = instruction("/bin/true", &[]);
        raw.config_dir = dir.clone();
        raw.env.process_env_file = Some(PathBuf::from("$NECRO9_FROM_FILE/other.env"));
        let err = spawn_plan_with(&raw, daemon_env(&[])).unwrap_err();
        match err {
            SpawnError::MissingVar { var, .. } => assert_eq!(var, "NECRO9_FROM_FILE"),
            other => panic!("the file-only variable refuses its own path: {other:?}"),
        }
        std::fs::remove_dir_all(&dir).expect("clean the temp dir");
    }

    /// The refusal names the variable, the field, and the pattern as
    /// written — and NOTHING spawned (the plan precedes the separator).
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
        // The attempt never lived: no separator, no state move.
        assert!(
            !meta.screen.lock().screen().contents().contains("spawn #1"),
            "nothing spoke — the refusal precedes the raise edge"
        );
    }

    /// Per-element expansion: every arg resolves independently; a
    /// literal arg passes through byte-for-byte.
    #[test]
    fn every_arg_expands_independently() {
        let mut instruction = instruction("/bin/echo", &["${NECRO9_BRACED}x", "literal", "$N"]);
        instruction.env.process_env.set("NECRO9_BRACED", "braced");
        instruction.env.process_env.set("N", "bare");
        let plan = spawn_plan_with(&instruction, daemon_env(&[])).expect("the plan builds");
        assert_eq!(plan.args, ["bracedx", "literal", "bare"]);
    }

    /// Paths anchor against the config dir AFTER expansion — a variable
    /// may hold a relative path and the config-dir rule still spans it;
    /// an already-absolute result passes through; a STATIC path anchors
    /// exactly as it always did.
    #[test]
    fn paths_anchor_after_expansion() {
        let dir = std::env::temp_dir().join(format!("necro9-anchor-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).expect("create the temp dir");
        std::fs::write(dir.join("sub/conf.env"), "PROCESS_FILE=yes\n")
            .expect("write the process env file");
        std::fs::write(dir.join("static.env"), "PRESET_FILE=yes\n")
            .expect("write the preset env file");
        let mut raw = instruction("/bin/true", &[]);
        raw.config_dir = dir.clone();
        raw.cwd = Some(PathBuf::from("$NECRO9_SUB/rel"));
        raw.env.process_env_file = Some(PathBuf::from("$NECRO9_SUB/conf.env"));
        raw.env.preset_env_file = Some(PathBuf::from("static.env"));

        // The path var rides the DAEMON env: an env_file path expands
        // before its own layer's map joins — the sequential law.
        let plan =
            spawn_plan_with(&raw, daemon_env(&[("NECRO9_SUB", "sub")])).expect("the plan builds");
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
        // at spawn time (no disk touch — the anchor is pure).
        let mut tilde = instruction("/bin/true", &[]);
        tilde.cwd = Some(PathBuf::from("~/somewhere"));
        let plan = spawn_plan_with(&tilde, daemon_env(&[])).expect("the plan builds");
        let expected = crate::util::paths::home_dir().join("somewhere");
        assert_eq!(plan.cwd, Some(expected));
        std::fs::remove_dir_all(&dir).expect("clean the temp dir");
    }
}
