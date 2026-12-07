//! The version mismatch checker, end to end: the stale-daemon fixture
//! (tests/common — a REAL axum server on a REAL UDS, a fixture not a
//! mock), the CLI verb speaking over it, the warning's face, the
//! shutdown skip, the matched world's silence.

use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The CLI against a STALE daemon: the connect lands (the fixture
/// answers), the version rides home — the warning speaks the fact and
/// the remedy's two commands, and the verb still COMPLETES (the
/// warning is SOFT, never a gate): the status tree renders, exit 0.
#[test]
fn a_stale_daemon_warns_the_cli_and_the_verb_completes() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-v-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("fixture.sock");
    spawn_version_fixture(&socket);
    // The client aims at the fixture socket by env (the env layer's
    // top rung); no config exists — the first probe ANSWERS, so no
    // summon ever fires.
    let started = Instant::now();
    let output = run_cli_env(
        &dir,
        &["status"],
        &[("NECROPROC_SOCKET", socket.to_str().expect("utf-8"))],
    );
    let elapsed = started.elapsed();

    assert!(
        output.status.success(),
        "the warning is SOFT — the verb completes: {:?}",
        output.status
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("No processes configured"),
        "the verb's own face, whole: {stdout}"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("version mismatch") && stderr.contains("0.0.1"),
        "the fact names the daemon's version: {stderr}"
    );
    assert!(
        stderr.contains("necroproc shutdown") && stderr.contains("necroproc status"),
        "the remedy's two commands, bare (no --config held): {stderr}"
    );
    assert!(
        !stderr.contains("--config"),
        "no arg to inline — both commands are bare: {stderr}"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "no burned window on a live fixture: {elapsed:?}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// THE SHUTDOWN SKIP: the warning never gates its own remedy — the
/// shutdown verb against the SAME stale daemon speaks NO version
/// warning (the stderr stays clean), and the shutdown completes.
#[test]
fn the_warning_never_gates_its_own_remedy() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-v-shut-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("fixture.sock");
    spawn_version_fixture(&socket);
    let env = [("NECROPROC_SOCKET", socket.to_str().expect("utf-8"))];

    let output = run_cli_env(&dir, &["shutdown"], &env);
    assert!(
        output.status.success(),
        "the shutdown completes: {output:?}"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("version mismatch"),
        "the one skip: no warning on the remedy: {stderr}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("daemon shut down"),
        "the shutdown's own face: {stdout}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// THE MATCHED WORLD'S SILENCE: a live daemon answering its own
/// version boots the verb SILENT — no version warning, the tree
/// renders. (The real daemon, the real raise.)
#[test]
fn a_matched_daemon_boots_the_verb_silent() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-v-match-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::write(
        config_dir.join("necroproc.yaml"),
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the xdg config");

    let mut command = spawn_daemon(
        &config_dir.join("necroproc.yaml"),
        // The config's parent is the nested XDG dir — HOME stays the
        // temp root (the daemon's runtime paths anchor there, the
        // socket where the client's own discovery finds it).
        &[("HOME", dir.to_str().expect("utf-8"))],
    );
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon rises");

    let output = run_cli(&dir, &["status"]);
    assert!(output.status.success(), "the verb completes: {output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("version mismatch"),
        "the matched world is silent: {stderr}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("No processes configured"),
        "the tree renders: {stdout}"
    );
    std::fs::remove_dir_all(&dir).ok();
}
