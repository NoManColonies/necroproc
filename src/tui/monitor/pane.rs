//! A pane (129): one client terminal as the monitor holds it — its name
//! on the shared [`Terminals`], the frame the draw keeps, and its
//! generation. THE FRAME IS PULLED (129.2, ruled): the draw asks the
//! owner for a window only when the pane changed since its last frame,
//! and keeps the one it has otherwise — many feeds between two wakes,
//! one window.
//!
//! THE GENERATION is an atomic every holder of the handle moves BEFORE
//! it sends: a feed, a scroll, a resize, a reset. The draw compares it
//! with the generation its frame was taken at, so a frame is never
//! older than the bytes that woke the draw — the ask stands in the
//! owner's queue behind the very message that moved the generation.
//!
//! The scroll word, the hint gates and the body read ONE window: the
//! draw's old ruling (one consistent snapshot under one lock) holds by
//! construction: the terminal owner parses each complete output frame
//! before it handles another feed or window request. A buffered hook
//! dump is one frame, so a draw cannot see a partial dump.

use std::num::NonZeroU16;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use bytes::Bytes;
use parking_lot::Mutex;
use parking_lot::MutexGuard;
use parking_lot::lock_api::MappedMutexGuard;

use crate::screen::terminals::Id;
use crate::screen::terminals::Terminals;
use crate::screen::window::Window;
use crate::wire::ScreenGeometry;

/// What every holder of a pane shares.
struct PaneInner {
    id: Id,
    terminals: Arc<Terminals>,
    generation: AtomicU64,
}

impl Drop for PaneInner {
    fn drop(&mut self) {
        // The last holder is gone — a retired subscription task's
        // clone, a monitor's — and the terminal goes with it. The drop
        // may not wait: a full queue keeps the terminal until the
        // owner drains or goes down with its last handle.
        self.terminals.forget(self.id);
    }
}

/// The handle every holder shares — the subscription task's, the
/// monitor's, `attach`'s. Cheap to clone; the terminal never leaves
/// its owner.
#[derive(Clone)]
pub(crate) struct PaneHandle {
    inner: Arc<PaneInner>,
}

impl PaneHandle {
    /// Move the generation, then speak.
    fn bump(&self) {
        self.inner.generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Parse the bytes — the stream's `Feed`.
    pub(crate) fn feed(&self, bytes: Bytes) -> bool {
        self.bump();
        self.inner.terminals.feed(self.inner.id, bytes)
    }

    /// THE GAP (129.7, struck): the terminal is reset on its owner —
    /// the engine's own `reset()`, the cap re-asked — and the new
    /// body's snapshot re-seeds it.
    pub(crate) fn reset(&self) -> bool {
        self.bump();
        self.inner.terminals.reset(self.inner.id)
    }
}

/// The last frame: the window, and the generation it was taken at.
struct Frame {
    window: Window,
    taken: Option<u64>,
}

/// One pane: the handle, and the frame THIS holder draws.
pub(crate) struct Pane {
    handle: PaneHandle,
    /// Held only by the draw's thread, only for the length of a frame.
    frame: Mutex<Frame>,
}

impl Pane {
    pub(in crate::tui) fn id(&self) -> Id {
        self.handle.inner.id
    }

    /// Birth the terminal on the owner at the daemon's geometry — the
    /// wire's rows, cols and byte capacity, never a line count.
    pub(crate) fn birth(terminals: &Arc<Terminals>, geometry: &ScreenGeometry) -> Self {
        let id = terminals.birth(geometry.rows, geometry.cols, geometry.scrollback_capacity);
        Self {
            handle: PaneHandle {
                inner: Arc::new(PaneInner {
                    id,
                    terminals: Arc::clone(terminals),
                    generation: AtomicU64::new(0),
                }),
            },
            frame: Mutex::new(Frame {
                window: Window::empty(),
                taken: None,
            }),
        }
    }

    /// The handle a subscription task holds.
    pub(crate) fn handle(&self) -> PaneHandle {
        self.handle.clone()
    }

    /// The pane's window — THE FRAME, pulled: asked for when the
    /// generation moved since the last frame, the buffer handed back
    /// with every ask. Before the first answer it is the empty window
    /// (no rows, no columns — every position past the grid).
    pub(crate) fn window(&self) -> MappedMutexGuard<'_, parking_lot::RawMutex, Window> {
        let mut frame = self.frame.lock();
        let generation = self.handle.inner.generation.load(Ordering::SeqCst);
        if frame.taken != Some(generation) {
            let buffer = Some(std::mem::replace(&mut frame.window, Window::empty()));
            if let Some(window) = self
                .handle
                .inner
                .terminals
                .window(self.handle.inner.id, buffer)
            {
                frame.taken = Some(generation);
                frame.window = window;
            }
        }
        MutexGuard::map(frame, |frame: &mut Frame| &mut frame.window)
    }

    /// Feed the pane from the holder's own thread (the tests, and
    /// `attach`'s loop) — the bytes moved, never copied, when they
    /// already are a `Bytes`.
    pub(crate) fn feed(&self, bytes: impl Into<Bytes>) -> bool {
        self.handle.feed(bytes.into())
    }

    /// Wheel the view: positive toward older output, negative toward
    /// the live tail.
    pub(crate) fn scroll(&self, lines: isize) -> bool {
        self.handle.bump();
        self.handle
            .inner
            .terminals
            .scroll(self.handle.inner.id, lines)
    }

    /// Snap the view to the live tail.
    pub(crate) fn tail(&self) -> bool {
        self.handle.bump();
        self.handle.inner.terminals.tail(self.handle.inner.id)
    }

    pub(in crate::tui) fn seek(&self, offset: usize) -> bool {
        self.handle.bump();
        self.handle
            .inner
            .terminals
            .seek(self.handle.inner.id, offset)
    }

    /// The daemon's geometry moved — the pane mirrors it.
    pub(crate) fn resize(&self, rows: NonZeroU16, cols: NonZeroU16) -> bool {
        self.handle.bump();
        self.handle
            .inner
            .terminals
            .resize(self.handle.inner.id, rows.get(), cols.get())
    }

    /// The gap: the terminal is reset, the new body re-seeds it.
    pub(crate) fn reset(&self) -> bool {
        self.handle.reset()
    }

    /// A released name's pane is gone: the terminal drops with this
    /// call, not with the last holder.
    pub(crate) fn free(self) {
        self.handle.bump();
        let _ = self.handle.inner.terminals.free(self.handle.inner.id);
    }
}
