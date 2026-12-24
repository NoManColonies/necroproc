//! The pin/dependency forest: plan the selection closure before
//! anything spawns. The grimoire executes the plan; the watcher's
//! `walk_gate` waits for each node's direct dependencies.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::error::forest::ForestError;
use crate::error::forest::MissingDepSnafu;
use crate::error::forest::UnknownPresetSnafu;
use crate::error::forest::UnknownSnafu;

/// How long a spawn gate waits for its deps to become ready.
pub const GATE_TIMEOUT: Duration = Duration::from_secs(30);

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

/// A task contributes only edges. The plan contains processes exclusively.
pub(crate) fn plan_task(
    catalog: &HashMap<ProcessName, Arc<ProcessMetadata>>,
    task: &ProcessInstruction,
) -> Result<Plan, ForestError> {
    let mut walk = Walk {
        catalog,
        instructions: HashMap::new(),
        order: Vec::new(),
    };
    walk.visit_deps(task)?;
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
        self.visit_deps(&instruction)?;
        self.order.push(node.clone());
        Ok(())
    }

    fn visit_deps(&mut self, instruction: &ProcessInstruction) -> Result<(), ForestError> {
        for dep in &instruction.depends_on {
            let dep_meta = self.catalog.get(dep).ok_or_else(|| {
                MissingDepSnafu {
                    node: instruction.process.clone(),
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

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::num::NonZeroU16;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use super::plan_closure;
    use crate::entity::EnvLayers;
    use crate::entity::PresetName;
    use crate::entity::ProcessInstruction;
    use crate::entity::ProcessMetadata;
    use crate::entity::ProcessName;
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
            seals: Vec::new(),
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
}
