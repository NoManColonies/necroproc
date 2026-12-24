//! The hook runner: the preset's liturgies — its
//! own little scripts, exec'd on the process's screen between the
//! daemon's stamped separators. The `pre_spawn` walk runs before the
//! command on EVERY raise; the `postmortem` walk runs after every
//! WITNESSED death (including a retirement followed by a refused
//! deps gate). The book-ends flank the pair: the `before_init` walk is
//! the BIRTH GATE (the body's init speech inside the raise, before
//! the pre-spawn stage, on the birth voices — the preset swap's raise
//! among them — a failure crashes the whole birth as
//! `before-init-failed`), and the `post_cleanup` walk
//! is the ENDING's (riding every `banish()` unconditionally — after
//! the postmortem on a witnessed kill, alone on a quiet corpse; and
//! riding a preset swap as the RETIRING era's ending, between its
//! kill and the fresh birth, the verb's seat carrying the old body;
//! failure is warn-and-continue — or, on a hook configured
//! `failure_mode: abort`, one walk-abort separator then the HOOK
//! list stops (the banish itself completes regardless; see
//! `consult_failure_mode`). A
//! preset swap swaps all four liturgies — and walks the arc: the old
//! body's ending, then the new body's init at the raise's gate. The execution shape is
//! the managed command's CARE with plain pipes: no
//! PTY (the pty/session/pump machinery mirrors children's screens;
//! hooks have none — this runner feeds their speech to the separators
//! itself: the screen voice STREAMS its lines to the glass as they
//! arrive, the consumed voices settle their capture after the run),
//! stdin dead unless a predecessor pipes to it (the chain law,
//! below), stdout + stderr piped.
//!
//! Every hook runs in its OWN process group (`setsid`, the house
//! discipline — pgid == pid): `.output()`-style waits block on EOF, so
//! a hook that daemonizes a pipe-holding grandchild would hang the
//! wait — the group makes the `Dying` abort a real group-kill that
//! takes the grandchild too, and the same group-kill is what a
//! `timeout` uses. `timeout` and `Dying` race harmlessly — whichever
//! lands first group-kills.
//!
//! THE STDOUT VOICES (`stdout_piped_to`): `screen` — the default —
//! is a plain script, BOTH channels STREAMING between the separators
//! line-by-line as they arrive (a tee: the capture continues beside
//! the stream, so a timed-out hook's spoken prefix STANDS, and the
//! ok/failure settles never re-dump what already spoke) and nothing
//! parsed; `env_bequest` consumes stdout as protocol (env
//! lines: plain `KEY=VALUE` or `export KEY=VALUE` forms), diffed
//! against the env the hook was actually SENT, and only the DELTAS
//! bequeathed; `stdin` pipes the captured stdout into the NEXT
//! process's stdin — the next pre-spawn hook, or the main command
//! when the hook is the walk's last: there the bytes are its whole
//! stdin, a pipe closed behind them (never typed through the tty line
//! discipline — no echo, no line cap, a real EOF). Deltas accumulate
//! across the walk (hook N sees hook N−1's deltas in its env); the
//! main command then runs
//! on the FULL spawn-time env ⊕ the accumulated deltas — the deltas
//! OVERLAY the expanded, agg'ed env maps, never displacing them (the
//! config's env layers always stand beneath the hooks' contributions;
//! empty deltas leave the base rule untouched — base ⊕ {} is the base
//! rule). Junk bequest lines warn and are skipped, the lines that
//! parse apply. THE CHAIN LAWS: a hook's stdin stays dead unless the
//! previous hook pipes to it (the feed rides its own thread — the
//! drains never block on it; an unread pipe dies EPIPE with the
//! hook); a successful `stdin` hook's stdout is CONSUMED, not echoed
//! (the ok separator's tail says so) while stderr keeps its echo; a
//! failed CONSUMED-voice hook echoes both channels after the ending
//! — failures are self-debugging, and the raise crashes before any
//! next process could read — while a failed `screen`-voice hook
//! needs no echo at all (its channels streamed live as they
//! arrived). `stdin` is PRE-SPAWN ONLY: a postmortem hook with it
//! refuses at config load (nothing follows a dead child).
//!
//! The hook's own run goes through the SAME env expansion process as
//! any other instruction: the full spawn agg (daemon ⊕ the walk's
//! four expanded env maps — the raise's plan for pre-spawn, freshly
//! re-loaded from the dead attempt's selection for postmortem) ⊕ the
//! deltas so far ⊕ hook `env_files` ⊕ hook `env` (file then map, map
//! wins — the main command's own convention), built by exactly the
//! env merge law ([`super::spawn`]'s layer loaders); its launcher
//! fields expand last against that same agg.
//!
//! THE DEATH DIFFERENCE: a pre-spawn failure crashes the whole raise
//! (`pre_spawn_failed`) and the state watch can abort the walk mid-hook
//! (a kill landing while the raise walks — the group-kill escape
//! hatch). A postmortem walk fires AFTER the death banner with the
//! state already landed — nothing a hook does can move it — so no
//! abort watches the state (a hook's `timeout` is its only bound), and
//! a failure is warn-and-continue — unless the failed hook's
//! `failure_mode` is `abort`, which lands the failure banner, speaks
//! one walk-abort separator, and stops the HOOK list (the lifecycle
//! state is untouched either way). Its context vars gain
//! `NECROPROC_DEATH_REASON`, including `deps-failed` when the gate
//! refused after retirement. THE BOOK-ENDS inherit both
//! postures by their stage: a `before_init` walk runs mid-raise (the
//! `Rising` abort watches it; a failure crashes the birth) with no
//! death reason in its env, and a `post_cleanup` walk runs mid-banish
//! (detached; a failure warns and the banish completes — `abort`
//! stops only the hook list, never the ending) with none
//! either — the ending's walk needs no verdict, only the last rites.
//! Both take [`LifecycleHook`]s — plain scripts, the screen voice is
//! their only voice, so they stream live from birth. A task's
//! `before_init` hooks are the exception: they ride the pre-spawn
//! body as `Startup::TaskInit`, pipes and bequest included, under
//! the book-end's banners and `BeforeInit` failure.

mod build;
mod run;

use build::HookFields;
use build::build_hook;
use run::postmortem_prep;
use run::run_one_hook;
use run::settle_ok_hook;

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::Duration;

use crate::entity::DeathReason;
use crate::entity::HookFailureMode;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::entity::StdoutPipe;
use crate::entity::duration::humanize;
use crate::error::spawn::AbandonedSnafu;
use crate::error::spawn::BeforeInitSnafu;
use crate::error::spawn::PreSpawnSnafu;
use crate::error::spawn::SpawnError;

use super::spawn::SpawnPlan;

mod lifecycle;
pub(super) use lifecycle::HealthyHooks;
pub(super) use lifecycle::run_on_restart;

#[cfg(test)]
mod tests;

/// The walk's identity facts — the context vars' source and every
/// hook build's first argument. `death_reason` is `Some` exactly for
/// a postmortem walk (the death that triggered it).
struct HookFacts<'a> {
    name: &'a ProcessName,
    attempt: u32,
    death_reason: Option<&'a str>,
}

/// One hook, fully resolved: the exec vocabulary — every field
/// expanded, every path anchored (or the process's resolved cwd
/// adopted), the execution env assembled layer by layer — plus the
/// hook's OWN secret references, AS WRITTEN (names and env names,
/// never a value: the read is the run's own last stroke).
#[derive(Debug)]
pub(super) struct BuiltHook {
    cmd: String,
    args: Vec<String>,
    cwd: Option<PathBuf>,
    env: BTreeMap<String, String>,
    secrets: Vec<crate::entity::SecretRef>,
}

/// How one hook's run ended. `Exited` is the hook's own ending; the
/// other two are the daemon's group-kills.
#[derive(Debug)]
enum HookEnding {
    /// The script ran to completion (any exit code).
    Exited(ExitStatus),
    /// Its `timeout` landed: the group was killed.
    TimedOut(Duration),
    /// The state left the walk's command mark — the killer owns
    /// the ending; the group was killed so the walk can stop.
    Abandoned,
}

/// One executed hook: its ending plus both captured channels.
struct HookRun {
    ending: HookEnding,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// What the hook's wait loop watches the lifecycle state FOR — the
/// two walks' different relationship to the state.
#[derive(Clone, Copy)]
pub(super) enum Watch {
    /// A raise's walk: the attempt holds `Rising`, and the state
    /// LEAVING it (a kill landing mid-walk) aborts — the group-kill
    /// escape hatch, the ending owned by the killer.
    Rising,
    /// A restart gate is preempted if its command mark moves.
    Restart,
    /// The same gate at the head of a commanded dependency retry.
    Retry,
    /// A detached readiness hook may finish across a restart, but a
    /// stop or shutdown cancels it so it cannot keep the daemon alive.
    UntilBanish,
    /// A death's walk: the state has already landed (that is WHY the
    /// walk is running) and nothing a hook does can move it — no
    /// abort watches anything. A hook's own `timeout` is its only
    /// bound, so a walk inside the shutdown settle finishes.
    Detached,
}

impl Watch {
    fn holds(self, state: &State) -> bool {
        match self {
            Self::Rising => matches!(state, State::Rising),
            Self::Restart => matches!(state, State::Restarting | State::SwappingPreset(_)),
            Self::Retry => matches!(state, State::RetryingDeps),
            Self::UntilBanish => !matches!(state, State::Dying | State::Banished),
            Self::Detached => true,
        }
    }
}

/// The pre-spawn walk's yield: the accumulated bequest deltas, plus
/// the LAST hook's stdout when it piped (`stdout_piped_to: stdin` at
/// the walk's end) — the main command's stdin bytes.
pub(super) type PreSpawnYield = (BTreeMap<String, String>, Option<Vec<u8>>);

/// The stage a startup walk speaks: a process's `pre_spawn` liturgy,
/// or a task's `before_init` hooks riding the same body. The stage
/// owns the banners' label and the failure's variant and nothing
/// else — the pipes, the bequest and the chain are one law.
#[derive(Clone, Copy)]
pub(super) enum Startup {
    PreSpawn,
    TaskInit,
}

/// The spawn-time agg — daemon ⊕ the plan's four expanded env maps
/// (process file, process map, preset file, preset map, in merge
/// order), its `PWD` set to the plan's EFFECTIVE directory (121 — the
/// declared one, else where the chain's `PWD` pointed; the opening
/// made it always-some) and its `DAEMON_PWD` riding the daemon env.
/// The raise-time walks' shared base: a hook is any other
/// instruction, its fields expanding against the same agg the main
/// command's launcher fields expanded against.
pub(super) fn spawn_agg_base(
    daemon_env: &BTreeMap<String, String>,
    plan: &SpawnPlan,
) -> BTreeMap<String, String> {
    let mut base = daemon_env.clone();
    for (key, value) in &plan.process_file {
        base.insert(key.clone(), value.clone());
    }
    for (key, value) in &plan.process_env {
        base.insert(key.clone(), value.clone());
    }
    for (key, value) in &plan.preset_file {
        base.insert(key.clone(), value.clone());
    }
    for (key, value) in &plan.preset_env {
        base.insert(key.clone(), value.clone());
    }
    // THE EFFECTIVE `PWD` (121): the plan's cwd is the declared
    // resolution or the chain's fallback — always present under the
    // opening; a hook without its own `cwd` runs where it points.
    if let Some(dir) = plan.cwd.as_deref() {
        base.insert(String::from("PWD"), dir.to_string_lossy().into_owned());
    }
    base
}

/// The pre-spawn stage of `run_startup`, for the walk's unit pins.
#[cfg(test)]
pub(super) fn run_pre_spawn(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    plan: &SpawnPlan,
    attempt: u32,
    daemon_env: &BTreeMap<String, String>,
) -> Result<PreSpawnYield, SpawnError> {
    run_startup(
        name,
        meta,
        instruction,
        plan,
        attempt,
        daemon_env,
        Startup::PreSpawn,
    )
}

/// THE STARTUP WALK: every hook in order, its deltas accumulating,
/// its stdout — when it pipes — carried to the NEXT hook's stdin (or,
/// past the last hook, returned for the main command's stdin).
/// Any hook failure (non-zero exit, the script refusing to spawn, its
/// timeout) crashes the WHOLE raise — `Err(PreSpawn)` on a process's
/// stage, the raise landing `Crashed(PreSpawnFailed)` and revives
/// re-walking the liturgy; `Err(BeforeInit)` on a task's. The
/// `Dying` abort (the state leaving `Rising` mid-walk) returns
/// `Err(Abandoned)` — the killer owns the ending, nothing here speaks
/// a crash over it. No hooks → an empty delta set, no bytes, zero
/// work: the caller keeps yesterday's env rule byte-for-byte.
pub(super) fn run_startup(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    plan: &SpawnPlan,
    attempt: u32,
    daemon_env: &BTreeMap<String, String>,
    stage: Startup,
) -> Result<PreSpawnYield, SpawnError> {
    let hooks = &instruction.pre_spawn;
    if hooks.is_empty() {
        return Ok((BTreeMap::new(), None));
    }

    // The hook base: THE FULL SPAWN-TIME AGG — daemon ⊕ the plan's four
    // expanded env maps (process file, process map, preset file,
    // preset map, in merge order). A hook is any other instruction:
    // its fields expand against the same agg the main command's
    // launcher fields expanded against, and the bequest deltas will
    // overlay this same map for the delivered env. The before_init
    // walk shares the law verbatim (one base builder, two raise-time
    // walks).
    let base = spawn_agg_base(daemon_env, plan);

    let facts = HookFacts {
        name,
        attempt,
        death_reason: None,
    };
    let mut deltas: BTreeMap<String, String> = BTreeMap::new();
    // THE CHAIN: the previous hook's stdout when it pipes — hook N's
    // feed is hook N−1's capture; past the last hook the carry is the
    // return, headed for the main command's stdin.
    let mut carried: Option<Vec<u8>> = None;
    let label = match stage {
        Startup::PreSpawn => "pre-spawn",
        Startup::TaskInit => "before-init",
    };
    for (index, hook) in hooks.iter().enumerate() {
        let number = index + 1;
        let failure = |detail: String| {
            meta.write_banner(&format!("{label} #{number} failed ({detail})"));
            let cmd = hook.cmd.clone();
            match stage {
                Startup::PreSpawn => PreSpawnSnafu {
                    index: number,
                    cmd,
                    detail,
                }
                .build(),
                Startup::TaskInit => BeforeInitSnafu {
                    index: number,
                    cmd,
                    detail,
                }
                .build(),
            }
        };
        let built = match build_hook(
            &facts,
            hook,
            &base,
            &deltas,
            &instruction.config_dir,
            plan.cwd.as_deref(),
        ) {
            Ok(built) => built,
            Err(err) => return Err(failure(err.to_string())),
        };

        // The start separator — the daemon signs the edges, the hook
        // speaks between them.
        meta.write_banner(&format!("{label} #{number}: {}", argv_line(&built)));

        let run = run_one_hook(
            meta,
            &built,
            hook.timeout(),
            Watch::Rising,
            carried.take(),
            hook.stdout_piped_to,
        );
        match run.ending {
            HookEnding::Abandoned => {
                meta.write_banner(&format!("{label} #{number} aborted"));
                return Err(AbandonedSnafu {
                    detail: format!("{label} hook #{number} was aborted mid-run"),
                }
                .build());
            }
            HookEnding::TimedOut(window) => {
                return Err(failure(format!("timeout after {}", humanize(window))));
            }
            HookEnding::Exited(status) if status.success() => {
                settle_ok_hook(
                    &facts,
                    meta,
                    &format!("{label} #{number}"),
                    hook.stdout_piped_to,
                    &run,
                    &built,
                    &mut deltas,
                );
                // A piping hook's stdout is the next process's stdin —
                // the walk carries it; every other voice leaves nothing
                // to carry (echoed or eaten).
                carried = match hook.stdout_piped_to {
                    StdoutPipe::Stdin => Some(run.stdout),
                    StdoutPipe::Screen | StdoutPipe::EnvBequest => None,
                };
            }
            HookEnding::Exited(status) => {
                let detail = match status.code() {
                    Some(code) => format!("exit {code}"),
                    None => String::from("killed by signal"),
                };
                // A failed hook's channels echo either way — failures
                // are self-debugging, and the raise crashes before any
                // next process could have read the pipe. THE SCREEN
                // VOICE already spoke — its channels streamed live;
                // re-dumping would double them. The consumed voices
                // keep the failure echo (they never streamed).
                if !matches!(hook.stdout_piped_to, StdoutPipe::Screen) {
                    meta.write_output(&run.stdout);
                    meta.write_output(&run.stderr);
                }
                return Err(failure(detail));
            }
        }
    }
    Ok((deltas, carried))
}

/// THE POSTMORTEM WALK: the dead attempt's `postmortem`
/// hooks, in order, after the death banner. The SAME runner as the
/// pre-spawn walk — execution shape, channels, separators, expansion —
/// with the death's own differences:
///
/// - The walk fires AFTER the death banner with the state already
///   landed — nothing a hook does can move it (the caller owns the
///   adjacency; every site passes the banner's own attempt number).
/// - A failure is warn-and-continue — the walk goes on to the next
///   hook, the lifecycle state is untouched — unless the failed
///   hook's `failure_mode` is `abort`: the failure banner lands
///   (failures stay self-debugging), one `postmortem aborted (#N)`
///   separator speaks, and the remaining hooks never do. The walk's
///   caller rides after it regardless — the post_cleanup walk behind
///   an aborted postmortem runs whole.
/// - No abort watches the state (`Detached`) — a hook's `timeout` is
///   its only bound, so a walk inside the shutdown settle always
///   finishes and the snapshots carry its lines.
/// - The context vars gain `NECROPROC_DEATH_REASON` (the banner's own
///   words).
///
/// The hook base is the FULL agg law rebuilt for a dead attempt: the
/// daemon env (122: the inherited environment with THE SERVER LAYER
/// folded — resolved fresh for this walk, never cached) ⊕ the dead
/// attempt's own four layers (the selection is
/// still the dead attempt's at every walk site — `banish` clears it
/// after). The `env_bequest` voice keeps its channel semantics
/// (protocol stdout, never echoed) but bequeaths nothing beyond the
/// walk: the deltas feed later hooks' field expansion and die with the
/// walk — the child is dead, there is no env left to deliver. The
/// `stdin` voice cannot appear here (the config refuses it at load —
/// nothing follows a dead child).
pub(super) fn run_postmortem(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    attempt: u32,
    death: DeathReason,
    daemon_env: &BTreeMap<String, String>,
    daemon_cwd: Option<&Path>,
) {
    // The current selection (the new body after a swap) survives the
    // death at every walk site (a corpse keeps its revive target; a
    // kill clears it only in `banish`, after this walk).
    let Some(instruction) = meta.selection.borrow().clone() else {
        return;
    };
    let hooks = &instruction.postmortem;
    if hooks.is_empty() {
        return;
    }

    let (base, default_cwd) = match postmortem_prep(&instruction, daemon_env.clone(), daemon_cwd) {
        Ok(prep) => prep,
        Err(err) => {
            meta.write_banner(&format!("postmortem failed ({err})"));
            tracing::warn!(
                %name,
                "the postmortem walk could not prepare its env — skipped: {err}"
            );
            return;
        }
    };

    let reason = death.as_words();
    let facts = HookFacts {
        name,
        attempt,
        death_reason: Some(&reason),
    };
    let mut deltas: BTreeMap<String, String> = BTreeMap::new();
    for (index, hook) in hooks.iter().enumerate() {
        let number = index + 1;
        let built = match build_hook(
            &facts,
            hook,
            &base,
            &deltas,
            &instruction.config_dir,
            default_cwd.as_deref(),
        ) {
            Ok(built) => built,
            Err(err) => {
                meta.write_banner(&format!("postmortem #{number} failed ({err})"));
                tracing::warn!(
                    %name,
                    hook = number,
                    "postmortem hook could not build — skipped: {err}"
                );
                continue;
            }
        };

        // The start separator — the daemon signs the edges, the hook
        // speaks between them.
        meta.write_banner(&format!("postmortem #{number}: {}", argv_line(&built)));
        // No feed: the walk has no predecessor to carry from (and a
        // postmortem hook piping onward refuses at config load).
        let run = run_one_hook(
            meta,
            &built,
            hook.timeout(),
            Watch::Detached,
            None,
            hook.stdout_piped_to,
        );
        match run.ending {
            // Unreachable under `Detached` — nothing watches the state
            // mid-walk. A warned skip anyway: never a crash over a
            // hook.
            HookEnding::Abandoned => {
                meta.write_banner(&format!("postmortem #{number} failed (aborted)"));
                tracing::warn!(%name, hook = number, "postmortem hook was aborted mid-run");
                continue;
            }
            HookEnding::TimedOut(window) => {
                let detail = format!("timeout after {}", humanize(window));
                meta.write_banner(&format!("postmortem #{number} failed ({detail})"));
                tracing::warn!(%name, hook = number, "postmortem hook timed out: {detail}");
                if consult_failure_mode(name, meta, "postmortem", number, hook.failure_mode) {
                    break;
                }
                continue;
            }
            HookEnding::Exited(status) if status.success() => {
                settle_ok_hook(
                    &facts,
                    meta,
                    &format!("postmortem #{number}"),
                    hook.stdout_piped_to,
                    &run,
                    &built,
                    &mut deltas,
                );
            }
            HookEnding::Exited(status) => {
                let detail = match status.code() {
                    Some(code) => format!("exit {code}"),
                    None => String::from("killed by signal"),
                };
                // A failed hook's channels echo either way — failures
                // are self-debugging. THE SCREEN VOICE already spoke —
                // its channels streamed live; re-dumping would double
                // them. The consumed voices keep the failure echo.
                if !matches!(hook.stdout_piped_to, StdoutPipe::Screen) {
                    meta.write_output(&run.stdout);
                    meta.write_output(&run.stderr);
                }
                meta.write_banner(&format!("postmortem #{number} failed ({detail})"));
                tracing::warn!(%name, hook = number, "postmortem hook failed: {detail}");
                if consult_failure_mode(name, meta, "postmortem", number, hook.failure_mode) {
                    break;
                }
                continue;
            }
        }
    }
}

/// THE BIRTH GATE'S WALK: the birth body's `before_init` hooks, in
/// order, inside the raise — after the plan build, before the
/// pre-spawn stage (the birth's first speech on the glass). The SAME
/// runner as the pre-spawn walk — execution shape, channels,
/// separators, expansion — with the gate's own differences:
///
/// - The hooks are [`crate::entity::LifecycleHook`]s — plain scripts,
///   no stdout voices, so no deltas accumulate and no stdin is ever
///   fed; the screen voice is the only voice and the lines STREAM live.
/// - The base is the pre-spawn agg (daemon ⊕ the plan's four layers —
///   [`spawn_agg_base`], the same law verbatim); the context vars are
///   `NECROPROC_PROCESS` + `NECROPROC_ATTEMPT` (the attempt the birth
///   raises — no death reason; a birth is not a death).
/// - A failure — non-zero exit, the script refusing to spawn, its
///   timeout — crashes the WHOLE birth: `Err(BeforeInit)`, the raise
///   lands `Crashed(BeforeInitFailed)` and a revive re-runs the gate.
/// - The `Rising` abort watches the walk (the birth holds `Rising`):
///   a kill landing mid-walk group-kills and returns
///   `Err(Abandoned)` — the killer owns the ending.
///
/// The caller owns the trigger law (which reasons speak at all — the
/// pure [`crate::supervisor::spawn`] predicate beside `raise`); this
/// walk runs whenever it is called.
pub(super) fn run_before_init(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    plan: &SpawnPlan,
    attempt: u32,
    daemon_env: &BTreeMap<String, String>,
) -> Result<(), SpawnError> {
    let hooks = &instruction.before_init;
    if hooks.is_empty() {
        return Ok(());
    }

    let base = spawn_agg_base(daemon_env, plan);
    let facts = HookFacts {
        name,
        attempt,
        death_reason: None,
    };
    // Plain scripts: no bequest voice exists on a book-end hook, so
    // the delta set is born empty and stays that way — the walks'
    // build law still takes it (one body, both structs).
    let no_deltas = BTreeMap::new();
    for (index, hook) in hooks.iter().enumerate() {
        let number = index + 1;
        let built = match build_hook(
            &facts,
            hook,
            &base,
            &no_deltas,
            &instruction.config_dir,
            plan.cwd.as_deref(),
        ) {
            Ok(built) => built,
            Err(err) => {
                meta.write_banner(&format!("before-init #{number} failed ({err})"));
                return Err(BeforeInitSnafu {
                    index: number,
                    cmd: hook.cmd.clone(),
                    detail: err.to_string(),
                }
                .build());
            }
        };

        // The start separator — the daemon signs the edges, the hook
        // speaks between them.
        meta.write_banner(&format!("before-init #{number}: {}", argv_line(&built)));

        let run = run_one_hook(
            meta,
            &built,
            hook.timeout,
            Watch::Rising,
            None,
            StdoutPipe::Screen,
        );
        match run.ending {
            HookEnding::Abandoned => {
                meta.write_banner(&format!("before-init #{number} aborted"));
                return Err(AbandonedSnafu {
                    detail: format!("before-init hook #{number} was aborted mid-run"),
                }
                .build());
            }
            HookEnding::TimedOut(window) => {
                let detail = format!("timeout after {}", humanize(window));
                meta.write_banner(&format!("before-init #{number} failed ({detail})"));
                return Err(BeforeInitSnafu {
                    index: number,
                    cmd: hook.cmd.clone(),
                    detail,
                }
                .build());
            }
            HookEnding::Exited(status) if status.success() => {
                let mut deltas = BTreeMap::new();
                settle_ok_hook(
                    &facts,
                    meta,
                    &format!("before-init #{number}"),
                    StdoutPipe::Screen,
                    &run,
                    &built,
                    &mut deltas,
                );
            }
            HookEnding::Exited(status) => {
                let detail = match status.code() {
                    Some(code) => format!("exit {code}"),
                    None => String::from("killed by signal"),
                };
                // The screen voice already spoke — its channels
                // streamed live; re-dumping would double them. The
                // gate crashes the birth.
                meta.write_banner(&format!("before-init #{number} failed ({detail})"));
                return Err(BeforeInitSnafu {
                    index: number,
                    cmd: hook.cmd.clone(),
                    detail,
                }
                .build());
            }
        }
    }
    Ok(())
}

/// THE ENDING'S WALK: the ended attempt's `post_cleanup` hooks, in
/// order, riding the `banish()` site — UNCONDITIONALLY, never nested
/// in the postmortem walk. Every entry into `Banished` passes here:
/// after the postmortem on a witnessed unpin-kill, ALONE on a quiet
/// corpse-banish; covering unpin, stop, the prune cascade, and the
/// config sync's removal face. Never on crashes (a corpse holds, no
/// banish) and never during restarts (the kill leg skips `banish()`).
/// The SAME runner as the postmortem walk — execution shape,
/// channels, separators, expansion, the prep law — with the ending's
/// own differences:
///
/// - The hooks are [`crate::entity::LifecycleHook`]s — plain scripts,
///   the screen voice streaming live; no deltas, no feed.
/// - The base is the postmortem prep law verbatim (daemon ⊕ the
///   ended attempt's four layers, fresh-reloaded, the EFFECTIVE cwd
///   beside — 121: the declared one, else where `PWD` points) — read
///   from the selection BEFORE `banish()` clears it.
///   The context vars are `NECROPROC_PROCESS` +
///   `NECROPROC_ATTEMPT` (the ended attempt) — no death reason: the
///   cleanup follows every ending alike, it does not judge them.
/// - EVERY ending is warn-and-continue: the caller (`banish`) must
///   complete — the selection clear, the `Banished` mark, and the
///   deps release ride after this walk whatever it did. A prep
///   failure warns one banner and skips the walk; a hook failure
///   warns and goes on — unless the failed hook's `failure_mode` is
///   `abort`, which lands the failure banner, speaks one
///   `post-cleanup aborted (#N)` separator, and stops the HOOK LIST
///   only: the ending itself (the clear, the mark, the release) is
///   the caller's own work and cannot be blocked by the walk's
///   abort.
///
/// The banish entry — it reads the ended attempt's instruction off
/// the selection (which survives every ending until `banish` clears
/// it, so THIS walk reads it BEFORE that clear — the caller's order
/// law).
pub(super) fn run_post_cleanup(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    attempt: u32,
    daemon_env: &BTreeMap<String, String>,
    daemon_cwd: Option<&Path>,
) {
    let Some(instruction) = meta.selection.borrow().clone() else {
        return;
    };
    post_cleanup_walk(name, meta, &instruction, attempt, daemon_env, daemon_cwd);
}

/// The swap voice's ending entry: the RETIRING body, carried by the
/// verb's seat (captured before any selection rewrite — by the time
/// the swap drive walks, the selection already names the FRESH body,
/// the announce having spoken it at the walk's entry). Same
/// warn-and-continue law as the banish ride; the same four-layer
/// prep, read off the retiring body.
pub(super) fn run_retiring_cleanup(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    attempt: u32,
    daemon_env: &BTreeMap<String, String>,
    daemon_cwd: Option<&Path>,
) {
    post_cleanup_walk(name, meta, instruction, attempt, daemon_env, daemon_cwd);
}

/// The walk's one body — both entries above.
fn post_cleanup_walk(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    attempt: u32,
    daemon_env: &BTreeMap<String, String>,
    daemon_cwd: Option<&Path>,
) {
    let hooks = &instruction.post_cleanup;
    if hooks.is_empty() {
        return;
    }

    let (base, default_cwd) = match postmortem_prep(instruction, daemon_env.clone(), daemon_cwd) {
        Ok(prep) => prep,
        Err(err) => {
            meta.write_banner(&format!("post-cleanup failed ({err})"));
            tracing::warn!(
                %name,
                "the post-cleanup walk could not prepare its env — skipped: {err}"
            );
            return;
        }
    };

    let facts = HookFacts {
        name,
        attempt,
        death_reason: None,
    };
    let no_deltas = BTreeMap::new();
    for (index, hook) in hooks.iter().enumerate() {
        let number = index + 1;
        let built = match build_hook(
            &facts,
            hook,
            &base,
            &no_deltas,
            &instruction.config_dir,
            default_cwd.as_deref(),
        ) {
            Ok(built) => built,
            Err(err) => {
                meta.write_banner(&format!("post-cleanup #{number} failed ({err})"));
                tracing::warn!(
                    %name,
                    hook = number,
                    "post-cleanup hook could not build — skipped: {err}"
                );
                continue;
            }
        };

        // The start separator — the daemon signs the edges, the hook
        // speaks between them.
        meta.write_banner(&format!("post-cleanup #{number}: {}", argv_line(&built)));
        let run = run_one_hook(
            meta,
            &built,
            hook.timeout,
            Watch::Detached,
            None,
            StdoutPipe::Screen,
        );
        match run.ending {
            // Unreachable under `Detached` — nothing watches the state
            // mid-walk. A warned skip anyway: never a crash over a
            // hook, and the banish must complete.
            HookEnding::Abandoned => {
                meta.write_banner(&format!("post-cleanup #{number} failed (aborted)"));
                tracing::warn!(%name, hook = number, "post-cleanup hook was aborted mid-run");
                continue;
            }
            HookEnding::TimedOut(window) => {
                let detail = format!("timeout after {}", humanize(window));
                meta.write_banner(&format!("post-cleanup #{number} failed ({detail})"));
                tracing::warn!(%name, hook = number, "post-cleanup hook timed out: {detail}");
                if consult_failure_mode(name, meta, "post-cleanup", number, hook.failure_mode) {
                    break;
                }
                continue;
            }
            HookEnding::Exited(status) if status.success() => {
                let mut deltas = BTreeMap::new();
                settle_ok_hook(
                    &facts,
                    meta,
                    &format!("post-cleanup #{number}"),
                    StdoutPipe::Screen,
                    &run,
                    &built,
                    &mut deltas,
                );
            }
            HookEnding::Exited(status) => {
                let detail = match status.code() {
                    Some(code) => format!("exit {code}"),
                    None => String::from("killed by signal"),
                };
                // The screen voice already spoke — its channels
                // streamed live. Warn and continue: the banish
                // completes regardless.
                meta.write_banner(&format!("post-cleanup #{number} failed ({detail})"));
                tracing::warn!(%name, hook = number, "post-cleanup hook failed: {detail}");
                if consult_failure_mode(name, meta, "post-cleanup", number, hook.failure_mode) {
                    break;
                }
                continue;
            }
        }
    }
}
/// The start separator's command words: the EXPANDED argv — the screen
/// speaks what is about to exec.
fn argv_line(built: &BuiltHook) -> String {
    if built.args.is_empty() {
        built.cmd.clone()
    } else {
        format!("{} {}", built.cmd, built.args.join(" "))
    }
}

/// THE FAILURE CONSULT (the two continuing walks' law): a hook's mode
/// is consulted at THAT HOOK'S OWN failure — the consulting endings
/// are `Exited(failure)` (non-zero, the 127 spawn-refusal wrapper
/// included) and `TimedOut`; an ok exit never consults, a build
/// failure (the hook never ran) never consults, and `Abandoned` is
/// unreachable in these walks (`Detached`). `ignored` keeps today's
/// law byte-for-byte — the failure banner has already landed; the
/// walk continues. `abort` speaks ONE walk-abort separator after the
/// failure banner and returns `true`: the loop breaks, the remaining
/// hooks never speak. THE ISOLATION IS STRUCTURAL: each walk's
/// callers (the death settle, the banish epilogue, the swap drive's
/// fresh birth) ride AFTER their walk returns, so an aborted walk
/// cannot block an ending — the post_cleanup walk runs whole behind
/// an aborted postmortem, and an aborted cleanup stops only the HOOK
/// list: the selection clear, the `Banished` write, and the deps
/// release are the caller's own work, unconditionally.
fn consult_failure_mode(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    label: &str,
    number: usize,
    mode: HookFailureMode,
) -> bool {
    if mode != HookFailureMode::Abort {
        return false;
    }
    meta.write_banner(&format!("{label} aborted (#{number})"));
    tracing::warn!(
        %name,
        hook = number,
        "the walk aborts: the failed hook's `failure_mode` is `abort`"
    );
    true
}
