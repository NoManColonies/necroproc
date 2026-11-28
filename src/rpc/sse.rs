//! Manual SSE parsing (§14, phase 11): the daemon's axum streams are
//! consumed as raw byte chunks and re-assembled into events here — no
//! eventsource crate. Wire facts this parser is written against (§16
//! conventions): frames separate on a blank line, the daemon's lines end
//! in bare `\n` (only the HTTP head speaks `\r\n`), events are always
//! named by the daemon, and every `data:` payload is a single line (JSON
//! or base64 — neither embeds newlines). The parser still honors the SSE
//! spec's generality where it costs nothing: multi-line `data:` joins,
//! comment/keep-alive lines skip, CRLF tolerates, nameless events fall
//! back to `message`.

use std::collections::VecDeque;
use std::pin::Pin;
use std::task::Context;
use std::task::Poll;

use bytes::Bytes;
use futures_core::Stream;
use snafu::IntoError;

use crate::error::client::ClientError;
use crate::error::client::StreamSnafu;

/// One decoded server-sent event: the `event:` line's name (`message` per
/// the SSE spec when the daemon sends none — its streams never do) and
/// the `data:` payload, multi-line data joined with `\n`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub name: String,
    pub data: String,
}

/// Incremental frame re-assembly: bytes go in in whatever chunks the
/// transport delivers, complete events come out. An unterminated trailing
/// frame stays buffered — a partial event never dispatches.
#[derive(Debug, Default)]
pub(crate) struct FrameParser {
    buf: Vec<u8>,
}

impl FrameParser {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Feed a transport chunk; returns every event completed by it, in
    /// order.
    pub(crate) fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(chunk);
        let mut events = Vec::new();
        // Frames end at the first blank line. Byte-level search is safe
        // even mid-UTF-8-codepoint: no multi-byte sequence contains `\n`.
        while let Some(pos) = find_blank_line(&self.buf) {
            let frame: Vec<u8> = self.buf.drain(..pos + 2).collect();
            if let Some(event) = parse_frame(&frame[..pos]) {
                events.push(event);
            }
        }
        events
    }
}

/// Find the `\n\n` frame terminator, returning the index of the first
/// `\n`. A `\r\n\r\n` head-style terminator matches too (the `\r`s are
/// stripped per line by [`parse_frame`]).
fn find_blank_line(buf: &[u8]) -> Option<usize> {
    buf.windows(2).position(|window| window == b"\n\n")
}

/// Parse one complete frame (terminator already removed). `None` for
/// keep-alive comments and data-less frames — neither dispatches per the
/// SSE spec.
fn parse_frame(frame: &[u8]) -> Option<SseEvent> {
    let mut name: Option<String> = None;
    let mut data: Vec<String> = Vec::new();
    for line in frame.split(|b| *b == b'\n') {
        let line = String::from_utf8_lossy(line);
        let line = line.strip_suffix('\r').unwrap_or(&line);
        // Spec: strip exactly one leading space after the field colon.
        if let Some(comment) = line.strip_prefix(':') {
            let _ = comment; // keep-alive / annotation — never dispatched
        } else if let Some(value) = line.strip_prefix("event:") {
            name = Some(value.strip_prefix(' ').unwrap_or(value).to_owned());
        } else if let Some(value) = line.strip_prefix("data:") {
            data.push(value.strip_prefix(' ').unwrap_or(value).to_owned());
        }
        // `id:` / `retry:` / unrecognized fields carry no meaning here.
    }
    if data.is_empty() {
        return None;
    }
    Some(SseEvent {
        name: name.unwrap_or_else(|| "message".to_owned()),
        data: data.join("\n"),
    })
}

/// A live SSE subscription: the raw byte stream under incremental frame
/// re-assembly. Yields decoded events; the only error is the transport
/// dying mid-stream ([`ClientError::Stream`]).
pub struct SseStream {
    route: String,
    parser: FrameParser,
    ready: VecDeque<SseEvent>,
    inner: Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>> + Send>>,
}

impl SseStream {
    pub(crate) fn new(
        route: String,
        inner: impl Stream<Item = reqwest::Result<Bytes>> + Send + 'static,
    ) -> Self {
        Self {
            route,
            parser: FrameParser::new(),
            ready: VecDeque::new(),
            inner: Box::pin(inner),
        }
    }
}

impl Stream for SseStream {
    type Item = Result<SseEvent, ClientError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        loop {
            if let Some(event) = this.ready.pop_front() {
                return Poll::Ready(Some(Ok(event)));
            }
            match this.inner.as_mut().poll_next(cx) {
                Poll::Ready(Some(Ok(chunk))) => {
                    this.ready.extend(this.parser.push(&chunk));
                }
                Poll::Ready(Some(Err(err))) => {
                    return Poll::Ready(Some(Err(StreamSnafu {
                        route: this.route.clone(),
                    }
                    .into_error(err))));
                }
                Poll::Ready(None) => {
                    // Stream over. Any trailing unterminated frame stays
                    // undelivered — a partial event never dispatches.
                    return Poll::Ready(None);
                }
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FrameParser;
    use super::parse_frame;

    /// One event's worth of bytes for the tests below.
    fn output_event(data: &str) -> String {
        format!("event: output\ndata: {data}\n\n")
    }

    #[test]
    fn frames_survive_arbitrary_chunk_boundaries() {
        // The daemon's real shape: a named event with a JSON payload,
        // delivered all at once, in odd halves, and one byte at a time —
        // identical decodes all three ways.
        let frame = output_event("{\"seq\":1,\"b64\":\"aGVsbG8=\"}");

        let mut parser = FrameParser::new();
        let events = parser.push(frame.as_bytes());
        assert_eq!(events.len(), 1, "a whole frame dispatches immediately");
        assert_eq!(events[0].name, "output");
        assert_eq!(events[0].data, "{\"seq\":1,\"b64\":\"aGVsbG8=\"}");

        let mut parser = FrameParser::new();
        for (i, byte) in frame.bytes().enumerate() {
            let events = parser.push(&[byte]);
            let expected = i + 1 == frame.len();
            assert_eq!(
                events.is_empty(),
                !expected,
                "chunk {i} dispatched at the wrong boundary"
            );
            if expected {
                assert_eq!(events[0].name, "output");
                assert_eq!(events[0].data, "{\"seq\":1,\"b64\":\"aGVsbG8=\"}");
            }
        }

        let mut parser = FrameParser::new();
        let bytes = frame.as_bytes();
        let (head, tail) = bytes.split_at(bytes.len() / 2);
        assert!(parser.push(head).is_empty());
        let events = parser.push(tail);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].name, "output");
    }

    #[test]
    fn keep_alive_comments_yield_nothing_and_do_not_disturb_the_next_frame() {
        let mut parser = FrameParser::new();
        // axum's keep-alive emits bare comment frames between events.
        assert!(parser.push(b": keep-alive\n\n").is_empty());
        assert!(parser.push(b":\n\n").is_empty());
        let events = parser.push(b"event: lifecycle\ndata: {\"x\":1}\n\n");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].name, "lifecycle");
    }

    #[test]
    fn a_data_less_frame_never_dispatches_and_multi_line_data_joins() {
        assert!(parse_frame(b"event: output\n\n").is_none());
        let mut parser = FrameParser::new();
        let events = parser.push(b"event: note\ndata: first\ndata: second\n\n");
        assert_eq!(
            events,
            vec![super::SseEvent {
                name: "note".to_owned(),
                data: "first\nsecond".to_owned(),
            }]
        );
    }

    #[test]
    fn a_nameless_event_falls_back_to_message_and_crlf_is_tolerated() {
        let events = parse_frame(b"data: plain\r\n\r\n")
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(
            events,
            vec![super::SseEvent {
                name: "message".to_owned(),
                data: "plain".to_owned(),
            }]
        );
    }
}
