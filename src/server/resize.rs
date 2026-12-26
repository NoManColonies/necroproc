use std::collections::HashMap;
use std::convert::Infallible;
use std::num::NonZeroU16;
use std::pin::Pin;
use std::sync::Arc;
use std::task::Context;
use std::task::Poll;
use std::time::SystemTime;

use axum::Json;
use axum::extract::Query;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::response::sse::Event;
use axum::response::sse::KeepAlive;
use axum::response::sse::Sse;
use futures_core::Stream;
use parking_lot::Mutex;
use tokio_stream::wrappers::WatchStream;

use crate::entity::ProcessName;
use crate::supervisor::Grimoire;
use crate::wire::ApiError;
use crate::wire::LifecycleEvent;
use crate::wire::ResizeRequest;
use crate::wire::ResizeResponse;
use crate::wire::ResizeSeatGrant;
use crate::wire::sse;

use super::Failure;
use super::GoingDown;
use super::Shared;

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
pub(super) async fn sse_resize_seat(
    State(config): State<super::ConfigShared>,
    State(seat): State<ResizeSeat>,
    State(grimoire): State<Shared>,
    State(going_down): State<GoingDown>,
    Query(mut claim): Query<SeatClaimQuery>,
) -> Response {
    claim.process = match super::resolve(&config.current(), claim.process.as_str()) {
        Ok(name) => name,
        Err(error) => return error.into_response(),
    };
    // The conversation names a real process — the frozen unknown-name
    // grammar; the seat exists to serve a process's geometry.
    if claim.task {
        match super::tasks::lookup(&grimoire, &claim.process) {
            Err(failure) => return failure.into_response(),
            Ok(Some(run)) if run.running() => {
                return Failure(
                    ApiError::new(format!("{} is already running", claim.process)),
                    StatusCode::CONFLICT,
                )
                .into_response();
            }
            _ => {}
        }
    }
    if !grimoire.metadata.read().contains_key(&claim.process)
        && grimoire.tasks.get(&claim.process).is_none()
    {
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
pub(super) struct SeatClaimQuery {
    process: ProcessName,
    #[serde(default)]
    task: bool,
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
pub(super) async fn resize(
    State(config): State<super::ConfigShared>,
    State(grimoire): State<Shared>,
    State(seat): State<ResizeSeat>,
    Json(mut request): Json<ResizeRequest>,
) -> Result<Json<ResizeResponse>, Failure> {
    // A grant returns the canonical identity. Clients may also repeat
    // the original operand, which still has to match the lease below.
    if !seat.holds(&request.process, &request.token) {
        request.process = super::resolve(&config.current(), request.process.as_str())?;
    }
    // Who are you talking about? The frozen unknown-name grammar
    // answers before any gate — an unknown process can never hold a
    // seat, so the token verdict would be meaningless noise.
    if !grimoire.metadata.read().contains_key(&request.process)
        && grimoire.tasks.get(&request.process).is_none()
    {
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
            let changed = grimoire
                .tasks
                .resize(
                    &request.process,
                    crate::wire::ScreenGeometry {
                        rows: rows.get(),
                        cols: cols.get(),
                        scrollback_capacity: grimoire.boot_geometry.scrollback_capacity,
                    },
                )
                .unwrap_or_else(|| grimoire.resize_one(&request.process, rows, cols));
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
    pub(super) fn claim(&self, grimoire: Shared, process: ProcessName) -> Option<SeatLease> {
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
    pub(super) fn holds(&self, process: &ProcessName, token: &str) -> bool {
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
    pub(super) fn release(&self, token: &str, process: &ProcessName, grimoire: &Grimoire) {
        let mut holders = self.holders.lock();
        if holders.get(process).map(String::as_str) != Some(token) {
            return;
        }
        holders.remove(process);
        if grimoire.tasks.release_seat(process) {
            return;
        }
        tracing::debug!(process = %process.as_str(), "the resize seat is free");
        let _ = grimoire.events.send(LifecycleEvent::ResizeSeatFreed {
            process: process.clone(),
        });
    }
}

/// The holding, as an owned value: the open `/sse/resize-seat` stream
/// keeps the lease; the connection's end (any kind) drops it.
pub(super) struct SeatLease {
    seat: ResizeSeat,
    pub(super) token: String,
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
