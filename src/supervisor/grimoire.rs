//! The entity maps (§6): every configured process's catalog entry, plus the
//! daemon-wide lifecycle event hub.
//!
//! Phase 8 brings the metadata registry only — built eagerly at config load
//! (§5: screens exist from t=0 so subscriptions/snapshots work before the
//! first spawn). Phase 10 grows the full grimoire: the `Weak` handle map and
//! the pin vec (`PinnedRoot`), the gate, and the prune cascade.

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::broadcast;

use crate::config::EffectiveServer;
use crate::config::ResolvedConfig;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::wire::LifecycleEvent;

/// tokio broadcast capacity of the daemon-wide lifecycle stream (§16's
/// bounded-memory rule, same spirit as the per-process output capacity).
/// A lagged subscriber misses events; the resync path is `GET /processes`.
const EVENT_CAPACITY: usize = 1024;

/// The daemon's entity maps. `metadata` is the catalog: EVERY configured
/// process, present regardless of run state, `Arc`-shared with SSE handlers
/// (and, from phase 9, pump & watcher threads). Metadata never holds handle
/// Arcs — no reference cycles (§6).
pub struct Grimoire {
    /// Catalog keyed by name; `BTreeMap`-sorted iteration feeds `/processes`
    /// (stable client-visible ordering).
    pub metadata: HashMap<ProcessName, Arc<ProcessMetadata>>,
    /// The lifecycle hub every `/sse/events` subscriber fans out from.
    /// Daemon-lifetime constant — like a process's output channel, it never
    /// resets.
    pub events: broadcast::Sender<LifecycleEvent>,
}

impl Grimoire {
    /// Build the catalog from a validated config (§5: eager allocation) and
    /// open the lifecycle hub. Screens take the layered `[server]` geometry.
    pub fn from_resolved(resolved: &ResolvedConfig, server: &EffectiveServer) -> Self {
        let mut metadata = HashMap::new();
        for (name, node) in &resolved.processes {
            metadata.insert(
                name.clone(),
                Arc::new(ProcessMetadata::new(
                    node.presets.clone().into_iter().collect(),
                    node.default_pin_preset.clone(),
                    node.default_dep_preset.clone(),
                    server.rows,
                    server.cols,
                    usize::try_from(server.scrollback)
                        .expect("u32 scrollback fits usize on every unix target"),
                )),
            );
        }
        Self {
            metadata,
            events: broadcast::channel(EVENT_CAPACITY).0,
        }
    }

    /// Look up a catalog entry by name — the SSE/output handlers' 404 line.
    pub fn metadata(&self, name: &ProcessName) -> Option<Arc<ProcessMetadata>> {
        self.metadata.get(name).cloned()
    }

    /// Whether a pin holds this process. Phase 10 replaces this stub with
    /// the real pins-vec lookup; until then nothing is ever pinned.
    pub fn is_pinned(&self, _name: &ProcessName) -> bool {
        false
    }

    /// Spawn the per-process tasks that relay state-watch changes into the
    /// lifecycle hub. Called once at boot (async context — the tasks need
    /// the runtime). The supervisor never needs the events sender for state
    /// changes: it moves the watch, the relay broadcasts. Sender-dropped
    /// (`Closed`) means the daemon is dying and the task winds down.
    pub fn relay_state_changes(self: &Arc<Self>) {
        for (name, meta) in &self.metadata {
            let name = name.clone();
            let mut state_rx = meta.state.subscribe();
            let events = self.events.clone();
            tokio::spawn(async move {
                loop {
                    if state_rx.changed().await.is_err() {
                        break;
                    }
                    let state = *state_rx.borrow_and_update();
                    let _ = events.send(LifecycleEvent::State {
                        name: name.clone(),
                        state,
                    });
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    use super::Grimoire;
    use crate::config::EffectiveServer;
    use crate::config::normalize;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::wire::LifecycleEvent;

    const TWO_PROCESSES: &str = "
processes:
  - name: postgres
    cmd: postgres
  - name: api
    presets:
      - name: production
        cmd: node
        args: [server.js]
        depends_on: [postgres]
      - name: debug
        cmd: node
        args: [--verbose]
        depends_on: [postgres]
";

    fn grimoire_from_yaml(yaml: &str) -> Grimoire {
        let loaded = crate::config::load(&write_temp(yaml)).expect("load");
        let resolved = normalize(loaded, &crate::util::paths::home_dir()).expect("normalize");
        let server = EffectiveServer {
            socket: Path::new("/tmp/unused.sock").to_path_buf(),
            rows: NonZeroU16::new(24).unwrap(),
            cols: NonZeroU16::new(80).unwrap(),
            scrollback: 1000,
        };
        Grimoire::from_resolved(&resolved, &server)
    }

    /// Unique temp config per call: a fixed name truncates under a
    /// concurrent reader (empty file → empty grimoire → mysterious
    /// assertion).
    fn write_temp(yaml: &str) -> std::path::PathBuf {
        static FILE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = FILE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "necroproc-grimoire-{}-{seq}.yaml",
            std::process::id()
        ));
        std::fs::write(&path, yaml).expect("write the temp config");
        path
    }

    #[test]
    fn the_catalog_is_built_eagerly_from_the_resolved_config() {
        let grimoire = grimoire_from_yaml(TWO_PROCESSES);

        assert_eq!(
            grimoire.metadata.len(),
            2,
            "every configured process, spawned or not"
        );
        let api = grimoire
            .metadata
            .get(&ProcessName::new("api"))
            .expect("api cataloged");
        assert_eq!(*api.state.borrow(), State::Idle, "born idle");
        assert_eq!(api.presets.len(), 2, "full preset catalog on the node");
        assert_eq!(
            api.default_pin_preset.as_str(),
            "production",
            "first-in-list default"
        );
        assert_eq!(api.default_dep_preset.as_str(), "production");
        assert_eq!(
            api.screen.lock().screen().size(),
            (NonZeroU16::new(24).unwrap(), NonZeroU16::new(80).unwrap()),
            "screen geometry from the layered [server]"
        );
    }

    #[tokio::test]
    async fn the_relay_broadcasts_state_changes_and_only_changes() {
        let grimoire = Arc::new(grimoire_from_yaml(TWO_PROCESSES));
        let mut events = grimoire.events.subscribe();
        grimoire.relay_state_changes();

        let api = grimoire
            .metadata
            .get(&ProcessName::new("api"))
            .expect("api cataloged");

        // No initial event: states arrive via GET /processes; the relay
        // forwards changes only.
        // (The relay task races its first poll; give it a beat to start.)
        tokio::time::sleep(Duration::from_millis(10)).await;
        api.state.send_replace(State::Summoning);
        tokio::time::sleep(Duration::from_millis(10)).await;
        let first = events.try_recv().expect("state change relayed");
        assert_eq!(
            first,
            LifecycleEvent::State {
                name: ProcessName::new("api"),
                state: State::Summoning,
            }
        );

        api.state.send_replace(State::Alive);
        tokio::time::sleep(Duration::from_millis(10)).await;
        let second = events.try_recv().expect("second change relayed");
        assert_eq!(
            second,
            LifecycleEvent::State {
                name: ProcessName::new("api"),
                state: State::Alive,
            }
        );
        assert!(
            events.try_recv().is_err(),
            "no phantom events — one broadcast per change"
        );
    }
}
