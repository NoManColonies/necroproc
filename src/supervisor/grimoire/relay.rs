use std::sync::Arc;

use super::Grimoire;
use crate::entity::CrashReason;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::wire::LifecycleEvent;

impl Grimoire {
    /// Spawn the per-process tasks that relay watch changes into the
    /// lifecycle hub — BOTH watches (state + selection; selection
    /// changes fan out as SSE events). The state relay also carries the
    /// lost-dependency verdict: when a process crashes (for any reason
    /// other than an already-lost dependency), every ALIVE direct
    /// dependent lands `Crashed(LostDependency)`; transitive dependents
    /// stay `Alive`. Called once at boot (async context — the tasks need
    /// the runtime). Sender-dropped (`Closed`) means the daemon is dying
    /// and the task winds down.
    pub fn relay_state_changes(self: &Arc<Self>) {
        for (name, meta) in self.metadata.read().iter() {
            let mut state_rx = meta.state.subscribe();
            let events = self.events.clone();
            let grimoire = Arc::clone(self);
            let state_name = name.clone();
            tokio::spawn(async move {
                loop {
                    if state_rx.changed().await.is_err() {
                        break;
                    }
                    let state = state_rx.borrow_and_update().clone();
                    let _ = events.send(LifecycleEvent::State {
                        name: state_name.clone(),
                        state: state.clone(),
                    });
                    // THE HERALD: a crash (any cause but an already-lost
                    // dependency) — and, since the retention law, a
                    // deps-failed hold too (the swap abort's kill is a
                    // dependency loss for every live dependent). The
                    // LostDependency exclusion stops the cascade from
                    // propagating transitively.
                    let herald = match &state {
                        State::Crashed(reason) => !matches!(reason, CrashReason::LostDependency),
                        State::DepsFailed => true,
                        _ => false,
                    };
                    if herald {
                        grimoire.herald_lost_dependency(&state_name);
                    }
                }
            });

            let mut selection_rx = meta.selection.subscribe();
            let events = self.events.clone();
            let selection_name = name.clone();
            tokio::spawn(async move {
                loop {
                    if selection_rx.changed().await.is_err() {
                        break;
                    }
                    let preset = selection_rx
                        .borrow_and_update()
                        .as_ref()
                        .map(|i| i.preset.clone());
                    let _ = events.send(LifecycleEvent::Selection {
                        name: selection_name.clone(),
                        preset,
                    });
                }
            });
        }
    }

    /// Mark every LIVE direct dependent (per the ACTIVE selections'
    /// edges) of a just-crashed — or just-held (`deps-failed`, the
    /// swap abort's kill) — process as `Crashed(LostDependency)`.
    /// Live means `Alive` OR `Degraded` — a degraded dependent is
    /// still a running child, and the dependency's death is its
    /// ending too. Idempotent under replays (only live nodes are
    /// touched), and the LostDependency exclusion in the relay stops
    /// the cascade from propagating transitively.
    fn herald_lost_dependency(&self, lost: &ProcessName) {
        for (dependent_name, dependent) in self.metadata.read().iter() {
            if dependent_name == lost {
                continue;
            }
            if !matches!(*dependent.state.borrow(), State::Alive | State::Degraded) {
                continue;
            }
            let depends = dependent
                .selection
                .borrow()
                .as_ref()
                .is_some_and(|instruction| instruction.depends_on.contains(lost));
            if depends {
                dependent
                    .state
                    .send_replace(State::Crashed(CrashReason::LostDependency));
                tracing::warn!(
                    name = %dependent_name,
                    lost = %lost,
                    "crashed — the dependency died"
                );
            }
        }
    }
}
