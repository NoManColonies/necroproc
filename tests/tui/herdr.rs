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
/// integration section written only when asked.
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
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: sleeper\n    cmd: /bin/sleep\n    args: [\"300\"]\n{integration}",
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

/// The argv shape pinned, its seq returned: the head (everything
/// before `--seq`), the seq (whatever the reporter minted — the clock
/// base; the number only ever climbs), the tail (whatever rides
/// after).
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

    // THE PIN: the forest wakes — working. The report may catch the
    // walk mid-flight (the summary counts the progressing) or landed
    // (the good case); the word is the law either way.
    pin_alive(&dir, &socket, "sleeper");
    let lines = wait_record(&record, 4);
    assert_eq!(lines.len(), 4, "the working report fires once: {lines:?}");
    let seq_working = pinned_shape(
        &lines[2],
        &[
            "pane",
            "report-agent",
            "pane-9",
            "--source",
            "necroproc",
            "--agent",
            "necroproc",
            "--state",
            "working",
        ],
        &[],
    );
    assert!(
        seq_working > seq_meta,
        "the seq climbs: {seq_meta} then {seq_working}"
    );
    let token = &lines[3][6];
    assert_eq!(
        &lines[3][..5],
        &["pane", "report-metadata", "pane-9", "--source", "necroproc",],
        "the metadata's head: {lines:?}"
    );
    assert!(
        token == "summary=idle/healthy" || token == "summary=1 progressing",
        "the working summary: {token}"
    );

    // THE KILL: an external death the daemon witnesses — blocked, the
    // message and the summary riding the words.
    let snapshot = processes_json(&socket);
    let pid = snapshot["processes"]
        .as_array()
        .expect("processes array")
        .iter()
        .find(|row| row["name"] == "sleeper")
        .and_then(|row| row["pid"].as_u64())
        .expect("the sleeper's pid");
    std::process::Command::new("/bin/kill")
        .arg("-9")
        .arg(pid.to_string())
        .output()
        .expect("kill the sleeper");
    wait_process(&socket, "sleeper", |row| {
        row["state"].get("crashed").is_some()
    });
    let lines = wait_record(&record, 6);
    assert_eq!(lines.len(), 6, "the blocked report fires once: {lines:?}");
    let seq_blocked = pinned_shape(
        &lines[4],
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
    assert!(
        seq_blocked > seq_working,
        "the seq climbs: {seq_working} then {seq_blocked}"
    );
    pinned_shape(
        &lines[5],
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

    // THE QUIT: the release lands before the goodbye.
    let writer = master.take_writer().expect("take the pty writer");
    let mut writer = writer;
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    let lines = read_record(&record);
    assert_eq!(lines.len(), 7, "the release is the last word: {lines:?}");
    let seq_release = pinned_shape(
        &lines[6],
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
    pin_alive(&dir, &socket, "sleeper");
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

    pin_alive(&dir, &socket, "sleeper");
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
