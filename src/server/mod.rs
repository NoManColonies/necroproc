//! Axum server: router, REST handlers, SSE streams (§14). The read surface
//! landed in phase 8 (`GET /processes`, the output dump, both SSE
//! streams); phase 10 added the write verbs — `POST /pin` (the
//! preset-selection verb), `POST /unpin`, `POST /processes/{name}/restart`
//! — with §11's frozen statuses (404 unknown names, 409 refused rites).
//!
//! The two SSE invariants the whole design leans on (§4):
//! - **No gaps**: a subscriber is attached BEFORE the snapshot renders, and
//!   chunks that raced the snapshot are dropped — they are already in it.
//!   Exact only because the pump (phase 9) holds the screen lock across
//!   feed+send, so a chunk is either wholly before the snapshot or wholly
//!   after.
//! - **Restarts are invisible to the stream**: the per-process broadcast
//!   channel and this stream outlive any attempt; the screen itself is
//!   never reset (spawn separators mark boundaries instead).

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::Context;
use std::task::Poll;

use axum::Json;
use axum::Router;
use axum::extract::Path;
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
use serde_json::json;
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;
use vt100::Screen;
use vt100::capture::BasicFormattedCaptureRange;
use vt100::capture::BasicFormattedCaptureState;

use crate::entity::OutputChunk;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State as EntityState;
use crate::error::forest::ForestError;
use crate::error::forest::UnknownSnafu as ForestUnknownSnafu;
use crate::supervisor::GATE_TIMEOUT;
use crate::supervisor::Grimoire;
use crate::wire::ApiError;
use crate::wire::LifecycleEvent;
use crate::wire::PinOutcome;
use crate::wire::PinRequest;
use crate::wire::PinResponse;
use crate::wire::ProcessSummary;
use crate::wire::ProcessesSnapshot;
use crate::wire::RestartResponse;
use crate::wire::UnpinRequest;
use crate::wire::UnpinResponse;
use crate::wire::sse;

/// The state every handler sees: the grimoire (catalog + lifecycle hub).
/// Grows with the supervisor (phase 9/10) without changing the router's
/// shape.
pub type Shared = Arc<Grimoire>;

/// The read-surface router (§11, phase-8 subset) plus phase 10's write
/// verbs: pin / unpin / restart.
pub fn router(shared: Shared) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/processes", get(processes))
        .route("/processes/{name}/output", get(output))
        .route("/processes/{name}/restart", post(restart))
        .route("/pin", post(pin))
        .route("/unpin", post(unpin))
        .route("/sse/output/{name}", get(sse_output))
        .route("/sse/events", get(sse_events))
        .with_state(shared)
}

/// `GET /health` — liveness probe; the auto-summon poll's target (phase 11).
async fn health() -> Json<serde_json::Value> {
    Json(json!({ "status": "ok" }))
}

/// `GET /processes` — the JSON snapshot of EVERY configured process (§11).
async fn processes(State(grimoire): State<Shared>) -> Json<ProcessesSnapshot> {
    let mut rows: Vec<ProcessSummary> = grimoire
        .metadata
        .iter()
        .map(|(name, meta)| {
            let selection = meta.selection.borrow().clone();
            // What a pin WOULD run with: the selected instruction's, else
            // the default-pin preset's.
            let relevant = match selection.as_ref() {
                Some(instruction) => instruction,
                None => meta
                    .presets
                    .get(&meta.default_pin_preset)
                    .expect("the default-pin preset always exists (normalize guarantees)"),
            };
            let depends_on = relevant.depends_on.clone();
            let cwd = relevant.cwd.clone();
            // Live-attempt facts: real since phase 9, gated on `Alive` (a
            // crashed attempt's stale pid/uptime are not reported).
            let handle = grimoire
                .handle(name)
                .filter(|_| *meta.state.borrow() == EntityState::Alive);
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
            ProcessSummary {
                name: name.clone(),
                state: *meta.state.borrow(),
                pid,
                uptime_ms,
                restarts: meta
                    .attempts
                    .load(std::sync::atomic::Ordering::Relaxed)
                    .saturating_sub(1),
                pinned: grimoire.is_pinned(name),
                active_preset: selection.map(|instruction| instruction.preset),
                default_pin_preset: meta.default_pin_preset.clone(),
                default_dep_preset: meta.default_dep_preset.clone(),
                presets: {
                    let mut names: Vec<_> = meta.presets.keys().cloned().collect();
                    names.sort();
                    names
                },
                depends_on,
                cwd,
            }
        })
        .collect();
    rows.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
    Json(ProcessesSnapshot { processes: rows })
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

/// `GET /sse/output/{name}` — snapshot, then live PTY bytes, base64
/// (§11). Immune to restarts: the channel is the metadata's, not the
/// attempt's.
async fn sse_output(
    State(grimoire): State<Shared>,
    Path(name): Path<String>,
) -> Result<Sse<KeepAliveStream<OutputSseStream>>, ApiError> {
    let meta = lookup(&grimoire, &name)?;
    let (rx, snapshot) = subscribe_and_snapshot(&meta);
    Ok(Sse::new(OutputSseStream {
        inner: BroadcastStream::new(rx),
        snapshot: Some(snapshot),
    })
    .keep_alive(KeepAlive::default()))
}

/// `GET /sse/events` — the daemon-wide lifecycle stream (§11).
async fn sse_events(State(grimoire): State<Shared>) -> Sse<KeepAliveStream<LifecycleSseStream>> {
    Sse::new(LifecycleSseStream {
        inner: BroadcastStream::new(grimoire.events.subscribe()),
    })
    .keep_alive(KeepAlive::default())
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
/// carry their own [`Failure`] wrapper (§11: 409 for refused actions).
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
        // §11's frozen convention: 404 for unknown names, 409 for every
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

/// `POST /pin` — THE preset-selection verb (§11): pin each named process
/// and auto-start its transitive closure. Names are validated before the
/// first mutation, then processed in request order and fail fast: a
/// refused name aborts the rest (earlier names stay pinned — closures are
/// independent).
async fn pin(
    State(grimoire): State<Shared>,
    Json(request): Json<PinRequest>,
) -> Result<Json<PinResponse>, Failure> {
    // Pre-validate every name before touching the first pin, so a typo
    // fails the whole request instead of half-applying it.
    for name in &request.names {
        if grimoire.metadata(name).is_none() {
            return Err(ForestUnknownSnafu { name: name.clone() }.build().into());
        }
    }
    let mut pinned = Vec::new();
    for name in request.names {
        let preset = grimoire
            .pin(&name, request.preset.as_ref(), GATE_TIMEOUT)
            .await?;
        pinned.push(PinOutcome { name, preset });
    }
    Ok(Json(PinResponse { pinned }))
}

/// `POST /unpin` — release each named process's pin (§8 latch: the
/// process stops only when nothing else holds it).
async fn unpin(
    State(grimoire): State<Shared>,
    Json(request): Json<UnpinRequest>,
) -> Result<Json<UnpinResponse>, Failure> {
    let mut unpinned = Vec::new();
    for name in request.names {
        grimoire.unpin(&name)?;
        unpinned.push(name);
    }
    Ok(Json(UnpinResponse { unpinned }))
}

/// `POST /processes/{name}/restart` — the corrective rite: revive a
/// `Crashed` process or bounce an `Alive` one, in place (§8).
async fn restart(
    State(grimoire): State<Shared>,
    Path(name): Path<String>,
) -> Result<Json<RestartResponse>, Failure> {
    let name = ProcessName::new(name);
    let attempt = grimoire.restart(&name, GATE_TIMEOUT).await?;
    Ok(Json(RestartResponse { name, attempt }))
}

/// The whole-screen dump (§11): scrollback + viewport in ONE replay-safe
/// byte stream. vt100's "basic formatted" capture with the `Full` range
/// emits SGR runs and newlines only — no clears, no absolute cursor moves
/// — so a client parser replays it like ordinary program output: history
/// lands in the client's scrollback, the viewport ends up live. A
/// trailing cursor-position restores exactly where the daemon's parser
/// sits, so the live byte stream that follows continues seamlessly.
/// (This replaced `contents_formatted`, whose leading home + clear-below
/// would erase the just-replayed history in the client — a
/// viewport-only seed besides.)
fn screen_dump(screen: &Screen) -> String {
    let mut out = String::new();
    let mut state = BasicFormattedCaptureState::new();
    screen
        .write_contents_formatted_basic(&mut out, BasicFormattedCaptureRange::Full(&mut state))
        .expect("a String writer never fails");
    let (row, col) = screen.cursor_position();
    // ANSI cursor addressing is 1-based; the capture leaves the cursor
    // wherever the last row's content ended, not where the child sits.
    out.push_str(&format!("\x1b[{};{}H", row + 1, col + 1));
    out
}

/// The §4 no-gaps subscription, extracted so its ordering is directly
/// testable: take the screen lock (a feeding pump blocks), subscribe,
/// render the whole-content seed, drain the buffer — every buffered chunk
/// was broadcast before the snapshot rendered (its bytes are already in
/// it), so dropping it cannot lose data. Requires the pump's
/// one-acquisition contract: feed+send under a single lock hold (amended
/// §4).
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
/// outlives every attempt).
pub struct OutputSseStream {
    inner: BroadcastStream<OutputChunk>,
    /// `Some` until the first poll yields it (snapshot-before-subscribe,
    /// rendered under the lock by [`subscribe_and_snapshot`]).
    snapshot: Option<String>,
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
            match Pin::new(&mut this.inner).poll_next(cx) {
                Poll::Ready(Some(Ok(chunk))) => {
                    let data = sse::encode_output(&chunk);
                    return Poll::Ready(Some(Ok(Event::default()
                        .event(sse::OUTPUT_EVENT)
                        .data(data))));
                }
                // Slow client: keep streaming; its resync path is a fresh
                // snapshot via reconnect (§16) — the daemon stays bounded.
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

/// SSE stream over the daemon-wide lifecycle hub.
pub struct LifecycleSseStream {
    inner: BroadcastStream<LifecycleEvent>,
}

impl Stream for LifecycleSseStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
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

    use parking_lot::RwLock;
    use std::num::NonZeroU16;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::io::AsyncReadExt;
    use tokio::io::AsyncWriteExt;
    use tokio::net::UnixStream;
    use tokio::sync::broadcast;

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
        let grimoire = Arc::new(Grimoire {
            metadata,
            handles: RwLock::new(HashMap::new()),
            pins: RwLock::new(Vec::new()),
            events: broadcast::channel(1024).0,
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
            env: EnvLayers {
                process_env_file: None,
                process_env: Default::default(),
                preset_env_file: None,
                preset_env: Default::default(),
            },
            depends_on: Vec::new(),
            stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
        }
    }

    /// Serve the router on a temp UDS; returns the socket path. The file
    /// name carries a global counter — wall-clock suffixes can collide on
    /// coarse clocks when tests spawn servers concurrently.
    async fn spawn_server(grimoire: Arc<Grimoire>) -> PathBuf {
        static SERVER_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SERVER_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "necroproc-server-{}-{seq}.sock",
            std::process::id()
        ));
        let listener = tokio::net::UnixListener::bind(&path).expect("bind the test socket");
        tokio::spawn(async move {
            let _ = axum::serve(listener, super::router(grimoire)).await;
        });
        path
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

    /// §11, amended: the initial SSE payload seeds the WHOLE content —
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
        // The seed hands back the cursor: it ends on a 1-based position
        // sequence so the live stream continues where the daemon sits.
        let tail = &seed[seed.rfind('\x1b').expect("a final escape sequence")..];
        assert!(
            tail.ends_with('H') && tail.contains(';'),
            "cursor seed: {tail:?}"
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

    #[tokio::test]
    async fn processes_reports_every_configured_process() {
        let (grimoire, _meta) = shared();
        let path = spawn_server(grimoire).await;

        let (head, body) = get(&path, "/processes").await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let snapshot: ProcessesSnapshot =
            serde_json::from_str(&body).expect("the wire shape round-trips");
        let [api] = snapshot.processes.as_slice() else {
            panic!("expected exactly one process: {body}");
        };
        assert_eq!(api.name.as_str(), "api");
        assert_eq!(api.state, State::Idle, "born idle");
        assert_eq!(api.restarts, 0);
        assert!(!api.pinned, "pins arrive in phase 10");
        assert_eq!(api.pid, None, "no live attempt yet");
        assert_eq!(api.active_preset, None, "unselected at birth");
        assert_eq!(api.presets, [PresetName::new("default")]);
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
}
