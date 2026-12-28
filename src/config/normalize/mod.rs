//! Validation + normalization: the DTO conversion IS the
//! validation. [`normalize`] turns a parsed [`Loaded`] into a validated
//! [`ResolvedConfig`] — one [`ProcessInstruction`] per (process, preset),
//! preset defaults resolved (explicit or first-in-declaration-order),
//! paths anchored absolute, env_files existence-checked at load (fail fast
//! on typos).
//!
//! Cyclic dependencies are ALLOWED: unknown targets still
//! refuse at load, and the daemon marks in-cycle edges on the union graph
//! ([`cyclic_marks`]) so gates break deadlocks and ownership stays a forest.
//!
//! Structure: pure helpers, values in → values out; the
//! only disk access is the env_files check, at the [`normalize`] edge.

mod steps;

pub(crate) use steps::cyclic_marks;
#[cfg(test)]
use steps::cyclic_marks_from_edges;
pub(crate) use steps::expand_tilde;
pub(crate) use steps::normalize_lexical;
pub(crate) use steps::resolve_path;

use steps::check_categories;
use steps::check_deferred_cycles;
use steps::check_dependencies;
use steps::normalize_process;

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use serde::Serialize;

use super::Loaded;
use super::Server;
use crate::entity::CategoryName;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessName;
use crate::error::config::ConfigError;

#[cfg(test)]
mod tests;

/// The validated, normalized grimoire: what the daemon registers
/// and the supervisor serves. Raw config DTOs never cross this line (the
/// DTO rule: they exist for human friendliness only).
#[derive(Debug, Serialize)]
pub struct ResolvedConfig {
    /// Request spelling is independent of the sealed execution instructions.
    #[serde(skip)]
    pub naming: super::workspace::Naming,
    /// Client discovery metadata, independent of execution seals.
    #[serde(skip)]
    pub workspaces: Vec<crate::wire::WorkspaceSummary>,
    /// Flat daemon settings, passed through — envy env-var layering and the
    /// socket's tilde expansion happen at boot.
    pub server: Option<Server>,
    /// The merged category registry: the per-file registries unioned
    /// in walk order, first declaration keeping its seat (categories
    /// are labels — duplicates ignored, never refused). Metadata only:
    /// the supervisor never reads it, the client never sees it.
    pub categories: Vec<CategoryName>,
    /// One entry per declared process, keyed by name (unique — checked).
    pub processes: BTreeMap<ProcessName, ResolvedProcess>,
    pub tasks: BTreeMap<ProcessName, ProcessInstruction>,
    /// Declaration order for describe. Presentation alone must not change a seal.
    #[serde(skip)]
    pub(crate) task_order: Vec<ProcessName>,
    pub(crate) task_parameters: BTreeMap<ProcessName, Vec<super::task::Parameter>>,
    /// Tree filters use these labels independently of process membership.
    pub task_categories: BTreeMap<ProcessName, Vec<CategoryName>>,
}

/// One process's resolved node: defaults plus the full preset catalog (
/// `presets: HashMap` shape, ordered by name here — declaration order's only
/// remaining effect is the first-in-list default, resolved below).
#[derive(Debug, Serialize)]
pub struct ResolvedProcess {
    /// Preset used when this process is pinned as a root.
    pub default_pin_preset: PresetName,
    /// Preset used when this process is spawned as a dependency.
    pub default_dep_preset: PresetName,
    /// Whether this process IS an implicit-default process: declared
    /// with no explicit `presets`, so the launcher shorthand formed the
    /// synthesized `default` preset. The describe surface's gate —
    /// its top-level facts speak the implicit preset's own, and its
    /// wire `presets` vec stays empty (the facts already spoke at top
    /// level). The PRESET NAME never decides this: an explicit preset
    /// named `default` is a legal declaration and must not fool the
    /// gate — only the absence of explicit presets does.
    pub implicit_default: bool,
    /// The categories this process belongs to, declaration order —
    /// each verified against the process's OWN file's registry (the
    /// usage law). Metadata only.
    pub categories: Vec<CategoryName>,
    /// The full catalog: one instruction per declared preset (TUI dropdown,
    /// preset swap).
    pub presets: BTreeMap<PresetName, ProcessInstruction>,
}

/// Validate + map a parsed config: the composition's unique names are
/// the composer's guarantee, preset references valid, dependency
/// targets exist. Cyclic dependencies are allowed (marked by the
/// daemon on the union graph). Every failure names the offending process.
pub fn normalize(loaded: Loaded, home: &Path) -> Result<ResolvedConfig, ConfigError> {
    let Loaded {
        config,
        dir,
        composition,
        ..
    } = loaded;
    // THE SERVER LAYER'S GATE (122): the root section's `$`-free env
    // file entries are read HERE — a missing required entry or a
    // malformed one fails the load, an absent optional one passes.
    // The load still carries the RAW list; the walks re-read fresh.
    // A dynamic workspace already walked every entry during composition.
    // Avoid validating a different read from the one behind its anchor.
    if let Some(server) = &config.server
        && composition.dynamic.is_empty()
    {
        steps::gate_server_env_files(&server.env_files, &dir, home)?;
    }
    let mut processes = BTreeMap::new();
    for process in &config.processes {
        let name = ProcessName::new(process.name.clone());
        // Anchoring follows the declaration: the composer records the
        // directory each file's processes and tasks resolve against —
        // its workspace `cwd` where one is set, else the file's own
        // directory; the root's `dir` stays the `[server]` anchor. A
        // process the composition does not track (a hand-built config)
        // anchors at the root.
        let anchor: PathBuf = composition
            .files
            .get(&name)
            .and_then(|file| composition.anchors.get(file))
            .cloned()
            .unwrap_or_else(|| dir.clone());
        let normalized = normalize_process(process, &anchor, home, "pre_spawn")?;
        processes.insert(name, normalized);
    }

    let mut tasks = BTreeMap::new();
    let mut task_order = Vec::with_capacity(config.tasks.len());
    let mut task_categories = BTreeMap::new();
    let mut task_parameters = BTreeMap::new();
    for task in config.tasks {
        let parameters = super::task::validate_parameters(&task)?;
        let process = task.into_process();
        let name = ProcessName::new(process.name.clone());
        let anchor = composition
            .files
            .get(&name)
            .and_then(|file| composition.anchors.get(file))
            .unwrap_or(&dir);
        let node = normalize_process(&process, anchor, home, "before_init")?;
        check_categories(std::slice::from_ref(&process), &composition)?;
        task_categories.insert(name.clone(), node.categories);
        task_order.push(name.clone());
        task_parameters.insert(name.clone(), parameters);
        tasks.insert(
            name,
            node.presets
                .into_values()
                .next()
                .expect("one shorthand instruction"),
        );
    }
    let bodies = processes
        .values()
        .flat_map(|p| p.presets.values())
        .chain(tasks.values());
    check_dependencies(&processes, bodies)?;
    check_categories(&config.processes, &composition)?;
    check_deferred_cycles(&processes)?;
    conflicts::validate(&processes)?;

    Ok(ResolvedConfig {
        workspaces: composition.directories.into_iter().collect(),
        naming: super::workspace::Naming {
            root_workspace: Some(
                config
                    .workspace
                    .map_or_else(|| "default".into(), |ws| ws.name),
            ),
            workspace_required: composition.workspace_required,
        },
        server: config.server,
        categories: composition.category_registry,
        tasks,
        task_order,
        task_categories,
        task_parameters,
        processes,
    })
}

mod conflicts;
