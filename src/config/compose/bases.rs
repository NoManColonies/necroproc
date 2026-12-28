use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use crate::config::Server;
use crate::config::ServerLayer;
use crate::config::expand;
use crate::config::resolve_server_layer;
use crate::config::server_env::plan_env_seed_with;
use crate::error::config::ConfigError;
use crate::error::config::WorkspaceSnafu;
use crate::error::spawn::SpawnError;

/// One candidate's environment, dropped before the composition leaves
/// the loader. Neither the live server cell nor member layers participate.
#[derive(Default)]
pub(super) struct Bases {
    root: PathBuf,
    seeds: Vec<PathBuf>,
    env: Option<BTreeMap<String, String>>,
    pub(super) dynamic: BTreeSet<PathBuf>,
}

impl Bases {
    pub(super) fn new(root: &Path, seeds: &[PathBuf]) -> Self {
        Self {
            root: root.to_owned(),
            seeds: seeds.to_owned(),
            ..Self::default()
        }
    }

    pub(super) fn expand(
        &mut self,
        cwd: &Path,
        file: &Path,
        dir: &Path,
        server: Option<&Server>,
    ) -> Result<PathBuf, ConfigError> {
        let raw = cwd.to_string_lossy();
        // Use the expander itself to distinguish real references from
        // escaped dollars and malformed names without a second grammar.
        if let Ok(literal) = expand(&raw, &BTreeMap::new()) {
            return Ok(literal.into());
        }
        let error = |reason: String| {
            WorkspaceSnafu {
                file: file.to_owned(),
                message: format!("workspace.cwd: {reason}"),
            }
            .build()
        };
        if self.env.is_none() {
            let mut env = std::env::vars().collect();
            let plan = plan_env_seed_with(&self.seeds, &env).map_err(|cause| {
                error(match cause {
                    ConfigError::SeedVar { var, .. } => format!("seed: {var} is not set"),
                    _ => "cannot load --env-file seed".into(),
                })
            })?;
            env.extend(plan);
            let daemon = std::env::current_dir()
                .map_err(|_| error("cannot determine daemon directory".into()))?;
            if let Some(server) = server {
                let layer = ServerLayer::from_server(server, &self.root);
                env = resolve_server_layer(&layer, &env, Some(&daemon)).map_err(|cause| {
                    // Spawn diagnostics can contain raw values or expanded paths.
                    error(match cause {
                        SpawnError::MissingVar { field, var, .. } => {
                            format!("{field}: {var} is not set")
                        }
                        _ => "cannot load server env_files".into(),
                    })
                })?;
            }
            env.insert("DAEMON_PWD".into(), daemon.to_string_lossy().into_owned());
            self.env = Some(env);
        }
        let env = self.env.as_mut().expect("initialized above");
        env.insert("PWD".into(), dir.to_string_lossy().into_owned());
        self.dynamic.insert(file.to_owned());
        expand(&raw, env)
            .map(PathBuf::from)
            .map_err(|missing| error(missing.to_string()))
    }
}
