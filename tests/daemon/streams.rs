//! The progress streams' goldens: the walks' frames from
//! `Validated` to the receipt, the holds cascading, the gate refusal,
//! the batch rite.

use crate::common::*;
use crate::helpers::*;
use serde_json::Value;
use std::time::Duration;

/// The pin walk, streamed: the golden transition sequence — validated
/// (the target named), the walk's stages (the dep gate, the pre-spawn
/// liturgy, the spawn), then the terminal whose payload IS the pin
/// reply. Under the lazy law the pin IS the raise, so the full golden
/// dialog rides one stream.
#[test]
fn pin_streams_the_golden_from_validated_to_the_receipt() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-stream-pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (mut stream, head) = open_progress(&socket, "/pin", r#"{"names":["api"]}"#);
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "the streamed face answers with the stream content type: {head}"
    );

    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");
    assert_eq!(progress_targets(&first), vec!["api".to_owned()]);

    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-healthy-deps".to_owned(),
            "waiting-pre-spawn".to_owned(),
            "waiting-spawn".to_owned(),
            "success".to_owned(),
        ],
        "the walk's golden dialog: the cast, the stages, the receipt: {words:?}"
    );
    // The terminal carries the verb's own reply — one definition, two
    // faces: the success payload is the pin response, receipt-shaped.
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({
            "success": { "pin": { "pinned": [
                { "name": "api", "preset": "production" }
            ]}}
        }),
        "the receipt IS the reply DTO: {terminal}"
    );
    std::mem::drop(stream);

    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "api")["pinned"], true);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The restart rite, streamed: kill, postmortem, pre-spawn, spawn,
/// receipt — the walk's whole tempo, the attempt number arriving as the
/// terminal's payload.
#[test]
fn restart_streams_the_rite_from_the_kill_to_the_receipt() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-stream-restart-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The plain face stands the world up; the stream face walks the rite.
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");

    let (mut stream, head) = open_progress(&socket, "/processes/api/restart", "{}");
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "{head}"
    );
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");
    assert_eq!(progress_targets(&first), vec!["api".to_owned()]);

    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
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
        "the rite's tempo, frame by frame: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({ "success": { "restart": { "name": "api", "attempt": 2 } } }),
        "the receipt IS the reply DTO: {terminal}"
    );
    drop(stream);

    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The hold's restart, streamed: the flip is the verb, but the stream
/// follows the cascade — `validated` names the affected cast (the
/// target AND the dep its cascade will flip), the merged dep stage
/// speaks, the target's own raise speaks its stages, and the receipt
/// lands only once both legs settle. A flip-only receipt (today's
/// shape) would still the dialog before a single cascade frame.
#[test]
fn restart_streams_the_holds_cascade_from_validated_to_the_verdict() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-stream-hold-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    // The crash-once wrapper (the batch rite's own fixture): the first
    // attempt dies instantly, the revive runs the real service.
    let marker = dir.join("postgres-lived");
    let marker_display = marker.display();
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: /bin/sh\n    args: [-c, \"if [ -e {marker_display} ]; then exec {poltergeist} --stdout-text wal-now --stdout-every 200; else touch {marker_display}; sleep 0.5; exit 1; fi\"]\n    check:\n      log:\n        pattern: wal-now\n        timeout: \"5s\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE ARC, by verb: postgres's first attempt dies instantly (the
    // crash-once wrapper), and THEN api's pin walks — the gate refuses
    // on the corpse and the hold lands. Nothing revives on its own.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");

    let (mut stream, head) = open_progress(&socket, "/processes/api/restart", "{}");
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "{head}"
    );
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");
    assert_eq!(
        progress_targets(&first),
        vec!["api".to_owned(), "postgres".to_owned()],
        "the affected cast: the target and the dep its cascade flips"
    );

    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-healthy-deps".to_owned(),
            "waiting-pre-spawn".to_owned(),
            "waiting-spawn".to_owned(),
            "success".to_owned(),
        ],
        "the cascade's tempo, frame by frame: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({ "success": { "restart": { "name": "api", "attempt": 1 } } }),
        "the receipt IS the reply DTO — attempt 1: api had never risen before the flip"
    );
    drop(stream);

    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The hold's restart, streamed, the gate's refusal: the dep's check
/// never passes — the cascade flips it, its attempt rises and burns
/// the verdict, the gate refuses, the hold stands. The stream speaks
/// the dep stage and then the failure frame naming the TARGET with
/// the settle watch's own verdict words; the world is back where it
/// started (both retryable).
#[test]
fn restart_streams_the_holds_gate_refusal_as_the_failure() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-stream-refusal-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    presets:\n      - name: default\n        cmd: /bin/sh\n        args: [-c, \"sleep 30\"]\n        check:\n          log:\n            pattern: never-appears-anywhere\n            timeout: \"2s\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE ARC, by verb: postgres's check burns its window (the corpse
    // by verdict), and THEN api's pin walks — the gate refuses on the
    // corpse and the hold lands.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");

    let (mut stream, head) = open_progress(&socket, "/processes/api/restart", "{}");
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "{head}"
    );
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");
    assert_eq!(
        progress_targets(&first),
        vec!["api".to_owned(), "postgres".to_owned()],
    );

    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-healthy-deps".to_owned(),
            "failure".to_owned(),
        ],
        "the gate's tempo: the dep stage, then the refusal: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({ "failure": {
            "node": "api",
            "reason": "the walk landed deps-failed — the prior shape stands, still retryable"
        }}),
        "the failure names the target with the settle watch's verdict: {terminal}"
    );
    drop(stream);

    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");
    wait_for_process(&socket, "postgres", |p| p["state"].get("crashed").is_some());
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE PREEMPT IS AN OUTCOME: a hold's restart, streamed, banished
/// mid-cascade. The unpin's kill claim flips ANY state — the walk's
/// own `retrying-deps` included — and the bounded ladder lands
/// `banished`; the settle watch (the streamed face's universal settle)
/// concludes with the preempt's own verdict words, never the
/// catch-all's "still retryable" (the prior shape is gone — a
/// banished node is outside restart's reach). The receipt never lies:
/// the failure names the target, the kill owns the ending.
#[test]
fn restart_streams_the_banished_landing_as_the_failure() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-stream-banish-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: db\n    presets:\n      - name: default\n        cmd: /bin/sh\n        args: [-c, \"sleep 30\"]\n        check:\n          log:\n            pattern: never-appears-anywhere\n            timeout: \"2s\"\n  - name: web\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, web-up, --stdout-every, 200]\n        depends_on: [db]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE STAGING, by verb: db burns its verdict window (the corpse),
    // then web's pin walks — the gate refuses on the corpse and the
    // hold lands.
    let _ = post_json(&socket, "/pin", r#"{"names":["db"]}"#);
    wait_for_process(&socket, "db", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["web"]}"#);
    wait_for_process(&socket, "web", |p| p["state"] == "deps-failed");

    let (mut stream, head) = open_progress(&socket, "/processes/web/restart", "{}");
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "{head}"
    );
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");
    assert_eq!(
        progress_targets(&first),
        vec!["web".to_owned(), "db".to_owned()],
    );
    // THE CASCADE IS IN FLIGHT: web holds the transient, db's rite
    // burns its 2s verdict — the preempt's window. Anything arriving
    // after db's re-burn would be the gate refusal instead.
    let second = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&second), "waiting-healthy-deps", "{second}");

    // THE BANISH, mid-cascade: the unpin's kill claim takes web out of
    // `retrying-deps`; the reply lands at rest — the ladder walked, the
    // banished mark spoken.
    let (status, _) = post_json_with_timeout(
        &socket,
        "/unpin",
        r#"{"names":["web"]}"#,
        Duration::from_secs(15),
    );
    assert!(status.contains("200"), "the unpin lands: {status}");

    // THE STREAM CONCLUDES AT THE PREEMPT: the failure names web with
    // the settle watch's banished verdict — the exact words, never the
    // catch-all template.
    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    words.insert(1, "waiting-healthy-deps".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-healthy-deps".to_owned(),
            "failure".to_owned(),
        ],
        "the preempted cascade's tempo: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({ "failure": {
            "node": "web",
            "reason": "the walk landed banished — a concurrent kill owns the ending"
        }}),
        "the preempt's verdict, in its own words: {terminal}"
    );
    drop(stream);

    // THE WORLD: web rests banished (outside restart's reach); db's
    // own rite burned back to the corpse — web's kill owned web alone.
    wait_for_process(&socket, "web", |p| p["state"] == "banished");
    wait_for_process(&socket, "db", |p| p["state"].get("crashed").is_some());

    let _ = post_json(&socket, "/shutdown", "");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The preset swap, streamed: the OLD attempt dies first (the kill
/// under the seated birth grace, the postmortem settling it), the NEW
/// preset's closure proves itself (the merged `waiting-new-deps` —
/// redis rises beneath it, silently), and the fresh body raises.
/// THE WALK'S OWN ORDER — the previously-pinned shape, the shared
/// body's stages: kill → gate the new deps → drop the old deps →
/// spawn the new child. The stream reports the walk as it passes each
/// point.
#[test]
fn the_preset_swap_streams_the_new_closure_then_the_kill() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-stream-swap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let (head, _) = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");

    let (mut stream, head) =
        open_progress(&socket, "/pin", r#"{"names":["api"],"preset":"debug"}"#);
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "{head}"
    );
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");

    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-kill".to_owned(),
            "waiting-postmortem".to_owned(),
            "waiting-new-deps".to_owned(),
            "waiting-pre-spawn".to_owned(),
            "waiting-spawn".to_owned(),
            "success".to_owned(),
        ],
        "the swap's walk: the kill first, then the new closure's tempo: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({ "success": { "pin": { "pinned": [
            { "name": "api", "preset": "debug" }
        ]}}}),
        "the swap's receipt resolves the NEW preset: {terminal}"
    );
    drop(stream);

    wait_for_process(&socket, "redis", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    assert_eq!(
        summary(&processes(&socket), "api")["active_preset"],
        "debug",
        "the swap took"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The batch rite, streamed: the kicked set named at `validated`, then
/// the walks' stages MERGED — the corpse's rite (pre-spawn, spawn) and
/// the hold's cascade (one `waiting-healthy-deps`, the failed dep's own
/// raise silent beneath it) interleave as independent walks, and the
/// batch's terminal is the receipt once every walk lands. The kill
/// family's stages never appear: a revive takes down nothing, and a
/// hold has no child.
#[test]
fn restart_crashed_streams_the_batch_to_the_receipt() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-stream-batch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    // The crash-once wrapper: postgres's FIRST attempt dies instantly
    // (the corpse the sweep claims); its REVIVE takes the marker branch
    // and runs the real service — the hold's cascade has something to
    // gate on.
    let marker = dir.join("postgres-lived");
    let marker_display = marker.display();
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: /bin/sh\n    args: [-c, \"if [ -e {marker_display} ]; then exec {poltergeist} --stdout-text wal-now --stdout-every 200; else touch {marker_display}; sleep 0.5; exit 1; fi\"]\n    check:\n      log:\n        pattern: wal-now\n        timeout: \"5s\"\n  - name: api\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, server-up, --stdout-every, 200]\n        depends_on: [postgres]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE ARC, by verb: postgres's first attempt dies instantly (the
    // crash-once wrapper touches its marker and exits 1) — the corpse
    // the sweep claims — and THEN api's pin walks: the gate refuses on
    // the corpse and the deps-failed hold lands. The dependency watch
    // cannot race the hold: it strikes LIVE dependents only, and api
    // was gating.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");

    let (mut stream, head) = open_progress(&socket, "/processes/restart-crashed", "{}");
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "{head}"
    );
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");
    assert_eq!(
        progress_targets(&first),
        vec!["api".to_owned(), "postgres".to_owned()],
        "the kicked set, catalog order"
    );

    let (words, terminal_frame) = read_to_terminal(&mut stream);
    // The anchors are deterministic; the two walks' stages interleave
    // freely between them (independent walks, one merged stream): the
    // corpse's rite runs on its own task while the hold's cascade wakes
    // on the watchdog's poll, so their pre-spawn frames race. What IS
    // pinned: the cascade's stage precedes the HOLD's own raise (its
    // gate cannot open before the corpse's rite lands the dep alive —
    // a wait the stage beats by the watchdog's poll).
    assert_eq!(
        words
            .iter()
            .filter(|word| *word == "waiting-healthy-deps")
            .count(),
        1,
        "the hold's cascade stage, merged once: {words:?}"
    );
    let prespawn_positions: Vec<usize> = words
        .iter()
        .enumerate()
        .filter(|(_, word)| *word == "waiting-pre-spawn")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        prespawn_positions.len(),
        2,
        "the corpse's rite and the hold's raise each speak their liturgy: {words:?}"
    );
    let deps_position = words
        .iter()
        .position(|word| word == "waiting-healthy-deps")
        .expect("the cascade's stage");
    assert!(
        deps_position < prespawn_positions[1],
        "the cascade's stage leads the hold's own raise: {words:?}"
    );
    assert_eq!(
        words.iter().filter(|word| *word == "waiting-spawn").count(),
        2,
        "two attempt windows: {words:?}"
    );
    for absent in ["waiting-kill", "waiting-postmortem", "waiting-new-deps"] {
        assert!(
            !words.contains(&absent.to_owned()),
            "{absent} never appears in a batch of revives and holds: {words:?}"
        );
    }
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({ "success": { "restart-crashed": {
            "kicked": ["api", "postgres"]
        }}}),
        "the receipt IS the reply DTO: {terminal}"
    );
    drop(stream);

    // Every walk landed: the corpse revived, the hold's retry rose.
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    wait_for_process(&socket, "api", |p| p["state"] == "alive");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DECLARATION IS EARLY: the pin's streamed face is running — the
/// dialog's frames still flowing — while the table behind it already
/// shows the glyph lit (`pinned: true`), and the `pinned` lifecycle
/// event spoke before the root's alive. The closure's dep gates on a
/// real 0.5s latch, so the mid-walk window is wide enough to observe.
#[test]
fn the_glyph_lights_while_the_pin_walk_still_runs() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-declare-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: slowdep\n    cmd: /bin/sh\n    args: [-c, \"sleep 0.5; echo dep-ready; sleep 30\"]\n    check:\n      log:\n        pattern: dep-ready\n        timeout: 5s\n  - name: root\n    cmd: {poltergeist}\n    args: [--stdout-text, root-up, --stdout-every, 200]\n    depends_on: [slowdep]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The lifecycle reader seats FIRST — the hub's order is the needle:
    // `pinned` must speak before the root's alive.
    let (mut events, _) = open_sse(&socket, "/sse/events");

    // The streamed pin face: the dialog opens with the validated cast.
    let (mut stream, head) = open_progress(&socket, "/pin", r#"{"names":["root"]}"#);
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "the streamed face answers with the stream content type: {head}"
    );
    let first = read_one_sse_frame(&mut stream);
    assert_eq!(progress_word(&first), "validated", "{first}");
    assert_eq!(progress_targets(&first), vec!["root".to_owned()]);

    // THE DIALOG RUNS; THE GLYPH IS ALREADY LIT: the walk is mid-air —
    // the dep's latch still gating the closure — and the table behind
    // it already says pinned. The blank glyph's whole walk is the old
    // lag; this needle is its absence.
    wait_for_process(&socket, "root", |p| {
        p["pinned"] == true && p["state"] != "alive"
    });

    // The hub's tape: `pinned` spoke at the declaration stroke, before
    // the root's alive spoke at the landing.
    let mut saw_pinned = false;
    let mut concluded = false;
    let deadline = std::time::Instant::now() + Duration::from_secs(6);
    while std::time::Instant::now() < deadline {
        match read_frame_tolerant(&mut events) {
            None => continue,                         // an idle gap — keep waiting
            Some(frame) if frame.is_empty() => break, // the body ended
            Some(frame) => {
                let parsed: Value =
                    serde_json::from_str(sse_data(&frame)).expect("the event parses");
                if parsed["type"] == "pinned" && parsed["name"] == "root" {
                    saw_pinned = true;
                }
                if parsed["type"] == "state"
                    && parsed["name"] == "root"
                    && parsed["state"] == "alive"
                {
                    assert!(saw_pinned, "the pinned event spoke before the root's alive");
                    concluded = true;
                    break;
                }
            }
        }
    }
    assert!(concluded, "the root landed alive within the window");

    // The dialog concludes with the walk's golden and the receipt.
    let (mut words, terminal_frame) = read_to_terminal(&mut stream);
    words.insert(0, "validated".to_owned());
    assert_eq!(
        words,
        vec![
            "validated".to_owned(),
            "waiting-healthy-deps".to_owned(),
            "waiting-pre-spawn".to_owned(),
            "waiting-spawn".to_owned(),
            "success".to_owned(),
        ],
        "the walk's golden dialog: {words:?}"
    );
    let terminal = progress_terminal(&terminal_frame);
    assert_eq!(
        terminal,
        serde_json::json!({
            "success": { "pin": { "pinned": [
                { "name": "root", "preset": "default" }
            ]}}
        }),
        "the receipt IS the reply DTO: {terminal}"
    );
    drop(stream);

    // The landing: the closure is up, the glyph stays lit.
    wait_for_process(&socket, "slowdep", |p| p["state"] == "alive");
    wait_for_process(&socket, "root", |p| p["state"] == "alive");
    assert_eq!(summary(&processes(&socket), "root")["pinned"], true);

    let _ = post_json(&socket, "/shutdown", "");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
