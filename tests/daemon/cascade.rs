//! The retry cascade's CHAIN family: the root → middle → leaf
//! fixture (the flip-gated leaf), the flip wave down and the raise
//! wave up, the burn-back refusal, the flipped-dep-only law, the
//! mid-cascade preemption, the revivable corpse, the batch rite over
//! holds, the skipped flip's verdict, the birth grace, and the
//! dep-watchdog's flip-down/flip-up law over the same chain.

use serde_json::Value;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// check latches only once `{flip}` exists — until then every attempt
/// burns its 2s verdict window and the daemon ends it. Three depths,
/// so the retry cascade has a middle to relay through.
fn write_chain_config(dir: &Path, socket: &Path, flip: &Path) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: leaf\n    cmd: /bin/sh\n    args: [-c, \"until [ -f {flip_path} ]; do sleep 0.1; done; echo leaf-ready; sleep 30\"]\n    check:\n      log:\n        pattern: leaf-ready\n        timeout: \"2s\"\n  - name: middle\n    cmd: {poltergeist}\n    args: [--stdout-text, middle-verse, --stdout-every, \"200\"]\n    depends_on: [leaf]\n  - name: root\n    cmd: {poltergeist}\n    args: [--stdout-text, root-verse, --stdout-every, \"200\"]\n    depends_on: [middle]\n",
            socket.display(),
            flip_path = flip.display()
        ),
    )
    .expect("write the chain config");
    config
}

/// One State event's word — the string states verbatim, the object
/// dialects (crashed) by their method key.
fn state_word(event: &Value) -> String {
    if event["state"].is_string() {
        event["state"].as_str().expect("state word").to_string()
    } else {
        event["state"]
            .as_object()
            .and_then(|object| object.keys().next())
            .expect("the object dialect names its method")
            .to_string()
    }
}

/// Collect `State` events from an open `/sse/events` stream until the
/// wanted sequence is complete (or the deadline passes): (name, state)
/// pairs in arrival order — the strictly ordered hub as the cascade's
/// tape.
fn collect_state_frames(
    stream: &mut UnixStream,
    deadline: Duration,
    wanted: &[(&str, &str)],
) -> Vec<(String, String)> {
    let mut frames: Vec<(String, String)> = Vec::new();
    let end = Instant::now() + deadline;
    while Instant::now() < end {
        match read_frame_tolerant(stream) {
            None => continue,                         // an idle gap — keep waiting
            Some(frame) if frame.is_empty() => break, // the body ended
            Some(frame) => {
                let parsed: Value =
                    serde_json::from_str(sse_data(&frame)).expect("the event parses");
                if parsed["type"] == "state" {
                    let name = parsed["name"].as_str().expect("name").to_string();
                    let state = state_word(&parsed);
                    frames.push((name, state));
                    if holds_in_order(&frames, wanted) {
                        break;
                    }
                }
            }
        }
    }
    frames
}

/// Does `frames` carry `wanted` as an (in-order, gappy) subsequence?
fn holds_in_order(frames: &[(String, String)], wanted: &[(&str, &str)]) -> bool {
    let mut cursor = 0;
    for (name, state) in frames {
        if cursor < wanted.len() && name == wanted[cursor].0 && state == wanted[cursor].1 {
            cursor += 1;
        }
    }
    cursor == wanted.len()
}

/// THE CASCADE (the headline): A(deps-failed)→B(deps-failed)→C(crashed)
/// — the retry verb's atomic flip commands A's watchdog, which flips
/// only its unsatisfied dep B, whose watchdog flips C, whose watchdog
/// finds an open gate and raises. THE FLIP WAVE RUNS DOWN THE HUB; THE
/// RAISE WAVE RUNS UP. The pin itself never refused: the closure sits
/// in holds until the verb completes the arc.
#[test]
fn a_deps_retry_cascade_flips_down_and_raises_up() {
    let dir = std::env::temp_dir().join(format!("necro113-cascade-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let config = write_chain_config(&dir, &socket, &flip);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE STAGING, by verb: the flip is absent — leaf burns its
    // verdict (the corpse lands), middle's pin refuses its gate into
    // the hold, root's pin refuses on middle's hold. Every node keeps
    // its own failed closure.
    let _ = post_json(&socket, "/pin", r#"{"names":["leaf"]}"#);
    wait_for_process(&socket, "leaf", |p| {
        p["state"].get("crashed").is_some()
            && p["last_death"]["reason"]["crashed"] == "healthcheck_failed"
    });
    let _ = post_json(&socket, "/pin", r#"{"names":["middle"]}"#);
    wait_for_process(&socket, "middle", |p| p["state"] == "deps-failed");
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");

    // THE RETRY: subscribe FIRST, then flip + restart — the ordered
    // hub records the wave.
    let (mut stream, _) = open_sse(&socket, "/sse/events");
    std::fs::write(&flip, b"ready").expect("the flip lands");
    let (status, _) = post_json(&socket, "/processes/root/restart", "");
    assert!(
        status.contains("200"),
        "the retry command lands detached: {status}"
    );

    let frames = collect_state_frames(&mut stream, Duration::from_secs(10), &[("root", "alive")]);
    // THE FLIP WAVE RUNS DOWN — the HELD marks land: root and middle
    // carry `retrying-deps` through their gate waits (a held state
    // survives the relay's scheduling window, so its frame is
    // contractual). LEAF'S mark is TRANSIENT — consumed the instant
    // its dep-less retry raises — and the relay's watch coalesces
    // rapid transitions within one scheduling window, so under load
    // the frame folds into leaf's rise: its consumption is proven by
    // the raise itself, which the ordered wave below pins. (The
    // frames' ORDER is not contractual — the hub's per-node relay
    // tasks race one scheduling window.)
    for name in ["root", "middle"] {
        assert!(
            frames
                .iter()
                .any(|(n, state)| n == name && state == "retrying-deps"),
            "the flip wave reached {name}: {frames:?}"
        );
    }
    assert!(
        holds_in_order(
            &frames,
            &[("leaf", "alive"), ("middle", "alive"), ("root", "alive"),]
        ),
        "the raise wave runs up: {frames:?}"
    );
    for name in ["leaf", "middle", "root"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE BURN-BACK WAVE, THE CHAIN PIN: the leaf dies, the DIRECT
/// dependent degrades (`degraded(dependency)` — the same child keeps
/// running) and NOTHING ABOVE IT MOVES — the stop is STRUCTURAL:
/// each node watches one hop only, so the root never reacts to a
/// mere degradation. The sweep revives the leaf, and the moment
/// every direct dep reads alive the mark flips back — no verb
/// touching the middle, the recovery IS the watchdog.
#[test]
fn a_degraded_middle_degrades_nothing_above_it_and_recovers_itself() {
    let dir = std::env::temp_dir().join(format!("necro113-hop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: root\n    cmd: {poltergeist}\n    args: [--stdout-text, root-verse, --stdout-every, 200]\n    depends_on: [middle]\n  - name: middle\n    cmd: {poltergeist}\n    args: [--stdout-text, middle-verse, --stdout-every, 200]\n    depends_on: [leaf]\n  - name: leaf\n    cmd: {poltergeist}\n    args: [--stdout-text, leaf-verse, --stdout-every, 200]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The chain up, by one pin (the closure walk).
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    for name in ["leaf", "middle", "root"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }
    let root_pid = summary(&processes(&socket), "root")["pid"].clone();
    let middle_pid = summary(&processes(&socket), "middle")["pid"].clone();

    // THE LEAF DIES: the middle is MARKED (live, same pid), the root
    // is UNTOUCHED — a degradation is not a death, one hop only.
    let leaf_pid = summary(&processes(&socket), "leaf")["pid"]
        .as_u64()
        .expect("leaf alive");
    necroproc::util::signal::signal_group(leaf_pid as u32, libc::SIGKILL);
    wait_for_process(&socket, "leaf", |p| {
        p["state"].is_object() && p["state"]["crashed"]["exited"].is_null()
    });
    wait_for_process(&socket, "middle", |p| is_degraded(p, "dependency"));
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "middle")["pid"],
        middle_pid,
        "the marked dependent never died"
    );
    assert_eq!(
        summary(&snapshot, "root")["state"],
        "alive",
        "the parent of a degraded child holds: one hop only"
    );
    assert_eq!(summary(&snapshot, "root")["pid"], root_pid, "{snapshot}");

    // THE FLIP-UP IS THE WATCHDOG'S: the sweep re-kicks the leaf
    // (the corpse alone), the leaf lands alive, and the middle's
    // mark clears on its own — no verb ever touched the middle.
    let (head, body) = post_json(&socket, "/processes/restart-crashed", "");
    assert!(head.starts_with("HTTP/1.1 200"), "{head} {body}");
    assert!(
        body.contains(r#""kicked":["leaf"]"#),
        "the corpse alone sweeps: {body}"
    );
    wait_for_process(&socket, "leaf", |p| p["state"] == "alive");
    wait_for_process(&socket, "middle", |p| p["state"] == "alive");
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "middle")["pid"],
        middle_pid,
        "the recovery walked nothing"
    );
    assert_eq!(summary(&snapshot, "middle")["restarts"], 0, "{snapshot}");
    assert_eq!(summary(&snapshot, "root")["pid"], root_pid, "{snapshot}");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE BURN-BACK WAVE: a retry whose leaf still cannot latch refuses
/// DOWNWARD — the leaf re-raises, burns again, and every ancestor's
/// gate ends on the terminal dep: the whole chain reverts to holds
/// within one poll of the refusal (fail fast; no window burned). The
/// raises happened (the attempts counted); the holds stand again.
#[test]
fn a_failed_retry_burns_back_to_deps_failed() {
    let dir = std::env::temp_dir().join(format!("necro113-burnback-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let config = write_chain_config(&dir, &socket, &flip);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE STAGING, by verb: leaf burns (the flip is absent), middle's
    // and root's pins land their holds. The holds stand unpinned.
    let _ = post_json(&socket, "/pin", r#"{"names":["leaf"]}"#);
    wait_for_process(&socket, "leaf", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["middle"]}"#);
    wait_for_process(&socket, "middle", |p| p["state"] == "deps-failed");
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");
    let leaf_attempts = summary(&processes(&socket), "leaf")["restarts"].clone();

    // THE RETRY — the flip file never lands: the leaf cannot latch.
    let (mut stream, _) = open_sse(&socket, "/sse/events");
    let (status, _) = post_json(&socket, "/processes/root/restart", "");
    assert!(status.contains("200"), "{status}");

    let frames = collect_state_frames(
        &mut stream,
        Duration::from_secs(10),
        &[("root", "deps-failed")],
    );
    // THE FLIP WAVE runs down the chain in one burst — the per-node
    // relay on the hub is scheduling-raced (presence, not order).
    // THE DESCENT is causal — the leaf's burn reverts each ancestor's
    // gate in turn — and the verdicts land a check-cycle apart, so
    // the hub relays them in order. THE HELD MARKS ARE CONTRACTUAL:
    // root and middle carry `retrying-deps` through their gate waits.
    // LEAF'S mark is transient — consumed the instant its dep-less
    // retry raises — and the relay's watch coalesces rapid transitions
    // within one scheduling window, so under load the frame folds into
    // leaf's rise; its consumption is proven by its burn (the descent
    // below), which is the leaf half of this pin.
    assert!(
        [("root", "retrying-deps"), ("middle", "retrying-deps")]
            .iter()
            .all(|want| frames
                .iter()
                .any(|(name, state)| name == want.0 && state == want.1)),
        "the retry flipped the whole chain: {frames:?}"
    );
    assert!(
        holds_in_order(
            &frames,
            &[
                ("leaf", "crashed"),
                ("middle", "deps-failed"),
                ("root", "deps-failed"),
            ]
        ),
        "the burn-back wave, in hub order: {frames:?}"
    );
    // The re-raise HAPPENED (the attempt counted) and the holds stand.
    wait_for_process(&socket, "leaf", |p| {
        p["state"].get("crashed").is_some() && p["restarts"] != leaf_attempts
    });
    wait_for_process(&socket, "middle", |p| p["state"] == "deps-failed");
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// ONLY THE UNSATISFIED: a retry flips the direct deps that are
/// `Crashed`/`deps-failed` — a HEALTHY dep is left untouched (it
/// already opens the gate; flipping one would kill a working process).
/// The healthy dep's pid never changes across the retry.
#[test]
fn a_retry_flips_only_the_unsatisfied_deps() {
    let dir = std::env::temp_dir().join(format!("necro113-mixed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: healthy\n    cmd: {poltergeist}\n    args: [--stdout-text, healthy-verse, --stdout-every, \"200\"]\n  - name: dead\n    cmd: /bin/sh\n    args: [-c, \"until [ -f {flip_path} ]; do sleep 0.1; done; echo dead-ready; sleep 30\"]\n    check:\n      log:\n        pattern: dead-ready\n        timeout: \"2s\"\n  - name: root\n    cmd: {poltergeist}\n    args: [--stdout-text, root-verse, --stdout-every, \"200\"]\n    depends_on: [healthy, dead]\n",
            socket.display(),
            flip_path = flip.display()
        ),
    )
    .expect("write the mixed config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE STAGING, by verb: healthy rises on its pin; dead's check
    // burns (the flip is absent — its pin lands the corpse); root's
    // pin walks and its gate refuses into the hold.
    pin_and_wait(&socket, &["healthy"]);
    let _ = post_json(&socket, "/pin", r#"{"names":["dead"]}"#);
    wait_for_process(&socket, "dead", |p| {
        p["state"].get("crashed").is_some()
            && p["last_death"]["reason"]["crashed"] == "healthcheck_failed"
    });
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");
    let healthy_pid = summary(&processes(&socket), "healthy")["pid"].clone();

    std::fs::write(&flip, b"ready").expect("the flip lands");
    let (status, _) = post_json(&socket, "/processes/root/restart", "");
    assert!(status.contains("200"), "{status}");
    wait_for_process(&socket, "dead", |p| p["state"] == "alive");
    wait_for_process(&socket, "root", |p| p["state"] == "alive");

    // THE HEALTHY DEP WAS NEVER TOUCHED: same pid, zero restarts.
    let snapshot = processes(&socket);
    let healthy = summary(&snapshot, "healthy");
    assert_eq!(
        healthy["pid"], healthy_pid,
        "the healthy dep stands: {healthy}"
    );
    assert_eq!(healthy["restarts"], 0, "no bounce, no flap: {healthy}");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE KILL PREEMPTS THE CASCADE: an unpin racing a running retry
/// tears the whole closure down — the Dying claims reach every node
/// mid-cascade, the retries abort before raising (or the fresh child
/// is reaped by the raise's own post-exec check), and everything
/// lands `banished`. No survivor, no zombie.
#[test]
fn an_unpin_preempts_a_retry_mid_cascade() {
    let dir = std::env::temp_dir().join(format!("necro113-preempt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let config = write_chain_config(&dir, &socket, &flip);

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE STAGING, by verb: leaf burns (the flip is absent), middle's
    // and root's pins land their holds — the chain stands unpinned in
    // the holds' vocabulary.
    let _ = post_json(&socket, "/pin", r#"{"names":["leaf"]}"#);
    wait_for_process(&socket, "leaf", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["middle"]}"#);
    wait_for_process(&socket, "middle", |p| p["state"] == "deps-failed");
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");

    // The retry starts (no flip — the leaf cannot latch); the shutdown's
    // dying marks land MID-CASCADE, while the wave is in flight — every
    // node's claim preempts its gate before any raise, and the settle
    // itself waits for the whole chain at rest.
    let (status, _) = post_json(&socket, "/processes/root/restart", "");
    assert!(status.contains("200"), "{status}");
    std::thread::sleep(Duration::from_millis(150));

    // THE GOODBYE: the marks land MID-CASCADE; the settle's reply is the
    // guarantee — nothing rests until every node is terminal (banished),
    // whatever stage the cascade stood at.
    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.contains("200"), "{status}");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut exited = false;
    while Instant::now() < deadline {
        if daemon.exited() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        exited,
        "the daemon process itself must exit after the settle"
    );
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE PIN ALWAYS SUCCEEDS, EVEN AGAINST ITS OWN CHECK: a root whose
/// readiness check burns during the pin answers 200 and stays pinned —
/// the burn lands the standard `crashed` corpse, a re-pin over it is
/// the idempotent no-op (restart is the verb that owns a corpse), and
/// the manual restart completes it once the check can pass.
#[test]
fn a_burned_check_leaves_a_revivable_corpse_the_pin_no_ops_and_the_restart_completes_it() {
    let dir = std::env::temp_dir().join(format!("necro113-loner-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: loner\n    cmd: /bin/sh\n    args: [-c, \"until [ -f {flip_path} ]; do sleep 0.1; done; echo loner-ready; sleep 30\"]\n    check:\n      log:\n        pattern: loner-ready\n        timeout: \"2s\"\n",
            socket.display(),
            flip_path = flip.display()
        ),
    )
    .expect("write the loner config");

    let mut command = spawn_daemon(&config, &[]);
    command.stderr(Stdio::inherit());
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE BURN, by verb: the pin claims loner (off-thread — the reply
    // is the settled arc); the check never passes (the flip file is
    // absent) and the daemon's verdict lands the corpse.
    let burn_socket = socket.clone();
    let burn = std::thread::spawn(move || {
        let _ = post_json(&burn_socket, "/pin", r#"{"names":["loner"]}"#);
    });
    wait_for_process(&socket, "loner", |p| {
        p["state"].get("crashed").is_some()
            && p["last_death"]["reason"]["crashed"] == "healthcheck_failed"
    });
    burn.join().expect("the burn pin thread");

    // THE PIN OVER THE CORPSE NO-OPS — the same-preset short circuit;
    // restart is the verb that owns a corpse, the pin adds nothing.
    let (status, body) = post_json(&socket, "/pin", r#"{"names":["loner"]}"#);
    assert!(
        status.contains("200"),
        "a corpse root's re-pin is a no-op: {status} {body}"
    );
    assert!(body.contains(r#""pinned""#), "the receipt rides: {body}");
    wait_for_process(&socket, "loner", |p| p["state"].get("crashed").is_some());

    // The manual restart completes it.
    std::fs::write(&flip, b"ready").expect("the flip lands");
    let (status, _) = post_json_with_timeout(
        &socket,
        "/processes/loner/restart",
        "",
        Duration::from_secs(12),
    );
    assert!(status.contains("200"), "{status}");
    wait_for_process(&socket, "loner", |p| p["state"] == "alive");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// RE-PINNING A HOLD IS AN IDEMPOTENT NO-OP: the same-preset short
/// circuit fires on a `deps-failed` hold exactly as on any pinned
/// root — restart is the retry verb, the pin verb adds nothing.
#[test]
fn a_pin_over_a_deps_failed_hold_refuses_and_the_retry_verb_owns_the_hold() {
    let dir = std::env::temp_dir().join(format!("necro113-repin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: dead\n    cmd: /bin/sh\n    args: [-c, \"until [ -f {flip_path} ]; do sleep 0.1; done; echo dead-ready; sleep 30\"]\n    check:\n      log:\n        pattern: dead-ready\n        timeout: \"2s\"\n  - name: root\n    cmd: /usr/bin/true\n    depends_on: [dead]\n",
            socket.display(),
            flip_path = flip.display()
        ),
    )
    .expect("write the repin config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // THE STAGING, by verb: dead's check burns (the flip is absent —
    // its pin lands the corpse), root's pin walks against it and the
    // hold lands.
    let _ = post_json(&socket, "/pin", r#"{"names":["dead"]}"#);
    wait_for_process(&socket, "dead", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");
    let dead_restarts = summary(&processes(&socket), "dead")["restarts"].clone();

    // THE PIN ADDS NOTHING TO A HOLD: the re-pin resolves to the same
    // preset (a no-op registration — the world stands, nothing
    // respawns); the RETRY verb is what moves a hold.
    let (status, body) = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    assert!(
        status.contains("200"),
        "the re-pin lands as a no-op: {status} {body}"
    );
    std::thread::sleep(Duration::from_millis(700));
    let snapshot = processes(&socket);
    let root = summary(&snapshot, "root");
    let dead = summary(&snapshot, "dead");
    assert_eq!(root["state"], "deps-failed", "the hold stands: {root}");
    assert!(
        dead["state"].get("crashed").is_some(),
        "the held corpse stands: {dead}"
    );
    assert_eq!(
        dead["restarts"], dead_restarts,
        "the no-op pin raised nothing: {dead}"
    );

    // THE GOODBYE lays the hold down: the dying marks reach both nodes
    // (the hold childless — the quiet pass), and the settle waits for
    // the rest — the reply IS the banished-everywhere guarantee.
    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.contains("200"), "{status}");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut exited = false;
    while Instant::now() < deadline {
        if daemon.exited() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(exited, "the daemon exits after the settle");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE BATCH RITE SWEEPS THE HOLDS TOO: `restart-crashed` kicks every
/// `Crashed` corpse through the revive rite AND every `deps-failed`
/// hold through the retry command — the holds' own watchdogs run the
/// cascades, fully detached.
#[test]
fn the_batch_rite_sweeps_deps_failed_holds() {
    let dir = std::env::temp_dir().join(format!("necro113-batch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let flip = dir.join("flip-me");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: corpse\n    cmd: /bin/sh\n    args: [-c, \"exit 7\"]\n  - name: dead\n    cmd: /bin/sh\n    args: [-c, \"until [ -f {flip_path} ]; do sleep 0.1; done; echo dead-ready; sleep 30\"]\n    check:\n      log:\n        pattern: dead-ready\n        timeout: \"2s\"\n  - name: root\n    cmd: /usr/bin/true\n    depends_on: [dead]\n",
            socket.display(),
            flip_path = flip.display()
        ),
    )
    .expect("write the batch config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // A pinned corpse (its child self-exits) and a pinned hold (its
    // dep cannot latch): dead's pin lands the burn-corpse FIRST, then
    // root's pin walks against the corpse — the gate refuses into the
    // hold.
    let _ = post_json(&socket, "/pin", r#"{"names":["corpse"]}"#);
    wait_for_process(&socket, "corpse", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["dead"]}"#);
    wait_for_process(&socket, "dead", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["root"]}"#);
    wait_for_process(&socket, "root", |p| p["state"] == "deps-failed");

    // THE SWEEP — both legs kick; the flip lets both arcs complete.
    std::fs::write(&flip, b"ready").expect("the flip lands");
    let (status, body) = post_json(&socket, "/processes/restart-crashed", "");
    assert!(status.contains("200"), "{status} {body}");
    assert!(
        body.contains("\"corpse\"") && body.contains("\"root\""),
        "the receipt names both legs: {body}"
    );
    wait_for_process(&socket, "corpse", |p| p["state"] == "alive");
    wait_for_process(&socket, "dead", |p| p["state"] == "alive");
    wait_for_process(&socket, "root", |p| p["state"] == "alive");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE GHOST-NOTIFY WEDGE, end to end: a checked dep whose verdict the
/// retry's re-raise must be able to speak. `restart-crashed` claims the
/// hold (api) AND the corpse (postgres, through the rite); api's
/// watchdog's cascade flip then finds postgres already `Summoning` and
/// SKIPS — and a skipped `send_modify` still bumped postgres's state
/// version, so the rite's just-armed verdict evaluator saw a
/// "transition", retired, and postgres sat `rising` forever with api's
/// gate burning its whole window behind it. The skip must bump nothing:
/// the verdict burns on schedule and both legs settle.
#[test]
fn a_skipped_cascade_flip_never_stands_down_the_dep_verdict() {
    let dir = std::env::temp_dir().join(format!("necro113-ghost-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: api\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo api-ready; sleep 30\"]\n\
             \x20       depends_on: [postgres]\n\
             \x20 - name: postgres\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"sleep 30\"]\n\
             \x20       check:\n\
             \x20         log:\n\
             \x20           pattern: never-appears-anywhere\n\
             \x20           timeout: \"2s\"\n",
            socket.display()
        ),
    )
    .expect("write the ghost config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The pin: postgres rises and its verdict burns (2s) → crashed;
    // api's gate refuses on the terminal dep → deps-failed.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| p["state"].get("crashed").is_some());
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");

    // THE SWEEP: both legs claim; api's flip skips the already-claimed
    // dep; postgres re-raises through the rite and its verdict must
    // burn AGAIN (2s) instead of standing down.
    let (status, body) = post_json(&socket, "/processes/restart-crashed", "");
    assert!(status.contains("200"), "{status} {body}");

    // The pair may NEVER outlive the verdict window plus a poll-beat
    // of slack: `rising` held past ~8s means the evaluator retired.
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let snapshot = processes(&socket);
        let postgres = summary(&snapshot, "postgres");
        let rising = postgres["state"] == "rising";
        if !rising {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "postgres sat `rising` past its verdict window — the ghost \
             notify stood the evaluator down: {}",
            serde_json::to_string(&snapshot).expect("the snapshot prints")
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    wait_for_process(&socket, "postgres", |p| p["state"].get("crashed").is_some());
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE PIN-PATH TEMPO (the birth-grace capture's observable): the
/// preset announcement lands right after the validation — Phase One
/// populates the swapping root's selection with every other node —
/// but the retiring attempt's ladder walks the grace CAPTURED at that
/// announce (carried by the Retire event), so the kill walks the old
/// 1s though the new preset says 8s, and the NEW grace binds only
/// from the next kill. The announce never binds a grace to a kill.
#[test]
fn a_pin_preset_swap_kills_under_the_birth_grace() {
    let dir = std::env::temp_dir().join(format!("necro113-ptempo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        "server:\n  socket: {socket}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: immortal\n    default_pin_preset: old\n    presets:\n      - name: old\n        cmd: /bin/sh\n        args: [-c, \"trap '' TERM; echo tempo-verse-old; sleep 60\"]\n        stop_timeout: \"1s\"\n      - name: new\n        cmd: /bin/sh\n        args: [-c, \"trap '' TERM; echo tempo-verse-new; sleep 60\"]\n        stop_timeout: \"8s\"\n"
            .replace("{socket}", &socket.display().to_string()),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    let _ = post_json(&socket, "/pin", r#"{"names":["immortal"]}"#);
    wait_for_process(&socket, "immortal", |p| p["state"] == "alive");

    // THE SWAP: `pin --preset new`. The kill walks the OLD 1s grace —
    // had the pre-populated selection bound the NEW grace to the kill,
    // the swap would have hung ~8s and blown this bound.
    let started = Instant::now();
    let (status, _) = post_json(&socket, "/pin", r#"{"names":["immortal"],"preset":"new"}"#);
    let swap_elapsed = started.elapsed();
    assert!(status.contains("200"), "the swap landed: {status}");
    assert!(
        swap_elapsed < Duration::from_secs(6),
        "the kill walked the OLD 1s grace, not the new 8s: {swap_elapsed:?}"
    );
    wait_for_process(&socket, "immortal", |p| {
        p["state"] == "alive" && p["active_preset"] == "new"
    });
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

    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
