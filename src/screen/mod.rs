//! The one screen module (docs/architecture.md): a libghostty-vt
//! terminal under every process screen, owned by ONE thread, and the
//! voices that reach it — the daemon's seat — and, since 129, the
//! client's: [`terminals`] owns every client terminal the same way and
//! hands each frame an owned [`window::Window`]. Nothing above this
//! module names the engine — a query that cannot fail on a live
//! terminal is `expect`ed with its reason inside the module.
//!
//! ONE THREAD A PROCESS OWNS ITS TERMINAL (127.3): the binding's types
//! are `!Send` — the C library may keep thread-local state — so a
//! terminal never crosses a thread. [`Screen`] is the handle the rest
//! of the daemon holds: a bounded request channel to the owning
//! thread, and its join. The thread is born in
//! `ProcessMetadata::new`, named `screen:<name>` (the pump's
//! convention), runs the terminal's whole life (the screen is never
//! reset across attempts — the persistence rule stands), and is
//! joined when the last handle drops. It never touches the runtime,
//! so a reply cannot deadlock it.
//!
//! THE MESSAGES are the voices' whole bodies: `Feed` (parse, then the
//! fan-out — the pump's per-chunk step, same order), `Banner`,
//! `HookOutput`, `Resize` (THE ONE-HOLD LAW AS ONE MESSAGE: the
//! geometry move, the tail test, the overwrite decision, the write and
//! the fan-out — no feeder interleaves inside the decision),
//! `Restore` (a snapshot file's bytes), `SubscribeAndSnapshot` (THE
//! NO-GAPS ORDER, kept without a wire change: the owning thread takes
//! it in queue order — it subscribes, then renders, so every chunk
//! queued before the request is parsed and in the render and every
//! chunk after it reaches the new receiver), `Dump`, and the plain
//! reads the tests query through.
//!
//! THE STALL LAW, KEPT: the hand-off is bounded. A screen that falls
//! behind blocks the pump's send exactly where the inline parse used
//! to slow it, so the child still sees its PTY fill — never an
//! unbounded queue, never a dropped byte; a closed channel ends the
//! feed like EOF.
//!
//! THE CAPACITY (127.2): at every screen's birth the owner sets the
//! scrollback cap — BYTES — and never a line count (the engine prunes
//! history a whole page at a time and re-wraps it at every resize, so
//! a line count cannot be promised). The engine's own default is never
//! met, and the cap is re-asked at every resize — the engine does not
//! enforce it on the re-wrap itself — so an idle screen sits under its
//! cap at once. Zero reaches the engine as zero: no scrollback.
//!
//! THE LOGGER: the engine's own log is seated here, once a process,
//! and routed into `tracing` under [`LOG_TARGET`]. Its words describe
//! a child's bytes, not the daemon's troubles: an engine error warns,
//! everything beneath rides debug and below — the log stays as quiet
//! as the old daemon's was.

mod dump;
mod preserve;
pub(crate) mod tail;
pub mod terminals;
pub mod window;

pub use window::Cell;
pub use window::Paint;
pub use window::Window;
pub use window::WindowReader;

#[cfg(test)]
mod tests;

use std::sync::mpsc::Receiver;
use std::sync::mpsc::Sender;
use std::sync::mpsc::SyncSender;
use std::thread::JoinHandle;

use libghostty_vt::Terminal;
use libghostty_vt::sys::Level;
use libghostty_vt::sys::Logger;
use tokio::sync::broadcast;

use crate::entity::OutputChunk;
use crate::entity::ProcessName;

use dump::Reader;

/// The module's log target — the engine's own log rides it too.
pub(crate) const LOG_TARGET: &str = "necroproc::screen";

/// The hand-off's bound, in messages: a feeder may run this far ahead
/// of the owning thread — the pump's chunks are 16 KiB, so a screen's
/// queue holds an eighth of a mebibyte at most — and no further.
pub(crate) const QUEUE: usize = 8;

/// Everything the owning thread is asked, in the order it is asked.
enum Message {
    /// The pump's per-chunk step: parse, then the fan-out.
    Feed(Vec<u8>),
    Filtered(u32, Vec<u8>),
    FinishFiltered(u32),
    /// A banner line, built by the caller (the selection is the
    /// caller's to read): parse, then the fan-out.
    Banner(String),
    /// A hook's own bytes, ONLCR already the caller's work: parse,
    /// then the fan-out.
    HookOutput(Vec<u8>),
    /// THE ONE-HOLD LAW AS ONE MESSAGE: the geometry move, the tail
    /// test, the overwrite decision, the write and the fan-out. The
    /// reply says whether the geometry moved.
    Resize {
        rows: u16,
        cols: u16,
        line: String,
        reply: Sender<bool>,
    },
    /// A snapshot file's bytes: parse, no fan-out.
    Restore(Vec<u8>),
    /// THE NO-GAPS ORDER: subscribe, then render the whole-content
    /// seed; the reply carries the fresh receiver and the render.
    SubscribeAndSnapshot {
        reply: Sender<(broadcast::Receiver<OutputChunk>, String)>,
    },
    /// The dump — the whole screen or the viewport alone.
    Dump {
        history: bool,
        reply: Sender<String>,
    },
    #[cfg(test)]
    Text {
        reply: Sender<String>,
    },
    #[cfg(test)]
    Rows {
        reply: Sender<Vec<String>>,
    },
    #[cfg(test)]
    Size {
        reply: Sender<(u16, u16)>,
    },
    #[cfg(test)]
    Cursor {
        reply: Sender<(u16, u16)>,
    },
    /// The stall pin's gate: the owning thread parks here until the
    /// test drops the sender.
    #[cfg(test)]
    Hold(Receiver<()>),
}

/// A process's screen as the rest of the daemon holds it: the bounded
/// request channel to the owning thread, and the thread's join. The
/// engine's terminal lives on that thread and nowhere else.
pub struct Screen {
    tx: Option<SyncSender<Message>>,
    join: Option<JoinHandle<()>>,
}

impl Screen {
    /// Birth: the owning thread rises with the terminal already seated
    /// — the layered geometry and the scrollback capacity — and the
    /// fan-out channel it speaks onto.
    pub(crate) fn spawn(
        name: &ProcessName,
        rows: u16,
        cols: u16,
        capacity: u64,
        output_tx: broadcast::Sender<OutputChunk>,
    ) -> Self {
        let (tx, rx) = std::sync::mpsc::sync_channel(QUEUE);
        let label = format!("screen:{}", name.as_str());
        let join = std::thread::Builder::new()
            .name(label)
            .spawn(move || own(rows, cols, capacity, output_tx, rx))
            .expect("spawn the screen's owning thread");
        Self {
            tx: Some(tx),
            join: Some(join),
        }
    }

    fn sender(&self) -> &SyncSender<Message> {
        self.tx
            .as_ref()
            .expect("the handle's sender lives exactly as long as the handle")
    }

    /// The pump's per-chunk step: parse, then the fan-out — same
    /// order, on the owning thread. A screen that falls behind blocks
    /// here (THE STALL LAW). `false` when the screen is gone: the
    /// owning thread took its exit, and the feed ends like EOF.
    pub(crate) fn feed(&self, bytes: Vec<u8>) -> bool {
        self.sender().send(Message::Feed(bytes)).is_ok()
    }

    pub(crate) fn feed_filtered(&self, attempt: u32, bytes: Vec<u8>) -> bool {
        self.sender()
            .send(Message::Filtered(attempt, bytes))
            .is_ok()
    }

    pub(crate) fn finish_filtered(&self, attempt: u32) {
        let _ = self.sender().send(Message::FinishFiltered(attempt));
    }

    /// A banner line onto the screen and the fan-out.
    pub(crate) fn banner(&self, line: String) {
        let _ = self.sender().send(Message::Banner(line));
    }

    /// A hook's own bytes onto the screen and the fan-out.
    pub(crate) fn hook_output(&self, bytes: Vec<u8>) {
        let _ = self.sender().send(Message::HookOutput(bytes));
    }

    /// THE RESIZE, one message (the module doc). Blocks for the
    /// changed-or-not answer — the caller pokes a PTY only after it.
    pub(crate) fn resize(&self, rows: u16, cols: u16, line: String) -> bool {
        self.ask(|reply| Message::Resize {
            rows,
            cols,
            line,
            reply,
        })
    }

    /// A snapshot file's bytes into the screen — no fan-out: the
    /// restore is the daemon's own replay, the subscribers of a boot
    /// are not born yet.
    pub(crate) fn restore(&self, bytes: Vec<u8>) {
        let _ = self.sender().send(Message::Restore(bytes));
    }

    /// THE NO-GAPS SUBSCRIPTION: a receiver attached before the render
    /// and the whole-content seed — blocking; the async handlers call
    /// it through `spawn_blocking`.
    pub(crate) fn subscribe_and_snapshot(&self) -> (broadcast::Receiver<OutputChunk>, String) {
        self.ask(|reply| Message::SubscribeAndSnapshot { reply })
    }

    /// The dump — the byte law of `dump.rs`; the whole screen with
    /// `history`, the viewport alone without. Blocking.
    pub(crate) fn dump(&self, history: bool) -> String {
        self.ask(|reply| Message::Dump { history, reply })
    }

    /// The sync query: one message, one reply, the caller parked
    /// between. A closed channel means the owning thread is gone — its
    /// panic already spoke — and a taken message is always answered.
    fn ask<T>(&self, make: impl FnOnce(Sender<T>) -> Message) -> T {
        let (reply, answers) = std::sync::mpsc::channel();
        self.sender()
            .send(make(reply))
            .expect("the screen's owning thread outlives its handle — a closed queue is a thread that panicked");
        answers
            .recv()
            .expect("the owning thread answers every message it takes")
    }

    /// The tests' `contents()`: the visible screen's text.
    #[cfg(test)]
    pub(crate) fn text(&self) -> String {
        self.ask(|reply| Message::Text { reply })
    }

    /// The tests' `rows()`: the visible screen's rows.
    #[cfg(test)]
    pub(crate) fn text_rows(&self) -> Vec<String> {
        self.ask(|reply| Message::Rows { reply })
    }

    /// The tests' `size()`: (rows, cols).
    #[cfg(test)]
    pub(crate) fn size(&self) -> (u16, u16) {
        self.ask(|reply| Message::Size { reply })
    }

    /// The tests' `cursor_position()`: (row, col) in the viewport.
    #[cfg(test)]
    pub(crate) fn cursor(&self) -> (u16, u16) {
        self.ask(|reply| Message::Cursor { reply })
    }

    /// The stall pin's gate: the owning thread parks on the next
    /// message until `hold`'s sender drops.
    #[cfg(test)]
    pub(crate) fn hold(&self, hold: Receiver<()>) {
        let _ = self.sender().send(Message::Hold(hold));
    }

    /// The stall pin's feeder: `feed` without the wait — `Err` hands
    /// the bytes back when the queue is full or the screen is gone.
    #[cfg(test)]
    pub(crate) fn try_feed(&self, bytes: Vec<u8>) -> Result<(), Vec<u8>> {
        match self.sender().try_send(Message::Feed(bytes)) {
            Ok(()) => Ok(()),
            Err(std::sync::mpsc::TrySendError::Full(Message::Feed(bytes)))
            | Err(std::sync::mpsc::TrySendError::Disconnected(Message::Feed(bytes))) => Err(bytes),
            Err(_) => unreachable!("a feed is a feed"),
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // The handle holds the queue's only sender: its drop closes the
        // queue, the owning thread's `recv` ends, the terminal goes
        // down with the thread — and the join is the terminal's whole
        // life. A thread that panicked joins at once; its panic spoke.
        drop(self.tx.take());
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// The owning thread: the terminal's whole life, one message at a
/// time, in queue order.
fn own(
    rows: u16,
    cols: u16,
    capacity: u64,
    output_tx: broadcast::Sender<OutputChunk>,
    rx: Receiver<Message>,
) {
    seat_logger();
    let mut terminal =
        Terminal::new(cols, rows).expect("the engine's terminal is born at the layered geometry");
    seat_capacity(&mut terminal, capacity);
    let mut reader = Reader::new();
    let mut filter = preserve::Filter::default();
    while let Ok(message) = rx.recv() {
        // Other writers break a child sequence. Read-only requests leave
        // a possible prefix pending, outside both snapshot and live tape.
        let boundary = match &message {
            Message::Filtered(id, _) => filter.attempt != Some(*id),
            Message::FinishFiltered(id) => filter.attempt == Some(*id),
            Message::Resize { rows, cols, .. } => size(&terminal) != (*rows, *cols),
            Message::Feed(_)
            | Message::Banner(_)
            | Message::HookOutput(_)
            | Message::Restore(_) => true,
            _ => false,
        };
        if boundary && filter.attempt.is_some() {
            filter.finish(&mut terminal, &output_tx);
        }
        match message {
            Message::Filtered(id, bytes) => {
                filter.attempt = Some(id);
                filter.feed(&mut terminal, &bytes, &output_tx);
            }
            Message::FinishFiltered(_) => {}
            Message::Feed(bytes) => {
                parse_and_fan_out(&mut terminal, OutputChunk::from(bytes), &output_tx);
            }
            Message::Banner(line) => {
                parse_and_fan_out(
                    &mut terminal,
                    OutputChunk::from(line.into_bytes()),
                    &output_tx,
                );
            }
            Message::HookOutput(bytes) => {
                parse_and_fan_out(&mut terminal, OutputChunk::from(bytes), &output_tx);
            }
            Message::Resize {
                rows,
                cols,
                line,
                reply,
            } => {
                let changed =
                    resize_and_banner(&mut terminal, &mut reader, rows, cols, &line, &output_tx);
                let _ = reply.send(changed);
            }
            Message::Restore(bytes) => terminal.vt_write(&bytes),
            Message::SubscribeAndSnapshot { reply } => {
                // THE NO-GAPS ORDER: subscribe FIRST, then render. Every
                // chunk queued before this message is already parsed and
                // in the render; every chunk after it reaches the new
                // receiver — nothing is buffered at subscribe time, so
                // nothing is drained.
                let rx = output_tx.subscribe();
                let snapshot = reader.dump(&mut terminal, true);
                let _ = reply.send((rx, snapshot));
            }
            Message::Dump { history, reply } => {
                let _ = reply.send(reader.dump(&mut terminal, history));
            }
            #[cfg(test)]
            Message::Text { reply } => {
                let _ = reply.send(reader.text(&mut terminal));
            }
            #[cfg(test)]
            Message::Rows { reply } => {
                let _ = reply.send(reader.text_rows(&mut terminal));
            }
            #[cfg(test)]
            Message::Size { reply } => {
                let _ = reply.send(size(&terminal));
            }
            #[cfg(test)]
            Message::Cursor { reply } => {
                let _ = reply.send(dump::cursor(&terminal));
            }
            #[cfg(test)]
            Message::Hold(hold) => {
                let _ = hold.recv();
            }
        }
    }
}

/// Parse, then the fan-out — the pump's per-chunk step and every
/// voice's: one order on the owning thread. A `Lagged` subscriber is
/// fine — it rides the quiet window on either output route.
fn parse_and_fan_out(
    terminal: &mut Terminal<'_>,
    chunk: OutputChunk,
    output_tx: &broadcast::Sender<OutputChunk>,
) {
    terminal.vt_write(chunk.as_slice());
    let _ = output_tx.send(chunk);
}

/// THE CAPACITY SEAT (127.2): the cap in bytes, and never a line
/// count. `None` on the line setter is the engine's "unlimited" — no
/// path sets a limit — and the byte cap is the layered budget; zero
/// reaches the engine as zero.
pub(super) fn seat_capacity(terminal: &mut Terminal<'_>, capacity: u64) {
    let capacity = usize::try_from(capacity).expect("a screen capacity fits usize on every target");
    terminal
        .set_scrollback_max_lines(None)
        .expect("the engine takes an unlimited line count");
    terminal
        .set_scrollback_max_bytes(Some(capacity))
        .expect("the engine takes its byte cap");
}

/// The live geometry: (rows, cols).
pub(super) fn size(terminal: &Terminal<'_>) -> (u16, u16) {
    (
        terminal
            .rows()
            .expect("a row count on a live terminal cannot fail"),
        terminal
            .cols()
            .expect("a column count on a live terminal cannot fail"),
    )
}

/// THE RESIZE, the one message: the geometry move, the tail test, the
/// overwrite decision, the write and the fan-out — no feeder
/// interleaves inside the decision. `false` when the geometry is
/// already this one: the message is silent, exactly as the inline
/// comparison was. The engine's own reflow law stands.
fn resize_and_banner(
    terminal: &mut Terminal<'_>,
    reader: &mut Reader,
    rows: u16,
    cols: u16,
    line: &str,
    output_tx: &broadcast::Sender<OutputChunk>,
) -> bool {
    if size(terminal) == (rows, cols) {
        return false;
    }
    terminal
        .resize(cols, rows, 0, 0)
        .expect("a resize on a live terminal cannot fail");
    // THE TAIL: the screen's last non-blank row, tested against the
    // full daemon-signed grammar — a match, and the fresh banner
    // OVERWRITES that row in place (absolute CUP + erase-line + the
    // line, fed exactly as an append would be); no match, today's
    // append.
    let lines = reader.text_rows(terminal);
    let overwrite = tail::tail_row(&lines).filter(|&row| tail::is_resize_banner_tail(&lines[row]));
    let feed = match overwrite {
        Some(row) => format!("\x1b[{};1H\x1b[2K{line}", row + 1).into_bytes(),
        None => line.as_bytes().to_vec(),
    };
    parse_and_fan_out(terminal, OutputChunk::from(feed), output_tx);
    // THE CAP, RE-ASKED: the engine does not enforce it on the re-wrap
    // itself, so a widened screen can sit pages over its budget until
    // the process prints again — the same ask, read back from the
    // engine, applies it now.
    let cap = terminal
        .scrollback_max_bytes()
        .expect("a scrollback read on a live terminal cannot fail");
    terminal
        .set_scrollback_max_bytes(cap)
        .expect("the engine takes its byte cap");
    true
}

// ---- THE LOGGER ----

/// The engine's log, routed into `tracing` — see the module doc for
/// the levels.
struct EngineLog;

impl Logger for EngineLog {
    fn log(&self, level: Level, scope: &str, message: &str) {
        // A child's bytes, not the daemon's troubles: an engine error
        // warns, everything beneath rides debug and below.
        match level {
            Level::Error => tracing::warn!(target: LOG_TARGET, scope, "{message}"),
            Level::Warning | Level::Info => {
                tracing::debug!(target: LOG_TARGET, scope, "{message}");
            }
            _ => tracing::trace!(target: LOG_TARGET, scope, "{message}"),
        }
    }
}

/// Seat the engine's log handler. The binding's one-seat law: a
/// handler is installed once a process, before any other engine call —
/// so every screen seats it right before its terminal is born, and
/// the first screen born wins the seat; every later refusal is "already
/// seated" (or another thread mid-install, which then wins) and costs
/// nothing.
pub(super) fn seat_logger() {
    let _ = libghostty_vt::sys::LOGGER.install(&EngineLog);
}
