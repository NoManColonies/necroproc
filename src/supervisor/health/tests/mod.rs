use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use super::probe_http;
use super::probe_port;
use super::probe_uds;
use super::watch_log;
use super::watch_survival;
use crate::entity::Check;
use crate::entity::Health;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;

mod continuous;
mod probe;
mod watch;

/// Drop the entire two-worker runtime (including spawned listeners and
/// probes) before releasing TCP, even when an assertion unwinds.
fn tcp_test(body: impl Future<Output = ()>) {
    let _port = crate::test_resources::wait(crate::test_resources::TCP.acquire()).unwrap();
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
        .block_on(body);
}

/// Metadata with an open fanout — the evaluator's stage.
fn metadata() -> Arc<ProcessMetadata> {
    let mut presets = HashMap::new();
    presets.insert(
        PresetName::new("default"),
        ProcessInstruction {
            process: ProcessName::new("postgres"),
            preset: PresetName::new("default"),
            implicit_default: true,
            summary: None,
            description: None,
            cmd: "/bin/sh".to_string(),
            args: Vec::new(),
            cwd: None,
            config_dir: std::env::temp_dir().canonicalize().expect("temp dir"),
            env: crate::entity::EnvLayers {
                process_env_files: Vec::new(),
                process_env: Default::default(),
                preset_env_files: Vec::new(),
                preset_env: Default::default(),
                process_env_whitelist: None,
                preset_env_whitelist: None,
                process_strip_env_prefixes: Vec::new(),
                preset_strip_env_prefixes: Vec::new(),
            },
            seals: Vec::new(),
            watches: crate::entity::WatchLayers::default(),
            depends_on: Vec::new(),
            deferred: false,
            stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
            conflict_with: Vec::new(),
            clear_on_start: false,
            preserve_scrollback: false,
            snapshot_file: None,
            pre_spawn: Vec::new(),
            postmortem: Vec::new(),
            before_init: Vec::new(),
            post_cleanup: Vec::new(),
            on_restart: Vec::new(),
            on_healthy: Vec::new(),
            secrets: Vec::new(),
            check: None,
        },
    );
    Arc::new(ProcessMetadata::new(
        &ProcessName::new("postgres"),
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ))
}

fn log_check(pattern: &str) -> Check {
    Check::Log {
        pattern: pattern.to_string(),
        timeout: None,
    }
}

fn log_check_with_timeout(pattern: &str, secs: u64) -> Check {
    Check::Log {
        pattern: pattern.to_string(),
        timeout: Some(Duration::from_secs(secs)),
    }
}

/// A kill channel with its receiving end — the timeout verdict's
/// destination (the same std unbounded channel the handle uses,
/// sync-send Drop-safe).
fn kill_channel() -> (
    tokio::sync::mpsc::UnboundedSender<crate::entity::WatchEvent>,
    tokio::sync::mpsc::UnboundedReceiver<crate::entity::WatchEvent>,
) {
    tokio::sync::mpsc::unbounded_channel()
}

/// Wait until the predicate holds or the deadline passes — the
/// evaluator is a spawned task on the same runtime; the test YIELDS
/// between polls (a blocking sleep would starve it).
async fn wait_for(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if predicate() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("predicate never held within 3s");
}

/// A one-answer localhost server: every connection gets this
/// canned HTTP response, then the socket closes. Ephemeral port —
/// the law is the status, not the address. One head read before
/// the answer (a GET head is one read's worth on loopback).
async fn canned_status_server(status_line: &'static str, body: &'static str) -> u16 {
    use tokio::io::AsyncReadExt;
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("the test server binds");
    let port = listener.local_addr().expect("the bound address").port();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = match listener.accept().await {
                Ok(accepted) => accepted,
                Err(_) => return,
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                let head = format!(
                    "{status_line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.flush().await;
            });
        }
    });
    port
}

/// A flip-status server: each connection re-reads the flag at the
/// ask — `200 OK` while it holds true, `404 Not Found` while
/// false — the in-process double for the continuous watch (the
/// latch passes on true; flip false and the watch degrades; flip
/// true and it recovers). The phase is the flag's AT the probe,
/// never at the server's boot.
/// A flip LISTENER — the port watch's stage: `serving == true`
/// holds a bound listener (connects succeed), `serving == false`
/// drops it (connects refuse — the only flap a connect probe can
/// see). The re-bind rides the same port: the dropped listener's
/// queued connections die by RST (never TIME_WAIT), so the
/// kernel frees the port within the 10ms poll. The listen
/// backlog absorbs the probes (a completed handshake is all the
/// probe wants — nobody must accept).
async fn flip_listener_server(serving: std::sync::Arc<std::sync::atomic::AtomicBool>) -> u16 {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("the stage binds");
    let port = listener.local_addr().expect("the bound address").port();
    tokio::spawn(async move {
        let mut held = Some(listener);
        loop {
            match (
                serving.load(std::sync::atomic::Ordering::Relaxed),
                held.take(),
            ) {
                (true, None) => {
                    held = tokio::net::TcpListener::bind(("127.0.0.1", port))
                        .await
                        .ok();
                }
                (false, Some(l)) => drop(l),
                (true, Some(l)) => held = Some(l),
                (false, None) => {}
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    port
}

/// A flip SOCKET stage — the uds watch's stage: `serving == true`
/// holds a bound listener (connects succeed), `serving == false`
/// drops it — and a dropped UnixListener LEAVES ITS FILE: the
/// exists-but-deaf trap, the connect's ENOTSOCK/ECONNREFUSED.
/// The re-bind clears the stale file first (the poltergeist law —
/// a deaf file blocks the bind) then binds anew. The listen
/// backlog absorbs the probes; nobody must accept.
async fn flip_socket_server(
    serving: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "necroproc-uds-flipwatch-{}.sock",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let listener = tokio::net::UnixListener::bind(&path).expect("the stage binds");
    let bound = path.clone();
    tokio::spawn(async move {
        let path = bound;
        let mut held = Some(listener);
        loop {
            match (
                serving.load(std::sync::atomic::Ordering::Relaxed),
                held.take(),
            ) {
                (true, None) => {
                    let _ = std::fs::remove_file(&path);
                    held = tokio::net::UnixListener::bind(&path).ok();
                }
                (false, Some(l)) => drop(l),
                (true, Some(l)) => held = Some(l),
                (false, None) => {}
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    path
}

async fn flip_status_server(healthy: std::sync::Arc<std::sync::atomic::AtomicBool>) -> u16 {
    use tokio::io::AsyncReadExt;
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("the test server binds");
    let port = listener.local_addr().expect("the bound address").port();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = match listener.accept().await {
                Ok(accepted) => accepted,
                Err(_) => return,
            };
            let healthy = healthy.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                let (status, body) = if healthy.load(std::sync::atomic::Ordering::Relaxed) {
                    ("HTTP/1.1 200 OK", "OK")
                } else {
                    ("HTTP/1.1 404 Not Found", "nope")
                };
                let head = format!(
                    "{status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.flush().await;
            });
        }
    });
    port
}

/// A stalling-status server: `200 OK` instantly while the flag
/// holds false, `200 OK` after a 400ms think while true — the
/// in-process SLOW endpoint. The dual-role law's double: the
/// latch (bounded by the shared 2s knob) rides the instant
/// answers, the watch (bounded by the check's own `timeout`)
/// rides the stalls.
async fn stalling_status_server(stalled: std::sync::Arc<std::sync::atomic::AtomicBool>) -> u16 {
    use tokio::io::AsyncReadExt;
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("the test server binds");
    let port = listener.local_addr().expect("the bound address").port();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = match listener.accept().await {
                Ok(accepted) => accepted,
                Err(_) => return,
            };
            let stalled = stalled.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                if stalled.load(std::sync::atomic::Ordering::Relaxed) {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                }
                let head = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK";
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.flush().await;
            });
        }
    });
    port
}
