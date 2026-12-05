//! The config ledger: the pending edit and its event, the broken
//! config, the nothing-pending refusals, the discard.

use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// A config edit lands as the PENDING config, announces on the
/// lifecycle stream, and LAST ONE WINS: a second edit replaces the
/// first — one pending, the newest content's digest.
#[test]
fn a_config_edit_becomes_pending_and_the_event_fires() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-pending-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The lifecycle stream opens BEFORE the edit — the announcement
    // must ride it. (`/sse/events` speaks no opening frame; the head
    // only.)
    let (mut stream, _) = open_sse(&socket, "/sse/events");

    // The edit: runner's verse changes.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("runner-verse", "runner-verse-2");
    std::fs::write(&config, edited).expect("rewrite the config");

    let pending = wait_for_pending(&socket);
    assert_eq!(
        pending["pending"]["status"], "pending",
        "appliable: {pending}"
    );
    let first_digest = pending["pending"]["digest"]
        .as_str()
        .expect("the digest is a string")
        .to_string();

    // The announcement rides the stream (drain past any earlier
    // lifecycle frames until the config event lands).
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut announced = false;
    while Instant::now() < deadline {
        let frame = read_one_sse_frame(&mut stream);
        if frame.contains("config_changed") {
            assert!(frame.contains("pending"), "the appliable kind: {frame}");
            assert!(frame.contains(&first_digest), "the digest rides: {frame}");
            announced = true;
            break;
        }
    }
    assert!(announced, "the ConfigChanged event never rode the stream");

    // LAST ONE WINS: the second edit replaces the first — one pending,
    // the newest digest. (The slot never left `pending` between the
    // edits — the wait is on CONTENT, not on the status.)
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("runner-verse-2", "runner-verse-3");
    std::fs::write(&config, edited).expect("rewrite the config");
    let pending = wait_for_pending_where(&socket, |p| {
        p["pending"]["digest"].as_str() != Some(first_digest.as_str())
    });
    let second_digest = pending["pending"]["digest"]
        .as_str()
        .expect("the digest")
        .to_string();
    assert_ne!(
        first_digest, second_digest,
        "the newest content's digest won"
    );
    let (_, body) = get(&socket, "/config/pending");
    assert!(
        body.contains(&second_digest) && !body.contains(&first_digest),
        "one pending — the newest: {body}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A BROKEN file is a pending ERROR (the loader's verdict verbatim);
/// the daemon runs on unaffected; a later good edit supersedes it.
#[test]
fn a_broken_config_is_a_pending_error_and_the_daemon_is_unaffected() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-broken-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);

    let mut command = spawn_daemon(&config, &[]);
    command.stderr(Stdio::inherit());
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["runner"]}"#);
    wait_for_process(&socket, "runner", |p| p["state"] == "alive");

    // The broken edit.
    std::fs::write(&config, "processes:\n  - name: runner\n    junk_field: 1\n")
        .expect("write the broken config");
    let pending = wait_for_pending(&socket);
    assert_eq!(
        pending["pending"]["status"], "error",
        "the error kind: {pending}"
    );
    let message = pending["pending"]["message"]
        .as_str()
        .expect("the verbatim message")
        .to_string();
    assert!(
        message.contains("junk_field"),
        "the loader's own words name the field: {message}"
    );

    // The daemon runs on: the alive attempt lives, the read surface
    // answers, the pin machinery works.
    wait_for_process(&socket, "runner", |p| p["state"] == "alive");
    let _ = get(&socket, "/processes");
    let (_h, _b) = post_json(&socket, "/pin", r#"{"names":["idler"]}"#);
    wait_for_process(&socket, "idler", |p| p["state"] == "alive");

    // A good edit supersedes the error pending (the wait is on the
    // STATUS flip — the slot never left non-none). The fixture comes
    // back whole — the broken edit had replaced the file outright.
    write_ledger_config(&dir, &socket, poltergeist);
    let good = std::fs::read_to_string(&config).expect("read");
    let good = good.replace("idler-verse", "idler-verse-2");
    std::fs::write(&config, good).expect("rewrite");
    let pending = wait_for_pending_where(&socket, |p| p["pending"]["status"] == "pending");
    assert!(
        pending["pending"]["digest"].is_string(),
        "the good edit superseded the error: {pending}"
    );

    // And an apply against a (now-consumed) pending works.
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(
        status.contains("200"),
        "the superseding apply landed: {status}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The frozen refusals: apply and discard with NOTHING pending are
/// 409 — and a `[server]` change cannot move the socket (warned,
/// stored wholesale, the apply still lands on the OLD socket).
#[test]
fn the_verbs_refuse_nothing_pending_and_the_socket_cannot_move() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-409-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Nothing pending: both verbs refuse 409.
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("409"), "apply refuses: {status} {body}");
    assert!(
        body.contains("no pending"),
        "the refusal names itself: {body}"
    );
    let (status, body) = post_json(&socket, "/config/discard", "");
    assert!(status.contains("409"), "discard refuses: {status} {body}");

    // The edit moves the SOCKET and a body — the socket cannot move
    // mid-flight, but the apply still lands (warned, stored wholesale).
    let edited = std::fs::read_to_string(&config).expect("read");
    let edited = edited.replace("idler-verse", "idler-verse-3");
    let moved = dir.join("moved.sock");
    let edited = edited.replace(
        socket.to_str().expect("socket path"),
        moved.to_str().expect("moved path"),
    );
    std::fs::write(&config, edited).expect("rewrite");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed anyway: {status}");

    // The daemon STILL answers on the boot socket (it never moved) —
    // and the pending is consumed.
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains("\"none\""), "consumed: {body}");
    assert!(wait_for_socket(&socket), "the boot socket still serves");
    assert!(!moved.exists(), "the daemon never bound the moved socket");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DISCARD: the pending is thrown away — the FILE ON DISK STAYS
/// AS THE USER WROTE IT, and the daemon keeps respecting the old
/// config (the pin raises the OLD body).
#[test]
fn discard_keeps_the_old_config_and_the_disk_untouched() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-discard-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The edit → pending → discard.
    let edited = std::fs::read_to_string(&config).expect("read");
    let edited = edited.replace("idler-verse", "idler-verse-new");
    std::fs::write(&config, edited).expect("rewrite");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/discard", "");
    assert!(
        status.contains("200"),
        "the discard landed: {status} {body}"
    );
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains("\"none\""), "pending → none: {body}");

    // THE DISK IS THE USER'S: the file keeps the edit.
    let on_disk = std::fs::read_to_string(&config).expect("read the config");
    assert!(
        on_disk.contains("idler-verse-new"),
        "the file on disk stays as the user wrote it"
    );

    // The daemon keeps respecting the OLD config: the pin raises the
    // old body.
    let _ = post_json(&socket, "/pin", r#"{"names":["idler"]}"#);
    wait_for_process(&socket, "idler", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "idler", "idler-verse");
    assert!(
        !dump.contains("idler-verse-new"),
        "the discarded body never ran: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
