//! Daemon boot (docs/architecture.md): env seeding → config load + validation → server
//! resolution (envy layer) → THE SERVER LAYER'S CELL INSTALLED (122:
//! the `[server] env_files`/`env` vocabulary the walks read fresh) →
//! UDS bind → pid file → axum serve. The daemon
//! runs in the foreground (tracing straight to the terminal) and exits
//! cleanly on ctrl-c — which threads the SAME graceful path as
//! `POST /shutdown` (release the pins, settle at rest, then the
//! farewell) — unlinking its socket and pid file on the way out; the
//! CLI's auto-summon re-execs this module's `daemon` subcommand detached
//! (`rpc::summon`).

use std::os::unix::fs::FileTypeExt;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use snafu::IntoError;
use snafu::prelude::*;
use tokio::sync::watch;
use tracing_appender::non_blocking::WorkerGuard;

pub(crate) mod config_watch;

use crate::config::EffectiveServer;
use crate::config::reload::ConfigLedger;
use crate::error::daemon::AlreadyRunningSnafu;
use crate::error::daemon::ConfigSnafu;
use crate::error::daemon::DaemonError;
use crate::error::daemon::PidFileSnafu;
use crate::error::daemon::RuntimeSnafu;
use crate::error::daemon::SocketBindSnafu;
use crate::error::daemon::SocketParentSnafu;
use crate::server;
use crate::supervisor::Grimoire;
use crate::util::logging;
use crate::util::logging::LogFormat;
use crate::util::paths;

/// Everything the async half needs, resolved by the sync [`prepare`] pass.
/// Holds the catalog (eager screens) and the tracing `WorkerGuard`
/// for the daemon's whole life: dropping it flushes the non-blocking
/// writer at exit.
pub struct Prepared {
    server: EffectiveServer,
    grimoire: Arc<Grimoire>,
    /// CURRENT + PENDING under one lock — the hot-reload foundation.
    /// The watcher task feeds it; the config verbs
    /// speak it.
    ledger: Arc<ConfigLedger>,
    _log_guard: WorkerGuard,
}

/// The sync boot pipeline. Order matters twice: the seed
/// lands before the envy read (it feeds it), and both precede tracing init
/// (a seed file may carry `RUST_LOG`). Runs in `main`'s single-threaded
/// context — `apply_env_seed` mutates the process env, which must not race
/// any other thread. `parser_defaults` is the auto-exec'er's scanned
/// winsize (already chrome-offset), the geometry ladder's second-to-last
/// rung — this boot never probes terminals itself.
fn prepare(
    log_format: LogFormat,
    config: Option<&Path>,
    env_files: &[PathBuf],
    parser_defaults: (Option<u16>, Option<u16>),
) -> Result<Prepared, DaemonError> {
    let home = paths::home_dir();

    let seed = crate::config::plan_env_seed(env_files).context(ConfigSnafu)?;
    crate::config::apply_env_seed(&seed);

    let log_guard = logging::init_daemon(log_format);

    let path = crate::config::resolve_path(config);
    let loaded = crate::config::load(&path).context(ConfigSnafu)?;
    // THE REGISTRY'S BOOT VOICE: each sighting warns once per boot —
    // the foreground stderr when attached, the log when detached. The
    // load still succeeds: deprecated is a posture, not a refusal.
    for deprecation in &loaded.deprecations {
        tracing::warn!("{deprecation}");
    }
    let config_dir = loaded.dir.clone();
    // Bind the ledger to the exact bytes we normalize, even if a file
    // changes before the watcher starts.
    let snapshot = ConfigLedger::snapshot(&loaded);
    let resolved = crate::config::normalize(loaded, &home).context(ConfigSnafu)?;
    // THE SERVER LAYER'S CELL (122): the boot installs the section's
    // RAW vocabulary — the walks (`daemon_env()`) read it fresh at
    // every resolve from here on; the apply's storage re-installs it.
    crate::config::install_server_layer(
        resolved
            .server
            .as_ref()
            .map(|server| crate::config::ServerLayer::from_server(server, &config_dir)),
    );
    // THE SECRET STORE'S SEAT (131): the platform store becomes the
    // keychain API's default at boot. A store that cannot install (a
    // rig with no session bus, a locked keychain) is a warn, never a
    // refusal — the boot proceeds, and the raise speaks the
    // `Unavailable` voice when a secret is actually asked for.
    if let Err(error) = crate::secret::install_store() {
        tracing::warn!("the secret store did not install: {error}");
    }
    let server = crate::config::resolve_server(
        resolved.server.as_ref(),
        &config_dir,
        &home,
        parser_defaults,
    )
    .context(ConfigSnafu)?;

    // The catalog rises with the daemon (eager screens — subscriptions
    // and snapshots are valid from t=0, long before the first spawn).
    let grimoire = Arc::new(Grimoire::from_resolved(&resolved, &server));

    tracing::info!(
        config = %path.display(),
        socket = %server.socket.display(),
        screen = format!("{}×{}", server.rows.get(), server.cols.get()),
        scrollback_capacity = %crate::entity::bytes::humanize(server.scrollback_capacity),
        processes = resolved.processes.len(),
        "daemon starting"
    );

    // The config ledger: what the daemon loaded IS the current config;
    // the watcher's pending edits land against it.
    let ledger = Arc::new(ConfigLedger::from_snapshot(
        path,
        resolved,
        server.clone(),
        home,
        parser_defaults,
        snapshot,
    ));
    Ok(Prepared {
        server,
        grimoire,
        ledger,
        _log_guard: log_guard,
    })
}

/// Bind the daemon's UDS listener, recovering from stale sockets (a
/// SIGKILLed daemon leaves the file behind): a live daemon on the path is
/// [`DaemonError::AlreadyRunning`], a dead socket is unlinked and rebound,
/// and anything that is not a socket is refused — never deleted.
fn bind_socket(path: &Path) -> Result<tokio::net::UnixListener, DaemonError> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.file_type().is_socket() {
            let problem = std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "exists and is not a socket",
            );
            return Err(SocketBindSnafu {
                path: path.to_path_buf(),
            }
            .into_error(problem));
        }
        // Something answers ⇒ a living daemon; nothing does ⇒ stale corpse.
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return AlreadyRunningSnafu {
                path: path.to_path_buf(),
            }
            .fail();
        }
        std::fs::remove_file(path).context(SocketBindSnafu {
            path: path.to_path_buf(),
        })?;
    }
    tokio::net::UnixListener::bind(path).context(SocketBindSnafu {
        path: path.to_path_buf(),
    })
}

/// Publish the daemon's pid to `~/.necroproc/daemon.pid`: the
/// operator's and clients' handle on a detached daemon. Written only
/// AFTER a successful bind — a second daemon refused at
/// [`bind_socket`] must never overwrite the winner's pid. The design assumes one
/// daemon per home: two daemons on different sockets share this one path.
fn write_pid_file() -> Result<PathBuf, DaemonError> {
    let path = paths::pid_path();
    paths::ensure_data_dir().context(SocketParentSnafu {
        path: paths::data_dir(),
    })?;
    std::fs::write(&path, format!("{}\n", std::process::id()))
        .context(PidFileSnafu { path: path.clone() })?;
    Ok(path)
}

/// The async half: ensure the socket's parent exists, bind, publish the
/// pid file, and serve the axum router until shutdown resolves. Two
/// signals resolve it — the terminal's ctrl-c and `POST
/// /shutdown`'s [`server::Farewell`] — and BOTH walk the same
/// once-guarded cascade (release the pins, settle at rest) before the
/// farewell ends the SSE bodies; the verb's settle runs DETACHED from
/// its request (a daemon-owned task — a client dying mid-shutdown
/// drops the reply, never the goodbye), so serve's epilogue never
/// races live children and never strands. The socket and pid files
/// are unlinked on the way out —
/// cleanly or after a serve error — so a graceful exit leaves no corpse
/// for the next boot to clean.
pub async fn serve(prepared: Prepared) -> Result<(), DaemonError> {
    let socket = prepared.server.socket;
    let parent = socket
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).context(SocketParentSnafu {
        path: parent.to_path_buf(),
    })?;

    let listener = bind_socket(&socket)?;
    let pid_path = write_pid_file()?;
    // State-watch → lifecycle-hub relays: from here on, any state change
    // (the watchdog drives, the walks, the dependency verdicts, tests'
    // direct sends) flows to /sse/events — the hub is the SSE voice
    // only; every lost-dependency verdict lives with the per-process
    // watchdogs' dependency watches.
    prepared.grimoire.relay_state_changes();
    // The config watcher: the daemon notices its own config changing
    // — every settled edit lands as the PENDING config
    // and announces on the lifecycle hub.
    config_watch::spawn_config_watcher(
        prepared.ledger.clone(),
        prepared.grimoire.clone(),
        prepared.grimoire.events.clone(),
    );
    // The stats sampler: ONE daemon-wide task sampling the live
    // children each tick and marking `/sse/stats`' watch. Its handle is
    // OBSERVED — the loop is infallible by construction, so an exit is
    // a panic, and a silent one would leave the stream frozen; the
    // watcher task only ever logs (the exit itself is the loud part).
    let sampler = tokio::spawn(crate::supervisor::stats::run(prepared.grimoire.clone()));
    tokio::spawn(async move {
        if let Err(error) = sampler.await {
            tracing::error!(%error, "the stats sampler died — /sse/stats is frozen");
        }
    });
    tracing::info!("listening on {}", socket.display());

    let (farewell, going_down) = watch::channel(false);
    let repose = server::Repose::new();
    let operations = Arc::new(server::Operations::new());
    let state = server::ApiState::new(
        prepared.grimoire.clone(),
        prepared.ledger,
        operations,
        farewell.clone(),
        going_down,
        repose.clone(),
    );
    let mut herald = farewell.subscribe();
    let grimoire = prepared.grimoire.clone();
    let outcome = axum::serve(listener, server::router(state))
        .with_graceful_shutdown(async move {
            // Either signal closes the crypt: ctrl-c resolves on the
            // signal (or on a handler-registration failure — equally the
            // shutdown it was trying to be) and walks THE VERB'S PATH —
            // the same once-guarded cascade the endpoint runs, pins
            // released and the grimoire settled BEFORE the farewell
            // marks the watch — while the farewell resolves on the
            // settle task's send (its cascade is then already behind
            // it; the task is daemon-owned, so a client dying
            // mid-shutdown never keeps the watch unmarked).
            // Whichever lands first ends the select — and the watch must
            // be marked either way: the SSE bodies end themselves on it,
            // which is what lets the graceful shutdown's wait for
            // in-flight connections actually finish when followers are
            // attached.
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    let _ = repose.run(&grimoire).await;
                }
                _ = herald.changed() => {}
            }
            let _ = farewell.send(true);
        })
        .await;
    let _ = std::fs::remove_file(&socket);
    let _ = std::fs::remove_file(&pid_path);
    outcome.context(SocketBindSnafu {
        path: socket.clone(),
    })?;
    tracing::info!("shutting down");
    Ok(())
}

/// The whole `necroproc daemon` role: sync prepare, runtime build, serve
/// until ctrl-c or `POST /shutdown`. Blocks for the daemon's lifetime.
/// `parser_defaults` — the `--default-parser-row/-col` flags, i.e. the
/// auto-exec'er's scanned winsize minus the window chrome; the geometry
/// ladder's default rung, never an override.
pub fn run(
    log_format: LogFormat,
    config: Option<&Path>,
    env_files: &[PathBuf],
    parser_defaults: (Option<u16>, Option<u16>),
) -> Result<(), DaemonError> {
    let prepared = prepare(log_format, config, env_files, parser_defaults)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context(RuntimeSnafu)?;
    runtime.block_on(serve(prepared))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::DaemonError;
    use super::bind_socket;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("necroproc-daemon-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        dir
    }

    #[tokio::test]
    async fn a_stale_socket_file_is_replaced_a_live_one_is_refused() {
        let dir = temp_dir("bind");
        let path = dir.join("probe.sock");

        // First bind wins.
        let first = bind_socket(&path).expect("bind a fresh socket");
        // A second bind while the first listens ⇒ already running.
        assert!(
            matches!(bind_socket(&path), Err(DaemonError::AlreadyRunning { .. })),
            "a live socket must be refused, not deleted"
        );

        // Drop (which does NOT unlink) ⇒ the file remains as a corpse; the
        // next boot must recover by unlinking and rebinding.
        drop(first);
        assert!(path.exists(), "dropping a listener leaves the socket file");
        let second = bind_socket(&path).expect("rebind over a stale socket");
        drop(second);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn a_non_socket_file_at_the_path_is_refused_and_preserved() {
        let dir = temp_dir("not-socket");
        let path = dir.join("occupied.sock");
        std::fs::write(&path, b"someone's mundane file").expect("write a plain file");

        assert!(
            matches!(bind_socket(&path), Err(DaemonError::SocketBind { .. })),
            "never delete a path that is not ours"
        );
        assert!(path.exists(), "the plain file must survive the refusal");
        std::fs::remove_dir_all(&dir).ok();
    }
}
