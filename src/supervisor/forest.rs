//! The pin/dependency forest (docs/architecture.md): the selection
//! phase's closure planning
//! and the spawn phase's gate wait. Pure planning here — the catalog goes
//! in, a validated plan comes out (topological order + per-node
//! instructions) — plus the async gate that holds a claimed node in
//! `Summoning` until its direct deps all report `Alive`. The orchestration
//! that executes a plan is the grimoire's; this module is
//! mechanics only.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use tokio::sync::watch;

use crate::entity::Health;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::forest::ForestError;
use crate::error::forest::MissingDepSnafu;
use crate::error::forest::UnknownPresetSnafu;
use crate::error::forest::UnknownSnafu;

/// How long a spawn gate waits for its deps to reach `Alive` before the
/// action fails ("gate timeout → start fails"). The write endpoints
/// pass this; unit tests pass tighter windows.
pub const GATE_TIMEOUT: Duration = Duration::from_secs(30);

/// Gate poll cadence — same family as the watcher's death poll; latency
/// is invisible at supervisor timescales.
const GATE_POLL: Duration = Duration::from_millis(50);

/// Why a gate ended without opening. `Never` carries the blocking state —
/// a dep that is `Crashed`/`Dying`/`Banished` cannot become ready
/// without user action (no auto-recovery), so waiting out the window
/// would be theater. `Timeout` carries the still-pending checks'
/// phrases (a dep that reached `Alive` but whose readiness check has
/// not passed — "postgres: waiting for log line '…'"); empty when the
/// blockers never reached `Alive` at all (the old sentence's story).
#[derive(Debug, PartialEq, Eq)]
pub enum GateBlock {
    Timeout { pending: Vec<String> },
    Never { state: State },
}

/// One dependency a gate waits on: the state is the precondition
/// (`Alive`), the health the predicate (the dep's readiness check —
/// [`Health::None`] when the dep declares no check, and that dep
/// passes on `Alive` alone), `waiting_for` names the pending check
/// for the timeout's refusal, and `cyclic` carries the catalog's
/// union-graph cyclic mark (ONLY a cyclic dep reading `Summoning`
/// skips the gate to break raise deadlocks).
pub struct GateDep {
    pub waiting_for: String,
    pub state: watch::Receiver<State>,
    pub health: watch::Receiver<Health>,
    pub cyclic: bool,
}

/// The selection phase's result: the pin's transitive
/// closure over presets, resolved BEFORE anything spawns. `order` is
/// topological (deps before dependents) — the POPULATE phase's
/// iteration order (selections, truth capture, rollback targets); the
/// drive's spawn phase itself rises BREADTH-PARALLEL, each node the
/// moment its own direct deps open their gate. `instructions` is what
/// each node will run. The executor
/// populates every closure selection watch from this plan up front (
/// clients see what each node will run while all are still `Idle`) and
/// tracks which of those writes actually changed a watch for rollback.
pub struct Plan {
    pub order: Vec<ProcessName>,
    pub instructions: HashMap<ProcessName, ProcessInstruction>,
}

/// Compute the closure plan. Pure over the catalog — it only reads
/// selections and presets (no claims, no spawning), so the whole
/// validation surface unit-tests without a runtime. Validation errors
/// (unknown name/preset, missing dep) fire here, before the spawn phase
/// begins. Cycles are TOLERATED: back-edges still join the closure and
/// plan (every member spawns and registers its edge); only the DFS
/// descent stops.
pub fn plan_closure(
    catalog: &HashMap<ProcessName, Arc<ProcessMetadata>>,
    root: &ProcessName,
    choice: Option<&PresetName>,
) -> Result<Plan, ForestError> {
    let root_meta = catalog
        .get(root)
        .ok_or_else(|| UnknownSnafu { name: root.clone() }.build())?;
    let root_instruction = match choice {
        Some(preset) => root_meta.preset(preset).ok_or_else(|| {
            UnknownPresetSnafu {
                name: root.clone(),
                preset: preset.clone(),
            }
            .build()
        })?,
        None => root_meta.default_pin(),
    };

    let mut walk = Walk {
        catalog,
        instructions: HashMap::new(),
        order: Vec::new(),
    };
    walk.visit(root, root_instruction)?;
    Ok(Plan {
        order: walk.order,
        instructions: walk.instructions,
    })
}

struct Walk<'a> {
    catalog: &'a HashMap<ProcessName, Arc<ProcessMetadata>>,
    instructions: HashMap<ProcessName, ProcessInstruction>,
    /// Post-order accumulation: deps land before their dependents.
    order: Vec<ProcessName>,
}

impl<'a> Walk<'a> {
    fn visit(
        &mut self,
        node: &ProcessName,
        instruction: ProcessInstruction,
    ) -> Result<(), ForestError> {
        // Visited guard: absorbs BOTH DAG fan-in AND cyclic back-edges
        // (including self-deps) — the node already sits in the plan, so
        // only the descent stops.
        if self.instructions.contains_key(node) {
            return Ok(());
        }

        self.instructions.insert(node.clone(), instruction.clone());

        for dep in &instruction.depends_on {
            let dep_meta = self.catalog.get(dep).ok_or_else(|| {
                MissingDepSnafu {
                    node: node.clone(),
                    dep: dep.clone(),
                }
                .build()
            })?;
            // Reuse rules: a materialized dep keeps its ACTIVE
            // selection — exactly the edges it was raised with; an
            // unselected one resolves its default dependency preset.
            let dep_instruction = match dep_meta.selection.borrow().clone() {
                Some(active) => active,
                None => dep_meta.default_dep(),
            };
            self.visit(dep, dep_instruction)?;
        }

        self.order.push(node.clone());
        Ok(())
    }
}

/// Hold the gate until every dep is READY: `Alive` is the
/// precondition, the dep's readiness check the predicate — a
/// check-less dep (`Health::None`) passes on `Alive` alone, byte-for-byte
/// yesterday's gate; a checked dep passes only once its attempt's
/// health latched [`Health::Healthy`]. A cyclic dep reading
/// `State::Summoning` is dropped from pending so mutual raises break
/// deadlocks; every other state — and every non-cyclic dep in
/// `Summoning` — keeps today's rule untouched. A dep in
/// `Crashed`/`DepsFailed`/`Dying`/`Banished` can never open the gate on
/// its own — the
/// wait ends NOW with [`GateBlock::Never`] instead of burning the window;
/// otherwise the deadline bounds the wait ([`GateBlock::Timeout`],
/// naming the pending checks).
pub async fn await_gates(deps: Vec<GateDep>, timeout: Duration) -> Result<(), GateBlock> {
    let deadline = Instant::now() + timeout;
    let mut pending = deps;
    loop {
        pending = pending
            .into_iter()
            .filter_map(|mut dep| {
                let state = dep.state.borrow_and_update().clone();
                let alive = matches!(state, State::Alive);
                let ready = matches!(
                    *dep.health.borrow_and_update(),
                    Health::None | Health::Healthy
                );
                // THE DEADLOCK BREAKER: a cyclic dep reading `Summoning`
                // drops from pending so the gate proceeds. Every other
                // state — and any non-cyclic dep in `Summoning` — stays
                // under today's rule untouched.
                if dep.cyclic && matches!(state, State::Summoning) {
                    return None;
                }
                // Keep the dep while it has NOT passed: `Alive` is the
                // precondition, the check the predicate — a check-less
                // dep (`None`) passes on `Alive` alone.
                (!(alive && ready)).then_some(dep)
            })
            .collect();
        if let Some(blocked) = pending.iter().find(|dep| {
            matches!(
                *dep.state.borrow(),
                // `DepsFailed` is terminal like a corpse: the node needs
                // user action (the retry verb) before it can ever be
                // ready — waiting out the window would be theater.
                State::Crashed(_) | State::DepsFailed | State::Dying | State::Banished
            )
        }) {
            return Err(GateBlock::Never {
                state: blocked.state.borrow().clone(),
            });
        }
        if pending.is_empty() {
            return Ok(());
        }
        let now = Instant::now();
        if now >= deadline {
            // The refusal names the pending checks: deps that reached
            // `Alive` and are still proving themselves. Deps stuck
            // pre-`Alive` have no check phrase to name — the caller
            // falls back to the old sentence for them.
            let pending_checks = pending
                .iter()
                .filter(|dep| matches!(*dep.health.borrow(), Health::Pending))
                .map(|dep| dep.waiting_for.clone())
                .collect::<Vec<_>>();
            return Err(GateBlock::Timeout {
                pending: pending_checks,
            });
        }
        tokio::time::sleep(GATE_POLL.min(deadline - now)).await;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::num::NonZeroU16;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use super::await_gates;
    use super::plan_closure;
    use crate::entity::CrashReason;
    use crate::entity::EnvLayers;
    use crate::entity::Health;
    use crate::entity::PresetName;
    use crate::entity::ProcessInstruction;
    use crate::entity::ProcessMetadata;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::error::forest::ForestError;

    fn instruction(process: &str, preset: &str, depends_on: &[&str]) -> ProcessInstruction {
        ProcessInstruction {
            process: ProcessName::new(process),
            preset: PresetName::new(preset),
            implicit_default: true,
            summary: None,
            description: None,
            cmd: "/usr/bin/true".to_string(),
            args: Vec::new(),
            cwd: None,
            config_dir: PathBuf::new(),
            env: EnvLayers {
                process_env_files: Vec::new(),
                process_env: Default::default(),
                preset_env_files: Vec::new(),
                preset_env: Default::default(),
                process_env_whitelist: None,
                preset_env_whitelist: None,
                process_strip_env_prefixes: Vec::new(),
                preset_strip_env_prefixes: Vec::new(),
            },
            depends_on: depends_on
                .iter()
                .map(|name| ProcessName::new(*name))
                .collect(),
            deferred: false,
            stop_timeout: Duration::from_secs(5),
            conflict_with: Vec::new(),
            clear_on_start: false,
            preserve_scrollback: false,
            snapshot_file: None,
            pre_spawn: Vec::new(),
            postmortem: Vec::new(),
            before_init: Vec::new(),
            post_cleanup: Vec::new(),
            on_restart: Vec::new(),
            on_healthy: Vec::new(),
            secrets: Vec::new(),
            check: None,
            watches: crate::entity::WatchLayers::default(),
        }
    }

    /// A catalog of single-"default"-preset processes.
    fn catalog(specs: &[(&str, &[&str])]) -> HashMap<ProcessName, Arc<ProcessMetadata>> {
        let mut map = HashMap::new();
        for (name, deps) in specs {
            let mut presets = HashMap::new();
            presets.insert(
                PresetName::new("default"),
                instruction(name, "default", deps),
            );
            map.insert(
                ProcessName::new(*name),
                Arc::new(ProcessMetadata::new(
                    &ProcessName::new(*name),
                    presets,
                    PresetName::new("default"),
                    PresetName::new("default"),
                    false,
                    NonZeroU16::new(24).unwrap(),
                    NonZeroU16::new(80).unwrap(),
                    crate::config::DEFAULT_SCROLLBACK_CAPACITY,
                )),
            );
        }
        map
    }

    #[test]
    fn the_closure_walks_deps_before_dependents() {
        // api → [postgres, redis]; postgres → []; redis → [postgres].
        let cat = catalog(&[
            ("postgres", &[]),
            ("redis", &["postgres"]),
            ("api", &["postgres", "redis"]),
        ]);
        let plan = plan_closure(&cat, &ProcessName::new("api"), None).expect("plan");

        let position = |name: &str| {
            plan.order
                .iter()
                .position(|n| n.as_str() == name)
                .expect("node in plan")
        };
        assert!(
            position("postgres") < position("redis") && position("redis") < position("api"),
            "topological order, deps first: {:?}",
            plan.order
        );
        assert_eq!(plan.order.len(), 3, "the whole closure");
        assert_eq!(
            plan.instructions[&ProcessName::new("api")].preset.as_str(),
            "default",
            "the root resolves its default pin preset"
        );
    }

    #[test]
    fn a_materialized_dep_keeps_its_active_edges() {
        let mut cat = catalog(&[("postgres", &[]), ("api", &["postgres"])]);
        // postgres is "materialized": an active selection whose preset
        // differs from what the default-dep resolution would pick.
        let mut presets = HashMap::new();
        presets.insert(
            PresetName::new("default"),
            instruction("postgres", "default", &[]),
        );
        presets.insert(
            PresetName::new("tuned"),
            instruction("postgres", "tuned", &[]),
        );
        let postgres = Arc::new(ProcessMetadata::new(
            &ProcessName::new("postgres"),
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            false,
            NonZeroU16::new(24).unwrap(),
            NonZeroU16::new(80).unwrap(),
            crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        ));
        postgres
            .selection
            .send_replace(Some(instruction("postgres", "tuned", &[])));
        cat.insert(ProcessName::new("postgres"), postgres);

        let plan = plan_closure(&cat, &ProcessName::new("api"), None).expect("plan");
        assert_eq!(
            plan.instructions[&ProcessName::new("postgres")]
                .preset
                .as_str(),
            "tuned",
            "the active selection wins over the default-dep resolution"
        );
    }

    #[test]
    fn a_cycle_plans_every_member_without_error() {
        let cat = catalog(&[("a", &["c"]), ("b", &["a"]), ("c", &["b"])]);
        let plan = plan_closure(&cat, &ProcessName::new("a"), None).expect("cycle plans cleanly");
        assert_eq!(plan.order.len(), 3, "every cycle member joins the plan");
        for name in ["a", "b", "c"] {
            let key = ProcessName::new(name);
            assert!(
                plan.order.contains(&key),
                "{name} in order: {:?}",
                plan.order
            );
            assert!(
                plan.instructions.contains_key(&key),
                "{name} in instructions"
            );
        }

        // Self-dep A → A tolerates cleanly too.
        let self_cat = catalog(&[("solo", &["solo"])]);
        let self_plan =
            plan_closure(&self_cat, &ProcessName::new("solo"), None).expect("self-dep plans");
        assert_eq!(self_plan.order, vec![ProcessName::new("solo")]);
    }

    #[test]
    fn a_missing_dep_fails_the_walk_before_anything_spawns() {
        let cat = catalog(&[("api", &["ghost"])]);
        let err = match plan_closure(&cat, &ProcessName::new("api"), None) {
            Err(err) => err,
            Ok(_) => panic!("a missing dep must fail the walk"),
        };
        assert!(
            matches!(err, ForestError::MissingDep { ref dep, .. } if dep.as_str() == "ghost"),
            "{err:?}"
        );
    }

    #[test]
    fn an_unknown_preset_is_a_selection_phase_error() {
        let cat = catalog(&[("api", &[])]);
        let err = match plan_closure(
            &cat,
            &ProcessName::new("api"),
            Some(&PresetName::new("nope")),
        ) {
            Err(err) => err,
            Ok(_) => panic!("an unknown preset must fail the walk"),
        };
        assert!(matches!(err, ForestError::UnknownPreset { .. }), "{err:?}");
    }

    /// Gate-wait fixtures: real watch channels. `checked` seeds a
    /// pending health beside each state (the checked dep's gate shape);
    /// the phrase rides the dep's name.
    fn gate_fixture(
        count: usize,
        checked: bool,
    ) -> (
        Vec<super::GateDep>,
        Vec<tokio::sync::watch::Sender<State>>,
        Vec<tokio::sync::watch::Sender<Health>>,
    ) {
        let mut states = Vec::new();
        let mut healths = Vec::new();
        let mut deps = Vec::new();
        for n in 0..count {
            let (state_tx, state_rx) = tokio::sync::watch::channel(State::Idle);
            let (health_tx, health_rx) = tokio::sync::watch::channel(if checked {
                Health::Pending
            } else {
                Health::None
            });
            states.push(state_tx);
            healths.push(health_tx);
            deps.push(super::GateDep {
                waiting_for: format!("dep{n}: waiting for log line 'the magic'"),
                state: state_rx,
                health: health_rx,
                cyclic: false,
            });
        }
        (deps, states, healths)
    }

    #[tokio::test]
    async fn the_gate_opens_when_every_dep_is_alive() {
        // The check-less law, byte-for-byte yesterday's gate: health
        // `None` passes on `Alive` alone.
        let (deps, senders, _) = gate_fixture(2, false);
        let waiter = tokio::spawn(await_gates(deps, Duration::from_secs(3)));
        for tx in &senders {
            tx.send_replace(State::Alive);
        }
        waiter.await.expect("task").expect("the gate opens");
    }

    #[tokio::test]
    async fn a_checked_dep_opens_only_when_its_check_latches() {
        // `Alive` is the precondition, the check the predicate: an
        // alive-but-pending dep holds the gate until the health latches.
        let (deps, senders, healths) = gate_fixture(1, true);
        let waiter = tokio::spawn(await_gates(deps, Duration::from_secs(3)));
        senders[0].send_replace(State::Alive);
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            !waiter.is_finished(),
            "alive but pending still holds the gate"
        );
        healths[0].send_replace(Health::Healthy);
        waiter
            .await
            .expect("task")
            .expect("the latch opened the gate");
    }

    #[tokio::test]
    async fn the_gate_aborts_fast_on_a_dep_that_can_never_open() {
        // The second dep dies while the first is still Idle: the wait must
        // end NOW with the blocking state — not at the deadline.
        let (deps, senders, _) = gate_fixture(2, false);
        senders[1].send_replace(State::Crashed(CrashReason::Exited(Some(1))));
        let started = std::time::Instant::now();
        let err = await_gates(deps, Duration::from_secs(10))
            .await
            .expect_err("a crashed dep blocks forever");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "the abort is immediate: {:?}",
            started.elapsed()
        );
        assert!(matches!(err, super::GateBlock::Never { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn a_healthcheck_failed_dep_aborts_the_gate_fast() {
        // The daemon's own verdict — a dep killed for a check that
        // never passed — is a corpse like any other: the gate ends NOW
        // with the blocking state, burning no window on theater.
        let (deps, senders, _) = gate_fixture(1, true);
        senders[0].send_replace(State::Crashed(
            crate::entity::CrashReason::HealthcheckFailed,
        ));
        let started = std::time::Instant::now();
        let err = await_gates(deps, Duration::from_secs(10))
            .await
            .expect_err("a healthcheck-failed dep blocks forever");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "the abort is immediate: {:?}",
            started.elapsed()
        );
        assert!(
            matches!(
                err,
                super::GateBlock::Never {
                    state: State::Crashed(crate::entity::CrashReason::HealthcheckFailed)
                }
            ),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn the_gate_times_out_when_deps_stay_unready() {
        let (deps, _, _) = gate_fixture(1, false);
        let err = await_gates(deps, Duration::from_millis(80))
            .await
            .expect_err("an Idle dep never opens the gate");
        // No dep ever reached `Alive`, so no check phrase applies —
        // the empty pending list is the caller's old-sentence signal.
        assert!(
            matches!(
                &err,
                super::GateBlock::Timeout { pending } if pending.is_empty()
            ),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn the_timeout_names_the_pending_checks() {
        // An alive dep whose check never passes burns the window, and
        // the refusal speaks its phrase — the operator's answer to
        // "what are we waiting for".
        let (deps, senders, _) = gate_fixture(1, true);
        senders[0].send_replace(State::Alive);
        let err = await_gates(deps, Duration::from_millis(80))
            .await
            .expect_err("a pending check never opens the gate");
        assert!(
            matches!(
                &err,
                super::GateBlock::Timeout { pending }
                    if pending == &vec!["dep0: waiting for log line 'the magic'".to_string()]
            ),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn a_cyclic_dep_in_summoning_skips_the_gate() {
        let (mut deps, senders, _) = gate_fixture(1, false);
        deps[0].cyclic = true;
        senders[0].send_replace(State::Summoning);
        await_gates(deps, Duration::from_secs(3))
            .await
            .expect("cyclic + Summoning drops from pending and opens");
    }

    #[tokio::test]
    async fn a_cyclic_dep_in_idle_still_waits() {
        let (mut deps, _, _) = gate_fixture(1, false);
        deps[0].cyclic = true;
        let err = await_gates(deps, Duration::from_millis(80))
            .await
            .expect_err("cyclic + Idle must still wait and time out");
        assert!(matches!(err, super::GateBlock::Timeout { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn a_cyclic_dep_that_crashed_still_aborts_with_never() {
        let (mut deps, senders, _) = gate_fixture(1, false);
        deps[0].cyclic = true;
        senders[0].send_replace(State::Crashed(CrashReason::Exited(Some(1))));
        let started = std::time::Instant::now();
        let err = await_gates(deps, Duration::from_secs(10))
            .await
            .expect_err("cyclic + Crashed must fail fast with Never");
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(matches!(err, super::GateBlock::Never { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn a_non_cyclic_dep_in_summoning_still_waits() {
        let (deps, senders, _) = gate_fixture(1, false);
        senders[0].send_replace(State::Summoning);
        let err = await_gates(deps, Duration::from_millis(80))
            .await
            .expect_err("non-cyclic + Summoning must still wait it out");
        assert!(matches!(err, super::GateBlock::Timeout { .. }), "{err:?}");
    }
}
