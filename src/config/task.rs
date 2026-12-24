use super::*;

/// A single command with an independent terminal for each run.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Task {
    /// Unique across tasks and processes, including included files.
    pub name: String,
    pub cmd: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Visible processes to start and gate before `before_init`. Held through cleanup.
    #[serde(default)]
    pub depends_on: Vec<String>,
    pub cwd: Option<PathBuf>,
    #[serde(
        default,
        alias = "env_file",
        deserialize_with = "crate::config::env::one_or_many"
    )]
    pub env_files: Vec<EnvFile>,
    #[serde(default)]
    #[schemars(schema_with = "crate::config::env::schema_env_map")]
    pub env: EnvMap,
    #[serde(
        default,
        alias = "env_filters",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(schema_with = "crate::config::schema_env_whitelist")]
    pub env_whitelist: Option<EnvFilters>,
    #[serde(default)]
    pub strip_env_prefixes: Vec<String>,
    #[serde(default)]
    pub secrets: Vec<crate::entity::SecretRef>,
    /// Files and directories folded into the daemon's seal, as a
    /// process's are: a change breaks the seal until `config seal`.
    #[serde(default)]
    pub seals: Vec<PathBuf>,
    /// Route stdout to the screen, the next command's stdin, or the environment.
    #[serde(default)]
    pub before_init: Vec<crate::entity::HookScript>,
    #[serde(default)]
    pub post_cleanup: Vec<crate::entity::LifecycleHook>,
    /// Labels for the tree view's category filter. Category commands select processes only.
    #[serde(default)]
    pub categories: Vec<String>,
}

impl Task {
    pub(super) fn into_process(self) -> Process {
        Process {
            name: self.name,
            cmd: Some(self.cmd),
            args: self.args,
            depends_on: self.depends_on,
            cwd: self.cwd,
            env_files: self.env_files,
            env: self.env,
            env_whitelist: self.env_whitelist,
            strip_env_prefixes: self.strip_env_prefixes,
            secrets: self.secrets,
            seals: self.seals,
            // Tasks have one startup stage. Use the instruction's pipe-capable
            // hook list while keeping the public name `before_init`.
            pre_spawn: self.before_init,
            post_cleanup: self.post_cleanup,
            categories: self.categories,
            ..Default::default()
        }
    }
}
