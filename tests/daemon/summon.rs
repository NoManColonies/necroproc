//! Summoning and the client's connect ritual: the health probe, the
//! env layer, the read surface, the RPC client, the retry window, the
//! summon-from-nothing chain.

use necroproc::entity::PresetName;
use necroproc::entity::ProcessName;
use necroproc::entity::State;
use necroproc::error::client::ClientError;
use necroproc::rpc::Client;
use necroproc::rpc::ConnectOptions;
use necroproc::rpc::SummonSpec;
use necroproc::rpc::connect;
use necroproc::wire::LifecycleEvent;
use serde_json::Value;
use std::io::Read;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;
use tokio_stream::StreamExt;

use crate::common::*;
use crate::helpers::*;

#[test]
fn the_daemon_serves_health_over_the_configured_socket() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-health-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);

    assert!(
        wait_for_socket(&socket),
        "the daemon never bound its socket"
    );
    let response = get_health(&socket);
    let text = String::from_utf8_lossy(&response);
    assert!(
        text.starts_with("HTTP/1.1 200"),
        "expected 200, got: {text}"
    );
    // THE VERSIONED FRAME: the liveness answer names the daemon —
    // the client's mismatch checker reads the SAME response.
    assert!(
        text.contains("\"version\""),
        "expected the versioned health body, got: {text}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_env_layer_overrides_the_yaml_socket() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-env-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let yaml_socket = dir.join("from-yaml.sock");
    let env_socket = dir.join("from-env.sock");
    let config = write_config(&dir, &yaml_socket);

    let mut command = spawn_daemon(
        &config,
        &[(
            "NECROPROC_SOCKET",
            env_socket.to_str().expect("utf8 temp path"),
        )],
    );
    let _daemon = Daemon::spawn(&mut command);

    assert!(
        wait_for_socket(&env_socket),
        "the env override never took effect"
    );
    assert!(
        !yaml_socket.exists(),
        "the yaml socket must stay unbound when the env layer wins"
    );
    let response = get_health(&env_socket);
    assert!(String::from_utf8_lossy(&response).contains("\"version\""));

    std::fs::remove_dir_all(&dir).ok();
}

/// A name that is not in the grimoire is a 404 — the daemon keeps
/// serving, nothing was raised (the dev trigger's logged-refusal
/// behavior, now a proper status code).
#[test]
fn the_pin_refuses_an_unknown_process_and_the_daemon_still_serves() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-bogus-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);

    assert!(
        wait_for_socket(&socket),
        "the daemon never bound its socket"
    );
    let (head, body) = post_json(&socket, "/pin", r#"{"names":["ghost"]}"#);
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    assert!(body.contains("no such process: ghost"), "{body}");
    let (head, _) = get(&socket, "/health");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let snapshot = processes(&socket);
    assert!(
        snapshot["processes"].as_array().expect("array").is_empty(),
        "no process was raised: {snapshot}"
    );
}

#[test]
fn the_read_surface_reports_the_grimoire_over_the_socket() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-read-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config_path = dir.join("necroproc.yaml");
    std::fs::write(
        &config_path,
        format!(
            "server:\n  socket: {}\n\nprocesses:\n  - name: postgres\n    cmd: postgres\n  - name: api\n    presets:\n      - name: production\n        cmd: node\n        depends_on: [postgres]\n      - name: debug\n        cmd: node\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config_path, &[]);
    let _daemon = Daemon::spawn(&mut command);

    assert!(
        wait_for_socket(&socket),
        "the daemon never bound its socket"
    );

    // The list: every configured process, with its preset catalog. THE
    // PINS build the broken world: postgres's cmd does not exec — its
    // own pin lands the corpse — and THEN api's pin walks: the gate
    // refuses on the corpse and api holds.
    let _ = post_json(&socket, "/pin", r#"{"names":["postgres"]}"#);
    wait_for_process(&socket, "postgres", |p| {
        p["state"].get("crashed") == Some(&serde_json::json!("spawn_failed"))
    });
    let _ = post_json(&socket, "/pin", r#"{"names":["api"]}"#);
    wait_for_process(&socket, "api", |p| p["state"] == "deps-failed");
    let (head, body) = get(&socket, "/processes");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.contains("\"name\":\"api\""), "{body}");
    assert!(body.contains("\"name\":\"postgres\""), "{body}");
    assert!(
        body.contains("deps-failed"),
        "the birth hold is on the wire: {body}"
    );
    assert!(
        body.contains("\"presets\":[\"debug\",\"production\"]"),
        "{body}"
    );

    // The output dump of a HELD process: 200, plain text (the screen
    // exists from birth, the hold's gate-refusal history in it).
    let (head, _) = get(&socket, "/processes/api/output");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("text/plain"), "{head}");

    // Unknown process: the ApiError shape.
    let (head, body) = get(&socket, "/processes/ghost/output");
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    assert!(body.contains("no such process: ghost"), "{body}");

    // The output SSE stream opens and delivers its snapshot immediately —
    // first the HTTP head (headers are \r\n), then one bare-\n SSE frame.
    let mut stream = UnixStream::connect(&socket).expect("connect for SSE");
    stream
        .write_all(b"GET /sse/output/api HTTP/1.1\r\nHost: necroproc\r\n\r\n")
        .expect("write the request");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte).expect("head byte");
        buf.push(byte[0]);
        if buf.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    assert!(
        String::from_utf8_lossy(&buf).contains("text/event-stream"),
        "the SSE route answers as an event stream"
    );
    buf.clear();
    loop {
        stream.read_exact(&mut byte).expect("frame byte");
        buf.push(byte[0]);
        if buf.ends_with(b"\n\n") {
            break;
        }
    }
    let frame = String::from_utf8_lossy(&buf);
    assert!(frame.contains("event: snapshot"), "{frame}");
    assert!(frame.contains("data: "), "{frame}");
}

// === The rpc client — JSON round-trips, SSE parsing, the
// === connect ritual (retry/backoff), and auto-summon.

#[test]
fn the_rpc_client_round_trips_json_and_maps_api_errors() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-rpc-json-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let client = Client::bind(&socket).expect("bind the client");
    block_on(client.health()).expect("health answers");
    let snapshot: Value = block_on(client.get_json("/processes")).expect("snapshot decodes");
    assert!(
        snapshot["processes"]
            .as_array()
            .expect("processes array")
            .is_empty(),
        "the empty grimoire: {snapshot}"
    );

    // The read surface's only error is 404, carrying the ApiError body.
    let err = block_on(client.get_json::<Value>("/processes/ghost/output"))
        .expect_err("ghost is refused");
    match err {
        ClientError::Api {
            status, message, ..
        } => {
            assert_eq!(status, 404);
            assert!(
                message.contains("ghost"),
                "the body names the cause: {message}"
            );
        }
        other => panic!("expected Api, got {other:?}"),
    }
}

#[test]
fn the_rpc_client_parses_the_lifecycle_stream_into_wire_events() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-rpc-sse-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_forest_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let client = Client::bind(&socket).expect("bind the client");
    block_on(async {
        // Subscribe FIRST, then pin: the events that the ritual emits
        // must flow through the client's parser, decoded into the wire
        // enum (no exact-order assertions — the lifecycle stream is a
        // latest-value notification channel; clients resync via
        // GET /processes).
        let mut stream = client.sse("/sse/events").await.expect("subscribe");
        let reply: Value = client
            .post_json("/pin", &serde_json::json!({"names": ["api"]}))
            .await
            .expect("the pin answers");
        assert_eq!(reply["pinned"][0]["name"], "api", "{reply}");

        let deadline = Instant::now() + Duration::from_secs(8);
        let (mut saw_pin, mut saw_alive) = (false, false);
        while Instant::now() < deadline && !(saw_pin && saw_alive) {
            let event = match tokio::time::timeout(Duration::from_secs(3), stream.next()).await {
                Ok(Some(Ok(event))) => event,
                Ok(other) => panic!("the stream ended early: {other:?}"),
                Err(_elapsed) => continue, // a quiet gap — keep waiting
            };
            assert_eq!(
                event.name,
                necroproc::wire::sse::LIFECYCLE_EVENT,
                "every lifecycle frame is named"
            );
            let decoded: LifecycleEvent =
                serde_json::from_str(&event.data).expect("the data decodes to the wire enum");
            match decoded {
                LifecycleEvent::Pinned { name, preset } if name == ProcessName::new("api") => {
                    assert_eq!(preset, PresetName::new("production"));
                    saw_pin = true;
                }
                LifecycleEvent::State { name, state } if name == ProcessName::new("api") => {
                    // A LATEST-VALUE channel: the relay legally coalesces
                    // (an intermediate state can be swallowed) and
                    // delivers whatever stood at its wake — any
                    // lifecycle state may ride. The law the loop pins
                    // is that ALIVE arrives; the closing assert holds it.
                    assert!(
                        matches!(
                            state,
                            State::Idle | State::Summoning | State::Rising | State::Alive
                        ),
                        "api's states are its own lifecycle: {state:?}"
                    );
                    saw_alive |= state == State::Alive;
                }
                _ => {}
            }
        }
        assert!(
            saw_pin && saw_alive,
            "the pin's events flowed through the client parser (pin: {saw_pin}, alive: {saw_alive})"
        );
    });

    wait_for_process(&socket, "api", |p| p["state"] == "alive");
}

#[test]
fn the_connect_ritual_waits_out_a_late_daemon_without_a_summon() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-rpc-late-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);

    // The daemon rises late; the ritual must still be probing.
    let (sender, receiver) = std::sync::mpsc::channel();
    let late_config = config.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(600));
        let mut command = spawn_daemon(&late_config, &[]);
        let _ = sender.send(Daemon::spawn(&mut command));
    });

    let started = Instant::now();
    let client = block_on(connect(
        &socket,
        &ConnectOptions {
            window: Duration::from_secs(6),
            summon: None,
        },
    ))
    .expect("the ritual waits out the late boot");
    assert!(
        started.elapsed() >= Duration::from_millis(500),
        "the retry loop actually waited: {:?}",
        started.elapsed()
    );
    block_on(client.health()).expect("the daemon is alive");

    // Hold the guard to the end so the daemon is laid to rest cleanly.
    let daemon = receiver.recv().expect("the thread raised the daemon");
    drop(daemon);
}

#[test]
fn the_connect_ritual_gives_up_when_the_window_closes() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-rpc-dead-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");

    // No daemon, no summon: the window closes and the ritual reports
    // Connect — without ever creating the socket file itself.
    let err = block_on(connect(
        &socket,
        &ConnectOptions {
            window: Duration::from_millis(300),
            summon: None,
        },
    ))
    .expect_err("nothing answers");
    assert!(matches!(err, ClientError::Connect { .. }), "{err:?}");
    assert!(!socket.exists(), "the ritual never creates the socket");
}

#[test]
fn the_connect_ritual_summons_the_daemon_and_the_pid_file_tells_the_tale() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-rpc-summon-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);

    // NOTE: the summoned daemon inherits THIS process's env (re-exec
    // semantics), so its pid file lands in the real `~/.necroproc`
    // and its log appends to the real `daemon.log`. If a personal daemon
    // is running, its pid file is transiently clobbered — dev-machine
    // hygiene, not a wire contract.
    let spec = SummonSpec {
        exe: PathBuf::from(env!("CARGO_BIN_EXE_necroproc")),
        config: Some(config.clone()),
        env_files: Vec::new(),
    };
    let client = block_on(connect(
        &socket,
        &ConnectOptions {
            window: Duration::from_secs(10),
            summon: Some(spec),
        },
    ))
    .expect("the summoned daemon answered");

    // The pid file is the operator's handle — published BEFORE the
    // first /health answers (bind → pid → serve).
    let pid_path = necroproc::util::paths::pid_path();
    let pid: u32 = std::fs::read_to_string(&pid_path)
        .expect("the pid file exists")
        .trim()
        .parse()
        .expect("the pid file holds a pid");
    assert!(
        necroproc::util::signal::pid_alive(pid),
        "the published pid is live"
    );

    let snapshot: Value = block_on(client.get_json("/processes")).expect("snapshot");
    assert!(
        snapshot["processes"]
            .as_array()
            .expect("processes array")
            .is_empty(),
        "the empty grimoire over the summoned daemon"
    );

    // Lay the summoned daemon to rest via the pid file's handle. It is
    // its own group leader (summon uses process_group(0)), so the signal
    // lands like the harness's SIGINT. The child is deliberately
    // unwaited — a zombie of this test process — so liveness polls lie;
    // the GRACEFUL exit is proven by the corpses being unlinked.
    necroproc::util::signal::signal_group(pid, libc::SIGINT);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && pid_path.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!pid_path.exists(), "the pid file was unlinked on exit");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && socket.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!socket.exists(), "the socket was unlinked on exit");
}

#[test]
fn status_summons_the_daemon_when_none_answers() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-cli-summon-{}", std::process::id()));
    // The XDG fallback config is where a summoned server looks when no
    // flags and no ./necroproc.yaml exist — the CLIENT never reads it
    // it exists purely so the raised daemon has a grimoire.
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    // The socket the config names must be the one the client probes —
    // the home-anchored default, both sides agreeing without a flag.
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::write(
        config_dir.join("necroproc.yaml"),
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the xdg config");

    // No daemon: the verb must summon one, connect, and render the
    // empty grimoire — the whole chain from a single read command.
    let output = run_cli(&dir, &["status"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("No processes configured"), "{stdout}");

    // The raised daemon is its own group leader; the CLI that summoned
    // it is long gone. Its published corpses tell the cleanup story:
    // pid file → SIGINT → socket unlinked.
    let pid_path = dir.join(".necroproc").join("daemon.pid");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && !pid_path.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    let pid: u32 = std::fs::read_to_string(&pid_path)
        .expect("the pid file exists")
        .trim()
        .parse()
        .expect("the pid file holds a pid");
    assert!(
        socket.exists(),
        "the daemon bound before publishing the pid"
    );
    necroproc::util::signal::signal_group(pid, libc::SIGINT);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && socket.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!socket.exists(), "the summoned daemon unlinked its socket");
}

// === The auto-exec guard: the summon pre-flight and the boot-death
// === watch. A config fault the discovery peek cannot see is judged
// === before anything execs; a daemon that died before serving fails
// === fast instead of burning the window.

/// No daemon + a broken catalog: the summon pre-flight is the judge.
/// The catalog fault (duplicate names — parses for the peek, invisible
/// to discovery) kills the summon BEFORE the exec: the verdict rides
/// the error surface verbatim, exit non-zero, and fast — no burned
/// window, no `daemon starting` in the log, no socket, no pid file.
#[test]
fn a_broken_catalog_refuses_the_summon_with_the_verdict_and_fast() {
    let dir = std::env::temp_dir().join(format!(
        "necroproc-e2e-guard-verdict-{}",
        std::process::id()
    ));
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    // No [server] section: the socket is the home-anchored default, and
    // the duplicate catalog is invisible to the peek (it reads only the
    // socket and ui fields) — the pre-flight is the only judge that
    // sees it.
    std::fs::write(
        config_dir.join("necroproc.yaml"),
        "processes:\n  - name: twice\n    cmd: /bin/true\n  - name: twice\n    cmd: /bin/true\n",
    )
    .expect("write the broken catalog");

    let started = Instant::now();
    let output = run_cli(&dir, &["status"]);
    let elapsed = started.elapsed();

    assert!(!output.status.success(), "the verdict fails the verb");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("declared more than once"),
        "the verdict, verbatim: {stderr}"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "the window must not burn on a verdict: {elapsed:?}"
    );
    let runtime = dir.join(".necroproc");
    assert!(
        !runtime.join("daemon.log").exists(),
        "nothing was exec'd — no daemon log"
    );
    assert!(
        !runtime.join("daemon.pid").exists(),
        "nothing was exec'd — no pid file"
    );
    assert!(
        !runtime.join("daemon.sock").exists(),
        "nothing was exec'd — no socket"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The gate law: a RUNNING daemon is the authority. The on-disk catalog
/// breaking after a daemon stands must not block connecting — status
/// still succeeds (the pre-flight is summon-gated; it only judges when
/// a summon is about to exec).
#[test]
fn a_running_daemon_is_the_authority_over_a_broken_catalog() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-guard-gate-{}", std::process::id()));
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    let socket = dir.join(".necroproc").join("daemon.sock");
    let config = config_dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the good config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // Break the on-disk catalog: the daemon's watcher will record a
    // pending ERROR, CURRENT stands, and a client verb must neither
    // care nor re-judge the file.
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n  - name: twice\n    cmd: /bin/true\n  - name: twice\n    cmd: /bin/true\n",
            socket.display()
        ),
    )
    .expect("break the on-disk catalog");

    let output = run_cli(&dir, &["status"]);
    assert!(
        output.status.success(),
        "the daemon outranks the file: {output:?}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("No processes configured"), "{stdout}");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The boot-death watch: the socket path occupied by a NON-socket —
/// the summoned daemon refuses at the bind and exits before serving.
/// The connect loop spots the death per retry tick, takes its one
/// final probe (silent — the death is real), and fails fast with the
/// log-pointing line instead of burning the window on a socket that
/// will never answer.
#[test]
fn a_summon_that_dies_at_the_bind_fails_fast_with_the_death_line() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-guard-death-{}", std::process::id()));
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    let runtime = dir.join(".necroproc");
    let socket = runtime.join("daemon.sock");
    std::fs::write(
        config_dir.join("necroproc.yaml"),
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the good config");
    // The occupier: a regular file where the socket must bind.
    std::fs::create_dir_all(&runtime).expect("create the runtime dir");
    std::fs::write(&socket, "not a socket").expect("occupy the socket path");

    let started = Instant::now();
    let output = run_cli(&dir, &["status"]);
    let elapsed = started.elapsed();

    assert!(!output.status.success(), "the death fails the verb");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("the daemon exited during boot") && stderr.contains("daemon.log"),
        "the death line points at the log: {stderr}"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "the window must not burn on a dead daemon: {elapsed:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The virgin slot: NO config anywhere in the search — no flag, no
/// `./necroproc.yaml`, no XDG file. The summon pre-flight's never-found
/// verdict refuses BEFORE anything execs: the message names the exact
/// slot, teaches the seed (`processes: []`), points at the worked
/// examples; the verb fails fast (well under the connect window, no
/// burned retry) and leaves no artifacts — no daemon log, no pid file,
/// no socket, a daemon never doomed enough to spawn.
#[test]
fn a_virgin_slot_refuses_the_summon_with_the_seed_and_fast() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-guard-virgin-{}", std::process::id()));
    // The home exists — a virgin machine's does — but holds no config:
    // no `./necroproc.yaml` in the child's cwd, no XDG file. The whole
    // search runs empty (run_cli points the XDG root at `dir`).
    std::fs::create_dir_all(&dir).expect("create the virgin home");
    let started = Instant::now();
    let output = run_cli(&dir, &["status"]);
    let elapsed = started.elapsed();

    assert!(!output.status.success(), "the virgin slot fails the verb");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let slot = dir.join(".config").join("necroproc").join("necroproc.yaml");
    assert!(
        stderr.contains(slot.to_str().expect("the temp path is utf-8")),
        "the verdict names the exact slot: {stderr}"
    );
    assert!(
        stderr.contains("processes: []"),
        "the verdict teaches the seed: {stderr}"
    );
    assert!(
        stderr.contains("examples/necroproc.yaml") && stderr.contains("necroproc.schema.json"),
        "the verdict points at the worked examples: {stderr}"
    );
    assert!(
        !stderr.contains("daemon.log"),
        "nothing exec'd — no log to mourn"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "the window must not burn on a verdict: {elapsed:?}"
    );
    let runtime = dir.join(".necroproc");
    assert!(
        !runtime.join("daemon.log").exists(),
        "nothing was exec'd — no daemon log"
    );
    assert!(
        !runtime.join("daemon.pid").exists(),
        "nothing was exec'd — no pid file"
    );
    assert!(
        !runtime.join("daemon.sock").exists(),
        "nothing was exec'd — no socket"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The rival-bind race stays harmless: two clients racing a summon, one
/// winner. Both clients finish FAST (no burned window — the death watch
/// reads the loser's bind refusal as either the rival's win or the fast
/// death line), at least one verb succeeds, and a daemon stands
/// afterward for a follow-up verb.
#[test]
fn racing_summons_stay_harmless() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-guard-race-{}", std::process::id()));
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    let runtime = dir.join(".necroproc");
    let socket = runtime.join("daemon.sock");
    std::fs::write(
        config_dir.join("necroproc.yaml"),
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the good config");

    let mut first = spawn_cli(&dir, &["status"], &[])
        .spawn()
        .expect("spawn the first status");
    let mut second = spawn_cli(&dir, &["status"], &[])
        .spawn()
        .expect("spawn the second status");
    // Harmless means nobody burns the window: the 5s bound IS the burn
    // detector — a panic here is the regression.
    let first_status = wait_exit(&mut first, 15);
    let second_status = wait_exit(&mut second, 15);

    // At least one client connected to the winner; any that failed did
    // so honestly and fast — the death line (the loser's bind refusal,
    // its final probe silent), never the window timeout.
    assert!(
        first_status.success() || second_status.success(),
        "at least one client connected to the winner"
    );
    for (child, status, name) in [
        (&mut first, &first_status, "first"),
        (&mut second, &second_status, "second"),
    ] {
        if !status.success() {
            let mut stderr = Vec::new();
            child
                .stderr
                .take()
                .expect("piped stderr")
                .read_to_end(&mut stderr)
                .expect("read the stderr");
            let stderr = String::from_utf8_lossy(&stderr);
            assert!(
                stderr.contains("the daemon exited during boot"),
                "{name} client fails fast with the death line: {stderr}"
            );
        }
    }

    // A daemon stands: a follow-up verb answers.
    let output = run_cli(&dir, &["status"]);
    assert!(output.status.success(), "the winner serves: {output:?}");

    // Lay the winner to rest via its published handle.
    let pid_path = runtime.join("daemon.pid");
    let pid: u32 = std::fs::read_to_string(&pid_path)
        .expect("the winner published its pid")
        .trim()
        .parse()
        .expect("the pid file holds a pid");
    necroproc::util::signal::signal_group(pid, libc::SIGINT);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && socket.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!socket.exists(), "the winner unlinked its socket");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

#[test]
fn the_client_finds_a_daemon_on_a_custom_socket() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-cli-custom-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    // The drift scenario: the daemon's config binds a CUSTOM socket, far
    // from the home-anchored default. The client reads ONLY the socket
    // section of the same file (the catalog stays server-owned) — and
    // finds the daemon instead of summoning a rival on the default.
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    let socket = dir.join("graveyard").join("custom.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create socket dir");
    let config = config_dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the xdg config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let output = run_cli(&dir, &["status"]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("No processes configured"), "{stdout}");

    // No rival daemon rose on the default socket: the client talked to
    // the one that was already listening.
    assert!(
        !dir.join(".necroproc").join("daemon.sock").exists(),
        "the client must never fall back to the default socket"
    );
}

#[test]
fn the_env_socket_layer_moves_the_client_too() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-cli-envsock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    // The env layer sits ABOVE the yaml for the daemon boot; the client
    // shares `layer_socket`, so NECROPROC_SOCKET moves BOTH sides — the
    // config's socket is never even created.
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    let yaml_socket = dir.join("yaml-said.sock");
    let env_socket = dir.join("env-said.sock");
    let config = config_dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            yaml_socket.display()
        ),
    )
    .expect("write the xdg config");

    let overrides = [(
        "NECROPROC_SOCKET",
        env_socket.to_str().expect("utf-8 socket"),
    )];
    let mut command = spawn_daemon(&config, &overrides);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&env_socket));

    let output = spawn_cli(&dir, &["status"], &overrides)
        .output()
        .expect("run the CLI verb");
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("No processes configured"), "{stdout}");

    assert!(
        !yaml_socket.exists(),
        "the yaml layer lost to the env layer"
    );
    assert!(
        !dir.join(".necroproc").join("daemon.sock").exists(),
        "no default-socket summon happened either"
    );
}

#[test]
fn the_config_flag_pins_the_whole_story() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-cli-flag-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    // Two configs, two sockets: the XDG fallback names one socket, the
    // flag names another. The flag must win BOTH sides of the story —
    // discovery (the client probes its socket) and the summon (a raised
    // daemon boots from the flagged file) — never the XDG search.
    let xdg_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&xdg_dir).expect("create the xdg config dir");
    let xdg_socket = dir.join("xdg-said.sock");
    std::fs::write(
        xdg_dir.join("necroproc.yaml"),
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            xdg_socket.display()
        ),
    )
    .expect("write the xdg config");

    let flag_dir = dir.join("elsewhere");
    std::fs::create_dir_all(&flag_dir).expect("create the flag config dir");
    let flag_socket = dir.join("flag-said.sock");
    let flag_config = flag_dir.join("necroproc.yaml");
    std::fs::write(
        &flag_config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            flag_socket.display()
        ),
    )
    .expect("write the flagged config");

    // The daemon boots from the FLAGGED file, binding the flagged socket.
    let mut command = spawn_daemon(&flag_config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&flag_socket));

    let output = run_cli(
        &dir,
        &["status", "--config", flag_config.to_str().expect("utf-8")],
    );
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("No processes configured"), "{stdout}");

    // The flag beat the XDG search: the xdg socket never appeared, and
    // no summon ran on the home-anchored default either.
    assert!(!xdg_socket.exists(), "the flag must bypass the xdg search");
    assert!(
        !dir.join(".necroproc").join("daemon.sock").exists(),
        "no default-socket summon happened"
    );
}

#[test]
fn a_missing_explicit_config_fails_fast_like_the_daemon() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-e2e-cli-flagbad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let missing = dir.join("nope.yaml");

    let started = Instant::now();
    let mut child = spawn_cli(
        &dir,
        &["status", "--config", missing.to_str().expect("utf-8")],
        &[],
    )
    .spawn()
    .expect("spawn the CLI");
    // The exit is POLLED, not awaited against a clock: a hung child is
    // the test's own bug (the generous deadline), while the speed
    // assert below carries the parity meaning.
    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        match child.try_wait().expect("wait on the CLI child") {
            Some(status) => break status,
            None => {
                assert!(
                    Instant::now() < deadline,
                    "the flagged-config refusal never exited"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    };
    assert_eq!(status.code(), Some(1));
    let mut stderr = Vec::new();
    child
        .stderr
        .take()
        .expect("the CLI's stderr is piped")
        .read_to_end(&mut stderr)
        .expect("read the CLI's stderr");
    let stderr = String::from_utf8_lossy(&stderr);
    assert!(stderr.contains("could not read config"), "{stderr}");
    assert!(
        stderr.contains(missing.to_str().expect("utf-8")),
        "the error names the flagged path: {stderr}"
    );
    // Daemon parity means failing at boot time, not after a summon
    // window: the refusal precedes any connect ritual. The budget is
    // the ritual's own cost — the connect window is 10s (a wrongly-run
    // ritual burns at least it probing), and a bare fork/exec under
    // full-suite parallel load has measured 3.2s — so the bound sits
    // just under the window, absorbing load while still catching a
    // regression that let the ritual run.
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "the flag failed fast: {:?}",
        started.elapsed()
    );
    assert!(
        !dir.join(".necroproc").join("daemon.sock").exists(),
        "no daemon was summoned on the default socket"
    );
}
