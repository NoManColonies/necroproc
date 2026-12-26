use super::*;

/// A single command with an independent terminal for each run.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Task {
    /// Unique across tasks and processes in the workspace. `/` is reserved.
    pub name: String,
    pub cmd: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Positional values appended after args: required or defaulted first,
    /// then optional, then at most one wildcard.
    #[serde(default)]
    pub parameters: Vec<TaskParameter>,
    /// Processes to start before `before_init`. Bare names refer to this workspace.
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

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskParameter {
    pub name: String,
    /// May be omitted when a default is given.
    pub spec: Option<ParameterSpec>,
    /// Used when no value remains. Only optional parameters accept a default.
    pub default: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ParameterSpec {
    Required,
    Optional,
    Wildcard,
}

#[derive(Debug, Serialize)]
pub(crate) enum Parameter {
    Required(String),
    Defaulted(String, String),
    Optional(String),
    Wildcard(String),
}

pub(crate) fn validate_parameters(task: &Task) -> Result<Vec<Parameter>, ConfigError> {
    let mut names = std::collections::HashSet::new();
    let mut optional_seen = false;
    let mut parameters = Vec::new();
    for (index, param) in task.parameters.iter().enumerate() {
        let name = &param.name;
        let invalid = |reason| {
            crate::error::config::TaskParameterSnafu {
                task: task.name.clone(),
                parameter: name.clone(),
                reason,
            }
            .build()
        };
        if !names.insert(name) {
            return Err(invalid("duplicate name"));
        }
        let parameter = match (param.spec, &param.default) {
            (Some(ParameterSpec::Required | ParameterSpec::Wildcard), Some(_)) => {
                return Err(invalid("only optional parameters accept a default"));
            }
            (None, None) => return Err(invalid("expected spec or default")),
            (Some(ParameterSpec::Wildcard), None) => {
                if index + 1 != task.parameters.len() {
                    return Err(invalid("the wildcard must be last"));
                }
                Parameter::Wildcard(name.clone())
            }
            (Some(ParameterSpec::Optional), None) => {
                optional_seen = true;
                Parameter::Optional(name.clone())
            }
            _ if optional_seen => {
                return Err(invalid(
                    "required and defaulted parameters must precede plain optional parameters",
                ));
            }
            (_, Some(value)) => Parameter::Defaulted(name.clone(), value.clone()),
            (Some(ParameterSpec::Required), None) => Parameter::Required(name.clone()),
        };
        parameters.push(parameter);
    }
    Ok(parameters)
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
