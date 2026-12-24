//! The injection, end to end (132): the REAL keychain (one private
//! bus + keyring per test, 131's guard), the REAL binary pair — the
//! CLI stores, the daemon reads, the child's env carries the value.
//! Linux-only — the harness speaks dbus-daemon. The needles: the
//! duplicate's silent loss, the missing name's refusal (no hook
//! speaking over it), the hook's isolation, the teardown load
//! refusal, the apply's in-place restart, and the unreachable
//! store's voice.

use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::process::Output;
use std::process::Stdio;

use crate::common::keyring;

use crate::common::*;
use crate::helpers::*;
use crate::secret::vault::fixture_on;

#[test]
fn rotation_only_restarts_readers_of_the_selected_namespace() {
    use crate::secret::run_secret;
    let ring = keyring::raise("secret-ns");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    for payload in [
        r#"{"version":2,"namespace":"default","secrets":{"db":"plain"}}"#,
        r#"{"version":2,"namespace":"prod","secrets":{"db":"live"}}"#,
    ] {
        assert!(
            run_secret(&env, &["secret", "import"], Some(payload))
                .status
                .success()
        );
    }
    let dir = temp_e2e_dir("secret-ns-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let cmd = env!("CARGO_BIN_EXE_poltergeist");
    let mut yaml = format!("server:\n  socket: {}\nprocesses:\n", socket.display());
    for (name, ns) in [
        ("local", ""),
        ("remote", ", namespace: prod"),
        ("missing", ", namespace: absent"),
    ] {
        yaml.push_str(&format!("  - name: {name}\n    cmd: {cmd}\n    args: [--print-env, --stdout-text, heartbeat, --stdout-every, '200']\n    secrets: [{{name: db, env: DB_PASS{ns}}}]\n"));
        if name == "local" {
            // A hook reads prod independently and never joins the reader walk.
            yaml.push_str("    pre_spawn:\n      - cmd: /usr/bin/env\n        secrets: [{name: db, namespace: prod, env: HOOK_PASS}]\n");
        }
    }
    std::fs::write(&config, yaml).unwrap();
    let mut daemon = Daemon::spawn(&mut spawn_daemon(&config, &env));
    assert!(wait_for_socket(&socket));
    post_json(&socket, "/pin", r#"{"names":["local","remote"]}"#);
    wait_for_dump(&socket, "local", "DB_PASS=plain");
    wait_for_dump(&socket, "local", "HOOK_PASS=live");
    wait_for_dump(&socket, "remote", "DB_PASS=live");
    post_json(&socket, "/pin", r#"{"names":["missing"]}"#);
    wait_for_dump(&socket, "missing", "secret absent/db");
    let (_, body) = get(&socket, "/describe");
    assert!(body.contains("\"prod/db\"") && !body.contains("\"live\""));
    let local = summary(&processes(&socket), "local")["pid"].clone();
    let rotated = run_secret(
        &[env[0], ("NECROPROC_SOCKET", socket.to_str().unwrap())],
        &[
            "secret",
            "create",
            "db",
            "-n",
            "prod",
            "--force",
            "--restart",
        ],
        Some("fresh"),
    );
    assert!(rotated.status.success(), "{}", stderr_of(&rotated));
    assert!(!String::from_utf8_lossy(&rotated.stdout).contains("local (default)"));
    wait_for_dump(&socket, "remote", "DB_PASS=fresh");
    assert_eq!(summary(&processes(&socket), "local")["pid"], local);
    // Change only the process reference's namespace and apply in place.
    let edited = std::fs::read_to_string(&config)
        .unwrap()
        .replace("env: DB_PASS}", "env: DB_PASS, namespace: prod}");
    std::fs::write(&config, edited).unwrap();
    wait_for_pending(&socket);
    assert!(post_json(&socket, "/config/apply", "").0.contains("200"));
    wait_for_dump(&socket, "local", "DB_PASS=fresh");
    assert_eq!(summary(&processes(&socket), "local")["restarts"], 1);
    post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A `secret create` as a child: the scrubbed-env skeleton, the bus
/// address riding the overrides, the value piped (the CLI's pipe
/// door — no terminal in the harness).
fn create_secret(env_overrides: &[(&str, &str)], name: &str, value: &str) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_necroproc"));
    command
        .args(["secret", "create", name])
        .env_clear()
        .env("HOME", "/tmp")
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", "/tmp")
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::piped());
    for (key, value) in env_overrides {
        command.env(key, value);
    }
    let mut child = command.spawn().expect("spawn the secret verb");
    child
        .stdin
        .take()
        .expect("the verb's piped stdin")
        .write_all(value.as_bytes())
        .expect("pipe the value");
    child.wait_with_output().expect("run the secret verb")
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// One injection config: the socket named, one process running
/// poltergeist's env-printer, the secret list and the duplicate
/// literal named by the caller.
fn injection_config(
    dir: &std::path::Path,
    socket: &std::path::Path,
    name: &str,
    secrets: &str,
    extra: &str,
) -> std::path::PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: {name}\n    cmd: {poltergeist}\n    args: [--print-env, --stdout-text, heartbeating, --stdout-every, \"200\"]\n    cwd: .\n{extra}{secrets}",
            socket.display()
        ),
    )
    .expect("write the temp config");
    config
}

/// THE INJECTION, WHOLE: the CLI stores under the private bus, the
/// daemon reads at the raise, the child's env carries the VALUE —
/// and the duplicate literal of the same name lost SILENTLY (ruled).
/// The value never rides a log line.
#[test]
fn the_process_reads_the_keychain_and_the_secret_wins_a_duplicate() {
    let keyring = keyring::raise("secret-inject");
    let overrides = [("DBUS_SESSION_BUS_ADDRESS", keyring.address.as_str())];

    let created = create_secret(&overrides, "e2e-pass", "s3cret-e2e\n");
    assert!(created.status.success(), "{}", stderr_of(&created));

    let dir = temp_e2e_dir("necro132-inject-");
    let socket = dir.join("daemon.sock");
    let config = injection_config(
        &dir,
        &socket,
        "injector",
        "    secrets:\n      - name: e2e-pass\n        env: DB_PASS\n",
        "    env:\n      DB_PASS: literal\n",
    );

    let mut command = spawn_daemon(&config, &overrides);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["injector"]}"#);
    wait_for_process(&socket, "injector", |p| p["state"] == "alive");

    // THE VALUE ARRIVES: the keychain's value, not the literal's —
    // the duplicate lost without a word.
    let dump = wait_for_dump(&socket, "injector", "DB_PASS=s3cret-e2e");
    assert!(
        !dump.contains("DB_PASS=literal"),
        "the secret wins the duplicate silently: {dump}"
    );

    // THE VALUE NEVER SPEAKS: the daemon's own log carries no copy.
    let log = String::from_utf8_lossy(&daemon.stdout_log()).into_owned();
    assert!(
        !log.contains("s3cret-e2e"),
        "the value never rides a log line"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE MISSING NAME: the validation read refuses the raise BEFORE
/// any hook speaks — `crashed — spawn failed`, the banner naming the
/// secret, and no pre-spawn separator anywhere on the glass.
#[test]
fn a_missing_secret_refuses_the_raise_and_no_hook_speaks() {
    let keyring = keyring::raise("secret-missing");
    let overrides = [("DBUS_SESSION_BUS_ADDRESS", keyring.address.as_str())];
    // The name exists only in a stale legacy credential.
    assert!(
        create_secret(&overrides, "other", "existing")
            .status
            .success()
    );
    fixture_on(&keyring.address, "seed");

    let dir = temp_e2e_dir("necro132-missing-");
    let socket = dir.join("daemon.sock");
    let config = injection_config(
        &dir,
        &socket,
        "missing",
        "    secrets:\n      - name: legacy\n        env: DB_PASS\n",
        "    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo hook spoke\"]\n",
    );

    let mut command = spawn_daemon(&config, &overrides);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["missing"]}"#);
    wait_for_process(&socket, "missing", |p| {
        p["state"].get("crashed") == Some(&serde_json::json!("spawn_failed"))
    });

    // THE BANNER NAMES THE SECRET — and no hook banner precedes it:
    // the validation read runs before the birth gate and the walk.
    let dump = wait_for_dump(&socket, "missing", "secret legacy");
    assert!(
        dump.contains("failed (secret legacy"),
        "the banner names the secret: {dump}"
    );
    assert!(
        !dump.contains("hook spoke") && !dump.contains("pre_spawn #1"),
        "no hook speaks over a missing secret: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn migration_during_birth_keeps_the_process_snapshot_but_refreshes_each_hook() {
    let ring = keyring::raise("vault-birth");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    fixture_on(&ring.address, "seed");
    let dir = temp_e2e_dir("vault-birth-");
    let socket = dir.join("daemon.sock");
    let config = injection_config(
        &dir,
        &socket,
        "snapshot",
        "    secrets:\n      - {name: legacy, env: FIRST}\n      - {name: legacy, env: SECOND}\n",
        r#"    pre_spawn:
      - cmd: /bin/sh
        args: [-c, 'printf before=; printenv TOKEN; timeout 9 sh -c "until [ -f proceed ]; do sleep 0.05; done"']
        secrets: [{name: legacy, env: TOKEN}]
      - cmd: /bin/sh
        args: [-c, 'printf after=; printenv TOKEN']
        secrets: [{name: legacy, env: TOKEN}]
"#,
    );
    let mut command = spawn_daemon(&config, &env);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let pin_socket = socket.clone();
    let pin =
        std::thread::spawn(move || post_json(&pin_socket, "/pin", r#"{"names":["snapshot"]}"#));
    wait_for_dump(&socket, "snapshot", "before=old");
    assert!(
        crate::secret::run_secret(&env, &["secret", "migrate"], None)
            .status
            .success()
    );
    assert!(
        crate::secret::run_secret(
            &env,
            &["secret", "create", "legacy", "--force"],
            Some("new")
        )
        .status
        .success()
    );
    std::fs::write(dir.join("proceed"), "").unwrap();
    pin.join().unwrap();
    wait_for_process(&socket, "snapshot", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "snapshot", "SECOND=old");
    assert!(
        dump.contains("FIRST=old") && dump.contains("after=new"),
        "{dump}"
    );
    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(dir).unwrap();
}

/// THE HOOK'S ISOLATION: a process and its pre-spawn hook each
/// declare their own — the hook sees ITS value (and a fallback-free
/// absence where the process's would be), the process's env carries
/// the process's.
#[test]
fn a_pre_spawn_hook_sees_its_own_secret_and_never_the_processs() {
    let keyring = keyring::raise("secret-hook");
    let overrides = [("DBUS_SESSION_BUS_ADDRESS", keyring.address.as_str())];
    for (name, value) in [("hook-pass", "hush-hook"), ("proc-pass", "loud-proc")] {
        let created = create_secret(&overrides, name, &format!("{value}\n"));
        assert!(created.status.success(), "{}", stderr_of(&created));
    }

    let dir = temp_e2e_dir("necro132-hook-");
    let socket = dir.join("daemon.sock");
    let config = injection_config(
        &dir,
        &socket,
        "isolated",
        "    secrets:\n      - name: proc-pass\n        env: PROC_SECRET\n",
        "    env:\n      PROC_SECRET: fallback\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"echo hook_sees=${HOOK_SECRET:-none} proc_sees=${PROC_SECRET:-none}\"]\n        secrets:\n          - name: hook-pass\n            env: HOOK_SECRET\n",
    );

    let mut command = spawn_daemon(&config, &overrides);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["isolated"]}"#);
    wait_for_process(&socket, "isolated", |p| p["state"] == "alive");

    let dump = wait_for_dump(&socket, "isolated", "PROC_SECRET=loud-proc");
    // THE HOOK'S LINE, exact: its own value arrived, and where the
    // process's env var stands the hook sees the LITERAL — the
    // process's env layer is the hook's base (the standing env law),
    // the SECRET's value is what never reaches it. THE CHILD'S OWN
    // LINE IS THE WAIT MARKER: the hook's line lands before the
    // child's env block prints, so waiting on the block's line makes
    // every judge's line already on the glass.
    assert!(
        dump.contains("hook_sees=hush-hook proc_sees=fallback"),
        "the hook's line speaks the isolation: {dump}"
    );
    assert!(
        !dump.contains("proc_sees=loud-proc"),
        "the process's secret value never reaches the hook: {dump}"
    );
    assert!(
        dump.contains("PROC_SECRET=loud-proc"),
        "the process's own env carries its value: {dump}"
    );
    assert!(
        !dump.contains("PROC_SECRET=fallback"),
        "the secret wins the duplicate silently: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE TEARDOWN REFUSAL AT LOAD: a `postmortem` entry carrying
/// `secrets` refuses the BOOT — the socket never rises, the daemon's
/// words name the list and the hook.
#[test]
fn a_postmortem_secrets_field_refuses_the_boot() {
    let dir = temp_e2e_dir("necro132-teardown-");
    let socket = dir.join("daemon.sock");
    let config = injection_config(
        &dir,
        &socket,
        "haunted",
        "",
        "    postmortem:\n      - cmd: /bin/sh\n        args: [-c, \"echo requiem\"]\n        secrets:\n          - name: hook-pass\n            env: HOOK_SECRET\n",
    );

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    // THE REFUSAL: the boot fails fast at the load gate — the socket
    // never rises.
    std::thread::sleep(std::time::Duration::from_millis(2500));
    assert!(
        !socket.exists(),
        "a teardown hook's secrets refuse the boot: the socket never rose"
    );
    let stderr = String::from_utf8_lossy(&daemon.stderr_log()).into_owned();
    assert!(
        stderr.contains("teardown hooks load no secrets"),
        "the refusal names the defect: {stderr}"
    );
    assert!(
        stderr.contains("postmortem hook #1"),
        "the verdict names the list and the hook: {stderr}"
    );
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE APPLY'S SECRETS LAW: editing the running body's `secrets`
/// restarts IN PLACE under the `config-apply` banner — the fresh
/// raise re-reads the keychain, the new env var arrives, the old one
/// is gone.
#[test]
fn an_apply_editing_secrets_restarts_in_place() {
    let keyring = keyring::raise("secret-apply");
    let overrides = [("DBUS_SESSION_BUS_ADDRESS", keyring.address.as_str())];
    let created = create_secret(&overrides, "e2e-apply", "s3cret-apply\n");
    assert!(created.status.success(), "{}", stderr_of(&created));

    let dir = temp_e2e_dir("necro132-apply-");
    let socket = dir.join("daemon.sock");
    let config = injection_config(
        &dir,
        &socket,
        "restarter",
        "    secrets:\n      - name: e2e-apply\n        env: DB_PASS\n",
        "    on_restart:\n      - cmd: /bin/true\n",
    );

    let mut command = spawn_daemon(&config, &overrides);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["restarter"]}"#);
    wait_for_process(&socket, "restarter", |p| p["state"] == "alive");
    wait_for_dump(&socket, "restarter", "DB_PASS=s3cret-apply");

    // THE EDIT: the env var renamed — the config is applied, the
    // running attempt restarts in place.
    injection_config(
        &dir,
        &socket,
        "restarter",
        "    secrets:\n      - name: e2e-apply\n        env: DB_URL\n",
        "    on_restart:\n      - cmd: /bin/true\n",
    );
    // THE PENDING FIRST: the watcher lands the edit as a pending
    // change; the apply consumes it (the apply.rs law).
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply lands: {status} {body}");
    wait_for_process(&socket, "restarter", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let dump = wait_for_dump(&socket, "restarter", "DB_URL=s3cret-apply");
    assert!(dump.contains("on-restart #1 ok"), "{dump}");
    // THE SCREEN PERSISTS (the in-place law): the old attempt's env
    // block still sits in the scrollback — the fresh attempt's block
    // alone is the judge.
    let fresh = match dump.split_once("spawn #2 (config-apply)") {
        Some((_, after)) => after,
        None => panic!("the fresh attempt's separator is on the glass: {dump}"),
    };
    assert!(
        !fresh.contains("DB_PASS=s3cret-apply"),
        "the old env var is gone from the fresh attempt: {fresh}"
    );
    assert!(
        fresh.contains("DB_URL=s3cret-apply"),
        "the fresh attempt carries the new env var: {fresh}"
    );
    assert!(
        dump.contains("spawn #2 (config-apply)"),
        "the restart speaks the apply voice: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE UNREACHABLE STORE'S VOICE: no bus behind the address — the
/// boot warns and serves, the raise refuses in words: the secret
/// named, `unavailable`, the Linux remedy spoken.
#[test]
fn a_raise_without_a_reachable_store_speaks_the_unavailable_voice() {
    let overrides = [(
        "DBUS_SESSION_BUS_ADDRESS",
        "unix:path=/tmp/necroproc-no-such-bus",
    )];

    let dir = temp_e2e_dir("necro132-unreach-");
    let socket = dir.join("daemon.sock");
    let config = injection_config(
        &dir,
        &socket,
        "unreached",
        "    secrets:\n      - name: e2e-unreached\n        env: DB_PASS\n",
        "",
    );

    let mut command = spawn_daemon(&config, &overrides);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(
        wait_for_socket(&socket),
        "the boot proceeds without a store"
    );
    let _ = post_json(&socket, "/pin", r#"{"names":["unreached"]}"#);
    wait_for_process(&socket, "unreached", |p| {
        p["state"].get("crashed") == Some(&serde_json::json!("spawn_failed"))
    });

    let dump = wait_for_dump(&socket, "unreached", "secret e2e-unreached");
    assert!(
        dump.contains("unavailable") && dump.contains("keyring-unlock"),
        "the voice names the fact and the remedy: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
