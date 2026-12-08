//! The composable config's E2Es: a split config boots and honors a
//! cross-file dependency (the pin's closure walks through the
//! include), an edit to an include file lands a pending (the composite
//! watch end-to-end), and the visibility refusal surfaces through
//! `config verify`'s no-daemon fallback, both absolute paths named.

use std::path::PathBuf;

use crate::common::*;
use crate::helpers::*;

/// The split fixture: the root names the socket and `web`
/// (depends_on db); `db` lives in the INCLUDED file — the closure
/// walks across the file boundary.
fn split_world(tag: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-include-{tag}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let root = dir.join("necroproc.yaml");
    std::fs::write(
        &root,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nincludes: [db.yaml]\n\nprocesses:\n  - name: web\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, web-up, --stdout-every, 200]\n        depends_on: [db]\n",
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

/// THE VISIBILITY REFUSAL THROUGH `verify`: a hidden edge — the dep
/// declared in a file the declaring file does not include — refuses
/// the boot pipeline, both absolute paths named.
#[test]
fn the_visibility_refusal_surfaces_through_verify() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-include-hidden-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let root = dir.join("necroproc.yaml");
    let hermit = dir.join("hermit.yaml");
    let other = dir.join("other.yaml");
    std::fs::write(
        &root,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nincludes: [hermit.yaml, other.yaml]\n\nprocesses: []\n",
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

    // THE NO-DAEMON FALLBACK: the boot pipeline over the file — the
    // same strokes a boot runs. The hidden edge refuses.
    let output = run_cli(
        &dir,
        &[
            "config",
            "verify",
            "--config",
            root.to_str().expect("utf-8 temp dir"),
        ],
    );
    assert!(!output.status.success(), "the hidden edge fails the verify");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not visible from"),
        "the visibility verdict: {stderr}"
    );
    assert!(
        stderr.contains("hermit.yaml") && stderr.contains("other.yaml"),
        "both absolute paths named: {stderr}"
    );

    // THE ROOT IS IMMUNE: the same edge declared at the ROOT (whose
    // closure is everything composed) passes — the law only bites
    // non-root files.
    std::fs::write(
        &root,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nincludes: [hermit.yaml, other.yaml]\n\nprocesses:\n  - name: front-door\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, front-up, --stdout-every, 200]\n        depends_on: [hermit, stranger]\n",
            socket.display()
        ),
    )
    .expect("rewrite the root config");
    std::fs::write(
        &hermit,
        format!(
            "processes:\n  - name: hermit\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, hermit-up, --stdout-every, 200]\n"
        ),
    )
    .expect("the hiding edge leaves the include");
    let output = run_cli(
        &dir,
        &[
            "config",
            "verify",
            "--config",
            root.to_str().expect("utf-8 temp dir"),
        ],
    );
    assert!(
        output.status.success(),
        "the root's closure covers everything: {:?} {stderr}",
        output.status
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("config ok — nothing pending"),
        "the clean face: {stdout}"
    );

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
