//! Config + runtime layout: hand-edited config follows the XDG base
//! directory spec; runtime artifacts (socket, pid, server log) live under
//! `~/.necroproc`.

use std::path::PathBuf;

/// The necroproc config directory, per the XDG base directory spec:
/// `$XDG_CONFIG_HOME/necroproc`, defaulting to `~/.config/necroproc`.
/// (The spec's variable is `XDG_CONFIG_HOME` — there is no `XDG_CONFIG_DIR`.)
pub fn config_dir() -> PathBuf {
    let base = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => home_dir().join(".config"),
    };
    base.join("necroproc")
}

/// The XDG fallback config file: `<config_dir>/necroproc.yaml`. Boot-time
/// resolution: `--config` flag → `NECROPROC_CONFIG` → `./necroproc.yaml`
/// → this.
pub fn config_path() -> PathBuf {
    config_dir().join("necroproc.yaml")
}

/// The runtime directory: `~/.necroproc` (socket, pid, server log).
pub fn data_dir() -> PathBuf {
    home_dir().join(".necroproc")
}

/// The daemon's Unix domain socket: `~/.necroproc/daemon.sock`, anchored
/// under the given home dir (the pure core of the DEFAULT layer — the
/// last fallback under env and YAML; daemon boot and client discovery
/// share [`config::server_env`]'s layering, so they never drift).
pub fn socket_path_under(home: &std::path::Path) -> std::path::PathBuf {
    home.join(".necroproc").join("daemon.sock")
}

/// The daemon's pid file: `~/.necroproc/daemon.pid`.
pub fn pid_path() -> PathBuf {
    data_dir().join("daemon.pid")
}

/// The daemon's tracing output when auto-summoned detached:
/// `~/.necroproc/daemon.log`.
pub fn log_path() -> PathBuf {
    data_dir().join("daemon.log")
}

/// The generated JSON Schema the YAML LSP maps against — emitted next to the
/// config files so the `$schema=` header is one stable path:
/// `<config_dir>/necroproc.schema.json`.
pub fn schema_path() -> PathBuf {
    config_dir().join("necroproc.schema.json")
}

/// Create the runtime directory if missing; idempotent.
pub fn ensure_data_dir() -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(data_dir())?;
    Ok(data_dir())
}

/// The user's home directory — the anchor for `~` in config paths. Panics
/// only when HOME is unset: necroproc cannot place any of its paths without
/// it.
pub fn home_dir() -> PathBuf {
    dirs::home_dir().expect("cannot determine the home directory (is HOME set?)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_paths_live_under_the_data_dir() {
        let dir = data_dir();
        for path in [pid_path(), log_path()] {
            assert!(path.starts_with(&dir), "{path:?} escapes {dir:?}");
            assert_eq!(path.parent(), Some(dir.as_path()));
        }
        // The socket's DEFAULT is the layering tail's job (config::
        // server_env::layer_socket); paths owns only the anchored form.
        let socket = socket_path_under(&home_dir());
        assert!(socket.starts_with(&dir), "{socket:?} escapes {dir:?}");
        assert_eq!(socket.parent(), Some(dir.as_path()));
    }

    #[test]
    fn config_paths_share_the_xdg_config_root() {
        // Holds whether or not XDG_CONFIG_HOME is set: only the base above
        // `necroproc/` may vary.
        let dir = config_dir();
        assert!(dir.ends_with("necroproc"));
        assert_eq!(config_path().parent(), Some(dir.as_path()));
        assert_eq!(schema_path().parent(), Some(dir.as_path()));
    }
}
