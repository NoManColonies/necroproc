use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

use axum::http::StatusCode;

use super::ApiState;
use super::Failure;
use super::approval::Scope;
use super::approval::stale;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::supervisor::admission::Projection;
use crate::supervisor::admission::Reservation;
use crate::supervisor::admission::incoming;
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
        let catalog = g.metadata.read();
        let mut change = Projection::default();
        match scope {
            Scope::Exec(body) => {
                let plan = crate::supervisor::forest::plan_task(&catalog, body)?;
                change.task(&catalog, &plan);
            }
            Scope::Pin(armed) => {
                for (root, preset) in armed {
                    if g.armed_preset(root).as_ref() == Some(preset) {
                        continue;
                    }
                    let plan = plan_closure(&catalog, root, Some(preset))?;
                    change.pin(&catalog, root, &plan);
                }
            }
            Scope::Apply(fresh, restarts) => {
                for name in roots {
                    if catalog
                        .get(name)
                        .is_none_or(|m| m.selection.borrow().is_none())
                    {
                        return Err(stale());
                    }
                }
                change = Projection::apply(g, &catalog, fresh, restarts);
            }
            _ => unreachable!("only pin, exec and apply select new bodies"),
        }
        let starts = &change.starts;
        if starts.is_empty() {
            return Ok(None);
        }
        let retiring = change.retiring(g, &catalog);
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
            for (peer, meta) in catalog.iter() {
                // Proposed bodies already check each other below. Don't let
                // the preset being replaced veto the destination plan.
                if proposed.contains(peer)
                    || resting(&meta.state.borrow())
                    || retiring.contains(peer)
                {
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
            for ((name, preset), peers) in starts {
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
            let holds = change.holds(&catalog, &retiring);
            Reservation::claim(
                &self.approval.starts,
                &mut pending,
                change
                    .starts
                    .into_iter()
                    .map(|((name, _), rules)| (name, rules))
                    .collect(),
                holds,
            )
        }))
    }
}
