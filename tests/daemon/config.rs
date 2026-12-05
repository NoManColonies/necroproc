//! The config verbs' CLI faces: verify's three faces, the apply, the
//! discard and its themed refusals, the rescan rescue, the
//! does-nothing posture.

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use crate::common::*;
use crate::helpers::*;

// ── the config verb family: verify, apply, discard, rescan ──
//
// The verbs ride the REAL binary as a child process against the REAL
// daemon (the config endpoints' client face). The daemon-bound four
// share the does-nothing posture: one probe, no summon — no daemon,
// the note, exit 0, nothing rose. `verify` is the family's one
// fallback (the file alone is judged by the boot pipeline). The
// rescan is the accidental-discard rescue: the ledger's discard never
// moves the no-op gate's baseline, so the manual stroke re-derives
// exactly what was dropped.

/// A CLI run of one config-family verb against the test's config.
fn run_config_verb(home: &Path, config: &Path, args: &[&str]) -> std::process::Output {
    let mut argv = vec!["config"];
    argv.extend_from_slice(args);
    argv.push("--config");
    argv.push(config.to_str().expect("utf-8 temp dir"));
    run_cli(home, &argv)
}

/// The family's shared fixture: the ledger config (runner, idler,
/// third) in its own temp dir.
fn config_verb_world(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("necro116-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);
    (dir, socket, config)
}

/// `config verify`'s first two faces against a live daemon: NONE
/// (valid, nothing pending) and PENDING (valid, the digest) — both
/// exit 0, the scriptable law.
#[test]
fn config_verify_reports_the_none_and_pending_faces() {
    let (dir, socket, config) = config_verb_world("verify-faces");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // NONE: the boot config is respected, nothing awaits.
    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("config ok — nothing pending"),
        "the none face: {stdout}"
    );

    // PENDING: the edit lands, the digest rides the face.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("runner-verse", "runner-verse-2");
    std::fs::write(&config, edited).expect("rewrite the config");
    let pending = wait_for_pending(&socket);
    let digest = pending["pending"]["digest"].as_str().expect("the digest");

    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("a change is pending") && stdout.contains(digest),
        "the pending face names the digest {digest}: {stdout}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `config verify`'s ERROR face: a broken file's pending speaks the
/// loader's verdict VERBATIM on stderr and exits NON-ZERO — the same
/// text the `ConfigChanged` event carried.
#[test]
fn config_verify_speaks_the_broken_verdict_verbatim() {
    let (dir, socket, config) = config_verb_world("verify-error");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The break: a junk field in a process (the peekable client
    // surface still resolves the socket, so the verb reaches the
    // daemon and the daemon's ledger holds the full verdict).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        "  - name: runner\n    cmd: ",
        "  - name: runner\n    junk_field: 1\n    cmd: ",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    let pending = wait_for_pending_where(&socket, |p| p["pending"]["status"] == "error");
    let message = pending["pending"]["message"].as_str().expect("the verdict");

    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(message),
        "the verdict verbatim on stderr: {stderr}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `config verify` with NO daemon: the file alone is judged by the
/// boot pipeline — a valid file is the clean face (exit 0), a broken
/// file speaks its verdict and exits non-zero. Nothing summoned.
#[test]
fn config_verify_without_a_daemon_judges_the_file_alone() {
    let (dir, socket, config) = config_verb_world("verify-solo");

    // Valid file, no daemon: the clean face.
    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("config ok — nothing pending"),
        "the file-alone verdict: {stdout}"
    );

    // The broken file: the loader's verdict, exit non-zero.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        "  - name: runner\n    cmd: ",
        "  - name: runner\n    junk_field: 1\n    cmd: ",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown field"), "the verdict: {stderr}");

    // NOTHING rose to answer either run.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!socket.exists(), "verify never summons a daemon");

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `config apply` through the verb: the diff runs over the catalog —
/// the receipt names the digest and every non-empty class, the
/// pending is spent, and a running execution change really restarted
/// in place (the fresh verse on screen).
#[test]
fn config_apply_runs_the_diff_through_the_verb() {
    let (dir, socket, config) = config_verb_world("apply-verb");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["runner"]}"#);
    wait_for_process(&socket, "runner", |p| p["state"] == "alive");
    wait_for_dump(&socket, "runner", "runner-verse");

    // The edit: a running execution change (runner's verse) and a
    // rename (third → newcomer: a release + an install).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("runner-verse", "runner-verse-2");
    let edited = edited.replace("  - name: third\n", "  - name: newcomer\n");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);

    let output = run_config_verb(&dir, &config, &["apply"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("config applied (digest"),
        "the receipt: {stdout}"
    );
    assert!(stdout.contains("released: third"), "the release: {stdout}");
    assert!(
        stdout.contains("restarted: runner"),
        "the restart: {stdout}"
    );
    assert!(stdout.contains("added: newcomer"), "the install: {stdout}");

    // The pending is spent; the restart really happened.
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains(r#""none""#), "the pending spent: {body}");
    wait_for_dump(&socket, "runner", "runner-verse-2");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `config discard` through the verb: the pending is thrown away (the
/// file untouched), and the family's 409s — apply and discard with
/// nothing pending — render as the themed refusal, exit non-zero.
#[test]
fn config_discard_runs_through_the_verb_and_the_refusals_are_themed() {
    let (dir, socket, config) = config_verb_world("discard-verb");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The 409 with nothing pending: the themed refusal, exit 1.
    let output = run_config_verb(&dir, &config, &["apply"]);
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no pending config change"),
        "apply's refusal: {stderr}"
    );

    // The discard through the verb: exit 0, the pending spent.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("idler-verse", "idler-verse-2");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let output = run_config_verb(&dir, &config, &["discard"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("config change discarded"), "{stdout}");
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains(r#""none""#), "the pending spent: {body}");

    // The second discard: the same themed refusal.
    let output = run_config_verb(&dir, &config, &["discard"]);
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no pending config change"),
        "discard's refusal: {stderr}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE ACCIDENTAL-DISCARD RESCUE: a pending discarded by accident is
/// re-derived by `config rescan` — the SAME digest — and the rescued
/// pending is appliable through the verb. The ledger's law end to
/// end: the discard never moves the no-op gate's baseline.
#[test]
fn config_rescan_rescues_a_discarded_pending() {
    let (dir, socket, config) = config_verb_world("rescan-rescue");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The edit, the pending, the accidental discard.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("runner-verse", "runner-verse-2");
    std::fs::write(&config, edited).expect("rewrite the config");
    let pending = wait_for_pending(&socket);
    let digest = pending["pending"]["digest"].as_str().expect("the digest");
    let output = run_config_verb(&dir, &config, &["discard"]);
    assert!(output.status.success(), "{:?}", output.status);
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains(r#""none""#), "discarded: {body}");

    // THE RESCUE: the same pending, the same digest.
    let output = run_config_verb(&dir, &config, &["rescan"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("a change is pending") && stdout.contains(digest),
        "the rescue re-derives {digest}: {stdout}"
    );

    // The rescued pending is appliable — the loop closes.
    let output = run_config_verb(&dir, &config, &["apply"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("config applied"), "{stdout}");
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains(r#""none""#), "the pending spent: {body}");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The in-sync silence: a rescan with nothing new answers the clean
/// face and announces NOTHING on the lifecycle hub — the watcher's
/// own no-op gate, firing for the manual stroke.
#[test]
fn config_rescan_in_sync_is_silent() {
    let (dir, socket, config) = config_verb_world("rescan-silent");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The lifecycle stream listens BEFORE the stroke.
    let (mut stream, _) = open_sse(&socket, "/sse/events");

    let output = run_config_verb(&dir, &config, &["rescan"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("config ok — nothing pending"),
        "the in-sync face: {stdout}"
    );

    // SILENCE: no `config_changed` rode the hub (the daemon respects
    // the file; the gate answers none). The house nothing-happens
    // window, then the tolerant reader.
    std::thread::sleep(Duration::from_millis(900));
    let frame = read_frame_tolerant(&mut stream);
    assert!(
        !matches!(&frame, Some(text) if text.contains("config_changed")),
        "the in-sync rescan announced nothing: {frame:?}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A discarded ERROR pending is rescued verbatim: the rescan
/// re-derives the broken file's verdict — the same loader's words —
/// and the daemon's pending face shows the error again.
#[test]
fn config_rescan_rescues_a_discarded_error_pending() {
    let (dir, socket, config) = config_verb_world("rescan-error");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The break, the error pending, the discard.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        "  - name: runner\n    cmd: ",
        "  - name: runner\n    junk_field: 1\n    cmd: ",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending_where(&socket, |p| p["pending"]["status"] == "error");
    let output = run_config_verb(&dir, &config, &["discard"]);
    assert!(output.status.success(), "{:?}", output.status);
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains(r#""none""#), "discarded: {body}");

    // THE RESCUE: the verdict re-derives — exit non-zero, the loader's
    // words verbatim, the error pending back in the slot.
    let output = run_config_verb(&dir, &config, &["rescan"]);
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown field"), "the verdict: {stderr}");
    let (_, body) = get(&socket, "/config/pending");
    assert!(
        body.contains(r#""error""#) && body.contains("unknown field"),
        "the error pending re-derived: {body}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE ORPHAN TRIPWIRE: apply, discard, rescan, and shutdown with NO
/// daemon all do nothing — the note, exit 0 — and NOTHING is summoned
/// (the socket never appears; the auto-summon is skipped by law).
#[test]
fn the_family_and_shutdown_without_a_daemon_summon_nothing() {
    let (dir, socket, config) = config_verb_world("orphan");

    for args in [["apply"], ["discard"], ["rescan"]] {
        let output = run_config_verb(&dir, &config, &args);
        assert!(output.status.success(), "{args:?}: {:?}", output.status);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("no daemon is running"),
            "{args:?} does nothing, themed: {stdout}"
        );
    }
    // The same shape for shutdown — the verb family's fourth member.
    let output = run_cli(
        &dir,
        &["shutdown", "--config", config.to_str().expect("utf-8")],
    );
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("no daemon is running"),
        "shutdown does nothing, themed: {stdout}"
    );

    // NOTHING rose: the socket never appears after a settle window.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!socket.exists(), "the family never summons a daemon");

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
