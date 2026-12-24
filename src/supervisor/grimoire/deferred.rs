//! Pre-claiming, claiming, and orphan sweeping for `deferred: true`
//! dependencies.
//!
//! Every held [`crate::entity::DeferredPermit`] has ONE home: the
//! dependee's own [`ProcessMetadata::deferred_permits`].
//!
//! - `pin` and `run_pin` pre-claim `(dependee, deferred_dep)` onto each
//!   planned `Idle | Banished` dependee's ledger BEFORE kicking any root
//!   (closing races on `pin A B`, diamonds, and multi-hop fan-in such as
//!   `A -> C(deferred) -> D -> E(deferred)` + `A -> E(deferred)`).
//! - [`Grimoire::acquire`] (each watchdog's Step 0) checks
//!   `caller_meta.holds_deferred(dep, &gate)` — adopting any pre-claimed
//!   hold without claiming a duplicate, or claiming a fresh permit
//!   strictly before `claim_spawn` wakes the deferred dep's watchdog.
//! - Each dependee's own watchdog releases `meta.release_deferred_holds()`
//!   the instant it settles (`Alive`, `Degraded`, `Crashed`, `DepsFailed`)
//!   or strictly AFTER `banish()`.
//! - A [`PreclaimGuard`] shields planned `Idle | Banished` dependees
//!   while `pin`/`run_pin` is still setting up, and triggers
//!   [`Grimoire::sweep_orphaned_deferred_holds`] on drop (as does
//!   `banish()` / `release()`), reclaiming permits for dependees that can
//!   no longer be kicked while keeping `(D, E)` alive whenever an
//!   in-flight ancestor (`C` in `Summoning`) is still about to kick `D`.

use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;

use super::Grimoire;
use crate::entity::DeferredClaim;
use crate::entity::DeferredPermit;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::supervisor::forest::Plan;

/// Active `pin` / `run_pin` pre-claim shields on [`Grimoire`].
#[derive(Default)]
pub(crate) struct DeferredShield {
    next_id: u64,
    /// `Idle | Banished` dependees shielded from premature orphan-sweeping
    /// while their `pin` / `run_pin` is setting up and kicking roots.
    /// Never blocks a settled watchdog from releasing its own holds.
    idle_shields: Vec<(u64, HashSet<ProcessName>)>,
    /// Settled roots about to flip `SwappingPreset`: shielded ONLY during
    /// the brief pre-flip window so a racing `DependencyLost` on the old
    /// live attempt cannot drop the swap's freshly pre-claimed permits.
    swap_shields: Vec<(u64, HashSet<ProcessName>)>,
}

/// RAII guard for one `pin` / `run_pin` pre-claim batch: removes its
/// shields on drop and runs [`Grimoire::sweep_orphaned_deferred_holds`].
pub(crate) struct PreclaimGuard {
    grimoire: Arc<Grimoire>,
    id: u64,
}

impl PreclaimGuard {
    /// Lift the pre-flip `swap_shields` entry once `SwappingPreset` has
    /// been flipped (or skipped), so the watchdog's settled landing
    /// releases its permits immediately.
    pub(crate) fn clear_swap_shield(&self) {
        let mut shields = self.grimoire.deferred_shields.lock();
        shields.swap_shields.retain(|(id, _)| *id != self.id);
    }
}

impl Drop for PreclaimGuard {
    fn drop(&mut self) {
        {
            let mut shields = self.grimoire.deferred_shields.lock();
            shields.idle_shields.retain(|(id, _)| *id != self.id);
            shields.swap_shields.retain(|(id, _)| *id != self.id);
        }
        self.grimoire.sweep_orphaned_deferred_holds();
    }
}

impl Grimoire {
    /// Whether `name` is currently in the brief pre-flip `SwappingPreset`
    /// shield window (guards settled watchdogs from dropping a swap's
    /// freshly pre-claimed permits before the swap mark lands).
    pub(crate) fn is_swap_shielded(&self, name: &ProcessName) -> bool {
        self.deferred_shields
            .lock()
            .swap_shields
            .iter()
            .any(|(_, set)| set.contains(name))
    }

    /// Pre-claim `(dependee, deferred_dep)` permits across one or more
    /// planned closures before kicking any root. Each entry is
    /// `(plan, root_name, root_swap_pending)`.
    ///
    /// Idempotent per `(dependee, dep)`: if `dependee_meta.holds_deferred`
    /// already holds a permit on `dep`'s current gate (e.g. `run_pin`
    /// pre-claimed before individual `pin` calls), no duplicate is claimed.
    pub(crate) async fn preclaim_deferred(
        self: &Arc<Self>,
        plans: &[(&Plan, &ProcessName, bool)],
    ) -> PreclaimGuard {
        let mut idle_set: HashSet<ProcessName> = HashSet::new();
        let mut swap_set: HashSet<ProcessName> = HashSet::new();
        let mut candidates: BTreeSet<(ProcessName, ProcessName)> = BTreeSet::new();

        for (plan, root, root_swap_pending) in plans {
            if *root_swap_pending {
                swap_set.insert((*root).clone());
            }
            for (dependee, instruction) in &plan.instructions {
                let Some(dependee_meta) = self.metadata(dependee) else {
                    continue;
                };
                let is_idle_or_banished =
                    matches!(*dependee_meta.state.borrow(), State::Idle | State::Banished);
                let is_swap_root = dependee == *root && *root_swap_pending;
                if !is_idle_or_banished && !is_swap_root {
                    continue;
                }
                if is_idle_or_banished {
                    idle_set.insert(dependee.clone());
                }
                for dep in &instruction.depends_on {
                    let dep_is_deferred = plan
                        .instructions
                        .get(dep)
                        .map(|inst| inst.deferred)
                        .unwrap_or(false);
                    if !dep_is_deferred {
                        continue;
                    }
                    let Some(dep_meta) = self.metadata(dep) else {
                        continue;
                    };
                    if matches!(
                        *dep_meta.state.borrow(),
                        State::Idle | State::Banished | State::Summoning
                    ) {
                        candidates.insert((dependee.clone(), dep.clone()));
                    }
                }
            }
        }

        let id = {
            let mut shields = self.deferred_shields.lock();
            shields.next_id = shields.next_id.wrapping_add(1);
            let id = shields.next_id;
            if !idle_set.is_empty() {
                shields.idle_shields.push((id, idle_set));
            }
            if !swap_set.is_empty() {
                shields.swap_shields.push((id, swap_set.clone()));
            }
            id
        };
        let guard = PreclaimGuard {
            grimoire: Arc::clone(self),
            id,
        };

        for (dependee, dep) in candidates {
            let (Some(dependee_meta), Some(dep_meta)) =
                (self.metadata(&dependee), self.metadata(&dep))
            else {
                continue;
            };
            let gate = dep_meta.deferred_gate();
            if dependee_meta.holds_deferred(&dep, &gate) {
                continue;
            }
            if !matches!(
                *dep_meta.state.borrow(),
                State::Idle | State::Banished | State::Summoning
            ) {
                continue;
            }
            let Some(permit) = gate.claim().await else {
                continue;
            };
            let dep_ok = permit.belongs_to(&dep_meta.deferred_gate())
                && matches!(
                    *dep_meta.state.borrow(),
                    State::Idle | State::Banished | State::Summoning
                );
            let dependee_ok =
                matches!(*dependee_meta.state.borrow(), State::Idle | State::Banished)
                    || swap_set.contains(&dependee);
            if dep_ok && dependee_ok && !dependee_meta.holds_deferred(&dep, &gate) {
                dependee_meta.hold_deferred(dep, permit);
            } else {
                drop(permit);
            }
        }

        guard
    }

    /// Claim one fresh [`DeferredPermit`] for `(caller, dep)` when `dep`
    /// is deferred, still in `Idle | Banished | Summoning`, and `caller`
    /// does not already hold a live permit on `dep`'s current gate.
    ///
    /// Returns the permit directly so the caller keeps it alive across
    /// `claim_spawn` and moves it onto `caller`'s ledger once acquisition
    /// succeeds (or lets it drop automatically if acquisition aborts).
    pub(crate) async fn claim_deferred_if_needed(
        &self,
        caller_meta: &ProcessMetadata,
        dep: &ProcessName,
        dep_meta: &ProcessMetadata,
    ) -> Option<DeferredPermit> {
        let dep_state = dep_meta.state.borrow().clone();
        if !dep_meta.is_deferred()
            || !matches!(dep_state, State::Idle | State::Banished | State::Summoning)
        {
            return None;
        }
        let gate = dep_meta.deferred_gate();
        if caller_meta.holds_deferred(dep, &gate) {
            return None;
        }
        if let Some(permit) = gate.claim().await {
            return Some(permit);
        }
        // If `banish()` raced and swapped/closed `gate` right before
        // `claim()`, retry once against the newly installed gate.
        let retry_state = dep_meta.state.borrow().clone();
        if dep_meta.is_deferred()
            && matches!(
                retry_state,
                State::Idle | State::Banished | State::Summoning
            )
        {
            let fresh_gate = dep_meta.deferred_gate();
            if !Arc::ptr_eq(&fresh_gate, &gate) && !caller_meta.holds_deferred(dep, &fresh_gate) {
                return fresh_gate.claim().await;
            }
        }
        None
    }

    /// Sweep orphaned holds across all catalog entries'
    /// `deferred_permits`:
    /// - Any entry targeting a dep that left `Idle | Banished | Summoning`
    ///   or whose gate was replaced by `banish()` is dropped.
    /// - On a settled owner (`Alive | Degraded | Crashed | DepsFailed`),
    ///   all holds drop unless the owner is swap-shielded.
    /// - On an `Idle | Banished` owner, holds stay ONLY if the owner is
    ///   shielded by an active [`PreclaimGuard`] OR reachable over planned
    ///   / selected `depends_on` edges from an in-flight process.
    /// - On an in-flight owner (`Summoning | Rising | Restarting |
    ///   SwappingPreset | RetryingDeps | Dying`), valid holds stay intact.
    pub(crate) fn sweep_orphaned_deferred_holds(&self) {
        let metas: HashMap<ProcessName, Arc<ProcessMetadata>> = self
            .metadata
            .read()
            .iter()
            .map(|(name, meta)| (name.clone(), Arc::clone(meta)))
            .collect();

        let (idle_shielded, swap_shielded): (HashSet<ProcessName>, HashSet<ProcessName>) = {
            let shields = self.deferred_shields.lock();
            (
                shields
                    .idle_shields
                    .iter()
                    .flat_map(|(_, set)| set.iter().cloned())
                    .collect(),
                shields
                    .swap_shields
                    .iter()
                    .flat_map(|(_, set)| set.iter().cloned())
                    .collect(),
            )
        };

        let mut reachable: HashSet<ProcessName> = idle_shielded.clone();
        let mut states: HashMap<ProcessName, State> = HashMap::with_capacity(metas.len());
        let mut deps_map: HashMap<ProcessName, Vec<ProcessName>> =
            HashMap::with_capacity(metas.len());
        let mut gates: HashMap<ProcessName, Arc<crate::entity::DeferredGate>> =
            HashMap::with_capacity(metas.len());

        for (name, meta) in &metas {
            let state = meta.state.borrow().clone();
            if matches!(
                state,
                State::Summoning
                    | State::Rising
                    | State::Restarting
                    | State::SwappingPreset(_)
                    | State::RetryingDeps
            ) {
                reachable.insert(name.clone());
            }
            let deps = meta.active_or_dep_depends_on();
            states.insert(name.clone(), state);
            deps_map.insert(name.clone(), deps);
            gates.insert(name.clone(), meta.deferred_gate());
        }

        let mut queue: Vec<ProcessName> = reachable.iter().cloned().collect();
        while let Some(node) = queue.pop() {
            if let Some(deps) = deps_map.get(&node) {
                for dep in deps {
                    if reachable.insert(dep.clone()) {
                        queue.push(dep.clone());
                    }
                }
            }
        }

        let mut dropped: Vec<DeferredClaim> = Vec::new();
        for (owner, meta) in &metas {
            let Some(owner_state) = states.get(owner) else {
                continue;
            };
            let owner_may_hold = match owner_state {
                State::Summoning
                | State::Rising
                | State::Restarting
                | State::SwappingPreset(_)
                | State::RetryingDeps
                | State::Dying => true,
                State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed => {
                    swap_shielded.contains(owner)
                }
                State::Idle | State::Done | State::Banished => {
                    idle_shielded.contains(owner) || reachable.contains(owner)
                }
            };

            let mut holds = meta.deferred_permits.lock();
            if holds.is_empty() {
                continue;
            }
            if !owner_may_hold {
                dropped.extend(holds.drain(..));
                continue;
            }
            // Keep only holds whose dep is still live on the same gate
            // (a hold on a pre-banish gate or already-settled dep drops).
            let mut i = 0;
            while i < holds.len() {
                let keep = gates
                    .get(&holds[i].dep)
                    .is_some_and(|gate| holds[i].permit.belongs_to(gate))
                    && states.get(&holds[i].dep).is_some_and(|dep_state| {
                        matches!(dep_state, State::Idle | State::Banished | State::Summoning)
                    });
                if keep {
                    i += 1;
                } else {
                    dropped.push(holds.swap_remove(i));
                }
            }
        }
        // Drop semaphore permits strictly outside all mutex holds.
        drop(dropped);
    }
}
