//! THE OPERATIONS REGISTRY, black-box: a walk-carried verb's story no
//! longer lives only on its issuing connection. A second connection's
//! `/sse/operations` subscription sees the registration (snapshot first,
//! changes after), every stage, and the conclusion — the terminal frame
//! the reply DTO itself. A refused task never registers; an issuer that
//! drops mid-walk orphans nothing: the walk concludes on the feed.

use crate::common::*;
use crate::helpers::*;
use serde_json::Value;
use std::time::Duration;

/// A one-process config whose raises prove themselves on a word a real
/// 0.5s in — every walk (the pin's and the restart's alike) sits mid-air
/// long enough for a second connection to subscribe and watch.
fn write_ops_config(dir: &std::path::Path, socket: &std::path::Path) -> std::path::PathBuf {
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: api\n    cmd: /bin/sh\n    args: [-c, 'sleep 0.5; echo up; sleep 30']\n    check:\n      log:\n        pattern: up\n        timeout: 5s\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    config
}

/// The registry's snapshot frame: the in-flight list. One operation's
/// view, checked field by field.
fn snapshot_view(frame: &str) -> Value {
    assert!(
        frame.contains("event: operations-snapshot"),
        "the subscription opens with the snapshot: {frame}"
    );
    let views: Vec<Value> =
        serde_json::from_str(sse_data(frame)).expect("the snapshot parses as a view array");
    assert_eq!(
        views.len(),
        1,
        "exactly one operation is in flight: {views:?}"
    );
    let view = &views[0];
    assert_eq!(view["kind"], "restart", "{view}");
    assert_eq!(
        view["targets"],
        serde_json::json!([{"name": "api", "preset": null}]),
        "{view}"
    );
    assert!(
        view["id"].is_u64(),
        "the id is the daemon-lifetime counter: {view}"
    );
    assert!(
        !view["registered_at"]
            .as_str()
            .expect("the stamp")
            .is_empty(),
        "the registration is stamped: {view}"
    );
    assert!(
        !view["stage"].is_null(),
        "the walk already spoke its first stage: {view}"
    );
    view.clone()
}

/// `a second connection sees the registration, the stages, and the
/// conclusion; a late subscriber sees only what still runs.`
#[test]
fn a_second_connection_watches_the_operation_the_issuer_streams() {
    let dir = std::env::temp_dir().join(format!("necro113-ops1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_ops_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The world stands up (plain faces register nothing — the rite
    // below is the observed operation).
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");

    // THE ISSUER: the streamed face answers exactly as ever.
    let (mut issuer, head) = open_progress(&socket, "/processes/api/restart", "{}");
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "{head}"
    );
    let first = read_one_sse_frame(&mut issuer);
    assert_eq!(progress_word(&first), "validated", "{first}");
    assert_eq!(progress_targets(&first), vec!["api".to_owned()]);

    // THE SECOND CONNECTION, subscribed while the walk sits mid-air:
    // the snapshot hands the in-flight operation...
    let (mut watcher, _) = open_sse(&socket, "/sse/operations");
    let view = snapshot_view(&read_one_sse_frame(&mut watcher));
    let id = view["id"].as_u64().expect("the id");

    // ...then the changes: stages in walk order, never a `registered`
    // replay (the event predates the subscription — its fact is already
    // in the snapshot), the conclusion ONCE, the terminal the reply DTO.
    let mut saw_progress = false;
    let concluded;
    loop {
        let frame = read_one_sse_frame(&mut watcher);
        assert!(
            frame.contains("event: operations\n"),
            "every change rides the operations event: {frame}"
        );
        let event: Value = serde_json::from_str(sse_data(&frame)).expect("the event parses");
        match event["type"].as_str().expect("the event's type") {
            "registered" => panic!("no replay of a pre-subscription event: {event}"),
            "progress" => {
                assert_eq!(event["id"], id, "{event}");
                saw_progress = true;
            }
            "concluded" => {
                assert_eq!(event["id"], id, "{event}");
                assert_eq!(
                    event["terminal"],
                    serde_json::json!({
                        "success": { "restart": { "name": "api", "attempt": 2 } }
                    }),
                    "the terminal IS the reply DTO: {event}"
                );
                concluded = true;
                break;
            }
            other => panic!("no fourth event: {other}"),
        }
    }
    assert!(concluded && saw_progress, "the story played out");

    // THE ISSUER'S OWN FACE, unchanged: the rite's tempo, frame by
    // frame, the receipt the same DTO the feed concluded with.
    let (mut words, terminal_frame) = read_to_terminal(&mut issuer);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-kill".to_owned(),
            "waiting-postmortem".to_owned(),
            "waiting-pre-spawn".to_owned(),
            "waiting-spawn".to_owned(),
            "success".to_owned(),
        ],
        "the issuer's streamed face, byte-identical: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({ "success": { "restart": { "name": "api", "attempt": 2 } } }),
        "the receipt IS the reply DTO: {terminal}"
    );
    drop(issuer);

    // THE LATE SUBSCRIBER: the entry left the snapshot at the
    // conclusion — the settled truth reads from /processes.
    let (mut late, _) = open_sse(&socket, "/sse/operations");
    let frame = read_one_sse_frame(&mut late);
    assert!(
        frame.contains("event: operations-snapshot"),
        "the subscription still opens with the snapshot: {frame}"
    );
    let views: Vec<Value> = serde_json::from_str(sse_data(&frame)).expect("the snapshot parses");
    assert!(
        views.is_empty(),
        "late subscribers see what is still running: {views:?}"
    );

    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    let _ = post_json(&socket, "/shutdown", "");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `a refused task never registers, and an issuer that drops mid-walk
/// leaves the operation running — the feed carries it to the end.`
#[test]
fn a_refused_task_never_registers_and_an_orphaned_issuer_leaves_the_story_on_the_feed() {
    let dir = std::env::temp_dir().join(format!("necro113-ops2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_ops_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (head, _) = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");

    // THE FEED, attached first, empty: nothing is in flight.
    let (mut watcher, _) = open_sse(&socket, "/sse/operations");
    let frame = read_one_sse_frame(&mut watcher);
    let views: Vec<Value> = serde_json::from_str(sse_data(&frame)).expect("the snapshot parses");
    assert!(views.is_empty(), "the registry rises empty: {views:?}");

    // THE REFUSED TASK: an unknown name fails the pin's validation —
    // before the face split, so the streamed ask gets the plain 404
    // and the registry never hears of it.
    let (refused, head) = open_progress(&socket, "/pin", r#"{"names":["ghost"]}"#);
    assert!(
        head.contains("404"),
        "a validation error replies directly: {head}"
    );
    drop(refused);
    // The feed stays silent through the idle window.
    assert_eq!(
        read_frame_tolerant(&mut watcher),
        None,
        "a validation error never registers"
    );

    // THE ORPHANED ISSUER: the streamed rite opens, is read into its
    // kill ladder, and its connection dies mid-walk.
    let (mut issuer, head) = open_progress(&socket, "/processes/api/restart", "{}");
    assert!(head.contains("200"), "{head}");
    let first = read_one_sse_frame(&mut issuer);
    assert_eq!(progress_word(&first), "validated", "{first}");
    drop(issuer);

    // THE WALK NEVER NOTICED: the feed carries the story to its end —
    // the stages and the conclusion, the terminal the reply DTO.
    let mut saw_progress = false;
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "the orphaned operation never concluded"
        );
        let frame = match read_frame_tolerant(&mut watcher) {
            None => continue,
            Some(text) if text.is_empty() => break,
            Some(text) => text,
        };
        let event: Value = serde_json::from_str(sse_data(&frame)).expect("the event parses");
        match event["type"].as_str().expect("the event's type") {
            "registered" => {
                // The registration, observed live — this watcher was
                // attached before the verb ever ran.
                assert_eq!(event["operation"]["kind"], "restart", "{event}");
                assert_eq!(
                    event["operation"]["targets"],
                    serde_json::json!([{"name": "api", "preset": null}]),
                    "{event}"
                );
            }
            "progress" => saw_progress = true,
            "concluded" => {
                assert_eq!(
                    event["terminal"],
                    serde_json::json!({
                        "success": { "restart": { "name": "api", "attempt": 2 } }
                    }),
                    "the orphan's conclusion IS the reply DTO: {event}"
                );
                break;
            }
            other => panic!("no fourth event: {other}"),
        }
    }
    assert!(saw_progress, "the stages spoke on the feed");

    // The rite landed: the fresh attempt stands, the glyph's world is
    // the settled truth.
    wait_for_process(&socket, "api", |p| {
        p["state"] == "alive" && p["restarts"] == 1
    });
    let _ = post_json(&socket, "/shutdown", "");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
