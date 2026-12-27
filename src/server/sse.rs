//! The SSE bodies (docs/protocol.md): the output and lifecycle streams,
//! the progress stream behind the streamed control verbs, and
//! `wants_stream` — the Accept-header face choice.

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::Context;
use std::task::Poll;

use axum::extract::Path;
use axum::extract::State;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::response::sse::Event;
use axum::response::sse::KeepAlive;
use axum::response::sse::KeepAliveStream;
use axum::response::sse::Sse;
use futures_core::Stream;
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::wrappers::WatchStream;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;

use crate::entity::OutputChunk;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::error::forest::ForestError;
use crate::wire::ApiError;
use crate::wire::LifecycleEvent;
use crate::wire::OperationEvent;
use crate::wire::OperationView;
use crate::wire::sse;

use super::GoingDown;
use super::OperationsShared;
use super::Shared;
use super::lookup;

/// `GET /sse/output/{name}` — snapshot, then live PTY bytes, base64.
/// Immune to restarts: the channel is the metadata's, not the
/// attempt's. Ends when the daemon's goodbye fires — see
/// [`OutputSseStream::going_down`].
pub(super) async fn sse_output(
    State(config): State<super::ConfigShared>,
    State(grimoire): State<Shared>,
    State(going_down): State<GoingDown>,
    Path(name): Path<String>,
) -> Result<Sse<KeepAliveStream<OutputSseStream>>, ApiError> {
    let meta = lookup(&grimoire, &config, &name)?;
    let (rx, snapshot) = subscribe_and_snapshot(&meta).await;
    Ok(Sse::new(OutputSseStream {
        inner: BroadcastStream::new(rx),
        snapshot: Some(snapshot),
        going_down: WatchStream::new(going_down),
        window: super::stream::QuietWindow::new(),
    })
    .keep_alive(KeepAlive::default()))
}

/// `GET /sse/events` — the daemon-wide lifecycle stream. Ends with
/// the daemon's goodbye, like every SSE body.
pub(super) async fn sse_events(
    State(grimoire): State<Shared>,
    State(going_down): State<GoingDown>,
) -> Sse<KeepAliveStream<LifecycleSseStream>> {
    Sse::new(LifecycleSseStream {
        inner: BroadcastStream::new(grimoire.events.subscribe()),
        going_down: WatchStream::new(going_down),
        settled: false,
        announced: false,
    })
    .keep_alive(KeepAlive::default())
}

/// `GET /sse/stats` — the telemetry stream: the sampler's latest frame,
/// latest-value (the watch chassis, like the progress/selection
/// watches — nobody wants a backlog of three-ticks-ago cpu%). The
/// opening event is the frame standing in the watch at subscribe time
/// (possibly the boot frame before the first tick), then one per tick.
/// Ends with the daemon's goodbye, like every SSE body.
pub(super) async fn sse_stats(
    State(grimoire): State<Shared>,
    State(going_down): State<GoingDown>,
) -> Sse<KeepAliveStream<StatsSseStream>> {
    Sse::new(StatsSseStream {
        inner: WatchStream::new(grimoire.stats.subscribe()),
        going_down: WatchStream::new(going_down),
    })
    .keep_alive(KeepAlive::default())
}

/// `GET /sse/operations` — the registry feed: the snapshot first (the
/// in-flight list, each with its latest stage), then per-change events
/// (registered, progress, concluded). Two stream idioms composed: the
/// output stream's no-gaps subscription (the receiver attaches under
/// the registry's lock, before the snapshot renders) carries the
/// lifecycle stream's shape (a broadcast feed). The conclusion
/// broadcasts once and the entry leaves the snapshot — a late
/// subscriber sees what is still running; the settled truth reads from
/// `GET /processes`. Ends with the daemon's goodbye, like every SSE body.
pub(super) async fn sse_operations(
    State(operations): State<OperationsShared>,
    State(going_down): State<GoingDown>,
) -> Sse<KeepAliveStream<OperationsSseStream>> {
    let (rx, snapshot) = operations.subscribe_and_snapshot();
    Sse::new(OperationsSseStream {
        inner: BroadcastStream::new(rx),
        snapshot: Some(snapshot),
        going_down: WatchStream::new(going_down),
    })
    .keep_alive(KeepAlive::default())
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
pub(super) struct BatchFailure {
    pub(super) node: ProcessName,
    pub(super) reason: String,
}

/// `ForestError` → the failure frame's node: the process the verdict is
/// ABOUT (a closure node's fall names that node, dep or not).
/// `NothingCrashed` carries no node — the handler refuses it before any
/// stream exists.
pub(super) fn failure_node(err: &ForestError) -> Option<ProcessName> {
    match err {
        ForestError::Unknown { name, .. }
        | ForestError::PinRefused { name, .. }
        | ForestError::UnknownPreset { name, .. }
        | ForestError::Gate { name, .. }
        | ForestError::GateTimeout { name, .. }
        | ForestError::NotSummoned { name, .. }
        | ForestError::NotPinned { name, .. }
        | ForestError::Spawn { name, .. } => Some(name.clone()),
        ForestError::MissingDep { node, .. } => Some(node.clone()),
        // The swarm's aggregate names its FIRST refused root — the
        // armed set's order, so the frame's node stays deterministic.
        ForestError::PinSwarm { failures, .. } => failures.first().map(|(name, _)| name.clone()),
        // The aim-level refusals name a category, not a process — the
        // handler refuses them before any stream exists. The unpin's
        // aggregate rides a plain POST's reply body — the verb has no
        // stream, so no frame ever carries it.
        ForestError::MixedAim { .. }
        | ForestError::UnknownCategory { .. }
        | ForestError::EmptyCategory { .. }
        | ForestError::NothingCrashed { .. }
        | ForestError::UnpinSwarm { .. } => None,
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
pub(super) fn wants_stream(headers: &axum::http::HeaderMap) -> bool {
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
pub(super) fn progress_response(
    rx: tokio::sync::broadcast::Receiver<crate::wire::WalkProgress>,
) -> Response {
    Sse::new(ProgressSseStream {
        rx: BroadcastStream::new(rx),
        done: false,
    })
    .keep_alive(KeepAlive::default())
    .into_response()
}

/// The no-gaps subscription, extracted so its ordering is directly
/// testable: the screen's owning thread takes the request in queue
/// order — it subscribes, then renders the whole-content seed — so
/// every chunk queued before the request is parsed and in the render,
/// and every chunk after it reaches the new receiver (nothing is
/// buffered at subscribe time, so nothing is drained). An AWAITED
/// reply: the blocking query rides the blocking pool (the tree's
/// idiom); the owning thread never touches the runtime, so the wait
/// cannot deadlock it.
pub(super) async fn subscribe_and_snapshot(
    meta: &Arc<ProcessMetadata>,
) -> (broadcast::Receiver<OutputChunk>, String) {
    let meta = Arc::clone(meta);
    tokio::task::spawn_blocking(move || meta.screen.subscribe_and_snapshot())
        .await
        .expect("the blocking pool's join fails only on a panic, and that spoke")
}

/// SSE stream for one process's output: the snapshot event first, then
/// live broadcast chunks. Never terminates while the daemon lives — a
/// closed sender cannot happen (the channel lives in the metadata, which
/// outlives every attempt). On the daemon's goodbye it ends ITSELF: a
/// body that never completes would hold axum's graceful shutdown open
/// forever, hanging the daemon and every attached client. A lagged
/// subscriber arms THE QUIET WINDOW — the tape route's law governs this
/// face too: the ring pushes through, every push restarts the 500 ms
/// clock, and the body ends only at true quiet (never mid-flood).
pub struct OutputSseStream {
    inner: BroadcastStream<OutputChunk>,
    /// `Some` until the first poll yields it (snapshot-before-subscribe,
    /// rendered on the screen's owning thread by [`subscribe_and_snapshot`]).
    snapshot: Option<String>,
    /// The goodbye watch: `true` ends the body (clean EOF for the
    /// client — its `StreamEnded` path reports the dark).
    going_down: WatchStream<bool>,
    /// The lag law, shared with the octet tape ([`super::stream`]):
    /// armed by a `Lagged`, restarted by every push, expiring only in
    /// quiet.
    window: super::stream::QuietWindow,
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
            // The goodbye outranks the broadcast — and the window: poll
            // it first, so a shutdown never dribbles trailing frames into
            // a dying connection — the body ends, the connection
            // completes, and the daemon's exit is unblocked.
            match Pin::new(&mut this.going_down).poll_next(cx) {
                Poll::Ready(Some(true)) => return Poll::Ready(None),
                Poll::Ready(Some(false)) => {} // the watch's initial value
                Poll::Ready(None) => return Poll::Ready(None), // senders gone: down
                Poll::Pending => {}
            }
            match Pin::new(&mut this.inner).poll_next(cx) {
                Poll::Ready(Some(Ok(chunk))) => {
                    if this.window.armed() {
                        this.window.restart();
                    }
                    let data = sse::encode_output(&chunk);
                    return Poll::Ready(Some(Ok(Event::default()
                        .event(sse::OUTPUT_EVENT)
                        .data(data))));
                }
                // Slow client: a lag ARMS the quiet window — the ring
                // pushes through, and the body ends at 500 ms of true
                // quiet, never mid-flood. An OLD client reads the ended
                // body as a dark daemon (its `StreamEnded` path); that
                // price is chosen over a silently gapped screen — the
                // law governs both routes.
                Poll::Ready(Some(Err(BroadcastStreamRecvError::Lagged(missed)))) => {
                    tracing::warn!(missed, "output subscriber lagged; arming the quiet window");
                    this.window.arm();
                    continue;
                }
                // The channel dies only with the daemon itself.
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => {
                    // Nothing to push: a quiet window may lawfully
                    // expire here — the body ends, cleanly.
                    if this.window.armed() && this.window.expired(cx) {
                        tracing::info!("output quiet window expired; ending the body");
                        return Poll::Ready(None);
                    }
                    return Poll::Pending;
                }
            }
        }
    }
}

/// SSE stream over the daemon-wide lifecycle hub. Ends on the goodbye,
/// like every SSE body.
pub struct LifecycleSseStream {
    inner: BroadcastStream<LifecycleEvent>,
    settled: bool,
    announced: bool,
    /// See [`OutputSseStream::going_down`].
    going_down: WatchStream<bool>,
}

impl Stream for LifecycleSseStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            match Pin::new(&mut this.going_down).poll_next(cx) {
                Poll::Ready(Some(true)) => this.settled = true,
                Poll::Ready(Some(false)) => {}
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => {}
            }
            // An idle daemon can announce and settle in one poll. Deliver
            // an already queued announcement in order, without waiting
            // for any further traffic or replaying a missed event.
            if this.settled && this.announced {
                return Poll::Ready(None);
            }
            match Pin::new(&mut this.inner).poll_next(cx) {
                Poll::Ready(Some(Ok(event))) => {
                    this.announced |= matches!(event, LifecycleEvent::ShuttingDown { .. });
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
                _ if this.settled => return Poll::Ready(None),
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

/// SSE stream over the sampler's watch: every marked frame renders as
/// one named `stats` event. A watch has no lag to handle — the reader
/// that fell behind simply missed interim frames (the whole point of
/// latest-value telemetry). Ends on the goodbye, like every SSE body.
pub struct StatsSseStream {
    inner: WatchStream<crate::wire::StatsFrame>,
    /// See [`OutputSseStream::going_down`].
    going_down: WatchStream<bool>,
}

impl Stream for StatsSseStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        // The goodbye outranks the frames (the house discipline):
        // a shutdown never dribbles trailing telemetry into a
        // dying connection.
        match Pin::new(&mut this.going_down).poll_next(cx) {
            Poll::Ready(Some(true)) => return Poll::Ready(None),
            Poll::Ready(Some(false)) => {} // the watch's initial value
            Poll::Ready(None) => return Poll::Ready(None), // senders gone
            Poll::Pending => {}
        }
        // Straight-line — no loop to spin: a watch delivers at most one
        // value per poll and has no lag to skip (the broadcast bodies'
        // `continue` arm has no counterpart here).
        match Pin::new(&mut this.inner).poll_next(cx) {
            Poll::Ready(Some(frame)) => {
                let data =
                    serde_json::to_string(&frame).expect("stats frame serialization cannot fail");
                Poll::Ready(Some(Ok(Event::default()
                    .event(sse::STATS_EVENT)
                    .data(data))))
            }
            // The watch's senders are gone — only the daemon's own
            // drop could do that.
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

/// SSE stream over the operations registry: the snapshot event first
/// (subscribed-before-rendered — the no-gaps idiom), then one named
/// `operations` event per change. A lagged subscriber skipped forward —
/// its resync is a fresh subscription, whose snapshot re-truths the
/// in-flight list. Ends on the goodbye, like every SSE body.
pub struct OperationsSseStream {
    inner: BroadcastStream<OperationEvent>,
    /// `Some` until the first poll yields it (subscribed-before-rendered
    /// by `Operations::subscribe_and_snapshot`).
    snapshot: Option<Vec<OperationView>>,
    /// See [`OutputSseStream::going_down`].
    going_down: WatchStream<bool>,
}

impl Stream for OperationsSseStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if let Some(views) = this.snapshot.take() {
            let data = serde_json::to_string(&views).expect("operation views always serialize");
            return Poll::Ready(Some(Ok(Event::default()
                .event(sse::OPERATIONS_SNAPSHOT_EVENT)
                .data(data))));
        }
        loop {
            // The goodbye outranks the feed (the house discipline): a
            // shutdown never dribbles trailing changes into a dying
            // connection.
            match Pin::new(&mut this.going_down).poll_next(cx) {
                Poll::Ready(Some(true)) => return Poll::Ready(None),
                Poll::Ready(Some(false)) => {} // the watch's initial value
                Poll::Ready(None) => return Poll::Ready(None), // senders gone: down
                Poll::Pending => {}
            }
            match Pin::new(&mut this.inner).poll_next(cx) {
                Poll::Ready(Some(Ok(event))) => {
                    let data = serde_json::to_string(&event)
                        .expect("operation event serialization cannot fail");
                    return Poll::Ready(Some(Ok(Event::default()
                        .event(sse::OPERATIONS_EVENT)
                        .data(data))));
                }
                // Missed changes: the client re-syncs from a fresh
                // subscription's snapshot; the stream keeps going.
                Poll::Ready(Some(Err(BroadcastStreamRecvError::Lagged(missed)))) => {
                    tracing::warn!(
                        missed,
                        "operations subscriber lagged; client should resubscribe"
                    );
                    continue;
                }
                // The channel dies only with the daemon itself (the
                // registry holds a sender for life).
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}
