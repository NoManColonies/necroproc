//! The attempt's output plumbing: [`OutputChunk`], the raw bytes that
//! ride the fanout, and [`AttemptPump`], the pump thread's termination
//! ticket.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::Duration;
use std::time::Instant;

/// Raw PTY bytes as pumped from a live attempt — the payload of a
/// process's output broadcast. Base64 encoding is the wire layer's concern;
/// this carries bytes, verbatim, forever.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputChunk(Vec<u8>);

impl OutputChunk {
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for OutputChunk {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl From<OutputChunk> for Vec<u8> {
    fn from(chunk: OutputChunk) -> Self {
        chunk.0
    }
}

/// Termination ticket for one attempt's pump thread. The thread flips
/// [`AttemptPump::done`] as its very last act, which lets the watcher
/// BOUND its wait: a child that daemonized (double-forked into a new
/// session) can hold the pty slave open forever, wedging the pump's read —
/// the watcher detaches such a pump rather than stalling the whole
/// teardown cascade behind a `JoinHandle::join` that std gives no timeout
/// for. Entity-owned so [`WatchEvent::Adopt`] can carry it (supervisor
/// constructs it; this layer never imports upward).
pub struct AttemptPump {
    pub handle: JoinHandle<()>,
    done: Arc<AtomicBool>,
    /// The watchdog outlives the last process handle. Keep the stop
    /// byte tied to this attempt's PTY even across a handle drop.
    pub(crate) interrupt: Option<std::fs::File>,
}

impl AttemptPump {
    pub fn new(handle: JoinHandle<()>, done: Arc<AtomicBool>) -> Self {
        Self {
            handle,
            done,
            interrupt: None,
        }
    }

    /// Whether the feed has ended (the thread may not be fully reaped yet).
    pub fn finished(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }

    /// Wait up to `limit` for the feed to end, then drop the ticket:
    /// joining a finished thread reaps it; a wedged one detaches.
    pub fn join_bounded(self, limit: Duration) {
        let deadline = Instant::now() + limit;
        while !self.finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
