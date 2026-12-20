//! The commanded restart gate and the attempt's once-only readiness hooks.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::entity::LifecycleHook;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::duration::humanize;
use crate::supervisor::spawn::SpawnPlan;
use crate::supervisor::spawn::daemon_env;

use super::HookEnding;
use super::HookFacts;
use super::Watch;
use super::argv_line;
use super::build_hook;
use super::consult_failure_mode;
use super::postmortem_prep;
use super::run::run_hook;
use super::spawn_agg_base;

/// Resolve the incoming preset's hooks and stream their output before
/// touching the old attempt. Any failure refuses the whole restart.
pub(in crate::supervisor) async fn run_on_restart(
    meta: &Arc<ProcessMetadata>,
    incoming: &ProcessInstruction,
    watch: Watch,
) -> Result<(), String> {
    if incoming.on_restart.is_empty() {
        return Ok(());
    }
    let meta = meta.clone();
    let incoming = incoming.clone();
    tokio::task::spawn_blocking(move || {
        let name = &incoming.process;
        let cwd = std::env::current_dir().ok();
        let (base, cwd) =
            match daemon_env().and_then(|env| postmortem_prep(&incoming, env, cwd.as_deref())) {
                Ok(prep) => prep,
                Err(err) => {
                    meta.write_banner(&format!("on-restart failed ({err})"));
                    tracing::warn!(%name, %err, "on-restart could not prepare its environment");
                    return Err(format!("on-restart failed ({err})"));
                }
            };
        let facts = HookFacts {
            name,
            attempt: meta.attempts.load(Ordering::Relaxed) + 1,
            death_reason: None,
        };
        let no_deltas = BTreeMap::new();
        for (index, hook) in incoming.on_restart.iter().enumerate() {
            if !watch.holds(&meta.state.borrow()) {
                return Err(String::from("on-restart aborted"));
            }
            let label = format!("on-restart #{}", index + 1);
            let built = match build_hook(
                &facts,
                hook,
                &base,
                &no_deltas,
                &incoming.config_dir,
                cwd.as_deref(),
            ) {
                Ok(built) => built,
                Err(err) => {
                    meta.write_banner(&format!("{label} failed ({err})"));
                    tracing::warn!(%name, %err, "{label} refused the restart");
                    return Err(format!("{label} failed ({err})"));
                }
            };
            meta.write_banner(&format!("{label}: {}", argv_line(&built)));
            let run = run_hook(&meta, &built, hook.timeout, watch, None, true);
            let (succeeded, verdict) = ending_text(run.ending);
            meta.write_banner(&format!("{label} {verdict}"));
            if !succeeded {
                tracing::warn!(%name, "{label} refused the restart: {verdict}");
                return Err(format!("{label} {verdict}"));
            }
        }
        Ok(())
    })
    .await
    .unwrap_or_else(|err| Err(format!("on-restart worker failed ({err})")))
}

/// The readiness evaluator owns this snapshot of the birth's input.
/// A config sync during the check cannot replace the hooks or their base.
pub(in crate::supervisor) struct HealthyHooks {
    name: ProcessName,
    preset: PresetName,
    attempt: u32,
    hooks: Vec<LifecycleHook>,
    base: BTreeMap<String, String>,
    cwd: Option<PathBuf>,
    config_dir: PathBuf,
}

impl HealthyHooks {
    pub(in crate::supervisor) fn capture(
        instruction: &ProcessInstruction,
        attempt: u32,
        plan: &SpawnPlan,
        daemon_env: &BTreeMap<String, String>,
    ) -> Option<Self> {
        (!instruction.on_healthy.is_empty()).then(|| Self {
            name: instruction.process.clone(),
            preset: instruction.preset.clone(),
            attempt,
            hooks: instruction.on_healthy.clone(),
            base: spawn_agg_base(daemon_env, plan),
            cwd: plan.cwd.clone(),
            config_dir: instruction.config_dir.clone(),
        })
    }

    /// Run off-thread after the guarded initial landing. Each hook's
    /// completed output is a single screen message.
    pub(in crate::supervisor) fn run_on_healthy(self, meta: Arc<ProcessMetadata>) {
        tokio::task::spawn_blocking(move || {
            let facts = HookFacts {
                name: &self.name,
                attempt: self.attempt,
                death_reason: None,
            };
            let no_deltas = BTreeMap::new();
            for (index, hook) in self.hooks.iter().enumerate() {
                if !Watch::UntilBanish.holds(&meta.state.borrow()) {
                    break;
                }
                let number = index + 1;
                let label = format!("on-healthy #{number}");
                let built = match build_hook(
                    &facts,
                    hook,
                    &self.base,
                    &no_deltas,
                    &self.config_dir,
                    self.cwd.as_deref(),
                ) {
                    Ok(built) => built,
                    Err(err) => {
                        meta.write_banner(&format!("{label} failed ({err})"));
                        tracing::warn!(name = %self.name, %err, "{label} could not build");
                        continue;
                    }
                };
                let start = ProcessMetadata::banner_line_for(
                    &self.preset,
                    &format!("{label}: {}", argv_line(&built)),
                );
                let run = run_hook(&meta, &built, hook.timeout, Watch::UntilBanish, None, false);
                let canceled = matches!(run.ending, HookEnding::Abandoned);
                let (succeeded, verdict) = ending_text(run.ending);
                meta.write_hook_dump(
                    &self.preset,
                    start,
                    &run.stdout,
                    &run.stderr,
                    &format!("{label} {verdict}"),
                );
                if canceled {
                    break;
                }
                if !succeeded {
                    tracing::warn!(name = %self.name, "{label} {verdict}");
                    if consult_failure_mode(
                        &self.name,
                        &meta,
                        "on-healthy",
                        number,
                        hook.failure_mode,
                    ) {
                        break;
                    }
                }
            }
        });
    }
}

fn ending_text(ending: HookEnding) -> (bool, String) {
    match ending {
        HookEnding::Exited(status) => {
            let detail = status.code().map_or_else(
                || String::from("killed by signal"),
                |code| format!("exit {code}"),
            );
            let succeeded = status.success();
            let verdict = if succeeded { "ok" } else { "failed" };
            (succeeded, format!("{verdict} ({detail})"))
        }
        HookEnding::TimedOut(window) => (
            false,
            format!("failed (timeout after {})", humanize(window)),
        ),
        HookEnding::Abandoned => (false, String::from("aborted")),
    }
}
