use std::collections::HashSet;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use super::Acquired;
use super::Grimoire;
use super::LANDING_LIMIT;
use super::PinnedRoot;
use super::RestartPlan;
use super::register_edge;
use super::restart::bodies_differ;
use crate::entity::DependencyEdge;
use crate::entity::ProcessHandle;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::forest::ForestError;
use crate::error::forest::GateSnafu as ForestGateSnafu;
use crate::error::forest::GateTimeoutSnafu;
use crate::error::forest::MissingDepSnafu;
use crate::error::forest::NotPinnedSnafu;
use crate::error::forest::NotSummonedSnafu;
use crate::error::forest::UnknownPresetSnafu;
use crate::error::forest::UnknownSnafu as ForestUnknownSnafu;
use crate::supervisor::forest;
use crate::supervisor::progress::Emitter;
use crate::supervisor::spawn::RaiseReason;
use crate::wire::LifecycleEvent;

impl Grimoire {
    /// THE preset-selection verb: pin `name` and auto-start its
    /// transitive closure. Two phases — the forest plans the whole
    /// closure first (validation errors fire before anything spawns), every
    /// selection watch is populated while all nodes are still `Idle`, then
    /// the execution runs: already-`Alive` nodes are reused
    /// (one instantiation per name), fresh ones raise behind their gates,
    /// and a divergent root choice flips the swap MARK on the
    /// SAME handle — its watchdog walks the shared body. Idempotent:
    /// re-pinning with the resolved preset is a no-op.
    ///
    /// THE DECLARATION IS EARLY: validation passed, the walk accepted —
    /// the pins entry enters at the population stroke, the glyph flips
    /// and the `Pinned` event speaks while the closure still raises (the
    /// mark does not lag the decision). The declaration is NOT a
    /// transaction: the entry stays through a failed walk (the pin
    /// decision stands — the user unpins explicitly), the handle fills
    /// whenever the walk settles a live root, and the success path
    /// re-speaks nothing. A mid-walk kill that lands `Banished` — the
    /// user's unpin dropping the early entry — is the settle hold's
    /// USER-DROPPED exit: the walk concludes cleanly, the resolved
    /// preset still the reply.
    ///
    /// THE ARMING SWEEP: before any walk starts, every targeted name
    /// resolves its own preset — the swarm's (name, preset) pairs, in
    /// request order, duplicates deduped. A name already pinned keeps
    /// its armed preset UNTOUCHED (uniform, every aim: a bare re-pin
    /// never re-configures a pinned process's preset — the walk's keep
    /// sifts it out); an unpinned name arms its own `default_pin_preset`
    /// (the normalize layer's first-declared-preset fallback beneath);
    /// an explicit `choice` seats after its `contains_preset`
    /// validation — an unknown preset refuses whole, nothing armed (the
    /// route drops the flag for every aim broader than one name).
    /// Unknown names refuse here too, though the route refuses them
    /// first (nothing armed, nothing walked either way).
    pub fn arm_pin(
        &self,
        names: &[ProcessName],
        choice: Option<&crate::entity::PresetName>,
    ) -> Result<Vec<(ProcessName, crate::entity::PresetName)>, ForestError> {
        let mut armed = Vec::new();
        let mut seen = HashSet::new();
        for name in names {
            if !seen.insert(name.clone()) {
                continue;
            }
            let meta = self
                .metadata(name)
                .ok_or_else(|| ForestUnknownSnafu { name: name.clone() }.build())?;
            let preset = match choice {
                Some(chosen) => {
                    if !meta.contains_preset(chosen) {
                        return UnknownPresetSnafu {
                            name: name.clone(),
                            preset: chosen.clone(),
                        }
                        .fail();
                    }
                    chosen.clone()
                }
                None => match self.armed_preset(name) {
                    Some(armed) => armed,
                    None => meta.default_pin_name(),
                },
            };
            armed.push((name.clone(), preset));
        }
        Ok(armed)
    }

    /// Returns the preset the pin resolved to (explicit or the default-pin
    /// preset).
    pub async fn pin(
        self: &Arc<Self>,
        name: &ProcessName,
        choice: Option<&crate::entity::PresetName>,
        gate: Duration,
        progress: Option<&Emitter>,
    ) -> Result<crate::entity::PresetName, ForestError> {
        let meta = self
            .metadata(name)
            .ok_or_else(|| ForestUnknownSnafu { name: name.clone() }.build())?;
        // THE EARLY KEEP: a choice equal to the armed entry is the keep
        // gesture — a no-op BEFORE any validation (the sweep arms every
        // pinned name with its own armed preset, and the view may have
        // moved under the entry; the keep does not re-validate what it
        // does not re-configure).
        if let Some(chosen) = choice {
            let keeper = self
                .pins
                .read()
                .iter()
                .find(|pin| &pin.name == name)
                .is_some_and(|existing| &existing.preset == chosen);
            if keeper {
                return Ok(chosen.clone());
            }
        }
        let resolved = match choice {
            Some(preset) => {
                if !meta.contains_preset(preset) {
                    return UnknownPresetSnafu {
                        name: name.clone(),
                        preset: preset.clone(),
                    }
                    .fail();
                }
                preset.clone()
            }
            None => meta.default_pin_name(),
        };

        // Idempotent re-pin: same root, same resolved preset — nothing to
        // do (the closure it raised is already up or already awaiting its
        // rite). The check reads the EARLY entry too: a concurrent
        // identical pin no-ops MID-WALK instead of racing a second walk
        // (the semantics pin).
        if self
            .pins
            .read()
            .iter()
            .find(|pin| &pin.name == name)
            .is_some_and(|existing| existing.preset == resolved)
        {
            return Ok(resolved);
        }

        // Phase ONE — selection: the full closure, validated (missing
        // deps, cycles with the chain) before anything spawns.
        let plan = forest::plan_closure(&self.metadata.read(), name, Some(&resolved))?;

        // The root's ACTIVE preset is captured BEFORE any population: it
        // decides reuse-vs-swap in the execution loop (the populated
        // selection must never influence that verdict) — and its whole
        // BIRTH instruction rides along: THE BIRTH GRACE the swap's
        // kill walks (seated in the plan — the selection is still the
        // birth truth at the flip; the mark itself is the announce and
        // the drive rewrites the selection inside).
        let root_birth = meta.selection.borrow().clone();
        // THE ENTRY-TIME ACTIVE PRESET — the swap verdict's and the
        // retry-protection guard's truth: a `retrying-deps` root holds an
        // IN-FLIGHT retry whose raise target is the selection, read
        // before any rewrite.
        let root_active_at_entry = meta
            .selection
            .borrow()
            .as_ref()
            .map(|selected| selected.preset.clone());
        // THE RETRY-PROTECTION SKIP, widened to the swap shape: a
        // `retrying-deps` root holds an IN-FLIGHT retry whose raise
        // target is the selection — a different-preset pin would
        // rewrite that target under the running cascade. And a SETTLED
        // root whose active preset differs takes the SWAP MARK — the
        // announce moves INSIDE the walk (the drive re-derives for the
        // mark's preset at its entry; the mark itself is the wire's
        // announce). Both leave the root's selection unpopulated here;
        // every other root — the fresh shapes especially — installs
        // RIGHT HERE (the fresh arm's raise reads this selection).
        let root_swap_pending = root_active_at_entry.is_some()
            && root_active_at_entry.as_ref() != Some(&resolved)
            && matches!(
                *meta.state.borrow(),
                State::Alive
                    | State::Degraded(_)
                    | State::Crashed(_)
                    | State::DepsFailed
                    | State::RetryingDeps
            );
        // THE CLOSURE'S PRE-POPULATION TRUTH: each node's state and
        // running body, captured before the populate rewrites the
        // selections — the moved-body classification's baseline.
        let closure_truth: Vec<(ProcessName, State, Option<ProcessInstruction>)> = plan
            .order
            .iter()
            .filter(|node| **node != *name)
            .filter_map(|node| {
                self.metadata.read().get(node).map(|meta| {
                    (
                        node.clone(),
                        meta.state.borrow().clone(),
                        meta.selection.borrow().clone(),
                    )
                })
            })
            .collect();
        // THE EARLY DECLARATION — validation passed, the walk accepted:
        // the entry enters NOW, at the same stroke as the selection
        // population. The glyph (`is_pinned` reads this vec) flips and
        // the `Pinned` event speaks while the closure still raises — a
        // whole-closure raise can take seconds, and the mark must not
        // lag the decision. NOT a transaction: the entry stays through
        // a failed walk (the pin decision stands — the user unpins
        // explicitly). An existing entry's preset updates IN PLACE —
        // the swap shape included — and the swap-pending root (whose
        // selection deliberately stays unpopulated below) is declared
        // by the same upsert, `SwappingPreset` wearing its glyph.
        // THE KEEP-ALIVE TAKES THE DUTY AT THE DECLARATION: an
        // instantiation that already exists (the swap shape — a live
        // root, a corpse, a deps-failed hold) hands its Arc to the
        // entry HERE, at the same stroke that makes `is_pinned` true.
        // The structural claim must be PHYSICALLY true the same
        // instant, or a co-holder's release mid-walk (unpinning a
        // dependent while this swap is in flight) passes the
        // sole-holder verdict on the pin claim, then drops the LAST
        // strong ref — and the Arc's drop IS the kill: a pinned node
        // dies mid-swap, its own closure cascading free behind it.
        // The tail fill still lands the walk-constructed handle (the
        // fresh raise has nothing to take yet); for the swap shape it
        // re-speaks the same Arc. A banished landing never strands a
        // stale Arc: every kill that could banish a declared root
        // (its own unpin, the shutdown release) removes the entry
        // with the kill itself.
        let live_handle = self.handle(name);
        let had_live_handle = live_handle.is_some();
        {
            let mut pins = self.pins.write();
            match pins.iter_mut().find(|pin| &pin.name == name) {
                Some(entry) => {
                    entry.preset = resolved.clone();
                    if let Some(handle) = live_handle {
                        entry.handle = Some(handle);
                    }
                }
                None => pins.push(PinnedRoot {
                    name: name.clone(),
                    preset: resolved.clone(),
                    handle: live_handle,
                }),
            }
        }
        let _ = self.events.send(LifecycleEvent::Pinned {
            name: name.clone(),
            preset: resolved.clone(),
        });
        // Eager recompute after pinning (e.g. a second pin over a live
        // cycle demotes the redundant cyclic edge into the new pin root).
        if had_live_handle {
            self.restore_ownership();
        }

        // Populate every closure selection watch NOW, while all nodes are
        // still Idle — clients see what each node WILL run. `touched`
        // records the watches this walk actually changed (a reused node
        // with an identical selection fires nothing and is not ours to
        // clear on rollback).
        let mut touched: Vec<ProcessName> = Vec::new();
        for node in &plan.order {
            if root_swap_pending && node == name {
                continue;
            }
            let instruction = &plan.instructions[node];
            let changed = self.metadata.read()[node]
                .selection
                .send_if_modified(|slot| {
                    if slot.as_ref() != Some(instruction) {
                        *slot = Some(instruction.clone());
                        true
                    } else {
                        false
                    }
                });
            if changed {
                touched.push(node.clone());
            }
        }

        // THE CLOSURE'S MOVED BODIES: a LIVE closure node whose planned
        // body differs from its running one flips `restarting` — the
        // same command the apply set speaks (the preset change moved
        // it; its own watchdog walks the shared body, the settled
        // verdict its gate's answer). Fresh, idle, and in-flight nodes
        // are the walks' business, never a flip.
        for (node, state, was) in closure_truth {
            let Some(was) = was else {
                continue;
            };
            if !matches!(state, State::Alive | State::Degraded(_)) {
                continue;
            }
            let planned = &plan.instructions[&node];
            if !bodies_differ(&was, planned) {
                continue;
            }
            let Some(node_meta) = self.metadata(&node) else {
                continue;
            };
            let seat = self.seat_restart(
                &node,
                Arc::new(RestartPlan {
                    prior: state.clone(),
                    reason: RaiseReason::PresetSwap,
                    birth_grace: was.stop_timeout,
                    // THE RETIRING BODY — the running body the swap
                    // moves, captured before the populate rewrote the
                    // selections. Its `post_cleanup` walks in the
                    // drive, between the kill and the fresh birth.
                    retiring: Some(was.clone()),
                }),
            );
            let flipped = node_meta.state.send_if_modified(|state| {
                if matches!(state, State::Alive | State::Degraded(_)) {
                    *state = State::Restarting;
                    true
                } else {
                    false
                }
            });
            if !flipped {
                self.retract_restart(&node, &seat);
            }
        }

        // Phase TWO — THE ROOT, straight-line. THE CLOSURE IS THE
        // WATCHDOGS' now: the root's drive acquires the edges ALL AT
        // ONCE (the JoinSet; a construct is the claim's immediate flip —
        // never a visible `idle`), and each constructed dep's own drive
        // recursively acquires ITS closure — the forest rises
        // breadth-parallel, ordered by health gates, not by this walk's
        // topo steps. The walk owns only the ROOT's verdict: the swap
        // mark, the reuse, or the fresh claim.
        let execution = async {
            let node_meta = Arc::clone(&self.metadata.read()[name]);
            let instruction = plan.instructions[name].clone();
            let state = node_meta.state.borrow().clone();
            let swap_shape = root_active_at_entry.is_some()
                && root_active_at_entry.as_ref() != Some(&resolved)
                && matches!(
                    state,
                    State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed
                );
            // The arms answer the root's hold; a refusal RETURNS the
            // walk's error — the block's tail is that answer, wrapped.
            Ok(match state {
                State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed
                    if swap_shape =>
                {
                    // THE PRESET-SWAP MARK — all four start shapes, one
                    // mark: two live states, a corpse, a deps-failed
                    // hold. THE MARK CARRIES THE TARGET (`SwappingPreset(resolved)`):
                    // the flip is the command, the root's own watchdog
                    // walks the shared body — the fresh body re-derives
                    // for the named preset INSIDE (the announce at the
                    // walk's entry; the same-preset reject is the
                    // drive's, defense in depth behind this issuer's
                    // pins-record no-op), the previously-pinned stage
                    // order (kill under the seated birth grace → gate
                    // the new deps → drop the old deps → raise), the
                    // refusal table landing every outcome. THE PRESET
                    // IS KEPT REGARDLESS — the state IS the outcome,
                    // spoken on the hub.
                    let plan = Arc::new(RestartPlan {
                        prior: state.clone(),
                        reason: RaiseReason::PresetSwap,
                        birth_grace: root_birth
                            .as_ref()
                            .map(|birth| birth.stop_timeout)
                            .unwrap_or(crate::entity::DEFAULT_STOP_TIMEOUT),
                        // THE RETIRING BODY — the birth truth captured
                        // at the walk's entry (the selection still
                        // names it; the populate skipped this root).
                        // Its `post_cleanup` walks in the drive,
                        // between the kill and the fresh birth.
                        retiring: root_birth.clone(),
                    });
                    let seat = self.seat_restart(name, Arc::clone(&plan));
                    // THE STREAM'S SLOT, seated before the flip — the
                    // waking drive consumes it first thing (a seat that
                    // races a lost flip retracts, channel identity).
                    if let Some(emitter) = progress {
                        self.install_progress(name, emitter.clone());
                    }
                    let flipped = node_meta.state.send_if_modified(|state| {
                        if matches!(
                            state,
                            State::Alive
                                | State::Degraded(_)
                                | State::Crashed(_)
                                | State::DepsFailed
                        ) {
                            *state = State::SwappingPreset(resolved.clone());
                            true
                        } else {
                            false
                        }
                    });
                    if !flipped {
                        self.retract_restart(name, &seat);
                        if let Some(emitter) = progress {
                            self.retract_progress(name, emitter);
                        }
                        return ForestGateSnafu {
                            name: name.clone(),
                            state: node_meta.state.borrow().clone(),
                        }
                        .fail();
                    }
                    // THE AWAIT: the mark consumed and the walk's own
                    // transients settled — every stage is bounded, and
                    // the landing (alive, a refusal word, a kill's
                    // preemption) speaks itself on the hub. Expiry just
                    // stops the wait.
                    self.await_walk_landing(&node_meta).await;
                    // THE BANISHED GATE — the settle hold's USER-DROPPED
                    // exit: an unpin (or any kill) landing before the pin
                    // completes flips the root to `Banished`, the hold
                    // sees it, and the walk concludes CLEANLY instead of
                    // refusing on a verdict the user already overrode.
                    // The pin's DECISION stood; the target is gone; the
                    // reply is still the resolved preset, and the entry's
                    // removal is the user's unpin speaking, never the
                    // walk's. The handle slot stays empty — a banished
                    // root needs no keep-alive.
                    if matches!(*node_meta.state.borrow(), State::Banished) {
                        None
                    } else {
                        // The handle survives every outcome (a swap never
                        // restructures it) — unless the landing was a
                        // kill's preemption: refuse honestly.
                        match self.handle(name) {
                            Some(handle) => Some(handle),
                            None => {
                                return ForestGateSnafu {
                                    name: name.clone(),
                                    state: node_meta.state.borrow().clone(),
                                }
                                .fail();
                            }
                        }
                    }
                }
                State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed => {
                    // REUSE — the instantiation stays (the pin law: a
                    // corpse or a hold is LEFT AS IT STANDS — restart
                    // is the retry verb; same preset, the entry
                    // installs, the state is the outcome). A different
                    // preset never reaches this arm (the swap mark
                    // above took it).
                    Some(self.handle(name).expect("a settled state names its handle"))
                }
                State::RetryingDeps => {
                    // An in-flight retry owns the node: its raise
                    // target is the selection, read before any
                    // rewrite. Same preset — the entry installs over
                    // the settling member. A DIFFERENT-preset pin
                    // would swap the record while the retry lands the
                    // old body — the one non-validation refusal left,
                    // spoken honestly.
                    if root_active_at_entry.as_ref() != Some(&resolved) {
                        return ForestGateSnafu {
                            name: name.clone(),
                            state,
                        }
                        .fail();
                    }
                    Some(self.handle(name).expect("a settled state names its handle"))
                }
                State::Summoning | State::Rising => {
                    // A raise already in flight — a rival's birth
                    // claim. Same preset: await its landing (the
                    // landing IS the outcome). A DIFFERENT preset
                    // would rewrite a claimed raise's target under it
                    // — refused honestly.
                    if root_active_at_entry.as_ref() != Some(&resolved) {
                        return ForestGateSnafu {
                            name: name.clone(),
                            state,
                        }
                        .fail();
                    }
                    // THE BANISHED GATE (the in-flight root's hold): a
                    // kill landing `Banished` on the rival raise is the
                    // user-dropped exit — conclude cleanly.
                    match self.raise_gated(name, &instruction, gate, progress).await {
                        Ok(handle) => Some(handle),
                        Err(ForestError::Gate {
                            state: State::Banished,
                            ..
                        }) => None,
                        Err(err) => return Err(err),
                    }
                }
                _ => {
                    // FRESH — no handle (`Idle`, or a `Banished` node
                    // whose weak died at its banish) — or a
                    // mid-teardown husk (`Dying`: the claim refuses
                    // honestly): the birth path. THE FLIP AND THE
                    // CONSTRUCT ARE ONE IMMEDIATE STROKE inside — the
                    // pin never leaves `idle` showing.
                    //
                    // THE BANISHED GATE (the fresh raise's hold): an
                    // unpin landing before the pin completes flips the
                    // root to `Banished` mid-raise — the settle hold
                    // sees it and concludes cleanly instead of refusing
                    // on a verdict the user already overrode. The pin's
                    // DECISION stood; the target is gone; the reply is
                    // still the resolved preset.
                    match self.raise_gated(name, &instruction, gate, progress).await {
                        Ok(handle) => Some(handle),
                        Err(ForestError::Gate {
                            state: State::Banished,
                            ..
                        }) => None,
                        Err(err) => return Err(err),
                    }
                }
            })
        };

        match execution.await {
            Ok(root_handle) => {
                // THE HANDLE FILLS: the walk settled a live root — the
                // entry takes the walk-CONSTRUCTED Arc (the fresh
                // raise's handle did not exist at the declaration;
                // the swap shape's Arc was taken THERE, so this
                // overwrite re-speaks the same object). The duty never
                // lapses: a banished landing handed over nothing — an
                // idle, crashed, or banished root needs no keep-alive.
                // THE SUCCESS PATH RE-SPEAKS NOTHING: the declaration
                // already said it. And it re-adds nothing: the entry's
                // removal is the user's unpin speaking, never the
                // walk's.
                if let Some(root) = root_handle
                    && let Some(entry) = self.pins.write().iter_mut().find(|pin| &pin.name == name)
                {
                    entry.handle = Some(root);
                }
                self.restore_ownership();
                Ok(resolved)
            }
            Err(err) => {
                // Rollback: a swap root is intentionally left with its
                // NEW selection (restart targets the new preset); the
                // drive-claimed closure keeps its own selections (their
                // raises judge themselves). Fresh selections on
                // never-touched nodes clear here. THE PINS ENTRY IS NOT
                // ROLLBACK — the declaration is not a transaction: the
                // entry the population stroke installed stays (the pin
                // decision stands; the user unpins explicitly).
                for node in touched {
                    if let Some(meta) = self.metadata(&node).filter(|meta| {
                        matches!(*meta.state.borrow(), State::Idle | State::Banished)
                    }) {
                        meta.selection.send_replace(None);
                    }
                }
                Err(err)
            }
        }
    }

    /// Release a pin: the process stops ONLY when nothing else holds
    /// it — pinned dependents' deps vecs keep it alive (Alive-but-unpinned
    /// is valid); the last release flips the `dying` mark and AWAITS the
    /// banish, the kill ladder walked to its end before the reply. The
    /// watchdog owns the whole death path: ladder, banner, postmortem
    /// walk, `Banished`, and the prune cascade over the catalog entry's
    /// keep-alive vec.
    pub async fn unpin(&self, name: &ProcessName) -> Result<(), ForestError> {
        self.metadata(name)
            .ok_or_else(|| ForestUnknownSnafu { name: name.clone() }.build())?;
        // Keep `released` alive across `restore_ownership()` so a handle
        // whose pin is releasing can be promoted onto a surviving pin's
        // cyclic edge BEFORE its pin Arc drops (preventing spurious Drop).
        let released = {
            let mut pins = self.pins.write();
            let index = pins
                .iter()
                .position(|pin| &pin.name == name)
                .ok_or_else(|| NotPinnedSnafu { name: name.clone() }.build())?;
            let released = pins.remove(index);
            let _ = self
                .events
                .send(LifecycleEvent::Unpinned { name: name.clone() });
            released
        };
        self.restore_ownership();
        drop(released);

        // THE UNPIN LATCH, structurally: another holder (a pinned
        // dependent's direct keep-alive edge) means this release stops
        // nothing — the node stays alive, merely unpinned. Sole-held, the
        // flip is the whole kill command; if a pinless cycle broke
        // upstream during restore, the cascade still lands `Banished`
        // here, so await whenever the released root is no longer
        // pin-rooted.
        if let Some(meta) = self.metadata(name) {
            let sole = self.solely_held(name, name);
            if sole {
                meta.state.send_if_modified(|state| {
                    if matches!(state, State::Dying | State::Banished) {
                        false
                    } else {
                        *state = State::Dying;
                        true
                    }
                });
            }
            let wait_banish = sole
                || (!self.is_pin_rooted(name)
                    && !matches!(*meta.state.borrow(), State::Idle | State::Banished));
            if wait_banish {
                // THE AWAIT: the reply lands at rest — the ladder walked,
                // the child reaped, the cascade's first drops fired.
                let mut rx = meta.state.subscribe();
                let deadline = std::time::Instant::now() + LANDING_LIMIT;
                loop {
                    let current = rx.borrow_and_update().clone();
                    if matches!(current, State::Banished) {
                        break;
                    }
                    if std::time::Instant::now() >= deadline {
                        tracing::warn!(name = %name.as_str(), "the unpin's banish never landed in time");
                        break;
                    }
                    if rx.changed().await.is_err() {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    /// The retry's affected closure: `root` plus every `Crashed |
    /// DepsFailed | Banished` node reachable over the selections' dep
    /// edges — satisfied middles are traversed, never collected (a
    /// healthy or idle middle can still gate a crashed leaf). The
    /// banished join the crashed and the held: the cascade RE-RAISES
    /// them (the banished-dep law — the parent initializes what it can
    /// re-raise), so the dialog names them among the affected. The
    /// selections ARE
    /// the cascade's own truth — the flips and the gate read each
    /// node's fresh body from its selection — so this walk reaches
    /// exactly the set the cascade will put to work. Read BEFORE the
    /// flip, it is the streamed dialog's cast. BFS order: the root
    /// first, each depth beneath it.
    pub fn retry_closure(&self, root: &ProcessName) -> Vec<ProcessName> {
        let mut closure = vec![root.clone()];
        let mut seen: HashSet<ProcessName> = HashSet::from([root.clone()]);
        let mut queue = VecDeque::from([root.clone()]);
        while let Some(name) = queue.pop_front() {
            let Some(meta) = self.metadata(&name) else {
                continue;
            };
            let deps = meta
                .selection
                .borrow()
                .as_ref()
                .map(|instruction| instruction.depends_on.clone())
                .unwrap_or_default();
            for dep in deps {
                if seen.insert(dep.clone()) {
                    if let Some(dep_meta) = self.metadata(&dep)
                        && matches!(
                            *dep_meta.state.borrow(),
                            State::Crashed(_) | State::DepsFailed | State::Banished
                        )
                    {
                        closure.push(dep.clone());
                    }
                    queue.push_back(dep);
                }
            }
        }
        closure
    }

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
    /// refs, swap the vecs under one lock hold — the abandoned refs
    /// die at block end; solely-held ones are announced (`Pruned`) on
    /// the hub, attributed via the structural holder query (symmetric
    /// with the watchdog's banish). THE RESTARTING path's arc move
    /// lives in the shared walk ([`drive_restart`] in the watchdog) —
    /// the old deps survive until the fresh attempt exists, pruned
    /// only after the mark.
    pub(super) async fn rewire_deps(
        self: &Arc<Self>,
        root: &ProcessName,
        old_edges: Vec<ProcessName>,
        new_edges: Vec<ProcessName>,
        gate: Duration,
    ) -> Result<(), ForestError> {
        let meta = self
            .metadata(root)
            .ok_or_else(|| NotSummonedSnafu { name: root.clone() }.build())?;
        let new_deps = self.secure_deps(root, &new_edges, gate).await?;
        let old = {
            let mut deps = meta.deps.lock();
            std::mem::replace(&mut *deps, new_deps)
        };
        // Restore ownership while `old` still keeps abandoned handles
        // alive so surviving cyclic peers can promote before `drop(old)`.
        self.restore_ownership();
        for edge in &old {
            if let Some(dep) = edge.direct_handle()
                && !new_edges.contains(&dep.name)
                && old_edges.contains(&dep.name)
            {
                self.release_mark(dep, root);
            }
        }
        drop(old);
        Ok(())
    }

    /// RELEASE one removed process — the surgical unpin: the pin's
    /// record leaves (its strong ref with it), the watchdog seat's
    /// entry leaves, the catalog entry and the weak-map husk leave.
    /// THE MARK, before the catalog entry goes: a mid-first-raise node
    /// (the birth raise still in flight) must be preempted — a kill
    /// that never lands would leave a live child for a process the
    /// config no longer holds. The last strong ref's drop re-speaks
    /// the mark idempotently; the watchdog (still holding its own
    /// metadata Arc until the drive ends) walks the ladder, lands
    /// `Banished`, and releases the deps — the prune cascade. The
    /// output channel dies with the metadata, so a follower's stream
    /// ends — the session rules bite.
    pub(super) fn release(&self, name: &ProcessName) {
        let mut released = Vec::new();
        {
            let mut pins = self.pins.write();
            let mut idx = 0;
            while idx < pins.len() {
                if &pins[idx].name == name {
                    released.push(pins.remove(idx));
                } else {
                    idx += 1;
                }
            }
        }
        if let Some(meta) = self.metadata(name) {
            meta.state.send_if_modified(|state| {
                if matches!(state, State::Dying | State::Banished) {
                    false
                } else {
                    *state = State::Dying;
                    true
                }
            });
        }
        self.watchdogs.lock().remove(name);
        self.metadata.write().remove(name);
        self.handles.write().remove(name);
        self.restore_ownership();
        drop(released);
    }

    /// THE EXPLICIT CASCADE: the catalog's birth-ref keeps every handle
    /// alive, so a released holder's ref cannot kill by Drop — the
    /// STRUCTURAL sole-holder verdict drives the death instead: the
    /// `Pruned` attribution on the hub, then the `dying` mark whose
    /// consumption walks the dep's whole death path on its own
    /// watchdog. A co-held dep is only announced-worthy, never marked.
    pub(crate) fn release_mark(&self, dep: &ProcessHandle, released_by: &ProcessName) {
        let sole = self.solely_held(&dep.name, released_by);
        if sole {
            let _ = self.events.send(LifecycleEvent::Pruned {
                name: dep.name.clone(),
            });
            dep.state.send_if_modified(|state| {
                if matches!(state, State::Dying | State::Banished) {
                    false
                } else {
                    *state = State::Dying;
                    true
                }
            });
        }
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
    // counts as a refusal here.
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
