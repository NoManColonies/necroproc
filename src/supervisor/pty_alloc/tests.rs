//! The classifier's teeth: the transient set judges by errno, the
//! walk finds the io error whatever the wrap depth, and a chain with
//! no io error at its bottom is never transient (silence is not an
//! invitation to retry).

use super::is_transient;
use super::is_transient_io;
use anyhow::anyhow;

#[test]
fn the_transient_errnos_are_the_load_family() {
    for errno in [
        libc::EINTR,
        libc::EAGAIN,
        libc::ENOMEM,
        libc::ENXIO,
        libc::EMFILE,
        libc::ENFILE,
    ] {
        let error = std::io::Error::from_raw_os_error(errno);
        assert!(
            is_transient_io(&error),
            "errno {errno} is the load family — the retry owes it an ask"
        );
    }
}

#[test]
fn the_real_refusals_die_at_once() {
    for errno in [libc::EACCES, libc::ENOENT, libc::ENODEV] {
        let error = std::io::Error::from_raw_os_error(errno);
        assert!(
            !is_transient_io(&error),
            "errno {errno} is a real refusal — no retry may mask it"
        );
    }
}

#[test]
fn the_walk_finds_the_io_error_down_the_chain() {
    let wrapped = anyhow::Error::new(std::io::Error::from_raw_os_error(libc::ENXIO))
        .context("the pty machinery refused");
    assert!(is_transient(&wrapped), "ENXIO at the bottom is transient");
    let refused = anyhow::Error::new(std::io::Error::from_raw_os_error(libc::EACCES))
        .context("the pty machinery refused");
    assert!(!is_transient(&refused), "EACCES at the bottom refuses");
}

/// THE FLAT MESSAGE — the shape the batteries actually died on:
/// portable_pty formats the platform error into its message (`failed
/// to openpty: Os { code: -6, … }`), the chain carries NO io error,
/// and the errno survives only as text. The message reading catches
/// it; a refusal's flat message refuses.
#[test]
fn the_formatted_message_reads_the_errno_back() {
    let flinched = anyhow::Error::msg(
        "failed to openpty: Os { code: -6, kind: Uncategorized, message: \"Unknown error: -6\" }",
    );
    assert!(
        is_transient(&flinched),
        "ENXIO formatted flat is still the load family — the retry owes it an ask"
    );
    let refused = anyhow::Error::msg(
        "failed to openpty: Os { code: 13, kind: PermissionDenied, message: \"Permission denied\" }",
    );
    assert!(
        !is_transient(&refused),
        "EACCES formatted flat is a real refusal"
    );
    assert!(
        !is_transient(&anyhow::format_err!("no code anywhere in here")),
        "a message without an errno is never transient"
    );
}

#[test]
fn a_chain_without_an_io_error_is_never_transient() {
    assert!(!is_transient(&anyhow!("no io error anywhere in here")));
}

/// THE PARITY PIN: the piped spawn is the crate's spawn in everything
/// but stdin. One command through both, into two PTYs — the env, the
/// cwd (declared, `HOME` once the declared one is gone), `argv[0]`,
/// the controlling terminal and the PATH lookup must read identically;
/// only the stdin verdict differs, and the piped one carries the feed
/// whole to its EOF.
#[test]
fn the_piped_spawn_is_the_crate_spawn_beside_its_stdin() {
    use super::exec_with_piped_stdin;
    use super::exec_with_retry;
    use portable_pty::PtySize;
    use portable_pty::native_pty_system;
    use std::io::Read;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    const REPORT: &str = r#"if test -t 1; then out=tty-out; else out=file-out; fi
printf '%s|%s|%s|%s|%s' "$0" "$PWD" "[$SHELL]" "[$NECROPROC_PROBE]" "$out"
if tty < /dev/tty > /dev/null 2>&1; then printf '|ctty'; else printf '|no-ctty'; fi
if test -t 0; then printf '|stdin=tty\n'; else printf '|stdin=pipe:%s\n' "$(cat)"; fi
"#;

    fn run(
        piped: bool,
        program: &str,
        args: &[&str],
        cwd: &Path,
        home: &Path,
        path: &str,
    ) -> String {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 40,
                cols: 400,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let portable_pty::PtyPair { master, slave } = pair;
        let mut cmd = portable_pty::CommandBuilder::new(program);
        cmd.args(args);
        cmd.cwd(cwd);
        cmd.env_clear();
        cmd.env("HOME", home);
        cmd.env("PATH", path);
        cmd.env("NECROPROC_PROBE", "1");
        let (mut child, stdin) = match piped {
            true => {
                let (child, stdin) = exec_with_piped_stdin(&*master, &cmd).unwrap();
                (child, Some(stdin))
            }
            false => (exec_with_retry(&*slave, &cmd).unwrap(), None),
        };
        drop(slave);
        if let Some(mut stdin) = stdin {
            stdin.write_all(b"FED-WHOLE").unwrap();
        }
        let mut reader = master.try_clone_reader().unwrap();
        let mut out = String::new();
        reader.read_to_string(&mut out).unwrap();
        assert!(child.wait().unwrap().success());
        out.replace("\r\n", "\n")
    }

    let home = std::env::temp_dir().join(format!("necroproc-piped-{}", std::process::id()));
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let probe = home.join("probe");
    let tool = bin.join("tool");
    for file in [&probe, &tool] {
        std::fs::write(file, format!("#!/bin/sh\n{REPORT}")).unwrap();
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let missing = home.join("missing");
    let absolute = probe.to_str().unwrap().to_owned();
    let tool_path = format!("{}:/usr/bin:/bin", bin.display());
    // A shebang script's `$0` is the path handed to the exec: absolute
    // once the program is resolved, as every case but `sh` is.
    let tool_pwd = format!("{}|", tool.display());
    let home_pwd = home.canonicalize().unwrap();
    let home_pwd = format!("sh|{}|", home_pwd.display());
    let cases: Vec<(&str, Vec<&str>, &Path, &str, String)> = vec![
        (
            "sh",
            vec!["-c", REPORT],
            &home,
            "/usr/bin:/bin",
            "sh|".into(),
        ),
        (
            "./probe",
            vec![],
            &home,
            "/usr/bin:/bin",
            format!("{}/./probe|", home.display()),
        ),
        (
            &absolute,
            vec![],
            &home,
            "/usr/bin:/bin",
            format!("{absolute}|"),
        ),
        ("tool", vec![], &home, &tool_path, tool_pwd),
        (
            "sh",
            vec!["-c", REPORT],
            &missing,
            "/usr/bin:/bin",
            home_pwd,
        ),
    ];
    for (program, args, cwd, path, opens_with) in cases {
        let plain = run(false, program, &args, cwd, &home, path);
        let piped = run(true, program, &args, cwd, &home, path);
        let plain = plain
            .strip_suffix("|stdin=tty\n")
            .unwrap_or_else(|| panic!("the crate's child reads the slave: {plain}"));
        let fed = piped
            .strip_suffix("|stdin=pipe:FED-WHOLE\n")
            .unwrap_or_else(|| panic!("the piped child reads the feed to EOF: {piped}"));
        assert_eq!(fed, plain, "{program}");
        assert!(fed.starts_with(&opens_with), "{fed}");
        assert!(
            fed.contains("|tty-out|ctty") && fed.contains("|[1]|"),
            "{fed}"
        );
    }
    std::fs::remove_dir_all(&home).unwrap();
}
