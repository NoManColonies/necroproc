//! The harness the E2E suites share: raising a real daemon (scrubbed
//! env, own process group, graceful rest on drop), a temp config that
//! names its socket, and the socket gate. One law, two suites — the
//! connectability fix that ended the flaky `ConnectionRefused` flakes
//! lives HERE, so no copy can drift back to file-existence polling.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;

/// Spawn `necroproc daemon` with a temp config and a scrubbed env, in its
/// own process group (the harness's graceful SIGINT needs a group
/// leader; see [`Daemon`]'s drop).
pub fn spawn_daemon(config_path: &Path, env_overrides: &[(&str, &str)]) -> Command {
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
        // The scrubbed env keeps a minimal skeleton — HOME for path
        // resolution, PATH/TMPDIR for any child the daemon may ever raise.
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", &dir)
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in env_overrides {
        command.env(key, value);
    }
    command
}

/// A running daemon, laid to rest on drop: SIGINT first (the ctrl-c path —
/// the daemon's graceful shutdown prunes children and unlinks the
/// socket), then a SIGKILL fallback if it never exits. No zombies, no
/// orphaned children, no stale sockets when an assertion fires mid-test.
pub struct Daemon(std::process::Child);

impl Daemon {
    pub fn spawn(command: &mut Command) -> Daemon {
        Daemon(command.spawn().expect("spawn the daemon"))
    }

    /// The daemon's pid — a group leader by construction
    /// ([`spawn_daemon`] uses `process_group(0)`).
    pub fn pid(&self) -> u32 {
        self.0.id()
    }

    /// Whether the daemon has exited — the shutdown tests poll this
    /// instead of reaching into the child. Only the daemon suite's copy
    /// ever calls it; the TUI suite's copy of this module doesn't.
    #[allow(dead_code)]
    pub fn exited(&mut self) -> bool {
        self.0.try_wait().expect("poll the daemon").is_some()
    }

    /// The daemon's stderr pipe — for post-exit log assertions. Take it
    /// only once; a read before exit blocks until the daemon is done.
    /// Only the daemon suite's copy ever calls it.
    #[allow(dead_code)]
    pub fn stderr(&mut self) -> std::process::ChildStderr {
        self.0.stderr.take().expect("the stderr pipe")
    }

    /// The daemon's stdout pipe — the compact log's other sink. Only
    /// the daemon suite's copy ever calls it.
    #[allow(dead_code)]
    pub fn stdout(&mut self) -> std::process::ChildStdout {
        self.0.stdout.take().expect("the stdout pipe")
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        // Graceful first: SIGINT to the daemon's group. The lib's
        // signal_group wrapper targets a pgid — the daemon is one by
        // construction, so the signal lands. A daemon that ALREADY
        // exited gets no signal: signaling a reaped pid is a
        // misdelivery into whatever group the OS reused the number
        // for — under full-suite process churn, a live sibling's.
        if matches!(self.0.try_wait(), Ok(None)) {
            necroproc::util::signal::signal_group(self.pid(), libc::SIGINT);
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut exited = false;
        while Instant::now() < deadline {
            match self.0.try_wait() {
                Ok(Some(_)) => {
                    exited = true;
                    break;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => break,
            }
        }
        if !exited {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

/// A config that points the socket at a temp path — nothing else, so boot
/// exercises the defaults + layering without env files or processes.
pub fn write_config(dir: &Path, socket: &Path) -> PathBuf {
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

/// Wait until the daemon ACCEPTS on the socket. The file's existence is
/// not the contract — a bound-but-not-yet-listening socket refuses
/// connections (seen as flaky `ConnectionRefused` under load) — so the
/// gate is a successful connect, retried to a deadline.
pub fn wait_for_socket(path: &Path) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}
