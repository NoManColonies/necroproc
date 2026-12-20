//! The server chooses the operation. No wire field grants an exemption.
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::http::StatusCode;
use tokio::sync::RwLock;
use tokio::sync::watch;

use super::ApiState;
use super::Failure;
use crate::config::ResolvedConfig;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::wire::ApiError;

#[derive(Default)]
pub(super) struct Gate {
    pub rotations:
        parking_lot::Mutex<std::collections::HashMap<[u8; 32], super::secrets::Rotation>>,
    // Only the commit phase takes this lock. Keep the config stable
    // while a pin resolves its closure against the catalog.
    pub commits: Arc<RwLock<()>>,
    #[cfg(test)]
    pub prompt: Option<Box<dyn Fn(String) -> bool + Send + Sync>>,
}

pub(super) fn stale() -> Failure {
    Failure(
        ApiError::new("operation changed; retry with a fresh approval"),
        StatusCode::CONFLICT,
    )
}

struct Target {
    name: ProcessName,
    pin: Option<PresetName>,
    attempt: u32,
    state: watch::Receiver<State>,
    selection: watch::Receiver<Option<ProcessInstruction>>,
}

pub(super) struct Plan {
    current: Arc<ResolvedConfig>,
    targets: Vec<Target>,
}

impl Plan {
    pub fn check(&self, api: &ApiState) -> Result<(), Failure> {
        let g = &api.grimoire;
        if *api.going_down.borrow()
            || !Arc::ptr_eq(&self.current, &api.config.current())
            || self.targets.iter().any(|t| {
                !matches!(t.state.has_changed(), Ok(false))
                    || !matches!(t.selection.has_changed(), Ok(false))
                    || t.pin != g.armed_preset(&t.name)
                    || g.metadata(&t.name)
                        .is_none_or(|m| m.attempts.load(Ordering::Relaxed) != t.attempt)
            })
        {
            return Err(stale());
        }
        Ok(())
    }
}

impl ApiState {
    pub(super) fn commit(
        &self,
        plan: &Plan,
    ) -> Result<Option<tokio::sync::OwnedRwLockReadGuard<()>>, Failure> {
        if !self.guarded() {
            return Ok(None);
        }
        let guard = self
            .approval
            .commits
            .clone()
            .try_read_owned()
            .map_err(|_| stale())?;
        plan.check(self)?;
        Ok(Some(guard))
    }

    pub(super) fn guarded(&self) -> bool {
        #[cfg(test)]
        return self.approval.prompt.is_some();
        #[cfg(not(test))]
        cfg!(target_os = "macos")
    }

    pub(super) async fn approve(
        &self,
        current: Arc<ResolvedConfig>,
        action: &str,
        names: &[ProcessName],
        presets: &[(ProcessName, PresetName)],
    ) -> Result<Plan, Failure> {
        let mut plan = Plan {
            current,
            targets: Vec::new(),
        };
        if !self.guarded() || names.is_empty() {
            return Ok(plan);
        }
        let mut pending = names.to_vec();
        let mut seen = BTreeSet::new();
        while let Some(name) = pending.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            let meta = self.grimoire.metadata(&name).ok_or_else(stale)?;
            let selection = meta.selection.subscribe();
            let body = presets
                .iter()
                .find(|(n, _)| n == &name)
                .and_then(|(_, preset)| meta.preset(preset))
                .or_else(|| selection.borrow().clone())
                .unwrap_or_else(|| meta.default_dep());
            pending.extend(body.depends_on);
            plan.targets.push(Target {
                pin: self.grimoire.armed_preset(&name),
                name,
                attempt: meta.attempts.load(Ordering::Relaxed),
                state: meta.state.subscribe(),
                selection,
            });
        }
        let labels = names
            .iter()
            .map(|n| match presets.iter().find(|(target, _)| target == n) {
                Some((_, p)) => format!("{} ({})", n.as_str(), p.as_str()),
                None => n.as_str().to_owned(),
            })
            .collect::<Vec<_>>()
            .join(", ");
        let reason = format!("{action}: {labels}");
        #[cfg(test)]
        let result = self.approval.prompt.as_ref().unwrap()(reason)
            .then_some(())
            .ok_or("device owner authentication refused");
        #[cfg(not(test))]
        let result = crate::owner::authenticate(reason).await;
        result.map_err(|why| Failure(ApiError::new(why), StatusCode::FORBIDDEN))?;
        plan.check(self)?;
        Ok(plan)
    }
}
