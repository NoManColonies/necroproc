//! Continuity: the shutdown's per-screen dump, the restored screen
//! across restarts, the foreign snapshot file that boots fresh.

use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The settle ritual's tail, end to end: the shutdown dumps every
/// SUMMONED process's screen to its `snapshot_file` — the file is
/// atomically complete (the printed history is in it, the sacrificial
/// tmp consumed by the rename) and ENDING STAMPED (the dump separator
/// is the capture's last line, the screen's last word before the
/// daemon exits). A RELATIVE snapshot path resolves against the config
/// dir; an ABSOLUTE one passes through untouched; a configured but
/// NEVER-SUMMONED process writes nothing (no fabricated history).
#[test]
fn a_shutdown_dumps_each_summoned_screen_to_its_snapshot_file() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-snapshot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    let absolute = dir.join("elsewhere").join("api.snapshot");
    std::fs::create_dir_all(absolute.parent().expect("the parent")).expect("the abs dir");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, the-database-is-up, --stdout-every, 200]\n    snapshot_file: postgres.snapshot\n  - name: api\n    cmd: {poltergeist}\n    args: [--stdout-text, the-api-is-up, --stdout-every, 200]\n    snapshot_file: {}\n  - name: ghost\n    cmd: {poltergeist}\n    args: [--stdout-text, never-seen]\n    snapshot_file: ghost.snapshot\n",
            socket.display(),
            absolute.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE LAZY LAW: nothing runs until a verb says so — the pins claim
    // the PAIR only, and the walks raise them. Ghost is never
    // summoned: it prints its never-seen verse for no one.
    pin_and_wait(&socket, &["api", "postgres"]);
    wait_for_dump(&socket, "postgres", "the-database-is-up");
    wait_for_dump(&socket, "api", "the-api-is-up");

    // THE SHUTDOWN: the reply leaves only after the dump — the settle
    // ritual's tail sits between the kill ladders and the goodbye.
    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");

    // THE RELATIVE PATH: beside the config, the whole life, stamped.
    let relative = dir.join("postgres.snapshot");
    let content = std::fs::read_to_string(&relative).expect("the relative snapshot exists");
    assert!(
        content.contains("the-database-is-up"),
        "the child's printed history is in the file: {content:?}"
    );
    assert!(
        content.contains("· default · dumped to snapshot ───"),
        "the dump edge speaks the separator grammar, preset named: {content:?}"
    );
    // THE STAMP IS SELF-STYLED: the dim header is the stamp's OWN
    // bytes, not a diff-continuation of the banner before it — the
    // capture only emits SGR at attribute transitions, so an
    // inherited dim would leave the file's last line headerless and
    // the next boot's suffix replay would read the boundary bright.
    let stamp_at = content
        .rfind("\x1b[2m─── ")
        .expect("the stamp carries its own dim bytes");
    assert!(
        content[stamp_at..].contains("dumped to snapshot"),
        "the dim-styled line IS the stamp: {content:?}"
    );
    // IN THE FLOW: the stamp rode the parser like any banner — the
    // row right after the screen's last content. The viewport's
    // emptiness TRAILS it; no padding run precedes it.
    assert!(
        !content[..stamp_at].contains("\r\n\r\n"),
        "no padding before the stamp — it lands in the flow: {content:?}"
    );
    assert!(
        content[stamp_at..].contains("\r\n\r\n"),
        "the viewport's emptiness trails the stamp"
    );
    // THE ATOMIC TAIL: the separator is the last VISIBLE line, and
    // the sacrificial tmp was consumed by the rename. (The stamp's
    // own SGR runs and the capture's cursor-restore are invisible by
    // definition; the stamp is the last line carrying text.)
    let last_text = content
        .lines()
        .rev()
        .map(visible_text)
        .find(|line| !line.trim().is_empty())
        .expect("the file ends with text");
    assert!(
        last_text.contains("dumped to snapshot"),
        "the stamp is the file's last word: {last_text:?}"
    );
    assert!(
        !dir.join(".postgres.snapshot.tmp").exists(),
        "the rename consumed the tmp — the file is atomically complete"
    );

    // THE ABSOLUTE PATH: passes through untouched, same law.
    let content = std::fs::read_to_string(&absolute).expect("the absolute snapshot exists");
    assert!(
        content.contains("the-api-is-up") && content.contains("· default · dumped to snapshot ───"),
        "the absolute snapshot is complete and stamped: {content:?}"
    );

    // GHOST WROTE NOTHING: never summoned, never dumped — no
    // fabricated history (the lazy law's third leg).
    assert!(
        !dir.join("ghost.snapshot").exists(),
        "a never-summoned process writes no snapshot"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CONTINUITY SEAM, end to end: a snapshot-configured process's
/// screen survives the DAEMON's own restart. Life 1 prints and dumps at
/// shutdown; life 2 boots with the previous life ALREADY on the screen —
/// `dumped to snapshot` and then `restored from snapshot`, the previous
/// life reading as everything-before-the-line — while the process stays
/// IDLE with fresh counters (a restore brings back SCREEN CONTENT
/// only: no pin,
/// no attempts). The pin's spawn separator continues BELOW the restored
/// content. Life 3 proves the stack accumulates honestly: two dumped
/// separators, two restored separators, ordered.
#[test]
fn a_restored_screen_spans_daemon_restarts_and_the_separators_stack() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-restore-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, the-database-is-up, --stdout-every, 200]\n    snapshot_file: postgres.snapshot\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    // LIFE 1: print, shutdown — the dump lands at the settle tail.
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_dump(&socket, "postgres", "the-database-is-up");
    let _ = post_json(&socket, "/shutdown", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "life 1 never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(daemon);

    // LIFE 2 — THE SCREEN-ONLY RESTORE: the restored history is on the
    // screen, stamped on both sides of the seam, and THE PIN raises the
    // process against it. The counters stay fresh — this daemon's
    // attempts are its own.
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    assert_eq!(
        summary(&processes(&socket), "postgres")["restarts"],
        0,
        "a restore brings back the SCREEN only — this daemon's attempts are its own"
    );
    let dump = wait_for_dump(&socket, "postgres", "restored from snapshot");
    assert!(
        dump.contains("the-database-is-up"),
        "the previous life is on the fresh screen: {dump:?}"
    );
    let dumped_at = dump
        .find("· dumped to snapshot ───")
        .expect("life 1's dump stamp rode the file");
    let restored_at = dump
        .rfind("· restored from snapshot ───")
        .expect("the restore edge speaks at boot");
    assert!(
        dumped_at < restored_at,
        "the previous life reads as everything-before-the-line: {dump:?}"
    );

    // The spawn separator continues BELOW the restored content — one
    // continuous screen, two lives.
    let dump = wait_for_dump(&socket, "postgres", "spawn #1 (spawn)");
    let spawn_at = dump
        .rfind("· spawn #1 (spawn) ───")
        .expect("the fresh attempt's raise separator");
    assert!(
        restored_at < spawn_at,
        "the new life continues below the restored one: {dump:?}"
    );
    let _ = post_json(&socket, "/shutdown", "");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "life 2 never exited");
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(daemon);

    // LIFE 3 — THE STACK: two lives in one file, two dumped and two
    // restored separators, ordered honestly.
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let dump = wait_for_dump(&socket, "postgres", "restored from snapshot");
    // THE PIN raises the restored process.
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    assert!(head.starts_with("HTTP/1.1 2"), "{head}");
    assert_eq!(
        dump.matches("· dumped to snapshot ───").count(),
        2,
        "two lives, two dump stamps: {dump:?}"
    );
    assert_eq!(
        dump.matches("· restored from snapshot ───").count(),
        2,
        "two boots, two restore edges: {dump:?}"
    );
    let d2_at = dump
        .rfind("· dumped to snapshot ───")
        .expect("life 2's dump stamp");
    let r2_at = dump
        .rfind("· restored from snapshot ───")
        .expect("life 3's restore edge");
    assert!(
        dumped_at < restored_at && restored_at < d2_at && d2_at < r2_at,
        "the seam stacks honestly across the cycles: {dump:?}"
    );
    // The counters are still THIS daemon's (fresh).
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    assert_eq!(
        summary(&processes(&socket), "postgres")["restarts"],
        0,
        "still fresh counters"
    );

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FAILURE POSTURE, end to end: a file at `snapshot_file` that
/// carries no dump separator is not ours — warned and skipped, the
/// daemon boots fresh and fully functional: no restore edge, the
/// foreign bytes never render, the process pins and runs normally.
#[test]
fn a_foreign_snapshot_file_boots_fresh_and_never_bricks_the_daemon() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-restore-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    let snapshot = dir.join("postgres.snapshot");
    std::fs::write(&snapshot, b"hello world, not a snapshot at all")
        .expect("plant the foreign file");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, the-database-is-up, --stdout-every, 200]\n    snapshot_file: postgres.snapshot\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(
        wait_for_socket(&socket),
        "the foreign file never blocks the boot"
    );

    // Fresh screen: no restore edge, no foreign garbage. (The screen
    // exists from t=0 — no wait needed; nothing runs until pinned.)
    let (_, dump) = get(&socket, "/processes/postgres/output");
    assert!(
        !dump.contains("restored from snapshot"),
        "a foreign file speaks no restore edge: {dump:?}"
    );
    assert!(
        !dump.contains("hello world"),
        "the foreign bytes never render: {dump:?}"
    );

    // Fully functional: the pin walks, the child lives.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_dump(&socket, "postgres", "the-database-is-up");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SHUTDOWN SETTLE runs through the walks: kill ladders, the
/// postmortem walk (a kill-owned ending walks too), at-rest, THEN the
/// snapshot dump — so the snapshot file carries the walk's lines
/// between the spawn banner and the dump separator.
#[test]
fn a_shutdown_settles_through_the_walks_and_the_snapshot_carries_their_lines() {
    let dir = std::env::temp_dir().join(format!("necro10-e2e-settle-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: settled\n    cmd: {poltergeist}\n    args: [--stdout-text, living-verse, --stdout-every, \"200\"]\n    snapshot_file: settled.snapshot\n    postmortem:\n      - cmd: /bin/sh\n        args: [-c, \"echo SHUTDOWN-WALK\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["settled"]}"#);
    wait_for_process(&socket, "settled", |p| p["state"] == "alive");
    wait_for_dump(&socket, "settled", "living-verse");

    // The settle's tail is the dump: the reply leaves only after the
    // walks AND the snapshots.
    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.starts_with("HTTP/1.1 200"), "{status}");

    let content =
        std::fs::read_to_string(dir.join("settled.snapshot")).expect("the snapshot exists");
    assert!(
        content.contains("SHUTDOWN-WALK") && content.contains("postmortem #1 ok"),
        "the walk's lines are IN the snapshot: {content:?}"
    );
    let spawn_banner = content.find("spawn #1").expect("the raise banner");
    let death_banner = content.find("stopped #1 (unpin)").expect("the kill banner");
    let walk = content.find("postmortem #1:").expect("the walk separator");
    let dump = content
        .find("dumped to snapshot")
        .expect("the dump separator");
    assert!(
        spawn_banner < death_banner && death_banner < walk && walk < dump,
        "raise, kill, the walk between banner and at-rest, then the dump: {content:?}"
    );

    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
