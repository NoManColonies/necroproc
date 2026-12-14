use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use super::Acquired;
use super::Grimoire;
use super::LANDING_LIMIT;
use super::register_edge;
use crate::entity::DependencyEdge;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::forest::ForestError;
use crate::error::forest::GateSnafu as ForestGateSnafu;
use crate::error::forest::GateTimeoutSnafu;
use crate::error::forest::MissingDepSnafu;
use crate::error::forest::NotSummonedSnafu;

impl Grimoire {
    /// Secure one next body's dep handles — the QUIET arc move's
    /// step (the edge-only `depends_on` change under a live attempt):
    /// a LIVE dep's handle is taken (a
    /// second holder, no second raise), a banished one is RAISED (the
    /// standard gated machinery), and one still materializing (its birth
    /// raise in flight) is AWAITED — under the birth law every catalog
    /// node's handle is born at the claim (construct-at-claim), so a
    /// missing handle means the raise has not landed yet. Returns the
    /// upgraded refs (one instantiation per name; a
    /// vanished-preset re-derivation's new edges come UP with it).
    /// The RESTARTING walks secure through the watchdog's own
    /// acquisition ([`drive_restart`]'s JoinSet) — this serves the
    /// callside quiet family alone.
    async fn secure_deps(
        self: &Arc<Self>,
        root: &ProcessName,
        edges: &[ProcessName],
        gate: Duration,
    ) -> Result<Vec<DependencyEdge>, ForestError> {
        let cyclic_set = self
            .metadata(root)
            .map(|meta| meta.cyclic())
            .unwrap_or_default();
        // THE CLOSURE SECURES IN PARALLEL: every missing dep's raise
        // kicks on its own watchdog AT ONCE (the JoinSet — each
        // construct is the claim's immediate flip, each drive acquires
        // ITS closure recursively), and the swap's gate then judges the
        // landings together. A three-dep swap waits ONE raise's worth of
        // time, not three. The vec keeps the EDGE ORDER (the deps vec is
        // the keep-alive record).
        let mut kicks = tokio::task::JoinSet::new();
        for dep in edges {
            let grimoire = Arc::clone(self);
            let root = root.clone();
            let dep = dep.clone();
            kicks.spawn(async move {
                let secured = secure_one(&grimoire, &root, &dep, gate).await;
                (dep, secured)
            });
        }
        let mut landed: Vec<(ProcessName, Acquired)> = Vec::new();
        let mut first_err: Option<ForestError> = None;
        while let Some(joined) = kicks.join_next().await {
            let (dep, result) = joined.expect("the securing task never panics");
            match result {
                Ok(acquired) => landed.push((dep, acquired)),
                Err(err) if first_err.is_none() => first_err = Some(err),
                Err(_) => {}
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
        Ok(edges
            .iter()
            .map(|dep| {
                let (_, acquired) = landed
                    .iter()
                    .find(|(name, _)| name == dep)
                    .expect("every edge landed or the walk refused");
                register_edge(
                    Arc::clone(&acquired.handle),
                    acquired.constructed,
                    cyclic_set.contains(dep),
                )
            })
            .collect())
    }

    /// The arc move for a NON-restarting change (the selected edges
    /// moved under a live attempt that itself stays): secure the new
    /// refs, swap the vecs under one lock hold, update ONLY
    /// `depends_on` on the live selection (preserving every other birth
    /// field — the birth law — while letting `/processes`, the TUI and
    /// `status` tree, `dep.rs`, and subsequent `config apply` runs see
    /// the true active edges immediately), restore cyclic ownership,
    /// and prune dropped solely-held or newly-unrooted deps. THE
    /// RESTARTING path's arc move lives in the shared walk
    /// ([`drive_restart`] in the watchdog) — the old deps survive until
    /// the fresh attempt exists, pruned only after the mark.
    pub(super) async fn rewire_deps(
        self: &Arc<Self>,
        root: &ProcessName,
        expected_preset: &PresetName,
        new_edges: Vec<ProcessName>,
        gate: Duration,
    ) -> Result<(), ForestError> {
        let meta = self
            .metadata(root)
            .ok_or_else(|| NotSummonedSnafu { name: root.clone() }.build())?;
        let new_deps = self.secure_deps(root, &new_edges, gate).await?;
        // Re-check settled liveness & preset after the async wait: if
        // `root` was unpinned/banished, swapped presets, or entered a
        // full restart while we awaited deps, do not clobber its deps
        // or selection — release any newly-constructed handles not kept
        // by `root`'s current attempt.
        let still_valid = {
            let state_ok = matches!(
                *meta.state.borrow(),
                State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed
            );
            let preset_ok = meta
                .selection
                .borrow()
                .as_ref()
                .is_some_and(|slot| &slot.preset == expected_preset);
            state_ok && preset_ok
        };
        if !still_valid {
            let kept_by_root: HashSet<ProcessName> = meta
                .deps
                .lock()
                .iter()
                .filter_map(|edge| edge.direct_handle().map(|h| h.name.clone()))
                .collect();
            self.restore_ownership();
            for edge in &new_deps {
                if let Some(dep) = edge.direct_handle()
                    && !kept_by_root.contains(&dep.name)
                {
                    self.release_mark(dep, root);
                }
            }
            drop(new_deps);
            return Ok(());
        }
        let old = {
            let mut deps = meta.deps.lock();
            std::mem::replace(&mut *deps, new_deps)
        };
        // Update ONLY `depends_on` on the live selection — every other
        // birth field (`cmd`/`cwd`/`args`/`env`/`stop_timeout`/hooks)
        // stays verbatim (the birth law). Notifies `relay_process`
        // (`LifecycleEvent::Selection`) and `dep.rs` (re-derives edge
        // forwarders and consults immediately).
        meta.selection.send_if_modified(|slot| {
            if let Some(instruction) = slot.as_mut()
                && &instruction.preset == expected_preset
                && instruction.depends_on != new_edges
            {
                instruction.depends_on = new_edges.clone();
                true
            } else {
                false
            }
        });
        // Restore ownership while `old` still keeps abandoned handles
        // alive so surviving cyclic peers can promote before `drop(old)`.
        self.restore_ownership();
        let root_pinned_tree = self.is_pin_rooted(root);
        for edge in &old {
            if let Some(dep) = edge.direct_handle()
                && !new_edges.contains(&dep.name)
            {
                if self.solely_held(&dep.name, root) {
                    self.release_mark(dep, root);
                } else if root_pinned_tree && !self.is_pin_rooted(&dep.name) {
                    // A racing detached cycle can leave `dep` held by an
                    // unrooted peer whose own incoming `Direct` edge was
                    // demoted during `restore_ownership`: walk upstream
                    // to the unrooted sources and collapse the whole
                    // orphaned component cleanly.
                    for source in self.unrooted_direct_sources(&dep.name) {
                        self.release_mark(&source, root);
                    }
                }
            }
        }
        drop(old);
        Ok(())
    }
}

/// One edge's securing — the upgrade-or-raise per dep, run on its own
/// JoinSet task ([`Grimoire::secure_deps`]). A live instantiation is
/// reused as-is; a claim in flight is awaited (bounded); a fresh or
/// banished dep raises through the gated birth path; anything settled
/// elsewhere refuses.
async fn secure_one(
    grimoire: &Arc<Grimoire>,
    root: &ProcessName,
    dep: &ProcessName,
    gate: Duration,
) -> Result<Acquired, ForestError> {
    if let Some(live) = grimoire.handle(dep) {
        return Ok(Acquired {
            handle: live,
            constructed: false,
        });
    }
    let dep_meta = grimoire.metadata(dep).ok_or_else(|| {
        MissingDepSnafu {
            node: root.clone(),
            dep: dep.clone(),
        }
        .build()
    })?;
    // THE MID-TEARDOWN HUSK: a kill walk is in flight (the old shape's
    // prune — its ladder still walking the grace). THIS walk's edge
    // list wants the dep back, so the banish is awaited (bounded) and
    // the fresh raise below restarts it — a parent initializing a dep
    // never inherits the old shape's prune, and a `banished` dep never
    // counts as a refusal here. If `root` itself begins dying while
    // waiting (e.g. a concurrent parent drop cascading down), bail out
    // rather than resurrecting the dep that is banishing it.
    {
        let mut rx = dep_meta.state.subscribe();
        let deadline = std::time::Instant::now() + LANDING_LIMIT;
        loop {
            let seen = rx.borrow_and_update().clone();
            if !matches!(seen, State::Dying) {
                break;
            }
            if grimoire.metadata(dep).is_none() {
                return Err(MissingDepSnafu {
                    node: root.clone(),
                    dep: dep.clone(),
                }
                .build());
            }
            if let Some(root_state) = grimoire.metadata(root).map(|m| m.state.borrow().clone()) {
                if matches!(root_state, State::Dying | State::Banished | State::Idle) {
                    return ForestGateSnafu {
                        name: root.clone(),
                        state: root_state,
                    }
                    .fail();
                }
            } else {
                return ForestGateSnafu {
                    name: root.clone(),
                    state: State::Banished,
                }
                .fail();
            }
            if std::time::Instant::now() >= deadline {
                return GateTimeoutSnafu {
                    name: dep.clone(),
                    detail: String::from("its kill ladder never landed"),
                }
                .fail();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let birth_state = dep_meta.state.borrow().clone();
    match birth_state {
        State::Summoning | State::Rising => {
            // The birth raise is in flight: the handle
            // lands with its verdict (alive, corpse, or
            // hold — every landing keeps the claim's
            // construct). Await it, bounded by the gate.
            // The seat must exist for the mark to ever be
            // consumed.
            grimoire.ensure_watchdog(dep, Arc::clone(&dep_meta));
            let mut rx = dep_meta.state.subscribe();
            let deadline = std::time::Instant::now() + LANDING_LIMIT;
            loop {
                if let Some(live) = grimoire.handle(dep) {
                    break Ok(Acquired {
                        handle: live,
                        constructed: false,
                    });
                }
                let seen = rx.borrow_and_update().clone();
                if matches!(seen, State::Banished | State::Idle) {
                    break ForestGateSnafu {
                        name: dep.clone(),
                        state: seen,
                    }
                    .fail();
                }
                if std::time::Instant::now() >= deadline {
                    break GateTimeoutSnafu {
                        name: dep.clone(),
                        detail: String::from("its birth raise never landed"),
                    }
                    .fail();
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        State::Banished | State::Idle => {
            // No live instantiation: claim + await like
            // any fresh raise (the lazy law — a config
            // node is a fact, not a command; the walk
            // that needs it is the command).
            let instruction = dep_meta.default_dep();
            let handle = grimoire.raise_gated(dep, &instruction, gate, None).await?;
            Ok(Acquired {
                handle,
                constructed: true,
            })
        }
        state => ForestGateSnafu {
            name: dep.clone(),
            state,
        }
        .fail(),
    }
}
