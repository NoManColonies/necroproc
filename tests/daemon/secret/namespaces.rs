use super::*;

#[test]
fn same_name_in_two_namespaces_has_independent_consent_export_and_deletion() {
    let ring = keyring::raise("vault-namespaces");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    let run = |args: &[&str], value: Option<&str>| run_secret(&env, args, value);
    let prod = ["secret", "create", "-n", "prod", "db-pass"];
    assert_eq!(
        stdout_of(&run(&prod, Some("one"))),
        "secret prod/db-pass created\n"
    );
    assert!(
        run(&["secret", "create", "db-pass"], Some("two"))
            .status
            .success()
    );
    assert!(stderr_of(&run(&prod, Some("three"))).contains("prod/db-pass already exists"));
    let list = || stdout_of(&run(&["secret", "list"], None));
    assert_eq!(list(), "db-pass\nprod/db-pass\n");
    for args in [
        ["secret", "export", "--namespace", "prod", "db-pass"].as_slice(),
        &["secret", "export", "--export", "db-pass", "-n", "prod"],
    ] {
        assert_eq!(
            stdout_of(&run(args, None)),
            r#"{"version":2,"namespace":"prod","secrets":{"db-pass":"one"}}"#
        );
    }
    assert!(
        !run(&["secret", "export", "-n", "prod"], None)
            .status
            .success()
    );
    assert!(
        run(&["secret", "delete", "db-pass", "-n", "prod"], None)
            .status
            .success()
    );
    assert_eq!(list(), "db-pass\n");
    assert_eq!(
        stdout_of(&run(&["secret", "export", "db-pass"], None)),
        r#"{"version":2,"namespace":"default","secrets":{"db-pass":"two"}}"#
    );
    assert!(run(&["secret", "delete", "db-pass"], None).status.success());
    assert_eq!(list(), "");
}

#[test]
fn v1_reads_leave_storage_alone_until_the_next_write() {
    let ring = keyring::raise("vault-v1");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    vault::fixture_on(&ring.address, "v1");
    assert_eq!(
        stdout_of(&run_secret(&env, &["secret", "list"], None)),
        "db\n"
    );
    assert_eq!(
        stdout_of(&run_secret(&env, &["secret", "export", "db"], None)),
        r#"{"version":2,"namespace":"default","secrets":{"db":"first"}}"#
    );
    vault::fixture_on(&ring.address, "still-v1");
    let prod = ["secret", "create", "-n", "prod", "db"];
    assert!(run_secret(&env, &prod, Some("separate")).status.success());
    vault::fixture_on(&ring.address, "still-v1");
    assert!(
        run_secret(
            &env,
            &["secret", "import"],
            Some(r#"{"version":1,"secrets":{"token":"second"}}"#)
        )
        .status
        .success()
    );
    vault::fixture_on(&ring.address, "v2");
    assert_eq!(
        stdout_of(&run_secret(&env, &["secret", "list"], None)),
        "db\nprod/db\ntoken\n"
    );
}

#[test]
fn transfers_are_isolated_from_other_accounts_and_refuse_multiple_namespaces() {
    let ring = keyring::raise("vault-transfer-ns");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    let run = |data| run_secret(&env, &["secret", "import", "--force"], Some(data));
    vault::fixture_on(&ring.address, "corrupt");
    let doc = r#"{"version":2,"namespace":"prod:west","secrets":{"token":"one"}}"#;
    assert!(run(doc).status.success());
    for input in [
        r#"{"version":2,"secrets":{"prod":{"token":"private"},"other":{"token":"two"}}}"#,
        r#"{"version":2,"namespace":"prod:west","namespace":"other","secrets":{"token":"private"}}"#,
        r#"{"version":2,"namespace":"bad\n","secrets":{"token":"private"}}"#,
        &format!("{doc}{doc}"),
    ] {
        let result = run(input);
        assert!(!result.status.success() && !stderr_of(&result).contains("private"));
    }
    assert_eq!(
        stdout_of(&run_secret(
            &env,
            &["secret", "export", "-n", "prod:west", "token"],
            None
        )),
        doc
    );
    assert!(
        !run_secret(&env, &["secret", "export", "token"], None)
            .status
            .success()
    );
}

#[test]
fn namespace_picker_precedes_the_selected_namespaces_values() {
    let ring = keyring::raise("vault-pick-ns");
    let env = [("DBUS_SESSION_BUS_ADDRESS", ring.address.as_str())];
    for payload in [
        r#"{"version":2,"namespace":"default","secrets":{"alpha":"private"}}"#,
        r#"{"version":2,"namespace":"prod","secrets":{"beta":"second"}}"#,
    ] {
        assert!(
            run_secret(&env, &["secret", "import"], Some(payload))
                .status
                .success()
        );
    }
    let dir = temp_e2e_dir("vault-pick-ns-");
    let mut pty = spawn_program_pty(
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
    );
    let mut input = pty.master.take_writer().unwrap();
    wait_pty_raw(&pty.captured, &["Namespace to export", "default", "prod"]);
    input.write_all(b"\x1b[B\r").unwrap();
    wait_pty_raw(&pty.captured, &["Secrets to export", "beta"]);
    input.write_all(b" \r").unwrap();
    assert!(pty.child.wait().unwrap().success());
    pty.reader_thread.join().unwrap();
    assert!(!String::from_utf8_lossy(&pty.captured.lock().unwrap()).contains("alpha"));
    assert_eq!(
        std::fs::read_to_string(dir.join("payload")).unwrap(),
        r#"{"version":2,"namespace":"prod","secrets":{"beta":"second"}}"#
    );
    std::fs::remove_dir_all(dir).unwrap();
}
