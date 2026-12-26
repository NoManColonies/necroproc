//! The client's two faces on a process's output and the recovery law
//! between them. THE OCTET FACE FIRST: [`crate::wire::stream`]'s tape
//! route hands the socket's bytes to the consumer untouched — no copy,
//! no parse. AN OLDER DAEMON has no tape route: its absence is axum's
//! bare 404 (an empty body, where the daemon's own refusals always
//! carry the `ApiError` JSON), and the stream opens
//! `GET /sse/output/{name}` instead, adapting the old face's two
//! events into the same items. Terminal viewers also use the framed
//! route: a raw HTTP body can split a daemon output chunk and expose
//! a partially parsed hook dump between draws.
//!
//! THE RECOVERY IS THE CLIENT'S OWN, and the daemon's quiet window is
//! what makes it cheap — the daemon has already waited for quiet, so
//! no calm-detection lives here. A body's end (a clean EOF or a
//! transport death — both are "the body ended") asks `/health`.
//! Answered: [`Output::Reset`] goes to the consumer (the parser is
//! replaced, tail speaks the gap), the connect ritual's
//! [`super::backoff`] waits — the attempt counter never resets, so
//! flapping climbs to the cap — and the stream resubscribes with the
//! same history flag. Unanswered: the stream ends — every consumer
//! already reads that as dark. A resubscribe refused with the daemon's
//! own 404 `ApiError` (the name is gone — the non-empty message; the
//! bare 404 is the fallback's face) ends the stream the same way. And
//! THREE CONSECUTIVE RESUBSCRIBES THAT DELIVER NO BYTE end it too —
//! the goodbye race: `/health` still answers for a moment while every
//! new body ends at once, and the socket's disappearance ends the
//! rest. A byte from any body resets the count; a body that ends
//! byte-less and an open that fails both count as one.
//!
//! A frame that lies about the wire (the old face's base64, against a
//! version-skewed daemon) is fatal — [`ClientError::Wire`], fail
//! loud, the old consumers' exact face; no resubscribe fixes a wire
//! disagreement.

use std::future::Future;
use std::pin::Pin;
use std::task::Context;
use std::task::Poll;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use bytes::Bytes;
use futures_core::Stream;
use snafu::IntoError;
use tokio::time::Sleep;

use crate::error::client::ClientError;
use crate::error::client::WireSnafu;
use crate::rpc::Client;
use crate::rpc::sse::SseStream;
use crate::wire::sse::OUTPUT_EVENT;
use crate::wire::sse::SNAPSHOT_EVENT;
use crate::wire::sse::decode_output;

/// One item off a process's output stream. `Feed` carries the bytes —
/// the tape's raw chunks, or the old face's decoded frames; `Reset`
/// names the gap: the body ended, the daemon answered `/health`, and
/// a fresh body is on its way — the consumer replaces what it built
/// from the old one (a parser re-seeds from the new snapshot; a
/// follower speaks the gap on stderr and keeps writing).
#[derive(Debug, PartialEq, Eq)]
pub enum Output {
    Feed(Bytes),
    Reset,
}

/// The process's output, whichever face answered, with the recovery
/// riding inside. Dropping it closes the body; the daemon's own
/// lifetime never depends on a consumer.
pub struct OutputStream {
    /// The tape route's name-filled form — the error context the
    /// consumer's own end-of-stream story names, whichever face
    /// carried the bytes.
    route: String,
    inner: Pin<Box<Machine>>,
}

impl OutputStream {
    /// Open the stream: the octet face first, the SSE face for an
    /// older daemon. The handshake's refusal comes straight back — an
    /// unknown name is the caller's `?` (the ordinary error line), a
    /// dead daemon the ordinary connect story. The recovery starts
    /// when the first body ends.
    pub(crate) async fn open(
        client: &Client,
        name: &str,
        history: bool,
        framed: bool,
    ) -> Result<Self, ClientError> {
        let body = open_body(client, name, history, framed).await?;
        Ok(Self {
            route: if framed {
                format!("/sse/output/{}", crate::wire::encoded(name))
            } else {
                crate::wire::stream::output_route(name)
            },
            inner: Box::pin(Machine {
                client: client.clone(),
                name: name.to_owned(),
                history,
                framed,
                phase: Phase::Body(body),
                backoff_attempt: 0,
                entropy: entropy(),
                resubscribed: false,
                fed_since_open: false,
                empty_resubscribes: 0,
            }),
        })
    }

    /// The stream's route — the name-filled tape route.
    pub fn route(&self) -> &str {
        &self.route
    }
}

impl Stream for OutputStream {
    type Item = Result<Output, ClientError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.get_mut().inner.as_mut().poll_next(cx)
    }
}

/// One open body: the tape, or the old face adapted. Each carries the
/// route string its errors name — a wire lie names the face that lied.
enum Body {
    Octet {
        inner: Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>> + Send>>,
    },
    Sse {
        route: String,
        inner: SseStream,
        /// The old face always opens with the snapshot event; a
        /// history-less consumer discards it (the live chunks alone).
        /// Per body: every open of this face skips it afresh.
        skip_snapshot: bool,
    },
}

impl Body {
    /// Poll the body for its next item. Transport deaths are a body's
    /// end — `Ready(None)` — the recovery's `/health` asks the only
    /// question that matters; the error's own story never reaches the
    /// consumer. A wire lie is fatal: the `Err` item rides out.
    fn poll_output(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Output, ClientError>>> {
        match self {
            Body::Octet { inner, .. } => loop {
                match inner.as_mut().poll_next(cx) {
                    Poll::Ready(Some(Ok(bytes))) => {
                        // A zero-length chunk is the transport's
                        // noise, never the tape's — it would reset
                        // the goodbye guard on a body that delivered
                        // nothing.
                        if bytes.is_empty() {
                            continue;
                        }
                        return Poll::Ready(Some(Ok(Output::Feed(bytes))));
                    }
                    Poll::Ready(Some(Err(_))) | Poll::Ready(None) => return Poll::Ready(None),
                    Poll::Pending => return Poll::Pending,
                }
            },
            Body::Sse {
                route,
                inner,
                skip_snapshot,
            } => loop {
                match Pin::new(&mut *inner).poll_next(cx) {
                    Poll::Ready(Some(Ok(event))) => match event.name.as_str() {
                        // The history-less consumer discards the
                        // opening snapshot — once per body.
                        SNAPSHOT_EVENT if *skip_snapshot => {
                            *skip_snapshot = false;
                            continue;
                        }
                        SNAPSHOT_EVENT | OUTPUT_EVENT => match decode_output(&event.data) {
                            Ok(chunk) => {
                                return Poll::Ready(Some(Ok(Output::Feed(Bytes::from(
                                    chunk.as_slice().to_vec(),
                                )))));
                            }
                            Err(source) => {
                                return Poll::Ready(Some(Err(WireSnafu {
                                    route: route.clone(),
                                }
                                .into_error(source))));
                            }
                        },
                        // Unknown names ride for forward compatibility.
                        _ => continue,
                    },
                    Poll::Ready(Some(Err(_))) | Poll::Ready(None) => return Poll::Ready(None),
                    Poll::Pending => return Poll::Pending,
                }
            },
        }
    }
}

/// The recovery machine under the stream: the phases between bodies —
/// probe `/health`, deliver the reset, wait the backoff, open again —
/// each attempt the goodbye guard's subject once it delivers no byte.
struct Machine {
    client: Client,
    name: String,
    history: bool,
    framed: bool,
    phase: Phase,
    /// The connect ritual's schedule, never reset: repeated drops
    /// climb to the cap and stay there.
    backoff_attempt: u32,
    entropy: u64,
    /// Whether the open body arrived after a recovery — the initial
    /// body is no resubscribe, so its empty end is the ordinary
    /// recovery cycle, not the guard's.
    resubscribed: bool,
    /// Whether the open body has fed a byte (any body's byte clears
    /// the guard's count).
    fed_since_open: bool,
    /// Consecutive resubscribes that delivered no byte — bodies that
    /// ended byte-less and opens that failed, one count.
    empty_resubscribes: u32,
}

enum Phase {
    /// The match's seat-saver — never observed: every lap takes the
    /// phase out, and every arm either puts a real phase back or
    /// returns.
    Empty,
    Body(Body),
    /// The body ended; `/health` is the next question — the future's
    /// error value carries nothing (the verdict is binary).
    Probing(Pin<Box<dyn Future<Output = Result<(), ()>> + Send>>),
    /// Health answered: the reset speaks next, the backoff wait
    /// already running under it.
    Reset {
        sleep: Pin<Box<Sleep>>,
    },
    Backoff(Pin<Box<Sleep>>),
    /// The resubscribe in flight.
    Opening(Pin<Box<dyn Future<Output = Result<Body, ClientError>> + Send>>),
}

/// The goodbye guard's verdict: three empty resubscribes, no more.
const GOODBYE_GUARD: u32 = 3;

impl Stream for Machine {
    type Item = Result<Output, ClientError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            // One phase per lap, taken out — the arms own it, and the
            // only way through is a real phase back or a return.
            match std::mem::replace(&mut this.phase, Phase::Empty) {
                Phase::Empty => unreachable!("no lap ever parks the empty phase"),
                Phase::Body(mut body) => match body.poll_output(cx) {
                    Poll::Ready(Some(item)) => {
                        if matches!(item, Ok(Output::Feed(_))) {
                            this.fed_since_open = true;
                            this.empty_resubscribes = 0;
                        }
                        this.phase = Phase::Body(body);
                        return Poll::Ready(Some(item));
                    }
                    Poll::Ready(None) => {
                        // THE BODY ENDED. The goodbye guard first: a
                        // resubscribed body that never fed a byte is
                        // one more empty resubscribe — the third ends
                        // the stream (the daemon is going down; every
                        // further lap would end the same way).
                        if this.resubscribed && !this.fed_since_open {
                            this.empty_resubscribes += 1;
                            if this.empty_resubscribes >= GOODBYE_GUARD {
                                return Poll::Ready(None);
                            }
                        }
                        let client = this.client.clone();
                        this.phase = Phase::Probing(Box::pin(async move {
                            // The connect ritual's per-probe cap: a
                            // daemon that hangs mid-goodbye is dark
                            // for the recovery's purposes too — the
                            // probe never wedges the stream. The
                            // error value carries nothing: "anything
                            // but a clean answer" is one verdict.
                            match tokio::time::timeout(super::PROBE_TIMEOUT, client.health()).await
                            {
                                Ok(answer) => answer.map_err(|_| ()),
                                Err(_elapsed) => Err(()),
                            }
                        }));
                    }
                    Poll::Pending => {
                        this.phase = Phase::Body(body);
                        return Poll::Pending;
                    }
                },
                Phase::Probing(mut probe) => match probe.as_mut().poll(cx) {
                    // Answered: the reset speaks first, the backoff
                    // wait runs under it, then the resubscribe. The
                    // schedule is the connect ritual's, the attempt
                    // counter never resetting.
                    Poll::Ready(Ok(())) => {
                        let delay = super::backoff(this.backoff_attempt, this.entropy);
                        this.backoff_attempt += 1;
                        this.phase = Phase::Reset {
                            sleep: Box::pin(tokio::time::sleep(delay)),
                        };
                    }
                    // Unanswered — dark. Every consumer reads the end
                    // the old way: the daemon shut down.
                    Poll::Ready(Err(_)) => return Poll::Ready(None),
                    Poll::Pending => {
                        this.phase = Phase::Probing(probe);
                        return Poll::Pending;
                    }
                },
                Phase::Reset { sleep } => {
                    // The reset speaks, the wait already ticking
                    // under it (started when `/health` answered).
                    this.phase = Phase::Backoff(sleep);
                    return Poll::Ready(Some(Ok(Output::Reset)));
                }
                Phase::Backoff(mut sleep) => match sleep.as_mut().poll(cx) {
                    Poll::Ready(()) => {
                        let client = this.client.clone();
                        let name = this.name.clone();
                        let history = this.history;
                        let framed = this.framed;
                        this.phase = Phase::Opening(Box::pin(async move {
                            open_body(&client, &name, history, framed).await
                        }));
                    }
                    Poll::Pending => {
                        this.phase = Phase::Backoff(sleep);
                        return Poll::Pending;
                    }
                },
                Phase::Opening(mut open) => match open.as_mut().poll(cx) {
                    Poll::Ready(Ok(body)) => {
                        this.fed_since_open = false;
                        this.resubscribed = true;
                        this.phase = Phase::Body(body);
                    }
                    Poll::Ready(Err(err)) => {
                        // The name is GONE — the daemon said so
                        // itself (its 404 carries the `ApiError`
                        // body): the stream ends, the ordinary dark.
                        if is_gone(&err) {
                            return Poll::Ready(None);
                        }
                        // Any other refusal is an attempt that
                        // delivered no byte — the goodbye guard
                        // counts it with the byte-less bodies, the
                        // backoff waits between laps, no new reset
                        // speaks (the consumer already reset once).
                        this.empty_resubscribes += 1;
                        if this.empty_resubscribes >= GOODBYE_GUARD {
                            return Poll::Ready(None);
                        }
                        let delay = super::backoff(this.backoff_attempt, this.entropy);
                        this.backoff_attempt += 1;
                        this.phase = Phase::Backoff(Box::pin(tokio::time::sleep(delay)));
                    }
                    Poll::Pending => {
                        this.phase = Phase::Opening(open);
                        return Poll::Pending;
                    }
                },
            }
        }
    }
}

/// The daemon's own refusal, naming the disappearance: a 404 whose
/// body carried the `ApiError` message. The bare 404 — the empty
/// message — is the fallback's face, never the gone-name's.
fn is_gone(err: &ClientError) -> bool {
    matches!(
        err,
        ClientError::Api {
            status: 404,
            message,
            ..
        } if !message.is_empty()
    )
}

/// Open one body: the octet face first; a bare 404 — axum's
/// route-miss, an empty body — sends the open to the old face. The
/// daemon's own refusals and transport deaths ride back as they are.
async fn open_body(
    client: &Client,
    name: &str,
    history: bool,
    framed: bool,
) -> Result<Body, ClientError> {
    if !framed {
        let mut route = crate::wire::stream::output_route(name);
        if history {
            route.push_str("?history=true");
        }
        match client.octet(&route).await {
            Ok(stream) => {
                return Ok(Body::Octet {
                    inner: Box::pin(stream),
                });
            }
            Err(ClientError::Api {
                status: 404,
                ref message,
                ..
            }) if message.is_empty() => {}
            Err(err) => return Err(err),
        }
    }
    let sse_route = format!("/sse/output/{}", crate::wire::encoded(name));
    let inner = client.sse(&sse_route).await?;
    Ok(Body::Sse {
        route: sse_route,
        inner,
        skip_snapshot: !history,
    })
}

/// Jitter entropy — the connect ritual's own source, wall-clock
/// sub-second nanos.
fn entropy() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|now| now.subsec_nanos() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::OutputStream;
    use bytes::Bytes;
    use std::convert::Infallible;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use crate::rpc::Client;
    use crate::rpc::output::Output;

    /// The old face's payload encoding, straight from the wire module.
    fn b64(text: &str) -> String {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(text)
    }

    /// A scratch daemon on a temp UDS — the real server's idiom
    /// (`src/server/tests`): real socket, real client protocol. The
    /// socket path is seq-numbered; a dead test binary's corpse goes
    /// before the bind.
    async fn serve(router: axum::Router) -> PathBuf {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "necroproc-output-{}-{seq}.sock",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let listener = tokio::net::UnixListener::bind(&path).expect("bind the test socket");
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        path
    }

    fn client(path: &std::path::Path) -> Client {
        Client::bind(path).expect("bind the test client")
    }

    /// The tape's beats, one per request to `/stream/{name}/output`:
    /// a list of chunks (the body ends after them), a list of chunks
    /// and then a body that never ends (the live tape's shape), or the
    /// body that never ends. Beyond the last beat the body ends empty.
    enum Beat {
        Chunks(Vec<&'static [u8]>),
        ChunksThenPending(Vec<&'static [u8]>),
        Pending,
    }

    struct Tape {
        hits: AtomicUsize,
        beats: Vec<Beat>,
    }

    fn tape_router(tape: Arc<Tape>, health: Arc<AtomicUsize>) -> axum::Router {
        use axum::routing::get;
        axum::Router::new()
            .route(
                "/health",
                get(move || async move {
                    health.fetch_add(1, Ordering::Relaxed);
                    "ok"
                }),
            )
            .route(
                "/stream/{name}/output",
                get(move |_path: axum::extract::Path<String>| async move {
                    use tokio_stream::StreamExt;
                    let hit = tape.hits.fetch_add(1, Ordering::Relaxed);
                    match tape.beats.get(hit) {
                        Some(Beat::Chunks(chunks)) => {
                            let chunks: Vec<Result<Bytes, Infallible>> = chunks
                                .iter()
                                .map(|chunk| Ok(Bytes::from_static(chunk)))
                                .collect();
                            axum::body::Body::from_stream(tokio_stream::iter(chunks))
                        }
                        Some(Beat::ChunksThenPending(chunks)) => {
                            let chunks: Vec<Result<Bytes, Infallible>> = chunks
                                .iter()
                                .map(|chunk| Ok(Bytes::from_static(chunk)))
                                .collect();
                            let body = tokio_stream::iter(chunks).chain(tokio_stream::pending());
                            axum::body::Body::from_stream(body)
                        }
                        Some(Beat::Pending) | None => {
                            axum::body::Body::from_stream(tokio_stream::pending::<
                                Result<Bytes, Infallible>,
                            >())
                        }
                    }
                }),
            )
            .route(
                "/sse/output/{name}",
                get(|| async {
                    use tokio_stream::StreamExt;
                    let frames: Vec<Result<axum::response::sse::Event, Infallible>> = vec![
                        Ok(axum::response::sse::Event::default()
                            .event("snapshot")
                            .data(b64("SNAP-126"))),
                        Ok(axum::response::sse::Event::default()
                            .event("output")
                            .data(b64("live-126"))),
                    ];
                    let body = tokio_stream::iter(frames).chain(tokio_stream::pending());
                    axum::response::sse::Sse::new(body)
                }),
            )
    }

    /// Collect the stream's items until it ends.
    async fn drain(stream: &mut OutputStream) -> Vec<Output> {
        use tokio_stream::StreamExt;
        let mut items = Vec::new();
        while let Some(item) = stream.next().await {
            items.push(item.expect("the stream never lies in these tests"));
        }
        items
    }

    /// Take exactly `n` items — for the stream that has no end to wait
    /// for (the live tape's body stays open).
    async fn take(stream: &mut OutputStream, n: usize) -> Vec<Output> {
        use tokio_stream::StreamExt;
        let mut items = Vec::new();
        while items.len() < n {
            let item = stream
                .next()
                .await
                .expect("a live body has no end: the item arrives");
            items.push(item.expect("the stream never lies in these tests"));
        }
        items
    }

    #[tokio::test]
    async fn terminal_output_uses_complete_frames_even_with_a_raw_route() {
        let tape = Arc::new(Tape {
            hits: AtomicUsize::new(0),
            beats: vec![Beat::Pending],
        });
        let path = serve(tape_router(tape.clone(), Arc::default())).await;
        let mut stream = client(&path).output_frames("x").await.expect("open frames");
        assert_eq!(
            take(&mut stream, 2).await,
            [
                Output::Feed(Bytes::from_static(b"SNAP-126")),
                Output::Feed(Bytes::from_static(b"live-126")),
            ]
        );
        assert_eq!(tape.hits.load(Ordering::Relaxed), 0);
        std::fs::remove_file(path).expect("remove the test socket");
    }

    /// A live body stays open: no further item within a short window.
    async fn nothing_follows(stream: &mut OutputStream) {
        use tokio_stream::StreamExt;
        assert!(
            tokio::time::timeout(Duration::from_millis(300), stream.next())
                .await
                .is_err(),
            "nothing follows a live body"
        );
    }

    /// THE TAPE, UNTOUCHED: the socket's bytes reach the consumer
    /// exactly as the body served them — invalid UTF-8, an SSE-shaped
    /// `\n\n`, whatever — no decode, no framing hunt, no reset. The
    /// arbitrary chunking of the transport changes nothing. The body
    /// stays open, as a live tape does: the two chunks are taken, then
    /// nothing may follow.
    #[tokio::test]
    async fn the_octet_face_hands_the_socket_bytes_untouched() {
        let tape = Arc::new(Tape {
            hits: AtomicUsize::new(0),
            beats: vec![Beat::ChunksThenPending(vec![
                b"\x1b[2J\x1b[H",
                b"\xff\xfe event: output\n\nmore\x7fbytes",
            ])],
        });
        let socket = serve(tape_router(
            Arc::clone(&tape),
            Arc::new(AtomicUsize::new(0)),
        ))
        .await;
        let client = client(&socket);
        let mut stream = client
            .output_stream("x", true)
            .await
            .expect("the tape opens");
        let items = take(&mut stream, 2).await;
        nothing_follows(&mut stream).await;
        let fed = items
            .iter()
            .map(|item| match item {
                Output::Feed(bytes) => bytes.to_vec(),
                Output::Reset => panic!("a reset on a body that never dropped"),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            fed.concat(),
            b"\x1b[2J\x1b[H\xff\xfe event: output\n\nmore\x7fbytes".to_vec(),
            "the tape's bytes, verbatim, across the transport's chunks"
        );
        assert_eq!(tape.hits.load(Ordering::Relaxed), 1, "one body, no resync");
    }

    /// AN OLDER DAEMON: no tape route — the bare 404 — and the stream
    /// opens the old face instead, its two events adapted into the
    /// same items (the snapshot kept, history was asked).
    #[tokio::test]
    async fn an_older_daemon_falls_back_to_the_sse_face() {
        // No /stream route: the router is the older daemon's world.
        use axum::routing::get;
        let router = axum::Router::new()
            .route("/health", get(|| async { "ok" }))
            .route(
                "/sse/output/{name}",
                get(|| async {
                    use tokio_stream::StreamExt;
                    let frames: Vec<Result<axum::response::sse::Event, Infallible>> = vec![
                        Ok(axum::response::sse::Event::default()
                            .event("snapshot")
                            .data(b64("SNAP-126"))),
                        Ok(axum::response::sse::Event::default()
                            .event("output")
                            .data(b64("live-126"))),
                    ];
                    let body = tokio_stream::iter(frames).chain(tokio_stream::pending());
                    axum::response::sse::Sse::new(body)
                }),
            );
        let socket = serve(router).await;
        let client = client(&socket);
        let mut stream = client
            .output_stream("x", true)
            .await
            .expect("the old face answers the fallback");
        // The old face's stream stays open too: the two events are
        // taken, then nothing may follow.
        let items = take(&mut stream, 2).await;
        assert_eq!(
            items,
            vec![
                Output::Feed(Bytes::from_static(b"SNAP-126")),
                Output::Feed(Bytes::from_static(b"live-126")),
            ],
            "the old face's two events, decoded into the same items"
        );
        nothing_follows(&mut stream).await;
    }

    /// THE RECOVERY, LIVE: the body dropped, the daemon answered
    /// `/health`, the reset spoke, and the fresh body's bytes follow —
    /// the same history flag, the consumer none the wiser. The fresh
    /// body stays open, as a live tape does, so the stream has no end
    /// to wait for: the three items are taken, then nothing may follow.
    #[tokio::test]
    async fn a_dropped_body_with_a_live_daemon_resyncs() {
        let tape = Arc::new(Tape {
            hits: AtomicUsize::new(0),
            beats: vec![
                Beat::Chunks(vec![b"first-126"]),
                Beat::ChunksThenPending(vec![b"second-126"]),
            ],
        });
        let health = Arc::new(AtomicUsize::new(0));
        let socket = serve(tape_router(Arc::clone(&tape), Arc::clone(&health))).await;
        let client = client(&socket);
        let mut stream = client
            .output_stream("x", true)
            .await
            .expect("the tape opens");
        let items = take(&mut stream, 3).await;
        assert_eq!(
            items,
            vec![
                Output::Feed(Bytes::from_static(b"first-126")),
                Output::Reset,
                Output::Feed(Bytes::from_static(b"second-126")),
            ],
            "the drop, the reset, the fresh body"
        );
        // The live body stays open: no further item, so no second
        // probe — `health` below counts the drops the stream saw.
        nothing_follows(&mut stream).await;
        assert_eq!(health.load(Ordering::Relaxed), 1, "one probe per drop");
    }

    /// THE DARK END: the body dropped and `/health` met silence — the
    /// stream ends, the old story (the daemon shut down), no reset.
    #[tokio::test]
    async fn a_dropped_body_with_a_dark_daemon_ends() {
        use axum::http::StatusCode;
        use axum::routing::get;
        let tape = Arc::new(Tape {
            hits: AtomicUsize::new(0),
            beats: vec![Beat::Chunks(vec![b"first-126"])],
        });
        // The dark world: the tape route answers once, `/health`
        // never answers clean.
        let router = axum::Router::new()
            .route(
                "/health",
                get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
            )
            .route(
                "/stream/{name}/output",
                get(move |_p: axum::extract::Path<String>| async move {
                    match tape.beats.first() {
                        Some(Beat::Chunks(chunks)) => {
                            let chunks: Vec<Result<Bytes, Infallible>> = chunks
                                .iter()
                                .map(|chunk| Ok(Bytes::from_static(chunk)))
                                .collect();
                            axum::body::Body::from_stream(tokio_stream::iter(chunks))
                        }
                        _ => axum::body::Body::from_stream(tokio_stream::pending::<
                            Result<Bytes, Infallible>,
                        >()),
                    }
                }),
            );
        let socket = serve(router).await;
        let client = client(&socket);
        let mut stream = client
            .output_stream("x", true)
            .await
            .expect("the tape opens");
        let items = drain(&mut stream).await;
        assert_eq!(
            items,
            vec![Output::Feed(Bytes::from_static(b"first-126"))],
            "the drop ends the stream: dark, no reset"
        );
    }

    /// THE VANISHED NAME: the body dropped, the daemon answered, and
    /// the resubscribe met the daemon's own 404 `ApiError` (the name
    /// is GONE — the non-empty message) — the stream ends as dark.
    #[tokio::test]
    async fn a_resync_refused_for_a_vanished_name_ends() {
        use axum::http::StatusCode;
        use axum::response::IntoResponse;
        use axum::routing::get;
        let hits = Arc::new(AtomicUsize::new(0));
        let health = Arc::new(AtomicUsize::new(0));
        let route_hits = Arc::clone(&hits);
        let router = axum::Router::new()
            .route(
                "/health",
                get(move || async move {
                    health.fetch_add(1, Ordering::Relaxed);
                    "ok"
                }),
            )
            .route(
                "/stream/gone/output",
                get(move || async move {
                    if route_hits.fetch_add(1, Ordering::Relaxed) == 0 {
                        return axum::body::Body::from_stream(tokio_stream::iter(vec![Ok::<
                            Bytes,
                            Infallible,
                        >(
                            Bytes::from_static(b"first-126"),
                        )]))
                        .into_response();
                    }
                    // The daemon's own refusal: the name is gone.
                    (
                        StatusCode::NOT_FOUND,
                        axum::Json(serde_json::json!({"error": "no such process: gone"})),
                    )
                        .into_response()
                }),
            );
        let socket = serve(router).await;
        let client = client(&socket);
        let mut stream = client
            .output_stream("gone", true)
            .await
            .expect("the first body opens");
        let items = drain(&mut stream).await;
        assert_eq!(
            items,
            vec![
                Output::Feed(Bytes::from_static(b"first-126")),
                Output::Reset,
            ],
            "the drop, the reset, then the refusal ends the stream"
        );
        assert_eq!(
            hits.load(Ordering::Relaxed),
            2,
            "one body, one refused resubscribe"
        );
    }

    /// THE GOODBYE RACE: `/health` still answers while every new body
    /// ends before a byte — three empty resubscribes, and the stream
    /// ends as dark (no fourth probe, no fourth lap).
    #[tokio::test]
    async fn three_empty_resubscribes_end_as_dark() {
        let tape = Arc::new(Tape {
            hits: AtomicUsize::new(0),
            beats: vec![
                Beat::Chunks(vec![b"first-126"]),
                Beat::Chunks(vec![]),
                Beat::Chunks(vec![]),
                Beat::Chunks(vec![]),
                Beat::Pending, // never reached: the guard ends the stream
            ],
        });
        let health = Arc::new(AtomicUsize::new(0));
        let socket = serve(tape_router(Arc::clone(&tape), Arc::clone(&health))).await;
        let client = client(&socket);
        let mut stream = client
            .output_stream("x", true)
            .await
            .expect("the tape opens");
        let items = drain(&mut stream).await;
        assert_eq!(
            items,
            vec![
                Output::Feed(Bytes::from_static(b"first-126")),
                Output::Reset,
                Output::Reset,
                Output::Reset,
            ],
            "one reset per answered drop, then the guard's dark end"
        );
        assert_eq!(
            health.load(Ordering::Relaxed),
            3,
            "three probes — the fourth lap never ran"
        );
    }
}
