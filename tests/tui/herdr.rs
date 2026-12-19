//! The Herdr integration on glass, black-box: the TUI inside a Herdr
//! pane — the pane env present, the `herdr` binary a fake script
//! recording every invocation's argv to a file — and the forest's
//! states riding the pane as reports. The full arc (idle at the raise,
//! working through a pin, blocked through a kill, the release on
//! quit), the disabled face (the config off, the pane env present),
//! and the outside-a-pane face (the config on, the env absent) — the
//! silent faces record nothing.

use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The dir's config: the socket, one sleeping process, the
/// integration section written only when asked. The slow-check shape
/// proves itself on a word seconds in — a restart walk holds the
/// registry mid-air for that long, so the working window is
/// deterministic.
fn write_config(dir: &Path, socket: &Path, enabled: bool) -> PathBuf {
    let config = dir.join("necroproc.yaml");
    let integration = if enabled {
        "\nintegration:\n  herdr:\n    enabled: true\n"
    } else {
        ""
    };
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: api\n    cmd: /bin/sh\n    args: [-c, 'sleep 5; echo up; sleep 300']\n    check:\n      log:\n        pattern: up\n        timeout: 8s\n{integration}",
            socket.display()
        ),
    )
    .expect("write the temp config");
    config
}

/// The fake herdr: an executable script appending each invocation's
/// argv (NUL-separated, newline-terminated) to the record file.
fn write_fake_herdr(dir: &Path, record: &Path) -> PathBuf {
    let bin = dir.join("herdr-fake");
    std::fs::write(
        &bin,
        format!(
            "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\0' \"$a\" >> {}; done\nprintf '\\n' >> {}\n",
            record.display(),
            record.display()
        ),
    )
    .expect("write the fake herdr");
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755))
        .expect("make the fake executable");
    bin
}

/// The record's invocations so far: each line one argv, split on the
/// NULs the script wrote.
fn read_record(path: &Path) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(path).expect("the record exists");
    text.split('\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            line.split('\0')
                .filter(|arg| !arg.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .collect()
}

/// The record polled to a least-invocation count, returned whole.
fn wait_record(path: &Path, at_least: usize) -> Vec<Vec<String>> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if path.exists() {
            let lines = read_record(path);
            if lines.len() >= at_least {
                return lines;
            }
        }
        assert!(Instant::now() < deadline, "the record never filled");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The seq's seat pinned head-and-tail, the minted number returned:
/// whatever the reporter chose (the clock base), it only ever climbs.
fn pinned_shape(invocation: &[String], head: &[&str], tail: &[&str]) -> u64 {
    assert_eq!(
        invocation.len(),
        head.len() + tail.len() + 2,
        "the argv's arity: {invocation:?}"
    );
    assert_eq!(
        &invocation[..head.len()],
        head,
        "the argv's head: {invocation:?}"
    );
    assert_eq!(
        &invocation[head.len()],
        "--seq",
        "the seq's seat: {invocation:?}"
    );
    assert_eq!(
        &invocation[head.len() + 2..],
        tail,
        "the argv's tail: {invocation:?}"
    );
    invocation[head.len() + 1]
        .parse::<u64>()
        .expect("the seq parses")
}

/// The restart verb, spoken the way a user speaks it (the scrubbed
/// env, the dir's config). The walk holds mid-air on the slow check.
fn restart_verb(dir: &Path, name: &str) {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"));
    command.arg("restart").arg(name).current_dir(dir);
    command
        .env_clear()
        .env("HOME", dir)
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", dir);
    let done = command.output().expect("run the restart verb");
    assert!(
        done.status.success(),
        "the restart verb succeeds: {}",
        String::from_utf8_lossy(&done.stderr)
    );
}

/// Every invocation's seq, in file order.
fn seqs_of(lines: &[Vec<String>]) -> Vec<u64> {
    lines
        .iter()
        .map(|invocation| {
            let seat = invocation
                .iter()
                .position(|arg| arg == "--seq")
                .expect("every invocation carries a seq");
            invocation[seat + 1].parse::<u64>().expect("the seq parses")
        })
        .collect()
}

#[test]
fn the_pane_hears_the_forest_from_raise_to_release() {
    let dir = temp_dir("herdr-arc");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket, true);
    let record = dir.join("herdr-record");
    let fake = write_fake_herdr(&dir, &record);

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(
        &dir,
        &[],
        &[
            ("HERDR_ENV", "1"),
            ("HERDR_PANE_ID", "pane-9"),
            ("HERDR_BIN_PATH", fake.to_str().expect("the path speaks")),
        ],
    );
    wait_until(&captured, &["[1] dashboard"]);

    // THE RAISE'S FIRST REPORT: the forest at rest is idle, the
    // summary the good case.
    let lines = wait_record(&record, 2);
    assert_eq!(lines.len(), 2, "the raise reports once: {lines:?}");
    let seq = pinned_shape(
        &lines[0],
        &[
            "pane",
            "report-agent",
            "pane-9",
            "--source",
            "necroproc",
            "--agent",
            "necroproc",
            "--state",
            "idle",
        ],
        &[],
    );
    let seq_meta = pinned_shape(
        &lines[1],
        &[
            "pane",
            "report-metadata",
            "pane-9",
            "--source",
            "necroproc",
            "--token",
            "summary=idle/healthy",
        ],
        &["--ttl-ms", "60000"],
    );
    assert!(seq_meta > seq, "the seq climbs: {seq} then {seq_meta}");

    // THE PIN: the spawn lands fast, and a running service is not
    // progress — alive at rest reads idle again. The walk's own blink
    // (a working pair) is the race's to give or withhold; the counts
    // here are NOT the law's.
    pin_alive(&dir, &socket, "api");

    // THE RESTART: the walk holds the registry mid-air for seconds —
    // the working window is deterministic. In flight, the word says
    // IN PROGRESS; once done — the process still ALIVE — it falls
    // back to idle. THE AMENDMENT, PROVEN ON GLASS.
    restart_verb(&dir, "api");
    wait_process(&socket, "api", |row| row["state"] == "alive");
    std::thread::sleep(Duration::from_millis(300));

    // THE KILL: an external death the daemon witnesses — blocked, the
    // message and the summary riding the words.
    let snapshot = processes_json(&socket);
    let pid = snapshot["processes"]
        .as_array()
        .expect("processes array")
        .iter()
        .find(|row| row["name"] == "api")
        .and_then(|row| row["pid"].as_u64())
        .expect("the api's pid");
    std::process::Command::new("/bin/kill")
        .arg("-9")
        .arg(pid.to_string())
        .output()
        .expect("kill the api");
    wait_process(&socket, "api", |row| row["state"].get("crashed").is_some());

    // THE QUIT: the release lands before the goodbye.
    let writer = master.take_writer().expect("take the pty writer");
    let mut writer = writer;
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);

    // THE RECORD, READ WHOLE AND IN ORDER: the raise's idle pair, a
    // working pair from the walk, the idle RETURN (the law's
    // fallback), the blocked pair, the release the last word — seqs
    // climbing the whole way.
    let lines = wait_record(&record, 9);
    let seqs = seqs_of(&lines);
    assert!(
        seqs.windows(2).all(|pair| pair[0] < pair[1]),
        "the seqs only climb: {seqs:?}"
    );

    let idle_head = [
        "pane",
        "report-agent",
        "pane-9",
        "--source",
        "necroproc",
        "--agent",
        "necroproc",
        "--state",
        "idle",
    ];
    assert_eq!(&lines[0][..9], &idle_head, "the raise's report: {lines:?}");
    assert_eq!(
        &lines[1][..6],
        &[
            "pane",
            "report-metadata",
            "pane-9",
            "--source",
            "necroproc",
            "--token"
        ],
        "the raise's token: {lines:?}"
    );
    assert_eq!(lines[1][6], "summary=idle/healthy");

    // THE LAST WORKING PAIR — the walk's, whatever blinks preceded it.
    let last_working = lines
        .iter()
        .rposition(|inv| inv.len() > 9 && inv[8] == "working")
        .expect("the walk reported working");
    assert!(last_working >= 2, "working follows the raise: {lines:?}");
    let working_head = [
        "pane",
        "report-agent",
        "pane-9",
        "--source",
        "necroproc",
        "--agent",
        "necroproc",
        "--state",
        "working",
    ];
    pinned_shape(&lines[last_working], &working_head, &[]);
    // The phrase is captured at the firing instant: the registry's
    // registration and the walk's state flip race — the token says
    // the walk is progressing only if the flip landed first.
    assert_eq!(
        &lines[last_working + 1][..6],
        &[
            "pane",
            "report-metadata",
            "pane-9",
            "--source",
            "necroproc",
            "--token"
        ],
        "the working token's argv: {lines:?}"
    );
    let token = &lines[last_working + 1][6];
    assert!(
        token == "summary=idle/healthy" || token == "summary=1 progressing",
        "the working summary: {token}"
    );
    assert_eq!(
        &lines[last_working + 1][9..],
        &["--ttl-ms", "60000"],
        "the working token's ttl: {lines:?}"
    );

    // THE FALLBACK: the walk done, the process alive at rest — idle
    // again, the summary the good case.
    pinned_shape(&lines[last_working + 2], &idle_head, &[]);
    pinned_shape(
        &lines[last_working + 3],
        &[
            "pane",
            "report-metadata",
            "pane-9",
            "--source",
            "necroproc",
            "--token",
            "summary=idle/healthy",
        ],
        &["--ttl-ms", "60000"],
    );

    // THE BLOCKED PAIR: the message and the token say the words.
    let seq_blocked = pinned_shape(
        &lines[last_working + 4],
        &[
            "pane",
            "report-agent",
            "pane-9",
            "--source",
            "necroproc",
            "--agent",
            "necroproc",
            "--state",
            "blocked",
        ],
        &["--message", "1 crashed"],
    );
    pinned_shape(
        &lines[last_working + 5],
        &[
            "pane",
            "report-metadata",
            "pane-9",
            "--source",
            "necroproc",
            "--token",
            "summary=1 crashed",
        ],
        &["--ttl-ms", "60000"],
    );

    // THE RELEASE, THE LAST WORD.
    assert_eq!(
        lines.len(),
        last_working + 7,
        "the release is the last word: {lines:?}"
    );
    let seq_release = pinned_shape(
        &lines[last_working + 6],
        &[
            "pane",
            "release-agent",
            "pane-9",
            "--source",
            "necroproc",
            "--agent",
            "necroproc",
        ],
        &[],
    );
    assert!(
        seq_release > seq_blocked,
        "the seq climbs: {seq_blocked} then {seq_release}"
    );

    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn the_disabled_config_records_nothing() {
    let dir = temp_dir("herdr-off");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket, false);
    let record = dir.join("herdr-record");
    let fake = write_fake_herdr(&dir, &record);

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(
        &dir,
        &[],
        &[
            ("HERDR_ENV", "1"),
            ("HERDR_PANE_ID", "pane-9"),
            ("HERDR_BIN_PATH", fake.to_str().expect("the path speaks")),
        ],
    );
    wait_until(&captured, &["[1] dashboard"]);

    // A live forest and a quit: the integration off, the pane hears
    // nothing at all.
    pin_alive(&dir, &socket, "api");
    std::thread::sleep(Duration::from_millis(500));
    let writer = master.take_writer().expect("take the pty writer");
    let mut writer = writer;
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    assert!(!record.exists(), "the disabled face records nothing");

    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn the_outside_pane_face_records_nothing() {
    let dir = temp_dir("herdr-nopane");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket, true);
    let record = dir.join("herdr-record");
    let fake = write_fake_herdr(&dir, &record);

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // The config enables; the env is absent — no pane, silence.
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard"]);

    pin_alive(&dir, &socket, "api");
    std::thread::sleep(Duration::from_millis(500));
    let writer = master.take_writer().expect("take the pty writer");
    let mut writer = writer;
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    assert!(!record.exists(), "the outside face records nothing");
    let _ = fake;

    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
