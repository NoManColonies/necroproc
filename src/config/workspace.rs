use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::entity::ProcessName;
use crate::error::config::ConfigError;
use crate::error::config::WorkspaceSnafu;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Workspace {
    /// Nonempty name without `/`. `default` and `current` are reserved.
    pub name: String,
    /// Base for this file's processes and tasks. Expand `$NAME` or `${NAME}`
    /// from the daemon environment, then server `env_files` and `env` overrides.
    /// `$$` escapes a dollar. `$PWD` and relative paths use each file's directory,
    /// even when inherited. Missing variables fail validation. A member without
    /// `cwd` runs here. An env-file change moves the base only on config apply.
    pub cwd: Option<PathBuf>,
}

#[derive(Default)]
pub(super) struct Declarations {
    pub root: Option<Workspace>,
    first_include: Option<(PathBuf, bool)>,
    by_name: BTreeMap<String, (PathBuf, Option<PathBuf>)>,
}

impl Declarations {
    pub fn required(&self) -> bool {
        matches!(self.first_include, Some((_, true)))
    }

    pub fn register(
        &mut self,
        file: &Path,
        root: bool,
        declaration: Option<Workspace>,
    ) -> Result<Option<Workspace>, ConfigError> {
        let error = |message: String| {
            WorkspaceSnafu {
                file: file.to_owned(),
                message,
            }
            .build()
        };
        if let Some(ws) = &declaration {
            let name = &ws.name;
            if name.is_empty()
                || name.contains('/')
                || matches!(name.as_str(), "current" | "default")
            {
                return Err(error(format!(
                    "invalid workspace name `{name}`: use a nonempty name without `/`; `current` and `default` are reserved"
                )));
            }
            let (prior, cwd) = self
                .by_name
                .entry(name.clone())
                .or_insert_with(|| (file.to_owned(), ws.cwd.clone()));
            if cwd.as_ref().map(|p| p.as_os_str()) != ws.cwd.as_ref().map(|p| p.as_os_str()) {
                return Err(error(format!(
                    "workspace `{name}` has different settings in {}",
                    prior.display()
                )));
            }
        }
        if root {
            self.root = declaration.clone();
        } else {
            let (prior, declared) = self
                .first_include
                .get_or_insert_with(|| (file.to_owned(), declaration.is_some()));
            if *declared != declaration.is_some() {
                return Err(error(format!(
                    "workspace declaration differs from {}: either all included files must declare `workspace` or none may",
                    prior.display()
                )));
            }
        }
        Ok(declaration.or_else(|| self.root.clone()))
    }
}

pub(super) fn member(
    file: &Path,
    workspace: Option<&Workspace>,
    name: String,
) -> Result<String, ConfigError> {
    if name.is_empty() || name.contains('/') {
        return WorkspaceSnafu {
            file: file.to_owned(),
            message: format!(
                "invalid process or task name `{name}`: use a nonempty name without `/`"
            ),
        }
        .fail();
    }
    Ok(match workspace {
        Some(ws) => format!("{}/{name}", ws.name),
        None => name,
    })
}

/// Leave malformed references intact so the ordinary existence check
/// reports the original spelling. No declaration can match them.
pub(super) fn reference(owner: &str, entry: &str) -> ProcessName {
    let local = match entry.split_once('/') {
        Some((_, leaf)) if leaf.is_empty() || leaf.contains('/') => return ProcessName::new(entry),
        Some(("default", leaf)) => return ProcessName::new(leaf),
        Some(("current", leaf)) => leaf,
        Some(_) => return ProcessName::new(entry),
        None => entry,
    };
    match owner.split_once('/') {
        Some((workspace, _)) => ProcessName::new(format!("{workspace}/{local}")),
        None => ProcessName::new(local),
    }
}

/// Shared by the daemon and clients filtering snapshots. Absent fields
/// mean the daemon predates workspaces and accepts literal names.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Naming {
    #[serde(default)]
    pub root_workspace: Option<String>,
    #[serde(default)]
    pub workspace_required: bool,
}

/// A long-lived subscription uses the catalog name for events and a
/// stable request spelling for reconnects, even if an apply changes
/// whether the implicit workspace needs a prefix.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StreamTarget {
    pub name: ProcessName,
    pub operand: ProcessName,
}

impl Naming {
    pub fn resolve(&self, name: &str) -> Result<ProcessName, String> {
        if let Some((prefix, leaf)) = name.split_once('/') {
            if self.root_workspace.is_some() && prefix == "default" && !leaf.contains('/') {
                return Ok(ProcessName::new(leaf));
            }
            return Ok(ProcessName::new(name));
        }
        if self.workspace_required {
            let root = self.root_workspace.as_deref().unwrap_or("default");
            return Err(format!(
                "`{name}` requires a workspace; use <workspace>/<name> (for example, {root}/{name})"
            ));
        }
        Ok(match self.root_workspace.as_deref() {
            None | Some("default") => ProcessName::new(name),
            Some(root) => ProcessName::new(format!("{root}/{name}")),
        })
    }

    /// Convert a catalog identity back to a valid request operand.
    pub fn operand(&self, name: &ProcessName) -> ProcessName {
        if self.workspace_required && !name.as_str().contains('/') {
            ProcessName::new(format!("default/{name}"))
        } else {
            name.clone()
        }
    }

    pub(crate) fn stream_target(&self, name: &ProcessName) -> StreamTarget {
        let operand = if self.root_workspace.is_some() && !name.as_str().contains('/') {
            ProcessName::new(format!("default/{name}"))
        } else {
            name.clone()
        };
        StreamTarget {
            name: name.clone(),
            operand,
        }
    }
}

#[test]
fn old_snapshots_keep_literal_names_and_new_ones_resolve_operands() {
    let old: crate::wire::ProcessesSnapshot = serde_json::from_str(r#"{"processes":[]}"#).unwrap();
    let describe: crate::wire::DescribeResponse =
        serde_json::from_str(r#"{"processes":[]}"#).unwrap();
    for naming in [old.naming, describe.naming] {
        for name in ["api", "default/api", "current/api", "a/b"] {
            assert_eq!(naming.resolve(name).unwrap().as_str(), name);
            assert_eq!(
                naming
                    .stream_target(&ProcessName::new(name))
                    .operand
                    .as_str(),
                name
            );
        }
    }
    for required in [false, true] {
        let naming = Naming {
            root_workspace: Some("ops".into()),
            workspace_required: required,
        };
        assert_eq!(naming.resolve("api").is_err(), required);
        assert_eq!(naming.resolve("default/api").unwrap().as_str(), "api");
        assert_eq!(naming.resolve("ops/api").unwrap().as_str(), "ops/api");
        assert_ne!(naming.resolve("current/api").unwrap().as_str(), "ops/api");
    }
}

#[test]
fn workspace_streams_match_canonical_events_and_keep_their_address_on_apply() {
    let mut naming = Naming {
        root_workspace: Some("ops".into()),
        workspace_required: false,
    };
    let target = naming.stream_target(&naming.resolve("api").unwrap());
    assert_eq!(target.name.as_str(), "ops/api");
    assert_eq!(target.operand, target.name);
    naming.root_workspace = Some("default".into());
    let target = naming.stream_target(&naming.resolve("api").unwrap());
    assert_eq!(target.name.as_str(), "api");
    assert_eq!(target.operand.as_str(), "default/api");
    naming.workspace_required = true;
    assert_eq!(
        naming.resolve(target.operand.as_str()).unwrap(),
        target.name
    );
}
