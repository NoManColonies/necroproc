//! The octet-stream output face (docs/protocol.md): `GET
//! /stream/{name}/output` — the process's output tape as raw bytes
//! beside the SSE route's base64 events. The motivation is CPU: the
//! old route pays a base64 encode, an SSE scan and a frame copy per
//! chunk, and every client pays the mirror; this route writes the
//! bytes as they came and reads them as they are.
//!
//! THE BODY IS THE TAPE: with `?history=true` the snapshot render (the
//! same bytes the old route base64s, under the same no-gaps order —
//! `subscribe_and_snapshot`), then every live chunk verbatim in pump
//! order; without the query the live chunks alone. NO FRAMING — the
//! transport's chunked encoding aside, what a consumer reads is what
//! the pump broadcast.
//!
//! A lag obeys THE QUIET WINDOW ([`QuietWindow`]) — the law governing
//! BOTH output routes (the SSE face arms the same window in its
//! `Lagged` arm): a lag never ends the body; the ring is pushed
//! through, every pushed payload restarts the 500 ms clock, and only
//! 500 ms of true quiet ends the body — never a flood, never mid-drain.
//! The goodbye outranks the window, as it outranks everything.

use std::convert::Infallible;
use std::pin::Pin;
use std::task::Context;
use std::task::Poll;
use std::time::Duration;

use axum::body::Body;
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::Response;
use futures_core::Stream;
use tokio::time::Instant;
use tokio::time::Sleep;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::wrappers::WatchStream;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;

use crate::entity::OutputChunk;
use crate::wire::ApiError;
use crate::wire::stream;

use super::GoingDown;
use super::OutputQuery;
use super::Shared;
use super::lookup;

/// `GET /stream/{name}/output` — the output tape as
/// `application/octet-stream`: the snapshot (with `?history=true`)
/// then every live chunk, raw. Ends with the daemon's goodbye, as
/// every stream body does; a lagged subscriber ends at the quiet
/// window ([`OutputTapeStream`]).
pub(super) async fn stream_output(
    State(config): State<super::ConfigShared>,
    State(grimoire): State<Shared>,
    State(going_down): State<GoingDown>,
    Path(name): Path<String>,
    Query(query): Query<OutputQuery>,
) -> Result<Response, ApiError> {
    let meta = lookup(&grimoire, &config, &name)?;
    let (rx, snapshot) = if query.history.unwrap_or(false) {
        let (rx, snapshot) = super::sse::subscribe_and_snapshot(&meta).await;
        (rx, Some(snapshot))
    } else {
        // No history: no render, no query — the live chunks alone.
        (meta.output_tx.subscribe(), None)
    };
    let body = Body::from_stream(OutputTapeStream {
        inner: BroadcastStream::new(rx),
        snapshot,
        going_down: WatchStream::new(going_down),
        window: QuietWindow::new(),
    });
    Ok(Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, stream::OUTPUT_MEDIA_TYPE)
        .body(body)
        .expect("the octet response always builds"))
}

/// THE QUIET WINDOW — the lag law both output routes obey. A lag ARMS
/// it; the armed window expires only when nothing has been pushed for
/// its whole span: each payload the subscriber pushes restarts the
/// clock, so a backlog is never cut mid-drain and a drop never lands
/// in a flood (a resync lands with the pump idle). A subscriber that
/// never lags has no window. The house `Sleep` idiom (axum's
/// `KeepAliveStream` shapes the same wheel).
pub(crate) struct QuietWindow {
    sleep: Option<Pin<Box<Sleep>>>,
}

impl QuietWindow {
    /// The window's span: 500 ms of quiet before a lagged body ends.
    pub(crate) const SPAN: Duration = Duration::from_millis(500);

    pub(crate) fn new() -> Self {
        Self { sleep: None }
    }

    /// A lag: arm the window. Already armed — the standing deadline
    /// stays (the pushed payloads restart it; a second lag moves
    /// nothing).
    pub(crate) fn arm(&mut self) {
        if self.sleep.is_none() {
            self.sleep = Some(Box::pin(tokio::time::sleep(Self::SPAN)));
        }
    }

    /// Whether a lag has armed the window.
    pub(crate) fn armed(&self) -> bool {
        self.sleep.is_some()
    }

    /// A payload pushed while armed: the clock restarts — the window
    /// can expire only when there is nothing left to push.
    pub(crate) fn restart(&mut self) {
        if let Some(sleep) = self.sleep.as_mut() {
            sleep.as_mut().reset(Instant::now() + Self::SPAN);
        }
    }

    /// Poll the window: `true` — its whole span passed in quiet, the
    /// body must end; `false` — it holds (or was never armed).
    pub(crate) fn expired(&mut self, cx: &mut Context<'_>) -> bool {
        match self.sleep.as_mut() {
            Some(sleep) => matches!(sleep.as_mut().poll(cx), Poll::Ready(())),
            None => false,
        }
    }
}

/// The output tape as a raw byte stream: the snapshot first (when
/// history was asked), then every live chunk verbatim — no event
/// names, no base64, no framing. Never terminates while the daemon
/// lives and the subscriber keeps up: the channel lives in the
/// metadata, which outlives every attempt (restart-immune, like the
/// SSE face). Two ends exist: the daemon's goodbye, and the quiet
/// window's expiry after a lag — both end the body cleanly.
pub struct OutputTapeStream {
    inner: BroadcastStream<OutputChunk>,
    /// `Some` until the first poll yields it (snapshot-before-subscribe,
    /// rendered on the screen's owning thread by `subscribe_and_snapshot`);
    /// `None` on the live-only posture.
    snapshot: Option<String>,
    /// The goodbye watch: `true` ends the body (clean EOF for the
    /// client).
    going_down: WatchStream<bool>,
    /// The lag law: armed by a `Lagged`, restarted by every push,
    /// expiring only in quiet.
    window: QuietWindow,
}

impl Stream for OutputTapeStream {
    type Item = Result<bytes::Bytes, Infallible>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if let Some(snapshot) = this.snapshot.take() {
            return Poll::Ready(Some(Ok(bytes::Bytes::from(snapshot.into_bytes()))));
        }
        loop {
            // The goodbye outranks everything — the window included: a
            // shutdown never dribbles trailing bytes into a dying
            // connection; the body ends, the daemon's exit unblocks.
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
                    return Poll::Ready(Some(Ok(bytes::Bytes::from(chunk.as_slice().to_vec()))));
                }
                // Slow client: a lag ARMS the window — the ring is
                // pushed through, and the body ends only at 500 ms of
                // true quiet (never mid-flood). The client's recovery
                // is its own fresh subscription.
                Poll::Ready(Some(Err(BroadcastStreamRecvError::Lagged(missed)))) => {
                    tracing::warn!(
                        missed,
                        "output tape subscriber lagged; arming the quiet window"
                    );
                    this.window.arm();
                    continue;
                }
                // The channel dies only with the daemon itself.
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => {
                    // Nothing to push: this is where a quiet window may
                    // lawfully expire. Armed and spanned out — the body
                    // ends, cleanly.
                    if this.window.armed() && this.window.expired(cx) {
                        tracing::info!("output tape quiet window expired; ending the body");
                        return Poll::Ready(None);
                    }
                    return Poll::Pending;
                }
            }
        }
    }
}
