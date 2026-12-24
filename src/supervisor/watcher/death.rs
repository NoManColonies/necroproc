use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use portable_pty::ExitStatus;

use crate::entity::AttemptPump;
use crate::entity::CrashReason;
use crate::entity::DeathReason;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::supervisor::hooks::run_postmortem;
use crate::supervisor::spawn::write_death_banner;

use super::ChildGuard;
use super::PUMP_DRAIN;

/// The watchdog's own death detection: reap an exited child and mark the
/// wreckage. `Dying` must never be overwritten back to `Crashed` — a kill
/// is in flight and owns the ending (the counterpart of Drop's atomic
/// claim). When the state lands `Crashed`, the daemon speaks the
/// death banner — but only after the pump DRAINS: the poll can
/// reap while trailing bytes are still in flight (the pump ends on the
/// pty's EOF on its own), so the join here is what puts the banner
/// strictly below the last child byte in the continuous history. The
/// pump is taken, so the kill path's later join becomes a no-op.
pub(super) fn detect_death(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    child: &mut ChildGuard,
    pump: &mut Option<AttemptPump>,
) {
    let Some(slot) = child.as_mut() else {
        return;
    };
    let Some(status) = slot.try_wait().expect("try_wait on our own child") else {
        return; // still alive
    };
    // Reaped: the attempt is over. The pump may still be draining trailing
    // bytes; it ends on its own and is joined at teardown. Clearing the
    // slot also ends the poll — never signal a reaped pid.
    let _ = child.take();
    let reason = crash_reason(&status);
    // send_if_modified: the Dying branch writes nothing and must bump
    // nothing — the killer's own write already spoke (the ghost-notify
    // wedge — see [`Grimoire::claim_spawn`]).
    let mut dying = false;
    meta.state.send_if_modified(|state| {
        if matches!(state, State::Dying | State::RetryingDeps) {
            // A kill in flight, or a retry mark: the COMMAND owns the
            // flow — the wreckage report must not eat it. Write nothing,
            // bump nothing.
            dying = true;
            false
        } else {
            *state = State::Crashed(reason);
            true
        }
    });
    // The attempt ended: its health fact retires with it — the fact
    // speaks only for a live attempt (death unhealthies trivially; the
    // state machine owns life and death).
    meta.health.send_replace(crate::entity::Health::None);
    if dying {
        tracing::debug!(%name, "self-exit observed while dying — the kill owns the ending");
        // No banner here: the kill's `stopped #N (unpin)` speaks
        // for this attempt. The pump is left for the kill path's
        // teardown join, which keeps the banner below the last byte.
    } else {
        tracing::warn!(%name, reason = ?reason, "child exited on its own");
        // The ending is ours to speak: drain the pump, then the
        // death banner.
        if let Some(pump) = pump.take() {
            join_pump_blocking(pump);
        }
        report_death(name, meta, DeathReason::Crashed(reason));
    }
}

/// A refused retry can inherit the pump of a child the poll already
/// reaped. Drain it before reporting the ending, just as for a crash.
pub(super) fn gate_death(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    pump: Option<AttemptPump>,
) {
    if let Some(pump) = pump {
        join_pump_blocking(pump);
    }
    report_death(name, meta, DeathReason::DepsFailed);
}

fn report_death(name: &ProcessName, meta: &Arc<ProcessMetadata>, reason: DeathReason) {
    let attempt = meta.attempts.load(std::sync::atomic::Ordering::Relaxed);
    write_death_banner(meta, attempt, reason);
    // The state has landed and the pump drained. The daemon env
    // (inherited, then the server layer) resolved fresh for this
    // walk; a failed layer speaks the walk's own ending — the
    // walk is skipped, warned, and the death stands complete.
    match crate::supervisor::spawn::daemon_env() {
        Ok(daemon_env) => {
            let daemon_cwd = std::env::current_dir().ok();
            run_postmortem(
                name,
                meta,
                attempt,
                reason,
                &daemon_env,
                daemon_cwd.as_deref(),
            );
        }
        Err(error) => {
            meta.write_banner(&format!("postmortem failed ({error})"));
            tracing::warn!(
                %name,
                "the daemon env layer failed to resolve — the \
                 postmortem walk is skipped: {error}"
            );
        }
    }
}

/// The poll's pump drain — the tick branch is sync (a bare `try_wait`
/// probe), so the bounded wait spins its short sleeps inline. The bound
/// keeps a wedged pump from stalling the task past its drain window.
fn join_pump_blocking(pump: AttemptPump) {
    let deadline = Instant::now() + PUMP_DRAIN;
    while !pump.finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Map the portable-pty status onto the `CrashReason`: a signal death has
/// no exit code (the `None` arm); a clean exit carries its code.
pub(super) fn crash_reason(status: &ExitStatus) -> CrashReason {
    if status.signal().is_some() {
        CrashReason::Exited(None)
    } else {
        CrashReason::Exited(Some(status.exit_code() as i32))
    }
}
