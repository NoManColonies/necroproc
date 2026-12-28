//! Daemon env layering, three duties in one module.
//!
//! THE SETTINGS LADDER (`YAML < env vars < CLI flags`), two steps, in
//! this order, both driven by the daemon boot:
//!
//! 1. **Seed** — each `--env-file` is parsed (values raw, then
//!    expanded against the boot env — fail-fast) and its vars are
//!    placed into the process env **only where nothing already stands**
//!    (real env wins over every file; among files, the first mention wins).
//!    Must run before threads exist (edition 2024 forbids racing
//!    `set_var`), which is why the boot applies it in `main`'s sync context.
//!    Seeding first also means a seed file may carry `RUST_LOG` for tracing.
//! 2. **Overlay** — `envy` reads every `NECROPROC_*` var into
//!    [`ServerEnv`] and [`resolve_server`] layers it over the YAML
//!    `[server]` section, applying defaults, `~` expansion, and config-dir
//!    anchoring for relative socket paths (same convention as
//!    `cwd`/`env_files`).
//!
//! The geometry (`rows`/`cols`) has one more rung at the bottom of the
//! ladder. A setting no layer claims falls to the auto-exec'er's
//! `--default-parser-row/-col` flags — the launcher's scanned winsize,
//! already offset by the window's chrome — and 24×80 when the flags are
//! absent too (a foreground daemon booted bare). The full ladder:
//! `env < YAML < --default-parser-* < 24×80`, per field. THIS module
//! never probes terminals: the scan lives in the launcher
//! (`rpc::summon`, via `util::term`).
//!
//! THE SERVER LAYER (122) — the rung above the seeds in the CHILD-ENV
//! ladder, a different ladder from the settings one: `[server]
//! env_files` and `[server] env` are the daemon-wide env layer every
//! process's own layers load beneath. The cell holds the section's
//! RAW vocabulary (the root config's directory beside it) — installed
//! at boot, rewritten by the apply, never a resolved map: the walk
//! ([`resolve_server_layer`]) re-reads the files fresh at every
//! spawn attempt, ending walk and watcher re-resolution. The
//! supervisor's `daemon_env()` is its only reader.

use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::path::Path;
use std::path::PathBuf;

use serde::Deserialize;
use snafu::prelude::*;

use crate::config::expand;
use crate::config::read_env_file;
use crate::error::config::ConfigError;
use crate::error::config::EnvFileSnafu;
use crate::error::config::EnvOverrideSnafu;
use crate::error::config::InvalidByteCountSnafu;
use crate::error::config::InvalidServerValueSnafu;
use crate::error::config::SeedVarSnafu;
use crate::error::spawn::EnvFileSnafu as SpawnEnvFileSnafu;
use crate::error::spawn::MissingVarSnafu;
use crate::error::spawn::SpawnError;
use crate::util::paths;

use super::Server;
use super::normalize::resolve_path;

/// The hard floor of the geometry ladder: when no layer — env, YAML, nor
/// the launcher's parser-default flags — offers a size, the classic
/// 24×80 stands.
pub(crate) const DEFAULT_ROWS: u16 = 24;
pub(crate) const DEFAULT_COLS: u16 = 80;

/// The scrollback budget when no layer names one: 2 MiB a screen —
/// about five of the engine's pages, a few thousand lines on an
/// 80-column screen (the lines move with the content and the width;
/// the budget is the promise). `src/screen/` seats it on the engine.
pub const DEFAULT_SCROLLBACK_CAPACITY: u64 = 2 * crate::entity::bytes::MIB;

/// The env-layer mirror of `[server]`: field `rows` reads the var
/// `NECROPROC_ROWS`, and so on. Every field optional — only what is set
/// overrides lower layers.
#[derive(Debug, Default, Deserialize)]
struct ServerEnv {
    socket: Option<PathBuf>,
    rows: Option<u16>,
    cols: Option<u16>,
    /// A STRING on purpose: every env value is one, and envy hands a
    /// custom visitor the raw text — `NECROPROC_SCROLLBACK_CAPACITY` is
    /// read by the byte vocabulary in [`merge_layer`] (digits alone are
    /// bytes there; `2MiB` is the grammar's).
    scrollback_capacity: Option<String>,
}

/// The daemon's effective `[server]` settings after all layering: YAML
/// defaults filled in, socket absolute. `rows`/`cols` are non-zero by
/// construction — the engine's screen takes a `u16` pair and a zero is
/// no screen — so the guarantee is made at parse time instead of
/// re-checked at every spawn.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectiveServer {
    /// Absolute socket path the daemon binds.
    pub socket: PathBuf,
    /// PTY rows for every process screen.
    pub rows: NonZeroU16,
    /// PTY columns for every process screen.
    pub cols: NonZeroU16,
    /// The scrollback budget of every process screen, in BYTES (a
    /// budget the engine enforces page-wise — never a line count).
    pub scrollback_capacity: u64,
}

/// Keep the original spelling for config output and resolve once per load.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(transparent)]
pub struct BannerZone {
    name: String,
    #[serde(skip)]
    zone: jiff::tz::TimeZone,
}

pub(super) fn timezone<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<BannerZone>, D::Error> {
    let name = <String as serde::Deserialize>::deserialize(deserializer)
        .map_err(|err| serde::de::Error::custom(format!("`server.timezone`: {err}")))?;
    let zone = jiff::tz::TimeZone::get(&name).map_err(|err| {
        serde::de::Error::custom(format!(
            "`server.timezone`: invalid IANA zone {name:?}: {err}"
        ))
    })?;
    // Jiff recognizes the CLDR placeholder and otherwise treats it as UTC.
    if zone.is_unknown() {
        return Err(serde::de::Error::custom(format!(
            "`server.timezone`: {name:?} is not a known IANA zone"
        )));
    }
    Ok(Some(BannerZone { name, zone }))
}

impl crate::config::ResolvedConfig {
    pub(crate) fn banner_zone(&self) -> jiff::tz::TimeZone {
        self.server
            .as_ref()
            .and_then(|s| s.timezone.as_ref())
            .map_or(jiff::tz::TimeZone::UTC, |z| z.zone.clone())
    }
}

/// Layer the YAML `[server]` section beneath the `NECROPROC_*` env vars and
/// resolve the result: defaults, `~` expansion, config-dir anchoring,
/// zero-value rejection. Pure given its inputs — the envy read is the only
/// edge, and it sits right here; the launcher's parser defaults arrive as
/// plain data.
pub fn resolve_server(
    yaml: Option<&Server>,
    config_dir: &Path,
    home: &Path,
    parser_defaults: (Option<u16>, Option<u16>),
) -> Result<EffectiveServer, ConfigError> {
    let env: ServerEnv = envy::prefixed("NECROPROC_")
        .from_env()
        .context(EnvOverrideSnafu)?;
    merge_layer(yaml, &env, parser_defaults, config_dir, home)
}

/// The socket through the layers (THE shared tail): env wins over
/// YAML, YAML over the home-anchored default, then `~` expansion and
/// config-dir anchoring. Both consumers call THIS function — the daemon
/// boot ([`merge_layer`]) and the client's discovery
/// ([`resolve_client_target`]) — so the two sides cannot disagree about
/// where the daemon listens.
pub(crate) fn layer_socket(
    env: Option<PathBuf>,
    yaml: Option<PathBuf>,
    config_dir: &Path,
    home: &Path,
) -> PathBuf {
    let socket = env
        .or(yaml)
        .unwrap_or_else(|| paths::socket_path_under(home));
    resolve_path(&socket, config_dir, home)
}

/// The pure layering core (unit-testable without touching the process env):
/// env wins over YAML, YAML over the launcher's parser defaults, the
/// flags over the hard 24×80.
fn merge_layer(
    yaml: Option<&Server>,
    env: &ServerEnv,
    parser_defaults: (Option<u16>, Option<u16>),
    config_dir: &Path,
    home: &Path,
) -> Result<EffectiveServer, ConfigError> {
    let socket = layer_socket(
        env.socket.to_owned(),
        yaml.and_then(|server| server.socket.clone()),
        config_dir,
        home,
    );

    // The geometry's bottom rung: the auto-exec'er's scanned values —
    // already offset by the window's chrome — clamped to the NonZero
    // floor (a nonsense 0 from a stray hand still yields a legal
    // screen), and the hard 24×80 when the flags are absent.
    let (flag_rows, flag_cols) = parser_defaults;
    let rows = resolve_setting(
        "rows",
        env.rows,
        yaml.and_then(|server| server.rows),
        flag_rows.map(|value| value.max(1)).unwrap_or(DEFAULT_ROWS),
    )?;
    let cols = resolve_setting(
        "cols",
        env.cols,
        yaml.and_then(|server| server.cols),
        flag_cols.map(|value| value.max(1)).unwrap_or(DEFAULT_COLS),
    )?;
    // The scrollback budget: env over YAML over the 2 MiB default.
    // The env's value refuses HERE, the field named — a budget is the
    // daemon's screen geometry, like a zero in `rows`: never a
    // cosmetic skip. (The YAML side refuses inside the typed parse,
    // serde naming the field.)
    let scrollback_capacity = match env.scrollback_capacity.as_deref() {
        Some(raw) => crate::entity::bytes::parse_env(raw).map_err(|reason| {
            InvalidByteCountSnafu {
                field: "scrollback_capacity",
                reason,
            }
            .build()
        })?,
        None => yaml
            .and_then(|server| server.scrollback_capacity)
            .unwrap_or(DEFAULT_SCROLLBACK_CAPACITY),
    };

    Ok(EffectiveServer {
        socket,
        rows,
        cols,
        scrollback_capacity,
    })
}

/// Pick one numeric setting through the layers and enforce non-zero
/// (the PTY geometry must be a screen: the engine takes a `u16` pair
/// and a zero is no screen). Zero is rejected wherever it appears — an
/// explicit 0 must not silently fall through to the default.
fn resolve_setting(
    field: &'static str,
    env: Option<u16>,
    yaml: Option<u16>,
    default: u16,
) -> Result<NonZeroU16, ConfigError> {
    let value = env.or(yaml).unwrap_or(default);
    NonZeroU16::new(value).context(InvalidServerValueSnafu {
        field,
        value: u64::from(value),
    })
}

/// Read the `--env-file` seeds and compute what they would add to the
/// process env: vars absent from the real env, first file winning for
/// duplicates. Pure with respect to the env (read-only) — the mutation is
/// confined to [`apply_env_seed`], which the boot calls once, before any
/// thread exists.
pub fn plan_env_seed(files: &[PathBuf]) -> Result<Vec<(String, String)>, ConfigError> {
    let boot_env: BTreeMap<String, String> = std::env::vars().collect();
    plan_env_seed_with(files, &boot_env)
}

/// The pure core (unit-testable without touching the process env): the
/// plan is a function of the seed files and the boot env alone. The
/// daemon boot calls [`plan_env_seed`], which reads the process env
/// once from `main`'s sync context — the only edge, sitting right
/// here, exactly like [`resolve_server`]'s envy read.
pub fn plan_env_seed_with(
    files: &[PathBuf],
    boot_env: &BTreeMap<String, String>,
) -> Result<Vec<(String, String)>, ConfigError> {
    let mut plan = Vec::new();
    // The seed's expansion env: the shell env the daemon inherits —
    // the seed is the FIRST layer, nothing above it exists yet. (The
    // parser returns values RAW; dotenvy's substitution-against-std-env
    // with silent empties is gone — the seed is explicit config and
    // fails fast like everything else.)
    for path in files {
        let map = read_env_file(path).context(EnvFileSnafu {
            path: path.clone(),
            cwd_anchored: false,
        })?;
        for (key, raw) in map.iter() {
            let value = expand(raw, boot_env).map_err(|missing| {
                SeedVarSnafu {
                    path: path.clone(),
                    pattern: raw.clone(),
                    var: missing.var,
                }
                .build()
            })?;
            // Real env wins over every seed; first seed file wins over the
            // rest — "seeded beneath the envy layer".
            if !boot_env.contains_key(key) && !plan.iter().any(|(planned, _)| planned == key) {
                plan.push((key.clone(), value));
            }
        }
    }
    Ok(plan)
}

/// Place the planned seed vars into the process env.
///
/// # Safety
/// `set_var` is only sound while no other thread reads or writes the env.
/// The daemon boot calls this exactly once from `main`'s sync context,
/// before the tokio runtime (and any other thread) exists.
#[allow(unsafe_code)] // documented above; scoped to this one operation
pub fn apply_env_seed(plan: &[(String, String)]) {
    for (key, value) in plan {
        // Safety: single-threaded boot context — see the fn doc.
        unsafe { std::env::set_var(key, value) };
    }
}

/// THE SERVER LAYER'S CELL (122): the daemon-wide env layer's RAW
/// vocabulary — the root config file's directory beside the current
/// `[server]` section's `env_files` and `env`. Config vocabulary,
/// never a resolved map (the no-caching law): the walk re-reads the
/// files at every resolve. INSTALLED at boot (`prepare`), REWRITTEN
/// by the apply (the ledger's `store_applied`): the direct analogue
/// of the process vocabulary beneath it, read once per walk as that
/// one is. A section naming neither key installs an EMPTY layer —
/// the walk folds nothing, the inherited environment alone.
#[derive(Clone, Debug)]
pub struct ServerLayer {
    /// The ROOT config file's directory — the section's own anchor
    /// (`Loaded.dir`; `[server]` is root-only, so the anchor is one
    /// directory for every process). Also the `PWD` the walk's first
    /// stroke writes, so a server value's `$PWD` reads it.
    pub root_dir: PathBuf,
    /// The section's `env_files`, AS WRITTEN — the walk expands and
    /// re-reads them fresh every resolve.
    pub env_files: Vec<crate::config::EnvFile>,
    /// The section's `env` map, AS WRITTEN — the map after the files.
    pub env: crate::config::EnvMap,
}

impl ServerLayer {
    /// The cell's vocabulary from a resolved config's `[server]`
    /// section (the boot's and the apply's shared face).
    pub fn from_server(server: &Server, root_dir: &Path) -> Self {
        ServerLayer {
            root_dir: root_dir.to_path_buf(),
            env_files: server.env_files.clone(),
            env: server.env.clone(),
        }
    }
}

/// The cell itself: one `Option`, installed before the first walk can
/// run (the boot's `prepare` precedes the grimoire's first raise).
static SERVER_LAYER: std::sync::RwLock<Option<ServerLayer>> = std::sync::RwLock::new(None);

/// Install (or clear) the daemon-wide layer. The boot's `prepare`
/// installs; the apply's storage re-installs. Test-facing too: the
/// pins install, assert, and clear.
pub fn install_server_layer(layer: Option<ServerLayer>) {
    *SERVER_LAYER
        .write()
        .expect("the server-layer cell is never poisoned into lies") = layer;
}

/// Read the cell — a clone, so the walk works over a stable snapshot
/// (a concurrent apply swaps the cell wholesale; a walk in flight
/// finishes on the layers it opened with).
pub fn current_server_layer() -> Option<ServerLayer> {
    SERVER_LAYER
        .read()
        .expect("the server-layer cell is never poisoned into lies")
        .clone()
}

/// THE SERVER LAYER'S WALK — the pure core `daemon_env()` folds after
/// the inherited read: the opening's first stroke (`PWD` = the ROOT
/// config's directory, `DAEMON_PWD` = the daemon's own — a server
/// value's `$PWD` reads ONE directory for every process), then the
/// section's `env_files` in order (each path expanding at its
/// position, a RELATIVE one anchored at the root directory — the
/// section is root-only, the anchor `Loaded.dir`), each file's values
/// expanding sequentially as they fold, then the `env` map in
/// declaration order. An entry's `prefix` renames at load: every
/// variable the file defines joins under prefix + its own name, and
/// under no other — the raw name never defined, a sibling's reference
/// to it refusing named.
/// The layers' values OVERWRITE inherited ones
/// (rule 6's letter — what `[server]` names, the children receive);
/// what it does not name survives. A missing REQUIRED entry or a
/// malformed one fails the walk (`SpawnError::EnvFile`) — the raise's
/// spawn failed, an ending's own ending, the watcher's warn — never
/// the daemon; `optional` excuses non-existence alone (119's law). A
/// value or path naming an unset variable fails the walk the same
/// way (`SpawnError::MissingVar`, the field named).
pub fn resolve_server_layer(
    layer: &ServerLayer,
    inherited: &BTreeMap<String, String>,
    daemon_cwd: Option<&Path>,
) -> Result<BTreeMap<String, String>, SpawnError> {
    walk_server_layer(layer, inherited, daemon_cwd, |_| {})
}

fn walk_server_layer(
    layer: &ServerLayer,
    inherited: &BTreeMap<String, String>,
    daemon_cwd: Option<&Path>,
    mut visit: impl FnMut(&Path),
) -> Result<BTreeMap<String, String>, SpawnError> {
    let home = crate::util::paths::home_dir();
    let mut agg = inherited.clone();
    // THE OPENING'S FIRST STROKE: the root directory's `PWD`, the
    // daemon's own `DAEMON_PWD` — before any server layer resolves.
    agg.insert(
        String::from("PWD"),
        layer.root_dir.to_string_lossy().into_owned(),
    );
    if let Some(dir) = daemon_cwd {
        agg.insert(
            String::from("DAEMON_PWD"),
            dir.to_string_lossy().into_owned(),
        );
    }
    // THE FILES, in order: path expands at its position (an unset
    // variable fails the walk, named), a relative path anchors at the
    // ROOT directory (the section's own anchor — never the mutable
    // `PWD`), the read folds sequentially.
    for entry in &layer.env_files {
        let raw = entry.path().to_string_lossy().into_owned();
        let expanded = crate::config::expand(&raw, &agg).map_err(|missing| {
            MissingVarSnafu {
                field: "server env_files",
                pattern: raw.clone(),
                var: missing.var,
            }
            .build()
        })?;
        let absolute = resolve_path(Path::new(&expanded), &layer.root_dir, &home);
        visit(&absolute);
        let parsed = match read_env_file(&absolute) {
            Ok(parsed) => parsed,
            // THE ONE EXCUSE (119): a missing OPTIONAL file — the walk
            // goes on, the agg as if the entry were absent.
            Err(crate::config::EnvFileError::Io {
                kind: std::io::ErrorKind::NotFound,
                ..
            }) if entry.optional() => continue,
            Err(error) => {
                return Err(error).context(SpawnEnvFileSnafu { path: absolute });
            }
        };
        for (key, raw_value) in parsed.iter() {
            let value = crate::config::expand(raw_value, &agg).map_err(|missing| {
                MissingVarSnafu {
                    field: "server env file",
                    pattern: raw_value,
                    var: missing.var,
                }
                .build()
            })?;
            // THE PREFIXED NAME IS THE NAME (the load layer's own
            // law): the raw name is never defined — a sibling's
            // reference to it refuses, the variable named.
            let key = format!("{}{key}", entry.prefix());
            agg.insert(key, value);
        }
    }
    // THE MAP, sequential — the highest server rung, its values
    // expanding against everything beneath them.
    for (key, raw_value) in layer.env.iter() {
        let value = crate::config::expand(raw_value, &agg).map_err(|missing| {
            MissingVarSnafu {
                field: "server env",
                pattern: raw_value.clone(),
                var: missing.var,
            }
            .build()
        })?;
        agg.insert(key.clone(), value);
    }
    Ok(agg)
}

/// The config watcher's retarget paths: every server `env_files`
/// entry RESOLVED the way the walk resolves it (the inherited
/// environment beside the first stroke, a relative path anchored at
/// the root directory) — a `$VAR`-bearing entry joins when it
/// resolves, an unresolvable one contributes nothing (watching is
/// robustness, not liveness). Duplicate-free, stable order.
pub fn server_layer_watch_paths(layer: &ServerLayer) -> Vec<PathBuf> {
    if layer.env_files.is_empty() {
        return Vec::new();
    }
    let inherited = std::env::vars().collect();
    let cwd = std::env::current_dir().ok();
    let mut paths = Vec::new();
    // Record each path before reading it, so a missing file's creation
    // can repair the walk. Later paths can use values from earlier files.
    let _ = walk_server_layer(layer, &inherited, cwd.as_deref(), |path| {
        if !paths.iter().any(|seen| seen == path) {
            paths.push(path.to_owned());
        }
    });
    paths
}

#[cfg(test)]
mod tests;
