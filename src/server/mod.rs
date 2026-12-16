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

mod config;
mod lifecycle;
mod resize;
mod sse;
mod stream;

pub use lifecycle::Repose;
pub use operations::Operations;

use resize::ResizeSeat;

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::routing::get;
use axum::routing::post;

use tokio::sync::watch;
use vt100::Screen;
use vt100::capture::BasicFormattedCaptureRange;
use vt100::capture::BasicFormattedCaptureState;

use crate::config::reload::ConfigLedger;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State as EntityState;
use crate::error::forest::ForestError;
use crate::supervisor::Grimoire;
use crate::wire::ApiError;
use crate::wire::HealthFrame;
use crate::wire::ProcessSummary;
use crate::wire::ProcessesSnapshot;
use crate::wire::ScreenGeometry;

use config::config_apply;
use config::config_discard;
use config::config_pending;
use config::config_rescan;
use lifecycle::categories;
use lifecycle::describe;
use lifecycle::pin;
use lifecycle::restart;
use lifecycle::revive;
use lifecycle::shutdown_endpoint;
use lifecycle::unpin;
use resize::resize;
use resize::sse_resize_seat;
use sse::sse_events;
use sse::sse_operations;
use sse::sse_output;
use sse::sse_stats;
use stream::stream_output;

mod operations;

/// The operations registry, `Arc`-shared with the verb handlers (they
/// register) and the feed body (it subscribes).
pub type OperationsShared = Arc<Operations>;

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
    operations: OperationsShared,
    farewell: Farewell,
    going_down: GoingDown,
    repose: Repose,
    seat: ResizeSeat,
}

impl ApiState {
    /// The daemon's assembly: one watch channel as both halves — the
    /// senders fire the goodbye, the receivers end the streams. The
    /// shutdown path rises unarmed (nothing has walked it); the seat
    /// rises empty (no window holds it until one claims); the registry
    /// rises empty (no operation runs until one registers).
    pub fn new(
        grimoire: Shared,
        config: ConfigShared,
        operations: OperationsShared,
        farewell: Farewell,
        going_down: GoingDown,
        repose: Repose,
    ) -> Self {
        Self {
            grimoire,
            config,
            operations,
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

impl axum::extract::FromRef<ApiState> for OperationsShared {
    fn from_ref(state: &ApiState) -> Self {
        state.operations.clone()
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
        .route("/categories", get(categories))
        .route("/describe", get(describe))
        .route("/processes", get(processes))
        .route("/screen", get(screen))
        .route("/processes/{name}/output", get(output))
        .route("/processes/{name}/restart", post(restart))
        .route("/processes/revive", post(revive))
        .route("/config/pending", get(config_pending))
        .route("/config/apply", post(config_apply))
        .route("/config/discard", post(config_discard))
        .route("/config/rescan", post(config_rescan))
        .route("/pin", post(pin))
        .route("/unpin", post(unpin))
        .route("/shutdown", post(shutdown_endpoint))
        .route("/sse/output/{name}", get(sse_output))
        .route(crate::wire::stream::OUTPUT_ROUTE, get(stream_output))
        .route("/sse/events", get(sse_events))
        .route("/sse/stats", get(sse_stats))
        .route("/sse/operations", get(sse_operations))
        .route("/sse/resize-seat", get(sse_resize_seat))
        .route("/resize", post(resize))
        .with_state(state)
}

/// `GET /health` — liveness probe; the auto-summon poll's target. The
/// frame carries the daemon's self-named version — the client's
/// mismatch checker reads it from the SAME answer (the probe's body,
/// previously discarded).
async fn health() -> Json<HealthFrame> {
    Json(HealthFrame {
        version: Some(env!("CARGO_PKG_VERSION").to_owned()),
    })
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
            let deferred = relevant.deferred;
            let cwd = relevant.cwd.clone();
            // Live-attempt facts, gated on the living states (a
            // crashed attempt's stale pid/uptime are not reported;
            // a DEGRADED attempt is still a live attempt — its pid
            // and its uptime keep flowing, the degradation rides
            // the state, not a missing child).
            let handle = grimoire.handle(name).filter(|_| {
                matches!(
                    *meta.state.borrow(),
                    EntityState::Alive | EntityState::Degraded(_)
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
                state: meta.state.borrow().clone(),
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
                presets: meta.preset_summaries(),
                depends_on,
                cyclic: meta.cyclic(),
                deferred,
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

/// `/processes/{name}/output`'s query: `history=true` takes the Full
/// capture — scrollback + viewport — where the default speaks the
/// current screen alone (`dump --history`'s wire form).
#[derive(Debug, serde::Deserialize)]
struct OutputQuery {
    history: Option<bool>,
}

/// `GET /processes/{name}/output` — the ANSI-colored dump of the
/// current screen; `?history=true` prepends the stored scrollback
/// (powers `dump`, whose `--history` rides the param).
async fn output(
    State(grimoire): State<Shared>,
    Path(name): Path<String>,
    Query(query): Query<OutputQuery>,
) -> Result<Response, ApiError> {
    let meta = lookup(&grimoire, &name)?;
    let screen = meta.screen.lock();
    let text = if query.history.unwrap_or(false) {
        screen_dump(screen.screen())
    } else {
        screen_dump_viewport(screen.screen())
    };
    Ok(([(CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response())
}

/// Shared lookup + 404 rendering for the `{name}` routes.
pub(super) fn lookup(grimoire: &Grimoire, name: &str) -> Result<Arc<ProcessMetadata>, ApiError> {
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
pub(super) struct Failure(ApiError, StatusCode);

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

/// The whole-screen dump: scrollback + viewport in ONE replay-safe
/// byte stream. vt100's "basic formatted" capture with the `Full` range
/// emits SGR runs and newlines only — no clears, no absolute cursor moves
/// — so a client parser replays it like ordinary program output: history
/// lands in the client's scrollback, the viewport ends up live. A
/// trailing cursor-position restores exactly where the daemon's parser
/// sits, so the live byte stream that follows continues seamlessly.
/// (This replaced `contents_formatted`, whose leading home + clear-below
/// would erase the just-replayed history in the client — a
/// viewport-only seed besides.) The viewport-only twin — `dump`'s
/// default — is `screen_dump_viewport`.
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
/// `dump_snapshots`) captures this stream — the file is the screen's
/// truth, byte-for-byte what `dump --history` sees.
pub(crate) fn screen_dump(screen: &Screen) -> String {
    capture_dump(screen, true)
}

/// The viewport-only twin: the CURRENT SCREEN alone — vt100's
/// `Visible` capture, the same basic-formatted discipline (SGR runs
/// and newlines only), the same CRLF separators and trailing cursor
/// restore (the capture ends on the viewport's bottom row under both
/// ranges, so the tail math is one law). `dump`'s default wire; the
/// `--history` flag takes `screen_dump` instead.
pub(crate) fn screen_dump_viewport(screen: &Screen) -> String {
    capture_dump(screen, false)
}

/// The shared capture core: the range is the caller's shape; the CRLF
/// rewrite and the relative cursor restore are every shape's law.
fn capture_dump(screen: &Screen, full: bool) -> String {
    let mut out = String::new();
    let mut state = BasicFormattedCaptureState::new();
    let written = if full {
        screen
            .write_contents_formatted_basic(&mut out, BasicFormattedCaptureRange::Full(&mut state))
    } else {
        screen.write_contents_formatted_basic(&mut out, BasicFormattedCaptureRange::Visible)
    };
    written.expect("a String writer never fails");
    let mut dump = out.replace('\n', "\r\n");
    let (row, col) = screen.cursor_position();
    let bottom = screen.size().0.get() - 1;
    if row < bottom {
        dump.push_str(&format!("\x1b[{}A", bottom - row));
    }
    dump.push_str(&format!("\x1b[{}G", col + 1));
    dump
}

#[cfg(test)]
mod tests;
