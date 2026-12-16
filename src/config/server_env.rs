//! Daemon-setting env layering: `YAML < env vars < CLI flags`.
//!
//! Two steps, in this order, both driven by the daemon boot:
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
use crate::error::config::InvalidServerValueSnafu;
use crate::error::config::SeedVarSnafu;
use crate::util::paths;

use super::Server;
use super::normalize::resolve_path;

/// The hard floor of the geometry ladder: when no layer — env, YAML, nor
/// the launcher's parser-default flags — offers a size, the classic
/// 24×80 stands.
const DEFAULT_ROWS: u16 = 24;
const DEFAULT_COLS: u16 = 80;

/// The env-layer mirror of `[server]`: field `rows` reads the var
/// `NECROPROC_ROWS`, and so on. Every field optional — only what is set
/// overrides lower layers.
#[derive(Debug, Default, Deserialize)]
struct ServerEnv {
    socket: Option<PathBuf>,
    rows: Option<u16>,
    cols: Option<u16>,
    scrollback: Option<u32>,
}

/// The daemon's effective `[server]` settings after all layering: YAML
/// defaults filled in, socket absolute. `rows`/`cols` are non-zero by
/// construction — `vt100::Parser` demands it, so the guarantee is made at
/// parse time instead of re-checked at every spawn.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectiveServer {
    /// Absolute socket path the daemon binds.
    pub socket: PathBuf,
    /// PTY rows for every process screen.
    pub rows: NonZeroU16,
    /// PTY columns for every process screen.
    pub cols: NonZeroU16,
    /// Scrollback lines kept per process screen.
    pub scrollback: u32,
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
    let scrollback = env
        .scrollback
        .or(yaml.and_then(|server| server.scrollback))
        .unwrap_or(1000);

    Ok(EffectiveServer {
        socket,
        rows,
        cols,
        scrollback,
    })
}

/// Pick one numeric setting through the layers and enforce non-zero (the
/// PTY geometry feeds `vt100::Parser`, which requires `NonZero<u16>`).
/// Zero is rejected wherever it appears — an explicit 0 must not silently
/// fall through to the default.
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

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::path::PathBuf;

    use super::Server;
    use super::ServerEnv;
    use super::merge_layer;
    use super::plan_env_seed;
    use super::plan_env_seed_with;

    /// THE SEED FAILS FAST (the dotenvy replacement's law): a seed
    /// value referencing a variable the boot env does not define
    /// refuses the BOOT with the variable named — never dotenvy's
    /// silent empty.
    #[test]
    fn a_seed_reference_to_an_undefined_var_refuses_the_boot() {
        let dir = temp_dir("seed-refusal");
        let file = dir.join("seed.env");
        std::fs::write(&file, "WAND=$NECRO9_SEED_NOPE/x\n").expect("write the seed file");
        let err = plan_env_seed(&[file]).expect_err("the undefined seed var refuses");
        let message = err.to_string();
        assert!(
            message.contains("NECRO9_SEED_NOPE is not set"),
            "the variable is named: {message}"
        );
        assert!(message.contains("seed env file"), "{message}");
    }

    use crate::error::config::ConfigError;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "necroproc-server-env-{}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        dir
    }

    fn write_env_file(dir: &Path, name: &str, text: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, text).expect("write the temp env file");
        path
    }

    fn server(rows: u16, socket: &str) -> Option<Server> {
        Some(Server {
            socket: Some(socket.into()),
            rows: Some(rows),
            cols: Some(80),
            scrollback: Some(1000),
        })
    }

    fn env_layer(socket: Option<&str>, rows: Option<u16>) -> ServerEnv {
        ServerEnv {
            socket: socket.map(PathBuf::from),
            rows,
            cols: None,
            scrollback: None,
        }
    }

    #[test]
    fn defaults_apply_without_any_layer() {
        let home = Path::new("/home/user");
        let resolved = merge_layer(
            None,
            &ServerEnv::default(),
            (None, None),
            Path::new("/cfg"),
            home,
        )
        .expect("defaults resolve");
        assert_eq!(
            resolved.socket,
            Path::new("/home/user/.necroproc/daemon.sock")
        );
        assert_eq!(resolved.rows.get(), 24);
        assert_eq!(resolved.cols.get(), 80);
        assert_eq!(resolved.scrollback, 1000);
    }

    #[test]
    fn unconfigured_geometry_falls_to_the_launchers_defaults() {
        // The auto-exec'er scanned a 30×100 terminal and passed the
        // chrome-offset values as flags: the screens come out 17×100 —
        // a same-sized window then shows a child border-to-border.
        let home = Path::new("/home/user");
        let resolved = merge_layer(
            None,
            &ServerEnv::default(),
            (Some(17), Some(100)),
            Path::new("/cfg"),
            home,
        )
        .expect("launcher-derived geometry");
        assert_eq!(resolved.rows.get(), 17);
        assert_eq!(resolved.cols.get(), 100);
    }

    #[test]
    fn config_and_env_still_beat_the_launcher_flags_per_field() {
        // The whole ladder in one resolution: env rows beats the YAML
        // rows, the YAML rows beats the flags — and the YAML's UNSET
        // cols falls past it to the flag's width.
        let home = Path::new("/home/user");
        let yaml = Server {
            socket: Some("/tmp/s".into()),
            rows: Some(48),
            cols: None,
            scrollback: None,
        };
        let resolved = merge_layer(
            Some(&yaml),
            &env_layer(None, Some(12)),
            (Some(17), Some(100)),
            Path::new("/cfg"),
            home,
        )
        .expect("laddered resolution");
        assert_eq!(resolved.rows.get(), 12, "env over yaml over the flags");
        assert_eq!(
            resolved.cols.get(),
            100,
            "unset yaml cols falls to the flag"
        );
    }

    #[test]
    fn a_zero_flag_value_still_yields_a_legal_screen() {
        // A stray hand passing `--default-parser-row 0` clamps to the
        // NonZero floor rather than failing the boot.
        let home = Path::new("/home/user");
        let resolved = merge_layer(
            None,
            &ServerEnv::default(),
            (Some(0), Some(40)),
            Path::new("/cfg"),
            home,
        )
        .expect("clamped geometry");
        assert_eq!(resolved.rows.get(), 1);
        assert_eq!(resolved.cols.get(), 40);
    }

    #[test]
    fn env_overrides_yaml_but_not_the_other_way() {
        let home = Path::new("/home/user");
        let resolved = merge_layer(
            server(48, "~/.local/sock").as_ref(),
            &env_layer(Some("/tmp/env.sock"), Some(12)),
            (None, None),
            Path::new("/cfg"),
            home,
        )
        .expect("layered resolution");
        assert_eq!(resolved.socket, Path::new("/tmp/env.sock"));
        assert_eq!(resolved.rows.get(), 12);
        // Unset env fields fall through to YAML.
        assert_eq!(resolved.cols.get(), 80);
    }

    #[test]
    fn yaml_overrides_defaults_and_expands_tilde() {
        let home = Path::new("/home/user");
        let resolved = merge_layer(
            server(48, "~/.local/sock").as_ref(),
            &ServerEnv::default(),
            (None, None),
            Path::new("/cfg"),
            home,
        )
        .expect("yaml resolution");
        assert_eq!(resolved.socket, Path::new("/home/user/.local/sock"));
        assert_eq!(resolved.rows.get(), 48);
    }

    #[test]
    fn a_relative_socket_anchors_against_the_config_dir() {
        let home = Path::new("/home/user");
        let resolved = merge_layer(
            server(24, "run/daemon.sock").as_ref(),
            &env_layer(Some("./socks/d.sock"), None),
            (None, None),
            Path::new("/cfg"),
            home,
        )
        .expect("anchored resolution");
        assert_eq!(resolved.socket, Path::new("/cfg/socks/d.sock"));
    }

    #[test]
    fn a_zero_geometry_is_rejected_wherever_it_lies() {
        let home = Path::new("/home/user");
        let from_yaml = merge_layer(
            server(0, "/tmp/s").as_ref(),
            &ServerEnv::default(),
            (None, None),
            Path::new("/cfg"),
            home,
        )
        .expect_err("zero rows in yaml");
        assert!(matches!(
            from_yaml,
            ConfigError::InvalidServerValue {
                field: "rows",
                value: 0,
                ..
            }
        ));

        let from_env = merge_layer(
            server(24, "/tmp/s").as_ref(),
            &env_layer(None, Some(0)),
            (None, None),
            Path::new("/cfg"),
            home,
        )
        .expect_err("zero rows in env");
        assert!(matches!(
            from_env,
            ConfigError::InvalidServerValue {
                field: "rows",
                value: 0,
                ..
            }
        ));
    }

    #[test]
    fn seeding_plans_only_absent_vars_and_prefers_the_first_file() {
        let dir = temp_dir("seed");
        let first = write_env_file(&dir, "one.env", "NECROPROC_ROWS=12\nSHARED=from-first\n");
        let second = write_env_file(&dir, "two.env", "NECROPROC_COLS=99\nSHARED=from-second\n");

        // NECROPROC_SOCKET stands in the boot env — the seed must skip
        // it. The boot env rides in as plain data: the test never
        // writes to the process env (a mutation here would race every
        // sibling test's env reads — the pure core is the whole law).
        let mut boot_env = std::env::vars().collect::<std::collections::BTreeMap<_, _>>();
        boot_env.insert("NECROPROC_SOCKET".to_string(), "/tmp/real.sock".to_string());

        let plan = plan_env_seed_with(&[first, second], &boot_env).expect("plan the seed");

        assert_eq!(
            plan,
            vec![
                ("NECROPROC_ROWS".to_string(), "12".to_string()),
                ("SHARED".to_string(), "from-first".to_string()),
                ("NECROPROC_COLS".to_string(), "99".to_string()),
            ],
            "real-env vars skipped, first file wins for duplicates"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_missing_seed_file_is_an_env_file_error() {
        let err =
            plan_env_seed(&[PathBuf::from("/nonexistent/seed.env")]).expect_err("missing file");
        assert!(matches!(err, ConfigError::EnvFile { .. }));
    }
}
