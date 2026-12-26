//! The harness the E2E suites share: raising a real daemon (scrubbed
//! env, own process group, graceful rest on drop), a temp config that
//! names its socket, and the socket gate. One law, two suites — the
//! connectability fix that ended the flaky `ConnectionRefused` flakes
//! lives HERE, so no copy can drift back to file-existence polling.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;
use std::time::Instant;

/// The suites' ONE screen decoder (130) — a capture through the
/// engine's own terminal, read back as cells: the TUI's reader, the
/// CLI verbs' pty reader, the local probes, all on it. The bench never
/// decodes a capture, so the module is allowed its unused items.
#[allow(dead_code)]
pub(crate) mod decode;

/// The keychain harness (131): one private session bus + one
/// unlocked gnome-keyring per test — Linux-only in USE (the secret
/// suite is the only caller), compiling everywhere, so the module
/// rides the same unused allowance decode's carries.
#[allow(dead_code)]
pub(crate) mod keyring;

/// The file-logged harness's one log home (see [`spawn_daemon`]): both
/// streams land in a fixed side dir keyed by the test process's pid.
/// The `NECROPROC_DAEMON_LOG_DIR` env knob moves the home when the rig
/// provides one (the dev container points it at a container-local dir
/// — the container's daemons never leak to the host census); the host
/// tmp path stays the fallback.
pub(crate) fn daemon_log_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NECROPROC_DAEMON_LOG_DIR") {
        let dir = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }
    PathBuf::from("/private/var/folders/z1/v82pd7_n6l30jdxxw_462wt40000gn/T/opencode/daemon-logs")
}

/// This test process's daemon stderr log — the daemon's own words,
/// readable WHILE it lives (the mid-flight gates read it; the post-exit
/// assertions use [`Daemon::stderr_log`]).
pub(crate) fn daemon_stderr_log() -> PathBuf {
    daemon_log_dir().join(format!("daemon-{}.stderr.log", std::process::id()))
}

/// This test process's daemon stdout log — the DAEMON's tracing voice
/// (the daemon's appender writes stdout; the mid-flight gates read it
/// while it lives).
pub(crate) fn daemon_stdout_log() -> PathBuf {
    daemon_log_dir().join(format!("daemon-{}.stdout.log", std::process::id()))
}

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
        // THE DAEMON'S OWN DIRECTORY is the fixture's: the daemon's
        // real working directory — the `DAEMON_PWD` its walks' openings
        // write (121) — is deterministic in tests. (The harness also
        // HIDES the fallback's move: a cwd-less child's anchor — the
        // chain's `PWD` — equals the daemon's dir here, so an
        // undeclared case reads the same whichever law stands.)
        .current_dir(&dir)
        .env_clear()
        // The scrubbed env keeps a minimal skeleton — HOME for path
        // resolution, PATH/TMPDIR for any child the daemon may ever raise.
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", &dir)
        .process_group(0)
        .stdout({
            // THE LOG FILES (never pipes — see Daemon's doc): both
            // streams land in a fixed side dir keyed by the test
            // process's pid; every daemon of the suite appends.
            let log_dir = daemon_log_dir();
            let _ = std::fs::create_dir_all(&log_dir);
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_dir.join(format!("daemon-{}.stdout.log", std::process::id())))
                .expect("the stdout log")
        })
        .stderr({
            let log_dir = daemon_log_dir();
            let _ = std::fs::create_dir_all(&log_dir);
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_dir.join(format!("daemon-{}.stderr.log", std::process::id())))
                .expect("the stderr log")
        });
    for (key, value) in env_overrides {
        command.env(key, value);
    }
    command
}

/// A running daemon, laid to rest on drop: SIGINT first (the ctrl-c path —
/// the daemon's graceful shutdown prunes children and unlinks the
/// socket), then a SIGKILL fallback if it never exits. No zombies, no
/// orphaned children, no stale sockets when an assertion fires mid-test.
///
/// THE LOG FILES: both output streams land on disk — never in pipes.
/// An unread pipe holds 64KB and then blocks its writer (the daemon's
/// tracing freezing mid-lifecycle), and the fork-time pipe plumbing
/// itself sits inside the spawn path's pressure window: across a
/// whole night of batteries, every piped-harness run lost spawns to
/// `spawn_failed` while every file-stderr run ran clean — eighteen
/// instrumented passes, zero deaths. The files also keep the bytes
/// for the post-exit log assertions. The paths re-derive from the
/// test process's pid, the same arithmetic [`spawn_daemon`] ran.
pub struct Daemon {
    child: std::process::Child,
    stderr_path: PathBuf,
    stdout_path: PathBuf,
}

impl Daemon {
    pub fn spawn(command: &mut Command) -> Daemon {
        Daemon {
            child: command.spawn().expect("spawn the daemon"),
            stderr_path: daemon_stderr_log(),
            stdout_path: daemon_stdout_log(),
        }
    }

    /// The daemon's pid — a group leader by construction
    /// ([`spawn_daemon`] uses `process_group(0)`).
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Whether the daemon has exited — the shutdown tests poll this
    /// instead of reaching into the child. Only the daemon suite's copy
    /// ever calls it; the TUI suite's copy of this module doesn't.
    #[allow(dead_code)]
    pub fn exited(&mut self) -> bool {
        self.child.try_wait().expect("poll the daemon").is_some()
    }

    /// The daemon's whole stderr, for post-exit log assertions (call
    /// it after exit). Only the daemon suite's copy ever calls it.
    #[allow(dead_code)]
    pub fn stderr_log(&mut self) -> Vec<u8> {
        std::fs::read(&self.stderr_path).expect("read the stderr log")
    }

    /// The daemon's whole stdout — the compact log's other sink. Only
    /// the daemon suite's copy ever calls it.
    #[allow(dead_code)]
    pub fn stdout_log(&mut self) -> Vec<u8> {
        std::fs::read(&self.stdout_path).expect("read the stdout log")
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
        if matches!(self.child.try_wait(), Ok(None)) {
            necroproc::util::signal::signal_group(self.pid(), libc::SIGINT);
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut exited = false;
        while Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(Some(_)) => {
                    exited = true;
                    break;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => break,
            }
        }
        if !exited {
            let _ = self.child.kill();
            let _ = self.child.wait();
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
    /// Wrap a directory created by the TUI fixtures or the daemon's
    /// disk-backed stats test.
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
/// Only the daemon suite's copy calls it — the bench writes its own
/// config (the flood process is the world).
#[allow(dead_code)]
pub fn write_config(dir: &Path, socket: &Path) -> PathBuf {
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses: []\n",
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
// test's temp dir. The bench never speaks the fixture — the suites'
// copies carry it.
#[allow(dead_code)]
fn version_fixture_router() -> axum::Router {
    use axum::Json;
    use axum::routing::get;
    use axum::routing::post;

    axum::Router::new()
        .route(
            "/health",
            get(|| async {
                Json(necroproc::wire::HealthFrame {
                    sealed: false,
                    version: Some("0.0.1".to_owned()),
                })
            }),
        )
        .route(
            "/screen",
            // THE PRE-UPGRADE DAEMON'S OWN VOICE: its geometry still
            // spoke `scrollback` in LINES (before 127.2 moved the wire
            // to a byte budget) — served as the literal it was, so a
            // new client's boot here proves it reads an older daemon.
            get(|| async {
                Json(serde_json::json!({ "rows": 24, "cols": 80, "scrollback": 1000 }))
            }),
        )
        .route(
            "/processes",
            get(|| async {
                Json(necroproc::wire::ProcessesSnapshot {
                    naming: Default::default(),
                    processes: vec![],
                })
            }),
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
/// ends — the test cleans the socket with its temp dir). The bench
/// never speaks the fixture.
#[allow(dead_code)]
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
