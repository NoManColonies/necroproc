use super::*;

// The keyring crate installs one process-global store. Run fixture
// operations in a child with only the test's private bus in its env.
#[test]
fn fixture() {
    let Ok(action) = std::env::var("VAULT_FIXTURE") else {
        return;
    };
    let bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
    assert!(
        bus.starts_with("unix:path=") && bus.contains("-keyring-") && bus.ends_with("/.cache/bus")
    );
    keyring_core::set_default_store(dbus_secret_service_keyring_store::Store::new().unwrap());
    let legacy = keyring_core::Entry::new("necroproc", "legacy").unwrap();
    let vault = keyring_core::Entry::new("necroproc.vault", "default").unwrap();
    match action.as_str() {
        "seed" => legacy.set_password("old").unwrap(),
        "present" => assert!(legacy.get_password().unwrap() == "old"),
        "gone" => assert!(matches!(
            legacy.get_secret(),
            Err(keyring_core::Error::NoEntry)
        )),
        "corrupt" => vault.set_password("malformed-private").unwrap(),
        "full" => assert_eq!(vault.get_secret().unwrap().len(), 65536),
        _ => panic!("unknown fixture operation"),
    }
}

pub(crate) fn fixture_on(address: &str, action: &str) {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "secret::vault::fixture"])
        .env_clear()
        .env("HOME", "/tmp")
        .env("DBUS_SESSION_BUS_ADDRESS", address)
        .env("VAULT_FIXTURE", action)
        .output()
        .unwrap();
    assert!(
        output.status.success() && stdout_of(&output).contains("1 passed"),
        "{}",
        stdout_of(&output)
    );
}

#[test]
fn cutover_cleans_matches_and_never_revives_deletions() {
    let ring = keyring::raise("vault-migrate");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    let run = |args: &[&str]| run_secret(&env, args, None);
    fixture_on(&ring.address, "seed");
    assert_eq!(stdout_of(&run(&["secret", "list"])), "legacy\n");
    let refused = run(&["secret", "create", "legacy", "--force"]);
    assert!(!refused.status.success() && stderr_of(&refused).contains("secret migrate"));
    fixture_on(&ring.address, "present");
    assert!(run(&["secret", "migrate"]).status.success());
    fixture_on(&ring.address, "gone");
    assert_eq!(stdout_of(&run(&["secret", "list"])), "legacy\n");
    fixture_on(&ring.address, "seed");
    assert!(run(&["secret", "migrate"]).status.success());
    fixture_on(&ring.address, "gone");
    assert!(run(&["secret", "delete", "legacy"]).status.success());
    fixture_on(&ring.address, "seed");
    assert_eq!(stdout_of(&run(&["secret", "list"])), "");
    assert!(run(&["secret", "delete", "legacy"]).status.success());
    let retry = run(&["secret", "migrate"]);
    assert!(!retry.status.success() && stderr_of(&retry).contains("retained: legacy"));
    assert!(
        run_secret(&env, &["secret", "create", "legacy"], Some("new"))
            .status
            .success()
    );
    assert!(!run(&["secret", "migrate"]).status.success());
    fixture_on(&ring.address, "present");
    fixture_on(&ring.address, "corrupt");
    for args in [
        &["secret", "list"][..],
        &["secret", "migrate"],
        &["secret", "delete", "legacy"],
        &["secret", "create", "legacy", "--force"],
    ] {
        let result = run(args);
        assert!(!result.status.success());
        assert!(stderr_of(&result).contains("malformed secret vault"));
        assert!(!stderr_of(&result).contains("private"));
    }
    fixture_on(&ring.address, "present");
}

#[test]
fn interactive_migration_precedes_value_and_overwrite_consent() {
    let ring = keyring::raise("vault-ask");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    fixture_on(&ring.address, "seed");
    let dir = temp_e2e_dir("vault-ask-");
    for accept in [false, true] {
        let mut pty = spawn_cli_pty_env(&dir, &["secret", "create", "legacy"], 24, 160, &env);
        let mut input = pty.master.take_writer().unwrap();
        wait_pty_raw(&pty.captured, &["Migrate now"]);
        input.write_all(if accept { b"y" } else { b"n" }).unwrap();
        if accept {
            wait_pty_raw(&pty.captured, &["overwrite it"]);
            input.write_all(b"n").unwrap();
            wait_pty_raw(&pty.captured, &["left unchanged"]);
        } else {
            wait_pty_raw(&pty.captured, &["migration declined"]);
        }
        assert!(pty.child.wait().unwrap().success());
        pty.reader_thread.join().unwrap();
        fixture_on(&ring.address, if accept { "gone" } else { "present" });
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn concurrent_writers_merge_and_the_encoded_limit_round_trips() {
    let ring = keyring::raise("vault-write");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    let overhead = r#"{"version":1,"secrets":{"a":""}}"#.len();
    let full = "x".repeat(65536 - overhead);
    let create = |name, value| run_secret(&env, &["secret", "create", name], Some(value));
    let output = create("a", &full);
    assert!(output.status.success(), "{}", stderr_of(&output));
    fixture_on(&ring.address, "full");
    assert!(!create("b", "overflow").status.success());
    fixture_on(&ring.address, "full");
    assert!(
        run_secret(&env, &["secret", "delete", "a"], None)
            .status
            .success()
    );
    std::thread::scope(|scope| {
        for name in ["z", "c", "a", "d", "b"] {
            scope.spawn(move || {
                let result = create(name, "ok");
                assert!(result.status.success(), "{}", stderr_of(&result));
            });
        }
    });
    assert_eq!(
        stdout_of(&run_secret(&env, &["secret", "list"], None)),
        "a\nb\nc\nd\nz\n"
    );
}
