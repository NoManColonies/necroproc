use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use super::Grimoire;
use super::RestartPlan;
use crate::config::ResolvedConfig;
use crate::entity::Check;
use crate::entity::DegradedReason;
use crate::entity::PresetName;
use crate::entity::ProcessHandle;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::forest::ForestError;
use crate::error::forest::GateSnafu as ForestGateSnafu;
use crate::error::forest::NotSummonedSnafu;
use crate::error::forest::NothingCrashedSnafu;
use crate::error::forest::UnknownSnafu as ForestUnknownSnafu;
use crate::supervisor::progress::Emitter;
use crate::supervisor::spawn::RaiseReason;
use crate::wire::ConfigDiff;

impl Grimoire {
    /// THE CORRECTIVE VERB, COMMANDED: classify the prior, seat the
    /// plan, flip `restarting` (a hold commands its cascade — the
    /// `retrying-deps` flip) — the process's own watchdog does the
    /// walk (secure the fresh body's deps, kill-if-live under the
    /// birth grace, gate, raise; the refusal table lands every
    /// outcome). The reply is immediate: the number the walk is
    /// EXPECTED to start — the receipt, not the outcome. The landing
    /// speaks itself on the state watch; the streamed face's emitter
    /// rides the flip through the progress slot (seated strictly
    /// before the flip — the waking drive consumes it first thing).
    pub fn restart(
        &self,
        name: &ProcessName,
        progress: Option<&Emitter>,
    ) -> Result<u32, ForestError> {
        let meta = self
            .metadata(name)
            .ok_or_else(|| ForestUnknownSnafu { name: name.clone() }.build())?;
        // The verb's scope is an INSTANTIATION — a never-summoned slot
        // has no attempt to correct (the birth paths are the pin's).
        if self.handle(name).is_none() {
            return NotSummonedSnafu { name: name.clone() }.fail();
        }
        // THE STREAM'S SLOT, seated before any flip: the waking drive
        // consumes the slot when it walks, so the emitter must be in
        // place before the mark it follows. A flip that loses its race
        // retracts the seat (channel identity — a rival walk's install
        // stays).
        if let Some(emitter) = progress {
            self.install_progress(name, emitter.clone());
        }
        // THE CLASSIFICATION, at the read: a `deps-failed` hold is the
        // retry cascade's command (the atomic flip IS the verb — the
        // watchdog flips the unsatisfied deps, awaits the gate, raises,
        // detached); a live attempt or a corpse seats its plan and
        // flips `restarting` for the walk.
        let prior = meta.state.borrow().clone();
        match prior {
            // THE RETRY SHAPE — the hold, and (since the degrade) the
            // dependency-degraded mark too: the retry cascade IS its
            // re-kick (flip the dead direct deps into their own
            // walks, await the gate, raise). A check-degraded mark
            // stays the walk shape — a manual restart of an unwell
            // child is a restart, not a dep re-kick.
            State::DepsFailed | State::Degraded(DegradedReason::Dependency) => {
                if !claim_retry(&meta) {
                    if let Some(emitter) = progress {
                        self.retract_progress(name, emitter);
                    }
                    return ForestGateSnafu {
                        name: name.clone(),
                        state: meta.state.borrow().clone(),
                    }
                    .fail();
                }
                tracing::info!(
                    name = %name.as_str(),
                    "the retry command landed — the cascade is running"
                );
            }
            State::Alive | State::Degraded(DegradedReason::Check) | State::Crashed(_) => {
                let plan = Arc::new(RestartPlan {
                    prior: prior.clone(),
                    reason: match prior {
                        State::Crashed(_) => RaiseReason::Revive,
                        _ => RaiseReason::ManualRestart,
                    },
                    birth_grace: birth_grace_of(&meta),
                    retiring: None,
                });
                let seat = self.seat_restart(name, Arc::clone(&plan));
                // THE FLIP: atomic, whitelisted — a rival that claimed
                // first (or a kill) loses this flip and the verb
                // refuses on the busy state. send_if_modified: a lost
                // flip bumps nothing (the ghost-notify wedge).
                let flipped = meta.state.send_if_modified(|state| {
                    if matches!(
                        state,
                        State::Alive | State::Degraded(DegradedReason::Check) | State::Crashed(_)
                    ) {
                        *state = State::Restarting;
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
                        state: meta.state.borrow().clone(),
                    }
                    .fail();
                }
                tracing::info!(
                    name = %name.as_str(),
                    "the restart command landed — the walk is running"
                );
            }
            state => {
                if let Some(emitter) = progress {
                    self.retract_progress(name, emitter);
                }
                return ForestGateSnafu {
                    name: name.clone(),
                    state,
                }
                .fail();
            }
        }
        Ok(meta.attempts.load(Ordering::Relaxed) + 1)
    }

    /// THE FILE-CHANGE RESTART, COMMANDED: the per-process file
    /// watcher's restart classification landed — a watched `env_files`
    /// entry (or a `watchs` entry) feeding the SELECTED preset of a RUNNING
    /// process changed. The same `restarting` flip the restart verb
    /// speaks, under the `file-change` voice: the plan seats the
    /// reason (the fresh raise's separator token), the fresh attempt
    /// RE-READS the file at raise (env resolution is spawn-time), so
    /// the new values flow with no further machinery. The
    /// classification already proved the process live — but commands
    /// serialize on the flip: a rival that moved the state first
    /// refuses honestly, and the winner's raise re-reads the file
    /// anyway. The reply is the expected attempt number, immediate.
    pub fn restart_for_file(&self, name: &ProcessName) -> Result<u32, ForestError> {
        let meta = self
            .metadata(name)
            .ok_or_else(|| ForestUnknownSnafu { name: name.clone() }.build())?;
        if self.handle(name).is_none() {
            return NotSummonedSnafu { name: name.clone() }.fail();
        }
        let prior = meta.state.borrow().clone();
        let plan = Arc::new(RestartPlan {
            prior: prior.clone(),
            reason: RaiseReason::FileChange,
            birth_grace: birth_grace_of(&meta),
            retiring: None,
        });
        let seat = self.seat_restart(name, Arc::clone(&plan));
        let flipped = meta.state.send_if_modified(|state| {
            if matches!(state, State::Alive | State::Degraded(_)) {
                *state = State::Restarting;
                true
            } else {
                false
            }
        });
        if !flipped {
            self.retract_restart(name, &seat);
            return ForestGateSnafu {
                name: name.clone(),
                state: meta.state.borrow().clone(),
            }
            .fail();
        }
        Ok(meta.attempts.load(Ordering::Relaxed) + 1)
    }

    /// The batch sweep: every `Crashed` corpse AND every `deps-failed`
    /// hold claimed in one pass — each flipped to its command mark
    /// (`restarting` with a seated plan, or `retrying-deps`) and left
    /// to its own watchdog. `Alive`, `Idle` and `Banished` are
    /// untouched; the in-flight states skip themselves (the flips'
    /// atomic steps match their states only — a rival walk's
    /// `Summoning`/`Rising`/`Restarting` is invisible to them). The
    /// walks are detached: each speaks its own death banners and
    /// lifecycle events, and a walk that loses its gate lands the
    /// refusal table's row for its prior — exactly the single verb's
    /// shape, still retryable. Returns the kicked names in catalog
    /// order (sorted — the reply is stable); zero targets refuses (the
    /// server's 409 feeds the TUI's footer note).
    pub fn revive(self: &Arc<Self>) -> Result<Vec<ProcessName>, ForestError> {
        self.revive_claims(None).map(|claims| claims.kicked)
    }

    /// The batch sweep's DRY half: the candidate names, claimed by
    /// nothing — the pre-flight refusal surface for both faces (zero
    /// candidates refuses plainly, nothing streamed, no flip moved).
    pub fn revive_candidates(&self) -> Vec<ProcessName> {
        let mut names: Vec<ProcessName> = self.metadata.read().keys().cloned().collect();
        names.sort();
        names
            .into_iter()
            .filter(|name| {
                self.metadata(name).is_some_and(|meta| {
                    matches!(*meta.state.borrow(), State::Crashed(_) | State::DepsFailed)
                        && self.handle(name).is_some()
                        && meta.selection.borrow().is_some()
                })
            })
            .collect()
    }

    /// The batch sweep's CLAIM half — shared verbatim by both faces:
    /// the plain POST kicks the walks detached and answers the
    /// receipt; the streamed face seats its emitter per claim and
    /// follows every walk to its landing on the state watches. The
    /// claims are atomic per process (the flip IS the kick). Zero
    /// claims refuses.
    ///
    /// `pre_seat` — the streamed face's emitter, seated into the
    /// progress slot BEFORE each claim's flip: the waking drive
    /// consumes the slot on the mark's very notify, so the seat must
    /// precede the claim (a seat after the flip races the drive and
    /// loses — the walk runs emitter-less). A claim that is NOT a hold
    /// retracts the seat (channel identity).
    pub fn revive_claims(
        self: &Arc<Self>,
        pre_seat: Option<&Emitter>,
    ) -> Result<BatchClaims, ForestError> {
        // The catalog is boot-frozen, so the sweep reads a stable map;
        // the STATES are the only moving part and only the claim moves
        // one — atomically, per process, last thing before the kick.
        let mut names: Vec<ProcessName> = self.metadata.read().keys().cloned().collect();
        names.sort();
        let mut claims = BatchClaims::default();
        for name in names {
            // A corpse or a hold always carries its handle, selection,
            // and deps (all retained through the failed shapes), so the
            // lookups below only ever skip what a claim would have
            // refused anyway; they stand before the flips so a skip
            // never leaves a claimed state stranded mid-command.
            let Some(meta) = self.metadata(&name) else {
                continue;
            };
            if self.handle(&name).is_none() {
                continue;
            }
            if meta.selection.borrow().is_none() {
                continue;
            }
            let prior = meta.state.borrow().clone();
            // THE HOLD FIRST: deps-failed joins the sweep through the
            // retry command — the flip IS the kick; the hold's own
            // watchdog runs the cascade (flip unsatisfied deps, gate,
            // raise), fully detached, nothing to spawn here.
            if matches!(prior, State::DepsFailed) {
                if let Some(emitter) = pre_seat {
                    self.install_progress(&name, emitter.clone());
                }
                if claim_retry(&meta) {
                    claims.kicked.push(name);
                } else if let Some(emitter) = pre_seat {
                    self.retract_progress(&name, emitter);
                }
                continue;
            }
            // THE CORPSE ALONE: the sweep's scope is the crashed
            // family — a live attempt is nobody's corpse (the single
            // verb owns the live bounce). The plan seats the prior and
            // the raise's voice; the flip is the kick. A corpse's
            // selection is the revive TARGET — its preset names the
            // slot; the walk re-derives the body from the synced view
            // (a post-apply revive speaks new).
            let State::Crashed(_) = prior else {
                continue;
            };
            let plan = Arc::new(RestartPlan {
                prior: prior.clone(),
                reason: RaiseReason::Revive,
                birth_grace: birth_grace_of(&meta),
                retiring: None,
            });
            let seat = self.seat_restart(&name, Arc::clone(&plan));
            if let Some(emitter) = pre_seat {
                self.install_progress(&name, emitter.clone());
            }
            let flipped = meta.state.send_if_modified(|state| {
                if matches!(state, State::Crashed(_)) {
                    *state = State::Restarting;
                    true
                } else {
                    false
                }
            });
            if flipped {
                claims.kicked.push(name);
            } else {
                self.retract_restart(&name, &seat);
                if let Some(emitter) = pre_seat {
                    self.retract_progress(&name, emitter);
                }
            }
        }
        if claims.kicked.is_empty() {
            NothingCrashedSnafu.fail()
        } else {
            Ok(claims)
        }
    }

    /// THE APPLY — the diffing algorithm over the catalog, keyed
    /// by process NAME. The diff owns removals and additions whole —
    /// the early shape-stable guards (the merge-back
    /// of removals, the additions-drop) are GONE:
    ///
    /// - **Removed** (a name the new config drops): RELEASED — unpin,
    ///   kill ladder, metadata gone; the session rules finally bite
    ///   (the tail's stream ends, the TUI drops the subscription).
    /// - **Added** (a name the new config brings): INSTALLED as fresh
    ///   `Idle` metadata — never auto-pinned, never started by the
    ///   apply itself. A kept dependent's added dep raises it through
    ///   the standard gated machinery when the arc moves.
    /// - **Kept**: the view syncs WHOLESALE (the new config's
    ///   vocabulary), then the classification runs — execution changes
    ///   (`cmd`/`cwd`/`args`/`env`/`env_files`/`env_filters`/`strip_env_prefixes`/`secrets`) in the
    ///   selected-and-running preset RESTART IN-PLACE under the
    ///   `config-apply` voice (the restart classification); a vanished
    ///   running preset
    ///   re-derives by role and restarts (the role re-derivation); a
    ///   continuous-check
    ///   change TURNS THE WATCH OVER (the continuous turnover); the
    ///   sync-only family
    ///   (`stop_timeout`, `snapshot_file`, the latch check,
    ///   `pre_spawn`, `postmortem`, `default_*_preset`) swaps
    ///   silently (config sync); `depends_on` arcs move under the
    ///   sole-holder latch (a solely-held dropped dep dies; a co-held
    ///   one survives; an added dep is claimed or raised gated).
    ///
    /// The TEMPO governs every kill these rules cause: the retiring
    /// attempt dies under the grace it was BORN under (the kill ladder
    /// reads the birth capture), and only the START half reads the new
    /// config. The birth law stands: a sync never touches a live
    /// attempt's selection.
    ///
    /// THE REPLY DOES NOT WAIT THE WALKS (the batch rite's law): the
    /// classification, the installs, and the releases are synchronous —
    /// the diff DTO is complete when this returns — and the kept walks
    /// KICK DETACHED, one task per process. The caller answers its
    /// client immediately; the walks answer with their own banners and
    /// lifecycle events. A walk's failure is warned and skipped (the
    /// config IS applied — the pointer moved before any walk fired; a
    /// failed restart leaves a revivable `Crashed(RestartFailed)`
    /// corpse, exactly the restart family's refusal path). The map
    /// itself is only ever touched in the brief synchronous stretches —
    /// never across an `.await`.
    pub fn apply_diff(self: &Arc<Self>, fresh: &ResolvedConfig, gate: Duration) -> ConfigDiff {
        let mut diff = ConfigDiff::default();
        let mut marks = crate::config::cyclic_marks(&fresh.processes);

        // ---- the kept processes: views sync, walks classified, the restart set flips ----
        let mut quiet = Vec::new();
        {
            let metadata = self.metadata.read();
            for (name, meta) in metadata.iter() {
                if let Some(node) = fresh.processes.get(name) {
                    meta.sync_config(
                        &node.presets,
                        &node.default_pin_preset,
                        &node.default_dep_preset,
                        node.implicit_default,
                        marks.remove(name).unwrap_or_default(),
                    );
                    // THE DIFF'S FACTS ARE DECIDED HERE — and the fact
                    // IS the command: the set the classifier names
                    // lands `restarting` HERE (the selection rewriting
                    // at the flip — the fresh body announces
                    // immediately), the walks detached in the nodes'
                    // own watchdogs. ORDERING EMERGES: a dependent
                    // flipped alongside its dep reads `restarting` as
                    // pending and waits in its gate for the dep's real
                    // verdict, never an attempt a sibling walk was
                    // about to replace.
                    if restarts_by_diff(meta, &node.presets) {
                        diff.restarted.push(name.clone());
                        self.land_apply_restart(name, meta, &node.presets);
                    } else {
                        quiet.push((name.clone(), Arc::clone(meta)));
                    }
                }
            }
        }

        // ---- the added processes: fresh Idle metadata ----
        for (name, node) in &fresh.processes {
            // A kept name's metadata is the LIVE one — its state,
            // screen, pins, and streams survive; the view sync above
            // already spoke the new vocabulary into it. Only a name
            // the catalog has never heard gets a fresh entity.
            if self.metadata.read().contains_key(name) {
                continue;
            }
            let fresh_meta = Arc::new(ProcessMetadata::new(
                name,
                node.presets.clone().into_iter().collect(),
                node.default_pin_preset.clone(),
                node.default_dep_preset.clone(),
                node.implicit_default,
                std::num::NonZeroU16::new(self.boot_geometry.rows)
                    .expect("the boot geometry's rows are non-zero"),
                std::num::NonZeroU16::new(self.boot_geometry.cols)
                    .expect("the boot geometry's cols are non-zero"),
                // The capacity the daemon booted with — the budget is
                // boot-fixed (a config apply moves bodies, not screens).
                self.boot_geometry.scrollback_capacity,
            ));
            fresh_meta.set_cyclic(marks.remove(name).unwrap_or_default());
            let raced = self
                .metadata
                .write()
                .insert(name.clone(), Arc::clone(&fresh_meta))
                .is_some();
            if raced {
                // A name the read-lock stretch saw as absent now has a
                // live entity (a rival apply) — keep it, install
                // nothing.
                tracing::warn!(name = %name.as_str(), "an added name raced the catalog — the live entity stays");
                continue;
            }
            // Arm the state + selection relays on the hot-added entry so
            // `/sse/events` hears every transition (Summoning → Rising →
            // Alive, crashes, unpins, selection moves) identically to
            // boot-time processes.
            self.relay_process(name, &fresh_meta);
            // The added process stays IDLE — the config is the
            // catalog's truth, not a command: it rises when a verb
            // claims it (the `pin` verb or a dependent's gate), the
            // same lazy law as every boot-time node. The file watcher
            // is materialization-born: it rises at the added process's
            // first raise, with the supervision family.
            tracing::info!(name = %name.as_str(), "config apply installed an added process");
            diff.added.push(name.clone());
        }

        // ---- the kept quiet walks: the arc moves + the turnovers ----
        // DETACHED — the batch rite's law: the apply REPLIES with the
        // diff (the acknowledge must not wait a walk's gates and
        // ladders), and the walks answer with their own banners and
        // lifecycle events. The RESTART set is already on its mark
        // (the flips above) — nothing spawns for it here; only the
        // quiet family (an edge-only arc move, a continuous turnover,
        // the sync-only silence) keeps a callside task.
        for (name, meta) in quiet {
            let grimoire = Arc::clone(self);
            tokio::spawn(async move {
                if let Err(err) = grimoire.walk_quiet(&name, &meta, gate).await {
                    tracing::warn!(name = %name.as_str(), error = %err, "an apply walk failed");
                }
            });
        }

        // ---- the removed processes: RELEASED ----
        // The walks are detached (the release here is synchronous, so
        // it can race a kept dependent's rewire): a removed process a
        // kept dependent still holds dies when THAT rewire lands and
        // releases the ref — it converges, a breath later; one nobody
        // holds dies right here, the ladder walking via the pin's
        // dropped ref.
        let removed: Vec<ProcessName> = self
            .metadata
            .read()
            .keys()
            .filter(|name| !fresh.processes.contains_key(name))
            .cloned()
            .collect();
        for name in &removed {
            self.release(name);
            tracing::info!(name = %name.as_str(), "config apply released a removed process");
        }
        self.restore_ownership();
        diff.released = removed;
        diff
    }

    /// THE APPLY'S RESTART LANDING — the classification spoke (the
    /// diff's `restarted` fact), and the fact IS the command: the
    /// callside rewrites the selection (the announce — the vanished
    /// slot's role re-derivation included, the pin RECORD moving with
    /// it), seats the plan (the birth grace captured here — the
    /// selection is still the birth truth at the seat), and flips
    /// `restarting`. The process's own watchdog walks the shared body:
    /// the fresh body re-derives from the announced selection, the
    /// previously-pinned stage order (secure, kill under the seated
    /// grace, gate, prune, raise), the refusal table landing every
    /// outcome. A flip that loses its race (a rival moved the state
    /// first) retracts the seat and warns — the state stands honestly;
    /// the diff's fact was decided at the classify.
    fn land_apply_restart(
        self: &Arc<Self>,
        name: &ProcessName,
        meta: &Arc<ProcessMetadata>,
        presets: &BTreeMap<PresetName, ProcessInstruction>,
    ) {
        let Some(birth) = meta.selection.borrow().clone() else {
            // The classifier required a selection; defensive only.
            return;
        };
        // THE NEXT BODY — what the next attempt will run: an execution
        // change keeps the birth preset's slot (the view's current
        // body); a vanished slot (the slot's name is gone from the
        // config) re-derives BY ROLE — the pin default for a pinned
        // root, the dep default for an unpinned one. A view is never
        // empty (normalize guarantees a preset), so the role always
        // answers.
        let vanished = presets.get(&birth.preset).is_none();
        let next_body = match presets.get(&birth.preset) {
            Some(fresh) => fresh.clone(),
            None => {
                if self.is_pinned(name) {
                    meta.default_pin()
                } else {
                    meta.default_dep()
                }
            }
        };
        // THE ANNOUNCE rides the decision — the selection rewrites at
        // the flip, the fresh body visible immediately (the SSE fan
        // carries it; the drive's own announce no-ops on it).
        meta.selection.send_if_modified(|slot| {
            if slot.as_ref() != Some(&next_body) {
                *slot = Some(next_body.clone());
                true
            } else {
                false
            }
        });
        if vanished {
            // THE RECORD moves with the selection — its truth is what
            // is CHOSEN, not what runs (the swap voices' ruling, apply
            // voice included; the record moves whatever the walk
            // lands).
            if let Some(pin) = self.pins.write().iter_mut().find(|pin| &pin.name == name) {
                pin.preset = next_body.preset.clone();
            }
        }
        // THE SEAT, then THE FLIP — atomic, whitelisted to the
        // classifier's own states (a live attempt, exactly what
        // `restarts_by_diff` named). send_if_modified: a lost flip
        // bumps nothing (the ghost-notify wedge).
        let prior = meta.state.borrow().clone();
        let seat = self.seat_restart(
            name,
            Arc::new(RestartPlan {
                prior: prior.clone(),
                reason: RaiseReason::ConfigApply,
                birth_grace: birth.stop_timeout,
                retiring: None,
            }),
        );
        let flipped = meta.state.send_if_modified(|state| {
            if matches!(state, State::Alive | State::Degraded(_)) {
                *state = State::Restarting;
                true
            } else {
                false
            }
        });
        if !flipped {
            self.retract_restart(name, &seat);
            tracing::warn!(
                name = %name.as_str(),
                state = %crate::cli::status::state_text(prior),
                "the apply's restart flip lost its race — the state stands"
            );
        }
    }

    /// The QUIET half of a kept walk — everything a walk may do when
    /// the shared classifier said NO restart: an edge-only arc move
    /// (a `depends_on` change without an execution change — the
    /// dependent itself never restarts) and the continuous
    /// watch turnover (the attempt, pid, screen, followers untouched).
    /// Everything else is the sync-only family — the view speaks,
    /// nothing runs. Judged against the BIRTH selection (the attempt's
    /// own instruction); an unselected node runs nothing (the
    /// stale-`idle` clause — the next summon re-derives).
    async fn walk_quiet(
        self: &Arc<Self>,
        name: &ProcessName,
        meta: &Arc<ProcessMetadata>,
        gate: Duration,
    ) -> Result<(), ForestError> {
        let mut state_rx = meta.state.subscribe();
        let deadline = std::time::Instant::now() + super::LANDING_LIMIT;
        loop {
            let state = state_rx.borrow_and_update().clone();
            match state {
                State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed => break,
                State::Idle | State::Banished | State::Dying => return Ok(()),
                State::Summoning
                | State::Rising
                | State::Restarting
                | State::SwappingPreset(_)
                | State::RetryingDeps => {
                    // An in-flight walk may have captured its birth
                    // instruction before this apply synced `config_view`:
                    // wait for it to settle, then re-check its landed
                    // selection against the latest synced view so no
                    // `depends_on` edit is lost in transit.
                    if std::time::Instant::now() >= deadline {
                        return Ok(());
                    }
                    if state_rx.changed().await.is_err() {
                        return Ok(());
                    }
                }
            }
        }
        let Some(birth) = meta.selection.borrow().clone() else {
            // Unselected: the layers synced; nothing runs — the next
            // summon re-derives.
            return Ok(());
        };
        let fresh = meta.preset(&birth.preset);
        let next_body = match &fresh {
            Some(fresh) => fresh.clone(),
            None => {
                if self.is_pinned(name) {
                    meta.default_pin()
                } else {
                    meta.default_dep()
                }
            }
        };

        // The selected edges still move under the live attempt (no
        // retire — the dependent itself does not restart).
        if next_body.depends_on != birth.depends_on {
            self.rewire_deps(name, &birth.preset, next_body.depends_on.clone(), gate)
                .await?;
        }

        // THE CONTINUOUS TURNOVER: the continuous watch turns over (only when NOT
        // restarting — a restart's fresh raise arms the new evaluator
        // anyway).
        if matches!(*meta.state.borrow(), State::Alive | State::Degraded(_)) {
            let old_continuous = birth.check.as_ref().is_some_and(Check::is_continuous);
            let new_continuous = fresh
                .as_ref()
                .and_then(|fresh| fresh.check.as_ref())
                .is_some_and(Check::is_continuous);
            let watch_changed = old_continuous != new_continuous
                || (old_continuous
                    && fresh.as_ref().and_then(|fresh| fresh.check.as_ref())
                        != birth.check.as_ref());
            if watch_changed {
                let handle = self
                    .handle(name)
                    .ok_or_else(|| NotSummonedSnafu { name: name.clone() }.build())?;
                turn_watch_over(
                    &handle,
                    meta,
                    fresh.as_ref().and_then(|fresh| fresh.check.clone()),
                );
            }
        }

        // ---- the sync-only family: the view speaks, nothing runs ----
        Ok(())
    }
}

/// The retry-cascade claim: `DepsFailed → RetryingDeps` (and the
/// dependency-degraded mark joins the shape — the retry cascade IS
/// its re-kick), the atomic command flip — the restart verb's second
/// behavior and the batch rite's deps-failed leg both speak through
/// it. The process's own watchdog consumes the mark. `false` = lost
/// (a rival claimed, a kill intervened): the caller's refusal path
/// applies.
pub(super) fn claim_retry(meta: &ProcessMetadata) -> bool {
    // send_if_modified: a lost claim bumps nothing (the ghost-notify
    // wedge — see claim_spawn).
    meta.state.send_if_modified(|state| {
        if matches!(
            state,
            State::DepsFailed | State::Degraded(DegradedReason::Dependency)
        ) {
            *state = State::RetryingDeps;
            true
        } else {
            false
        }
    })
}

/// The seat's birth-grace capture: the selection's `stop_timeout` —
/// the retiring attempt's death boundary, the grace it was born under
/// — with the default as the fallback (a claim that reaches a seat
/// always carries a selection; defensive only).
fn birth_grace_of(meta: &ProcessMetadata) -> Duration {
    meta.selection
        .borrow()
        .as_ref()
        .map(|birth| birth.stop_timeout)
        .unwrap_or(crate::entity::DEFAULT_STOP_TIMEOUT)
}

/// THE CONTINUOUS TURNOVER — a config apply changed the continuous check
/// under a live attempt. The attempt is untouched (pid, screen,
/// followers): the WATCH is what turns over. The old evaluator is
/// aborted mid-poll; the evaluation starts FRESH — a Degraded latch
/// clears to `Alive` (the old check's verdict retired with it; the new
/// check never made it), the health fact resets to the new check's
/// neutral; and the turnover SPEAKS: a daemon-stamped separator line
/// naming the new check, the screen's continuous history marking the
/// seam. A continuous new rule starts its watch immediately — no
/// latch phase (the attempt is past its latch; the burn verdict
/// belongs to a rising attempt) — via the watch-only entry. A
/// non-continuous new rule leaves NO watch: the check is
/// sync-only from here, the next raise speaks it as a latch.
fn turn_watch_over(
    handle: &Arc<ProcessHandle>,
    meta: &Arc<ProcessMetadata>,
    new_check: Option<Check>,
) {
    // 1. The old evaluator stops mid-poll.
    if let Some(old) = handle.probe.lock().take() {
        old.abort();
    }
    // 2. Fresh evaluation: the CHECK-degraded latch clears (the old
    //    check's verdict retired with it; the new check never made
    //    it) — and ONLY that cause: a `Degraded(Dependency)` mark is
    //    the dep-watchdog's truth, not a check verdict, and this
    //    turnover has no opinion about it. The health fact resets: a
    //    check still armed (continuous, or demoted to latch-only —
    //    the attempt's latched verdict stands) speaks healthy; a
    //    check REMOVED leaves no verdict at all.
    if matches!(*meta.state.borrow(), State::Degraded(DegradedReason::Check)) {
        meta.state.send_replace(State::Alive);
    }
    meta.health.send_replace(match new_check.as_ref() {
        Some(_) => crate::entity::Health::Healthy,
        None => crate::entity::Health::None,
    });
    // 3. The turnover SPEAKS — the separator voice names the new rule
    //    (or the watch's removal: any non-continuous new check means
    //    the continuous watch is gone).
    let body = match new_check.as_ref() {
        Some(check) if check.is_continuous() => {
            format!("healthcheck turned over · {}", check.describe())
        }
        _ => String::from("healthcheck turned over · watch removed"),
    };
    meta.write_banner(&body);
    // 4. The new rule's watch starts immediately — no latch phase.
    if let Some(check) = new_check.filter(Check::is_continuous) {
        let banner = meta.clone();
        *handle.probe.lock() = Some(tokio::spawn(crate::supervisor::health::watch_continuous(
            meta.state.subscribe(),
            meta.state.clone(),
            meta.health.clone(),
            check,
            move |line| {
                banner.write_banner(line);
            },
        )));
    }
}

/// THE DIFF'S DECISION FUNCTION (pure over the metadata's watches —
/// no runtime action): will this kept process RESTART under the
/// apply's classification? The role re-derivation (the running preset's
/// name is gone from the
/// fresh vocabulary) or a restart-classified execution change (`cmd`, `cwd`,
/// `args`, `env`, `env_filters`, `strip_env_prefixes`, `secrets`) on a RUNNING attempt. Shared by the diff DTO's
/// `restarted` classification and the walk itself, so the fact the
/// apply SPEAKS and the action the walks TAKE can never disagree.
fn restarts_by_diff(
    meta: &ProcessMetadata,
    presets: &BTreeMap<PresetName, ProcessInstruction>,
) -> bool {
    let Some(birth) = meta.selection.borrow().clone() else {
        return false; // unselected: nothing runs
    };
    if !matches!(*meta.state.borrow(), State::Alive | State::Degraded(_)) {
        return false; // an in-flight walk completes on its own birth
    }
    match presets.get(&birth.preset) {
        Some(fresh) => {
            fresh.cmd != birth.cmd
                || fresh.cwd != birth.cwd
                || fresh.args != birth.args
                || fresh.env != birth.env
                || fresh.secrets != birth.secrets
        }
        None => true, // the body it would keep running is gone
    }
}

/// Do the two bodies EXECUTE differently — the restart classification's
/// field set (`cmd`/`cwd`/`args`/`env`/`env_filters`/`strip_env_prefixes`/`secrets`), the same judgement
/// [`restarts_by_diff`] speaks for the apply. The pin's closure
/// classification uses it: a preset-only re-point with an identical
/// body moves no attempt.
pub(super) fn bodies_differ(from: &ProcessInstruction, to: &ProcessInstruction) -> bool {
    from.cmd != to.cmd
        || from.cwd != to.cwd
        || from.args != to.args
        || from.env != to.env
        || from.secrets != to.secrets
}

/// The batch sweep's claims: the kicked receipt (`kicked`, catalog
/// order), the claimed corpse rites, and the flipped holds (their
/// names — the cascades run in the holds' own watchdogs; the streamed
/// face settles on their state watches).
#[derive(Default)]
pub struct BatchClaims {
    pub kicked: Vec<ProcessName>,
}
