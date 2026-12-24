//! Reserve proposed starts before handing work to detached tasks.
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;

use super::forest::Plan;
use super::grimoire::Grimoire;
use crate::config::ResolvedConfig;
use crate::config::ResolvedProcess;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;

type Catalog = HashMap<ProcessName, Arc<ProcessMetadata>>;

pub(crate) fn incoming<'a>(
    node: &'a ResolvedProcess,
    active: &ProcessInstruction,
    pinned: bool,
) -> &'a ProcessInstruction {
    node.presets.get(&active.preset).unwrap_or_else(|| {
        let fallback = if pinned {
            &node.default_pin_preset
        } else {
            &node.default_dep_preset
        };
        &node.presets[fallback]
    })
}

fn needs_birth(meta: &ProcessMetadata) -> bool {
    matches!(
        *meta.state.borrow(),
        State::Idle | State::Banished | State::Dying
    )
}

/// Only starts check rules. The larger edge map also describes reuse,
/// so a co-holder anywhere in the request can keep a peer standing.
#[derive(Default)]
pub(crate) struct Projection {
    pub starts: BTreeMap<(ProcessName, PresetName), Vec<ProcessName>>,
    edges: BTreeMap<ProcessName, Vec<ProcessName>>,
    removed: BTreeSet<ProcessName>,
    roots: BTreeSet<ProcessName>,
    new_pins: BTreeSet<ProcessName>,
}

impl Projection {
    fn start(&mut self, name: &ProcessName, body: &ProcessInstruction) {
        self.starts.insert(
            (name.clone(), body.preset.clone()),
            body.conflict_with.clone(),
        );
    }

    pub fn pin(&mut self, catalog: &Catalog, root: &ProcessName, plan: &Plan) {
        self.new_pins.insert(root.clone());
        for (name, body) in &plan.instructions {
            let meta = &catalog[name];
            let active = meta.selection.borrow();
            let swap = name == root && active.as_ref().is_some_and(|s| s.preset != body.preset);
            let starting = needs_birth(meta) || swap;
            if starting {
                self.start(name, body);
                if name == root {
                    self.roots.insert(root.clone());
                }
            }
            // An explicit root choice wins over reuse by a sibling plan.
            if name == root || !self.new_pins.contains(name) {
                let selected = if starting {
                    body
                } else {
                    active.as_ref().unwrap_or(body)
                };
                self.edges.insert(name.clone(), selected.depends_on.clone());
            }
        }
    }

    pub fn task(&mut self, catalog: &Catalog, plan: &Plan) {
        for (name, body) in &plan.instructions {
            if needs_birth(&catalog[name]) {
                self.start(name, body);
            }
        }
    }

    pub fn apply(
        g: &Grimoire,
        catalog: &Catalog,
        fresh: &ResolvedConfig,
        restarts: &[ProcessName],
    ) -> Self {
        let mut change = Self::default();
        let mut deps = Vec::new();
        for (name, meta) in catalog {
            let Some(node) = fresh.processes.get(name) else {
                change.removed.insert(name.clone());
                continue;
            };
            if needs_birth(meta) {
                continue;
            }
            let active = meta.selection.borrow();
            let Some(prior) = active.as_ref() else {
                continue;
            };
            let next = incoming(node, prior, g.is_pinned(name));
            change.edges.insert(name.clone(), next.depends_on.clone());
            if restarts.contains(name) || prior.depends_on != next.depends_on {
                change.roots.insert(name.clone());
                if restarts.contains(name) && prior.preset != next.preset {
                    change.start(name, next);
                }
                deps.extend(&next.depends_on);
            }
        }
        while let Some(name) = deps.pop() {
            if change.edges.contains_key(name) || catalog.get(name).is_some_and(|m| !needs_birth(m))
            {
                continue;
            }
            let node = &fresh.processes[name];
            let body = &node.presets[&node.default_dep_preset];
            change.start(name, body);
            change.edges.insert(name.clone(), body.depends_on.clone());
            deps.extend(&body.depends_on);
        }
        change
    }

    pub fn retiring(&self, g: &Grimoire, catalog: &Catalog) -> BTreeSet<ProcessName> {
        let mut proposed: BTreeSet<_> = self.starts.keys().map(|(name, _)| name.clone()).collect();
        // Pinning a reused dependency makes it a root too. An apply
        // rewire by itself never grants a dependency a new pin.
        proposed.extend(self.new_pins.iter().cloned());
        g.retiring(catalog, &self.edges, &self.roots, &self.removed, &proposed)
    }

    /// Capture the state watches before any apply task can detach an
    /// edge or remove its metadata. Each walk waits only for names in
    /// its own incoming closure, never for the whole request's pruning.
    pub fn holds(&self, catalog: &Catalog, retired: &BTreeSet<ProcessName>) -> Holds {
        let mut holds = Holds::new();
        if retired.is_empty() {
            return holds;
        }
        let mut waits: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
        for ((name, _), rules) in &self.starts {
            for peer in rules {
                if retired.contains(peer) {
                    waits.entry(name).or_default().insert(peer);
                }
            }
        }
        if waits.is_empty() {
            return holds;
        }
        for root in &self.roots {
            let mut pending = vec![root];
            let mut seen = BTreeSet::new();
            let mut hold = Hold::default();
            while let Some(name) = pending.pop() {
                if !seen.insert(name) {
                    continue;
                }
                if let Some(peers) = waits.get(name) {
                    for &peer in peers {
                        if let Some(meta) = catalog.get(peer)
                            && !matches!(*meta.state.borrow(), State::Idle | State::Banished)
                        {
                            hold.peers.insert(peer.clone(), meta.state.subscribe());
                        }
                    }
                }
                if let Some(edges) = self.edges.get(name) {
                    for dep in edges {
                        if catalog.get(dep).is_none_or(|meta| needs_birth(meta)) {
                            pending.push(dep);
                        } else if name != root && dep != root && !self.edges[root].contains(dep) {
                            // A missing intermediate can't own its live child
                            // yet. Bridge that edge until acquisition lands.
                            hold.bridges.insert(dep.clone());
                        }
                    }
                }
            }
            if !hold.peers.is_empty() {
                holds.insert(root.clone(), hold);
            }
        }
        holds
    }
}

pub(crate) type Holds = BTreeMap<ProcessName, Hold>;

#[derive(Clone, Debug, Default)]
pub(crate) struct Hold {
    pub peers: BTreeMap<ProcessName, tokio::sync::watch::Receiver<State>>,
    pub bridges: BTreeSet<ProcessName>,
}

// Keep each destination's rules visible before its selection is published.
// Overlapping walks can reserve different bodies for the same name.
type Claim = (ProcessName, Vec<ProcessName>);
pub(crate) type Pending = Arc<Mutex<BTreeMap<Claim, usize>>>;

pub(crate) struct Reservation {
    pending: Pending,
    claims: Vec<Claim>,
    pub holds: Holds,
}

impl Reservation {
    pub(crate) fn claim(
        pending: &Pending,
        counts: &mut BTreeMap<Claim, usize>,
        claims: Vec<Claim>,
        holds: Holds,
    ) -> Arc<Self> {
        for claim in &claims {
            *counts.entry(claim.clone()).or_default() += 1;
        }
        Arc::new(Self {
            pending: pending.clone(),
            claims,
            holds,
        })
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut pending = self.pending.lock();
        for claim in &self.claims {
            let count = pending.get_mut(claim).expect("reserved until release");
            *count -= 1;
            if *count == 0 {
                pending.remove(claim);
            }
        }
    }
}
