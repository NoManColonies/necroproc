//! The SSE transport protocol: event names, base64 encoding of
//! output bytes, and the snapshot/live contract both streams obey.
//! The server renders these; `rpc` parses them — this module is
//! the shared truth so the halves never drift.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;

use crate::entity::OutputChunk;

/// First event of every `/sse/output/{name}` subscription: the screen +
/// scrollback snapshot (the screen module's dump), base64-encoded.
pub const SNAPSHOT_EVENT: &str = "snapshot";

/// Live PTY bytes after the snapshot, base64-encoded — the same byte stream
/// the pump feeds the screen, restart-immune.
pub const OUTPUT_EVENT: &str = "output";

/// The (single) event name of `/sse/events`; `data:` carries the JSON of a
/// `LifecycleEvent`.
pub const LIFECYCLE_EVENT: &str = "lifecycle";

/// The (single) event name of a streamed control verb (`POST` with
/// `Accept: text/event-stream`); `data:` carries the JSON of a
/// `WalkProgress` frame.
pub const PROGRESS_EVENT: &str = "progress";

/// First event of a `/sse/resize-seat` claim: the seat is yours. `data:`
/// carries [`ResizeSeatGrant`] — the only delivery of the token anywhere
/// on the wire (the holder must echo it back on `POST /resize`; nobody
/// else ever sees it).
pub const GRANTED_EVENT: &str = "granted";

/// The (single) event name of `/sse/stats`; `data:` carries the JSON of a
/// `StatsFrame` — the sampler's latest sample, latest-value.
pub const STATS_EVENT: &str = "stats";

/// First event of every `/sse/operations` subscription: the in-flight
/// operations (each with its latest stage), JSON-encoded as an array of
/// [`crate::wire::OperationView`].
pub const OPERATIONS_SNAPSHOT_EVENT: &str = "operations-snapshot";

/// The (single) change-event name of `/sse/operations`; `data:` carries
/// the JSON of an [`crate::wire::OperationEvent`] — registered, progress,
/// concluded.
pub const OPERATIONS_EVENT: &str = "operations";

/// `OutputChunk` → SSE `data:` payload.
pub fn encode_output(chunk: &OutputChunk) -> String {
    BASE64_STANDARD.encode(chunk.as_slice())
}

/// Raw snapshot text (a `contents_formatted()` render) → SSE `data:`
/// payload — it rides the same encoding as output chunks.
pub fn encode_snapshot(snapshot: &str) -> String {
    BASE64_STANDARD.encode(snapshot.as_bytes())
}

/// SSE `data:` payload → output bytes (`rpc`). Base64 for SSE
/// data lines is standard-alphabet, newline-free by construction.
pub fn decode_output(text: &str) -> Result<OutputChunk, base64::DecodeError> {
    BASE64_STANDARD.decode(text).map(OutputChunk::from)
}

#[cfg(test)]
mod tests {
    use super::decode_output;
    use super::encode_output;
    use super::encode_snapshot;
    use crate::entity::OutputChunk;

    #[test]
    fn output_round_trips_through_base64() {
        let chunk = OutputChunk::from(vec![0x1b, b'[', b'3', b'2', b'm', 0xff, b'\r', b'\n']);
        let encoded = encode_output(&chunk);
        assert!(
            !encoded.contains('\n'),
            "SSE data lines must stay single-line"
        );
        assert_eq!(decode_output(&encoded).expect("round trip"), chunk);
    }

    #[test]
    fn snapshots_share_the_output_encoding() {
        let text = "\x1b[2J\x1b[H";
        let encoded = encode_snapshot(text);
        assert_eq!(
            decode_output(&encoded).expect("same alphabet").as_slice(),
            text.as_bytes()
        );
    }
}
