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

/// A `secret` verb as a child: the spawn_cli skeleton (scrubbed env,
/// the bus address riding the overrides) plus the value's pipe door —
/// `piped` feeds stdin then closes it; `None` hands the child a null
/// stdin (an instant EOF for the pipe path).
fn run_secret(env_overrides: &[(&str, &str)], args: &[&str], piped: Option<&str>) -> Output {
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
    assert_eq!(stdout_of(&forced), "secret db-pass created\n");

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
