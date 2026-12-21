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
        let proposed: BTreeSet<_> = starts.keys().map(|(n, _)| n.clone()).collect();
        if !force {
            for ((name, preset), peers) in starts {
                let blocked = peers
                    .iter()
                    .filter(|peer| {
                        proposed.contains(*peer)
                            || pending.contains_key(*peer)
                            || g.metadata(peer)
                                .is_some_and(|m| !resting(&m.state.borrow()))
                    })
                    .map(ProcessName::as_str)
                    .collect::<Vec<_>>();
                if !blocked.is_empty() {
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
        Ok((reserve && !proposed.is_empty()).then(|| {
            Reservation::claim(
                &self.approval.starts,
                &mut pending,
                proposed.into_iter().collect(),
            )
        }))
    }
}
