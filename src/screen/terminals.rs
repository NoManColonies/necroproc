//! The client's seat (129): ONE THREAD OWNS EVERY CLIENT TERMINAL —
//! the monitor's panes and `attach`'s one. The daemon's law (127.3)
//! carried across the wire: the binding's types are `!Send`, so a
//! terminal never crosses a thread. [`Terminals`] is the handle the
//! clients hold — a bounded request channel to the owning thread, and
//! its join — born once a client, joined when the last handle drops.
//!
//! THE MESSAGES: `Born` (`Terminal::new`, then the cap — the wire's
//! BYTES, never a line count), `Feed`, `Reset`, `Resize`, `Scroll`,
//! `Window` and `Free`. `Capture` clones a terminal in place
//! in that queue; `Find` returns the frozen screen's match coordinates.
//! THE RESET IS THE ENGINE'S OWN, ON THE
//! LIVING TERMINAL (129.7, struck): `reset()` clears the modes, the
//! scrollback, the scrolling region and the screen and keeps the
//! dimensions; the cap is re-asked after it, the daemon's law at every
//! resize, and the pane returns to the live tail. A message naming a
//! terminal the owner does not hold is nobody's — a no-op, an empty
//! answer.
//!
//! THE ORDER IS THE NO-GAPS ORDER: every message is taken in queue
//! order, so a window asked after a feed is answered with that feed
//! parsed — the tee's bump follows a feed and wakes the draw, and the
//! draw's ask stands in the queue behind the feed it was woken by.
//!
//! THE HAND-OFF IS BOUNDED ([`super::QUEUE`]): a feeder that outruns
//! the owner waits for the room — never a dropped byte, never an
//! unbounded queue. A worker of the multi-thread runtime lends itself
//! (`block_in_place`); any other thread simply waits — it holds no
//! tasks of its own to strand.
//!
//! THE SCROLL IS THE UX LAW'S, NOT THE ENGINE'S: the wheel counts from
//! the live tail, as vt100 counted it, and THE VIEW STAYS PINNED while
//! the child prints. The engine seats the viewport by absolute row and
//! leaves it there across a feed (measured at this build: three lines
//! printed while seated moved the tail three rows and the seat none),
//! so the offset grows by the rows the child scrolled and the pane
//! stays glued to its content; under pruning the seat clamps to the
//! oldest row that survives. The owner only ever moves the seat when
//! it is asked to.
//!
//! THE LOGGER: the engine's log handler is seated at the owner's first
//! act, as every daemon screen seats it — stderr is the TUI's
//! terminal, and the engine's voice rides `tracing`.

use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::SyncSender;
use std::sync::mpsc::TrySendError;
use std::sync::mpsc::sync_channel;
use std::thread::JoinHandle;

use bytes::Bytes;
use libghostty_vt::Terminal;
use libghostty_vt::terminal::ScrollViewport;

use super::QUEUE;
use super::seat_capacity;
use super::seat_logger;
use super::window::Window;
use super::window::WindowReader;

/// A terminal's name on its owner: a number, handed out once a
/// client and never reused.
pub type Id = u64;

mod capture;
pub(crate) use capture::Hit;

pub(crate) enum Position {
    Relative(isize),
    Absolute(usize),
}

/// Everything the owning thread is asked, in the order it is asked.
pub(crate) enum Message {
    Capture {
        source: Id,
        id: Id,
        reply: SyncSender<Result<Window, String>>,
    },
    Find {
        id: Id,
        needle: String,
        reply: SyncSender<Result<Vec<Hit>, String>>,
    },
    Born {
        id: Id,
        rows: u16,
        cols: u16,
        capacity: u64,
    },
    Feed {
        id: Id,
        bytes: Bytes,
    },
    Reset {
        id: Id,
    },
    Resize {
        id: Id,
        rows: u16,
        cols: u16,
    },
    Scroll {
        id: Id,
        position: Position,
    },
    /// The frame's ask: the last buffer handed back for the re-use,
    /// the answer by value.
    Window {
        id: Id,
        from: Option<usize>,
        buffer: Option<Window>,
        reply: SyncSender<Option<Window>>,
    },
    Free {
        id: Id,
    },
    /// The tests' doors: hold the owner mid-queue, read a terminal's
    /// own limits.
    #[cfg(test)]
    Hold(Receiver<()>),
    #[cfg(test)]
    Limits {
        id: Id,
        reply: SyncSender<Option<Limits>>,
    },
}

/// What a terminal says of itself when the tests ask.
#[cfg(test)]
pub(crate) struct Limits {
    pub(super) rows: u16,
    pub(super) cols: u16,
    pub(super) max_bytes: Option<usize>,
    pub(super) max_lines: Option<usize>,
    pub(super) resident_bytes: u64,
    pub(super) active_primary: bool,
}

/// One client terminal on the owning thread: the engine's, the
/// capacity it was born to, and the reader that copies its window out.
struct Seat {
    terminal: Terminal<'static>,
    capacity: Option<u64>,
    reader: WindowReader,
}

impl Seat {
    fn born(rows: u16, cols: u16, capacity: u64) -> Self {
        let mut terminal = Terminal::new(cols, rows)
            .expect("the engine's terminal is born at the daemon's geometry");
        seat_capacity(&mut terminal, capacity);
        terminal
            .set_continuation_max_bytes(capture::CONTINUATION)
            .expect("enable snapshot continuation before the first feed");
        Self {
            terminal,
            capacity: Some(capacity),
            reader: WindowReader::new(),
        }
    }

    /// THE CAP, RE-ASKED: the engine does not enforce it on a re-wrap
    /// or a reset by itself being asked again — the same ask, the
    /// daemon's law.
    fn re_ask_cap(&mut self) {
        if let Some(capacity) = self.capacity {
            seat_capacity(&mut self.terminal, capacity);
        }
    }

    fn scroll(&mut self, position: Position) {
        // THE WHEEL'S ARITHMETIC, the owner's: the offset from the
        // live tail moves by `delta` rows, never below zero — and the
        // seat is absolute, so the walk rests on the oldest row when
        // it climbs past the history's depth.
        let bar = self
            .terminal
            .scrollbar()
            .expect("a scrollbar read on a live terminal cannot fail");
        let history = bar.total.saturating_sub(bar.len);
        let current =
            usize::try_from(history.saturating_sub(bar.offset)).expect("a row count fits usize");
        let target = match position {
            Position::Relative(delta) => scrolled(current, delta),
            Position::Absolute(offset) => offset,
        };
        let seat = if target == 0 {
            ScrollViewport::Bottom
        } else {
            ScrollViewport::Row(
                usize::try_from(history)
                    .expect("a row count fits usize")
                    .saturating_sub(target),
            )
        };
        self.terminal
            .scroll_viewport(seat)
            .expect("a viewport seat inside the screen cannot fail");
    }

    /// The window, by value — the handed-back buffer re-used when its
    /// shape still fits — read the one way every window is read.
    fn window(&mut self, buffer: Option<Window>) -> Window {
        Window::read(&self.terminal, &mut self.reader, buffer)
    }

    #[cfg(test)]
    fn limits(&mut self) -> Limits {
        let memory = self
            .terminal
            .memory_usage()
            .expect("a memory read on a live terminal cannot fail");
        let (rows, cols) = super::size(&self.terminal);
        Limits {
            rows,
            cols,
            max_bytes: self
                .terminal
                .scrollback_max_bytes()
                .expect("a scrollback read on a live terminal cannot fail"),
            max_lines: self
                .terminal
                .scrollback_max_lines()
                .expect("a scrollback read on a live terminal cannot fail"),
            resident_bytes: memory.primary.resident_bytes,
            active_primary: matches!(
                self.terminal
                    .active_screen()
                    .expect("a screen read on a live terminal cannot fail"),
                libghostty_vt::screen::Screen::Primary
            ),
        }
    }
}

/// The handle the clients hold: the bounded request channel and the
/// owner's join. Cheap behind an `Arc`; the terminals themselves never
/// leave the owning thread.
pub struct Terminals {
    tx: Option<SyncSender<Message>>,
    join: Option<JoinHandle<()>>,
    next_id: AtomicU64,
}

impl Terminals {
    /// Raise the owner: its thread is named `terminals`, its first act
    /// seats the engine's log, and it runs until the last handle
    /// drops.
    pub fn spawn() -> Self {
        let (tx, rx) = sync_channel(QUEUE);
        let join = std::thread::Builder::new()
            .name("terminals".to_owned())
            .spawn(move || own(rx, None))
            .expect("spawn the terminals' owning thread");
        Self {
            tx: Some(tx),
            join: Some(join),
            next_id: AtomicU64::new(0),
        }
    }

    /// The tests' seat: the owner runs under the given subscriber, so
    /// what the engine says on its thread is caught.
    #[cfg(test)]
    pub(super) fn spawn_traced(trace: Box<dyn tracing::Subscriber + Send + Sync>) -> Self {
        let (tx, rx) = sync_channel(QUEUE);
        let join = std::thread::Builder::new()
            .name("terminals".to_owned())
            .spawn(move || own(rx, Some(trace)))
            .expect("spawn the terminals' owning thread");
        Self {
            tx: Some(tx),
            join: Some(join),
            next_id: AtomicU64::new(0),
        }
    }

    /// Birth a terminal at a geometry and a byte capacity — the wire's
    /// own numbers. The answer is its name.
    pub fn birth(&self, rows: u16, cols: u16, capacity: u64) -> Id {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.send(Message::Born {
            id,
            rows,
            cols,
            capacity,
        });
        id
    }

    /// Parse the bytes, as the daemon's pump hands its screen.
    pub fn feed(&self, id: Id, bytes: Bytes) -> bool {
        self.send(Message::Feed { id, bytes })
    }

    /// THE RESET (129.7, struck): the engine's `reset()` on the
    /// living terminal, the cap re-asked, the pane back at the live
    /// tail — the new body's snapshot re-seeds it.
    pub fn reset(&self, id: Id) -> bool {
        self.send(Message::Reset { id })
    }

    pub fn resize(&self, id: Id, rows: u16, cols: u16) -> bool {
        self.send(Message::Resize { id, rows, cols })
    }

    /// Walk the view: positive toward older output, negative toward
    /// the live tail.
    pub fn scroll(&self, id: Id, delta: isize) -> bool {
        self.send(Message::Scroll {
            id,
            position: Position::Relative(delta),
        })
    }

    /// Snap the view to the live tail.
    pub fn tail(&self, id: Id) -> bool {
        self.seek(id, 0)
    }

    pub(crate) fn seek(&self, id: Id, offset: usize) -> bool {
        self.send(Message::Scroll {
            id,
            position: Position::Absolute(offset),
        })
    }

    /// Drop the terminal — a released name's pane is gone.
    pub fn free(&self, id: Id) -> bool {
        self.send(Message::Free { id })
    }

    /// The drop's free: it never waits. A full queue keeps the terminal
    /// until the owner drains; a gone owner has none to keep.
    pub(crate) fn forget(&self, id: Id) {
        let Some(tx) = self.tx.as_ref() else {
            return;
        };
        let _ = tx.try_send(Message::Free { id });
    }

    /// Ask for a window, handing the last buffer back for the re-use.
    /// `None` when the owner is gone or holds no terminal under the
    /// name.
    pub fn window(&self, id: Id, buffer: Option<Window>) -> Option<Window> {
        self.window_from(id, None, buffer)
    }

    pub(crate) fn window_from(
        &self,
        id: Id,
        from: Option<usize>,
        buffer: Option<Window>,
    ) -> Option<Window> {
        let (reply, rx) = sync_channel(0);
        if !self.send(Message::Window {
            id,
            from,
            buffer,
            reply,
        }) {
            return None;
        }
        rx.recv().ok().flatten()
    }

    #[cfg(test)]
    pub(super) fn hold(&self, hold: Receiver<()>) {
        self.send(Message::Hold(hold));
    }

    /// The tests' non-blocking feed: the queue's own refusal is the
    /// answer when it is full.
    #[cfg(test)]
    pub(super) fn try_feed(&self, id: Id, bytes: Bytes) -> Result<(), Bytes> {
        let Some(tx) = self.tx.as_ref() else {
            return Err(bytes);
        };
        match tx.try_send(Message::Feed { id, bytes }) {
            Ok(()) => Ok(()),
            Err(
                TrySendError::Full(Message::Feed { bytes, .. })
                | TrySendError::Disconnected(Message::Feed { bytes, .. }),
            ) => Err(bytes),
            Err(_) => unreachable!("a feed is a feed"),
        }
    }

    /// A handle whose owner is already gone — the tests' dead seat.
    #[cfg(test)]
    pub(super) fn dead() -> Self {
        let (tx, rx) = sync_channel(QUEUE);
        drop(rx);
        Self {
            tx: Some(tx),
            join: None,
            next_id: AtomicU64::new(0),
        }
    }

    #[cfg(test)]
    pub(super) fn limits(&self, id: Id) -> Option<Limits> {
        let (reply, rx) = sync_channel(0);
        if !self.send(Message::Limits { id, reply }) {
            return None;
        }
        rx.recv().ok().flatten()
    }

    /// Hand a message to the owner, waiting for the room when the
    /// queue is full. `false` when the owner is gone.
    fn send(&self, message: Message) -> bool {
        let Some(tx) = self.tx.as_ref() else {
            return false;
        };
        let tx = tx.clone();
        match tx.try_send(message) {
            Ok(()) => true,
            Err(TrySendError::Full(message)) => {
                let send = || tx.send(message).is_ok();
                match tokio::runtime::Handle::try_current() {
                    Ok(handle)
                        if matches!(
                            handle.runtime_flavor(),
                            tokio::runtime::RuntimeFlavor::MultiThread
                        ) =>
                    {
                        tokio::task::block_in_place(send)
                    }
                    _ => send(),
                }
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }
}

impl Drop for Terminals {
    fn drop(&mut self) {
        // The handle holds the queue's only sender: its drop closes the
        // queue, the owning thread's `recv` ends, every terminal goes
        // down with the thread — and the join is their whole life. A
        // thread that panicked joins at once; its panic spoke.
        drop(self.tx.take());
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// The owning thread: its first act seats the engine's log, then
/// every terminal's whole life, one message at a time, in queue order.
fn own(rx: Receiver<Message>, trace: Option<Box<dyn tracing::Subscriber + Send + Sync>>) {
    seat_logger();
    match trace {
        Some(trace) => tracing::subscriber::with_default(trace, || serve(rx)),
        None => serve(rx),
    }
}

/// The queue's whole life, one message at a time, in order.
fn serve(rx: Receiver<Message>) {
    let mut seats: HashMap<Id, Seat> = HashMap::new();
    while let Ok(message) = rx.recv() {
        match message {
            Message::Born {
                id,
                rows,
                cols,
                capacity,
            } => {
                seats.insert(id, Seat::born(rows, cols, capacity));
            }
            Message::Feed { id, bytes } => {
                if let Some(seat) = seats.get_mut(&id) {
                    seat.terminal.vt_write(&bytes);
                }
            }
            Message::Reset { id } => {
                if let Some(seat) = seats.get_mut(&id) {
                    seat.terminal.reset();
                    seat.re_ask_cap();
                }
            }
            Message::Resize { id, rows, cols } => {
                if let Some(seat) = seats.get_mut(&id) {
                    seat.terminal
                        .resize(cols, rows, 0, 0)
                        .expect("a resize of a live terminal cannot fail");
                    seat.re_ask_cap();
                }
            }
            Message::Scroll { id, position } => {
                if let Some(seat) = seats.get_mut(&id) {
                    seat.scroll(position);
                }
            }
            Message::Capture { source, id, reply } => {
                let result = seats
                    .get(&source)
                    .ok_or_else(|| "pane released".to_owned())
                    .and_then(|seat| seat.capture().map_err(|e| e.to_string()))
                    .map(|mut frozen| {
                        let frame = frozen.window(None);
                        seats.insert(id, frozen);
                        frame
                    });
                let _ = reply.send(result);
            }
            Message::Find { id, needle, reply } => {
                let result = seats
                    .get_mut(&id)
                    .ok_or_else(|| "capture released".to_owned())
                    .and_then(|seat| seat.find(&needle).map_err(|e| e.to_string()));
                let _ = reply.send(result);
            }
            Message::Window {
                id,
                from,
                buffer,
                reply,
            } => {
                let window = seats.get_mut(&id).map(|seat| match from {
                    Some(row) => seat.read_at(row, buffer),
                    None => seat.window(buffer),
                });
                let _ = reply.send(window);
            }
            Message::Free { id } => {
                seats.remove(&id);
            }
            #[cfg(test)]
            Message::Hold(hold) => {
                let _ = hold.recv();
            }
            #[cfg(test)]
            Message::Limits { id, reply } => {
                let limits = seats.get_mut(&id).map(Seat::limits);
                let _ = reply.send(limits);
            }
        }
    }
}

/// The wheel's arithmetic: the current offset moved by `delta` rows,
/// never below zero. The upper clamp is the owner's own — the seat
/// rests on the oldest row — so this stays one pure, honest
/// saturating step.
pub fn scrolled(current: usize, delta: isize) -> usize {
    current.saturating_add_signed(delta)
}
