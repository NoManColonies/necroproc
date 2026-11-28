//! Phase 7 black-box seeds (§14 conventions): the real daemon binary
//! against a scrubbed env (`env_clear` + minimal PATH/HOME/TMPDIR), probed
//! with raw HTTP over its Unix socket. The full suite (processes + curl)
//! begins at phase 10; these two tests pin the barebone boot and the
//! `NECROPROC_*` env layering end-to-end.

use std::io::Read;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;

/// Spawn `necroproc daemon` with a temp config and a scrubbed env.
fn spawn_daemon(config_path: &Path, env_overrides: &[(&str, &str)]) -> (Command, PathBuf) {
    let dir = config_path
        .parent()
        .expect("config lives in a temp dir")
        .to_path_buf();
    let mut command = Command::new(env!("CARGO_BIN_EXE_necroproc"));
    command
        .args(["daemon", "--config"])
        .arg(config_path)
        .arg("--log-format")
        .arg("compact")
        .env_clear()
        // §14: the scrubbed env keeps a minimal skeleton — HOME for path
        // resolution, PATH/TMPDIR for any child the daemon may ever raise.
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", &dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in env_overrides {
        command.env(key, value);
    }
    (command, dir)
}

/// A running daemon that is laid to rest (SIGKILL + reap) on drop — no
/// zombies or strays when an assertion fires mid-test.
struct Daemon(std::process::Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A config that points the socket at a temp path — nothing else, so boot
/// exercises the defaults + layering without env files or processes.
fn write_config(dir: &Path, socket: &Path) -> PathBuf {
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// Poll for the socket file with a deadline — boot is fast but not instant.
fn wait_for_socket(path: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if path.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Raw `GET /health` over the UDS — no HTTP client crate yet (phase 11
/// brings reqwest). Returns the full response bytes.
fn get_health(socket: &Path) -> Vec<u8> {
    let mut stream = UnixStream::connect(socket).expect("connect to the daemon socket");
    stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n")
        .expect("write the request");
    let mut response = Vec::new();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    stream
        .read_to_end(&mut response)
        .expect("read the response");
    response
}

#[test]
fn the_daemon_serves_health_over_the_configured_socket() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-health-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);

    let (mut command, dir) = spawn_daemon(&config, &[]);
    let mut daemon = Daemon(command.spawn().expect("spawn the daemon"));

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
    assert!(
        text.contains("\"status\":\"ok\""),
        "expected the health body, got: {text}"
    );

    daemon.0.kill().expect("lay the daemon to rest");
    daemon.0.wait().expect("reap the daemon");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_env_layer_overrides_the_yaml_socket() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-env-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let yaml_socket = dir.join("from-yaml.sock");
    let env_socket = dir.join("from-env.sock");
    let config = write_config(&dir, &yaml_socket);

    let (mut command, dir) = spawn_daemon(
        &config,
        &[(
            "NECROPROC_SOCKET",
            env_socket.to_str().expect("utf8 temp path"),
        )],
    );
    let mut daemon = Daemon(command.spawn().expect("spawn the daemon"));

    assert!(
        wait_for_socket(&env_socket),
        "the env override never took effect"
    );
    assert!(
        !yaml_socket.exists(),
        "the yaml socket must stay unbound when the env layer wins"
    );
    let response = get_health(&env_socket);
    assert!(String::from_utf8_lossy(&response).contains("\"status\":\"ok\""));

    daemon.0.kill().expect("lay the daemon to rest");
    daemon.0.wait().expect("reap the daemon");
    std::fs::remove_dir_all(&dir).ok();
}
