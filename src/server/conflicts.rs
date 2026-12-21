use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

use axum::http::StatusCode;

use super::ApiState;
use super::Failure;
use super::approval::Scope;
use super::approval::incoming;
use super::approval::stale;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::supervisor::admission::Reservation;
use crate::supervisor::forest::plan_closure;
use crate::wire::ApiError;

#[derive(serde::Deserialize)]
pub(super) struct StartQuery {
    #[serde(default)]
    pub force: bool,
}

fn resting(state: &State) -> bool {
    matches!(state, State::Idle | State::Banished)
}

impl ApiState {
    /// Run once before prompting and again under the commit guard.
    /// Only the latter pass reserves, atomically with checking peers.
    pub(super) fn starts(
        &self,
        scope: Scope<'_>,
        roots: &[ProcessName],
        force: bool,
        reserve: bool,
    ) -> Result<Option<Arc<Reservation>>, Failure> {
        let mut pending = self.approval.starts.lock();
        let g = &self.grimoire;
        let mut starts = BTreeMap::new();
        let mut add = |name: &ProcessName, body: &ProcessInstruction| {
            starts.insert(
                (name.clone(), body.preset.clone()),
                body.conflict_with.clone(),
            );
        };
        match scope {
            Scope::Pin(armed) => {
                let catalog = g.metadata.read();
                for (root, preset) in armed {
                    if g.armed_preset(root).as_ref() == Some(preset) {
                        continue;
                    }
                    let plan = plan_closure(&catalog, root, Some(preset))?;
                    for (name, body) in &plan.instructions {
                        let meta = &catalog[name];
                        let fresh = matches!(
                            *meta.state.borrow(),
                            State::Idle | State::Banished | State::Dying
                        );
                        if fresh
                            || (name == root
                                && meta
                                    .selection
                                    .borrow()
                                    .as_ref()
                                    .is_some_and(|s| s.preset != *preset))
                        {
                            add(name, body);
                        }
                    }
                }
            }
            Scope::Apply(fresh, restarts) => {
                // Only a vanished preset or a newly acquired dependency
                // starts a selection. Same-slot restarts keep coexistence.
                let mut deps = Vec::new();
                for name in roots {
                    let meta = g.metadata(name).ok_or_else(stale)?;
                    let active = meta.selection.borrow();
                    let prior = active.as_ref().ok_or_else(stale)?;
                    let next = incoming(&fresh.processes[name], prior, g.is_pinned(name));
                    if restarts.contains(name) && next.preset != prior.preset {
                        add(name, next);
                    }
                    deps.extend(&next.depends_on);
                }
                let mut seen = BTreeSet::new();
                while let Some(name) = deps.pop() {
                    if !seen.insert(name) {
                        continue;
                    }
                    let node = &fresh.processes[name];
                    let meta = g.metadata(name);
                    if meta.as_ref().is_some_and(|m| {
                        !matches!(
                            *m.state.borrow(),
                            State::Idle | State::Banished | State::Dying
                        )
                    }) {
                        continue;
                    }
                    let body = &node.presets[&node.default_dep_preset];
                    add(name, body);
                    deps.extend(&body.depends_on);
                }
            }
            _ => unreachable!("only pin and apply select new bodies"),
        }
        if starts.is_empty() {
            return Ok(None);
        }
        if !force {
            let proposed: BTreeSet<_> = starts.keys().map(|(n, _)| n.clone()).collect();
            let mut occupied = proposed.clone();
            let mut reverse = BTreeMap::<ProcessName, BTreeSet<ProcessName>>::new();
            let mut record = |peer: &ProcessName, rules: &[ProcessName]| {
                for target in rules {
                    if proposed.contains(target) {
                        reverse
                            .entry(target.clone())
                            .or_default()
                            .insert(peer.clone());
                    }
                }
            };
            for (peer, rules) in pending.keys() {
                occupied.insert(peer.clone());
                record(peer, rules);
            }
            for (peer, meta) in g.metadata.read().iter() {
                // Proposed bodies already check each other below. Don't let
                // the preset being replaced veto the destination plan.
                if proposed.contains(peer) || resting(&meta.state.borrow()) {
                    continue;
                }
                occupied.insert(peer.clone());
                let selection = meta.selection.borrow();
                let Some(active) = selection.as_ref() else {
                    continue;
                };
                // A rule-only sync updates the catalog, not the birth capture.
                if let Scope::Apply(fresh, _) = scope {
                    if let Some(node) = fresh.processes.get(peer) {
                        record(
                            peer,
                            &incoming(node, active, g.is_pinned(peer)).conflict_with,
                        );
                    }
                } else if let Some(body) = meta.config_view.read().presets.get(&active.preset) {
                    record(peer, &body.conflict_with);
                }
            }
            for ((name, preset), peers) in &starts {
                let mut blocked = reverse.remove(name).unwrap_or_default();
                blocked.extend(peers.iter().filter(|p| occupied.contains(*p)).cloned());
                if !blocked.is_empty() {
                    let blocked = blocked.iter().map(ProcessName::as_str).collect::<Vec<_>>();
                    return Err(Failure(
                        ApiError::new(format!(
                            "conflict_with: {name} ({preset}) blocked by {}",
                            blocked.join(", ")
                        )),
                        StatusCode::CONFLICT,
                    ));
                }
            }
        }
        Ok(reserve.then(|| {
            Reservation::claim(
                &self.approval.starts,
                &mut pending,
                starts
                    .into_iter()
                    .map(|((name, _), rules)| (name, rules))
                    .collect(),
            )
        }))
    }
}
