//! to the daemon over a UDS (`ClientBuilder::unix_socket` — the request's host is ignored by the
//! socket connector, so the base URL is a fixed nominal `http://necroproc`),
//! JSON calls via the workspace's serde types, manual SSE parsing
//! ([`sse`]), and the process-output stream ([`output`]) — the
//! client's two faces on the tape: the octet route first, the old
//! face for an older daemon, the recovery riding inside.
//!
//! The connect ritual ([`connect`]) is what CLI verbs and the TUI open
//! with: probe `/health` on a doubling, jittered backoff; if a
//! [`SummonSpec`] is configured and the first probe finds nothing, raise
//! the daemon by re-execing the same binary's `daemon` subcommand
//! detached (the server then owns `--config`/`--env-file`; clients
//! never read the YAML's catalog themselves — the summon pre-flight
//! judges the file once, exactly as a boot would, before anything
//! execs). Two guards watch the raise: the pre-flight refuses any
//! config the boot would die on — a found file's faults (`SummonConfig`,
//! the verdict verbatim) and the never-found face (`SummonUnseeded`,
//! the absent XDG slot named, the seed taught) both refuse BEFORE
//! anything execs — and the boot-death watch (`try_wait`
//! per retry tick) fails fast when the daemon died before serving
//! (`BootDeath` — one final probe first, so a rival-bind race reads as
//! a win, not a death). Every transport failure inside the window is
//! retried — a daemon mid-boot is indistinguishable from an absent one,
//! and both fix themselves. A daemon that ANSWERS with an error status
//! is up but sick: no retry fixes that, so it surfaces immediately as
//! [`ClientError::Api`].

pub mod output;
pub mod sse;

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use serde::Serialize;
use serde::de::DeserializeOwned;
use snafu::IntoError;
use snafu::prelude::*;
use sse::SseStream;

use crate::error::client::ApiSnafu;
use crate::error::client::BootDeathSnafu;
use crate::error::client::BuildSnafu;
use crate::error::client::CallTimeoutSnafu;
use crate::error::client::ClientError;
use crate::error::client::ConnectSnafu;
use crate::error::client::DecodeSnafu;
use crate::error::client::EncodeSnafu;
use crate::error::client::ProbeFailure;
use crate::error::client::RequestSnafu;
use crate::error::client::SummonSnafu;
use crate::error::client::SummonUnseededSnafu;
use crate::util::paths;
use crate::wire::ApiError;

/// The nominal base URL. The UDS connector never looks at the host (no
/// DNS on a socket path), so any authority would do; a fixed name keeps
/// error messages honest about what was actually contacted.
const BASE: &str = "http://necroproc";

/// How long [`connect`] keeps probing before giving up. Comfortably over
/// a cold boot (config load + grimoire build + bind are sub-second in
/// practice; the E2E suite pins the observed behavior).
const CONNECT_WINDOW: Duration = Duration::from_secs(10);

/// Per-probe request cap inside the retry loop: a hung daemon must not
/// wedge the ritual past its window.
const PROBE_TIMEOUT: Duration = Duration::from_secs(1);

/// Cap on any single JSON call once connected. The worst blocking server
/// call is a `POST /pin` gating a cold closure (`GATE_TIMEOUT` is 30s)
/// — the client waits past that with margin instead of guessing per-route.
const CALL_TIMEOUT: Duration = Duration::from_secs(45);

/// Backoff schedule: doubling from 50ms, capped at 500ms, scaled by
/// `[0.8, 1.2)` jitter so concurrent clients de-synchronize.
const BACKOFF_BASE: Duration = Duration::from_millis(50);
const BACKOFF_CAP: Duration = Duration::from_millis(500);

/// A live connection to the daemon. Cheap to clone (the TUI holds
/// several streams off one); the socket path rides along for reconnection
/// and error context, and the daemon's self-named version — what
/// `/health` answered at connect — rides beside them (the version
/// mismatch checker's fact; `None` is UNKNOWN, an old daemon's
/// pre-version answer).
#[derive(Clone, Debug)]
pub struct Client {
    http: reqwest::Client,
    socket: PathBuf,
    daemon_version: Option<String>,
}

impl Client {
    pub(crate) async fn task_stream(&self, route: &str) -> Result<reqwest::Response, ClientError> {
        let response = self
            .send(route, self.http.get(format!("{BASE}{route}")), CALL_TIMEOUT)
            .await?;
        let status = response.status();
        if !status.is_success() {
            let body = response.bytes().await.context(RequestSnafu {
                route: route.to_owned(),
            })?;
            return Err(api_error(route, status, &body));
        }
        Ok(response)
    }

    pub(crate) async fn refresh_tasks(&self) -> Result<(), ClientError> {
        let route = "/tasks/refresh";
        let response = self
            .send(
                route,
                self.http.post(format!("{BASE}{route}")),
                CALL_TIMEOUT,
            )
            .await?;
        let status = response.status();
        if !status.is_success() {
            let body = response.bytes().await.context(RequestSnafu {
                route: route.to_owned(),
            })?;
            if status == reqwest::StatusCode::NOT_FOUND && body.is_empty() {
                return Err(api_error(
                    route,
                    status,
                    b"the running daemon does not support task refresh",
                ));
            }
            return Err(api_error(route, status, &body));
        }
        Ok(())
    }

    /// A successful seal returns the applied digest; unseal returns no digest.
    pub(crate) async fn set_seal(&self, seal: bool) -> Result<Option<String>, ClientError> {
        if seal {
            let reply: crate::wire::SealConfigResponse =
                self.post_json("/config/seal", &()).await?;
            Ok(Some(reply.digest))
        } else {
            self.post_json::<_, crate::wire::UnsealConfigResponse>("/config/unseal", &())
                .await?;
            Ok(None)
        }
    }

    pub(crate) async fn task_input(
        &self,
        route: &str,
        token: &str,
        body: reqwest::Body,
    ) -> Result<(), ClientError> {
        let response = self
            .http
            .post(format!("{BASE}{route}"))
            .header("x-task-input", token)
            .body(body)
            .send()
            .await
            .context(RequestSnafu {
                route: route.to_owned(),
            })?;
        let status = response.status();
        if !status.is_success() {
            let body = response.bytes().await.context(RequestSnafu {
                route: route.to_owned(),
            })?;
            return Err(api_error(route, status, &body));
        }
        Ok(())
    }
    /// Bind a client to the daemon's socket — no I/O happens here; the
    /// first call (or [`connect`]'s probe) does.
    pub fn bind(socket: &Path) -> Result<Self, ClientError> {
        let http = reqwest::Client::builder()
            .unix_socket(socket)
            .build()
            .context(BuildSnafu {
                socket: socket.to_path_buf(),
            })?;
        Ok(Self {
            http,
            socket: socket.to_path_buf(),
            daemon_version: None,
        })
    }

    /// The socket this client is bound to.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// The daemon's self-named version, as `/health` answered at
    /// connect. `None` is UNKNOWN — the answer carried no version (the
    /// pre-check wire) or never parsed.
    pub fn daemon_version(&self) -> Option<&str> {
        self.daemon_version.as_deref()
    }

    /// The connect ritual's last stroke: the successful probe's
    /// version lands on the handle — the mismatch checker's fact,
    /// surfaced beside the client (a bare [`Client::bind`] holds
    /// UNKNOWN until a probe answers).
    fn with_daemon_version(mut self, version: Option<String>) -> Self {
        self.daemon_version = version;
        self
    }

    /// `GET /health` — the cheapest liveness probe. The connect ritual
    /// caps this per attempt; a direct caller rides without a timeout.
    pub async fn health(&self) -> Result<(), ClientError> {
        let route = "/health";
        let response = self
            .http
            .get(format!("{BASE}{route}"))
            .send()
            .await
            .context(RequestSnafu {
                route: route.to_owned(),
            })?;
        let status = response.status();
        let body = response.bytes().await.context(RequestSnafu {
            route: route.to_owned(),
        })?;
        if !status.is_success() {
            return Err(api_error(route, status, &body));
        }
        Ok(())
    }

    /// `GET` a route and decode its JSON body.
    pub async fn get_json<T: DeserializeOwned>(&self, route: &str) -> Result<T, ClientError> {
        let request = self.http.get(format!("{BASE}{route}"));
        let response = self.send(route, request, CALL_TIMEOUT).await?;
        self.finish_json(route, response).await
    }

    /// `POST` a JSON body and decode the JSON reply.
    pub async fn post_json<B: Serialize, T: DeserializeOwned>(
        &self,
        route: &str,
        body: &B,
    ) -> Result<T, ClientError> {
        let payload = serde_json::to_vec(body).context(EncodeSnafu {
            route: route.to_owned(),
        })?;
        let request = self
            .http
            .post(format!("{BASE}{route}"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(payload);
        let response = self.send(route, request, CALL_TIMEOUT).await?;
        self.finish_json(route, response).await
    }

    /// `POST` a JSON body and take the SSE stream back — the control
    /// verbs' progress face (`Accept: text/event-stream` names it).
    /// Only a non-2xx handshake drains the body (the refusal is plain
    /// JSON, the same `ApiError` any POST would meet); a success flows
    /// into the parser like any subscription, frames and terminal to
    /// the consumer.
    pub async fn post_sse<B: Serialize>(
        &self,
        route: &str,
        body: &B,
    ) -> Result<SseStream, ClientError> {
        let payload = serde_json::to_vec(body).context(EncodeSnafu {
            route: route.to_owned(),
        })?;
        let request = self
            .http
            .post(format!("{BASE}{route}"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .body(payload);
        // macOS can ask the owner before sending the HTTP head.
        let limit = if cfg!(target_os = "macos") {
            CALL_TIMEOUT
        } else {
            PROBE_TIMEOUT
        };
        let response = self.send(route, request, limit).await?;
        let status = response.status();
        if !status.is_success() {
            let body = response.bytes().await.context(RequestSnafu {
                route: route.to_owned(),
            })?;
            return Err(api_error(route, status, &body));
        }
        Ok(SseStream::new(route.to_owned(), response.bytes_stream()))
    }

    /// Open an SSE subscription: headers must arrive promptly, then the
    /// stream stays open for the daemon's lifetime (output streams are
    /// immune to restarts) until the consumer drops it. Only a
    /// non-2xx handshake drains the body (error replies are plain JSON);
    /// a success response flows straight into the parser.
    pub async fn sse(&self, route: &str) -> Result<SseStream, ClientError> {
        let request = self.http.get(format!("{BASE}{route}"));
        let response = self.send(route, request, PROBE_TIMEOUT).await?;
        let status = response.status();
        if !status.is_success() {
            let body = response.bytes().await.context(RequestSnafu {
                route: route.to_owned(),
            })?;
            return Err(api_error(route, status, &body));
        }
        Ok(SseStream::new(route.to_owned(), response.bytes_stream()))
    }

    /// Open an octet-stream route — `sse()`'s twin without the parser:
    /// the same handshake probe, the same non-2xx drain into an
    /// [`ApiError`], then the body handed over as a raw byte stream
    /// (`application/octet-stream`; the daemon de-chunks nothing — the
    /// bytes are the tape itself). The stream stays open for the
    /// daemon's lifetime, ending on its goodbye or, after a lag, at the
    /// quiet window.
    pub async fn octet(
        &self,
        route: &str,
    ) -> Result<impl futures_core::Stream<Item = reqwest::Result<bytes::Bytes>> + use<>, ClientError>
    {
        let request = self.http.get(format!("{BASE}{route}"));
        let response = self.send(route, request, PROBE_TIMEOUT).await?;
        let status = response.status();
        if !status.is_success() {
            let body = response.bytes().await.context(RequestSnafu {
                route: route.to_owned(),
            })?;
            return Err(api_error(route, status, &body));
        }
        Ok(response.bytes_stream())
    }

    /// Open a process's output stream — the client's two faces
    /// ([`output`]): the octet tape first, the old face for an older
    /// daemon, and the recovery riding inside ([`output::Output`]
    /// carries the law).
    pub async fn output_stream(
        &self,
        name: &str,
        history: bool,
    ) -> Result<output::OutputStream, ClientError> {
        output::OutputStream::open(self, name, history, false).await
    }

    /// Keep daemon output frames whole for a terminal parser, including
    /// the opening snapshot.
    pub(crate) async fn output_frames(
        &self,
        name: &str,
    ) -> Result<output::OutputStream, ClientError> {
        output::OutputStream::open(self, name, true, true).await
    }

    /// GET a route's body as raw bytes — the read surface's one non-JSON
    /// reply (`GET /processes/{name}/output` is the ANSI dump, `dump`'s
    /// payload). Non-2xx still maps through the [`ApiError`] body; success
    /// is handed over undecoded.
    pub async fn get_bytes(&self, route: &str) -> Result<bytes::Bytes, ClientError> {
        let request = self.http.get(format!("{BASE}{route}"));
        let response = self.send(route, request, CALL_TIMEOUT).await?;
        let status = response.status();
        let body = response.bytes().await.context(RequestSnafu {
            route: route.to_owned(),
        })?;
        if !status.is_success() {
            return Err(api_error(route, status, &body));
        }
        Ok(body)
    }

    /// Send a prepared request under a deadline — the transport failure
    /// and the timeout surface as distinct errors
    /// ([`ClientError::Request`] / [`ClientError::CallTimeout`]).
    async fn send(
        &self,
        route: &str,
        request: reqwest::RequestBuilder,
        limit: Duration,
    ) -> Result<reqwest::Response, ClientError> {
        match tokio::time::timeout(limit, request.send()).await {
            Ok(sent) => sent.context(RequestSnafu {
                route: route.to_owned(),
            }),
            Err(_elapsed) => Err(CallTimeoutSnafu {
                route: route.to_owned(),
                limit_secs: limit.as_secs(),
            }
            .build()),
        }
    }

    /// The shared tail of every JSON call: refuse non-2xx with the
    /// `ApiError` body's message, else decode the payload.
    async fn finish_json<T: DeserializeOwned>(
        &self,
        route: &str,
        response: reqwest::Response,
    ) -> Result<T, ClientError> {
        let status = response.status();
        let body = response.bytes().await.context(RequestSnafu {
            route: route.to_owned(),
        })?;
        if !status.is_success() {
            return Err(api_error(route, status, &body));
        }
        serde_json::from_slice(&body).context(DecodeSnafu {
            route: route.to_owned(),
        })
    }
}

/// The [`ClientError::Api`] for a non-2xx reply: the frozen `ApiError
/// { error }` body carries the message; a body that does not parse
/// degrades to its raw text.
fn api_error(route: &str, status: reqwest::StatusCode, body: &[u8]) -> ClientError {
    let message = serde_json::from_slice::<ApiError>(body)
        .map(|api| api.error)
        .unwrap_or_else(|_| String::from_utf8_lossy(body).into_owned());
    ApiSnafu {
        status: status.as_u16(),
        route: route.to_owned(),
        message,
    }
    .build()
}

/// The connect ritual's configuration.
pub struct ConnectOptions {
    /// Total probing window ([`CONNECT_WINDOW`] by default).
    pub window: Duration,
    /// Raise the daemon on the first failed probe ([`SummonSpec`]).
    pub summon: Option<SummonSpec>,
}

impl Default for ConnectOptions {
    fn default() -> Self {
        Self {
            window: CONNECT_WINDOW,
            summon: None,
        }
    }
}

/// How to raise a fresh daemon: the binary to re-exec (the CLI passes its
/// own `current_exe`; the E2E suite passes the built binary), plus the
/// server-owning flags that only matter at summon time.
#[derive(Clone, Debug)]
pub struct SummonSpec {
    pub exe: PathBuf,
    pub config: Option<PathBuf>,
    pub env_files: Vec<PathBuf>,
}

/// Parse the liveness frame out of a `/health` success body — the
/// version the daemon self-named, `None` when the body carries none or
/// never parses (the pre-check wire answers the status-only body; both
/// faces read UNKNOWN, and unknown IS divergence). Best-effort by
/// design: a body the checker cannot read never fails the probe —
/// liveness is the route's job; the version is its annotation.
fn parse_health_version(body: &[u8]) -> Option<String> {
    serde_json::from_slice::<crate::wire::HealthFrame>(body)
        .ok()
        .and_then(|frame| frame.version)
}

/// Probe `/health`: success (the daemon's self-named version riding
/// home — parsed from the SAME answer, no second call), an
/// answered-but-sick daemon (surfaced as [`ClientError::Api`] — never
/// retried), or a retryable transport failure.
async fn probe(client: &Client) -> Result<Result<Option<String>, ClientError>, ProbeFailure> {
    let attempt = async {
        let response = client.http.get(format!("{BASE}/health")).send().await?;
        let status = response.status();
        let body = response.bytes().await?;
        Ok((status, body)) as reqwest::Result<(reqwest::StatusCode, bytes::Bytes)>
    };
    match tokio::time::timeout(PROBE_TIMEOUT, attempt).await {
        // The per-probe cap firing is just another "not yet".
        Err(_elapsed) => Err(ProbeFailure::Timeout),
        Ok(Err(err)) => Err(ProbeFailure::Transport { source: err }),
        Ok(Ok((status, body))) => Ok(if status.is_success() {
            Ok(parse_health_version(&body))
        } else {
            Err(api_error("/health", status, &body))
        }),
    }
}

/// Open a connection, retrying on the backoff schedule until the daemon
/// answers or the window closes. With a [`SummonSpec`], the first failed
/// probe raises the daemon (detached — it outlives this process) and the
/// loop keeps probing while it boots. The raise is guarded twice: the
/// pre-flight refuses a config the boot would die on — a found file's
/// faults ([`ClientError::SummonConfig`]) and the never-found face
/// ([`ClientError::SummonUnseeded`]) both refuse before anything
/// execs — and the loop `try_wait()`s the
/// child per retry tick — a daemon that died before serving fails fast
/// ([`ClientError::BootDeath`], one final probe first so the rival-bind
/// race reads as a win) instead of burning the window.
pub async fn connect(socket: &Path, options: &ConnectOptions) -> Result<Client, ClientError> {
    let client = Client::bind(socket)?;
    let deadline = Instant::now() + options.window;
    // The child handle from the summon — the boot-death watch's subject.
    // `None` until a summon has run. Dropping it un-waited (the ritual's
    // success path) changes nothing about the detachment; a dead child
    // was already reaped by the `try_wait` that spotted it.
    let mut child: Option<std::process::Child> = None;
    let mut attempt = 0u32;
    loop {
        match probe(&client).await {
            Ok(Ok(version)) => return Ok(client.with_daemon_version(version)),
            // Up but sick — no retry fixes a 500.
            Ok(Err(sick)) => return Err(sick),
            Err(retryable) => {
                // Give up BEFORE summoning: no work is spawned once the
                // window has closed.
                if Instant::now() >= deadline {
                    return Err(ConnectSnafu {
                        socket: socket.to_path_buf(),
                        window_secs: options.window.as_secs(),
                    }
                    .into_error(retryable));
                }
                match options.summon.as_ref() {
                    // One summon per ritual: the child handle then
                    // carries the boot-death watch below.
                    Some(spec) if child.is_none() => child = Some(summon(spec)?),
                    _ => {}
                }
                // THE BOOT-DEATH WATCH, per retry tick: a daemon that
                // died before serving must not burn the window — the
                // verdict is in the log, and the error says so.
                let boot_death = match child.as_mut() {
                    Some(handle) => handle.try_wait().context(SummonSnafu)?.is_some(),
                    None => false,
                };
                if boot_death {
                    // ONE final probe first — the rival-bind dance.
                    // Two clients racing a summon: the loser's boot
                    // refuses at the bind and exits, and its client
                    // must read that as the rival's win, not a death.
                    match probe(&client).await {
                        // The socket answers: the rival won — connect.
                        Ok(Ok(version)) => return Ok(client.with_daemon_version(version)),
                        // A rival answers, sick as ever — the loop's
                        // own law for answered daemons.
                        Ok(Err(sick)) => return Err(sick),
                        // Silent socket: the death is real.
                        Err(_) => {
                            return Err(BootDeathSnafu {
                                log: paths::log_path(),
                            }
                            .build());
                        }
                    }
                }
                tokio::time::sleep(backoff(attempt, entropy())).await;
                attempt += 1;
            }
        }
    }
}

/// Raise the daemon detached: re-exec `exe daemon` with stdout/stderr
/// appended to `~/.necroproc/daemon.log` (the compact format suits a
/// file), stdin closed, own process group (a ctrl-c on the caller's
/// terminal must not reach it). Two clients racing a summon are
/// harmless: the loser's boot refuses at the bind
/// ([`crate::error::daemon::DaemonError::AlreadyRunning`]) and exits,
/// while both clients connect to the winner.
///
/// THE PRE-FLIGHT runs first: when the spec carries a config file, it is
/// judged exactly as a boot would be (the shared
/// [`crate::config::boot_pipeline`] — the same strokes `prepare` runs);
/// when it carries none, the search the caller ran found nothing, so
/// the daemon's boot would land on the XDG fallback slot and die on its
/// absence — an absent slot refuses too ([`ClientError::SummonUnseeded`]:
/// the slot named, the seed taught). A failing verdict execs NOTHING and
/// rides out verbatim ([`ClientError::SummonConfig`]): a fault the daemon
/// would die on is named before anything starts, instead of a silent
/// socket burning the connect window while the real error sits unread
/// in the log. Summon-gated by construction — a daemon already up is
/// the authority, and a broken on-disk catalog never blocks connecting
/// to it (the pre-flight runs only when a summon is actually about to
/// exec).
///
/// Returns the child handle — the caller's boot-death watch (the
/// connect loop `try_wait()`s it per retry tick). The detachment never
/// changes: the handle is never `wait()`ed, a death is reaped right
/// there by `try_wait`, and on success the handle drops un-waited while
/// the daemon outlives its summoner.
pub fn summon(spec: &SummonSpec) -> Result<std::process::Child, ClientError> {
    match spec.config.as_deref() {
        // The found file's verdict — judged exactly as a boot would be.
        // THE DEPRECATIONS ARE THE EXEMPTION: the pipeline's sightings
        // drop here — the summon's message is the exec, its stderr is
        // the daemon's boot (which warns them itself, once per boot).
        Some(config) => {
            crate::config::boot_pipeline_seeded(config, &spec.env_files)?;
        }
        // The never-found verdict: this spec's `config: None` is the
        // caller's discovery having run the whole search empty, so the
        // daemon's own boot re-runs the same search and lands on the
        // XDG fallback slot — when that slot is absent, the must-read
        // dies there. Refused BEFORE the exec: `SummonConfig`'s
        // sibling, for the face the found-file judge can never see.
        None => {
            if let Some(refusal) = virgin_refusal(None, &paths::config_path()) {
                return Err(refusal);
            }
        }
    }
    paths::ensure_data_dir().context(SummonSnafu)?;
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(paths::log_path())
        .context(SummonSnafu)?;

    let mut command = std::process::Command::new(&spec.exe);
    command.arg("daemon").arg("--log-format").arg("compact");
    // The auto-exec'er owns the winsize scan: the daemon it execs
    // never jiggles fds — it takes its geometry defaults as flags, at
    // the ladder's default rung (explicit config still outranks them).
    // THIS process is the one holding the operator's terminal, so THIS
    // probe answers: the width as-is, the height minus the window's
    // chrome (`tui::CHROME_ROWS`) so a same-sized window shows a child's
    // screen border-to-border. No terminal ⇒ no flags ⇒ the daemon's
    // hard 24×80 floor.
    if let Some((rows, cols)) = crate::util::term::terminal_size() {
        command
            .arg("--default-parser-row")
            .arg(
                rows.saturating_sub(crate::tui::CHROME_ROWS)
                    .max(1)
                    .to_string(),
            )
            .arg("--default-parser-col")
            .arg(cols.max(1).to_string());
    }
    if let Some(config) = &spec.config {
        command.arg("--config").arg(config);
    }
    for env_file in &spec.env_files {
        command.arg("--env-file").arg(env_file);
    }
    command
        .stdin(Stdio::null())
        .stdout(log.try_clone().context(SummonSnafu)?)
        .stderr(log)
        .process_group(0);
    let child = command.spawn().context(SummonSnafu)?;
    Ok(child)
}

/// The pre-flight's never-found stroke, split from the env for the pin
/// (the same split [`crate::config::server_env`] made): `config: None`
/// means the search found NOTHING — the caller's discovery ran it, and
/// the daemon's own boot re-runs the same search and lands on `slot` —
/// so an absent slot is a boot the must-read kills before any socket.
/// `Some` is the taught refusal; a found file never refuses here (its
/// faults ride [`crate::config::boot_pipeline`]), and a present slot
/// boots (it appeared between discovery and the summon — the daemon
/// wins).
fn virgin_refusal(config: Option<&Path>, slot: &Path) -> Option<ClientError> {
    match config {
        Some(_) => None,
        None if slot.exists() => None,
        None => Some(
            SummonUnseededSnafu {
                slot: slot.to_path_buf(),
            }
            .build(),
        ),
    }
}

/// THE VERSION CHECK — the ritual's verdict, matched or diverged. The
/// daemon's `/health` answer names itself; a client compares that
/// against its own `CARGO_PKG_VERSION`:
/// - matched: silent — every face stays quiet;
/// - diverged: the face — the daemon's version when it named one, UNKNOWN
///   when it didn't (the pre-check wire, or a body that never parsed).
///   Unknown IS divergence: the check catches exactly the pre-upgrade
///   daemon, in both directions.
///
/// Never a gate: every divergence is a warning face, the verb (or the
/// session) proceeds — `shutdown` is the one skip, the warning never
/// gating its own remedy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionVerdict {
    /// The daemon named this client's own version — the matched world.
    Matched,
    /// The daemon named a DIFFERENT version (the binary upgraded under
    /// a seated daemon).
    Diverged { daemon: String },
    /// The daemon named no version it — older than the check itself.
    Unknown,
}

pub fn version_verdict(own: &str, daemon: Option<&str>) -> VersionVerdict {
    match daemon {
        Some(version) if version == own => VersionVerdict::Matched,
        Some(version) => VersionVerdict::Diverged {
            daemon: version.to_owned(),
        },
        None => VersionVerdict::Unknown,
    }
}

/// The delay before retry `attempt` (0-based): exponential from
/// [`BACKOFF_BASE`], capped at [`BACKOFF_CAP`], scaled by `entropy`-derived
/// jitter in `[0.8, 1.2)`. Pure in `(attempt, entropy)` so tests pin the
/// schedule; the runtime feeds wall-clock nanos.
fn backoff(attempt: u32, entropy: u64) -> Duration {
    let exp = attempt.min(16);
    let base = BACKOFF_BASE.saturating_mul(1u32 << exp).min(BACKOFF_CAP);
    // xorshift for a cheap, dependency-free jitter source; the `| 1`
    // keeps the all-zero state from collapsing the sequence.
    let mut state = entropy | 1;
    state ^= state << 13;
    state ^= state >> 7;
    state ^= state << 17;
    let jitter = 0.8 + (state % 400) as f64 / 1000.0;
    Duration::from_secs_f64(base.as_secs_f64() * jitter)
}

/// Jitter entropy: wall-clock sub-second nanos — plenty for
/// de-synchronizing concurrent clients.
fn entropy() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|now| now.subsec_nanos() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::ClientError;
    use super::SummonSpec;
    use super::VersionVerdict;
    use super::backoff;
    use super::parse_health_version;
    use super::summon;
    use super::version_verdict;
    use super::virgin_refusal;
    use std::path::PathBuf;
    use std::time::Duration;

    #[test]
    fn the_schedule_grows_and_caps_with_jitter_inside_bounds() {
        let base = Duration::from_millis(50);
        let cap = Duration::from_millis(500);
        let mut previous = Duration::ZERO;
        for attempt in 0..12u32 {
            let delay = backoff(attempt, 0xC0FFEE);
            let unjittered = base.saturating_mul(1u32 << attempt.min(16)).min(cap);
            assert!(delay >= unjittered.mul_f64(0.8), "{attempt}: {delay:?}");
            assert!(delay < unjittered.mul_f64(1.2), "{attempt}: {delay:?}");
            // Monotone while the cap's jitter band is not yet reached.
            if previous < cap.mul_f64(0.8) {
                assert!(
                    delay > previous,
                    "{attempt}: {delay:?} not past {previous:?}"
                );
            }
            previous = delay;
        }
        // Deep attempts sit in the cap's jitter band forever.
        for attempt in [20u32, 30, 31] {
            let delay = backoff(attempt, 7);
            assert!(delay >= cap.mul_f64(0.8) && delay < cap.mul_f64(1.2));
        }
    }

    #[test]
    fn entropy_zero_still_jitters_the_xorshift_way() {
        // The all-zero state is degenerate for xorshift; the `| 1` seed
        // guard must keep the sequence alive.
        assert_ne!(backoff(0, 0), Duration::ZERO);
        assert_ne!(backoff(0, 0), backoff(1, 0));
    }

    /// The pre-flight's ordering proof: a broken catalog + an exe that
    /// does not exist — the error is the VERDICT (the catalog's words),
    /// never the spawn failure. If the exec came first, the missing
    /// binary would be the story; the verdict speaking means the judge
    /// ran before anything was exec'd (and `ensure_data_dir` after it —
    /// the summon leaves no artifacts on this path).
    #[test]
    fn the_pre_flight_refuses_a_broken_catalog_before_any_exec() {
        let dir = std::env::temp_dir().join(format!("necroproc-preflight-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let config = dir.join("broken.yaml");
        std::fs::write(
            &config,
            "processes:\n  - name: twice\n    cmd: /bin/true\n  - name: twice\n    cmd: /bin/true\n",
        )
        .expect("write the broken catalog");
        let spec = SummonSpec {
            exe: PathBuf::from("/nonexistent/necroproc-binary"),
            config: Some(config),
            env_files: Vec::new(),
        };
        let err = summon(&spec).expect_err("the verdict refuses the summon");
        let message = err.to_string();
        assert!(
            message.contains("is already defined in"),
            "the verdict, not the spawn failure: {message}"
        );
        assert!(
            !message.contains("could not start the daemon"),
            "the exec never happened: {message}"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The never-found verdict's DISPLAY law: the message names the
    /// exact slot (the path the boot must read), carries the seed (a
    /// complete minimal config, copy-pasteable), and points at the
    /// worked examples. The face a virgin machine's first verb speaks.
    #[test]
    fn the_unseeded_verdict_names_the_slot_teaches_the_seed_points_at_the_examples() {
        let slot = PathBuf::from("/home/mira/.config/necroproc/necroproc.yaml");
        let error = ClientError::SummonUnseeded {
            slot: slot.clone(),
            backtrace: snafu::Backtrace::capture(),
        };
        let message = error.to_string();
        assert!(
            message.contains(slot.to_str().expect("the slot is utf-8")),
            "the exact slot, named: {message}"
        );
        assert!(
            message.contains("processes: []"),
            "the seed, copy-pasteable: {message}"
        );
        assert!(
            message.contains("examples/necroproc.yaml")
                && message.contains("necroproc.schema.json"),
            "the worked examples, pointed at: {message}"
        );
    }

    /// The never-found stroke's LAW, all three directions: a found
    /// config never refuses here (its faults ride the boot pipeline's
    /// verdict); a present slot never refuses (it appeared between
    /// discovery and the summon — the daemon boots on it); only the
    /// genuinely-absent slot is the taught refusal.
    #[test]
    fn the_virgin_refusal_strikes_only_on_a_found_nothing_and_an_absent_slot() {
        let dir = std::env::temp_dir().join(format!("necroproc-virgin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let present = dir.join("present.yaml");
        std::fs::write(&present, "processes: []\n").expect("write the present slot");
        let absent = dir.join("absent").join("necroproc.yaml");

        // A found file: the boot pipeline is the judge, never this
        // stroke.
        assert!(
            virgin_refusal(Some(&present), &absent).is_none(),
            "a found config is not the virgin face"
        );
        // Nothing found, but the slot exists (it appeared between the
        // discovery and the summon): the daemon boots on it.
        assert!(
            virgin_refusal(None, &present).is_none(),
            "a present slot boots"
        );
        // Nothing found, the slot absent: the taught refusal.
        let refusal = virgin_refusal(None, &absent).expect("the virgin slot refuses");
        assert!(
            refusal
                .to_string()
                .contains(absent.to_str().expect("utf-8")),
            "the refusal names the slot: {refusal}"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The version check's COMPARISON law, all three directions: the
    /// matched world is silent (the faces' only quiet); a named,
    /// different version is divergence (the binary upgraded under a
    /// seated daemon); and UNKNOWN — no version named, the pre-check
    /// wire — is divergence TOO, the pre-upgrade daemon caught in both
    /// directions.
    #[test]
    fn the_version_verdict_matches_the_named_and_diverges_the_rest() {
        let own = env!("CARGO_PKG_VERSION");
        assert_eq!(
            version_verdict(own, Some(own)),
            VersionVerdict::Matched,
            "the matched world"
        );
        assert_eq!(
            version_verdict(own, Some("0.9.0")),
            VersionVerdict::Diverged {
                daemon: "0.9.0".to_owned()
            },
            "a named, different version"
        );
        assert_eq!(
            version_verdict(own, None),
            VersionVerdict::Unknown,
            "unknown IS divergence"
        );
    }

    /// The probe's PARSE law: the versioned body lands its version;
    /// the pre-check wire's status-only body reads UNKNOWN (the serde
    /// default, not an error); a body that never parses reads UNKNOWN
    /// too — the version is the liveness route's annotation, never its
    /// gate.
    #[test]
    fn the_health_parse_lands_the_version_and_defaults_the_silent_bodies() {
        assert_eq!(
            parse_health_version(br#"{"version":"1.2.3"}"#),
            Some("1.2.3".to_owned()),
            "the versioned body"
        );
        assert_eq!(
            parse_health_version(br#"{"status":"ok"}"#),
            None,
            "the pre-check wire's body"
        );
        assert_eq!(parse_health_version(b""), None, "no JSON at all");
        assert_eq!(parse_health_version(b"<html>"), None, "garbage");
    }
}
