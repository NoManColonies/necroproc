use std::collections::HashSet;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use super::Grimoire;
use super::LANDING_LIMIT;
use super::PinnedRoot;
use super::RestartPlan;
use super::restart::bodies_differ;
use crate::entity::PresetName;
use crate::entity::ProcessHandle;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::forest::ForestError;
use crate::error::forest::GateSnafu as ForestGateSnafu;
use crate::error::forest::NotPinnedSnafu;
use crate::error::forest::PinRefusedSnafu;
use crate::error::forest::UnknownPresetSnafu;
use crate::error::forest::UnknownSnafu as ForestUnknownSnafu;
use crate::supervisor::admission::Hold;
use crate::supervisor::admission::Projection;
use crate::supervisor::forest;
use crate::supervisor::progress::Emitter;
use crate::supervisor::spawn::RaiseReason;
use crate::wire::LifecycleEvent;

pub(crate) fn check_flight(
    name: &ProcessName,
    preset: &PresetName,
    meta: &crate::entity::ProcessMetadata,
) -> Result<(), ForestError> {
    let state = meta.state.borrow().clone();
    let walk = match state {
        State::SwappingPreset(target) => format!("swapping to {target}"),
        State::Restarting => "restarting".into(),
        State::Dying => {
            return PinRefusedSnafu {
                name: name.clone(),
                reason: format!("{name} is dying — ask again when it lands"),
            }
            .fail();
        }
        State::Summoning | State::Rising | State::RetryingDeps => {
            if meta
                .selection
                .borrow()
                .as_ref()
                .is_some_and(|body| &body.preset == preset)
            {
                return Ok(());
            }
            match state {
                State::Summoning => "summoning",
                State::Rising => "rising",
                _ => "retrying its dependencies",
            }
            .into()
        }
        _ => return Ok(()),
    };
    PinRefusedSnafu {
        name: name.clone(),
        reason: format!("{name} is {walk} — ask again when the walk lands"),
    }
    .fail()
}

impl Grimoire {
    /// A keep always wins. A raise can also accept a new pin for its
    /// own target; it cannot change targets under the running walk.
    pub(crate) fn check_pin(
        &self,
        name: &ProcessName,
        preset: &PresetName,
    ) -> Result<(), ForestError> {
        if self.armed_preset(name).as_ref() == Some(preset) {
            return Ok(());
        }
        let meta = self
            .metadata(name)
            .ok_or_else(|| ForestUnknownSnafu { name: name.clone() }.build())?;
        check_flight(name, preset, &meta)
    }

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
    /// transaction: an incompatible flight refuses before declaration;
    /// a swap refused before retirement restores the running preset.
    /// Otherwise the entry stays through a failed walk (the pin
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
    ) -> Result<PresetName, ForestError> {
        self.pin_planned(name, choice, gate, progress, None).await
    }

    pub(crate) async fn pin_planned(
        self: &Arc<Self>,
        name: &ProcessName,
        choice: Option<&PresetName>,
        gate: Duration,
        progress: Option<&Emitter>,
        hold: Option<Hold>,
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
        let hold = hold.unwrap_or_else(|| {
            let catalog = self.metadata.read();
            let mut change = Projection::default();
            change.pin(&catalog, name, &plan);
            change
                .holds(&catalog, &change.retiring(self, &catalog))
                .remove(name)
                .unwrap_or_default()
        });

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
        let root_active_at_entry = root_birth.as_ref().map(|selected| selected.preset.clone());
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
            if pins
                .iter()
                .any(|pin| &pin.name == name && pin.preset == resolved)
            {
                return Ok(resolved);
            }
            check_flight(name, &resolved, &meta)?;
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
            let changed = self.metadata.read()[node].announce_selection(instruction);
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
            self.claim_restart_mark(
                &node,
                &node_meta,
                RestartPlan {
                    prior: state.clone(),
                    reason: RaiseReason::PresetSwap,
                    birth_grace: was.stop_timeout,
                    // THE RETIRING BODY — the running body the swap
                    // moves, captured before the populate rewrote the
                    // selections. Its `post_cleanup` walks in the
                    // drive, between the kill and the fresh birth.
                    retiring: Some(was.clone()),
                    swap_refusal: None,
                    hold: Hold::default(),
                },
                State::Restarting,
                None,
            );
        }

        // DEFERRED PRE-CLAIMING: before kicking the root (and after
        // populating every planned selection so `depends_on` and
        // `is_deferred()` reflect this walk), pre-claim every
        // `(dependee, deferred_dep)` edge in the planned closure onto
        // each eligible dependee's ledger. Idempotent when `run_pin`
        // already pre-claimed the swarm; RAII guard sweeps any orphaned
        // holds if this walk fails or aborts before kicking.
        let preclaim = self
            .preclaim_deferred(&[(&plan, name, root_swap_pending)])
            .await;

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
                    // refusal table landing every outcome. A refusal
                    // before retirement restores the prior state, so
                    // the pin needs the verdict separately.
                    let refusal = Arc::new(std::sync::OnceLock::new());
                    let plan = RestartPlan {
                        swap_refusal: Some(refusal.clone()),
                        hold,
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
                    };
                    if !self.claim_restart_mark(
                        name,
                        &node_meta,
                        plan,
                        State::SwappingPreset(resolved.clone()),
                        progress,
                    ) {
                        return ForestGateSnafu {
                            name: name.clone(),
                            state: node_meta.state.borrow().clone(),
                        }
                        .fail();
                    }
                    // The swap mark is live — lift the brief pre-flip
                    // shield so the watchdog's settled landing releases
                    // its deferred permits immediately.
                    preclaim.clear_swap_shield();
                    // THE AWAIT: the mark consumed and the walk's own
                    // transients settled — every stage is bounded, and
                    // the landing (alive, a refusal word, a kill's
                    // preemption) speaks itself on the hub. Expiry just
                    // stops the wait.
                    self.await_walk_landing(&node_meta).await;
                    if let Some(reason) = refusal.get() {
                        return PinRefusedSnafu {
                            name: name.clone(),
                            reason: reason.clone(),
                        }
                        .fail();
                    }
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
                    let landing = node_meta.state.borrow().clone();
                    if matches!(landing, State::Banished)
                        || (matches!(landing, State::Dying) && !self.is_pinned(name))
                    {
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
                    if !hold.peers.is_empty() {
                        if let Some(progress) = progress {
                            progress.waiting_new_deps();
                        }
                        if !self
                            .await_retired(&hold, || self.is_pinned(name), LANDING_LIMIT)
                            .await
                        {
                            return Ok(None);
                        }
                    }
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
            let was_rested = matches!(*meta.state.borrow(), State::Idle | State::Banished);
            meta.state.send_if_modified(|state| {
                if matches!(state, State::Dying | State::Banished) {
                    false
                } else {
                    *state = State::Dying;
                    true
                }
            });
            if was_rested {
                // No watchdog exists to walk `banish()` on a rested node:
                // close its gate and drop any pre-claimed holds here.
                let old_gate = meta.reset_deferred_gate();
                old_gate.close();
                drop(meta.release_deferred_holds());
            }
        }
        self.watchdogs.lock().remove(name);
        self.metadata.write().remove(name);
        self.handles.write().remove(name);
        self.restore_ownership();
        self.sweep_orphaned_deferred_holds();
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
