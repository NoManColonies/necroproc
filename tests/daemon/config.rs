//! The config verbs' CLI faces: verify's three faces, the apply, the
//! discard and its themed refusals, the rescan rescue, the
//! does-nothing posture.

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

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
/// third) in its own temp dir — the dir guard riding the first leg.
fn config_verb_world(tag: &str) -> (TempDir, PathBuf, PathBuf) {
    let dir = temp_e2e_dir(&format!("necro116-{tag}-"));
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

/// THE CO-EXISTENCE REFUSAL, end to end: `env_file` beside
/// `env_files` on one process — the alias shares its field's slot,
/// so the parse refuses with serde's own `duplicate field` words.
/// The broken-verdict face carries them, exit non-zero.
#[test]
fn env_file_beside_env_files_refuses_at_config_verify() {
    let (dir, socket, config) = config_verb_world("dup-env");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The break: both keys on the runner.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        "  - name: runner\n    cmd: ",
        "  - name: runner\n    env_files: [./one.env]\n    env_file: ./two.env\n    cmd: ",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    let pending = wait_for_pending_where(&socket, |p| p["pending"]["status"] == "error");

    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(!output.status.success(), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("duplicate field"),
        "serde's own refusal, verbatim: {stderr}"
    );
    assert!(stderr.contains("env_files"), "the field named: {stderr}");
    // The daemon's ledger holds the same verdict (the event's words).
    let message = pending["pending"]["message"].as_str().expect("the verdict");
    assert!(message.contains("duplicate field"), "{message}");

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

// ── the deprecation registry's two surfaces ──
//
// The registry (config::deprecate) collects sightings at load; these
// pins are its voices. The daemon's boot warns each once; `config
// verify` renders them on both faces, exit 0 — warnings never fail
// the pre-flight. The summon pre-flight is the stated exemption (its
// message is the exec; the boot it starts warns in its own log).

/// The registry's fixture: a bootable one-process catalog whose
/// pre-spawn hook still speaks the deprecated alias — one sighting,
/// addressed `process '<name>' pre-spawn hook #1`. The name is the
/// caller's: the daemon log is append-shared per test process, so a
/// countable address needs a name no sibling test boots.
fn deprecation_world(tag: &str, name: &str) -> (TempDir, PathBuf, PathBuf) {
    let dir = temp_e2e_dir(&format!("necro90-{tag}-"));
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: {name}\n    cmd: /bin/true\n    pre_spawn:\n      - cmd: /usr/bin/true\n        stdout_as_env_bequest: true\n",
            socket.display()
        ),
    )
    .expect("write the legacy config");
    (dir, socket, config)
}

/// THE VERIFY VOICE, both faces: the deprecated alias renders as one
/// styled warning line beside the verdict — exit 0, the scriptable
/// law. No daemon: the file alone is judged. With one: the same local
/// lint (best-effort), the pending story rendered beside the warning.
#[test]
fn config_verify_renders_its_deprecations_on_both_faces() {
    let (dir, socket, config) = deprecation_world("verify", "web");

    // The NO-DAEMON face: the boot pipeline's sightings, one warning
    // line naming the address and the file, the clean verdict — exit 0.
    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        stdout.contains("process 'web' pre-spawn hook #1"),
        "the sighting addresses its hook: {stdout}"
    );
    assert!(stdout.contains("is deprecated"), "{stdout}");
    assert!(
        stdout.contains(config.display().to_string().as_str()),
        "the sighting names its file: {stdout}"
    );
    assert!(stdout.contains("config ok — nothing pending"), "{stdout}");
    assert_eq!(
        stdout.matches("is deprecated").count(),
        1,
        "one sighting, one line: {stdout}"
    );

    // The WITH-DAEMON face: the same file judged locally purely for
    // the deprecations, the pending story beside them.
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.contains("is deprecated"), "{stdout}");
    assert!(stdout.contains("config ok — nothing pending"), "{stdout}");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE BOOT VOICE: each sighting warns ONCE per boot, in the daemon's
/// own narration — the address and the teaching in one line. The boot
/// still succeeds: deprecated is a posture, not a refusal.
#[test]
fn the_daemon_boot_warns_each_deprecation_once() {
    let (dir, socket, config) = deprecation_world("boot-warn", "scribe");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let _ = post_json(&socket, "/shutdown", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "the daemon never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut log = daemon.stderr_log();
    log.extend_from_slice(&daemon.stdout_log());
    let log = String::from_utf8_lossy(&log).to_string();
    // The address is countable: 'scribe' boots nowhere else in the
    // suite, and the log is append-shared per test process — sibling
    // tests' own sightings never read as ours.
    assert_eq!(
        log.matches("process 'scribe' pre-spawn hook #1").count(),
        1,
        "one sighting, one warn per boot: {log}"
    );
    assert!(
        log.contains("`stdout_piped_to: env_bequest`"),
        "the warn teaches the write: {log}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE TOMBSTONE'S ROW (127.2): a `[server] scrollback:` line — the
/// old line count, which the engine cannot promise — is a sighting at
/// its own address, `server`, on both faces of `config verify`,
/// teaching the byte budget; and the file still boots: deprecated is
/// a posture, not a refusal, the old key sets nothing, and the boot
/// warns the row once.
#[test]
fn config_verify_renders_the_scrollback_tombstone_on_both_faces() {
    let dir = temp_e2e_dir("necro127-tombstone-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the legacy config");

    // THE NO-DAEMON FACE: the row renders, the verdict is clean.
    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        stdout.contains("`scrollback` is deprecated"),
        "the row speaks: {stdout}"
    );
    assert!(
        stdout.contains("write `scrollback_capacity:`"),
        "the row teaches the budget: {stdout}"
    );
    assert_eq!(
        stdout.matches("is deprecated").count(),
        1,
        "one sighting, one line: {stdout}"
    );
    assert!(stdout.contains("config ok — nothing pending"), "{stdout}");

    // THE WITH-DAEMON FACE: an old file still boots, the old key sets
    // nothing (the budget is the default), and the same row renders.
    let mark = std::fs::read(daemon_stdout_log()).unwrap_or_default().len();
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the old file boots");
    let (_, body) = get(&socket, "/screen");
    let geometry: serde_json::Value = serde_json::from_str(&body).expect("the geometry parses");
    assert_eq!(
        geometry["scrollback_capacity"],
        serde_json::json!(2 * 1024 * 1024),
        "the tombstone sets nothing — the default stands: {body}"
    );
    let boot = std::fs::read(daemon_stdout_log())
        .unwrap_or_default()
        .split_at(mark)
        .1
        .to_vec();
    let boot = String::from_utf8_lossy(&boot).into_owned();
    assert!(
        boot.contains("`scrollback` is deprecated"),
        "the boot warns the row: {boot}"
    );
    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.contains("`scrollback` is deprecated"), "{stdout}");
    assert_eq!(stdout.matches("is deprecated").count(), 1, "{stdout}");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The cwd-warning fixture: `deprecation_world`'s shape — a bootable
/// catalog whose instructions speak the ABSENCE. One process without
/// `cwd` (the implicit default judged on the process), one with two
/// presets of which a single one declares it (each preset judged on
/// itself), one with `cwd: ~` written bare (YAML's null — judged),
/// and the two taught home forms that silence it. The BASE is the
/// caller's and rides every name: the daemon log is append-shared per
/// test process, so a countable address needs names no sibling test
/// boots — two tests sharing the fixture share nothing else.
fn cwdless_world(tag: &str, base: &str) -> (TempDir, PathBuf, PathBuf) {
    let dir = temp_e2e_dir(&format!("necro117-{tag}-"));
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: {base}-lone\n    cmd: /bin/true\n  - name: {base}-shifty\n    presets:\n      - name: {base}-anchored\n        cmd: /bin/true\n        cwd: .\n      - name: {base}-inherited\n        cmd: /bin/true\n  - name: {base}-null\n    cmd: /bin/true\n    cwd: ~\n  - name: {base}-quoted\n    cmd: /bin/true\n    cwd: \"~\"\n  - name: {base}-var\n    cmd: /bin/true\n    cwd: $HOME\n",
            socket.display()
        ),
    )
    .expect("write the cwdless config");
    (dir, socket, config)
}

/// THE BOOT VOICE, THE ABSENCE: every cwd-less instruction warns ONCE
/// per boot, in the daemon's own narration — the implicit default on
/// the process, an explicit preset on itself — and a bare `~` is
/// YAML's null, judged at a real boot. The taught home forms stand
/// silent. The socket came up: a warning never refuses.
#[test]
fn the_daemon_boot_warns_each_cwdless_instruction_once() {
    let (dir, socket, config) = cwdless_world("boot-cwd", "drifter");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "a warning never refuses the boot");

    let _ = post_json(&socket, "/shutdown", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "the daemon never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut log = daemon.stderr_log();
    log.extend_from_slice(&daemon.stdout_log());
    let log = String::from_utf8_lossy(&log).to_string();
    // The addresses are countable: no other test boots a `drifter-*`
    // name, and the log is append-shared per test process — sibling
    // tests' own sightings never read as ours.
    assert_eq!(
        log.matches("process 'drifter-lone': declares no").count(),
        1,
        "the implicit default warns once: {log}"
    );
    assert_eq!(
        log.matches("process 'drifter-shifty' preset 'drifter-inherited': declares no")
            .count(),
        1,
        "the cwd-less preset warns once, on itself: {log}"
    );
    assert!(
        !log.contains("preset 'drifter-anchored': declares no"),
        "the declaring preset stays silent: {log}"
    );
    assert_eq!(
        log.matches("process 'drifter-null': declares no").count(),
        1,
        "a bare ~ is YAML's null — judged at a real boot: {log}"
    );
    assert!(
        !log.contains("process 'drifter-quoted': declares no")
            && !log.contains("process 'drifter-var': declares no"),
        "the taught home forms are declarations: {log}"
    );
    assert!(
        log.contains("where `PWD` points") && log.contains("\"~\""),
        "the warn teaches the fallback and the quoted form: {log}"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE VERIFY VOICE, THE ABSENCE: one styled line per cwd-less
/// instruction on BOTH faces — no daemon (the file alone is judged by
/// the boot pipeline) and with one (the same local lint beside the
/// pending story) — exit 0, a warning never refuses.
#[test]
fn config_verify_renders_the_cwd_warnings_on_both_faces() {
    let (dir, socket, config) = cwdless_world("verify-cwd", "prover");

    // The NO-DAEMON face: three sightings, three lines, the clean
    // verdict — exit 0.
    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(
        stdout.matches("declares no `cwd`").count(),
        3,
        "one line per cwd-less instruction: {stdout}"
    );
    assert!(
        stdout.contains("process 'prover-lone': declares no"),
        "the implicit default's line: {stdout}"
    );
    assert!(
        stdout.contains("preset 'prover-inherited': declares no"),
        "the preset's own line: {stdout}"
    );
    assert!(
        stdout.contains("process 'prover-null': declares no"),
        "the bare tilde's line: {stdout}"
    );
    assert!(stdout.contains("config ok — nothing pending"), "{stdout}");

    // The WITH-DAEMON face: the same lint, the same three lines.
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(
        stdout.matches("declares no `cwd`").count(),
        3,
        "the same three lines beside the daemon: {stdout}"
    );
    assert!(stdout.contains("config ok — nothing pending"), "{stdout}");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// RULE 4 (122) FALLEN on the wire: a top-level `env_files` beside
/// explicit `presets` PASSES the load again — `config verify` exits 0
/// (`config ok`), the pending lands as a plain PENDING (never the
/// error verdict), the conflict's words unspoken. The process list
/// rides every preset's instruction, its relative entries anchored at
/// the declaring file's directory.
#[test]
fn env_files_beside_presets_pass_config_verify() {
    let (dir, socket, config) = config_verb_world("envfiles-pass");

    // THE FILE THE WALK READS: beside the config — the declaring
    // file's directory, the anchor the load check shares (it reads
    // where the walk reads; a missing file fails the verify now,
    // never the later spawns).
    std::fs::write(dir.join("shared.env"), "SHARED=1\n")
        .expect("write the env file beside the config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The edit: the runner's launcher shorthand becomes an explicit
    // `presets` block — with a top-level `env_files` riding beside it
    // (its ONLY conflict field; the cmd/args lines are gone).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        "  - name: runner\n    cmd: ",
        "  - name: runner\n    env_files: [./shared.env]\n    presets:\n      - name: dev\n        cmd: runner-dev\n    # ",
    );
    let edited = edited.replace(
        "    args: [--stdout-text, runner-verse, --stdout-every, \"200\"]\n",
        "",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    let pending = wait_for_pending_where(&socket, |p| p["pending"]["status"] == "pending");

    // THE VERB'S FACE: exit 0, `config ok` — the load passed.
    let output = run_config_verb(&dir, &config, &["verify"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("config ok"), "the load passed: {stdout}");
    assert!(
        !stdout.contains("alongside explicit"),
        "the conflict's words unspoken: {stdout}"
    );
    // The daemon's ledger holds the same verdict — a PENDING, never
    // the error.
    let digest = pending["pending"]["digest"].as_str().expect("the digest");
    assert!(!digest.is_empty(), "a plain pending: {pending}");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
