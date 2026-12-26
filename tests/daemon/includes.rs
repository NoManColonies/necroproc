//! The composable config's E2Es: a split config boots and honors a
//! cross-file dependency (the pin's closure walks through the
//! include), an edit to an include file lands a pending (the composite
//! watch end-to-end), and siblings can depend on one another.

use std::path::PathBuf;

use crate::common::*;
use crate::helpers::*;

/// The split fixture: the root names the socket and `web`
/// (depends_on db); `db` lives in the INCLUDED file — the closure
/// walks across the file boundary.
fn split_world(tag: &str) -> (TempDir, PathBuf, PathBuf, PathBuf) {
    let dir = temp_e2e_dir(&format!("necroproc-e2e-include-{tag}-"));
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let root = dir.join("necroproc.yaml");
    std::fs::write(
        &root,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nincludes: [db.yaml]\n\nprocesses:\n  - name: web\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, web-up, --stdout-every, 200]\n        depends_on: [db]\n",
            socket.display()
        ),
    )
    .expect("write the root config");
    std::fs::write(
        dir.join("db.yaml"),
        format!(
            "processes:\n  - name: db\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, db-up, --stdout-every, 200]\n"
        ),
    )
    .expect("write the include");
    let include = dir.join("db.yaml");
    (dir, socket, root, include)
}

/// THE SPLIT BOOT: the daemon's catalog spans two files — the include's
/// process sits beside the root's — and the pin's dependency closure
/// walks the cross-file edge: one pin raises both. An edit to the
/// INCLUDE file then lands a pending (the composite watch: events are
/// triggers, the disk is the truth — the root's bytes never moved).
#[test]
fn a_split_config_boots_and_honors_a_cross_file_dep() {
    let (dir, socket, root, include) = split_world("boot");

    let mut command = spawn_daemon(&root, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE CATALOG SPANS THE FILES: both processes listed, the root's
    // beside the include's.
    wait_for_process(&socket, "web", |p| p["state"] == "idle");
    wait_for_process(&socket, "db", |p| p["state"] == "idle");

    // THE CROSS-FILE EDGE: one pin, two raises — web's closure flips
    // db (declared in the other file) through the same gate law as a
    // single-file world.
    let _ = post_json(&socket, "/pin", r#"{"names":["web"]}"#);
    wait_for_process(&socket, "web", |p| p["state"] == "alive");
    wait_for_process(&socket, "db", |p| p["state"] == "alive");

    // THE COMPOSITE WATCH, end-to-end: the include edits, the pending
    // lands (the no-op gate would have eaten an unchanged set), the
    // daemon runs on.
    let edited = std::fs::read_to_string(&include).expect("read the include");
    let edited = edited.replace("db-up", "db-up-2");
    std::fs::write(&include, edited).expect("rewrite the include");
    let pending = wait_for_pending(&socket);
    assert!(
        pending["pending"]["digest"].is_string(),
        "the include edit's pending: {pending}"
    );

    let _ = post_json(&socket, "/discard", "");
    let _ = post_json(&socket, "/shutdown", "");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn sibling_dependency_verifies_and_boots() {
    let dir = temp_e2e_dir("necroproc-e2e-include-hidden-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let root = dir.join("necroproc.yaml");
    let hermit = dir.join("hermit.yaml");
    let other = dir.join("other.yaml");
    std::fs::write(
        &root,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nincludes: [hermit.yaml, other.yaml]\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the root config");
    std::fs::write(
        &hermit,
        format!(
            "processes:\n  - name: hermit\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, hermit-up, --stdout-every, 200]\n        depends_on: [stranger]\n"
        ),
    )
    .expect("write the hiding include");
    std::fs::write(
        &other,
        format!(
            "processes:\n  - name: stranger\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, stranger-up, --stdout-every, 200]\n"
        ),
    )
    .expect("write the other file");

    let output = run_cli(
        &dir,
        &[
            "config",
            "verify",
            "--config",
            root.to_str().expect("utf-8 temp dir"),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let _daemon = Daemon::spawn(&mut spawn_daemon(&root, &[]));
    assert!(wait_for_socket(&socket));
    post_json(&socket, "/pin", r#"{"names":["hermit"]}"#);
    wait_for_process(&socket, "stranger", |p| p["state"] == "alive");
    wait_for_process(&socket, "hermit", |p| p["state"] == "alive");
    post_json(&socket, "/shutdown", "");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
