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
    let old = keyring_core::Entry::new("necroproc.vault", "default").unwrap();
    let vault = keyring_core::Entry::new("necroproc.vault", "default:default").unwrap();
    let prod = keyring_core::Entry::new("necroproc.vault", "default:prod").unwrap();
    match action.as_str() {
        "v1" => old
            .set_password(r#"{"version":1,"secrets":{"db":"first"}}"#)
            .unwrap(),
        "still-v1" => assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&old.get_secret().unwrap()).unwrap()["version"],
            1
        ),
        "prod-full" => assert_eq!(prod.get_secret().unwrap().len(), 65536),
        "v2" => {
            assert!(matches!(
                old.get_secret(),
                Err(keyring_core::Error::NoEntry)
            ));
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&vault.get_secret().unwrap()).unwrap()
                    ["version"],
                2
            )
        }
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
fn explicit_export_never_waits_for_stdin_or_falls_back_to_the_picker() {
    let bare = run_secret(&[], &["secret", "export"], None);
    assert!(
        !bare.status.success() && bare.stdout.is_empty() && stderr_of(&bare).contains("--export")
    );
    let ring = keyring::raise("vault-explicit");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    let payload = r#"{"version":2,"namespace":"default","secrets":{"first":"one","second":"two","other":"private"}}"#;
    assert!(
        run_secret(&env, &["secret", "import"], Some(payload))
            .status
            .success()
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .env_clear()
        .envs(env)
        .env("HOME", "/tmp")
        .args([
            "secret", "export", "--export", "first", "second", "--export", "first",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let _held = child.stdin.take().unwrap();
    assert!(wait_exit(&mut child, 10).success());
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        serde_json::json!({"version":2,"namespace":"default","secrets":{"first":"one","second":"two"}})
    );
    let missing = run_secret(&env, &["secret", "export", "--export", "first", "*"], None);
    assert!(!missing.status.success() && missing.stdout.is_empty());
}

#[test]
fn export_picker_binds_displayed_names_and_reads_fresh_values() {
    let ring = keyring::raise("vault-picker");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    let dir = temp_e2e_dir("vault-picker-");
    let start = || {
        spawn_program_pty(
            "/bin/sh",
            &dir,
            &[
                "-c",
                r#"exec timeout 15 "$1" secret export > payload"#,
                "sh",
                env!("CARGO_BIN_EXE_necroproc"),
            ],
            (24, 160),
            &env,
        )
    };
    let finish = |mut pty: PtyRun, success: bool| {
        assert_eq!(pty.child.wait().unwrap().success(), success);
        pty.reader_thread.join().unwrap();
        assert!(!String::from_utf8_lossy(&pty.captured.lock().unwrap()).contains("private"));
        std::fs::read(dir.join("payload")).unwrap()
    };
    assert!(finish(start(), true).is_empty());
    let import = |json| {
        assert!(
            run_secret(&env, &["secret", "import", "--force"], Some(json))
                .status
                .success()
        )
    };
    import(
        r#"{"version":2,"namespace":"default","secrets":{"zulu":"private","beta":"old","delta":"private"}}"#,
    );
    for keys in [b"\r".as_slice(), b" \x1b"] {
        let pty = start();
        wait_pty_raw(&pty.captured, &["beta", "delta", "zulu"]);
        pty.master.take_writer().unwrap().write_all(keys).unwrap();
        assert!(finish(pty, true).is_empty());
    }
    let pty = start();
    wait_pty_raw(&pty.captured, &["beta", "delta", "zulu"]);
    pty.master
        .take_writer()
        .unwrap()
        .write_all(b"UL \r")
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&finish(pty, true)).unwrap(),
        serde_json::json!({"version":2,"namespace":"default","secrets":{"zulu":"private"}})
    );
    let pty = start();
    wait_pty_raw(&pty.captured, &["beta", "delta", "zulu"]);
    import(r#"{"version":2,"namespace":"default","secrets":{"alpha":"private","beta":"fresh"}}"#);
    pty.master.take_writer().unwrap().write_all(b" \r").unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&finish(pty, true)).unwrap(),
        serde_json::json!({"version":2,"namespace":"default","secrets":{"beta":"fresh"}})
    );
    let pty = start();
    wait_pty_raw(&pty.captured, &["alpha", "beta", "delta", "zulu"]);
    assert!(
        run_secret(&env, &["secret", "delete", "alpha"], None)
            .status
            .success()
    );
    pty.master.take_writer().unwrap().write_all(b" \r").unwrap();
    assert!(finish(pty, false).is_empty());
}

#[test]
fn cancelling_hidden_input_restores_the_terminal_and_stores_nothing() {
    let ring = keyring::raise("vault-cancel");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    let dir = temp_e2e_dir("vault-cancel-");
    for cancel in *b"\x1b\x03" {
        let mut pty = spawn_program_pty(
            "/bin/sh",
            &dir,
            &[
                "-c",
                r#"before=$(stty -g) && ! timeout --foreground 15 "$1" secret create token && test "$before" = "$(stty -g)""#,
                "sh",
                env!("CARGO_BIN_EXE_necroproc"),
            ],
            (24, 160),
            &env,
        );
        let mut input = pty.master.take_writer().unwrap();
        wait_pty_raw(&pty.captured, &["a value for secret token"]);
        input.write_all(b"private").unwrap();
        input.write_all(&[cancel]).unwrap();
        assert!(pty.child.wait().unwrap().success());
        pty.reader_thread.join().unwrap();
        let captured = pty.captured.lock().unwrap();
        let text = String::from_utf8_lossy(&captured);
        assert!(text.contains("could not read the secret") && text.contains("\x1b[?25h"));
        assert!(!text.contains("private"));
    }
    assert!(stdout_of(&run_secret(&env, &["secret", "list"], None)).is_empty());
}

#[test]
fn interactive_replace_waits_for_consent_and_never_echoes_the_value() {
    let ring = keyring::raise("vault-replace");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    let dir = temp_e2e_dir("vault-replace-");
    let args = ["secret", "create", "token"];
    assert!(run_secret(&env, &args, Some("old")).status.success());
    for answer in ["n", "", "y"] {
        let mut pty = spawn_cli_pty_env(&dir, &args, 24, 160, &env);
        let mut input = pty.master.take_writer().unwrap();
        wait_pty_raw(&pty.captured, &["overwrite it?", "(y/N)"]);
        write!(input, "{answer}\r").unwrap();
        let expected = if answer == "y" {
            wait_pty_raw(&pty.captured, &["a value for secret token"]);
            input.write_all(b"\r").unwrap();
            wait_pty_raw(&pty.captured, &["empty value, try again"]);
            input.write_all(b"privateX\x7f42\r").unwrap();
            "private42"
        } else {
            "old"
        };
        assert!(pty.child.wait().unwrap().success());
        pty.reader_thread.join().unwrap();
        let captured = pty.captured.lock().unwrap();
        let text = String::from_utf8_lossy(&captured);
        assert!(!text.contains("private"));
        assert_eq!(text.contains("a value for secret"), answer == "y");
        let output = run_secret(&env, &["secret", "export", "--export", "token"], None);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()["secrets"]["token"],
            expected
        );
    }
}

#[test]
fn declining_a_late_file_conflict_keeps_all_original_values() {
    let ring = keyring::raise("vault-file");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    let original = r#"{"version":2,"namespace":"default","secrets":{"b":"old","c":"old"}}"#;
    assert!(
        run_secret(&env, &["secret", "import"], Some(original))
            .status
            .success()
    );
    let dir = temp_e2e_dir("vault-file-");
    let file = dir.join("input.json");
    std::fs::write(
        &file,
        r#"{"version":2,"namespace":"default","secrets":{"a":"new","b":"private","c":"private"}}"#,
    )
    .unwrap();
    let mut pty = spawn_cli_pty_env(
        &dir,
        &["secret", "import", "--file", file.to_str().unwrap()],
        24,
        160,
        &env,
    );
    let mut input = pty.master.take_writer().unwrap();
    wait_pty_raw(&pty.captured, &["named b already exists"]);
    input.write_all(b"YES\r").unwrap();
    wait_pty_raw(&pty.captured, &["named c already exists"]);
    input.write_all(b"n\r").unwrap();
    wait_pty_raw(&pty.captured, &["no secrets imported"]);
    assert!(pty.child.wait().unwrap().success());
    pty.reader_thread.join().unwrap();
    assert_eq!(
        stdout_of(&run_secret(&env, &["secret", "list"], None)),
        "b\nc\n"
    );
    let result = run_secret(&env, &["secret", "export", "b", "c"], None);
    assert!(
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()
            == serde_json::from_str::<serde_json::Value>(original).unwrap()
    );
}

#[test]
fn transfer_is_selective_and_import_checks_every_conflict_after_migration() {
    let ring = keyring::raise("vault-transfer");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    let run = |args: &[&str], input: Option<&str>| run_secret(&env, args, input);
    fixture_on(&ring.address, "seed");
    let old = run(&["secret", "export", "legacy"], None);
    assert_eq!(
        stdout_of(&old),
        r#"{"version":2,"namespace":"default","secrets":{"legacy":"old"}}"#
    );
    let payload = r#"{"version":2,"namespace":"default","secrets":{"a":"雪\nsecond\n\n","legacy":"private"}}"#;
    for bad in [
        format!("{payload}y"),
        r#"{"version":2,"secrets":{"bad\n":{},"prod":{"x":"private"}}}"#.into(),
        r#"{"version":2,"namespace":"default","secrets":{"a":"private","a":"b"}}"#.into(),
        r#"{"version":2,"namespace":"default","secrets":{"a":42}}"#.into(),
    ] {
        let result = run(&["secret", "import", "--force"], Some(&bad));
        assert!(!result.status.success() && !stderr_of(&result).contains("private"));
        fixture_on(&ring.address, "present");
    }
    let refused = run(&["secret", "import"], Some(payload));
    assert!(!refused.status.success() && stderr_of(&refused).contains("--force"));
    fixture_on(&ring.address, "gone");
    assert_eq!(stdout_of(&run(&["secret", "list"], None)), "legacy\n");
    assert_eq!(
        run(&["secret", "export", "legacy"], None).stdout,
        old.stdout
    );
    let written = run(&["secret", "import", "--force"], Some(payload));
    assert!(written.status.success(), "{}", stderr_of(&written));
    assert!(!stdout_of(&written).contains("private") && !stderr_of(&written).contains("private"));
    fixture_on(&ring.address, "seed");
    let selected = run(&["secret", "export", "a"], None);
    assert_eq!(
        stdout_of(&selected),
        r#"{"version":2,"namespace":"default","secrets":{"a":"雪\nsecond\n\n"}}"#
    );
    let missing = run(&["secret", "export", "legacy", "missing"], None);
    assert!(!missing.status.success() && missing.stdout.is_empty());
    let both = run(&["secret", "export", "a", "legacy"], None);
    let fresh = keyring::raise("vault-fresh");
    let other = [("DBUS_SESSION_BUS_ADDRESS", fresh.address.as_str())];
    assert!(
        run_secret(&other, &["secret", "import"], Some(&stdout_of(&both)))
            .status
            .success()
    );
    let again = run_secret(&other, &["secret", "export", "legacy", "a"], None);
    assert!(
        serde_json::from_slice::<serde_json::Value>(&again.stdout).unwrap()
            == serde_json::from_str::<serde_json::Value>(payload).unwrap()
    );
    fixture_on(&ring.address, "present");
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
        input
            .write_all(if accept { b"y\r" } else { b"n\r" })
            .unwrap();
        if accept {
            wait_pty_raw(&pty.captured, &["overwrite it"]);
            input.write_all(b"n\r").unwrap();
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
    let overhead = r#"{"version":2,"namespace":"default","secrets":{"a":""}}"#.len();
    let full = "x".repeat(65536 - overhead);
    let create = |name, value| run_secret(&env, &["secret", "create", name], Some(value));
    let output = create("a", &full);
    assert!(output.status.success(), "{}", stderr_of(&output));
    fixture_on(&ring.address, "full");
    let overflow = run_secret(
        &env,
        &["secret", "import"],
        Some(r#"{"version":2,"namespace":"default","secrets":{"b":"overflow"}}"#),
    );
    assert!(!overflow.status.success() && stderr_of(&overflow).contains("64 KiB"));
    fixture_on(&ring.address, "full");
    let prod_full =
        "y".repeat(65536 - r#"{"version":2,"namespace":"prod","secrets":{"a":""}}"#.len());
    assert!(
        run_secret(
            &env,
            &["secret", "create", "a", "-n", "prod"],
            Some(&prod_full)
        )
        .status
        .success()
    );
    fixture_on(&ring.address, "prod-full");
    assert!(
        !run_secret(
            &env,
            &["secret", "create", "b", "-n", "prod"],
            Some("overflow")
        )
        .status
        .success()
    );
    fixture_on(&ring.address, "prod-full");
    assert!(
        run_secret(&env, &["secret", "delete", "a", "-n", "prod"], None)
            .status
            .success()
    );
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
