use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::Grimoire;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::wire::LifecycleEvent;

impl Grimoire {
    /// Spawn the per-process tasks that relay watch changes into the
    /// lifecycle hub — BOTH watches (state + selection; selection
    /// changes fan out as SSE events). This task is the SSE voice
    /// ONLY: every verdict about who lost a dependency lives with the
    /// per-process watchdogs (each one's dependency watch judges its
    /// own edges). Called once at boot for the initial catalog (and per
    /// hot-added process inside [`Self::apply_diff`] via
    /// [`Self::relay_process`]). Sender-dropped (`Closed`) means the
    /// process was released or the daemon is dying, and both tasks wind
    /// down cleanly.
    pub fn relay_state_changes(self: &Arc<Self>) {
        for (name, meta) in self.metadata.read().iter() {
            self.relay_process(name, meta);
        }
    }

    /// Arm the two watch → lifecycle-hub relay tasks (`state` and
    /// `selection`) for ONE catalog entry. Idempotent per metadata
    /// instance (`meta.relayed`), and a no-op outside a tokio runtime
    /// (hand-built sync fixtures never panic).
    pub(super) fn relay_process(&self, name: &ProcessName, meta: &ProcessMetadata) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        if meta.relayed.swap(true, Ordering::AcqRel) {
            return;
        }

        let mut state_rx = meta.state.subscribe();
        let events = self.events.clone();
        let state_name = name.clone();
        runtime.spawn(async move {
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
        runtime.spawn(async move {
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
