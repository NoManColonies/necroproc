//! Integration tests (§14): black-box daemon + `/bin/sh` scripts +
//! poltergeist over UDS, spawned via `env!("CARGO_BIN_EXE_necroproc")` with
//! a scrubbed environment. Real suites begin phase 10; the smoke test below
//! proves `tests/` links against the lib.

use necroproc::util::paths;

/// The §3 runtime layout holds: every runtime artifact sits directly in
/// `~/.necroproc`, never deeper.
#[test]
fn runtime_paths_live_under_the_data_dir() {
    let dir = paths::data_dir();
    for path in [paths::socket_path(), paths::pid_path(), paths::log_path()] {
        assert!(path.starts_with(&dir), "{path:?} escapes {dir:?}");
        assert_eq!(path.parent(), Some(dir.as_path()));
    }
}

/// Config follows the XDG base directory spec: config + schema live together
/// in one config root, whatever `$XDG_CONFIG_HOME` says it is.
#[test]
fn config_paths_share_the_xdg_config_root() {
    let dir = paths::config_dir();
    assert!(dir.ends_with("necroproc"));
    assert_eq!(paths::config_path().parent(), Some(dir.as_path()));
    assert_eq!(paths::schema_path().parent(), Some(dir.as_path()));
}
