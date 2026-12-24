//! Task slots retain the latest terminal. Each execution has its own
//! channels, so late input, cancellation and inspectors stay on that run.
use super::*;
use crate::entity::ProcessInstruction;
use crate::wire::TaskSummary;
use crate::wire::TasksSnapshot;
use tokio::sync::mpsc;
use tokio::sync::watch;

#[derive(Default)]
struct Slot {
    // Protect direct dependencies from unpin even during acquisition.
    roots: Vec<ProcessName>,
    retired: bool,
    dismissed: bool,
    categories: Vec<crate::entity::CategoryName>,
    geometry: Option<ScreenGeometry>,
    last: Option<Arc<Run>>,
}

#[derive(Default)]
pub(crate) struct Registry {
    slots: Mutex<HashMap<ProcessName, Slot>>,
    closing: std::sync::atomic::AtomicBool,
}

pub(crate) struct Run {
    name: ProcessName,
    events: broadcast::Sender<LifecycleEvent>,
    pid: Mutex<Option<u32>>,
    pub meta: Arc<ProcessMetadata>,
    pub stop: watch::Sender<bool>,
    pub exit: watch::Sender<Option<u8>>,
    pub input: Mutex<Option<mpsc::Sender<bytes::Bytes>>>,
    pub token: String,
    /// The last startup hook pipes this task's stdin: the executor's
    /// bytes have no way in and are refused.
    pub piped_stdin: bool,
}

impl Run {
    pub fn running(&self) -> bool {
        self.exit.borrow().is_none()
    }

    pub fn abort(&self) {
        self.stop.send_replace(true);
        self.transition(
            |s| matches!(s, State::Summoning | State::Rising | State::Alive),
            State::Dying,
        );
    }

    // Publish under the state lock: a fast child can cross several states
    // before a watch receiver wakes, and none of those events may be lost.
    pub fn transition(&self, from: impl FnOnce(&State) -> bool, next: State) -> bool {
        self.meta.state.send_if_modified(|state| {
            if !from(state) {
                return false;
            }
            *state = next.clone();
            let _ = self.events.send(LifecycleEvent::TaskState {
                name: self.name.clone(),
                state: next,
            });
            true
        })
    }

    pub fn alive(&self, pid: u32) {
        *self.pid.lock() = Some(pid);
        self.transition(|s| *s == State::Rising, State::Alive);
    }
}

impl Registry {
    pub(super) fn holds(&self, name: &ProcessName) -> bool {
        self.slots
            .lock()
            .values()
            .any(|slot| slot.roots.contains(name))
    }

    pub(super) fn roots(&self) -> std::collections::BTreeSet<ProcessName> {
        self.slots
            .lock()
            .values()
            .flat_map(|s| s.roots.iter().cloned())
            .collect()
    }

    pub fn new(config: &ResolvedConfig) -> Self {
        let registry = Self::default();
        registry.sync(config);
        registry
    }

    pub fn sync(&self, config: &ResolvedConfig) {
        let mut slots = self.slots.lock();
        slots.retain(|name, slot| {
            slot.retired = !config.tasks.contains_key(name);
            if slot.retired {
                if let Some(run) = &slot.last
                    && run.running()
                {
                    run.abort();
                    return true;
                }
                return false;
            }
            true
        });
        for name in config.tasks.keys() {
            slots
                .entry(name.clone())
                .or_default()
                .categories
                .clone_from(&config.task_categories[name]);
        }
    }

    pub fn snapshot(&self) -> TasksSnapshot {
        let mut tasks: Vec<_> = self
            .slots
            .lock()
            .iter()
            .filter(|(_, slot)| !slot.retired && !slot.dismissed)
            .map(|(name, slot)| {
                let state = slot
                    .last
                    .as_ref()
                    .map_or(State::Idle, |r| r.meta.state.borrow().clone());
                let pid = slot
                    .last
                    .as_ref()
                    .filter(|_| state == State::Alive)
                    .and_then(|r| *r.pid.lock());
                TaskSummary {
                    name: name.clone(),
                    state,
                    pid,
                    categories: slot.categories.clone(),
                    depends_on: slot.roots.clone(),
                }
            })
            .collect();
        tasks.sort_by(|a, b| a.name.cmp(&b.name));
        TasksSnapshot { tasks }
    }

    pub fn refresh(&self, events: &broadcast::Sender<LifecycleEvent>) -> bool {
        let mut changed = false;
        for (name, slot) in self.slots.lock().iter_mut() {
            if !slot.retired
                && !slot.dismissed
                && let Some(run) = &slot.last
                && !run.running()
                && TaskSummary::refreshable(&run.meta.state.borrow())
            {
                slot.dismissed = true;
                changed = true;
                let _ = events.send(LifecycleEvent::TaskState {
                    name: name.clone(),
                    state: State::Idle,
                });
            }
        }
        changed
    }

    pub fn get(&self, name: &ProcessName) -> Option<Option<Arc<Run>>> {
        self.slots
            .lock()
            .get(name)
            .filter(|s| !s.retired)
            .map(|s| s.last.clone())
    }

    pub fn resize(&self, name: &ProcessName, geometry: ScreenGeometry) -> Option<bool> {
        let mut slots = self.slots.lock();
        let slot = slots.get_mut(name).filter(|s| !s.retired)?;
        if let Some(run) = &slot.last
            && run.running()
        {
            return Some(run.meta.geometry.send_replace(geometry.clone()) != geometry);
        }
        Some(slot.geometry.replace(geometry.clone()).as_ref() != Some(&geometry))
    }

    pub fn release_seat(&self, name: &ProcessName) -> bool {
        let mut slots = self.slots.lock();
        let Some(slot) = slots.get_mut(name) else {
            return false;
        };
        slot.geometry = None;
        true
    }

    pub fn stop_all(&self) {
        let slots = self.slots.lock();
        self.closing
            .store(true, std::sync::atomic::Ordering::Relaxed);
        for run in slots.values().filter_map(|s| s.last.as_ref()) {
            if run.running() {
                run.abort();
            }
        }
    }

    pub(super) fn at_rest(&self) -> bool {
        self.slots
            .lock()
            .values()
            .all(|s| s.last.as_ref().is_none_or(|r| !r.running()))
    }
}

/// Keep admission stable through the gate, never for the task's lifetime.
pub(crate) struct Start {
    pub plan: crate::supervisor::forest::Plan,
    pub commit: tokio::sync::OwnedRwLockReadGuard<()>,
    pub reservation: Option<Arc<crate::supervisor::admission::Reservation>>,
}

impl Grimoire {
    pub(crate) fn claim_task(
        self: &Arc<Self>,
        body: ProcessInstruction,
        token: String,
        start: Start,
    ) -> Option<(Arc<Run>, broadcast::Receiver<crate::entity::OutputChunk>)> {
        let name = body.process.clone();
        let mut slots = self.tasks.slots.lock();
        if self
            .tasks
            .closing
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return None;
        }
        let slot = slots.get_mut(&name)?;
        if slot.retired || slot.last.as_ref().is_some_and(|run| run.running()) {
            return None;
        }
        let size = slot
            .geometry
            .take()
            .unwrap_or_else(|| self.boot_geometry.clone());
        let mut meta = ProcessMetadata::new(
            &name,
            HashMap::from([(body.preset.clone(), body.clone())]),
            body.preset.clone(),
            body.preset.clone(),
            true,
            size.rows.try_into().unwrap(),
            size.cols.try_into().unwrap(),
            size.scrollback_capacity,
        );
        meta.banner_zone = self.banner_zone.clone();
        // Bridge live handles until acquisition installs the full edge
        // list. An unpin between claim and worker dispatch may otherwise
        // drop the last Arc even though the slot already counts as a root.
        *meta.deps.lock() = body
            .depends_on
            .iter()
            .filter_map(|dep| self.handle(dep))
            .filter(|h| !matches!(*h.state.borrow(), State::Dying | State::Banished))
            .map(|h| crate::entity::DependencyEdge::direct(h, false))
            .collect();
        meta.selection.send_replace(Some(body.clone()));
        meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
        let output = meta.output_tx.subscribe();
        let (tx, input) = mpsc::channel(16);
        let run = Arc::new(Run {
            name: name.clone(),
            events: self.events.clone(),
            pid: Mutex::new(None),
            meta: Arc::new(meta),
            stop: watch::channel(false).0,
            exit: watch::channel(None).0,
            input: Mutex::new(Some(tx)),
            token,
            piped_stdin: body.pipes_stdin(),
        });
        slot.dismissed = false;
        slot.last = Some(run.clone());
        run.transition(|_| true, State::Summoning);
        slot.roots.clone_from(&body.depends_on);
        let active = run.clone();
        let owner = self.clone();
        tokio::spawn(async move {
            let (state, code) = watcher::task::drive(&owner, &active, body, input, start).await;
            owner.release_task_edges(&name, &active).await;
            let mut slots = owner.tasks.slots.lock();
            active.transition(|_| true, state);
            active.exit.send_replace(Some(code));
            if let Some(slot) = slots.get_mut(&name) {
                slot.geometry = None;
                if slot.retired {
                    slots.remove(&name);
                }
            }
        });
        Some((run, output))
    }

    async fn release_task_edges(&self, name: &ProcessName, run: &Run) {
        self.tasks
            .slots
            .lock()
            .get_mut(name)
            .expect("active task retains its slot")
            .roots
            .clear();
        let edges = std::mem::take(&mut *run.meta.deps.lock());
        if edges.is_empty() {
            return;
        }
        self.restore_ownership();
        let mut waits = Vec::new();
        for edge in &edges {
            if let Some(handle) = edge.direct_handle() {
                self.release_mark(handle, name);
                if matches!(*handle.state.borrow(), State::Dying) {
                    waits.push(handle.state.subscribe());
                }
            }
        }
        drop(edges);
        let deadline = tokio::time::Instant::now() + super::LANDING_LIMIT;
        for mut state in waits {
            if tokio::time::timeout_at(deadline, state.wait_for(|s| !matches!(s, State::Dying)))
                .await
                .is_err()
            {
                tracing::warn!(%name, "task dependency teardown timed out");
                break;
            }
        }
    }
}
