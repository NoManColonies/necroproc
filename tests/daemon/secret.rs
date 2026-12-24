//! The secret verbs against a REAL Secret Service: one private bus +
//! keyring per test ([`common::keyring`]), the real binary, the pipe
//! path. Linux-only — the harness speaks dbus-daemon. The verbs are
//! daemon-less: no daemon is needed to create, list, or delete; the
//! daemon's own face here is its boot beside an unreachable store —
//! the warn that still lets it serve.

use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::process::Output;
use std::process::Stdio;

use crate::common::keyring;

use crate::common::*;
use crate::helpers::*;

mod namespaces;
pub(crate) mod vault;

/// A `secret` verb as a child: the spawn_cli skeleton (scrubbed env,
/// the bus address riding the overrides) plus the value's pipe door —
/// `piped` feeds stdin then closes it; `None` hands the child a null
/// stdin (an instant EOF for the pipe path).
pub(crate) fn run_secret(
    env_overrides: &[(&str, &str)],
    args: &[&str],
    piped: Option<&str>,
) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_necroproc"));
    command
        .args(args)
        .env_clear()
        .env("HOME", "/tmp")
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", "/tmp")
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if piped.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    for (key, value) in env_overrides {
        command.env(key, value);
    }
    let mut child = command.spawn().expect("spawn the secret verb");
    if let Some(value) = piped {
        child
            .stdin
            .take()
            .expect("the verb's piped stdin")
            .write_all(value.as_bytes())
            .expect("pipe the value");
    }
    child.wait_with_output().expect("run the secret verb")
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// THE PIPE PATH, whole: create (the value piped), list, an
/// overwrite refusal without --force, the forced overwrite, the
/// empty value's refusal, delete, and the missing name's warning —
/// exit 0 even there. The help text rides the same run: the family's
/// contract with a reader, pinned beside the verb itself.
#[test]
fn the_pipe_path_creates_lists_and_deletes() {
    let keyring = keyring::raise("secret-pipe");
    let overrides = [("DBUS_SESSION_BUS_ADDRESS", keyring.address.as_str())];

    let help = run_secret(&overrides, &["secret", "create", "--help"], None);
    assert!(help.status.success(), "{}", stderr_of(&help));
    let stdout = stdout_of(&help);
    assert!(stdout.contains("types it once"), "{stdout}");
    assert!(stdout.contains("wiped"), "{stdout}");
    assert!(stdout.contains("--force"), "{stdout}");

    let created = run_secret(
        &overrides,
        &["secret", "create", "db-pass"],
        Some("s3cret\n"),
    );
    assert!(created.status.success(), "{}", stderr_of(&created));
    assert_eq!(stdout_of(&created), "secret db-pass created\n");

    let listed = run_secret(&overrides, &["secret", "list"], None);
    assert!(listed.status.success(), "{}", stderr_of(&listed));
    assert_eq!(stdout_of(&listed), "db-pass\n");

    // A pipe cannot answer the overwrite ask: without --force it
    // refuses, with it the update lands (the store updates in place,
    // the same one line spoken).
    let refused = run_secret(
        &overrides,
        &["secret", "create", "db-pass"],
        Some("newer\n"),
    );
    assert!(!refused.status.success(), "{}", stderr_of(&refused));
    assert!(
        stderr_of(&refused).contains("already exists"),
        "{}",
        stderr_of(&refused)
    );

    let forced = run_secret(
        &overrides,
        &["secret", "create", "db-pass", "--force"],
        Some("newer\n"),
    );
    assert!(forced.status.success(), "{}", stderr_of(&forced));
    // THE UPDATE'S QUIET TAIL: the overwrite IS an update — the probe
    // (no summon) finds no daemon here and the dim note rides the
    // created line, exit 0, the value landed.
    assert_eq!(
        stdout_of(&forced),
        "secret db-pass created\nno daemon is running — no restarts were asked\n"
    );

    // The empty piped value refuses — the one trailing newline an
    // `echo` adds is not a value.
    let empty = run_secret(
        &overrides,
        &["secret", "create", "other", "--force"],
        Some("\n"),
    );
    assert!(!empty.status.success(), "{}", stderr_of(&empty));
    assert!(stderr_of(&empty).contains("empty"), "{}", stderr_of(&empty));

    let deleted = run_secret(&overrides, &["secret", "delete", "db-pass"], None);
    assert!(deleted.status.success(), "{}", stderr_of(&deleted));
    assert_eq!(stdout_of(&deleted), "secret db-pass deleted\n");

    // The missing name: the styled warning's words, exit 0.
    let missing = run_secret(&overrides, &["secret", "delete", "db-pass"], None);
    assert!(
        missing.status.success(),
        "a missing secret is a warning, never a refusal"
    );
    assert!(
        stderr_of(&missing).contains("no secret named db-pass"),
        "{}",
        stderr_of(&missing)
    );

    let listed = run_secret(&overrides, &["secret", "list"], None);
    assert!(listed.status.success(), "{}", stderr_of(&listed));
    assert_eq!(stdout_of(&listed), "", "the store holds nothing");
}

/// THE UNREACHABLE STORE'S VOICE: the bus address aimed at nothing,
/// the verb refuses in words — unavailable, and (on Linux) the
/// remedy named.
#[test]
fn the_verbs_speak_the_unavailable_voice_without_a_reachable_store() {
    let overrides = [(
        "DBUS_SESSION_BUS_ADDRESS",
        "unix:path=/tmp/necroproc-no-such-bus",
    )];
    let refused = run_secret(
        &overrides,
        &["secret", "create", "db-pass"],
        Some("s3cret\n"),
    );
    assert!(!refused.status.success(), "{}", stdout_of(&refused));
    let stderr = stderr_of(&refused);
    assert!(stderr.contains("unavailable"), "{stderr}");
    assert!(stderr.contains("keyring-unlock"), "{stderr}");

    // The same voice on the delete's face: the store, not the name,
    // is what failed — never the missing-secret warning.
    let deleted = run_secret(&overrides, &["secret", "delete", "db-pass"], None);
    assert!(!deleted.status.success(), "{}", stdout_of(&deleted));
    assert!(
        stderr_of(&deleted).contains("unavailable"),
        "{}",
        stderr_of(&deleted)
    );
}

/// THE DAEMON'S NO-STORE BOOT: with the bus address aimed at
/// nothing, the platform store cannot install — the boot WARNS and
/// still serves. The store's absence never refuses a boot.
#[test]
fn the_daemon_boots_beside_an_unreachable_store_and_warns_it() {
    let dir = temp_e2e_dir("necroproc-e2e-secret-boot-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_config(&dir, &socket);

    let mut command = spawn_daemon(
        &config,
        &[(
            "DBUS_SESSION_BUS_ADDRESS",
            "unix:path=/tmp/necroproc-no-such-bus",
        )],
    );
    let mut daemon = Daemon::spawn(&mut command);
    assert!(
        wait_for_socket(&socket),
        "the boot proceeds without a store"
    );
    // The warn rides the daemon's tracing voice — the STDOUT log (the
    // appender's seat); the stderr log carries only direct error
    // lines.
    let log = String::from_utf8_lossy(&daemon.stdout_log()).into_owned();
    assert!(
        log.contains("unavailable"),
        "the boot's warn names the store: {log}"
    );
    drop(daemon);
}

/// An overwrite as a child: the args free (`--force`, `--restart`),
/// the socket env aiming the batch's probe, the value piped, no
/// terminal in the harness.
fn update_secret(
    env_overrides: &[(&str, &str)],
    args: &[&str],
    value: &str,
    socket: &std::path::Path,
) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_necroproc"));
    command
        .args(["secret", "create"])
        .args(args)
        .env_clear()
        .env("HOME", "/tmp")
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", "/tmp")
        .env("NECROPROC_SOCKET", socket.to_str().expect("utf-8"))
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::piped());
    for (key, value) in env_overrides {
        command.env(key, value);
    }
    let mut child = command.spawn().expect("spawn the update verb");
    child
        .stdin
        .take()
        .expect("the verb's piped stdin")
        .write_all(value.as_bytes())
        .expect("pipe the value");
    child.wait_with_output().expect("run the update verb")
}

/// One referencing config: the socket named, one process running
/// poltergeist's env-printer, the secret declared on the implicit
/// default's own list — the batch's one rider.
fn referencing_config(
    dir: &std::path::Path,
    socket: &std::path::Path,
    name: &str,
) -> std::path::PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: writer\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n    secrets:\n      - name: {name}\n        env: DB_PASS\n    on_restart:\n      - cmd: /bin/true\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    config
}

/// THE SKIP DOOR, whole: a piped overwrite prints the riders and
/// walks nothing — the pipe cannot answer the batch's ask, the value
/// stands updated, the reader keeps serving the old one (the fresh
/// read happens at a raise, and nothing raised).
#[test]
fn a_piped_overwrite_prints_the_riders_and_walks_nothing() {
    let keyring = keyring::raise("secret-batch-skip");
    let overrides = [("DBUS_SESSION_BUS_ADDRESS", keyring.address.as_str())];

    let created = run_secret(
        &overrides,
        &["secret", "create", "batch-pass"],
        Some("old\n"),
    );
    assert!(created.status.success(), "{}", stderr_of(&created));

    let dir = temp_e2e_dir("necro137-skip-");
    let socket = dir.join("daemon.sock");
    let config = referencing_config(&dir, &socket, "batch-pass");
    let mut command = spawn_daemon(&config, &overrides);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon answers");
    let _ = post_json(&socket, "/pin", r#"{"names":["writer"]}"#);
    wait_for_process(&socket, "writer", |p| p["state"] == "alive");
    wait_for_dump(&socket, "writer", "DB_PASS=old");

    let updated = update_secret(&overrides, &["batch-pass", "--force"], "new\n", &socket);
    assert!(updated.status.success(), "{}", stderr_of(&updated));
    let stdout = stdout_of(&updated);
    assert!(stdout.contains("secret batch-pass created"), "{stdout}");
    assert!(
        stdout.contains("writer (default)"),
        "the rider list speaks: {stdout}"
    );
    assert!(!stdout.contains("restarted"), "no walk rode: {stdout}");

    // THE READER UNWALKED: the same attempt still serves, the old
    // value on the glass, the restarts counter at zero.
    let dump = wait_for_dump(&socket, "writer", "DB_PASS=old");
    assert!(dump.contains("DB_PASS=old"), "the old value still serves");
    assert!(!dump.contains("on-restart"), "{dump}");
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "writer")["restarts"],
        0,
        "the batch skipped"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE WALKS LAND: `--restart` assumes yes even to a pipe — the
/// rider list speaks, the restart verb's own rite rides the reader
/// (the attempt line, the fresh read at raise), and THE VALUE
/// ROTATES: the new attempt's glass carries the new value.
#[test]
fn a_piped_overwrite_with_restart_walks_the_rider_and_the_value_rotates() {
    let keyring = keyring::raise("secret-batch-walk");
    let overrides = [("DBUS_SESSION_BUS_ADDRESS", keyring.address.as_str())];

    let created = run_secret(
        &overrides,
        &["secret", "create", "batch-pass"],
        Some("old\n"),
    );
    assert!(created.status.success(), "{}", stderr_of(&created));

    let dir = temp_e2e_dir("necro137-walk-");
    let socket = dir.join("daemon.sock");
    let config = referencing_config(&dir, &socket, "batch-pass");
    let mut command = spawn_daemon(&config, &overrides);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon answers");
    let _ = post_json(&socket, "/pin", r#"{"names":["writer"]}"#);
    wait_for_process(&socket, "writer", |p| p["state"] == "alive");
    wait_for_dump(&socket, "writer", "DB_PASS=old");

    let updated = update_secret(
        &overrides,
        &["batch-pass", "--force", "--restart"],
        "new\n",
        &socket,
    );
    assert!(updated.status.success(), "{}", stderr_of(&updated));
    let stdout = stdout_of(&updated);
    assert!(stdout.contains("secret batch-pass created"), "{stdout}");
    assert!(
        stdout.contains("writer (default)"),
        "the rider list speaks: {stdout}"
    );
    assert!(
        stdout.contains("writer restarted (attempt 2)"),
        "the walk's attempt line speaks: {stdout}"
    );

    // THE ROTATION: the walk re-raised with the fresh read — the new
    // value on the glass, the attempt counter telling one walk.
    let dump = wait_for_dump(&socket, "writer", "DB_PASS=new");
    assert!(dump.contains("on-restart #1 ok"), "{dump}");
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "writer")["restarts"],
        1,
        "exactly one walk rode"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DAEMON-DOWN QUIET: nothing listening, nothing asked (ruled —
/// no summon, no prompt) — the dim note rides stdout beside the
/// created line, exit 0, the value landed, and no daemon was raised
/// to answer.
#[test]
fn an_update_beside_no_daemon_skips_the_batch_quietly() {
    let keyring = keyring::raise("secret-batch-dark");
    let overrides = [("DBUS_SESSION_BUS_ADDRESS", keyring.address.as_str())];

    let created = run_secret(
        &overrides,
        &["secret", "create", "lonely-pass"],
        Some("old\n"),
    );
    assert!(created.status.success(), "{}", stderr_of(&created));

    let dir = temp_e2e_dir("necro137-dark-");
    let socket = dir.join("never.sock");
    let updated = update_secret(
        &overrides,
        &["lonely-pass", "--force", "--restart"],
        "new\n",
        &socket,
    );
    assert!(
        updated.status.success(),
        "exit 0 — the update stands: {}",
        stderr_of(&updated)
    );
    let stdout = stdout_of(&updated);
    assert!(stdout.contains("secret lonely-pass created"), "{stdout}");
    assert!(stdout.contains("no daemon is running"), "{stdout}");
    assert!(!socket.exists(), "nothing was raised");

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE OLD DAEMON'S QUIET: the pre-upgrade fixture serves no
/// references route — the GET's 404 lands on the same quiet face, the
/// route named, exit 0, the value landed.
#[test]
fn an_update_beside_an_old_daemon_skips_the_batch_quietly() {
    let keyring = keyring::raise("secret-batch-old");
    let overrides = [("DBUS_SESSION_BUS_ADDRESS", keyring.address.as_str())];

    let created = run_secret(
        &overrides,
        &["secret", "create", "aged-pass"],
        Some("old\n"),
    );
    assert!(created.status.success(), "{}", stderr_of(&created));

    let dir = temp_e2e_dir("necro137-old-");
    let socket = dir.join("fixture.sock");
    spawn_version_fixture(&socket);
    assert!(wait_for_socket(&socket), "the fixture answers");

    let updated = update_secret(
        &overrides,
        &["aged-pass", "--force", "--restart"],
        "new\n",
        &socket,
    );
    assert!(
        updated.status.success(),
        "exit 0 — the update stands: {}",
        stderr_of(&updated)
    );
    let stdout = stdout_of(&updated);
    assert!(stdout.contains("secret aged-pass created"), "{stdout}");
    assert!(stdout.contains("predates"), "{stdout}");

    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
