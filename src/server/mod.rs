//! Axum server: router, REST handlers, SSE streams (docs/protocol.md has
//! the full surface). The read surface: `GET /processes`, the output dump,
//! both SSE streams. The write verbs — `POST /pin` (the
//! preset-selection verb), `POST /unpin`, `POST /processes/{name}/restart`
//! — with the frozen statuses (404 unknown names, 409 refused rites);
//! plus the daemon's own goodbye, `POST /shutdown` (unpin all →
//! cascade → exit).
//!
//! The two SSE invariants the whole design leans on:
//! - **No gaps**: a subscriber is attached BEFORE the snapshot renders, and
//!   chunks that raced the snapshot are dropped — they are already in it.
//!   Exact only because the pump holds the screen lock across
//!   feed+send, so a chunk is either wholly before the snapshot or wholly
//!   after.
//! - **Restarts are invisible to the stream**: the per-process broadcast
//!   channel and this stream outlive any attempt; the screen itself is
//!   never reset (spawn separators mark boundaries instead).

use std::collections::HashMap;
use std::convert::Infallible;
use std::num::NonZeroU16;
use std::pin::Pin;
use std::sync::Arc;
use std::task::Context;
use std::task::Poll;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;

use axum::Json;
use axum::Router;
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::response::sse::Event;
use axum::response::sse::KeepAlive;
use axum::response::sse::KeepAliveStream;
use axum::response::sse::Sse;
use axum::routing::get;
use axum::routing::post;
use futures_core::Stream;
use parking_lot::Mutex;
use serde_json::json;
use tokio::sync::OnceCell;
use tokio::sync::broadcast;
use tokio::sync::watch;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::wrappers::WatchStream;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;
use vt100::Screen;
use vt100::capture::BasicFormattedCaptureRange;
use vt100::capture::BasicFormattedCaptureState;

use crate::config::reload::ConfigLedger;
use crate::config::reload::PendingState;
use crate::daemon::config_watch;
use crate::entity::OutputChunk;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State as EntityState;
use crate::error::forest::ForestError;
use crate::error::forest::UnknownSnafu as ForestUnknownSnafu;
use crate::supervisor::GATE_TIMEOUT;
use crate::supervisor::Grimoire;
use crate::wire::ApiError;
use crate::wire::ApplyConfigResponse;
use crate::wire::DiscardConfigResponse;
use crate::wire::LifecycleEvent;
use crate::wire::PendingConfig;
use crate::wire::PendingConfigResponse;
use crate::wire::PinOutcome;
use crate::wire::PinRequest;
use crate::wire::PinResponse;
use crate::wire::ProcessSummary;
use crate::wire::ProcessesSnapshot;
use crate::wire::ResizeRequest;
use crate::wire::ResizeResponse;
use crate::wire::ResizeSeatGrant;
use crate::wire::RestartCrashedResponse;
use crate::wire::RestartResponse;
use crate::wire::ScreenGeometry;
use crate::wire::ShutdownResponse;
use crate::wire::UnpinRequest;
use crate::wire::UnpinResponse;
use crate::wire::sse;

/// The state every handler sees: the grimoire (catalog + lifecycle hub).
/// Grows with the supervisor without changing the router's shape.
pub type Shared = Arc<Grimoire>;

/// The config ledger, `Arc`-shared with every handler that speaks it.
pub type ConfigShared = Arc<ConfigLedger>;

/// The daemon's goodbye trigger — the `/shutdown` endpoint's other half.
/// The endpoint fires it (`true`) once the cascade has settled;
/// `daemon::serve` selects the receiver's change against ctrl-c and
/// re-marks the watch either way, so every SSE stream can watch the
/// SAME signal and end itself — without that, axum's graceful shutdown
/// waits forever on a body that never completes (a follower is exactly
/// such a body), and the daemon — and every client attached to it —
/// hangs until a manual kill.
pub type Farewell = watch::Sender<bool>;

/// The goodbye as the SSE streams see it: `true` = the daemon is going
/// down, end the body now.
pub type GoingDown = watch::Receiver<bool>;

/// The ONE shutdown path: `POST /shutdown` and the daemon's own ctrl-c
/// both arrive here, and whoever comes first runs the cascade while any
/// later arrival reuses its settle — two triggers, one path, no parallel
/// teardown. The routine is the endpoint's original cascade: release
/// every pin (the structural latches — the last release of each chain
/// fires Drop → kill → the prune cascade), then wait for the grimoire to
/// settle at rest. The stored count is the first (only) run's
/// released-pin total, so a second goodbye reports the same truth
/// without re-walking.
#[derive(Clone)]
pub struct Repose {
    once: Arc<OnceCell<usize>>,
}

impl Repose {
    /// An unarmed path — nothing has walked it yet.
    pub fn new() -> Self {
        Self {
            once: Arc::new(OnceCell::new()),
        }
    }

    /// Lay the crypt to rest — once. Returns the released-pin count of
    /// the run that actually walked; a concurrent or later caller waits
    /// on the same settle and reads the same truth. The FAREWELL is the
    /// caller's, never this routine's: the endpoint fires it into its
    /// reply, the daemon fires it into its exit — both only after this
    /// resolves, so the goodbye never outruns the kill ladders. The
    /// ritual's TAIL is the snapshot dump — after the grimoire rests
    /// (children reaped, screens quiet, captures final), before the
    /// farewell ends the streams and serve's epilogue unlinks the
    /// runtime files: both goodbye triggers walk this one path, so
    /// exactly one dump happens either way.
    pub async fn run(&self, grimoire: &Grimoire) -> usize {
        *self
            .once
            .get_or_init(|| async {
                let unpinned = lay_to_rest(grimoire).await;
                await_settled(grimoire).await;
                grimoire.dump_snapshots();
                unpinned
            })
            .await
    }
}

impl Default for Repose {
    fn default() -> Self {
        Self::new()
    }
}

/// The router's whole state: the grimoire, the goodbye trigger, the
/// streams' view of the goodbye — derived apart per handler — the
/// once-guarded shutdown path, and the resize seat. Each handler
/// declares the part it wants (`State<Shared>` for the surface,
/// `State<Farewell>` for the goodbye, `State<GoingDown>` for the SSE
/// bodies, `State<Repose>` for the shutdown) and keeps a single-type
/// signature. ([`FromRef`] impls below are hand-written: the derive
/// lives behind axum's `macros` feature, and four two-line impls don't
/// justify the feature.)
#[derive(Clone)]
pub struct ApiState {
    grimoire: Shared,
    config: ConfigShared,
    farewell: Farewell,
    going_down: GoingDown,
    repose: Repose,
    seat: ResizeSeat,
}

impl ApiState {
    /// The daemon's assembly: one watch channel as both halves — the
    /// senders fire the goodbye, the receivers end the streams. The
    /// shutdown path rises unarmed (nothing has walked it); the seat
    /// rises empty (no window holds it until one claims).
    pub fn new(
        grimoire: Shared,
        config: ConfigShared,
        farewell: Farewell,
        going_down: GoingDown,
        repose: Repose,
    ) -> Self {
        Self {
            grimoire,
            config,
            farewell,
            going_down,
            repose,
            seat: ResizeSeat::new(),
        }
    }
}

impl axum::extract::FromRef<ApiState> for Shared {
    fn from_ref(state: &ApiState) -> Self {
        state.grimoire.clone()
    }
}

impl axum::extract::FromRef<ApiState> for ConfigShared {
    fn from_ref(state: &ApiState) -> Self {
        state.config.clone()
    }
}

impl axum::extract::FromRef<ApiState> for Farewell {
    fn from_ref(state: &ApiState) -> Self {
        state.farewell.clone()
    }
}

impl axum::extract::FromRef<ApiState> for GoingDown {
    fn from_ref(state: &ApiState) -> Self {
        state.going_down.clone()
    }
}

impl axum::extract::FromRef<ApiState> for Repose {
    fn from_ref(state: &ApiState) -> Self {
        state.repose.clone()
    }
}

impl axum::extract::FromRef<ApiState> for ResizeSeat {
    fn from_ref(state: &ApiState) -> Self {
        state.seat.clone()
    }
}

/// The read-surface router plus the write verbs:
/// pin / unpin / restart and the daemon's own goodbye,
/// `POST /shutdown`.
pub fn router(state: ApiState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/processes", get(processes))
        .route("/screen", get(screen))
        .route("/processes/{name}/output", get(output))
        .route("/processes/{name}/restart", post(restart))
        .route("/processes/restart-crashed", post(restart_crashed))
        .route("/config/pending", get(config_pending))
        .route("/config/apply", post(config_apply))
        .route("/config/discard", post(config_discard))
        .route("/config/rescan", post(config_rescan))
        .route("/pin", post(pin))
        .route("/unpin", post(unpin))
        .route("/shutdown", post(shutdown_endpoint))
        .route("/sse/output/{name}", get(sse_output))
        .route("/sse/events", get(sse_events))
        .route("/sse/resize-seat", get(sse_resize_seat))
        .route("/resize", post(resize))
        .with_state(state)
}

/// `GET /health` — liveness probe; the auto-summon poll's target.
async fn health() -> Json<serde_json::Value> {
    Json(json!({ "status": "ok" }))
}

/// `GET /processes` — the JSON snapshot of EVERY configured process.
async fn processes(State(grimoire): State<Shared>) -> Json<ProcessesSnapshot> {
    let mut rows: Vec<ProcessSummary> = grimoire
        .metadata
        .read()
        .iter()
        .map(|(name, meta)| {
            let selection = meta.selection.borrow().clone();
            // What a pin WOULD run with: the selected instruction's, else
            // the default-pin preset's.
            let fallback = meta.default_pin();
            let relevant = match selection.as_ref() {
                Some(instruction) => instruction,
                None => &fallback,
            };
            let depends_on = relevant.depends_on.clone();
            let cwd = relevant.cwd.clone();
            // Live-attempt facts, gated on the living states (a
            // crashed attempt's stale pid/uptime are not reported;
            // a DEGRADED attempt is still a live attempt — its pid
            // and its uptime keep flowing, the degradation rides
            // the state, not a missing child).
            let handle = grimoire.handle(name).filter(|_| {
                matches!(
                    *meta.state.borrow(),
                    EntityState::Alive | EntityState::Degraded
                )
            });
            let pid = handle
                .as_ref()
                .map(|handle| handle.pid.load(std::sync::atomic::Ordering::Acquire))
                .filter(|pid| *pid > 0);
            let uptime_ms = pid.map(|_| {
                let spawned_at = handle
                    .as_ref()
                    .expect("pid implies handle")
                    .spawned_at_ms
                    .load(std::sync::atomic::Ordering::Acquire);
                crate::util::time::epoch_ms(jiff::Timestamp::now())
                    .unwrap_or(0)
                    .saturating_sub(spawned_at)
            });
            let (default_pin_preset, default_dep_preset) = meta.default_names();
            ProcessSummary {
                name: name.clone(),
                state: *meta.state.borrow(),
                health: *meta.health.borrow(),
                geometry: meta.geometry.borrow().clone(),
                pid,
                uptime_ms,
                restarts: meta
                    .attempts
                    .load(std::sync::atomic::Ordering::Relaxed)
                    .saturating_sub(1),
                last_death: *meta.last_death.lock(),
                pinned: grimoire.is_pinned(name),
                active_preset: selection.map(|instruction| instruction.preset),
                default_pin_preset,
                default_dep_preset,
                presets: meta.preset_names(),
                depends_on,
                cwd,
            }
        })
        .collect();
    rows.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
    Json(ProcessesSnapshot { processes: rows })
}

/// `GET /screen` — the stored geometry: unnamed, the layered
/// `[server]` truth every screen STARTS at (the boot default — the
/// TUI's boot log's vocabulary); named with `?process=`, THAT
/// process's own stored geometry (mixed geometries are representable —
/// each process's seat holder moves only its own). The TUI sizes its
/// client-side parsers from the summaries' per-process geometry, never
/// from config (the wire law: the daemon owns the numbers).
async fn screen(
    State(grimoire): State<Shared>,
    Query(query): Query<ScreenQuery>,
) -> Result<Json<ScreenGeometry>, ApiError> {
    match query.process {
        None => Ok(Json(grimoire.boot_geometry.clone())),
        Some(name) => {
            let meta = lookup(&grimoire, name.as_str())?;
            Ok(Json(meta.geometry.borrow().clone()))
        }
    }
}

/// `/screen`'s query: the optional process naming whose geometry to
/// read.
#[derive(Debug, serde::Deserialize)]
struct ScreenQuery {
    process: Option<ProcessName>,
}

/// `GET /processes/{name}/output` — the ANSI-colored dump of screen +
/// scrollback (powers `dump`).
async fn output(
    State(grimoire): State<Shared>,
    Path(name): Path<String>,
) -> Result<Response, ApiError> {
    let meta = lookup(&grimoire, &name)?;
    let text = screen_dump(meta.screen.lock().screen());
    Ok(([(CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response())
}

/// `GET /sse/output/{name}` — snapshot, then live PTY bytes, base64.
/// Immune to restarts: the channel is the metadata's, not the
/// attempt's. Ends when the daemon's goodbye fires — see
/// [`OutputSseStream::going_down`].
async fn sse_output(
    State(grimoire): State<Shared>,
    State(going_down): State<GoingDown>,
    Path(name): Path<String>,
) -> Result<Sse<KeepAliveStream<OutputSseStream>>, ApiError> {
    let meta = lookup(&grimoire, &name)?;
    let (rx, snapshot) = subscribe_and_snapshot(&meta);
    Ok(Sse::new(OutputSseStream {
        inner: BroadcastStream::new(rx),
        snapshot: Some(snapshot),
        going_down: WatchStream::new(going_down),
    })
    .keep_alive(KeepAlive::default()))
}

/// `GET /sse/events` — the daemon-wide lifecycle stream. Ends with
/// the daemon's goodbye, like every SSE body.
async fn sse_events(
    State(grimoire): State<Shared>,
    State(going_down): State<GoingDown>,
) -> Sse<KeepAliveStream<LifecycleSseStream>> {
    Sse::new(LifecycleSseStream {
        inner: BroadcastStream::new(grimoire.events.subscribe()),
        going_down: WatchStream::new(going_down),
    })
    .keep_alive(KeepAlive::default())
}

/// `GET /sse/resize-seat?process={name}` — the seat claim stream:
/// connecting IS acquiring, and the claim names its process — the
/// aimed process whose window truth the claim speaks for. Granted →
/// the stream stays open and its first event delivers
/// `granted {process, token}` — only the holder ever sees the token.
/// Seat held → an immediate 409 refusal naming BOTH processes (the
/// holder's and the claimant's — one window drives the geometry at a
/// time). Unknown process → the frozen 404 grammar. The stream's drop
/// — clean quit or crash — releases the seat and broadcasts
/// `resize-seat freed {process}` on `/sse/events`, where the next
/// window picks it up instantly (a lock queue of depth one, no
/// polling anywhere).
async fn sse_resize_seat(
    State(seat): State<ResizeSeat>,
    State(grimoire): State<Shared>,
    State(going_down): State<GoingDown>,
    Query(claim): Query<SeatClaimQuery>,
) -> Response {
    // The conversation names a real process — the frozen unknown-name
    // grammar; the seat exists to serve a process's geometry.
    if !grimoire.metadata.read().contains_key(&claim.process) {
        return Failure(
            ApiError::new(format!("no such process: {}", claim.process)),
            StatusCode::NOT_FOUND,
        )
        .into_response();
    }
    let Some(lease) = seat.claim(grimoire.clone(), claim.process.clone()) else {
        return Failure(
            ApiError::new(format!(
                "the resize seat for {} is held — one window drives its geometry at a time",
                claim.process
            )),
            StatusCode::CONFLICT,
        )
        .into_response();
    };
    let grant = ResizeSeatGrant {
        process: lease.process.clone(),
        token: lease.token.clone(),
    };
    let data = serde_json::to_string(&grant).expect("grant serialization cannot fail");
    // THE LEASE RIDES THE BODY: the response stream owns it, so the
    // seat holds exactly as long as the holder's connection does — its
    // drop (connection end, goodbye, crash) is the release. Handed to
    // the handler alone it would drop at `return`, and the seat would
    // never hold at all.
    Sse::new(ResizeSeatStream {
        _lease: lease,
        grant: Some(Ok(Event::default().event(sse::GRANTED_EVENT).data(data))),
        going_down: WatchStream::new(going_down),
    })
    .keep_alive(KeepAlive::default())
    .into_response()
}

/// The claim's query: every seat message names its process.
#[derive(Debug, serde::Deserialize)]
struct SeatClaimQuery {
    process: ProcessName,
}

/// `POST /resize` — the holder's window speaking its truth: the token
/// echo gates it against THE NAMED PROCESS's seat (wrong, missing, or
/// another process's grant → 409), the named process must exist (the
/// frozen 404 grammar), and the verb's whole body is one WRITE: the
/// named process's geometry watchable — the per-process apply task
/// does the rest at its leisure. `rows`/`cols` arrive CHILD-sized —
/// the client subtracts its own window chrome; the daemon stores what
/// it receives verbatim. The receipt names the process IFF its stored
/// geometry actually changed — an unchanged write (the focus switch
/// re-speaking a geometry the process already stands at) answers an
/// empty list.
async fn resize(
    State(grimoire): State<Shared>,
    State(seat): State<ResizeSeat>,
    Json(request): Json<ResizeRequest>,
) -> Result<Json<ResizeResponse>, Failure> {
    // Who are you talking about? The frozen unknown-name grammar
    // answers before any gate — an unknown process can never hold a
    // seat, so the token verdict would be meaningless noise.
    if !grimoire.metadata.read().contains_key(&request.process) {
        return Err(Failure(
            ApiError::new(format!("no such process: {}", request.process)),
            StatusCode::NOT_FOUND,
        ));
    }
    if !seat.holds(&request.process, &request.token) {
        return Err(Failure(
            ApiError::new("the resize token does not match the seat"),
            StatusCode::CONFLICT,
        ));
    }
    match (NonZeroU16::new(request.rows), NonZeroU16::new(request.cols)) {
        (Some(rows), Some(cols)) => {
            let changed = grimoire.resize_one(&request.process, rows, cols);
            Ok(Json(ResizeResponse {
                resized: if changed {
                    vec![request.process]
                } else {
                    Vec::new()
                },
            }))
        }
        _ => Err(Failure(
            ApiError::new("the resize needs at least one row and one column"),
            StatusCode::CONFLICT,
        )),
    }
}

/// The resize seat, per process: ONE window drives EACH process's
/// geometry at a time — the map grants exactly one holder PER process,
/// and two processes' holders coexist. The daemon remains the lock (a
/// physical file would go stale on a daemon crash and would have
/// clients reading facts from disk against the wire law). Every
/// conversation names its process: the map's key IS the claimed name.
#[derive(Clone)]
pub struct ResizeSeat {
    holders: Arc<Mutex<HashMap<ProcessName, String>>>,
}

impl Default for ResizeSeat {
    fn default() -> Self {
        Self::new()
    }
}

impl ResizeSeat {
    pub fn new() -> Self {
        Self {
            holders: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// The claim — the registry lock grants exactly one PER PROCESS:
    /// `Some(lease)` for the winner, `None` for whoever arrived while
    /// THAT process's seat was held (another process's holder is no
    /// obstacle — the seats coexist). The lease IS the holding: its
    /// drop releases (and broadcasts freed, naming the process).
    fn claim(&self, grimoire: Shared, process: ProcessName) -> Option<SeatLease> {
        let mut holders = self.holders.lock();
        if holders.contains_key(&process) {
            return None;
        }
        let token = new_seat_token();
        holders.insert(process.clone(), token.clone());
        Some(SeatLease {
            seat: self.clone(),
            token,
            process,
            grimoire,
        })
    }

    /// The token echo's verdict — `POST /resize`'s gate: the token must
    /// match THE NAMED PROCESS's seat. The grant for one process no
    /// longer authorizes another's resize.
    fn holds(&self, process: &ProcessName, token: &str) -> bool {
        self.holders
            .lock()
            .get(process)
            .is_some_and(|held| held == token)
    }

    /// The release — only the matching token lets THAT process's seat
    /// go, so a stale lease dropping after the seat changed hands is a
    /// no-op. The freed broadcast rides the lifecycle hub, naming the
    /// process whose lease died: its waiting claimants hear it and
    /// re-attempt at once (no other process's waiters wake).
    fn release(&self, token: &str, process: &ProcessName, grimoire: &Grimoire) {
        let mut holders = self.holders.lock();
        if holders.get(process).map(String::as_str) != Some(token) {
            return;
        }
        holders.remove(process);
        tracing::debug!(process = %process.as_str(), "the resize seat is free");
        let _ = grimoire.events.send(LifecycleEvent::ResizeSeatFreed {
            process: process.clone(),
        });
    }
}

/// The holding, as an owned value: the open `/sse/resize-seat` stream
/// keeps the lease; the connection's end (any kind) drops it.
struct SeatLease {
    seat: ResizeSeat,
    token: String,
    process: ProcessName,
    grimoire: Shared,
}

impl Drop for SeatLease {
    fn drop(&mut self) {
        self.seat
            .release(&self.token, &self.process, &self.grimoire);
    }
}

/// A seat token: boot-nanos, the daemon pid, and a claim counter.
/// Uniqueness is the requirement (the seat holds one); a local socket
/// has no unguessability requirement to answer.
fn new_seat_token() -> String {
    use std::sync::atomic::AtomicU64;
    use std::sync::atomic::Ordering::Relaxed;
    static CLAIMS: AtomicU64 = AtomicU64::new(0);
    let claims = CLAIMS.fetch_add(1, Relaxed);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|age| age.as_nanos())
        .unwrap_or_default();
    format!("seat-{}-{nanos}-{claims:x}", std::process::id())
}

/// The claim stream: the grant once, then the goodbye ride — the body
/// lives exactly as long as the holder's connection, and the lease it
/// carries dies with it.
struct ResizeSeatStream {
    /// The holding itself. Held, not read — its `Drop` IS the point.
    _lease: SeatLease,
    grant: Option<Result<Event, Infallible>>,
    going_down: WatchStream<bool>,
}

impl Stream for ResizeSeatStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            if let Some(grant) = this.grant.take() {
                return Poll::Ready(Some(grant));
            }
            match Pin::new(&mut this.going_down).poll_next(cx) {
                Poll::Ready(Some(true)) | Poll::Ready(None) => return Poll::Ready(None),
                // The watch's initial `false`: no goodbye yet — keep
                // riding (the next poll pends until the goodbye fires).
                Poll::Ready(Some(false)) => continue,
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

/// Shared lookup + 404 rendering for the `{name}` routes.
fn lookup(grimoire: &Grimoire, name: &str) -> Result<Arc<ProcessMetadata>, ApiError> {
    let name = ProcessName::new(name);
    grimoire
        .metadata(&name)
        .ok_or_else(|| ApiError::new(format!("no such process: {name}")))
}

/// Render `ApiError` on the wire: the status rides the response; the body
/// is the JSON the `rpc` layer decodes back into the struct. The read
/// surface's only error case is unknown-process (404); the write endpoints
/// carry their own [`Failure`] wrapper (409 for refused actions).
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (StatusCode::NOT_FOUND, Json(self)).into_response()
    }
}

/// The write endpoints' error: an [`ApiError`] body with the status the
/// supervisor action maps to ([`ForestError::status`]). Kept separate from
/// `ApiError`'s own `IntoResponse` so the read surface's 404 convention
/// stays undisturbed.
struct Failure(ApiError, StatusCode);

impl From<ForestError> for Failure {
    fn from(err: ForestError) -> Self {
        // The frozen convention: 404 for unknown names, 409 for every
        // refused or failed supervisor action. (The mapping lives here so
        // the supervisor layer stays free of HTTP types.)
        let status = match &err {
            ForestError::Unknown { .. } => StatusCode::NOT_FOUND,
            _ => StatusCode::CONFLICT,
        };
        Failure(ApiError::new(err.to_string()), status)
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.1, Json(self.0)).into_response()
    }
}

// ---- THE PROGRESS STREAM ----
// The control verbs' streamed face: the same routes under
// `Accept: text/event-stream` stream the walk's frames from one
// `tokio::sync::watch` per operation. The walk task owns the emitter and
// writes the terminal last; the stream body relays frames and ends on the
// terminal (or when the walk task — and its emitter — is gone). The plain
// JSON replies are byte-for-byte unchanged: the face is the client's
// choice, and the conclusion payload IS the reply DTO.

/// The streamed operation's failure fold: the node that actually failed
/// and the verdict verbatim — the terminal frame's payload.
struct BatchFailure {
    node: ProcessName,
    reason: String,
}

/// `ForestError` → the failure frame's node: the process the verdict is
/// ABOUT (a closure node's fall names that node, dep or not; a cycle
/// names the chain's first member). `NothingCrashed` carries no node —
/// the handler refuses it before any stream exists.
fn failure_node(err: &ForestError) -> Option<ProcessName> {
    match err {
        ForestError::Unknown { name, .. }
        | ForestError::UnknownPreset { name, .. }
        | ForestError::Gate { name, .. }
        | ForestError::GateTimeout { name, .. }
        | ForestError::NotSummoned { name, .. }
        | ForestError::NotPinned { name, .. }
        | ForestError::Spawn { name, .. } => Some(name.clone()),
        ForestError::MissingDep { node, .. } => Some(node.clone()),
        ForestError::Cycle { chain, .. } => chain.first().map(ProcessName::new),
        ForestError::NothingCrashed { .. } => None,
    }
}

/// The broadcast relay behind `POST`-with-`text/event-stream`: every
/// walk frame renders as one named `progress` event, in order; the
/// terminal frame is the last (`done` stops the poll — the emitter's
/// drop then just retires the body). A lagged catch-up error is the
/// subscriber falling the ring behind — skip it and take the next
/// frame (the walk's truth moves on).
struct ProgressSseStream {
    rx: BroadcastStream<crate::wire::WalkProgress>,
    done: bool,
}

impl Stream for ProgressSseStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            if self.done {
                return Poll::Ready(None);
            }
            match Pin::new(&mut self.rx).poll_next(cx) {
                Poll::Ready(Some(Ok(frame))) => {
                    let data = serde_json::to_string(&frame).expect("a wire DTO always serializes");
                    if frame.is_terminal() {
                        self.done = true;
                    }
                    return Poll::Ready(Some(Ok(Event::default()
                        .event(crate::wire::sse::PROGRESS_EVENT)
                        .data(data))));
                }
                // The subscriber fell the ring behind — the walk's
                // truth moved on; take the next frame.
                Poll::Ready(Some(Err(BroadcastStreamRecvError::Lagged(_)))) => continue,
                // The walk task (and its emitter) is gone without a
                // terminal — a walk cannot do that, but a dead body is
                // better than a hanging one.
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

/// The face choice: the streamed face is an explicit client statement —
/// the Accept header naming `text/event-stream`. Anything else (a bare
/// POST, `*/*`, a browser's default) keeps today's JSON reply.
fn wants_stream(headers: &axum::http::HeaderMap) -> bool {
    headers
        .get(axum::http::header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|accept| {
            accept
                .split(',')
                .any(|part| part.trim().starts_with("text/event-stream"))
        })
}

/// The streamed face's response: the keep-alive body over the relay.
fn progress_response(rx: tokio::sync::broadcast::Receiver<crate::wire::WalkProgress>) -> Response {
    Sse::new(ProgressSseStream {
        rx: BroadcastStream::new(rx),
        done: false,
    })
    .keep_alive(KeepAlive::default())
    .into_response()
}

/// `GET /config/pending` — the pending state's three faces: `none`,
/// `pending {digest}`, or `error {message}` (the loader's verdict
/// verbatim). For pollers and reconnectors; stream clients learn
/// changes from the `ConfigChanged` lifecycle event.
async fn config_pending(State(config): State<ConfigShared>) -> Json<PendingConfigResponse> {
    Json(pending_body(&config))
}

/// The pending state's reply shape — the pending GET's and the rescan's
/// shared face builder.
fn pending_body(config: &ConfigLedger) -> PendingConfigResponse {
    PendingConfigResponse {
        pending: match config.state() {
            PendingState::None => PendingConfig::None,
            PendingState::Pending { digest } => PendingConfig::Pending { digest },
            PendingState::Error { message } => PendingConfig::Error { message },
        },
    }
}

/// `POST /config/rescan` — the watcher's stroke ON DEMAND: read the file → the ledger's observe (the no-op gate, the
/// broken-file verdict, the unreadable verdict — every law a settled
/// edit obeys) → the lifecycle announcement. The watcher's own body,
/// minus the debounce; the reply is the POST-scan pending state, the
/// same three faces the pending GET speaks. THE ACCIDENTAL-DISCARD
/// RESCUE: the discard never moves the no-op gate's baseline (only
/// the apply does), so re-observing the same bytes RE-DERIVES the
/// pending — while a re-observe of what the daemon respects is
/// silent (`none` = in sync, nothing announced).
async fn config_rescan(
    State(grimoire): State<Shared>,
    State(config): State<ConfigShared>,
) -> Json<PendingConfigResponse> {
    config_watch::announce(&config, &grimoire.events);
    Json(pending_body(&config))
}

/// `POST /config/apply` — THE acknowledge: the pending change swaps
/// into CURRENT and the DIFF runs over the catalog: removals
/// RELEASED surgically, additions
/// INSTALLED fresh-Idle, execution changes in selected-and-running
/// presets restarted IN-PLACE under the `config-apply` voice,
/// continuous watches turning over instead of restarting, the
/// sync-only family swapping
/// silently). The response AND a `ConfigApplied` lifecycle event
/// carry the same diff DTO — every client re-targets from it.
/// `[server]` cannot hot-reload (the socket cannot move mid-flight) —
/// the change is warned and stored wholesale. 409: nothing pending,
/// or a pending ERROR (nothing appliable — the discard is the error's
/// escape, the next edit supersedes it).
async fn config_apply(
    State(grimoire): State<Shared>,
    State(config): State<ConfigShared>,
) -> Result<Json<ApplyConfigResponse>, Failure> {
    let Some((resolved, server, digest)) = config.take_appliable() else {
        let why = match config.state() {
            PendingState::Error { .. } => {
                "the pending config change is invalid — nothing to apply;                  discard it or edit the file"
            }
            _ => "no pending config change",
        };
        return Err(Failure(ApiError::new(why), StatusCode::CONFLICT));
    };
    if config.server() != server {
        tracing::warn!(
            "[server] changed in the applied config — server settings do not              hot-reload (the socket cannot move mid-flight); the change takes              effect at the next daemon restart"
        );
    }
    let diff = grimoire.apply_diff(&resolved, GATE_TIMEOUT);
    config.store_applied(server, digest.clone());
    // THE DIFF SPEAKS: the event reaches every client that did not
    // initiate the apply — the TUI re-targets (subscriptions drop for
    // released names, warm for added ones), a CLI `tail` on a released
    // name meets its stream's end.
    let _ = grimoire
        .events
        .send(LifecycleEvent::ConfigApplied { diff: diff.clone() });
    tracing::info!(
        digest = %digest,
        released = diff.released.len(),
        restarted = diff.restarted.len(),
        added = diff.added.len(),
        "config applied — the diff ran"
    );
    Ok(Json(ApplyConfigResponse { digest, diff }))
}

/// `POST /config/discard` — throw the pending change away; the FILE
/// ON DISK STAYS AS THE USER WROTE IT and the daemon simply keeps
/// respecting the old config. Takes an appliable or a broken-file
/// pending alike (the discard is the error's escape). 409: nothing
/// pending.
async fn config_discard(
    State(grimoire): State<Shared>,
    State(config): State<ConfigShared>,
) -> Result<Json<DiscardConfigResponse>, Failure> {
    let Some(taken) = config.take_any() else {
        return Err(Failure(
            ApiError::new("no pending config change"),
            StatusCode::CONFLICT,
        ));
    };
    let digest = match taken {
        crate::config::reload::Taken::New { digest, .. } => digest,
        crate::config::reload::Taken::Error { digest, .. } => digest,
    };
    tracing::info!(
        digest = %digest,
        "the pending config change was discarded — the daemon keeps          respecting the old config; the file on disk is untouched"
    );
    // THE DISCARD SPEAKS: every window hears it — the config gate
    // lifts, the pending note retires (nothing is left to choose).
    // The apply's twin: a rival's `d` is a world fact, not a private
    // one.
    let _ = grimoire.events.send(LifecycleEvent::ConfigDiscarded {
        digest: digest.clone(),
    });
    Ok(Json(DiscardConfigResponse {}))
}

/// The pin walk, shared verbatim by both faces: pre-validate every name
/// (a typo fails the whole request before anything applies), then pin in
/// request order, fail fast. The emitter (`Some` on the streamed face)
/// hears each walk's stages; the conclusion is the caller's (the JSON
/// face replies, the streamed task writes the terminal frame).
async fn run_pin(
    grimoire: &std::sync::Arc<Grimoire>,
    names: Vec<ProcessName>,
    preset: Option<crate::entity::PresetName>,
    progress: Option<&crate::supervisor::progress::Emitter>,
) -> Result<PinResponse, ForestError> {
    let mut pinned = Vec::new();
    for name in names {
        let preset = grimoire
            .pin(&name, preset.as_ref(), GATE_TIMEOUT, progress)
            .await?;
        pinned.push(PinOutcome { name, preset });
    }
    Ok(PinResponse { pinned })
}

/// `POST /pin` — THE preset-selection verb: pin each named process
/// and auto-start its transitive closure. Names are validated before the
/// first mutation, then processed in request order and fail fast: a
/// refused name aborts the rest (earlier names stay pinned — closures are
/// independent).
///
/// TWO FACES: the plain POST holds and replies the JSON; `Accept:
/// text/event-stream` streams the walk instead — `validated` names the
/// request's targets, the stages land as the walk passes them, and the
/// terminal frame carries the same reply (or the failure that refused a
/// name mid-loop). The walk runs in its own task either way: a client
/// dying mid-walk never interrupts the daemon.
async fn pin(
    State(grimoire): State<Shared>,
    headers: axum::http::HeaderMap,
    Json(request): Json<PinRequest>,
) -> Response {
    // Pre-validate every name before touching the first pin, so a typo
    // fails the whole request instead of half-applying it — on both
    // faces (nothing has streamed yet, so the plain HTTP error stands).
    for name in &request.names {
        if grimoire.metadata(name).is_none() {
            return Failure::from(ForestUnknownSnafu { name: name.clone() }.build())
                .into_response();
        }
    }
    if wants_stream(&headers) {
        let (emitter, rx) = crate::supervisor::progress::Emitter::channel();
        let task_grimoire = Arc::clone(&grimoire);
        let names = request.names.clone();
        let preset = request.preset.clone();
        tokio::spawn(async move {
            // The validated frame names the operation's
            // directly-affected set — the processes the verb itself
            // targets.
            emitter.validated(names.clone());
            match run_pin(&task_grimoire, names, preset, Some(&emitter)).await {
                Ok(reply) => emitter.success(crate::wire::WalkReceipt::Pin(reply)),
                Err(err) => {
                    let node = failure_node(&err).unwrap_or_else(|| ProcessName::new(""));
                    emitter.failure(node, err.to_string());
                }
            }
        });
        progress_response(rx)
    } else {
        match run_pin(&grimoire, request.names, request.preset, None).await {
            Ok(reply) => Json(reply).into_response(),
            Err(err) => Failure::from(err).into_response(),
        }
    }
}

/// `POST /unpin` — release each named process's pin (the unpin latch: the
/// process stops only when nothing else holds it).
async fn unpin(
    State(grimoire): State<Shared>,
    Json(request): Json<UnpinRequest>,
) -> Result<Json<UnpinResponse>, Failure> {
    let mut unpinned = Vec::new();
    for name in request.names {
        // The reply lands at rest: the kill ladder walked to its end,
        // the child reaped (the unpin latch keeps a co-held node alive —
        // no mark, no wait).
        grimoire.unpin(&name).await?;
        unpinned.push(name);
    }
    Ok(Json(UnpinResponse { unpinned }))
}

/// `POST /processes/{name}/restart` — the corrective rite: revive a
/// `Crashed` process or bounce an `Alive` one, in place. TWO FACES: the
/// plain POST holds for the rite and replies the attempt number; the
/// streamed face names the affected cast at `validated` (the target,
/// plus for a `deps-failed` hold the closure its cascade will flip),
/// then follows the walk to its terminal — the rite's kill,
/// postmortem, pre-spawn, spawn; a hold's cascade via the settle watch
/// (the emitter riding the flip through the grimoire's slot), the
/// landed state the verdict. An unknown name refuses as plain 404 on
/// both faces (nothing streamed yet); every other refusal rides the
/// face the client chose.
async fn restart(
    State(grimoire): State<Shared>,
    headers: axum::http::HeaderMap,
    Path(name): Path<String>,
) -> Response {
    let name = ProcessName::new(name);
    if grimoire.metadata(&name).is_none() {
        return Failure::from(ForestUnknownSnafu { name: name.clone() }.build()).into_response();
    }
    if wants_stream(&headers) {
        let (emitter, rx) = crate::supervisor::progress::Emitter::channel();
        let task_grimoire = Arc::clone(&grimoire);
        let target = name.clone();
        // THE CAST, at the pre-flip truth: exactly the set the walk
        // will put to work — a crashed rite's cast is one, a hold's
        // names the deps its cascade will flip.
        let cast = grimoire.retry_closure(&target);
        tokio::spawn(async move {
            emitter.validated(cast);
            match task_grimoire
                .restart(&target, GATE_TIMEOUT, Some(&emitter))
                .await
            {
                Ok(crate::supervisor::grimoire::RestartOutcome::Rite(attempt)) => {
                    emitter.success(crate::wire::WalkReceipt::Restart(RestartResponse {
                        name: target,
                        attempt,
                    }))
                }
                Ok(crate::supervisor::grimoire::RestartOutcome::Commanded(attempt)) => {
                    // THE FLIP: the cascade runs detached in the hold's
                    // own watchdog — the settle watch rides it to the
                    // verdict, the landed state shaping the terminal.
                    match settle_hold(&task_grimoire, &target).await {
                        Ok(()) => {
                            emitter.success(crate::wire::WalkReceipt::Restart(RestartResponse {
                                name: target,
                                attempt,
                            }))
                        }
                        Err(reason) => emitter.failure(target, reason),
                    }
                }
                Err(err) => {
                    let node = failure_node(&err).unwrap_or_else(|| ProcessName::new(""));
                    emitter.failure(node, err.to_string());
                }
            }
        });
        progress_response(rx)
    } else {
        match grimoire.restart(&name, GATE_TIMEOUT, None).await {
            Ok(outcome) => Json(crate::wire::RestartResponse {
                name,
                attempt: outcome.attempt(),
            })
            .into_response(),
            Err(err) => Failure::from(err).into_response(),
        }
    }
}

/// `POST /processes/restart-crashed` — the batch rite: every
/// `Crashed` process claimed in ONE sweep, each rite kicked as its own
/// walk. The plain reply is the receipt, not the outcome — the walks
/// speak their own death banners and lifecycle events as they land.
/// Zero corpses refuses (409): the TUI's footer note speaks it, and the
/// picker's carousel feeds on the refusal.
///
/// The streamed face follows the walks: the sweep claims synchronously
/// (the refusal is a plain 409 on both faces), then the tracked walk
/// task reports `validated` (the kicked set), the stages as the corpse
/// rites and hold cascades pass them, and the terminal — the receipt
/// when every walk lands, the first failure's node otherwise.
async fn restart_crashed(
    State(grimoire): State<Shared>,
    headers: axum::http::HeaderMap,
) -> Response {
    // The refusal surface is a DRY sweep: zero candidates refuses
    // BEFORE the face split, so both faces speak the same plain 409 —
    // and the streamed face's `validated` can lead its dialog (the
    // claims flip inside the streamed task, with the hold seats down
    // first: the waking drive consumes the slot on the notify).
    if grimoire.restart_crashed_candidates().is_empty() {
        return Failure::from(crate::error::forest::NothingCrashedSnafu.build()).into_response();
    }
    if wants_stream(&headers) {
        let (emitter, rx) = crate::supervisor::progress::Emitter::channel();
        let task_grimoire = Arc::clone(&grimoire);
        let candidates = grimoire.restart_crashed_candidates();
        tokio::spawn(async move {
            // THE CAST, at the pre-flip truth: the dialog leads with the
            // affected set — the claims (and their flips) follow.
            emitter.validated(candidates.clone());
            let claims = match task_grimoire.restart_crashed_claims(Some(&emitter)) {
                Ok(claims) => claims,
                Err(err) => {
                    let node = failure_node(&err).unwrap_or_else(|| ProcessName::new(""));
                    emitter.failure(node, err.to_string());
                    return;
                }
            };
            run_batch_streamed(task_grimoire, claims, emitter).await;
        });
        progress_response(rx)
    } else {
        // The plain face's law stands: the walks kick detached, the
        // receipt answers immediately.
        let claims = match grimoire.restart_crashed_claims(None) {
            Ok(claims) => claims,
            Err(err) => return Failure::from(err).into_response(),
        };
        for corpse in claims.corpses {
            let walk_grimoire = Arc::clone(&grimoire);
            let rite = corpse.rite;
            let name = rite.handle.name.clone();
            tokio::spawn(async move {
                if let Err(err) = walk_grimoire.claimed_rite(rite, GATE_TIMEOUT, None).await {
                    tracing::warn!(name = %name.as_str(), error = %err, "the batch walk failed");
                }
            });
        }
        Json(RestartCrashedResponse {
            kicked: claims.kicked,
        })
        .into_response()
    }
}

/// The streamed batch operation: the sweep's claimed walks, tracked to
/// their conclusion. The corpse rites run as their own tasks (the walks
/// proceed independently — a first failure ends the stream, never the
/// walks); the flipped holds settle on their state watches (their
/// cascades run in the holds' own watchdogs, the emitter riding the
/// command through the grimoire's slot). The terminal is the receipt
/// when every walk lands — or the first failure's node.
async fn run_batch_streamed(
    grimoire: Shared,
    claims: crate::supervisor::grimoire::BatchClaims,
    emitter: crate::supervisor::progress::Emitter,
) {
    // The holds' emitters rode their flip (seated before the claim —
    // the waking drive consumes the slot on the notify); the dialog's
    // `validated` already led the stream.
    for hold in &claims.holds {
        grimoire.install_progress(hold, emitter.clone());
    }
    let mut failed: Option<BatchFailure> = None;
    // The corpse rites, tracked: a first failure wins the terminal, the
    // remaining tasks keep walking (detached — the daemon's law).
    let mut rites = tokio::task::JoinSet::new();
    for corpse in claims.corpses {
        let walk_grimoire = Arc::clone(&grimoire);
        let walk_emitter = emitter.clone();
        rites.spawn(async move {
            walk_grimoire
                .claimed_rite(corpse.rite, GATE_TIMEOUT, Some(&walk_emitter))
                .await
                .map(|_| ())
        });
    }
    while let Some(settled) = rites.join_next().await {
        match settled {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                failed = Some(BatchFailure {
                    node: failure_node(&err).unwrap_or_else(|| ProcessName::new("")),
                    reason: err.to_string(),
                });
                break;
            }
            Err(join_error) => {
                // A rite task panicked — the walk's own war is warned by
                // the runtime; the batch names the walk that vanished.
                failed = Some(BatchFailure {
                    node: ProcessName::new(""),
                    reason: format!("a batch walk task failed: {join_error}"),
                });
                break;
            }
        }
    }
    // The holds settle: the cascade is bounded by the gate window —
    // the settle watch rides it with slack. A first failure wins.
    if failed.is_none() {
        for hold in claims.holds {
            match settle_hold(&grimoire, &hold).await {
                Ok(()) => {}
                Err(reason) => {
                    failed = Some(BatchFailure { node: hold, reason });
                    break;
                }
            }
        }
    }
    match failed {
        Some(failure) => emitter.failure(failure.node, failure.reason),
        None => emitter.success(crate::wire::WalkReceipt::RestartCrashed(
            RestartCrashedResponse {
                kicked: claims.kicked,
            },
        )),
    }
}

/// One flipped hold's settle watch: the cascade (flip unsatisfied deps,
/// gate, raise) is bounded by the gate window — the watch rides the
/// hold's state with slack for the raise. The landed state IS the
/// outcome: alive stands, a corpse or a returned hold is the failure's
/// verdict.
async fn settle_hold(grimoire: &Grimoire, name: &ProcessName) -> Result<(), String> {
    let Some(meta) = grimoire.metadata(name) else {
        return Err("the hold vanished mid-retry".to_owned());
    };
    let mut rx = meta.state.subscribe();
    // The cascade's own gate window plus slack for the raise and the
    // watchdog's poll beat.
    let deadline = Instant::now() + GATE_TIMEOUT + Duration::from_secs(10);
    loop {
        let state = *rx.borrow_and_update();
        // The walk's transients (`Rising` mid-raise, `Summoning`
        // mid-claim) are the retry STILL WORKING — only a settled
        // state concludes the wait.
        if matches!(
            state,
            EntityState::RetryingDeps | EntityState::Summoning | EntityState::Rising
        ) {
            if Instant::now() >= deadline {
                return Err("the retry cascade did not settle in time".to_owned());
            }
            let _ = tokio::time::timeout(Duration::from_millis(200), rx.changed()).await;
            continue;
        }
        return match state {
            EntityState::Alive | EntityState::Degraded => Ok(()),
            EntityState::DepsFailed => {
                Err("the retry's gate refused — the hold stands (deps-failed)".to_owned())
            }
            other => Err(format!(
                "the retry landed {} — the corpse stands, still retryable",
                state_word(&other)
            )),
        };
    }
}

/// A state's wire word (the snake_case face the summary speaks) — for
/// the batch failure's verdict lines.
fn state_word(state: &EntityState) -> String {
    serde_json::to_string(state)
        .ok()
        .map(|quoted| quoted.trim_matches('"').to_owned())
        .unwrap_or_else(|| format!("{state:?}"))
}

/// `POST /shutdown` — lay the whole crypt to rest through the
/// once-guarded [`Repose`] path (release every pin → kill → the prune
/// cascade, wait for the grimoire to settle) — the SAME path the
/// daemon's own ctrl-c walks, whoever arrives first, no parallel
/// teardown — then fire the daemon's [`Farewell`]. The reply leaves
/// only after the children are actually dead and reaped, so the
/// client's finish line is true the moment it prints. Unpinning every
/// root with nothing running is a valid goodbye — the count is simply 0.
async fn shutdown_endpoint(
    State(grimoire): State<Shared>,
    State(farewell): State<Farewell>,
    State(repose): State<Repose>,
) -> Json<ShutdownResponse> {
    let unpinned = repose.run(&grimoire).await;
    // The goodbye: every SSE body ends itself on this watch (a body that
    // never completes would hold the graceful shutdown open forever).
    let _ = farewell.send(true);
    Json(ShutdownResponse { unpinned })
}

/// Lay the running horde to rest. Only LIVE nodes flip their `dying`
/// mark — the watchdogs (whose lifetime is their handles') walk the
/// ladders, the banners, the walks, and the cascades. `Idle` nodes
/// never lived: no handle, no watchdog, already at rest — a `dying`
/// mark on one would sit unconsumed and hold the settle open. Corpses
/// (`crashed`/`deps-failed`, seat alive under their pin) get the clean
/// banish. `await_settled` waits for the rest. The pin entries leave
/// (bookkeeping; the marks already command every death), and the
/// reply counts them.
async fn lay_to_rest(grimoire: &Grimoire) -> usize {
    let all: Vec<ProcessName> = grimoire.metadata.read().keys().cloned().collect();
    for name in &all {
        if let Some(meta) = grimoire.metadata(name) {
            meta.state.send_if_modified(|state| {
                if matches!(
                    state,
                    crate::entity::State::Idle
                        | crate::entity::State::Dying
                        | crate::entity::State::Banished
                ) {
                    false
                } else {
                    *state = crate::entity::State::Dying;
                    true
                }
            });
        }
    }
    let unpinned = grimoire.pins.read().len();
    grimoire.pins.write().clear();
    unpinned
}

/// The cascade's settle window. Kill ladders run in watcher threads
/// (signals → `stop_timeout` grace → SIGKILL → reap), one rung per
/// cascade link — [`GATE_TIMEOUT`] is the established generous bound for
/// a full rite. The deadline is a safety valve, not a policy: the daemon
/// is committed to exiting either way, and a child that outlives even
/// this is wedged past SIGKILL's reach.
const REPOSE: Duration = Duration::from_secs(30);
const REPOSE_POLL: Duration = Duration::from_millis(100);

/// Poll [`Grimoire::at_rest`] until the cascade has settled. Async sleep
/// — this runs on a serve-loop worker, never a blocking hold.
async fn await_settled(grimoire: &Grimoire) {
    let deadline = Instant::now() + REPOSE;
    while !grimoire.at_rest() {
        if Instant::now() >= deadline {
            tracing::warn!("the shutdown cascade did not settle in 30s; exiting anyway");
            return;
        }
        tokio::time::sleep(REPOSE_POLL).await;
    }
}

/// The whole-screen dump: scrollback + viewport in ONE replay-safe
/// byte stream. vt100's "basic formatted" capture with the `Full` range
/// emits SGR runs and newlines only — no clears, no absolute cursor moves
/// — so a client parser replays it like ordinary program output: history
/// lands in the client's scrollback, the viewport ends up live. A
/// trailing cursor-position restores exactly where the daemon's parser
/// sits, so the live byte stream that follows continues seamlessly.
/// (This replaced `contents_formatted`, whose leading home + clear-below
/// would erase the just-replayed history in the client — a
/// viewport-only seed besides.)
///
/// vt100 joins rows with a BARE LF — faithful only into a terminal with
/// output processing, where ONLCR turns it into CRLF. A vt100 parser
/// (the TUI's client side) honors LF as linefeed WITHOUT
/// carriage return, so every row after the first stairs right by its
/// predecessor's width — the mangled resume render. The separators are
/// rewritten to CRLF, which replays correctly into BOTH: parsers honor
/// the CR, and a processing terminal turns `\r\n` into `\r\r\n`
/// (visually identical). The rewrite is byte-exact by construction:
/// cell contents are single graphemes and SGR/CSI escapes never carry a
/// raw `0x0A`, so every LF in the capture is a row separator. Wrapped
/// (soft-continued) rows emit no separator at all — their continuation
/// must flow on the same line, and none is invented here.
///
/// The cursor restore is RELATIVE to where the capture leaves the
/// consumer — and the capture leaves it somewhere exact: each row's
/// separator walks the cursor into that row's line, empty rows
/// included, so the capture always ends on the VIEWPORT'S BOTTOM ROW
/// (column 0 if that row is empty, else its trimmed end; the CHA below
/// fixes the column either way). From that anchor, `bottom - cursor_row`
/// CUUs plus one CHA seat the daemon's exact cursor in ANY consumer:
/// an equal-geometry parser (the TUI's replay) AND a real terminal
/// (`tail --history`, `dump`, `attach`), whose height and scroll
/// offset are the consumer's own business. The previous ABSOLUTE
/// `ESC r;c H` addressed a row counted from the SCREEN TOP — correct
/// only for the parser — so a terminal taller than the viewport (or
/// scrolled past the dump's start) saw the cursor jump UP into the
/// printed block, and live bytes began REPLACING history lines
/// instead of appending after them (the tail --history report).
/// `pub(crate)`: the settle ritual's snapshot dump (the grimoire's
/// `dump_snapshots`) captures the same replay-safe stream — the file
/// is the screen's truth, byte-for-byte what a `dump` client sees.
pub(crate) fn screen_dump(screen: &Screen) -> String {
    let mut out = String::new();
    let mut state = BasicFormattedCaptureState::new();
    screen
        .write_contents_formatted_basic(&mut out, BasicFormattedCaptureRange::Full(&mut state))
        .expect("a String writer never fails");
    let mut dump = out.replace('\n', "\r\n");
    let (row, col) = screen.cursor_position();
    let bottom = screen.size().0.get() - 1;
    if row < bottom {
        dump.push_str(&format!("\x1b[{}A", bottom - row));
    }
    dump.push_str(&format!("\x1b[{}G", col + 1));
    dump
}

/// The no-gaps subscription, extracted so its ordering is directly
/// testable: take the screen lock (a feeding pump blocks), subscribe,
/// render the whole-content seed, drain the buffer — every buffered chunk
/// was broadcast before the snapshot rendered (its bytes are already in
/// it), so dropping it cannot lose data. Requires the pump's
/// one-acquisition contract: feed+send under a single lock hold.
fn subscribe_and_snapshot(meta: &ProcessMetadata) -> (broadcast::Receiver<OutputChunk>, String) {
    let screen = meta.screen.lock();
    let mut rx = meta.output_tx.subscribe();
    let snapshot = screen_dump(screen.screen());
    while rx.try_recv().is_ok() {}
    (rx, snapshot)
}

/// SSE stream for one process's output: the snapshot event first, then
/// live broadcast chunks. Never terminates while the daemon lives — a
/// closed sender cannot happen (the channel lives in the metadata, which
/// outlives every attempt). On the daemon's goodbye it ends ITSELF: a
/// body that never completes would hold axum's graceful shutdown open
/// forever, hanging the daemon and every attached client.
pub struct OutputSseStream {
    inner: BroadcastStream<OutputChunk>,
    /// `Some` until the first poll yields it (snapshot-before-subscribe,
    /// rendered under the lock by [`subscribe_and_snapshot`]).
    snapshot: Option<String>,
    /// The goodbye watch: `true` ends the body (clean EOF for the
    /// client — its `StreamEnded` path reports the dark).
    going_down: WatchStream<bool>,
}

impl Stream for OutputSseStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if let Some(snapshot) = this.snapshot.take() {
            let data = sse::encode_snapshot(&snapshot);
            return Poll::Ready(Some(Ok(Event::default()
                .event(sse::SNAPSHOT_EVENT)
                .data(data))));
        }
        loop {
            // The goodbye outranks the broadcast: poll it first, so a
            // shutdown never dribbles trailing frames into a dying
            // connection — the body ends, the connection completes, and
            // the daemon's exit is unblocked.
            match Pin::new(&mut this.going_down).poll_next(cx) {
                Poll::Ready(Some(true)) => return Poll::Ready(None),
                Poll::Ready(Some(false)) => {} // the watch's initial value
                Poll::Ready(None) => return Poll::Ready(None), // senders gone: down
                Poll::Pending => {}
            }
            match Pin::new(&mut this.inner).poll_next(cx) {
                Poll::Ready(Some(Ok(chunk))) => {
                    let data = sse::encode_output(&chunk);
                    return Poll::Ready(Some(Ok(Event::default()
                        .event(sse::OUTPUT_EVENT)
                        .data(data))));
                }
                // Slow client: keep streaming; its resync path is a fresh
                // snapshot via reconnect — the daemon stays bounded.
                Poll::Ready(Some(Err(BroadcastStreamRecvError::Lagged(missed)))) => {
                    tracing::warn!(missed, "output subscriber lagged; client should resync");
                    continue;
                }
                // The channel dies only with the daemon itself.
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

/// SSE stream over the daemon-wide lifecycle hub. Ends on the goodbye,
/// like every SSE body.
pub struct LifecycleSseStream {
    inner: BroadcastStream<LifecycleEvent>,
    /// See [`OutputSseStream::going_down`].
    going_down: WatchStream<bool>,
}

impl Stream for LifecycleSseStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            match Pin::new(&mut this.going_down).poll_next(cx) {
                Poll::Ready(Some(true)) => return Poll::Ready(None),
                Poll::Ready(Some(false)) => {}
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => {}
            }
            match Pin::new(&mut this.inner).poll_next(cx) {
                Poll::Ready(Some(Ok(event))) => {
                    let data = serde_json::to_string(&event)
                        .expect("lifecycle event serialization cannot fail");
                    return Poll::Ready(Some(Ok(Event::default()
                        .event(sse::LIFECYCLE_EVENT)
                        .data(data))));
                }
                // Missed lifecycle events: the client re-syncs from
                // `GET /processes`; the stream keeps going.
                Poll::Ready(Some(Err(BroadcastStreamRecvError::Lagged(missed)))) => {
                    tracing::warn!(
                        missed,
                        "lifecycle subscriber lagged; client should re-fetch /processes"
                    );
                    continue;
                }
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use parking_lot::Mutex;
    use parking_lot::RwLock;
    use std::num::NonZeroU16;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::io::AsyncReadExt;
    use tokio::io::AsyncWriteExt;
    use tokio::net::UnixStream;
    use tokio::sync::broadcast;
    use tokio::sync::watch;

    use super::screen_dump;
    use super::subscribe_and_snapshot;
    use crate::entity::EnvLayers;
    use crate::entity::OutputChunk;
    use crate::entity::PresetName;
    use crate::entity::ProcessInstruction;
    use crate::entity::ProcessMetadata;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::supervisor::Grimoire;
    use crate::wire::LifecycleEvent;
    use crate::wire::ProcessesSnapshot;
    use crate::wire::ScreenGeometry;

    /// One-process grimoire, built directly (the prod path is
    /// `from_resolved`, covered in the grimoire tests) so tests can reach
    /// into the metadata and drive it like a pump would.
    fn shared() -> (Arc<Grimoire>, Arc<ProcessMetadata>) {
        let mut presets = HashMap::new();
        presets.insert(PresetName::new("default"), instruction("api", "default"));
        let meta = Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            NonZeroU16::new(24).unwrap(),
            NonZeroU16::new(80).unwrap(),
            1000,
        ));
        let mut metadata = HashMap::new();
        metadata.insert(ProcessName::new("api"), meta.clone());
        // A second catalog entry sharing the same metadata — the seat
        // tests' second process (per-process seats coexist).
        metadata.insert(ProcessName::new("web"), meta.clone());
        let grimoire = Arc::new(Grimoire {
            metadata: RwLock::new(metadata),
            handles: RwLock::new(HashMap::new()),
            pins: RwLock::new(Vec::new()),
            events: broadcast::channel(1024).0,
            boot_geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            watchdogs: Mutex::new(HashMap::new()),
            progress: Mutex::new(HashMap::new()),
            pending_raises: Mutex::new(HashMap::new()),
        });
        (grimoire, meta)
    }

    fn instruction(process: &str, preset: &str) -> ProcessInstruction {
        ProcessInstruction {
            process: ProcessName::new(process),
            preset: PresetName::new(preset),
            cmd: "/usr/bin/true".to_string(),
            args: Vec::new(),
            cwd: None,
            config_dir: PathBuf::new(),
            env: EnvLayers {
                process_env_file: None,
                process_env: Default::default(),
                preset_env_file: None,
                preset_env: Default::default(),
            },
            watchs: crate::entity::WatchLayers::default(),
            depends_on: Vec::new(),
            stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
            snapshot_file: None,
            pre_spawn: Vec::new(),
            postmortem: Vec::new(),
            check: None,
        }
    }

    /// Serve the router on a temp UDS; returns the socket path. The file
    /// name carries a global counter — wall-clock suffixes can collide on
    /// coarse clocks when tests spawn servers concurrently.
    async fn spawn_server(grimoire: Arc<Grimoire>) -> PathBuf {
        spawn_server_farewell(grimoire).await.0
    }

    /// The same, with the goodbye receiver surfaced — the shutdown
    /// endpoint's and the streams' testmate (`true` = going down).
    async fn spawn_server_farewell(grimoire: Arc<Grimoire>) -> (PathBuf, watch::Receiver<bool>) {
        static SERVER_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SERVER_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "necroproc-server-{}-{seq}.sock",
            std::process::id()
        ));
        // A dead test binary leaves its socket file behind, and pids
        // recycle — a fresh run can inherit a corpse on its own path
        // and read `AddrInUse`. Test sockets are never legitimately
        // live at bind time: the corpse goes.
        let _ = std::fs::remove_file(&path);
        let listener = tokio::net::UnixListener::bind(&path).expect("bind the test socket");
        let (farewell, going_down) = watch::channel(false);
        let ledger = std::sync::Arc::new(crate::config::reload::ConfigLedger::boot(
            std::path::PathBuf::from("/dev/null"),
            crate::config::ResolvedConfig {
                server: None,
                processes: Default::default(),
            },
            crate::config::EffectiveServer {
                socket: path.clone(),
                rows: std::num::NonZeroU16::new(24).unwrap(),
                cols: std::num::NonZeroU16::new(80).unwrap(),
                scrollback: 1000,
            },
            std::path::PathBuf::from("/"),
            (None, None),
        ));
        let state = super::ApiState::new(
            grimoire,
            ledger,
            farewell,
            going_down.clone(),
            super::Repose::new(),
        );
        tokio::spawn(async move {
            let _ = axum::serve(listener, super::router(state)).await;
        });
        (path, going_down)
    }

    async fn connect(path: &std::path::Path) -> UnixStream {
        // Poll briefly: axum accepts as soon as the listener exists, but the
        // first connection can race the task's first poll.
        for _ in 0..50 {
            if let Ok(stream) = UnixStream::connect(path).await {
                return stream;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("server never accepted a connection");
    }

    /// A full GET that closes the connection; returns (status, body).
    async fn get(path: &std::path::Path, route: &str) -> (String, String) {
        let mut stream = connect(path).await;
        let request =
            format!("GET {route} HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n");
        stream
            .write_all(request.as_bytes())
            .await
            .expect("write request");
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await.expect("read response");
        let text = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = text
            .split_once("\r\n\r\n")
            .expect("HTTP response has a header/body split");
        (head.to_string(), body.to_string())
    }

    /// A GET that keeps the connection open (SSE); the stream is returned
    /// for frame reads.
    async fn get_stream(path: &std::path::Path, route: &str) -> UnixStream {
        let mut stream = connect(path).await;
        let request = format!("GET {route} HTTP/1.1\r\nHost: necroproc\r\n\r\n");
        stream
            .write_all(request.as_bytes())
            .await
            .expect("write request");
        stream
    }

    /// Consume the HTTP response head (through the header/body blank line).
    /// Reading it also guarantees the handler ran — for SSE routes, that
    /// means the broadcast subscriber is registered before we send events.
    async fn read_http_head(stream: &mut UnixStream) {
        let mut buf = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut byte))
                .await
                .expect("head arrives within 3s")
                .expect("stream readable");
            if n == 0 {
                panic!("stream closed before the response head");
            }
            buf.push(byte[0]);
            if buf.ends_with(b"\r\n\r\n") {
                return;
            }
        }
    }

    /// Read one SSE frame (everything through the next blank line). The
    /// response head must be consumed first ([`read_http_head`]). axum
    /// writes SSE frames with bare `\n` line endings — only the HTTP head
    /// uses `\r\n`.
    async fn read_sse_frame(stream: &mut UnixStream) -> String {
        let mut buf = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut byte))
                .await
                .expect("frame arrives within 3s")
                .expect("stream readable");
            if n == 0 {
                panic!("stream closed before a frame");
            }
            buf.push(byte[0]);
            if buf.ends_with(b"\n\n") {
                return String::from_utf8_lossy(&buf).into_owned();
            }
        }
    }

    /// The `data:` payload of a captured SSE frame. The raw stream is
    /// HTTP-chunked, so the frame may be preceded by a chunk-size line —
    /// search, don't prefix-strip.
    fn sse_data(frame: &str) -> &str {
        let start = frame.find("data: ").expect("data line") + "data: ".len();
        let rest = &frame[start..];
        let end = rest.find('\n').expect("data line ends");
        &rest[..end]
    }

    /// A full POST with a JSON body that closes the connection; returns
    /// (status, body).
    async fn post(path: &std::path::Path, route: &str, body: &str) -> (String, String) {
        let mut stream = connect(path).await;
        let request = format!(
            "POST {route} HTTP/1.1\r\nHost: necroproc\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream
            .write_all(request.as_bytes())
            .await
            .expect("write request");
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await.expect("read response");
        let text = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = text
            .split_once("\r\n\r\n")
            .expect("HTTP response has a header/body split");
        (head.to_string(), body.to_string())
    }

    #[test]
    fn the_snapshot_drain_drops_only_pre_snapshot_chunks() {
        let (_grimoire, meta) = shared();

        // Bytes already on the screen when the snapshot renders.
        meta.screen.lock().process(b"on-screen");
        // A chunk broadcast BEFORE the subscription — buffered by nobody.
        meta.output_tx
            .send(OutputChunk::from(b"early".to_vec()))
            .ok();

        let (mut rx, snapshot) = subscribe_and_snapshot(&meta);
        assert!(
            snapshot.contains("on-screen"),
            "the snapshot must contain the screen content"
        );
        // The fn drained its frozen buffer before unlocking; nothing stale
        // remains.
        assert!(rx.try_recv().is_err(), "the buffer must be empty on return");

        // Post-unlock chunks flow live — including one that raced the
        // snapshot from the OUTSIDE (broadcast-only, screen untouched):
        // it was not in the snapshot, so it must stream.
        meta.output_tx
            .send(OutputChunk::from(b"late".to_vec()))
            .ok();
        assert_eq!(
            rx.try_recv()
                .expect("post-snapshot chunk arrives")
                .as_slice(),
            b"late"
        );
    }

    /// The snapshot contract: the initial SSE payload seeds the WHOLE content —
    /// scrollback + viewport. 30 lines over a 24-row viewport scroll the
    /// first lines into history; the snapshot must carry a scrolled-off
    /// line AND the live tail, ending at the daemon's cursor position.
    #[tokio::test]
    async fn the_sse_snapshot_seeds_scrollback_with_the_viewport() {
        let (grimoire, meta) = shared();
        let path = spawn_server(grimoire).await;

        // Drive the metadata like a pump: line 1 leaves the 24-row
        // viewport long before line 30 lands.
        for i in 1..=30 {
            let line = format!("history line {i}\r\n");
            meta.screen.lock().process(line.as_bytes());
            let _ = meta.output_tx.send(OutputChunk::from(line.into_bytes()));
        }

        let mut stream = get_stream(&path, "/sse/output/api").await;
        read_http_head(&mut stream).await;
        let frame = read_sse_frame(&mut stream).await;
        assert!(frame.contains("event: snapshot"), "{frame}");
        let seed = String::from_utf8_lossy(&decode_base64(sse_data(&frame))).into_owned();
        assert!(
            seed.contains("history line 1"),
            "the scrolled-off head must be seeded: {seed}"
        );
        assert!(seed.contains("history line 30"), "the live tail: {seed}");
        // The seed hands back the cursor: its final escape is a CHA
        // (column restore). The row restore rides above it as a
        // RELATIVE CUU — never an absolute CUP, whose row counts from
        // the consumer's SCREEN TOP and mis-seats any terminal that is
        // not the viewport's exact height (the tail --history report).
        let tail = &seed[seed.rfind('\x1b').expect("a final escape sequence")..];
        assert!(
            tail.ends_with('G'),
            "cursor seed must end on the CHA restore: {tail:?}"
        );
    }

    /// Base64 decode for SSE payloads — the same standard-alphabet wire
    /// encoding the daemon emits; a tiny local table keeps the test
    /// crate-free.
    fn decode_base64(encoded: &str) -> Vec<u8> {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = Vec::new();
        let mut bits = 0u32;
        let mut acc = 0u32;
        for ch in encoded.bytes() {
            if ch == b'=' {
                break;
            }
            let value = TABLE.iter().position(|t| *t == ch).expect("base64 char") as u32;
            acc = (acc << 6) | value;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
            }
        }
        out
    }

    /// `GET /screen` speaks the layered `[server]` geometry
    /// — the wire truth the TUI's client parsers size themselves by.
    #[tokio::test]
    async fn screen_reports_the_layered_geometry() {
        let (grimoire, _meta) = shared();
        let path = spawn_server(grimoire).await;
        let (head, body) = get(&path, "/screen").await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse the geometry");
        assert_eq!(
            geometry,
            ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000
            },
            "the geometry is the server's own, verbatim"
        );
    }

    #[tokio::test]
    async fn processes_reports_every_configured_process() {
        let (grimoire, _meta) = shared();
        let path = spawn_server(grimoire).await;

        let (head, body) = get(&path, "/processes").await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let snapshot: ProcessesSnapshot =
            serde_json::from_str(&body).expect("the wire shape round-trips");
        let names: Vec<_> = snapshot
            .processes
            .iter()
            .map(|row| row.name.as_str())
            .collect();
        assert_eq!(names, ["api", "web"], "every configured process, sorted");
        let api = &snapshot.processes[0];
        // The lazy law: the catalog births `idle` — nothing runs until
        // a verb claims it. The pre-raise facts: unselected, uncounted,
        // unpinned.
        assert_eq!(api.state, State::Idle, "born idle");
        assert_eq!(api.restarts, 0);
        assert!(!api.pinned, "born unpinned");
        assert_eq!(api.pid, None, "no live attempt yet");
        assert_eq!(api.active_preset, None, "unselected at birth");
        assert_eq!(api.presets, [PresetName::new("default")]);
        assert_eq!(
            api.geometry,
            ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000
            },
            "the summary carries the process's own stored geometry (the boot seed)"
        );
    }

    #[tokio::test]
    async fn an_unknown_process_404s_with_the_api_error_shape() {
        let (grimoire, _meta) = shared();
        let path = spawn_server(grimoire).await;

        let (head, body) = get(&path, "/processes/ghost/output").await;
        assert!(head.starts_with("HTTP/1.1 404"), "{head}");
        assert!(body.contains("no such process: ghost"), "{body}");
    }

    #[tokio::test]
    async fn the_output_dump_serves_the_screen_content() {
        let (grimoire, meta) = shared();
        meta.screen.lock().process(b"dumped bytes\r\n");
        let path = spawn_server(grimoire).await;

        let (head, body) = get(&path, "/processes/api/output").await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(head.contains("text/plain"), "{head}");
        assert!(body.contains("dumped bytes"), "{body}");
    }

    /// The replay-safety contract, proved the way the stair-step bug broke
    /// it: a
    /// screen full of history, dumped, fed into a FRESH vt100 parser —
    /// the TUI's resume path. The rows must land at column 0: the
    /// capture's bare-LF separators are rewritten to CRLF (a parser
    /// honors LF as linefeed WITHOUT carriage return, so every row
    /// after the first would stair right by its predecessor's width),
    /// and the fresh screen must equal the daemon's own. Every LF in
    /// the dump is CR-preceded — there are no bare LFs left.
    ///
    /// The cursor contract (the tail --history fix): the restore is
    /// RELATIVE (CUU up to the child's row, then CHA), never an
    /// absolute CUP — an absolute row counts from the consumer's
    /// SCREEN TOP, which only matches an equal-geometry parser, so a
    /// taller terminal saw the cursor jump up into the printed block
    /// and live bytes replaced history. Proven three ways: the
    /// equal-geometry replay seats the daemon's exact cursor; a
    /// TALLER consumer (40 rows — tail's terminal) lands it at the
    /// same content position the daemon's scrollback implies; and no
    /// escape in the dump addresses a row;col pair at all.
    #[tokio::test]
    async fn the_dump_replays_into_a_fresh_parser_row_aligned() {
        let (_grimoire, meta) = shared();
        // Enough lines to fill the viewport and spill into scrollback —
        // a resume's shape, not a fresh spawn's. 30 CRLF lines on a
        // 24-row screen: scrollback holds lines 0..6, the viewport
        // lines 7..29 on rows 0..22, row 23 empty, cursor (23, 0).
        {
            let mut screen = meta.screen.lock();
            let mut fed = String::new();
            for i in 0..30 {
                fed.push_str(&format!("wal flush ok {i}\r\n"));
            }
            screen.process(fed.as_bytes());
        }
        let original = meta.screen.lock().screen().contents();
        let (cursor_row, cursor_col) = meta.screen.lock().screen().cursor_position();
        assert_eq!((cursor_row, cursor_col), (23, 0), "the fed shape");
        let dump = screen_dump(meta.screen.lock().screen());

        for window in dump.as_bytes().windows(2) {
            if window[1] == b'\n' {
                assert_eq!(
                    window[0],
                    b'\r',
                    "a bare LF survived the dump: {}",
                    String::from_utf8_lossy(window)
                );
            }
        }
        // No absolute CUP anywhere: the only escapes a basic capture
        // carries are SGR runs, and the restore contributes CUU (`A`)
        // and CHA (`G`) alone. An `H` here is the tail bug's signature.
        let escapes: Vec<String> = dump
            .match_indices("\x1b[")
            .map(|(start, _)| {
                let rest = &dump[start + 2..];
                let end = rest
                    .find(|c: char| c.is_ascii_alphabetic())
                    .map(|at| at + 1)
                    .unwrap_or(rest.len());
                rest[..end].to_owned()
            })
            .collect();
        assert!(
            escapes.iter().all(|esc| !esc.ends_with('H')),
            "an absolute CUP survived the dump: {escapes:?}"
        );

        // Equal geometry (the TUI): rows AND cursor match the daemon.
        let mut client = vt100::Parser::new(
            24.try_into().expect("the replay rows fit"),
            80.try_into().expect("the replay cols fit"),
            1000,
        );
        client.process(dump.as_bytes());
        assert_eq!(
            client.screen().contents(),
            original,
            "the replayed screen must equal the daemon's, row-aligned"
        );
        assert_eq!(
            client.screen().cursor_position(),
            (cursor_row, cursor_col),
            "the replay must seat the daemon's exact cursor"
        );

        // A taller consumer (tail --history's terminal, 40 rows): the
        // capture scrolls nothing, so the daemon's cursor sits at its
        // absolute grid place — scrollback rows (7) + viewport row
        // (23) — and the relative restore must land exactly there. An
        // absolute CUP would have counted 24 from the top: (23, 0).
        let mut taller = vt100::Parser::new(
            40.try_into().expect("the tall rows fit"),
            80.try_into().expect("the replay cols fit"),
            1000,
        );
        taller.process(dump.as_bytes());
        assert_eq!(
            taller.screen().cursor_position(),
            (30, 0),
            "the relative restore lands the cursor where the content says, whatever the height"
        );
    }

    #[tokio::test]
    async fn the_output_stream_is_snapshot_then_live_chunks_in_order() {
        let (grimoire, meta) = shared();
        meta.screen.lock().process(b"historic");
        let path = spawn_server(grimoire).await;

        let mut stream = get_stream(&path, "/sse/output/api").await;
        read_http_head(&mut stream).await;
        let snapshot_frame = read_sse_frame(&mut stream).await;
        assert!(
            snapshot_frame.contains("event: snapshot"),
            "first frame is the snapshot: {snapshot_frame}"
        );
        let snapshot_bytes =
            super::sse::decode_output(sse_data(&snapshot_frame)).expect("base64 decodes");
        assert!(
            String::from_utf8_lossy(snapshot_bytes.as_slice()).contains("historic"),
            "the snapshot carries the screen history"
        );

        // Live chunks arrive in broadcast order, after the snapshot.
        meta.output_tx.send(OutputChunk::from(b"one".to_vec())).ok();
        meta.output_tx.send(OutputChunk::from(b"two".to_vec())).ok();
        let first = read_sse_frame(&mut stream).await;
        let second = read_sse_frame(&mut stream).await;
        assert!(first.contains("event: output"), "{first}");
        assert_eq!(
            super::sse::decode_output(sse_data(&first))
                .expect("chunk decodes")
                .as_slice(),
            b"one"
        );
        assert_eq!(
            super::sse::decode_output(sse_data(&second))
                .expect("chunk decodes")
                .as_slice(),
            b"two"
        );
    }

    #[tokio::test]
    async fn the_lifecycle_stream_delivers_json_events() {
        let (grimoire, _meta) = shared();
        let path = spawn_server(grimoire.clone()).await;

        let mut stream = get_stream(&path, "/sse/events").await;
        // Consuming the head guarantees the handler ran and its broadcast
        // subscriber is registered — only then may we feed the hub.
        read_http_head(&mut stream).await;
        // The hub is fed directly (the state-relay has its own grimoire
        // test); this pins the stream + JSON envelope.
        grimoire
            .events
            .send(LifecycleEvent::State {
                name: ProcessName::new("api"),
                state: State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
            })
            .expect("one subscriber");
        let frame = read_sse_frame(&mut stream).await;
        assert!(frame.contains("event: lifecycle"), "{frame}");
        let json = sse_data(&frame);
        assert!(
            json.contains("\"type\":\"state\"") && json.contains("\"crashed\":{\"exited\":1}"),
            "the tagged event renders with its reason: {json}"
        );
    }

    /// The goodbye: an idle grimoire is already at rest, so
    /// `POST /shutdown` releases nothing, answers the frozen shape, and
    /// fires the farewell (`true` — going down) — the signal the serve
    /// loop selects and the SSE bodies end themselves on. (The
    /// cascade-with-children story is the daemon E2E's: real poltergeists
    /// dying + reaping through the whole wire.)
    #[tokio::test]
    async fn the_shutdown_endpoint_fires_the_farewell() {
        let (grimoire, _meta) = shared();
        let (path, mut going_down) = spawn_server_farewell(grimoire).await;

        let (head, body) = post(&path, "/shutdown", "").await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        // The running horde lays down: the count is the PINS the rest
        // cleared (an idle world pins nothing).
        assert_eq!(body, r#"{"unpinned":0}"#, "the frozen shape");

        // The trigger resolved with the going-down verdict.
        going_down
            .changed()
            .await
            .expect("the farewell fired before the reply");
        assert!(*going_down.borrow(), "the verdict is: going down");
    }

    /// THE follower hang, pinned at the stream level: an SSE body must
    /// END when the goodbye fires. A body that never completes holds
    /// axum's graceful shutdown open forever — the daemon (and every
    /// attached client) would hang until a manual kill. Both SSE routes
    /// ride the same watch; `/sse/events` stands in for the pair. The
    /// goodbye goes through the real endpoint.
    #[tokio::test]
    async fn an_sse_body_ends_itself_when_the_goodbye_fires() {
        let (grimoire, _meta) = shared();
        let (path, _going_down) = spawn_server_farewell(grimoire.clone()).await;
        let hub = grimoire.events.clone();

        // Attach with Connection: close, so the body's end is the
        // socket's EOF — readable as read_to_end.
        let mut stream = connect(&path).await;
        stream
            .write_all(b"GET /sse/events HTTP/1.1\r\nHost: necroproc\r\nConnection: close\r\n\r\n")
            .await
            .expect("write the request");
        read_http_head(&mut stream).await;

        // Prove the stream is LIVE before the goodbye: a lifecycle event
        // flows through.
        hub.send(LifecycleEvent::State {
            name: ProcessName::new("api"),
            state: State::Alive,
        })
        .expect("one subscriber");
        let frame = read_sse_frame(&mut stream).await;
        assert!(frame.contains("event: lifecycle"), "{frame}");

        // The goodbye, through the real endpoint. The body must end —
        // and the read must NOT hang: the timeout is the assertion.
        let (head, body) = post(&path, "/shutdown", "").await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert_eq!(body, r#"{"unpinned":0}"#);
        let mut remainder = Vec::new();
        tokio::time::timeout(Duration::from_secs(3), stream.read_to_end(&mut remainder))
            .await
            .expect("the SSE body ended when the goodbye fired (no graceful-shutdown hang)")
            .expect("read the body's end");
    }

    /// The seat law, in units, per process: exactly one holder PER
    /// process (two processes' holders coexist); the token echo gates on
    /// token AND process (one process's grant never authorizes
    /// another's resize); the release broadcasts freed — naming the dead
    /// lease's process — on the lifecycle hub, and no OTHER process's
    /// seat moves; a stale lease dropping after the seat changed hands
    /// lets nothing go; the freed seat re-grants instantly.
    #[test]
    fn the_seat_holds_one_window_per_process_and_the_release_speaks_freed() {
        let (grimoire, _meta) = shared();
        let seat = super::ResizeSeat::new();

        // First claims win; the two processes' holders COEXIST.
        let api = seat
            .claim(grimoire.clone(), ProcessName::new("api"))
            .expect("api's claim wins");
        let web = seat
            .claim(grimoire.clone(), ProcessName::new("web"))
            .expect("web's claim wins beside api's");
        assert!(seat.holds(&ProcessName::new("api"), &api.token));
        assert!(seat.holds(&ProcessName::new("web"), &web.token));

        // A simultaneous second for a HELD process arrives at its seat.
        assert!(
            seat.claim(grimoire.clone(), ProcessName::new("api"))
                .is_none(),
            "a held seat refuses — one window drives the process's geometry"
        );

        // The echo gates on token AND process: api's grant does not
        // authorize web's resize.
        assert!(
            !seat.holds(&ProcessName::new("web"), &api.token),
            "one process's grant is no other process's key"
        );

        // A wrong token neither releases nor speaks.
        seat.release("a-forged-token", &ProcessName::new("api"), &grimoire);
        assert!(seat.holds(&ProcessName::new("api"), &api.token));
        let mut events = grimoire.events.subscribe();
        assert!(
            events.try_recv().is_err(),
            "no broadcast without a real release"
        );

        // The real release: api's token lets api's seat go, freed lands
        // on the hub NAMING api — and web's seat stands untouched.
        seat.release(&api.token, &ProcessName::new("api"), &grimoire);
        assert!(!seat.holds(&ProcessName::new("api"), &api.token));
        assert!(seat.holds(&ProcessName::new("web"), &web.token));
        assert!(
            matches!(
                events.try_recv(),
                Ok(LifecycleEvent::ResizeSeatFreed { process }) if process == ProcessName::new("api")
            ),
            "the release broadcasts freed, naming the dead lease's process"
        );
        assert!(
            events.try_recv().is_err(),
            "no freed for web — the release is scoped to its process"
        );

        // The freed seat re-grants instantly — the next window's
        // pickup. And the STALE lease dropping now (the seat belongs to
        // the new holder) is a no-op: the seat does not move.
        let next = seat
            .claim(grimoire.clone(), ProcessName::new("api"))
            .expect("the freed seat re-grants");
        drop(api);
        assert!(
            seat.holds(&ProcessName::new("api"), &next.token),
            "a stale lease's drop never steals the seat"
        );
        assert!(
            events.try_recv().is_err(),
            "a stale lease's drop broadcast nothing — the seat stands"
        );
        let next_token = next.token.clone();
        drop(next);
        assert!(!seat.holds(&ProcessName::new("api"), &next_token));
        assert!(
            matches!(
                events.try_recv(),
                Ok(LifecycleEvent::ResizeSeatFreed { process }) if process == ProcessName::new("api")
            ),
            "the real drop speaks freed again"
        );
        drop(web);
    }
}
