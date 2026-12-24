use std::io::Write as _;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use portable_pty::Child;

use crate::entity::AttemptPump;
use crate::entity::DeathReason;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::supervisor::grimoire::Grimoire;
use crate::supervisor::hooks::run_postmortem;
use crate::supervisor::spawn::write_death_banner;
use crate::util::signal::signal_group;

use super::ChildGuard;
use super::PUMP_DRAIN;
use super::REAP_LIMIT;
use super::Teardown;

/// THE KILL — consumed on a `dying` mark (the Drop's verdict, an unpin,
/// a release, a prune). Dead is dead: the distinction between the signal
/// ladder and the quiet pass lives HERE, in the frame — a live child
/// gets the ladder and the kill-owned banner (`stopped #N (unpin)`, one
/// token for the whole unpin family); a corpse gets the quiet pass and
/// adds no second banner (the death poll already spoke its ending and
/// walked its liturgy). Then `Banished`, then the deps release — the
/// prune cascade, across the registry's structural query.
pub(super) async fn drive_kill(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    grimoire: &Arc<Grimoire>,
    child: &mut ChildGuard,
    pump: &mut Option<AttemptPump>,
) {
    // Witnessed = an attempt's wreckage sits in the frame: a live child
    // (the ladder owns it), or the pump the death poll LEFT for this
    // drive (a self-exit reaped under `Dying` — the poll spoke nothing,
    // so the kill owns the ending and must speak it). A fully drained
    // corpse (poll spoke its `crashed` banner and walked its liturgy)
    // takes the quiet pass and adds no second banner.
    let witnessed = child.is_some() || pump.is_some();
    teardown(
        meta,
        child,
        pump,
        if witnessed {
            Teardown::Signals
        } else {
            Teardown::Quiet
        },
    )
    .await;
    if witnessed {
        // The kill owns the ending, so its banner speaks even when the
        // child self-exited mid-kill (the poll reaped under `Dying` and
        // wrote nothing). The teardown's pump join guarantees the banner
        // lands after the last child byte.
        write_death_banner(
            meta,
            meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
            DeathReason::Unpin,
        );
        // The walk after the banner, BEFORE the banish: the selection is
        // still the dead attempt's, and `Banished` — what `at_rest` waits
        // for — only lands once the walk is done. Hooks inside the settle.
        // THE BASE (122): the daemon env (inherited, then the server
        // layer) resolved fresh for this walk; a failed layer speaks
        // the walk's own ending — the walk is skipped, warned, and
        // the banish completes either way.
        match crate::supervisor::spawn::daemon_env() {
            Ok(daemon_env) => {
                let daemon_cwd = std::env::current_dir().ok();
                run_postmortem(
                    name,
                    meta,
                    meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
                    DeathReason::Unpin,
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
    banish(name, meta, grimoire);
}

/// The kill's ladder or the quiet pass, then the caller's epilogue.
/// Order: signals (kill only) → reap → join pump. The selection
/// clear and `Banished` belong to [`banish`] — the walk's kill leg
/// shares this teardown and keeps both the watchdog and the restart
/// target alive.
pub(super) async fn teardown(
    meta: &Arc<ProcessMetadata>,
    child: &mut ChildGuard,
    pump: &mut Option<AttemptPump>,
    mode: Teardown,
) {
    teardown_with_grace(meta, child, pump, mode, None).await;
}

/// [`teardown`] with the ladder's grace override — the swap voices'
/// birth-grace capture rides here (`Some`), every other caller reads
/// the selection (`None`).
pub(super) async fn teardown_with_grace(
    meta: &Arc<ProcessMetadata>,
    child: &mut ChildGuard,
    pump: &mut Option<AttemptPump>,
    mode: Teardown,
    grace: Option<Duration>,
) {
    if let (Teardown::Signals, Some(slot)) = (mode, child.as_mut()) {
        let interrupt = pump.as_mut().and_then(|ticket| ticket.interrupt.take());
        stop_ladder(meta, &mut **slot, interrupt, grace).await;
    }
    // Reap whatever remains (no-op when the death poll got there first).
    if let Some(child) = child.as_mut() {
        let _ = child.try_wait();
    }
    *child = ChildGuard(None);

    if let Some(pump) = pump.take() {
        join_pump(pump).await;
    }
}

/// A full tty input queue can block even a single byte. Keep the write
/// off the runtime and let the grace deadline run independently.
fn interrupt_child(pid: u32, master: Option<std::fs::File>) {
    let Some(mut master) = master else {
        tracing::warn!(pid, "no PTY master for Ctrl-C; waiting for stop timeout");
        return;
    };
    if let Err(error) = std::thread::Builder::new()
        .name(format!("ctrl-c-{pid}"))
        .spawn(move || {
            if let Err(error) = master.write_all(&[0x03]) {
                tracing::warn!(pid, %error, "PTY Ctrl-C write failed; waiting for stop timeout");
            }
        })
    {
        tracing::warn!(pid, %error, "cannot start Ctrl-C writer; waiting for stop timeout");
    }
}

/// Ctrl-C through the retiring PTY → captured or selected grace →
/// group SIGKILL only while the child remains unreaped.
async fn stop_ladder(
    meta: &Arc<ProcessMetadata>,
    child: &mut (dyn Child + Send),
    interrupt: Option<std::fs::File>,
    grace_override: Option<Duration>,
) {
    let Some(pid) = child.process_id() else {
        return;
    };
    let grace = grace_override.unwrap_or_else(|| {
        meta.selection
            .borrow()
            .as_ref()
            .map(|instruction| instruction.stop_timeout)
            .unwrap_or(crate::entity::DEFAULT_STOP_TIMEOUT)
    });

    let reaped =
        |child: &mut (dyn Child + Send)| child.try_wait().is_ok_and(|status| status.is_some());
    if reaped(child) {
        return;
    }
    interrupt_child(pid, interrupt);
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        if reaped(child) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    if !reaped(child) {
        signal_group(pid, libc::SIGKILL);
        // SIGKILL cannot be caught; the bound covers a pathological
        // kernel-stuck exit only.
        let deadline = Instant::now() + REAP_LIMIT;
        while Instant::now() < deadline && !reaped(child) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// Wait up to [`PUMP_DRAIN`] for the feed to end, then drop the ticket:
/// joining a finished thread reaps it; a wedged one detaches.
async fn join_pump(pump: AttemptPump) {
    let deadline = Instant::now() + PUMP_DRAIN;
    while !pump.finished() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Resolve the same fresh base for both task and process cleanup.
pub(super) fn cleanup(name: &ProcessName, meta: &Arc<ProcessMetadata>) {
    match crate::supervisor::spawn::daemon_env() {
        Ok(daemon_env) => {
            let daemon_cwd = std::env::current_dir().ok();
            crate::supervisor::hooks::run_post_cleanup(
                name,
                meta,
                meta.attempts.load(std::sync::atomic::Ordering::Relaxed),
                &daemon_env,
                daemon_cwd.as_deref(),
            );
        }
        Err(error) => {
            tracing::warn!(
                %name,
                "the daemon env layer failed to resolve — the \
                 post-cleanup walk is skipped: {error}"
            );
        }
    }
}

/// The shared epilogue: the ending's walk (`post_cleanup`, riding
/// EVERY banish — the comment at the call names its laws), then
/// `Banished` on the shared watch, then the deps go —
/// the catalog entry's keep-alive vec drains, and those `Arc` drops fire
/// each dep's `Drop` → its own `dying` mark → its own watchdog (the prune
/// cascade, across tasks, no recursion). An intentional death clears the
/// restart target. A dep this banish is about to release — the STRUCTURAL
/// holder query runs before the release, asking the registry the
/// structural way: no pin holds it and no other live deps vec holds
/// it — gets a `Pruned` event: it was auto-raised and the cascade is
/// taking it down.
fn banish(name: &ProcessName, meta: &Arc<ProcessMetadata>, grimoire: &Arc<Grimoire>) {
    // THE ENDING'S WALK, UNCONDITIONAL: `post_cleanup` rides EVERY
    // entry into `Banished` — after the postmortem on a witnessed
    // kill, ALONE on a quiet corpse-banish — never nested in the
    // postmortem walk (whose prep and per-hook failures do not
    // suppress it). The selection is still the ended attempt's HERE
    // (cleared just below): the walk reads its four layers and its
    // `post_cleanup` scripts from the body the attempt was born
    // under. Whatever the walk did — every ending is warn-and-
    // continue — the banish completes: the attribution, the clear,
    // and the release ride after it.
    // THE BASE (122): the daemon env (inherited, then the server
    // layer) resolved fresh for this walk — a failed layer skips the
    // walk, warned (every ending is warn-and-continue), and the
    // banish completes.
    cleanup(name, meta);
    // Attribution BEFORE the release: `deps` still holds the released
    // strong refs alive while `restore_ownership` migrates any surviving
    // pin-rooted cyclic peers; only `Direct` edges carry keep-alive
    // release verdicts.
    let deps = std::mem::take(&mut *meta.deps.lock());
    grimoire.restore_ownership();
    for edge in &deps {
        if let Some(dep) = edge.direct_handle() {
            grimoire.release_mark(dep, name);
        }
    }
    // Reset this node's own DeferredGate BEFORE writing `State::Banished`
    // so any future incarnation begins with a fresh barrier and any
    // waiter on the retiring incarnation wakes preempted.
    let old_gate = meta.reset_deferred_gate();
    old_gate.close();
    meta.selection.send_replace(None);
    meta.health.send_replace(crate::entity::Health::None);
    meta.state.send_replace(State::Banished);
    tracing::info!(%name, deps = deps.len(), "laid to rest");
    // The release: the cascading drops fire AFTER the mark lands — each
    // dep's watchdog sees `Banished` on its parent, never a half-state.
    // The handle itself leaves with its last holder's drop — the seat's
    // self-cleanup (the spawn wrapper) takes the map entry when this
    // task returns.
    drop(deps);
}
