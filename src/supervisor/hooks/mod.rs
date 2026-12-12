//! The hook runner: the preset's liturgies — its
//! own little scripts, exec'd on the process's screen between the
//! daemon's stamped separators. The `pre_spawn` walk runs before the
//! command on EVERY raise; the `postmortem` walk runs after every
//! WITNESSED death (exactly the set that gets death banners — never a
//! retire). A preset swap swaps both liturgies. The execution shape is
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
//! when the hook is the walk's last (injected through the tty line
//! discipline, as if typed). Deltas accumulate across the walk (hook
//! N sees hook N−1's deltas in its env); the main command then runs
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
//! deltas so far ⊕ hook `env_file` ⊕ hook `env` (file then map, map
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
//! a failure is warn-and-continue: the lifecycle state is untouched.
//! Its context vars gain `NECROPROC_DEATH_REASON` — the hook that
//! fires on a crash knows it is a crash.

mod build;
mod run;

use build::build_hook;
use run::postmortem_prep;
use run::run_one_hook;
use run::settle_ok_hook;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::Duration;

use crate::entity::DeathReason;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::StdoutPipe;
use crate::entity::duration::humanize;
use crate::error::spawn::AbandonedSnafu;
use crate::error::spawn::PreSpawnSnafu;
use crate::error::spawn::SpawnError;

use super::spawn::SpawnPlan;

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
/// adopted), the execution env assembled layer by layer.
#[derive(Debug)]
pub(super) struct BuiltHook {
    cmd: String,
    args: Vec<String>,
    cwd: Option<PathBuf>,
    env: BTreeMap<String, String>,
}

/// How one hook's run ended. `Exited` is the hook's own ending; the
/// other two are the daemon's group-kills.
#[derive(Debug)]
enum HookEnding {
    /// The script ran to completion (any exit code).
    Exited(ExitStatus),
    /// Its `timeout` landed: the group was killed.
    TimedOut(Duration),
    /// The state left `Rising` underneath the walk — the killer owns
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
enum Watch {
    /// A raise's walk: the attempt holds `Rising`, and the state
    /// LEAVING it (a kill landing mid-walk) aborts — the group-kill
    /// escape hatch, the ending owned by the killer.
    Rising,
    /// A death's walk: the state has already landed (that is WHY the
    /// walk is running) and nothing a hook does can move it — no
    /// abort watches anything. A hook's own `timeout` is its only
    /// bound, so a walk inside the shutdown settle finishes.
    Detached,
}

/// The pre-spawn walk's yield: the accumulated bequest deltas, plus
/// the LAST hook's stdout when it piped (`stdout_piped_to: stdin` at
/// the walk's end) — the main command's stdin bytes.
pub(super) type PreSpawnYield = (BTreeMap<String, String>, Option<Vec<u8>>);

/// THE PRE-SPAWN WALK: every hook in order, its deltas accumulating,
/// its stdout — when it pipes — carried to the NEXT hook's stdin (or,
/// past the last hook, returned for the main command's injection).
/// Any hook failure (non-zero exit, the script refusing to spawn, its
/// timeout) crashes the WHOLE raise — `Err(PreSpawn)`, the raise lands
/// as `Crashed(PreSpawnFailed)` and revives re-walk the liturgy. The
/// `Dying` abort (the state leaving `Rising` mid-walk) returns
/// `Err(Abandoned)` — the killer owns the ending, nothing here speaks
/// a crash over it. No hooks → an empty delta set, no bytes, zero
/// work: the caller keeps yesterday's env rule byte-for-byte.
pub(super) fn run_pre_spawn(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    plan: &SpawnPlan,
    attempt: u32,
    daemon_env: &BTreeMap<String, String>,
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
    // overlay this same map for the delivered env.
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

    let facts = HookFacts {
        name,
        attempt,
        death_reason: None,
    };
    let mut deltas: BTreeMap<String, String> = BTreeMap::new();
    // THE CHAIN: the previous hook's stdout when it pipes — hook N's
    // feed is hook N−1's capture; past the last hook the carry is the
    // return, headed for the main command's injection.
    let mut carried: Option<Vec<u8>> = None;
    for (index, hook) in hooks.iter().enumerate() {
        let number = index + 1;
        let built = match build_hook(
            &facts,
            hook,
            &base,
            &deltas,
            &instruction.config_dir,
            plan.cwd.as_deref(),
        ) {
            Ok(built) => built,
            Err(err) => {
                meta.write_banner(&format!("pre-spawn #{number} failed ({err})"));
                return Err(PreSpawnSnafu {
                    index: number,
                    cmd: hook.cmd.clone(),
                    detail: err.to_string(),
                }
                .build());
            }
        };

        // The start separator — the daemon signs the edges, the hook
        // speaks between them.
        meta.write_banner(&format!("pre-spawn #{number}: {}", argv_line(&built)));

        let run = run_one_hook(
            meta,
            &built,
            hook.timeout,
            Watch::Rising,
            carried.take(),
            hook.stdout_piped_to,
        );
        match run.ending {
            HookEnding::Abandoned => {
                meta.write_banner(&format!("pre-spawn #{number} aborted"));
                return Err(AbandonedSnafu {
                    detail: format!("pre-spawn hook #{number} was aborted mid-run"),
                }
                .build());
            }
            HookEnding::TimedOut(window) => {
                let detail = format!("timeout after {}", humanize(window));
                meta.write_banner(&format!("pre-spawn #{number} failed ({detail})"));
                return Err(PreSpawnSnafu {
                    index: number,
                    cmd: hook.cmd.clone(),
                    detail,
                }
                .build());
            }
            HookEnding::Exited(status) if status.success() => {
                settle_ok_hook(
                    &facts,
                    meta,
                    &format!("pre-spawn #{number}"),
                    hook,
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
                meta.write_banner(&format!("pre-spawn #{number} failed ({detail})"));
                return Err(PreSpawnSnafu {
                    index: number,
                    cmd: hook.cmd.clone(),
                    detail,
                }
                .build());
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
/// - A failure is warn-and-continue: the walk goes on to the next
///   hook, the lifecycle state is untouched.
/// - No abort watches the state (`Detached`) — a hook's `timeout` is
///   its only bound, so a walk inside the shutdown settle always
///   finishes and the snapshots carry its lines.
/// - The context vars gain `NECROPROC_DEATH_REASON` (the banner's own
///   words).
///
/// The hook base is the FULL agg law rebuilt for a dead attempt: the
/// daemon env ⊕ the dead attempt's own four layers (the selection is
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
) {
    // The dead attempt's instruction — the selection survives the
    // death at every walk site (a corpse keeps its revive target; a
    // kill clears it only in `banish`, after this walk).
    let Some(instruction) = meta.selection.borrow().clone() else {
        return;
    };
    let hooks = &instruction.postmortem;
    if hooks.is_empty() {
        return;
    }

    let (base, default_cwd) = match postmortem_prep(&instruction, daemon_env.clone()) {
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
            hook.timeout,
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
                continue;
            }
            HookEnding::Exited(status) if status.success() => {
                settle_ok_hook(
                    &facts,
                    meta,
                    &format!("postmortem #{number}"),
                    hook,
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
