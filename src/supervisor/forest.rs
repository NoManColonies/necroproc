//! The pin/dependency forest (§6): the selection phase's closure planning
//! and the spawn phase's gate wait. Pure planning here — the catalog goes
//! in, a validated plan comes out (topological order + per-node
//! instructions) — plus the async gate that holds a claimed node in
//! `Summoning` until its direct deps all report `Alive`. The orchestration
//! that executes a plan is the grimoire's (phase 10); this module is
//! mechanics only.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use tokio::sync::watch;

use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::forest::CycleSnafu;
use crate::error::forest::ForestError;
use crate::error::forest::MissingDepSnafu;
use crate::error::forest::UnknownPresetSnafu;
use crate::error::forest::UnknownSnafu;

/// How long a spawn gate waits for its deps to reach `Alive` before the
/// action fails (§6: "Gate timeout → start fails"). The write endpoints
/// pass this; unit tests pass tighter windows.
pub const GATE_TIMEOUT: Duration = Duration::from_secs(30);

/// Gate poll cadence — same family as the watcher's death poll; latency
/// is invisible at supervisor timescales.
const GATE_POLL: Duration = Duration::from_millis(50);

/// Why a gate ended without opening. `Never` carries the blocking state —
/// a dep that is `Crashed`/`Dying`/`Banished` cannot become `Alive`
/// without user action (§8: no auto-recovery), so waiting out the window
/// would be theater.
#[derive(Debug, PartialEq, Eq)]
pub enum GateBlock {
    Timeout,
    Never { state: State },
}

/// The selection phase's result (§6, phase one): the pin's transitive
/// closure over presets, resolved BEFORE anything spawns. `order` is
/// topological (deps before dependents — the spawn phase's execution
/// order); `instructions` is what each node will run. The executor
/// populates every closure selection watch from this plan up front (§6:
/// clients see what each node will run while all are still `Idle`) and
/// tracks which of those writes actually changed a watch for rollback.
pub struct Plan {
    pub order: Vec<ProcessName>,
    pub instructions: HashMap<ProcessName, ProcessInstruction>,
}

/// Compute the closure plan. Pure over the catalog — it only reads
/// selections and presets (no claims, no spawning), so the whole
/// validation surface unit-tests without a runtime. Validation errors
/// (unknown name/preset, missing dep, cycles — with the full chain) fire
/// here, before the spawn phase begins.
pub fn plan_closure(
    catalog: &HashMap<ProcessName, Arc<ProcessMetadata>>,
    root: &ProcessName,
    choice: Option<&PresetName>,
) -> Result<Plan, ForestError> {
    let root_meta = catalog
        .get(root)
        .ok_or_else(|| UnknownSnafu { name: root.clone() }.build())?;
    let root_instruction = match choice {
        Some(preset) => root_meta
            .presets
            .get(preset)
            .ok_or_else(|| {
                UnknownPresetSnafu {
                    name: root.clone(),
                    preset: preset.clone(),
                }
                .build()
            })?
            .clone(),
        None => root_meta
            .presets
            .get(&root_meta.default_pin_preset)
            .expect("the default-pin preset always exists (normalize guarantees)")
            .clone(),
    };

    let mut walk = Walk {
        catalog,
        instructions: HashMap::new(),
        stack: Vec::new(),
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
    /// The DFS path — cycle detection with the chain for the message.
    stack: Vec<ProcessName>,
    /// Post-order accumulation: deps land before their dependents.
    order: Vec<ProcessName>,
}

impl<'a> Walk<'a> {
    fn visit(
        &mut self,
        node: &ProcessName,
        instruction: ProcessInstruction,
    ) -> Result<(), ForestError> {
        if self.stack.contains(node) {
            // Cycle: the chain is the DFS path from the revisited node
            // through to the revisit — `A → B → C → A`.
            let mut chain: Vec<String> = self
                .stack
                .iter()
                .skip_while(|seen| *seen != node)
                .map(|name| name.to_string())
                .collect();
            chain.push(node.to_string());
            return CycleSnafu { chain }.fail();
        }
        if self.instructions.contains_key(node) {
            return Ok(()); // shared dep already resolved (DAG fan-in)
        }

        self.stack.push(node.clone());
        self.instructions.insert(node.clone(), instruction.clone());

        for dep in &instruction.depends_on {
            let dep_meta = self.catalog.get(dep).ok_or_else(|| {
                MissingDepSnafu {
                    node: node.clone(),
                    dep: dep.clone(),
                }
                .build()
            })?;
            // Reuse rules (§6): a materialized dep keeps its ACTIVE
            // selection — exactly the edges it was raised with; an
            // unselected one resolves its default dependency preset.
            let dep_instruction = match dep_meta.selection.borrow().clone() {
                Some(active) => active,
                None => dep_meta
                    .presets
                    .get(&dep_meta.default_dep_preset)
                    .expect("the default-dep preset always exists (normalize guarantees)")
                    .clone(),
            };
            self.visit(dep, dep_instruction)?;
        }

        self.stack.pop();
        self.order.push(node.clone());
        Ok(())
    }
}

/// Hold the gate until every receiver reports `Alive` (§6: the spawn
/// phase's healthcheck is the state being Alive). A dep in
/// `Crashed`/`Dying`/`Banished` can never open the gate on its own — the
/// wait ends NOW with [`GateBlock::Never`] instead of burning the window;
/// otherwise the deadline bounds the wait ([`GateBlock::Timeout`]).
pub async fn await_gates(
    receivers: Vec<watch::Receiver<State>>,
    timeout: Duration,
) -> Result<(), GateBlock> {
    let deadline = Instant::now() + timeout;
    let mut pending = receivers;
    loop {
        pending = pending
            .into_iter()
            .filter_map(|mut rx| {
                if matches!(*rx.borrow_and_update(), State::Alive) {
                    None
                } else {
                    Some(rx)
                }
            })
            .collect();
        if let Some(blocked) = pending.iter().find(|rx| {
            matches!(
                *rx.borrow(),
                State::Crashed(_) | State::Dying | State::Banished
            )
        }) {
            return Err(GateBlock::Never {
                state: *blocked.borrow(),
            });
        }
        if pending.is_empty() {
            return Ok(());
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(GateBlock::Timeout);
        }
        tokio::time::sleep(GATE_POLL.min(deadline - now)).await;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::num::NonZeroU16;
    use std::sync::Arc;
    use std::time::Duration;

    use super::await_gates;
    use super::plan_closure;
    use crate::entity::CrashReason;
    use crate::entity::EnvLayers;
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
            cmd: "/usr/bin/true".to_string(),
            args: Vec::new(),
            cwd: None,
            env: EnvLayers {
                process_env_file: None,
                process_env: Default::default(),
                preset_env_file: None,
                preset_env: Default::default(),
            },
            depends_on: depends_on
                .iter()
                .map(|name| ProcessName::new(*name))
                .collect(),
            stop_timeout: Duration::from_secs(5),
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
                    presets,
                    PresetName::new("default"),
                    PresetName::new("default"),
                    NonZeroU16::new(24).unwrap(),
                    NonZeroU16::new(80).unwrap(),
                    1000,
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
        let postgres = Arc::get_mut(
            cat.get_mut(&ProcessName::new("postgres"))
                .expect("in catalog"),
        )
        .expect("the catalog holds the only ref");
        postgres.presets.insert(
            PresetName::new("tuned"),
            instruction("postgres", "tuned", &[]),
        );
        postgres
            .selection
            .send_replace(Some(instruction("postgres", "tuned", &[])));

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
    fn a_cycle_fails_with_the_full_chain() {
        let cat = catalog(&[("a", &["c"]), ("b", &["a"]), ("c", &["b"])]);
        let err = match plan_closure(&cat, &ProcessName::new("a"), None) {
            Err(err) => err,
            Ok(_) => panic!("a cycle must fail the walk"),
        };
        match err {
            ForestError::Cycle { chain, .. } => {
                assert_eq!(chain, ["a", "c", "b", "a"], "the full loop: {chain:?}");
            }
            other => panic!("expected a cycle, got: {other:?}"),
        }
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

    /// Gate-wait fixtures: real watch channels.
    fn gate_fixture(
        count: usize,
    ) -> (
        Vec<tokio::sync::watch::Receiver<State>>,
        Vec<tokio::sync::watch::Sender<State>>,
    ) {
        let mut senders = Vec::new();
        let mut receivers = Vec::new();
        for _ in 0..count {
            let (tx, rx) = tokio::sync::watch::channel(State::Idle);
            senders.push(tx);
            receivers.push(rx);
        }
        (receivers, senders)
    }

    #[tokio::test]
    async fn the_gate_opens_when_every_dep_is_alive() {
        let (receivers, senders) = gate_fixture(2);
        let waiter = tokio::spawn(await_gates(receivers, Duration::from_secs(3)));
        for tx in &senders {
            tx.send_replace(State::Alive);
        }
        waiter.await.expect("task").expect("the gate opens");
    }

    #[tokio::test]
    async fn the_gate_aborts_fast_on_a_dep_that_can_never_open() {
        // The second dep dies while the first is still Idle: the wait must
        // end NOW with the blocking state — not at the deadline.
        let (receivers, senders) = gate_fixture(2);
        senders[1].send_replace(State::Crashed(CrashReason::Exited(Some(1))));
        let started = std::time::Instant::now();
        let err = await_gates(receivers, Duration::from_secs(10))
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
    async fn the_gate_times_out_when_deps_stay_unready() {
        let (receivers, _) = gate_fixture(1);
        let err = await_gates(receivers, Duration::from_millis(80))
            .await
            .expect_err("an Idle dep never opens the gate");
        assert!(matches!(err, super::GateBlock::Timeout), "{err:?}");
    }
}
