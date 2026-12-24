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
use crate::entity::DegradedReason;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::supervisor::RaiseReason;
use crate::supervisor::admission::incoming;
use crate::supervisor::spawn::before_init_speaks;
use crate::wire::ApiError;

#[derive(Default)]
pub(super) struct Gate {
    pub starts: crate::supervisor::admission::Pending,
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
    bypass: Option<u64>,
    current: Arc<ResolvedConfig>,
    targets: Vec<Target>,
}

impl Plan {
    pub fn check(&self, api: &ApiState) -> Result<(), Failure> {
        let g = &api.grimoire;
        if *api.going_down.borrow()
            || self
                .bypass
                .is_some_and(|rev| api.config.seal_state() != (rev, true))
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

#[derive(Clone, Copy)]
pub(super) enum Scope<'a> {
    Exec(&'a ProcessInstruction),
    Pin(&'a [(ProcessName, PresetName)]),
    Restart,
    Revive,
    Apply(&'a ResolvedConfig, &'a [ProcessName]),
    Overwrite,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Intent {
    Root,
    Acquire,
    Retry,
}

fn consumes(body: &ProcessInstruction, init: bool) -> bool {
    !body.secrets.is_empty()
        || !body.seals.is_empty()
        || body.pre_spawn.iter().any(|h| !h.secrets.is_empty())
        || (init && body.before_init.iter().any(|h| !h.secrets.is_empty()))
}

impl ApiState {
    // An edge-only apply keeps the parent alive but may launch a new
    // dependency. Include the parent for validation, not as a restart.
    pub(super) fn apply_scope(
        &self,
        fresh: &ResolvedConfig,
        restarts: &[ProcessName],
    ) -> Vec<ProcessName> {
        fresh
            .processes
            .iter()
            .filter_map(|(name, node)| {
                if restarts.contains(name) {
                    return Some(name.clone());
                }
                let meta = self.grimoire.metadata(name)?;
                if matches!(
                    *meta.state.borrow(),
                    State::Idle | State::Banished | State::Dying
                ) {
                    return None;
                }
                let active = meta.selection.borrow().clone()?;
                let next = incoming(node, &active, self.grimoire.is_pinned(name));
                (active.depends_on != next.depends_on).then(|| name.clone())
            })
            .collect()
    }

    pub(super) fn commit(
        &self,
        plan: &Plan,
    ) -> Result<Option<tokio::sync::OwnedRwLockReadGuard<()>>, Failure> {
        if !self.guarded() {
            return Ok(None);
        }
        self.commit_selection(plan).map(Some)
    }

    /// Pin admission must keep its checked catalog stable through
    /// the worker's selection phase, including on non-macOS hosts.
    pub(super) fn commit_selection(
        &self,
        plan: &Plan,
    ) -> Result<tokio::sync::OwnedRwLockReadGuard<()>, Failure> {
        let guard = self
            .approval
            .commits
            .clone()
            .try_read_owned()
            .map_err(|_| stale())?;
        plan.check(self)?;
        Ok(guard)
    }

    pub(super) fn guarded(&self) -> bool {
        #[cfg(test)]
        return self.approval.prompt.is_some();
        #[cfg(not(test))]
        cfg!(target_os = "macos")
    }

    fn inspect(
        &self,
        plan: &mut Plan,
        names: &[ProcessName],
        scope: Scope<'_>,
    ) -> Result<bool, Failure> {
        let mut prompt = matches!(scope, Scope::Overwrite);
        // retry_closure also names failed descendants for the wire. Only
        // the root is commanded; the retry walk decides which deps run.
        let roots = if matches!(scope, Scope::Restart) {
            &names[..1]
        } else {
            names
        };
        let intent = if matches!(scope, Scope::Exec(_)) {
            Intent::Retry
        } else {
            Intent::Root
        };
        let mut pending: Vec<_> = roots.iter().cloned().map(|n| (n, intent)).collect();
        let mut seen = BTreeSet::new();
        while let Some((name, intent)) = pending.pop() {
            if !seen.insert((name.clone(), intent)) {
                continue;
            }
            let proposed = match scope {
                Scope::Apply(fresh, _) => Some(fresh.processes.get(&name).ok_or_else(stale)?),
                _ => None,
            };
            let Some(meta) = self.grimoire.metadata(&name) else {
                // A new dependency exists only in the pending catalog.
                let node = proposed.ok_or_else(stale)?;
                let body = &node.presets[&node.default_dep_preset];
                prompt |= consumes(body, true);
                pending.extend(body.depends_on.iter().cloned().map(|n| (n, Intent::Retry)));
                continue;
            };
            let selection = meta.selection.subscribe();
            let state = meta.state.subscribe();
            let prior = state.borrow().clone();
            let active = selection.borrow().clone();
            let pin = self.grimoire.armed_preset(&name);
            plan.targets.push(Target {
                pin: pin.clone(),
                name: name.clone(),
                attempt: meta.attempts.load(Ordering::Relaxed),
                state,
                selection,
            });
            let resting = matches!(prior, State::Idle | State::Banished | State::Dying);
            let (body, reason) = if intent != Intent::Root && resting {
                let body = active
                    .clone()
                    .filter(|_| !matches!(prior, State::Dying))
                    .unwrap_or_else(|| match proposed {
                        Some(node) => node.presets[&node.default_dep_preset].clone(),
                        None => meta.default_dep(),
                    });
                (body, RaiseReason::Spawn)
            } else if intent == Intent::Retry
                && matches!(prior, State::Crashed(_) | State::DepsFailed)
            {
                let selected = active.as_ref().ok_or_else(stale)?;
                let body = proposed
                    .and_then(|node| node.presets.get(&selected.preset))
                    .cloned()
                    .unwrap_or_else(|| meta.fresh_instruction(selected));
                (body, RaiseReason::DepsRetry)
            } else if intent != Intent::Root {
                // A live dep is a stability guard, not another launch.
                continue;
            } else if let Scope::Pin(armed) = scope {
                let (_, preset) = armed.iter().find(|(n, _)| n == &name).ok_or_else(stale)?;
                let failed = matches!(prior, State::Crashed(_) | State::DepsFailed);
                if pin.as_ref() == Some(preset) && !failed {
                    continue;
                }
                let body = meta.preset(preset).ok_or_else(stale)?;
                if resting {
                    (body, RaiseReason::Spawn)
                } else if active.as_ref().is_some_and(|a| a.preset != *preset) {
                    (body, RaiseReason::PresetSwap)
                } else if failed {
                    (body, RaiseReason::DepsRetry)
                } else {
                    continue;
                }
            } else if let Scope::Apply(_, restarts) = scope {
                let body = incoming(
                    proposed.ok_or_else(stale)?,
                    active.as_ref().ok_or_else(stale)?,
                    pin.is_some(),
                );
                if !restarts.contains(&name) {
                    pending.extend(
                        body.depends_on
                            .iter()
                            .cloned()
                            .map(|n| (n, Intent::Acquire)),
                    );
                    continue;
                }
                (body.clone(), RaiseReason::ConfigApply)
            } else {
                let Some(active) = &active else { continue };
                let reason = match prior {
                    State::DepsFailed | State::Degraded(DegradedReason::Dependency) => {
                        RaiseReason::DepsRetry
                    }
                    State::Crashed(_) => RaiseReason::Revive,
                    State::Alive | State::Degraded(_) => RaiseReason::ManualRestart,
                    _ => continue,
                };
                (meta.fresh_instruction(active), reason)
            };
            let init =
                before_init_speaks(reason, &body.before_init, &meta.birth_before_init.lock());
            prompt |= consumes(&body, init);
            let drift = active.as_ref().is_some_and(|old| old.preset != body.preset);
            let next = if reason.gates_deps(drift) {
                Intent::Retry
            } else {
                Intent::Acquire
            };
            pending.extend(body.depends_on.into_iter().map(|n| (n, next)));
        }
        Ok(prompt)
    }

    pub(super) async fn approve(
        &self,
        current: Arc<ResolvedConfig>,
        action: &str,
        names: &[ProcessName],
        scope: Scope<'_>,
    ) -> Result<Plan, Failure> {
        let mut plan = Plan {
            bypass: None,
            current,
            targets: Vec::new(),
        };
        if !self.guarded() {
            return Ok(plan);
        }
        let (revision, sealed) = self.config.seal_state();
        if sealed
            && matches!(
                scope,
                Scope::Pin(_) | Scope::Restart | Scope::Revive | Scope::Exec(_)
            )
        {
            self.config.verify_seal(None).await.map_err(|_| stale())?;
            if self.config.seal_state() == (revision, true) {
                plan.bypass = Some(revision);
                plan.check(self)?;
                return Ok(plan);
            }
        }
        let needs_owner = match scope {
            Scope::Exec(body) => {
                let deps = self.inspect(&mut plan, &body.depends_on, scope)?;
                deps || consumes(body, true)
            }
            _ => !names.is_empty() && self.inspect(&mut plan, names, scope)?,
        };
        if !(needs_owner || self.config.has_seal() && matches!(scope, Scope::Apply(..))) {
            plan.check(self)?;
            return Ok(plan);
        }
        let presets = match scope {
            Scope::Pin(armed) => armed,
            _ => &[],
        };
        let labels = names
            .iter()
            .map(|n| match presets.iter().find(|(target, _)| target == n) {
                Some((_, p)) => format!("{} ({})", n.as_str(), p.as_str()),
                None => n.as_str().to_owned(),
            })
            .collect::<Vec<_>>()
            .join(", ");
        let reason = if labels.is_empty() {
            action.to_owned()
        } else {
            format!("{action}: {labels}")
        };
        self.authenticate(reason).await?;
        plan.check(self)?;
        Ok(plan)
    }

    pub(super) async fn authenticate(&self, reason: String) -> Result<(), Failure> {
        #[cfg(test)]
        let result = self.approval.prompt.as_ref().unwrap()(reason)
            .then_some(())
            .ok_or("device owner authentication refused");
        #[cfg(not(test))]
        let result = crate::owner::authenticate(reason).await;
        result.map_err(|why| Failure(ApiError::new(why), StatusCode::FORBIDDEN))
    }
}
