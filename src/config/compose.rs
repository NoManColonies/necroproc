//! The config composer: one root file, plus whatever it declares under
//! `includes:`, recursively — the ONE pipeline every loader speaks (the
//! boot, `config verify`, the summon pre-flight, the ledger's observes).
//!
//! The rulings the walk obeys:
//!
//! - **Anchoring is per declaring file** — each file's `includes`
//!   paths resolve against THAT file's own directory (a nested file's
//!   relative includes anchor to the nested file, never the root).
//!   `~` expands (every other path field's law); a path with `$`
//!   refuses (includes are literal, no env expansion).
//! - **The workspace base belongs to processes and tasks alone** — a
//!   file's `workspace.cwd` (its own or the root's) is the anchor of
//!   every relative path inside its `processes` and `tasks`, applied
//!   after `$VAR` expansion. `includes`, `server`, `ui` and
//!   `integration` keep the file's own directory.
//! - **Include-once** — a visited set of canonicalized absolute paths;
//!   a target already composed is skipped, so cycles break free
//!   silently. Read-before-canonicalize: a missing include is a read
//!   error naming includer and included.
//! - **`server`/`ui`/`integration` are root-only** — an included file declaring
//!   either refuses, the file named (a socket hidden in an include
//!   would make the daemon invisible to the client's discovery peek,
//!   which reads only the root file).
//! - **Duplicates refuse at the map's birthplace** — a repeated
//!   process or task name within a workspace, or a repeated preset
//!   name within its process names the PRIOR declaring file. Presets
//!   are per-process, per-file vocabulary — no cross-file preset
//!   import.
//! - **Categories are per-file vocabulary, merged silently** — each
//!   file's `categories:` list is that file's registry (declaration
//!   order); the composition unions the registries in walk order, a
//!   repeated category IGNORED (the first declaration keeps its seat
//!   — categories are labels: twice declared is once declared). A
//!   process's `categories:` memberships may only name entries in the
//!   process's OWN file's registry — no cross-import, not even
//!   through `includes` (the usage law's check lives in
//!   [`super::normalize`], where the refusal speaks).
//!
//! The walk also collects the composition's facts for the consumers
//! downstream: process name → declaring file, category registries, and the
//! composed file list with its bytes (the ledger's composite digest,
//! the watcher's watch set).

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashSet;
use std::path::Path;
use std::path::PathBuf;

use snafu::prelude::*;

use crate::entity::CategoryName;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::error::config::ConfigError;
use crate::error::config::DuplicatePresetSnafu;
use crate::error::config::DuplicateProcessSnafu;
use crate::error::config::IncludeReadSnafu;
use crate::error::config::IncludeVarSnafu;
use crate::error::config::ParseSnafu;
use crate::error::config::RootOnlySectionSnafu;
use crate::util::paths;

use super::Config;
use super::Integration;
use super::Process;
use super::Ui;
use super::config_anchor;
use super::deprecate;
use super::deprecate::Deprecation;
use super::normalize::expand_tilde;

mod bases;

/// Source files, workspace policy and categories for the composed catalog.
#[derive(Debug, Default)]
pub struct Composition {
    /// Process name → declaring file (absolute; canonical where the
    /// file resolves, lexical otherwise).
    pub(crate) files: BTreeMap<ProcessName, PathBuf>,
    pub(crate) workspace_required: bool,
    pub(crate) directories: BTreeSet<crate::wire::WorkspaceSummary>,
    /// File → the anchor of its processes' and tasks' relative paths:
    /// the effective `workspace.cwd` where one is set, else the file's
    /// own directory. `includes` and the root-only sections never read it.
    pub(crate) anchors: BTreeMap<PathBuf, PathBuf>,
    pub(super) dynamic: BTreeSet<PathBuf>,
    /// File → that file's own category registry, declaration order,
    /// in-file duplicates already dropped (first seat). The usage
    /// law's lookup: a process may only name entries in its OWN
    /// file's list.
    pub(crate) categories: BTreeMap<PathBuf, Vec<CategoryName>>,
    /// The MERGED registry: the per-file lists unioned in walk order,
    /// first declaration keeping its seat. The grimoire's registry —
    /// what bulk actions enumerate.
    pub(crate) category_registry: Vec<CategoryName>,
    /// The composed set in walk order: (absolute path, text) — the
    /// digest's body and the watch set's source.
    pub(crate) composed: Vec<(PathBuf, String)>,
}

impl Composition {
    /// The composed files' canonical paths, in walk order.
    pub(crate) fn paths(&self) -> Vec<PathBuf> {
        self.composed.iter().map(|(path, _)| path.clone()).collect()
    }

    /// The composite digest's body, in the ledger's vocabulary.
    pub(crate) fn composed_bytes(&self) -> Vec<(PathBuf, Vec<u8>)> {
        self.composed
            .iter()
            .map(|(path, text)| {
                let mut bytes = text.as_bytes().to_vec();
                // NUL cannot occur in YAML. Bind each dynamic anchor to
                // its own file, including includes without a scope row.
                if self.dynamic.contains(path) {
                    bytes.push(0);
                    bytes.extend(self.anchors[path].as_os_str().as_encoded_bytes());
                }
                (path.clone(), bytes)
            })
            .collect()
    }
}

/// A parsed config plus the facts of its composition — the anchor
/// every root-relative path resolves against (`dir`, the `[server]`
/// anchor, unchanged from the single-file shape) and the composition
/// the normalizer and hot reload read.
#[derive(Debug)]
pub struct Loaded {
    pub config: Config,
    pub dir: PathBuf,
    pub composition: Composition,
    /// The deprecation registry's sightings: one per deprecated key
    /// found in any composed file's text, addressed in the config's
    /// vocabulary. Consumers choose their surface (the daemon's boot
    /// warns; `config verify` renders; the ledger's parses ignore) —
    /// the collection never refuses.
    pub deprecations: Vec<Deprecation>,
}

/// Parse config TEXT into the raw DTO, composing whatever the file
/// declares under `includes:` — as written, with no normalization:
/// tilde expansion, env-file anchoring, and preset defaults all happen
/// in [`super::normalize`]. The shared pipeline: the boot's [`load`]
/// and the config ledger's pending parses speak it, so a pending
/// config is exactly as trustworthy as a booted one. The include
/// files are read from disk (the text given here is the ROOT's only).
pub fn parse_loaded(text: &str, path: &Path) -> Result<Loaded, ConfigError> {
    parse_seeded(text, path, &[])
}

fn parse_seeded(text: &str, path: &Path, seeds: &[PathBuf]) -> Result<Loaded, ConfigError> {
    // Lexical absolutization (no fs access): the dir must exist — we just
    // read a file in it.
    let dir = config_anchor(path)?;
    let mut walker = Walker {
        bases: bases::Bases::new(&dir, seeds),
        ..Walker::default()
    };
    let config = walker.walk_root(path, text)?;
    let deprecations = std::mem::take(&mut walker.deprecations);
    Ok(Loaded {
        config,
        dir,
        composition: walker.finish(),
        deprecations,
    })
}

/// Read and parse a config file into the raw DTO, composing its
/// `includes:` from disk — as written, with no normalization.
pub fn load(path: &Path) -> Result<Loaded, ConfigError> {
    load_seeded(path, &[])
}

pub(super) fn load_seeded(path: &Path, seeds: &[PathBuf]) -> Result<Loaded, ConfigError> {
    let text = std::fs::read_to_string(path).context(super::ReadSnafu {
        path: path.to_path_buf(),
    })?;
    parse_seeded(&text, path, seeds)
}

/// The depth-first walk: the root first, then each declared include in
/// declaration order, recursively. The root's text arrives already
/// read; every nested file reads from disk at its visit.
#[derive(Default)]
struct Walker {
    bases: bases::Bases,
    visited: BTreeSet<PathBuf>,
    files: BTreeMap<ProcessName, PathBuf>,
    workspaces: super::workspace::Declarations,
    directories: BTreeSet<crate::wire::WorkspaceSummary>,
    anchors: BTreeMap<PathBuf, PathBuf>,
    categories: BTreeMap<PathBuf, Vec<CategoryName>>,
    composed: Vec<(PathBuf, String)>,
    processes: Vec<Process>,
    tasks: Vec<super::task::Task>,
    server: Option<super::Server>,
    ui: Option<Ui>,
    integration: Option<Integration>,
    deprecations: Vec<Deprecation>,
}

impl Walker {
    /// The root stroke: the text is given, the section sections are
    /// the root's to declare.
    fn walk_root(&mut self, path: &Path, text: &str) -> Result<Config, ConfigError> {
        let home = paths::home_dir();
        self.visit(path, Some(text), None, &home)?;
        Ok(Config {
            workspace: self.workspaces.root.take(),
            server: self.server.take(),
            ui: self.ui.take(),
            integration: self.integration.take(),
            processes: std::mem::take(&mut self.processes),
            tasks: std::mem::take(&mut self.tasks),
            includes: Vec::new(),
            categories: Vec::new(),
        })
    }

    /// One file's visit: dedup on the canonical path, parse, the
    /// root-only law, workspace declarations, the name map, then the
    /// recursion. `text` is `Some` only for the root (already read by
    /// the caller); `includer` is `None` only for the root.
    fn visit(
        &mut self,
        raw: &Path,
        text: Option<&str>,
        includer: Option<&Path>,
        home: &Path,
    ) -> Result<(), ConfigError> {
        // Resolve the file's place: the root anchors at its own dir
        // (already absolute via `config_anchor`); an include anchors
        // against ITS includer's directory — the declaring file's law.
        let resolved = match includer {
            None => raw.to_path_buf(),
            Some(includer) => anchor_include(raw, includer, home)?,
        };

        // Read-before-canonicalize: a missing include is a read error
        // naming includer and included.
        let text = match text {
            Some(text) => text.to_owned(),
            None => std::fs::read_to_string(&resolved).with_context(|_| IncludeReadSnafu {
                includer: includer
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| resolved.clone()),
                path: resolved.clone(),
            })?,
        };
        let canonical = canonical_or_absolute(&resolved);

        // Include-once: a target already composed is skipped — cycles
        // break free silently.
        if !self.visited.insert(canonical.clone()) {
            return Ok(());
        }

        let config: Config = yaml_serde::from_str(&text).context(ParseSnafu {
            path: resolved.clone(),
        })?;

        // The root-only law: an included file declaring `server`,
        // `ui` or `integration` refuses, the file named.
        if includer.is_some() {
            if config.server.is_some() {
                return RootOnlySectionSnafu {
                    file: canonical.clone(),
                    section: "server",
                }
                .fail();
            }
            if config.ui.is_some() {
                return RootOnlySectionSnafu {
                    file: canonical.clone(),
                    section: "ui",
                }
                .fail();
            }
            if config.integration.is_some() {
                return RootOnlySectionSnafu {
                    file: canonical.clone(),
                    section: "integration",
                }
                .fail();
            }
        } else {
            self.server = config.server;
            self.ui = config.ui;
            self.integration = config.integration;
        }

        // Preserve canonical walk order for the digest and category registry.
        let mut targets = BTreeSet::new();
        for include in &config.includes {
            targets.insert(canonical_or_absolute(&anchor_include(
                include, &canonical, home,
            )?));
        }
        let declares = config.workspace.is_some();
        let workspace =
            self.workspaces
                .register(&canonical, includer.is_none(), config.workspace)?;
        // Lint the original spellings with the effective workspace,
        // including a root cwd inherited by a nested file.
        self.deprecations
            .extend(deprecate::lint(&text, &canonical, workspace.as_ref()));
        // THE BASE: the workspace cwd where the file has one, else the
        // file's own directory. It anchors every relative path in the
        // file's processes and tasks; the spawn applies it AFTER `$VAR`
        // expansion, so a variable holding an absolute path stands.
        let file_dir = canonical
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| canonical.clone());
        let base = workspace.as_ref().and_then(|ws| ws.cwd.as_deref());
        let anchor = match base {
            Some(cwd) => {
                let expanded =
                    self.bases
                        .expand(cwd, &canonical, &file_dir, self.server.as_ref())?;
                super::anchor_path(&expanded, &file_dir, home)
            }
            None => file_dir,
        };
        // Only declarations contribute directories. An undeclared include
        // inherits execution settings without introducing a new CLI scope.
        if declares || includer.is_none() {
            self.directories.insert(crate::wire::WorkspaceSummary {
                name: workspace
                    .as_ref()
                    .map_or("default", |ws| &ws.name)
                    .to_owned(),
                cwd: canonical_or_absolute(&anchor),
            });
        }
        self.anchors.insert(canonical.clone(), anchor);
        let member = |name| super::workspace::member(&canonical, workspace.as_ref(), name);
        // A member with no `cwd` of its own runs at the base. Under a
        // workspace cwd the instruction carries that as `.`, so the
        // wire speaks it; without one, nothing is declared.
        let inherited = base.map(|_| Path::new("."));
        // The name map's birthplace: a repeated process name — same
        // file or another file — names the PRIOR declaring file; a
        // repeated preset within its process names the file too.
        for mut process in config.processes {
            process.name = member(process.name)?;
            if process.presets.is_empty() {
                process.cwd = process.cwd.or_else(|| inherited.map(Path::to_path_buf));
            } else {
                for preset in &mut process.presets {
                    preset.cwd = preset
                        .cwd
                        .take()
                        .or_else(|| inherited.map(Path::to_path_buf));
                }
            }
            let name = ProcessName::new(process.name.clone());
            if let Some(prior) = self.files.get(&name) {
                return DuplicateProcessSnafu {
                    name,
                    file: prior.clone(),
                }
                .fail();
            }
            let mut presets = HashSet::new();
            for preset in &process.presets {
                if !presets.insert(preset.name.as_str()) {
                    return DuplicatePresetSnafu {
                        process: name.clone(),
                        preset: PresetName::new(preset.name.clone()),
                        file: canonical.clone().into_boxed_path(),
                    }
                    .fail();
                }
            }
            self.files.insert(name, canonical.clone());
            self.processes.push(process);
        }
        for mut task in config.tasks {
            task.name = member(task.name)?;
            task.cwd = task.cwd.or_else(|| inherited.map(Path::to_path_buf));
            let name = ProcessName::new(task.name.clone());
            if let Some(file) = self.files.insert(name.clone(), canonical.clone()) {
                return DuplicateProcessSnafu { name, file }.fail();
            }
            self.tasks.push(task);
        }

        // The file's own category registry: declaration order, an
        // in-file duplicate dropped (first seat — categories are
        // labels, never refusals).
        let mut registry = Vec::new();
        for category in &config.categories {
            let category = CategoryName::new(category.clone());
            if !registry.contains(&category) {
                registry.push(category);
            }
        }
        self.categories.insert(canonical.clone(), registry);
        self.composed.push((canonical.clone(), text));

        // The recursion, in declaration order.
        for target in targets {
            self.visit(&target, None, Some(&canonical), home)?;
        }
        Ok(())
    }

    fn finish(self) -> Composition {
        // The merged registry: walk order over the composed set, each
        // file's own list joining in declaration order, a repeated
        // category ignored — the first declaration keeps its seat.
        let mut category_registry = Vec::new();
        for (path, _) in &self.composed {
            if let Some(registry) = self.categories.get(path) {
                for category in registry {
                    if !category_registry.contains(category) {
                        category_registry.push(category.clone());
                    }
                }
            }
        }
        Composition {
            files: self.files,
            workspace_required: self.workspaces.required(),
            directories: self.directories,
            anchors: self.anchors,
            dynamic: self.bases.dynamic,
            categories: self.categories,
            category_registry,
            composed: self.composed,
        }
    }
}

/// An include path's resolution: `$` refuses (literal paths, no env
/// expansion), `~` expands (every other path field's law), relative
/// anchors against the DECLARING file's own directory.
fn anchor_include(path: &Path, declarer: &Path, home: &Path) -> Result<PathBuf, ConfigError> {
    if path.to_string_lossy().contains('$') {
        return IncludeVarSnafu {
            file: declarer.to_path_buf(),
            path: path.to_path_buf(),
        }
        .fail();
    }
    let expanded = expand_tilde(path, home);
    if expanded.is_absolute() {
        return Ok(expanded);
    }
    let dir = declarer
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(dir.join(expanded))
}

/// The file's canonical absolute path — canonicalize where the file
/// resolves (it was just read, so it normally does), the lexical
/// absolute form where the filesystem declines (a raced delete).
fn canonical_or_absolute(path: &Path) -> PathBuf {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

#[cfg(test)]
mod tests;
