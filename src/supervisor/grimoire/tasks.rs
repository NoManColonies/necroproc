//! Task slots retain the latest terminal. Each execution has its own
//! channels, so late input, cancellation and inspectors stay on that run.
use super::*;
use crate::entity::ProcessInstruction;
use tokio::sync::mpsc;
use tokio::sync::watch;

#[derive(Default)]
struct Slot {
    retired: bool,
    geometry: Option<ScreenGeometry>,
    last: Option<Arc<Run>>,
}

#[derive(Default)]
pub(crate) struct Registry {
    slots: Mutex<HashMap<ProcessName, Slot>>,
    closing: std::sync::atomic::AtomicBool,
}

pub(crate) struct Run {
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
        self.meta.state.send_if_modified(|state| {
            if matches!(state, State::Summoning | State::Rising | State::Alive) {
                *state = State::Dying;
                true
            } else {
                false
            }
        });
    }
}

impl Registry {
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
            slots.entry(name.clone()).or_default();
        }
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

impl Grimoire {
    pub(crate) fn claim_task(
        self: &Arc<Self>,
        body: ProcessInstruction,
        token: String,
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
        meta.selection.send_replace(Some(body.clone()));
        meta.state.send_replace(State::Summoning);
        meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
        let output = meta.output_tx.subscribe();
        let (tx, input) = mpsc::channel(16);
        let run = Arc::new(Run {
            meta: Arc::new(meta),
            stop: watch::channel(false).0,
            exit: watch::channel(None).0,
            input: Mutex::new(Some(tx)),
            token,
            piped_stdin: body.pipes_stdin(),
        });
        slot.last = Some(run.clone());
        let active = run.clone();
        let owner = self.clone();
        tokio::spawn(async move {
            let code = watcher::task::drive(&active, body, input).await;
            let mut slots = owner.tasks.slots.lock();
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
}
