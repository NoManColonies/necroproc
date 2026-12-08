use std::sync::Arc;

use super::Grimoire;
use crate::wire::LifecycleEvent;

impl Grimoire {
    /// Spawn the per-process tasks that relay watch changes into the
    /// lifecycle hub — BOTH watches (state + selection; selection
    /// changes fan out as SSE events). This task is the SSE voice
    /// ONLY: every verdict about who lost a dependency lives with the
    /// per-process watchdogs (each one's dependency watch judges its
    /// own edges). Called once at boot (async context — the tasks need
    /// the runtime). Sender-dropped (`Closed`) means the daemon is
    /// dying and the task winds down.
    pub fn relay_state_changes(self: &Arc<Self>) {
        for (name, meta) in self.metadata.read().iter() {
            let mut state_rx = meta.state.subscribe();
            let events = self.events.clone();
            let state_name = name.clone();
            tokio::spawn(async move {
                loop {
                    if state_rx.changed().await.is_err() {
                        break;
                    }
                    let state = state_rx.borrow_and_update().clone();
                    let _ = events.send(LifecycleEvent::State {
                        name: state_name.clone(),
                        state,
                    });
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
}
