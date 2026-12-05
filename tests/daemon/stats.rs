//! The telemetry stream: `/sse/stats` — the sampler's latest-value
//! frames. The live children carry real numbers (disk, memory), the
//! stamp advances per tick, and the frame's membership IS the live
//! gate: a corpse and a rested name have no row — absence is the
//! `None`.

use std::time::Duration;
use std::time::Instant;

use serde_json::Value;

use crate::common::*;
use crate::helpers::*;

/// The stats fixture: `scribe` (a real disk-writing child — the
/// accumulated-IO proof), `mortal` (crashes one second in — the corpse
/// gate), `monk` (the banish's departure row).
fn write_stats_config(
    dir: &std::path::Path,
    socket: &std::path::Path,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let spool = dir.join("scribe-spool.bin");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: scribe\n    cmd: {poltergeist}\n    args: [--disk-write-file, {}, --disk-write-every, 100]\n  - name: mortal\n    cmd: {poltergeist}\n    args: [--crash-after, 1]\n  - name: monk\n    cmd: {poltergeist}\n    args: [--stdout-text, monk-rune, --stdout-every, 200]\n",
            socket.display(),
            spool.display()
        ),
    )
    .expect("write the temp config");
    (config, spool)
}

/// One stats frame's payload, parsed.
fn stats_frame(frame: &str) -> Value {
    serde_json::from_str(sse_data(frame)).expect("the stats frame parses as JSON")
}

/// A named row out of a frame — `None` is the absence the wire speaks.
fn row_named<'a>(frame: &'a Value, name: &str) -> Option<&'a Value> {
    frame["processes"]
        .as_array()?
        .iter()
        .find(|row| row["name"] == name)
}

/// The frames' rows stay name-sorted (the sampler sorts; a stable order
/// is part of the wire's shape).
fn assert_sorted(frame: &Value) {
    let names: Vec<&str> = frame["processes"]
        .as_array()
        .expect("processes array")
        .iter()
        .map(|row| row["name"].as_str().expect("a row name"))
        .collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted, "rows are name-sorted: {names:?}");
}

/// THE LIVE STREAM: a disk-writing child's row carries real telemetry —
/// `memory_bytes` > 0 and `disk_written_bytes` > 0 (existence asserts,
/// never magnitudes — the wall-clock law), `cpu_percent` a non-negative
/// number, the pid the SAME number `/processes` reports — and the
/// stamp advances between ticks (a cadence, not a frozen stream). The
/// frame-level link fields ride every frame — present numbers, even
/// when the first ticks carry the honest 0.
#[test]
fn the_stats_stream_carries_the_live_children() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-stats-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let (config, _spool) = write_stats_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    post_json(&socket, "/pin", r#"{"names":["scribe"]}"#);
    wait_for_process(&socket, "scribe", |p| p["state"] == "alive");

    let (mut stream, head) = open_sse(&socket, "/sse/stats");
    assert!(
        head.contains("200") && head.contains("text/event-stream"),
        "the stream opens: {head}"
    );

    // Poll frames until the scribe's row carries the real facts — the
    // first samples may predate the child's first writes (the interval
    // average starts at 0.0; the spool starts empty).
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut scribe: Value = Value::Null;
    let mut last_frame: Value = Value::Null;
    while Instant::now() < deadline {
        let frame = stats_frame(&read_one_sse_frame(&mut stream));
        assert_sorted(&frame);
        if let Some(row) = row_named(&frame, "scribe")
            && row["disk_written_bytes"].as_u64().unwrap_or(0) > 0
            && row["memory_bytes"].as_u64().unwrap_or(0) > 0
        {
            scribe = row.clone();
            last_frame = frame;
            break;
        }
    }
    assert!(
        !scribe.is_null(),
        "the scribe's row never carried disk + memory"
    );
    assert!(
        scribe["cpu_percent"].as_f64().is_some_and(|cpu| cpu >= 0.0),
        "cpu_percent is a non-negative number: {scribe}"
    );
    // THE FRAME-LEVEL LINK: both fields ride every frame — u64
    // numbers (the first ticks may carry the honest 0; existence is
    // the assert, not the magnitude).
    assert!(
        last_frame["net_up_bps"].is_u64() && last_frame["net_down_bps"].is_u64(),
        "the link's up/down ride the frame: {last_frame}"
    );
    // THE SAME PID the summary reports — one live gate, one number.
    let pid = summary(&processes(&socket), "scribe")["pid"]
        .as_u64()
        .expect("alive pid");
    assert_eq!(scribe["pid"].as_u64(), Some(pid), "{scribe}");

    // Two more frames: the stamp advances — the stream is alive, and a
    // frozen one would be distinguishable from a quiet one.
    let second = stats_frame(&read_one_sse_frame(&mut stream));
    let third = stats_frame(&read_one_sse_frame(&mut stream));
    assert!(
        third["sampled_at_ms"].as_u64() > second["sampled_at_ms"].as_u64(),
        "the stamp advances per tick: {} then {}",
        second["sampled_at_ms"],
        third["sampled_at_ms"]
    );
    assert!(
        row_named(&last_frame, "scribe").is_some(),
        "the frame that concluded the wait carried the row"
    );

    let _ = post_json(&socket, "/shutdown", "");
    let _daemon = _daemon;
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// ABSENCE IS THE NONE: a crashed corpse never gains a row (its stale
/// pid stays on the handle — the state gates the frame), a rested
/// name loses its row the moment it rests — while a still-live
/// sibling keeps flowing through the same frames.
#[test]
fn absence_is_the_none_on_the_stats_stream() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-stats-none-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let (config, _spool) = write_stats_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    post_json(&socket, "/pin", r#"{"names":["scribe","mortal","monk"]}"#);
    for name in ["scribe", "mortal", "monk"] {
        wait_for_process(&socket, name, |p| p["state"] == "alive");
    }
    // Mortal dies on schedule: the corpse's row must never appear.
    wait_for_process(&socket, "mortal", |p| {
        p["state"].is_object() && !p["state"]["crashed"].is_null()
    });

    let (mut stream, _) = open_sse(&socket, "/sse/stats");
    // Poll frames until the two live rows arrive — the watch's opening
    // frame may predate the raises (latest-value: the frame standing in
    // the watch at subscribe time). THE CORPSE NEVER GAINS A ROW: that
    // holds on every frame, stale or fresh.
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let frame = stats_frame(&read_one_sse_frame(&mut stream));
        assert_sorted(&frame);
        assert!(
            row_named(&frame, "mortal").is_none(),
            "the corpse never gains a row: {frame}"
        );
        if row_named(&frame, "scribe").is_some() && row_named(&frame, "monk").is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the live rows never arrived; last: {frame}"
        );
    }
    // Two settled ticks: the live siblings keep flowing, the corpse
    // still never gains one.
    for tick in 0..2 {
        let frame = stats_frame(&read_one_sse_frame(&mut stream));
        assert_sorted(&frame);
        assert!(
            row_named(&frame, "mortal").is_none(),
            "tick {tick}: the corpse never gains a row: {frame}"
        );
        assert!(
            row_named(&frame, "scribe").is_some() && row_named(&frame, "monk").is_some(),
            "tick {tick}: the live siblings keep flowing: {frame}"
        );
    }

    // THE BANISH'S DEPARTURE: unpin monk — once it rests, the frames
    // lose its row (absence IS the None), scribe unaffected.
    post_json(&socket, "/unpin", r#"{"names":["monk"]}"#);
    wait_for_process(&socket, "monk", |p| p["state"] == "banished");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let frame = stats_frame(&read_one_sse_frame(&mut stream));
        assert_sorted(&frame);
        if row_named(&frame, "monk").is_none() && row_named(&frame, "scribe").is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the banished row never left the frames: {frame}"
        );
    }

    let _ = post_json(&socket, "/shutdown", "");
    let _daemon = _daemon;
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
