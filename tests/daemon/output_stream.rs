//! The output tape, end to end (124): `GET /stream/{name}/output`
//! answers octet and carries a live process's bytes RAW (the
//! de-chunked body is what the child wrote, no base64, no SSE), both
//! routes carry the same bytes, and a follower's body ends when the
//! daemon shuts down — a body that never completes would hang the
//! graceful shutdown.

use std::io::Read;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use crate::common::*;
use crate::helpers::*;

#[test]
fn banner_timezone_syncs_live_without_rewriting_history() {
    let dir = temp_e2e_dir("banner-zone-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let write = |setting: &str| {
        std::fs::write(
            &config,
            format!(
                "server:
  socket: {}
  cols: 160
  {setting}
processes:
  - name: app
    cmd: /bin/sleep
    args: ['60']
    on_healthy:
      - cmd: /bin/true
  - name: broken
    cmd: /missing/necroproc-executable
",
                socket.display()
            ),
        )
        .unwrap();
    };
    write("timezone: Asia/Bangkok");
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let (mut tape, _) = open_octet(&socket, "/stream/app/output");
    pin_and_wait(&socket, &["app"]);
    let pid = || summary(&processes(&socket), "app")["pid"].as_u64().unwrap();
    let original = pid();
    let live = String::from_utf8_lossy(tape.read_until(b"on-healthy #1 ok"));
    let dump = wait_for_dump(&socket, "app", "on-healthy #1 ok");
    let stamps: Vec<_> = live
        .split("─── ")
        .skip(1)
        .filter_map(|line| line.split_once(" · [default]").map(|(stamp, _)| stamp))
        .collect();
    assert_eq!(stamps.len(), 3, "{live}");
    for stamp in stamps {
        assert!(stamp.ends_with("+07:00") && dump.contains(stamp), "{dump}");
    }
    let (_seat, _, frame) = open_sse_and_read_frame(&socket, "/sse/resize-seat?process=app");
    let grant: serde_json::Value = serde_json::from_str(sse_data(&frame)).unwrap();
    for (setting, rows, offset) in [
        ("timezone: Asia/Kathmandu", 25, "+05:45"),
        ("timezone: Bad/Zone", 26, "+05:45"),
        ("", 27, "Z"),
    ] {
        write(setting);
        let pending = wait_for_pending(&socket);
        let (head, _) = post_json(&socket, "/config/apply", "");
        if setting.contains("Bad") {
            assert!(pending.to_string().contains("server.timezone"), "{pending}");
            assert!(head.contains("409"), "{head}");
            assert!(post_json(&socket, "/config/discard", "").0.contains("200"));
        } else {
            assert!(head.contains("200"), "{head}");
        }
        assert_eq!(pid(), original);
        let request =
            serde_json::json!({"process":"app","rows":rows,"cols":160,"token":grant["token"]});
        assert!(
            post_json(&socket, "/resize", &request.to_string())
                .0
                .contains("200")
        );
        let marker = format!("resized to {rows}×160");
        let screen = wait_for_dump(&socket, "app", &marker);
        assert!(
            screen.contains(&format!("{offset} · [default] · {marker}")),
            "{screen}"
        );
        assert_eq!(screen.matches("resized to").count(), 1, "{screen}");
        assert!(screen.contains("+07:00 · [default] · spawn #1"), "{screen}");
        if rows == 26 {
            let (mut failed, _) = open_octet(&socket, "/stream/broken/output");
            post_json(&socket, "/pin", r#"{"names":["broken"]}"#);
            let marker = "spawn #1 (spawn) failed";
            let live = String::from_utf8_lossy(failed.read_until(marker.as_bytes()));
            let screen = wait_for_dump(&socket, "broken", marker);
            let (prefix, _) = live
                .rsplit_once(" · [default] · spawn #1 (spawn) failed")
                .unwrap();
            let (_, stamp) = prefix.rsplit_once("─── ").unwrap();
            assert!(
                stamp.ends_with("+05:45") && screen.contains(stamp),
                "{live}"
            );
        }
    }
}

#[test]
fn child_clear_policy_is_captured_at_spawn() {
    let dir = temp_e2e_dir("child-clear-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let write = |spawn, child| {
        std::fs::write(
            &config,
            format!(
                "server:\n  socket: {}\n  rows: 12\n  cols: 100
processes:
  - name: app
    screen: {{clear_on_start: {spawn}, preserve_scrollback: {child}}}
    cmd: /bin/sh
    args: [-c, 'cat before; while test ! -f go; do sleep 0.05; done; cat after; exec sleep 60']
",
                socket.display()
            ),
        )
        .unwrap();
    };
    let policies = [(false, true), (false, false), (true, false), (true, true)];
    write(policies[0].0, policies[0].1);
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let go = dir.join("go");
    for (i, (spawn, child)) in policies.into_iter().enumerate() {
        let (mut tape, _) = open_octet(&socket, "/stream/app/output");
        let before = format!("saved-{i}\n{}visible-{i}", "row\n".repeat(15));
        std::fs::write(dir.join("before"), before).unwrap();
        std::fs::write(dir.join("after"), format!("\x1b[3J\x1b[H\x1b[2Jfresh-{i}")).unwrap();
        if i == 0 {
            pin_and_wait(&socket, &["app"]);
        } else {
            assert!(
                post_json(&socket, "/processes/app/restart", "")
                    .0
                    .contains("200")
            );
        }
        tape.read_until(format!("visible-{i}").as_bytes());
        let pid = summary(&processes(&socket), "app")["pid"].as_u64().unwrap();
        let (next_spawn, next_child) = policies[(i + 1) % policies.len()];
        write(next_spawn, next_child);
        wait_for_pending(&socket);
        assert!(post_json(&socket, "/config/apply", "").0.contains("200"));
        assert_eq!(summary(&processes(&socket), "app")["pid"], pid);
        assert!(
            get(&socket, "/processes/app/output")
                .1
                .contains(&format!("visible-{i}"))
        );
        std::fs::write(&go, "").unwrap();
        let live = String::from_utf8_lossy(tape.read_until(format!("fresh-{i}").as_bytes()));
        let (birth, clear) = live.rsplit_once(&format!("visible-{i}")).unwrap();
        assert_eq!(birth.contains("\x1b[22J\x1b[H\x1b[2m─── "), spawn);
        let expected = if child {
            "\x1b[H\x1b[22J"
        } else {
            "\x1b[3J\x1b[H\x1b[2J"
        };
        assert_eq!(clear, format!("{expected}fresh-{i}"));
        let viewport = get(&socket, "/processes/app/output").1;
        assert!(viewport.contains(&format!("fresh-{i}")) && !viewport.contains("visible-"));
        let history = wait_for_dump(&socket, "app", &format!("fresh-{i}"));
        for marker in ["saved", "visible"] {
            assert_eq!(
                history.contains(&format!("{marker}-{i}")),
                child,
                "{history:?}"
            );
        }
        std::fs::remove_file(&go).unwrap();
    }
    let _ = post_json(&socket, "/shutdown", "");
}

#[test]
fn spawn_clear_follows_the_incoming_policy_on_the_screen_and_live_tape() {
    let dir = temp_e2e_dir("spawn-clear-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let marker = dir.join("marker");
    let trigger = dir.join("trigger");
    std::fs::write(&trigger, "initial").unwrap();
    std::fs::write(&marker, "first-child\n").unwrap();
    let yaml = format!(
        "server:\n  socket: {}\n  rows: 24\n  cols: 100\nprocesses:
  - name: app
    screen: {{clear_on_start: true}}
    watches: [./trigger]
    cmd: /bin/sh
    args: [-c, 'cat marker; exec sleep 60']
    pre_spawn:
      - cmd: /bin/sh
        args: [-c, 'test -f marker']
",
        socket.display()
    );
    std::fs::write(&config, &yaml).unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let (mut tape, head) = open_octet(&socket, "/stream/app/output");
    assert!(head.contains("200"), "{head}");
    pin_and_wait(&socket, &["app"]);
    let clear = "\x1b[22J\x1b[H\x1b[2m─── ";
    let first = String::from_utf8_lossy(tape.read_until(b"first-child"));
    let (hooks, birth) = first.split_once(clear).expect("clear before first spawn");
    assert!(hooks.contains("pre-spawn #1 ok"));
    assert!(birth.contains("spawn #1 (spawn)"));
    let restart = || {
        let (status, _) = post_json(&socket, "/processes/app/restart", "");
        assert!(status.contains("200"), "{status}");
    };
    let sync = |enabled| {
        let pid = summary(&processes(&socket), "app")["pid"].as_u64().unwrap();
        std::fs::write(
            &config,
            yaml.replace("true", if enabled { "true" } else { "false" }),
        )
        .unwrap();
        wait_for_pending(&socket);
        assert!(post_json(&socket, "/config/apply", "").0.contains("200"));
        assert_eq!(summary(&processes(&socket), "app")["pid"], pid);
    };
    let viewport = || get(&socket, "/processes/app/output").1;
    sync(false);
    std::fs::write(&marker, "second-child\n").unwrap();
    restart();
    tape.read_until(b"second-child");
    assert!(viewport().contains("first-child"));
    sync(true);
    assert!(viewport().contains("second-child"));
    std::fs::write(&marker, "third-child\n").unwrap();
    restart();
    let live = String::from_utf8_lossy(tape.read_until(b"third-child"));
    assert_eq!(live.matches(clear).count(), 2, "{live}");
    assert!(
        live.rsplit_once(clear)
            .unwrap()
            .1
            .contains("spawn #3 (manual-restart)")
    );
    let screen = viewport();
    assert!(screen.contains("third-child") && !screen.contains("second-child"));
    let history = wait_for_dump(&socket, "app", "third-child");
    assert_eq!(history.matches("second-child").count(), 1, "{history}");
    let (previous, _) = history.split_once("spawn #3 (manual-restart)").unwrap();
    assert!(previous.contains("second-child"), "{history}");
    std::fs::write(&marker, "fourth-child\n").unwrap();
    std::fs::write(&trigger, "changed").unwrap();
    let live = String::from_utf8_lossy(tape.read_until(b"fourth-child"));
    assert!(
        live.rsplit_once(clear)
            .unwrap()
            .1
            .contains("spawn #4 (file-change)")
    );
    assert!(!viewport().contains("third-child"));
    std::fs::remove_file(&marker).unwrap();
    restart();
    let live = String::from_utf8_lossy(tape.read_until(b"pre-spawn #1 failed"));
    assert_eq!(live.matches(clear).count(), 3, "{live}");
    assert!(viewport().contains("fourth-child"));
    let _ = post_json(&socket, "/shutdown", "");
}

/// THE TAPE, LIVE: the head speaks `application/octet-stream`, and the
/// de-chunked body carries the child's banner VERBATIM — the marker's
/// literal bytes appearing is the raw proof (base64 of it could not).
#[test]
fn the_stream_route_carries_a_live_process_raw() {
    let dir = temp_e2e_dir("necro124-tape-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: tapecast\n    cmd: {poltergeist}\n    args: [--stdout-text, banner124, --stdout-every, 200]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["tapecast"]);
    wait_for_process(&socket, "tapecast", |p| p["state"] == "alive");

    let (mut reader, head) = open_octet(&socket, "/stream/tapecast/output");
    assert!(head.contains("200"), "{head}");
    assert!(
        head.contains("application/octet-stream"),
        "the tape's media type: {head}"
    );
    assert!(
        !head.contains("text/event-stream"),
        "the tape is not SSE: {head}"
    );

    reader.read_until(b"banner124");
    assert!(
        reader.clean().windows(9).any(|w| w == b"banner124"),
        "the banner rides verbatim: {}",
        String::from_utf8_lossy(reader.clean())
    );

    let _ = post_json(&socket, "/shutdown", "");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// ONE LAW, TWO ROUTES: a marker emitted after BOTH routes subscribed
/// arrives base64-decoded on the old face and raw on the new — the
/// same bytes the pump broadcast.
#[test]
fn both_routes_carry_the_same_bytes() {
    let dir = temp_e2e_dir("necro124-twins-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: twincast\n    cmd: {poltergeist}\n    args: [--stdout-text, twin124-marker, --stdout-every, 300]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["twincast"]);
    wait_for_process(&socket, "twincast", |p| p["state"] == "alive");

    // Subscribe the OLD route first (its opening snapshot frame
    // consumed), then the new — both live before the next emission.
    let (mut sse, _head, _snapshot) = open_sse_and_read_frame(&socket, "/sse/output/twincast");
    let (mut reader, _octet_head) = open_octet(&socket, "/stream/twincast/output");

    // THE MARKER, on the old route: frames until one decodes to it.
    let mut old_bytes = Vec::new();
    for _ in 0..20 {
        let frame = read_one_sse_frame(&mut sse);
        old_bytes = crate_decode(sse_data(&frame));
        if old_bytes.windows(14).any(|w| w == b"twin124-marker") {
            break;
        }
    }
    assert!(
        old_bytes.windows(14).any(|w| w == b"twin124-marker"),
        "the old route carried the marker (decoded): {}",
        String::from_utf8_lossy(&old_bytes)
    );

    // THE SAME MARKER, on the new route: raw.
    reader.read_until(b"twin124-marker");
    assert!(
        reader.clean().windows(14).any(|w| w == b"twin124-marker"),
        "the new route carried it raw: {}",
        String::from_utf8_lossy(reader.clean())
    );

    let _ = post_json(&socket, "/shutdown", "");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FOLLOWER'S END: the tape body ends when the daemon shuts down
/// — the goodbye outranks everything. `Connection: close` makes the
/// body's end the socket's EOF, readable as a completed `read_to_end`;
/// a hang would trip the read timeout.
#[test]
fn a_stream_follower_ends_when_the_daemon_shuts_down() {
    let dir = temp_e2e_dir("necro124-follower-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: lastcast\n    cmd: {poltergeist}\n    args: [--stdout-text, last124, --stdout-every, 300]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["lastcast"]);
    wait_for_process(&socket, "lastcast", |p| p["state"] == "alive");

    // The follower, Connection: close — the body's end is the EOF.
    let mut stream = UnixStream::connect(&socket).expect("connect for the tape");
    stream
        .write_all(
            b"GET /stream/lastcast/output HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n",
        )
        .expect("write the request");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte).expect("head byte");
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    assert!(
        String::from_utf8_lossy(&head).contains("application/octet-stream"),
        "the tape's head: {}",
        String::from_utf8_lossy(&head)
    );

    // Prove the tape LIVE before the goodbye: a chunk flows.
    let mut live = [0u8; 256];
    let n = stream.read(&mut live).expect("tape bytes flow");
    assert!(n > 0, "the tape streamed before the shutdown");

    // THE GOODBYE: the body must end — a hang trips the read timeout.
    let _ = post_json(&socket, "/shutdown", "");
    let mut remainder = Vec::new();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set the read timeout");
    stream
        .read_to_end(&mut remainder)
        .expect("the tape body ended when the daemon shut down (no graceful-shutdown hang)");
}

// ── 126: the client adopts the tape ──

/// A stderr mirror of [`crate::helpers::Pipe`]: the same reader
/// thread over the child's stderr, for the tests that read the
/// follower's own words (the version warning, the recovery's gap
/// line).
fn take_stderr(child: &mut std::process::Child) -> crate::helpers::Pipe {
    use std::io::Read;
    use std::sync::Mutex;
    let mut stderr = child.stderr.take().expect("piped stderr");
    let buffer = std::sync::Arc::new(Mutex::new(String::new()));
    let shared = std::sync::Arc::clone(&buffer);
    std::thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        loop {
            match stderr.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut buffer = shared.lock().expect("pipe lock");
                    buffer.push_str(&String::from_utf8_lossy(&chunk[..n]));
                }
            }
        }
    });
    crate::helpers::Pipe(buffer)
}

/// THE OLD DAEMON'S WORLD, END TO END: an axum fixture that speaks
/// `/health` (a version, so the mismatch warning speaks its piece)
/// and `/sse/output/{name}` — but NO tape route. The real
/// `necroproc tail` meets the bare 404 and falls back: the fixture's
/// base64 frames arrive on tail's stdout DECODED — the client's own
/// adaptation, live.
#[test]
fn a_client_meeting_a_daemon_without_the_stream_route_falls_back() {
    use std::sync::atomic::AtomicUsize;

    let dir = temp_e2e_dir("necro126-fb-");
    let socket = dir.join("fixture.sock");

    // The stale daemon: health names 0.0.1; the output face speaks
    // the old frames — a snapshot, then a marker every 200ms; the
    // tape route does not exist (a bare 404 answers it).
    let _ = std::fs::remove_file(&socket);
    let socket_for_serve = socket.clone();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("the fixture runtime");
        runtime.block_on(async move {
            let hits = std::sync::Arc::new(AtomicUsize::new(0));
            let router = axum::Router::new()
                .route(
                    "/health",
                    axum::routing::get(|| async {
                        axum::Json(necroproc::wire::HealthFrame {
                            sealed: false,
                            version: Some("0.0.1".to_owned()),
                        })
                    }),
                )
                .route(
                    "/sse/output/{name}",
                    axum::routing::get(move |_p: axum::extract::Path<String>| {
                        let hits = std::sync::Arc::clone(&hits);
                        async move {
                            let _ = hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            // The frame type is spelled out: the sender
                            // moves into a spawned thread below, and the
                            // channel's item type must be whole by then.
                            type Frame =
                                Result<axum::response::sse::Event, std::convert::Infallible>;
                            let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Frame>();
                            let _ = tx.send(Ok(axum::response::sse::Event::default()
                                .event("snapshot")
                                .data(necroproc::wire::sse::encode_snapshot(
                                    "fixture-126-snapshot",
                                ))));
                            std::thread::spawn(move || {
                                loop {
                                    std::thread::sleep(Duration::from_millis(200));
                                    if tx
                                        .send(Ok(axum::response::sse::Event::default()
                                            .event("output")
                                            .data(necroproc::wire::sse::encode_output(
                                                &necroproc::entity::OutputChunk::from(
                                                    b"fixture-126-marker\n".to_vec(),
                                                ),
                                            ))))
                                        .is_err()
                                    {
                                        break;
                                    }
                                }
                            });
                            let frames = tokio_stream::wrappers::UnboundedReceiverStream::new(rx);
                            axum::response::sse::Sse::new(frames)
                        }
                    }),
                );
            let listener =
                tokio::net::UnixListener::bind(&socket_for_serve).expect("bind the fixture");
            let _ = axum::serve(listener, router).await;
        });
    });

    // The follower: the socket env names the fixture; the mismatch
    // warning rides stderr (a stale daemon, named), the frames ride
    // stdout decoded.
    let mut tail = crate::helpers::spawn_cli(
        &dir,
        &["tail", "fixture", "--history"],
        &[(
            "NECROPROC_SOCKET",
            socket.to_str().expect("the fixture socket is utf-8"),
        )],
    )
    .spawn()
    .expect("spawn tail against the stale daemon");
    let pipe = crate::helpers::Pipe::take(&mut tail);
    let stderr = take_stderr(&mut tail);
    crate::helpers::wait_pipe(&pipe, "fixture-126-marker", 10);
    assert!(
        pipe.contains("fixture-126-snapshot"),
        "the snapshot frame decoded first: {}",
        pipe.text()
    );
    let spoken = stderr.text();
    assert!(
        spoken.contains("0.0.1"),
        "the version mismatch still speaks its warning: {spoken}"
    );
    necroproc::util::signal::signal_group(tail.id(), libc::SIGINT);
    let _ = crate::helpers::wait_exit(&mut tail, 15);
    std::fs::remove_dir_all(&dir).ok();
}

/// THE STRETCH: a real daemon, a real flood, a real follower wedged
/// on its own stdout pipe. The lag arms the quiet window; the flood
/// ends; the follower un-wedges inside the quiet that follows (every
/// push after it — the markers — would restart the window); the window
/// expires, the body ends — and the recovery speaks: ONE gap line on
/// stderr, the follow continues, the post-gap markers ride stdout.
#[test]
fn tail_speaks_the_gap_on_stderr_and_keeps_following() {
    let dir = temp_e2e_dir("necro126-gap-");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    // The flood: 20 MB through the PTY — past the output ring's whole
    // capacity (1024 chunks of at most 16 KiB) whatever the PTY's read
    // sizes, so the wedged follower lags for certain — then five
    // seconds of quiet (the window needs 500 ms of it after the
    // follower catches up), then the post-gap markers forever.
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: gapflood\n    cwd: ~\n    cmd: /bin/sh\n    args: [\"-c\", \"yes gapflood-marker-126 | head -c 20000000; sleep 5; while true; do echo post-gap-marker-126; sleep 0.2; done\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    pin_and_wait(&socket, &["gapflood"]);
    wait_for_process(&socket, "gapflood", |p| p["state"] == "alive");

    // The follower, BEFORE the flood's bulk: it subscribes, then its
    // stdout pipe fills and it wedges — nothing reads its stdout until
    // the un-wedging below, so the lag is real. (stderr is drained from
    // the start: the gap line must be able to land.) The config is
    // named: the client's search reads `./necroproc.yaml` from ITS cwd
    // (the package root under cargo), not from this test's temp dir.
    let config_arg = config.to_str().expect("the temp config path is utf-8");
    let mut tail = crate::helpers::spawn_cli(
        &dir,
        &["tail", "gapflood", "--history", "--config", config_arg],
        &[],
    )
    .spawn()
    .expect("spawn tail into the flood");
    let stderr = take_stderr(&mut tail);

    // THE FLOOD'S END, OBSERVED — never a sleep: a healthy second
    // follower reads the same tape until it has carried past the
    // ring's capacity and then sees a quiet stretch. That is the
    // script's sleep beginning, and the moment to un-wedge: the wedged
    // follower's lag is in the ring, and the quiet ahead is the
    // window's. (How long the flood takes is the daemon's business —
    // the engine's speed, the machine's load — and none of it is
    // timed here.)
    let probe_socket = socket.clone();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("the probe's runtime");
        runtime.block_on(async move {
            use tokio_stream::StreamExt;
            let client = necroproc::rpc::Client::bind(&probe_socket).expect("bind the probe");
            let mut tape = client
                .octet(&necroproc::wire::stream::output_route("gapflood"))
                .await
                .expect("the probe opens the tape");
            let mut carried = 0usize;
            loop {
                match tokio::time::timeout(Duration::from_millis(400), tape.next()).await {
                    Ok(Some(Ok(chunk))) => carried += chunk.len(),
                    Ok(Some(Err(_))) | Ok(None) => {
                        panic!("the probe's body ended inside the flood")
                    }
                    // A quiet stretch: the flood's end, once the ring
                    // is surely behind — a slow stretch before that.
                    Err(_elapsed) => {
                        if carried > (1024 + 64) * 16 * 1024 {
                            break;
                        }
                    }
                }
            }
        })
    })
    .join()
    .expect("the probe thread");
    let pipe = crate::helpers::Pipe::take(&mut tail);

    // THE GAP, on stderr: one line, and the follow continues.
    crate::helpers::wait_pipe(&stderr, "output stream dropped", 30);
    // THE PROOF OF CONTINUATION: the post-gap markers ride stdout.
    crate::helpers::wait_pipe(&pipe, "post-gap-marker-126", 30);
    assert!(
        !stderr.text().contains("the daemon refused"),
        "the recovery's own refusals never surface: {}",
        stderr.text()
    );

    necroproc::util::signal::signal_group(tail.id(), libc::SIGINT);
    let _ = crate::helpers::wait_exit(&mut tail, 15);
    std::fs::remove_dir_all(&dir).ok();
}
