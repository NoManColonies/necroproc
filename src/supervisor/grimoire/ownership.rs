//! THE OWNERSHIP LAW FOR CYCLIC DEPENDENCIES:
//!
//! Strong refs to a [`ProcessHandle`] live in exactly `{pins entries,
//! Direct entries in ProcessMetadata::deps}`. Without weak cycle-closing
//! edges, a running cycle would co-hold itself forever across `unpin`.
//!
//! This module owns the two mechanics that keep ownership a dynamic forest
//! without channels on `ProcessHandle`:
//!
//! 1. **Registration at wiring** ([`register_edge`]): every wiring site
//!    (`drive_raise`, `drive_retry`, `drive_restart`, `rewire_deps`) maps
//!    each [`Acquired`] handle through one pure rule:
//!    - `Direct(Arc)` iff not cyclic-marked, OR this attempt constructed /
//!      claimed the handle (keep-alive for what we raised), OR reused past
//!      `Summoning`.
//!    - `Cyclic(Weak)` iff cyclic-marked AND reused mid-`Summoning` — the
//!      cycle's closing edge, claimed by someone else.
//!
//! 2. **Eager recompute** ([`Grimoire::restore_ownership`]): after every
//!    structural stroke (pin, unpin, surgical release, rewire, retry,
//!    restart, banish), one deterministic two-phase restore pass runs:
//!    - **PROMOTE** to fixpoint: any alive handle unreachable from the
//!      pins gains a `Direct` edge from the name-first incoming
//!      `Cyclic(Weak)` whose source is already pin-rooted (handles weak
//!      chains transitively).
//!    - **DEMOTE** (single deterministic pass, `(owner, target)` order):
//!      a strong cyclic-marked edge whose target stays pin-rooted without
//!      it (or, in an unrooted/pinless component, a strong cyclic edge
//!      that closes a cycle among the remaining strong edges) demotes to
//!      `Cyclic(Weak)`. Non-cyclic DAG edges are never demoted.
//!
//! Invariants after every restore:
//! - **Forest law**: `pins` + `Direct` edges contain no directed cycle.
//! - **Alive law**: every non-terminal handle reachable from a pin over
//!   wired edges holds at least one strong ref along a pin-rooted `Direct`
//!   path (save a pinless component mid-collapse).

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::sync::Arc;

use super::Grimoire;
use crate::entity::DependencyEdge;
use crate::entity::DependencyEdgeKind;
use crate::entity::ProcessHandle;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;

type Edges = BTreeMap<ProcessName, Vec<ProcessName>>;

fn closure(roots: impl IntoIterator<Item = ProcessName>, edges: &Edges) -> BTreeSet<ProcessName> {
    let mut pending: Vec<_> = roots.into_iter().collect();
    let mut seen = BTreeSet::new();
    while let Some(name) = pending.pop() {
        if seen.insert(name.clone())
            && let Some(deps) = edges.get(&name)
        {
            pending.extend(deps.iter().cloned());
        }
    }
    seen
}

/// The outcome of acquiring one dependency handle: the handle plus
/// whether THIS attempt constructed/claimed it (`true`) vs reused an
/// existing live instantiation (`false`).
pub(crate) struct Acquired {
    pub handle: Arc<ProcessHandle>,
    pub constructed: bool,
}

/// REGISTRATION AT WIRING (the corrected rule):
/// - `Direct(Arc)` iff not cyclic-marked, OR this attempt constructed /
///   claimed the handle (keep-alive for what we raised, regardless of a
///   `Summoning` read), OR reused past `Summoning` (gate awaited/passed).
/// - `Cyclic(Weak)` iff cyclic-marked AND reused mid-`Summoning` — the
///   cycle's closing edge, claimed by someone else.
pub(crate) fn register_edge(
    handle: Arc<ProcessHandle>,
    constructed: bool,
    is_cyclic: bool,
) -> DependencyEdge {
    if is_cyclic && !constructed && matches!(*handle.state.borrow(), State::Summoning) {
        DependencyEdge::cyclic(&handle)
    } else {
        DependencyEdge::direct(handle, is_cyclic)
    }
}

/// One snapshotted wired edge for the restore pass.
struct EdgeRecord {
    owner: ProcessName,
    slot: usize,
    target: ProcessName,
    strong: bool,
    original_strong: bool,
    is_cyclic: bool,
}

/// Whether `handle` represents a non-terminal instantiation that should
/// participate in ownership promotion/rooting.
fn is_alive_handle(handle: &ProcessHandle) -> bool {
    !matches!(*handle.state.borrow(), State::Dying | State::Banished)
}

/// Breadth-first reachability from `roots` over the edges currently marked
/// `strong == true` (both endpoints in `alive_nodes`).
fn reachable_from(
    roots: &BTreeSet<ProcessName>,
    edges: &[EdgeRecord],
    alive_nodes: &BTreeSet<ProcessName>,
) -> BTreeSet<ProcessName> {
    let mut visited: BTreeSet<ProcessName> = roots
        .iter()
        .filter(|name| alive_nodes.contains(*name))
        .cloned()
        .collect();
    let mut queue: Vec<ProcessName> = visited.iter().cloned().collect();
    while let Some(node) = queue.pop() {
        for edge in edges {
            if edge.strong
                && edge.owner == node
                && alive_nodes.contains(&edge.target)
                && visited.insert(edge.target.clone())
            {
                queue.push(edge.target.clone());
            }
        }
    }
    visited
}

impl Grimoire {
    /// Project the prune cascade, without borrowing any handles across
    /// the check. Only a removed owner or a cut edge can start a cascade:
    /// an unrelated unrooted node (including another walk's kill) is
    /// never ours to excuse. Reachability includes upgradeable weak edges
    /// because restore promotes them from surviving rooted sources.
    pub(crate) fn retiring(
        &self,
        catalog: &HashMap<ProcessName, Arc<ProcessMetadata>>,
        replacements: &Edges,
        writers: &BTreeSet<ProcessName>,
        removed: &BTreeSet<ProcessName>,
        proposed: &BTreeSet<ProcessName>,
    ) -> BTreeSet<ProcessName> {
        let mut cuts = removed.clone();
        let mut wired = Edges::new();
        for (owner, meta) in catalog {
            let mut targets = Vec::new();
            for edge in meta.deps.lock().iter() {
                let Some(handle) = edge.handle() else {
                    continue;
                };
                if !is_alive_handle(&handle) {
                    continue;
                }
                if writers.contains(owner)
                    && replacements
                        .get(owner)
                        .is_some_and(|new| !new.contains(&handle.name))
                {
                    cuts.insert(handle.name.clone());
                }
                targets.push(handle.name.clone());
            }
            wired.insert(owner.clone(), targets);
        }
        if cuts.is_empty() {
            return cuts;
        }
        let mut retiring = closure(cuts, &wired);
        wired.extend(replacements.clone());
        for name in removed {
            wired.remove(name);
        }
        let mut roots = proposed.clone();
        roots.extend(
            self.pins
                .read()
                .iter()
                .filter(|pin| !removed.contains(&pin.name))
                .map(|pin| pin.name.clone()),
        );
        let standing = closure(roots, &wired);
        retiring.retain(|name| removed.contains(name) || !standing.contains(name));
        retiring
    }

    /// Eager recompute — the two-phase deterministic ownership restore
    /// pass (PROMOTE to fixpoint, then DEMOTE cyclic-only). Pure sync
    /// brief lock holds; never held across `.await`; any demoted strong
    /// refs drop strictly AFTER all mutex locks are released.
    pub(crate) fn restore_ownership(&self) {
        // 1. SNAPSHOT: pins, metadata map, live non-terminal handles, and
        //    all live wired edges. Live handles are gathered from handles
        //    + pins + deps so even hand-built unit fixtures work whole.
        let pin_names: BTreeSet<ProcessName> = self
            .pins
            .read()
            .iter()
            .map(|pin| pin.name.clone())
            .collect();
        let metas: BTreeMap<ProcessName, Arc<ProcessMetadata>> = self
            .metadata
            .read()
            .iter()
            .map(|(name, meta)| (name.clone(), Arc::clone(meta)))
            .collect();

        let mut live_handles: BTreeMap<ProcessName, Arc<ProcessHandle>> = BTreeMap::new();
        for weak in self.handles.read().values() {
            if let Some(handle) = weak.upgrade()
                && is_alive_handle(&handle)
            {
                live_handles.insert(handle.name.clone(), handle);
            }
        }
        for pin in self.pins.read().iter() {
            if let Some(handle) = &pin.handle
                && is_alive_handle(handle)
            {
                live_handles
                    .entry(handle.name.clone())
                    .or_insert_with(|| Arc::clone(handle));
            }
        }

        let mut edges: Vec<EdgeRecord> = Vec::new();
        for (owner, meta) in &metas {
            let deps = meta.deps.lock();
            for (slot, edge) in deps.iter().enumerate() {
                let Some(target_handle) = edge.handle() else {
                    continue; // dead weak — skip
                };
                if is_alive_handle(&target_handle) {
                    live_handles
                        .entry(target_handle.name.clone())
                        .or_insert_with(|| Arc::clone(&target_handle));
                }
                edges.push(EdgeRecord {
                    owner: owner.clone(),
                    slot,
                    target: target_handle.name.clone(),
                    strong: edge.is_direct(),
                    original_strong: edge.is_direct(),
                    is_cyclic: edge.is_cyclic,
                });
            }
        }

        let alive_nodes: BTreeSet<ProcessName> = live_handles.keys().cloned().collect();
        let pin_roots: BTreeSet<ProcessName> = pin_names
            .iter()
            .filter(|name| alive_nodes.contains(*name))
            .cloned()
            .collect();

        // 2. PHASE ONE — PROMOTE TO FIXPOINT:
        //    Every alive handle unreachable from `pin_roots` gains a
        //    `Direct` edge from the name-first incoming weak edge whose
        //    source is ALREADY rooted. Monotone: each step strictly grows
        //    the rooted set, so weak chains promote transitively and the
        //    loop terminates in at most |V| steps.
        loop {
            let rooted = reachable_from(&pin_roots, &edges, &alive_nodes);
            let next = alive_nodes
                .iter()
                .filter(|node| !rooted.contains(*node))
                .find_map(|target| {
                    edges
                        .iter()
                        .enumerate()
                        .filter(|(_, edge)| {
                            !edge.strong
                                && edge.target == *target
                                && rooted.contains(&edge.owner)
                                && edge.owner != edge.target
                        })
                        .min_by(|(_, a), (_, b)| a.owner.cmp(&b.owner).then(a.slot.cmp(&b.slot)))
                        .map(|(idx, _)| idx)
                });
            match next {
                Some(idx) => edges[idx].strong = true,
                None => break,
            }
        }

        // 3. PHASE TWO — DEMOTE (single deterministic pass, cyclic-only):
        //    Non-cyclic DAG edges are never touched (DAG co-holds stay
        //    byte-for-byte). For every strong cyclic-marked edge in
        //    (owner, target, slot) order:
        //    - self-edges always demote (a handle never keeps itself alive);
        //    - in a rooted component, demote iff target stays pin-rooted
        //      without this edge (preserves the rooted set identically and
        //      eliminates every rooted cycle);
        //    - in an unrooted (pinless) component, demote iff the edge
        //      closes a cycle among the remaining strong edges (guarantees
        //      the forest law so pinless components collapse cleanly).
        let rooted = reachable_from(&pin_roots, &edges, &alive_nodes);
        let mut demote_order: Vec<usize> = edges
            .iter()
            .enumerate()
            .filter(|(_, edge)| edge.strong && edge.is_cyclic)
            .map(|(idx, _)| idx)
            .collect();
        demote_order.sort_by(|&a, &b| {
            edges[a]
                .owner
                .cmp(&edges[b].owner)
                .then_with(|| edges[a].target.cmp(&edges[b].target))
                .then_with(|| edges[a].slot.cmp(&edges[b].slot))
        });

        for idx in demote_order {
            let owner = edges[idx].owner.clone();
            let target = edges[idx].target.clone();
            if owner == target {
                edges[idx].strong = false;
                continue;
            }
            edges[idx].strong = false;
            let keep_demoted = if rooted.contains(&target) {
                reachable_from(&pin_roots, &edges, &alive_nodes).contains(&target)
            } else {
                let start = BTreeSet::from([target]);
                reachable_from(&start, &edges, &alive_nodes).contains(&owner)
            };
            if !keep_demoted {
                edges[idx].strong = true;
            }
        }

        // 4. WRITE-BACK: PROMOTIONS FIRST, THEN DEMOTIONS.
        //    Promoting before demoting guarantees no surviving handle's
        //    strong count dips to zero mid-migration; demoted Arcs collect
        //    and drop strictly AFTER every lock is released.
        for edge in &edges {
            if !edge.original_strong && edge.strong {
                let Some(meta) = metas.get(&edge.owner) else {
                    continue;
                };
                let Some(handle) = live_handles.get(&edge.target) else {
                    continue;
                };
                let mut deps = meta.deps.lock();
                if let Some(slot) = deps.get_mut(edge.slot)
                    && matches!(slot.kind, DependencyEdgeKind::Cyclic(_))
                    && slot.handle().is_some_and(|h| h.name == edge.target)
                {
                    *slot = DependencyEdge::direct(Arc::clone(handle), edge.is_cyclic);
                }
            }
        }

        let mut demoted_arcs: Vec<Arc<ProcessHandle>> = Vec::new();
        for edge in &edges {
            if edge.original_strong && !edge.strong {
                let Some(meta) = metas.get(&edge.owner) else {
                    continue;
                };
                let mut deps = meta.deps.lock();
                if let Some(slot) = deps.get_mut(edge.slot)
                    && slot.direct_handle().is_some_and(|h| h.name == edge.target)
                {
                    let weak = match &slot.kind {
                        DependencyEdgeKind::Direct(handle) => DependencyEdge::cyclic(handle),
                        DependencyEdgeKind::Cyclic(_) => continue,
                    };
                    let old = std::mem::replace(slot, weak);
                    if let DependencyEdgeKind::Direct(arc) = old.kind {
                        demoted_arcs.push(arc);
                    }
                }
            }
        }

        // Release snapshot refs strictly outside any mutex hold.
        drop(metas);
        drop(live_handles);
        drop(demoted_arcs);
    }

    /// Whether `target` is currently reachable from any pin over `Direct`
    /// edges — used by `unpin` to know whether a released root is still
    /// anchored by another pin vs part of a collapsing pinless component.
    pub(crate) fn is_pin_rooted(&self, target: &ProcessName) -> bool {
        let pin_names: BTreeSet<ProcessName> = self
            .pins
            .read()
            .iter()
            .map(|pin| pin.name.clone())
            .collect();
        if pin_names.contains(target) {
            return true;
        }
        let mut adj: BTreeMap<ProcessName, Vec<ProcessName>> = BTreeMap::new();
        for (owner, meta) in self.metadata.read().iter() {
            let targets: Vec<ProcessName> = meta
                .deps
                .lock()
                .iter()
                .filter_map(|edge| edge.direct_handle().map(|h| h.name.clone()))
                .collect();
            if !targets.is_empty() {
                adj.insert(owner.clone(), targets);
            }
        }
        closure(pin_names, &adj).contains(target)
    }

    /// Upstream sources (zero incoming `Direct` edges, unpinned) of an
    /// unrooted `target` over live `Direct` edges. After
    /// [`Self::restore_ownership`], the `Direct` subgraph is acyclic (the
    /// Forest Law), so every unrooted node has at least one unrooted
    /// ancestor with zero incoming `Direct` edges. Used by `rewire_deps`
    /// when a detached cycle breaks upstream of the dropped edge so the
    /// whole orphaned component still receives its `Pruned` + `Dying`
    /// cascade cleanly.
    pub(crate) fn unrooted_direct_sources(&self, target: &ProcessName) -> Vec<Arc<ProcessHandle>> {
        let pin_names: BTreeSet<ProcessName> = self
            .pins
            .read()
            .iter()
            .map(|pin| pin.name.clone())
            .collect();
        let mut incoming: BTreeMap<ProcessName, Vec<ProcessName>> = BTreeMap::new();
        for (owner, meta) in self.metadata.read().iter() {
            for edge in meta.deps.lock().iter() {
                if let Some(child) = edge.direct_handle() {
                    incoming
                        .entry(child.name.clone())
                        .or_default()
                        .push(owner.clone());
                }
            }
        }
        let mut visited: BTreeSet<ProcessName> = BTreeSet::from([target.clone()]);
        let mut queue: Vec<ProcessName> = vec![target.clone()];
        let mut sources: BTreeSet<ProcessName> = BTreeSet::new();
        while let Some(node) = queue.pop() {
            if pin_names.contains(&node) {
                continue;
            }
            match incoming.get(&node) {
                Some(parents) if !parents.is_empty() => {
                    for parent in parents {
                        if visited.insert(parent.clone()) {
                            queue.push(parent.clone());
                        }
                    }
                }
                _ => {
                    sources.insert(node);
                }
            }
        }
        sources
            .into_iter()
            .filter_map(|name| self.handle(&name))
            .collect()
    }
}
