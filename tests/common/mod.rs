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

// ---- THE DIR GUARD ----
// The daemon PROCESS rests through [`Daemon`]'s drop; what leaked past
// a failing assert was the temp DIR — every manual `remove_dir_all`
// tail is skipped by the panic that fired before it, the accumulating
// `necroproc-e2e-*` litter. The guard arms at the dir's creation and
// removes the dir on scope exit, panic included.

/// A temp dir that cleans through the unwind. Armed at creation (the
/// fixture [`temp_e2e_dir`] joins, creates, and wraps in one call),
/// its drop runs `remove_dir_all` on scope exit — a panicking assert
/// included, so a failing test's litter stops at the assertion. THE
/// IDEMPOTENCY LAW: the manual tails stay — a passing test removes
/// the dir at its tail first, and the guard's `let _ =` swallows the
/// gone-dir error: passing tests clean twice harmlessly, failing
/// tests clean once. The derefs keep every existing call site reading
/// the dir through the guard untouched.
#[derive(Debug)]
pub struct TempDir(std::path::PathBuf);

impl TempDir {
    /// Wrap an already-created dir — the guard's seat. Only the TUI
    /// suite calls it (its `temp_dir` fixture wraps its own create);
    /// the law is the suites' shared copy's, so the fn rides both.
    #[allow(dead_code)]
    pub fn forge(dir: std::path::PathBuf) -> TempDir {
        TempDir(dir)
    }
}

impl std::ops::Deref for TempDir {
    type Target = std::path::PathBuf;

    fn deref(&self) -> &std::path::PathBuf {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<std::ffi::OsStr> for TempDir {
    fn as_ref(&self) -> &std::ffi::OsStr {
        self.0.as_os_str()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // The idempotency law: a gone dir is FINE — the manual tail
        // may have run first; `let _ =` keeps the guard's own pass
        // silent about it.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The E2E dir fixture: join, create, wrap — the three-line inline
/// create collapsed to one call, the guard armed at the creation.
/// `prefix` is the test's tag verbatim (the existing dir names ride
/// unchanged — short tags, the UDS path-length law). Only the daemon
/// suite calls it — the TUI suite's fixture is its own `temp_dir` —
/// but the law is the suites' shared copy's, so the fn rides both.
#[allow(dead_code)]
pub fn temp_e2e_dir(prefix: &str) -> TempDir {
    let dir = std::env::temp_dir().join(format!("{prefix}{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    TempDir(dir)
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

// ---- THE VERSION FIXTURE ----
// The stale daemon: a REAL axum server on a REAL UDS — `/health`
// answers a version that is NOT the client's own (the pre-upgrade
// daemon's face), and the raise surface a TUI boot consumes answers
// an empty matched world; the streams open and stay silent. Real
// socket, real client protocol — a fixture, not a mock. Served on a
// detached thread with its own runtime; the socket unlinks with the
// test's temp dir.

fn version_fixture_router() -> axum::Router {
    use axum::Json;
    use axum::routing::get;
    use axum::routing::post;

    axum::Router::new()
        .route(
            "/health",
            get(|| async {
                Json(necroproc::wire::HealthFrame {
                    version: Some("0.0.1".to_owned()),
                })
            }),
        )
        .route(
            "/screen",
            get(|| async {
                Json(necroproc::wire::ScreenGeometry {
                    rows: 24,
                    cols: 80,
                    scrollback: 1000,
                })
            }),
        )
        .route(
            "/processes",
            get(|| async { Json(necroproc::wire::ProcessesSnapshot { processes: vec![] }) }),
        )
        .route(
            "/config/pending",
            get(|| async {
                Json(necroproc::wire::PendingConfigResponse {
                    pending: necroproc::wire::PendingConfig::None,
                })
            }),
        )
        // The lifecycle + stats streams: open and silent — the
        // window's subscriptions hold, nothing ever lands.
        .route(
            "/sse/events",
            get(|| async {
                axum::response::sse::Sse::new(tokio_stream::pending::<
                    Result<axum::response::sse::Event, std::convert::Infallible>,
                >())
            }),
        )
        .route(
            "/sse/stats",
            get(|| async {
                axum::response::sse::Sse::new(tokio_stream::pending::<
                    Result<axum::response::sse::Event, std::convert::Infallible>,
                >())
            }),
        )
        .route(
            "/shutdown",
            post(|| async { Json(necroproc::wire::ShutdownResponse { unpinned: 0 }) }),
        )
}

/// Serve the stale-daemon fixture on `socket`, on a detached thread
/// (its own multi-thread runtime; the server lives until the process
/// ends — the test cleans the socket with its temp dir).
pub fn spawn_version_fixture(socket: &Path) {
    let _ = std::fs::remove_file(socket);
    let socket = socket.to_path_buf();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("the fixture runtime");
        runtime.block_on(async move {
            let listener =
                tokio::net::UnixListener::bind(&socket).expect("bind the fixture socket");
            axum::serve(listener, version_fixture_router())
                .await
                .expect("serve the fixture");
        });
    });
}
