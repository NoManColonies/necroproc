//! Validation + normalization: the DTO conversion IS the
//! validation. [`normalize`] turns a parsed [`Loaded`] into a validated
//! [`ResolvedConfig`] — one [`ProcessInstruction`] per (process, preset),
//! preset defaults resolved (explicit or first-in-declaration-order),
//! paths anchored absolute, env_files existence-checked at load (fail fast
//! on typos).
//!
//! Cycle rejection: the EXACT check runs over the resolved closure at
//! pin time (`forest.rs`); here a sanity pass runs over the
//! default-resolution graph — each process's edges are the union of its
//! `default_pin_preset` and `default_dep_preset` `depends_on`.
//!
//! Structure: pure helpers, values in → values out; the
//! only disk access is the env_file check, at the [`normalize`] edge.

mod steps;

pub(crate) use steps::resolve_path;

use steps::check_cycles;
use steps::check_dependencies;
use steps::check_unique_names;
use steps::normalize_process;

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

use super::Loaded;
use super::Server;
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
    /// Flat daemon settings, passed through — envy env-var layering and the
    /// socket's tilde expansion happen at boot.
    pub server: Option<Server>,
    /// One entry per declared process, keyed by name (unique — checked).
    pub processes: BTreeMap<ProcessName, ResolvedProcess>,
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
    /// The full catalog: one instruction per declared preset (TUI dropdown,
    /// preset swap).
    pub presets: BTreeMap<PresetName, ProcessInstruction>,
}

/// Validate + map a parsed config: unique names, preset references valid,
/// dependency targets exist, cycle sanity over the default-resolution graph
/// Every failure names the offending process; cycles name the chain.
pub fn normalize(loaded: Loaded, home: &Path) -> Result<ResolvedConfig, ConfigError> {
    let Loaded { config, dir } = loaded;
    check_unique_names(&config.processes)?;

    let mut processes = BTreeMap::new();
    for process in &config.processes {
        let normalized = normalize_process(process, &dir, home)?;
        processes.insert(ProcessName::new(process.name.clone()), normalized);
    }

    check_dependencies(&processes)?;
    check_cycles(&processes)?;

    Ok(ResolvedConfig {
        server: config.server,
        processes,
    })
}
