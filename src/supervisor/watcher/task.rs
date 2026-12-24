//! One task execution, using the process spawn, drain and stop ladder.
use super::ChildGuard;
use super::Teardown;
use super::death;
use super::kill;
use crate::entity::CrashReason;
use crate::entity::DeathReason;
use crate::entity::ProcessInstruction;
use crate::entity::State;
use crate::error::spawn::SpawnError;
use crate::supervisor::Grimoire;
use crate::supervisor::grimoire::tasks::Run;
use crate::supervisor::grimoire::tasks::Start;
use crate::supervisor::spawn;
use std::sync::Arc;
use tokio::sync::mpsc;

async fn ready(g: &Arc<Grimoire>, run: &Run, body: &ProcessInstruction, start: Start) -> bool {
    let Start {
        plan,
        commit: _commit,
        reservation: _reservation,
    } = start;
    if body.depends_on.is_empty() {
        return true;
    }
    if *run.stop.borrow() {
        return false;
    }
    for node in &plan.order {
        let Some(meta) = g.metadata(node) else {
            return false;
        };
        if matches!(*meta.state.borrow(), State::Idle | State::Banished) {
            meta.announce_selection(&plan.instructions[node]);
        }
    }
    // A task lives outside the process catalog, so preclaim its own
    // deferred edges before any sibling can start the same process.
    for dep in &body.depends_on {
        if let Some(meta) = g.metadata(dep)
            && let Some(permit) = g.claim_deferred_if_needed(&run.meta, dep, &meta).await
        {
            run.meta.hold_deferred(dep.clone(), permit);
        }
    }
    let _preclaim = g.preclaim_deferred(&[(&plan, &body.process, false)]).await;
    super::raise::acquire_edges(g, &run.meta, body, None).await;
    run.meta.deps.lock().len() == body.depends_on.len()
        && matches!(
            super::walk::walk_gate(
                g,
                &body.process,
                &run.meta,
                &body.depends_on,
                super::InFlight::Raise
            )
            .await,
            super::walk::GateVerdict::Opened
        )
}

pub(in crate::supervisor) async fn drive(
    g: &Arc<Grimoire>,
    run: &Arc<Run>,
    body: ProcessInstruction,
    input: mpsc::Receiver<bytes::Bytes>,
    start: Start,
) -> u8 {
    let meta = run.meta.clone();
    let mut geometry = meta.geometry.subscribe();
    let mut stop = run.stop.subscribe();
    if !ready(g, run, &body, start).await {
        drop(meta.release_deferred_holds());
        run.input.lock().take();
        let (state, reason) = if *stop.borrow() {
            (State::Banished, DeathReason::Abort)
        } else {
            (State::DepsFailed, DeathReason::DepsFailed)
        };
        meta.state.send_replace(state);
        let _ = tokio::task::spawn_blocking(move || {
            spawn::write_death_banner(&meta, 1, reason);
            drop(meta.screen.dump(false));
        })
        .await;
        return 1;
    }
    let raised = tokio::task::spawn_blocking(move || {
        if !meta.state.send_if_modified(|state| {
            if *state != State::Summoning {
                return false;
            }
            *state = State::Rising;
            true
        }) {
            return Err(CrashReason::SpawnFailed);
        }
        spawn::raise_task(&meta, &body, input).map_err(|e| match e {
            SpawnError::BeforeInit { .. } => CrashReason::BeforeInitFailed,
            _ => CrashReason::SpawnFailed,
        })
    })
    .await
    .unwrap_or(Err(CrashReason::SpawnFailed));
    let meta = &run.meta;
    let outcome = match raised {
        Err(reason) => {
            drop(meta.release_deferred_holds());
            Some(Err(reason))
        }
        Ok(raised) => {
            let mut child = ChildGuard::new(raised.child);
            let mut pump = Some(raised.pump);
            meta.state.send_if_modified(|state| {
                if *state != State::Rising {
                    return false;
                }
                *state = State::Alive;
                true
            });
            drop(meta.release_deferred_holds());
            let mut poll = tokio::time::interval(std::time::Duration::from_millis(20));
            let outcome = loop {
                tokio::select! {
                    biased;
                    _ = stop.wait_for(|v| *v) => break None,
                    _ = poll.tick() => match child.as_mut().unwrap().try_wait() {
                        Ok(None) => (),
                        Ok(Some(status)) => {
                            child.take();
                            break Some(if status.success() { Ok(()) } else { Err(death::crash_reason(&status)) });
                        }
                        Err(_) => break None,
                    },
                    _ = geometry.changed() => {
                        let g = geometry.borrow_and_update().clone();
                        meta.resize_screen(g.rows.try_into().unwrap(), g.cols.try_into().unwrap());
                        let _ = raised.master.resize(portable_pty::PtySize {
                            rows: g.rows, cols: g.cols, pixel_width: 0, pixel_height: 0,
                        });
                    }
                }
            };
            let mode = if outcome.is_none() {
                Teardown::Signals
            } else {
                Teardown::Quiet
            };
            kill::teardown(meta, &mut child, &mut pump, mode).await;
            outcome
        }
    };
    run.input.lock().take();
    let (state, reason, code) = match outcome {
        _ if *stop.borrow() => (State::Banished, DeathReason::Abort, 1),
        None => (State::Banished, DeathReason::Abort, 1),
        Some(Ok(())) => (State::Done, DeathReason::Done, 0),
        Some(Err(cause)) => {
            let code = match cause {
                CrashReason::Exited(Some(n)) => n as u8,
                _ => 1,
            };
            (State::Crashed(cause), DeathReason::Crashed(cause), code)
        }
    };
    let target = meta.clone();
    let _ = tokio::task::spawn_blocking(move || {
        spawn::write_death_banner(&target, 1, reason);
        let body = target.default_pin();
        if !body.post_cleanup.is_empty() {
            kill::cleanup(&body.process, &target);
        }
        // Barrier: all queued banners and cleanup bytes reached subscribers.
        drop(target.screen.dump(false));
    })
    .await;
    meta.state.send_replace(state);
    code
}
