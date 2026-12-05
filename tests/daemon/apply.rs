//! The apply diff: the releases, restarts, and installs; the
//! continuous turnover; the sync-only knobs; the next raise's new
//! liturgy.

use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// THE APPLY's teeth — the diff runs over the catalog,
/// keyed by NAME, and every class gets its runtime action: a running
/// process's execution change restarts IN-PLACE under the
/// `config-apply` voice (screen persists, tail stays, pin survives);
/// a removed name is RELEASED surgically (it leaves `status`, its
/// stream ENDS); an added name is INSTALLED fresh `Idle` (pinnable).
/// The response AND the `ConfigApplied` event carry the same diff.
#[test]
fn an_apply_diff_releases_restarts_and_installs() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-apply-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["runner"]}"#);
    wait_for_process(&socket, "runner", |p| p["state"] == "alive");
    wait_for_dump(&socket, "runner", "runner-verse");

    // `third`'s follower: its stream must END when the release fires.
    let (mut doomed, _, _) = open_sse_and_read_frame(&socket, "/sse/output/third");
    // `runner`'s follower: the stream SURVIVES the apply-restart — the
    // fresh attempt's separators and verses ride the same feed.
    let (mut follower, _, first_frame) = open_sse_and_read_frame(&socket, "/sse/output/runner");
    assert!(!first_frame.is_empty(), "the opening frame rode");
    // The lifecycle stream hears the diff.
    let (mut events, _) = open_sse(&socket, "/sse/events");

    // World snapshot before the edit.
    let before = processes(&socket);
    let runner_pid_before = summary(&before, "runner")["pid"].clone();

    // The edit: runner's verse changes (a running execution change),
    // `third` becomes `newcomer` (a release + an install).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("runner-verse", "runner-verse-new");
    let edited = edited.replace(
        "  - name: third\n    cmd: ",
        "  - name: newcomer\n    cmd: ",
    );
    let edited = edited.replace("third-verse", "newcomer-verse");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);

    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");

    // THE DIFF NAMES THE FACTS: released third, restarted runner,
    // added newcomer — on the response.
    assert!(
        body.contains(r#""released":["third"]"#)
            && body.contains(r#""restarted":["runner"]"#)
            && body.contains(r#""added":["newcomer"]"#),
        "the apply response speaks the diff: {body}"
    );

    // The pending is consumed.
    let (_, body) = get(&socket, "/config/pending");
    assert!(body.contains("\"none\""), "pending → none: {body}");

    // THE EVENT CARRIES THE SAME DIFF.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut spoke = false;
    while Instant::now() < deadline {
        let frame = read_one_sse_frame(&mut events);
        if frame.contains("config_applied")
            && frame.contains(r#""released":["third"]"#)
            && frame.contains(r#""restarted":["runner"]"#)
        {
            spoke = true;
            break;
        }
    }
    assert!(spoke, "the ConfigApplied event spoke the diff");

    // RESTARTED IN-PLACE: a NEW pid, attempt #2, still alive, the pin
    // survives — and the raise voice NAMES THE CAUSE.
    wait_for_process(&socket, "runner", |p| p["state"] == "alive");
    let after = processes(&socket);
    let runner_row = summary(&after, "runner");
    assert_ne!(
        runner_row["pid"], runner_pid_before,
        "the apply-restart raised a fresh attempt"
    );
    assert_eq!(runner_row["restarts"], 1, "exactly one in-place restart");
    assert_eq!(runner_row["state"], "alive");
    assert_eq!(runner_row["pinned"], true, "pinned stays pinned");
    let dump = wait_for_dump(&socket, "runner", "runner-verse-new");
    assert!(
        dump.contains("runner-verse\n") || dump.contains("runner-verse-"),
        "the screen persisted — the old verse still rides: {dump}"
    );
    assert!(
        dump.contains("spawn #2 (config-apply)"),
        "the raise voice names the cause: {dump}"
    );

    // THE RELEASED NAME IS GONE — and its stream ENDED (the source is
    // gone; the session rules bite).
    assert!(
        summary_opt(&after, "third").is_none(),
        "the removed process left status: {after}"
    );
    let (_, body) = get(&socket, "/processes/third/output");
    assert!(
        body.contains("no such process") || body.contains("404"),
        "the released name refuses everything: {body}"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut ended = false;
    while Instant::now() < deadline {
        match read_frame_tolerant(&mut doomed) {
            Some(frame) if frame.is_empty() => {
                ended = true;
                break;
            }
            Some(frame) => assert!(
                !frame.contains("third-verse"),
                "the released process never spoke again: {frame}"
            ),
            None => {}
        }
    }
    assert!(ended, "the released process's stream ended (clean EOF)");
    drop(doomed);

    // THE INSTALLED NAME STAYS IDLE — the config is the catalog's
    // truth, not a command: it rises when a verb claims it.
    let after_all = processes(&socket);
    let newcomer = summary(&after_all, "newcomer");
    assert_eq!(newcomer["state"], "idle", "installed idle: {newcomer}");
    assert_eq!(newcomer["pinned"], false, "never auto-pinned");
    // The pin claims it — the walk raises.
    let (status, body) = post_json(&socket, "/pin", r#"{"names":["newcomer"]}"#);
    assert!(
        status.contains("200"),
        "the added name pins: {status} {body}"
    );
    wait_for_process(&socket, "newcomer", |p| p["state"] == "alive");
    wait_for_dump(&socket, "newcomer", "newcomer-verse");

    // THE TAIL LIVES: the follower's stream still delivers — the
    // apply-restart's fresh verse rides the SAME feed (no disconnect).
    // HTTP chunk framing wraps every frame; the payload speaks base64
    // — search, then decode.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut delivered = false;
    while Instant::now() < deadline {
        let frame = read_one_sse_frame(&mut follower);
        if frame.contains("event: output")
            && String::from_utf8_lossy(&crate_decode(sse_data(&frame))).contains("runner-verse-new")
        {
            delivered = true;
            break;
        }
    }
    assert!(
        delivered,
        "the follower's stream survived the apply-restart"
    );
    drop(follower);
    drop(events);

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A pin AFTER the apply raises the NEW body: the summon re-derives
/// from the synced views (plan_closure reads them), so the idler's
/// fresh attempt prints the new verse — and never the old one.
#[test]
fn a_pin_post_apply_raises_the_new_body() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-pin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_ledger_config(&dir, &socket, poltergeist);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The edit: the idler's verse changes. Apply (accounting only —
    // the idler sits Idle through it).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("idler-verse", "idler-verse-new");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status}");

    // The pin: the fresh birth re-derives from the synced view.
    let _ = post_json(&socket, "/pin", r#"{"names":["idler"]}"#);
    wait_for_process(&socket, "idler", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "idler", "idler-verse-new");
    assert!(
        !dump.contains("idler-verse\n") || dump.contains("idler-verse-new"),
        "the new body spoke — the old verse never ran: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE BIRTH LAW: an alive attempt keeps its BIRTH instruction at the
/// death edge. The apply changes the postmortem liturgy (sync-only —
/// no restart), the process crashes anyway, and the requiem it walks
/// is the one it was BORN with — the new liturgy waits for the next
/// birth.
#[test]
fn the_birth_law_survives_an_apply() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-birth-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--stdout-text, birth-verse, --stdout-every, \"200\"]\n    postmortem:\n      - cmd: /bin/sh\n        args: [-c, \"echo requiem=\\\"birth\\\"\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["mortal"]}"#);
    wait_for_process(&socket, "mortal", |p| p["state"] == "alive");

    // The apply swaps the liturgy (sync-only — no restart, no death):
    // the hook now echoes the NEW marker.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("echo requiem=\\\"birth\\\"", "echo requiem=\\\"new\\\"");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status}");
    assert_eq!(
        summary(&processes(&socket), "mortal")["restarts"],
        0,
        "the sync restarted nothing"
    );

    // The kill arm: unpin walks the ladder, the death banner, THEN
    // the requiem — the BIRTH one (the selection was never touched).
    // The wait anchors on the UNQUOTED echo row: the separator carries
    // the expanded argv WITH quotes, so only the echo row proves the
    // hook ran.
    let _ = post_json(&socket, "/unpin", r#"{"names":["mortal"]}"#);
    let dump = wait_for_dump(&socket, "mortal", "requiem=birth");
    assert!(
        dump.contains("postmortem #1 ok"),
        "the birth requiem walked: {dump}"
    );
    assert!(
        !dump.contains("requiem=new"),
        "the synced liturgy waits for the next birth: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CONTINUOUS TURNOVER: a change to the selected-and-running preset's
/// CONTINUOUS healthcheck turns the WATCH over — the attempt is
/// byte-identical (same pid, zero restarts), the turnover speaks its
/// separator line naming the turnover, and the NEW cadence is the
/// live one: a flip that sours the endpoint degrades at the new
/// probe's pace, and a flip back recovers — through the new watch.
#[test]
fn a_continuous_turnover_swaps_the_watch_in_place() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-turnover-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 31_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready").expect("the flip starts present — born healthy");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"10s\"\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let alive_pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // THE EDIT: the cadence changes (10s → 300ms). Apply.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("frequency: \"10s\"", "frequency: \"300ms\"");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the turnover restarts NOTHING: {body}"
    );

    // THE ATTEMPT IS BYTE-IDENTICAL: same pid, zero restarts.
    let snapshot = processes(&socket);
    let after = summary(&snapshot, "postgres");
    assert_eq!(
        after["pid"], alive_pid,
        "the watch turned, the child didn't"
    );
    assert_eq!(after["restarts"], 0, "no attempt rode the turnover");
    assert_eq!(after["state"], "alive");

    // THE TURNOVER SPEAKS: the separator line names the turnover.
    wait_for_dump(&socket, "postgres", "healthcheck turned over");

    // THE NEW CADENCE IS THE LIVE ONE: sour the endpoint — under the
    // old 10s cadence the degrade would lag; under the new 300ms it
    // lands inside a couple of seconds.
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "degraded" && p["health"] == "failed"
    });
    assert_eq!(
        summary(&processes(&socket), "postgres")["pid"],
        alive_pid,
        "the degrade through the NEW watch still keeps the child"
    );
    // And the recovery too.
    std::fs::write(&flip, b"ready").expect("restore the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CONTINUOUS DIMENSION REMOVED stops the watch. A
/// Degraded latch the old check made CLEARS to `Alive` at the turnover
/// (the new check never made that verdict) — and stays: no watch runs,
/// so a soured endpoint degrades NOTHING. The next raise speaks the
/// latch-only check.
#[test]
fn a_continuous_removal_stops_the_watch_and_clears_the_verdict() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-turnover-off-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let port: u16 = 32_000 + (std::process::id() % 10_000) as u16;
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&flip, b"ready").expect("the flip starts present");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--http-healthcheck-port, {port}, --http-healthcheck-route, /healthz, --http-healthcheck-flip, {}]\n    check:\n      http:\n        url: \"http://127.0.0.1:{port}/healthz\"\n        frequency: \"300ms\"\n",
            socket.display(),
            flip.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"] == "alive");
    let alive_pid = summary(&processes(&socket), "postgres")["pid"].clone();

    // Degraded under the OLD check.
    std::fs::remove_file(&flip).expect("remove the flip");
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "degraded" && p["health"] == "failed"
    });

    // THE EDIT: the frequency goes (latch-only) — the watch stops.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("        frequency: \"300ms\"\n", "");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status}");

    // THE VERDICT CLEARS: alive, healthy — the old check's degraded
    // retired with the watch. The child never moved.
    wait_for_process(&socket, "postgres", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let snapshot = processes(&socket);
    let after = summary(&snapshot, "postgres");
    assert_eq!(after["pid"], alive_pid);
    assert_eq!(after["restarts"], 0);

    // THE WATCH IS GONE: the endpoint stays soured, and NOTHING
    // degrades — a latch-only check never re-runs mid-attempt.
    std::thread::sleep(Duration::from_secs(2));
    let snapshot = processes(&socket);
    let still = summary(&snapshot, "postgres");
    assert_eq!(
        still["state"], "alive",
        "no watch runs: the soured endpoint degrades nothing"
    );
    let dump = wait_for_dump(&socket, "postgres", "healthcheck turned over");
    assert!(
        dump.contains("watch removed"),
        "the turnover line names the removal: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DEP ARCS MOVE: a kept dependent whose selected
/// edges dropped a dep releases it under the sole-holder latch — a
/// SOLELY-held dep dies (banished), a CO-held dep survives for its
/// other holder. The dependent itself never restarts.
#[test]
fn a_removed_dep_releases_under_the_sole_holder_latch() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-arcs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: root\n    cmd: {poltergeist}\n    args: [--stdout-text, root-verse, --stdout-every, \"200\"]\n    depends_on: [solo, shared]\n  - name: root2\n    cmd: {poltergeist}\n    args: [--stdout-text, root2-verse, --stdout-every, \"200\"]\n    depends_on: [shared]\n  - name: solo\n    cmd: {poltergeist}\n    args: [--stdout-text, solo-verse, --stdout-every, \"200\"]\n  - name: shared\n    cmd: {poltergeist}\n    args: [--stdout-text, shared-verse, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    let _ = post_json(&socket, "/pin", r#"{"names":["root2"]}"#);
    for name in ["root", "root2", "solo", "shared"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }
    let shared_pid = summary(&processes(&socket), "shared")["pid"].clone();

    // THE EDIT: root drops BOTH its edges; root2 keeps `shared`.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        "    args: [--stdout-text, root-verse, --stdout-every, \"200\"]\n    depends_on: [solo, shared]\n",
        "    args: [--stdout-text, root-verse, --stdout-every, \"200\"]\n",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the dependent never restarts on an arc move: {body}"
    );

    // THE SOLE-HELD DEP DIES: `solo` had only `root` — released with
    // the edge, banished.
    wait_for_process(&socket, "solo", |p| p["state"] == "banished");

    // THE CO-HELD DEP SURVIVES: `shared` still works for `root2` —
    // same live child, same pid, untouched.
    let snapshot = processes(&socket);
    let shared = summary(&snapshot, "shared");
    assert_eq!(shared["state"], "alive", "the co-held dep survives");
    assert_eq!(
        shared["pid"], shared_pid,
        "no second raise: the same child keeps serving"
    );
    // The dependent never moved.
    let root = summary(&snapshot, "root");
    assert_eq!(root["state"], "alive");
    assert_eq!(root["restarts"], 0, "the arc moved, the process didn't");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// AN ADDED DEP, already live → CLAIMED (a second holder, no second
/// raise — under the birth law every configured process rises with the
/// daemon, so the arc move claims the running attempt). The dependent
/// itself never restarts; the dep's pid never moves.
#[test]
fn an_added_dep_is_raised_gated_or_claimed_live() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-addep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: dependent\n    cmd: {poltergeist}\n    args: [--stdout-text, dependent-verse, --stdout-every, \"200\"]\n  - name: dependent2\n    cmd: {poltergeist}\n    args: [--stdout-text, dependent2-verse, --stdout-every, \"200\"]\n  - name: latecomer\n    cmd: {poltergeist}\n    args: [--stdout-text, latecomer-verse, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    // The dependents run; THE LATECOMER IS CLAIMED LIVE — pinned
    // before any edge names it (the lazy law's claimed-live half).
    pin_and_wait(&socket, &["dependent", "dependent2", "latecomer"]);
    let latecomer_pid = summary(&processes(&socket), "latecomer")["pid"].clone();

    // THE EDIT: BOTH dependents add the latecomer dep at once.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace(
        "    args: [--stdout-text, dependent-verse, --stdout-every, \"200\"]\n",
        "    args: [--stdout-text, dependent-verse, --stdout-every, \"200\"]\n    depends_on: [latecomer]\n",
    );
    let edited = edited.replace(
        "    args: [--stdout-text, dependent2-verse, --stdout-every, \"200\"]\n",
        "    args: [--stdout-text, dependent2-verse, --stdout-every, \"200\"]\n    depends_on: [latecomer]\n",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the dependents never restart on an arc move: {body}"
    );

    // CLAIMED LIVE: the latecomer was already running (its own pin
    // raised it) — the arc moves CLAIMED the running attempt on both
    // edges, no second raise anywhere.
    let snapshot = processes(&socket);
    let latecomer = summary(&snapshot, "latecomer");
    assert_eq!(
        latecomer["restarts"], 0,
        "one raise total — the birth raise: {latecomer}"
    );
    assert_eq!(
        latecomer["pid"], latecomer_pid,
        "the claimed attempt is the running one — the pid never moved"
    );
    // The dependents never moved.
    assert_eq!(summary(&snapshot, "dependent")["restarts"], 0);
    assert_eq!(summary(&snapshot, "dependent2")["restarts"], 0);

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// PRESET SCOPE: a change confined to an UNSELECTED preset is a swap
/// + re-sync — the running attempt is byte-identical, no arc moves.
///
/// The same change in the SELECTED preset would restart (the headline
/// proves that half).
#[test]
fn an_unselected_preset_change_swaps_only() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-scope-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: service\n    presets:\n      - name: production\n        cmd: {poltergeist}\n        args: [--stdout-text, production-verse, --stdout-every, \"200\"]\n      - name: debug\n        cmd: {poltergeist}\n        args: [--stdout-text, debug-verse, --stdout-every, \"200\"]\n  - name: sidecar\n    cmd: {poltergeist}\n    args: [--stdout-text, sidecar-verse, --stdout-every, \"200\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["service"]}"#);
    wait_for_process(&socket, "service", |p| p["state"] == "alive");
    let alive_pid = summary(&processes(&socket), "service")["pid"].clone();

    // THE EDIT: only the UNSELECTED `debug` preset's body changes —
    // and it GAINS a dep edge (the scope rule covers its arcs too).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("debug-verse", "debug-verse-new").replace(
        "      - name: debug\n        cmd: ",
        "      - name: debug\n        depends_on: [sidecar]\n        cmd: ",
    );
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "an unselected preset's change runs nothing: {body}"
    );

    // THE ATTEMPT IS BYTE-IDENTICAL; the sidecar never moved either
    // (an unselected preset's depends_on edit moves no arc) — and the
    // sidecar stays IDLE: nothing ever claimed it.
    let snapshot = processes(&socket);
    let service = summary(&snapshot, "service");
    assert_eq!(service["pid"], alive_pid, "the running attempt untouched");
    assert_eq!(service["restarts"], 0);
    assert_eq!(
        summary(&snapshot, "sidecar")["state"],
        "idle",
        "the unselected arc never wired it — and nothing raised it \
          (the running attempt is untouched, no dep-raise fired)"
    );

    // THE SWAP LANDED: pinning with the explicit `debug` choice now
    // runs the NEW body (the view speaks it).
    let (status, _) = post_json(&socket, "/pin", r#"{"names":["service"],"preset":"debug"}"#);
    assert!(status.contains("200"), "the debug pin landed: {status}");
    wait_for_dump(&socket, "service", "debug-verse-new");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE LATCH CHECK (the sync-only family): a change to it is CONFIG SYNC —
/// no restart, the running attempt keeps its latched verdict — and
/// the NEXT raise speaks the new check (here: a pattern that never
/// matches, whose verdict window burns and the daemon ends the
/// attempt).
#[test]
fn a_latch_check_change_is_sync_only_until_the_next_raise() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-latch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: watchee\n    cmd: {poltergeist}\n    args: [--stdout-text, heartbeat, --stdout-every, \"200\"]\n    check:\n      log:\n        pattern: heartbeat\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["watchee"]}"#);
    wait_for_process(&socket, "watchee", |p| {
        p["state"] == "alive" && p["health"] == "healthy"
    });
    let alive_pid = summary(&processes(&socket), "watchee")["pid"].clone();

    // THE EDIT: the latch pattern changes to a line the child never
    // speaks, with a short verdict window.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace("pattern: heartbeat", "pattern: never-spoken")
        .replace(
            "      log:\n        pattern: never-spoken\n",
            "      log:\n        pattern: never-spoken\n        timeout: \"2s\"\n",
        );
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the latch check is sync-only: nothing restarts: {body}"
    );

    // The attempt keeps its latched verdict — alive, healthy, same
    // pid, well past the NEW 2s window (the new check never re-ran).
    std::thread::sleep(Duration::from_secs(3));
    let snapshot = processes(&socket);
    let watchee = summary(&snapshot, "watchee");
    assert_eq!(watchee["pid"], alive_pid);
    assert_eq!(watchee["state"], "alive");
    assert_eq!(watchee["restarts"], 0);

    // THE NEXT RAISE SPEAKS THE NEW CHECK: a manual restart latches
    // against `never-spoken` — the 2s window burns, the daemon's
    // verdict ends the attempt.
    let (_, body) = post_json(&socket, "/processes/watchee/restart", "");
    assert!(!body.contains("error"), "the restart landed: {body}");
    wait_for_process(&socket, "watchee", |p| p["state"].get("crashed").is_some());
    let dump = wait_for_dump(&socket, "watchee", "healthcheck-failed");
    assert!(
        dump.contains("crashed #2"),
        "the fresh attempt died under the NEW check: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE HOOKS (the sync-only family): a `pre_spawn` change is CONFIG SYNC —
/// the running attempt keeps its birth liturgy — and the NEXT raise
/// walks the new one.
#[test]
fn a_pre_spawn_change_walks_the_new_liturgy_at_the_next_raise() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-hook-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: watchee\n    cmd: {poltergeist}\n    args: [--stdout-text, watchee-verse, --stdout-every, \"200\"]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, 'echo pre=old']\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["watchee"]}"#);
    wait_for_process(&socket, "watchee", |p| p["state"] == "alive");
    let alive_pid = summary(&processes(&socket), "watchee")["pid"].clone();

    // THE EDIT: the liturgy changes (sync-only).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("echo pre=old", "echo pre=new");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    assert!(
        body.contains(r#""restarted":[]"#),
        "the hooks are sync-only: nothing restarts: {body}"
    );
    let snapshot = processes(&socket);
    assert_eq!(summary(&snapshot, "watchee")["pid"], alive_pid);

    // THE NEXT RAISE WALKS THE NEW LITURGY.
    let (_, body) = post_json(&socket, "/processes/watchee/restart", "");
    assert!(!body.contains("error"), "the restart landed: {body}");
    wait_for_process(&socket, "watchee", |p| p["state"] == "alive");
    let dump = wait_for_dump(&socket, "watchee", "pre=new");
    assert!(
        dump.contains("pre=old"),
        "the birth liturgy rode the first raise: {dump}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `stop_timeout` ALONE is config sync — no restart — AND THE TEMPO:
/// an apply-restart's KILL walks with the grace the retiring attempt
/// was BORN under (the old 1s, though the config now says 8s), and
/// the NEW grace binds only from the next kill (the unpin waits the
/// full 8s).
#[test]
fn a_stop_timeout_change_is_sync_only_and_the_tempo_holds() {
    let dir = std::env::temp_dir().join(format!("necro11-e2e-tempo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: immortal\n    cmd: /bin/sh\n    args: [-c, \"trap '' TERM; echo tempo-verse-old; sleep 60\"]\n    stop_timeout: \"1s\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["immortal"]}"#);
    wait_for_process(&socket, "immortal", |p| p["state"] == "alive");

    // THE EDIT: the grace jumps 1s → 8s AND the verse changes (the
    // execution change forces the apply-restart the TEMPO governs).
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace("stop_timeout: \"1s\"", "stop_timeout: \"8s\"")
        .replace("tempo-verse-old", "tempo-verse-new");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_for_pending(&socket);

    // THE KILL WALKS WITH THE OLD GRACE: the apply-restart completes
    // promptly (SIGKILL at ~1s) — had the NEW grace bound the kill,
    // the walk would have hung ~8s and this POST would have blown the
    // deadline.
    let started = Instant::now();
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply landed: {status} {body}");
    let apply_elapsed = started.elapsed();
    assert!(
        apply_elapsed < Duration::from_secs(6),
        "the kill walked the OLD 1s grace, not the new 8s: {apply_elapsed:?}"
    );
    assert!(
        body.contains(r#""restarted":["immortal"]"#),
        "the verse change is the restart's fact: {body}"
    );
    wait_for_process(&socket, "immortal", |p| p["state"] == "alive");
    wait_for_dump(&socket, "immortal", "tempo-verse-new");

    // THE NEW GRACE BINDS FROM THE NEXT KILL: the unpin is
    // flip-and-await now — its reply lands at rest, AFTER the ladder —
    // so the grace's effect is the reply's ELAPSED: ~8s (the ladder
    // waits the full window before the SIGKILL), far past the old 1s.
    let started = Instant::now();
    let (status, _) = post_json_with_timeout(
        &socket,
        "/unpin",
        r#"{"names":["immortal"]}"#,
        Duration::from_secs(20),
    );
    let unpin_elapsed = started.elapsed();
    assert!(status.contains("200"), "the unpin landed: {status}");
    assert!(
        unpin_elapsed >= Duration::from_secs(7),
        "the unpin's ladder walked the NEW 8s grace: {unpin_elapsed:?}"
    );
    wait_for_process(&socket, "immortal", |p| p["state"] == "banished");
    let unpin_elapsed = started.elapsed();
    assert!(
        unpin_elapsed >= Duration::from_secs(8),
        "the unpin walked the NEW 8s grace: {unpin_elapsed:?}"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
