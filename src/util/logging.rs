//! tracing initialization per role (§14):
//! - daemon → non-blocking appender to **stdout** (auto-summon redirects
//!   stdout to `~/.necroproc/daemon.log`; foreground mode shows the terminal),
//!   guarded by a `WorkerGuard` the daemon holds for its whole life;
//! - CLI → plain **stderr** writer (stdout stays clean for `tail`/`dump`);
//! - TUI → [`RingTee`], the in-memory ring buffer feeding the logging
//!   window (phase 14): the TUI owns the screen, so stderr is not a
//!   canvas for logs — client-side events (IPC errors, SSE reconnects,
//!   event processing) tee into the ring instead, and the pane renders
//!   what it holds, severity-styled ratatui-side. Server-side logs stay
//!   in `daemon.log`; v1 never streams them into the TUI (§13).

use std::collections::VecDeque;
use std::io;
use std::sync::Arc;

use parking_lot::Mutex;
use tokio::sync::watch;
use tracing::Level;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;

/// The ring's default bound — how many recent log lines the TUI window
/// keeps before the oldest fall off the far end. A pane needs recency,
/// not history: 1000 events of client-side noise cover every debugging
/// session the window serves, at a memory bound the TUI can afford per
/// §13's budget math. The `--ring-capacity` flag, `NECROPROC_RING_CAPACITY`,
/// and the config's `ui.ring_capacity` all override this —
/// `tui::resolve_capacity` owns that chain.
pub const DEFAULT_RING_CAPACITY: usize = 1000;

/// The TUI's logging destination (§638/§14): a bounded ring of formatted
/// lines. tracing's fmt layer writes into it through [`MakeWriter`], one
/// line per event, oldest evicted once the capacity is reached; the TUI
/// snapshots the buffer each frame and renders the tail. A clone of the
/// handle sees the same ring — `init_tui` hands the subscriber one clone
/// and the TUI loop the other.
///
/// Lines carry NO ANSI codes: the subscriber is built with `with_ansi`
/// off, because these bytes feed a ratatui cell buffer, not a terminal
/// — embedded escapes would garble the pane.
///
/// The ring also carries the pane's wake signal (phase 16's deferred
/// render): every completed line bumps a `watch` channel the window
/// loop subscribes to, so fresh log lines render the moment they land
/// instead of riding a constant redraw tick. Producers outside the
/// ring — the monitor's parser feed tasks — bump the same channel
/// through [`RingTee::bump`]; one signal, one select arm, and a burst
/// of lines coalesces into a single wake.
#[derive(Clone)]
pub struct RingTee {
    inner: Arc<Ring>,
}

struct Ring {
    lines: Mutex<VecDeque<LogLine>>,
    capacity: usize,
    /// The deferred-render wake: bumped per completed line. The paired
    /// receiver is dropped at construction — the loop subscribes its
    /// own via [`RingTee::redraw`], and `send_modify` works with zero
    /// receivers.
    redraw: watch::Sender<u64>,
}

/// One captured log line: the formatted text as the pane shows it, plus
/// the severity the event carried. The ring stays ANSI-free (the
/// subscriber's `with_ansi` is off) — the severity rides as STRUCTURED
/// data so the renderer styles it ratatui-side, never as escapes
/// garbling the cell buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub level: Level,
    pub text: String,
}

/// The severity a formatted compact line carries: the level token is the
/// line's second whitespace word (timestamp, then the 5-wide level) by
/// the compact format's construction. An unknown token means a line the
/// formatter wrote without a level — treat it as INFO, the pane's
/// uncolored default, rather than guess wrong.
fn level_of(line: &str) -> Level {
    match line.split_whitespace().nth(1) {
        Some("ERROR") => Level::ERROR,
        Some("WARN") => Level::WARN,
        Some("DEBUG") => Level::DEBUG,
        Some("TRACE") => Level::TRACE,
        _ => Level::INFO,
    }
}

impl RingTee {
    /// A ring holding the `capacity` most recent lines.
    pub fn new(capacity: usize) -> Self {
        let (redraw, _unused) = watch::channel(0);
        Self {
            inner: Arc::new(Ring {
                lines: Mutex::new(VecDeque::with_capacity(capacity.min(4096))),
                capacity,
                redraw,
            }),
        }
    }

    /// Snapshot of the ring, oldest line first. The clone under the lock
    /// is the pane's whole read cost — bounded by the capacity, never by
    /// how long the TUI has run.
    pub fn lines(&self) -> Vec<LogLine> {
        self.inner.lines.lock().iter().cloned().collect()
    }

    /// The ring's bound — how many lines it holds before eviction.
    pub fn capacity(&self) -> usize {
        self.inner.capacity
    }

    /// A fresh watcher for the redraw wake: the loop's select arm waits
    /// on it. A new watcher starts with the current state marked seen —
    /// only lines (or bumps) from now on wake it.
    pub(crate) fn redraw(&self) -> watch::Receiver<u64> {
        self.inner.redraw.subscribe()
    }

    /// The redraw wake for producers outside the ring — the monitor's
    /// parser feeds call this when new output bytes land in a parser.
    /// Bursts coalesce: the watcher resolves once per batch.
    pub(crate) fn bump(&self) {
        self.inner.redraw.send_modify(|generation| *generation += 1);
    }
}

/// The per-event writer the fmt layer talks to. One instance per event:
/// tracing formats an event as several small `write` calls (timestamp,
/// level, message, fields, newline), so the pieces accumulate here and
/// complete lines drain into the ring as newlines arrive. A trailing
/// partial line flushes on drop — a formatter that skips the final
/// newline still lands exactly one line. Public only because it names
/// the [`MakeWriter`] association; construction stays inside the ring.
pub struct RingWriter {
    ring: Arc<Ring>,
    buf: String,
}

impl<'a> MakeWriter<'a> for RingTee {
    type Writer = RingWriter;

    fn make_writer(&'a self) -> Self::Writer {
        RingWriter {
            ring: Arc::clone(&self.inner),
            buf: String::new(),
        }
    }
}

impl io::Write for RingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let piece = std::str::from_utf8(buf)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "non-utf8 log output"))?;
        self.buf.push_str(piece);
        while let Some(end) = self.buf.find('\n') {
            let line = self.buf.drain(..=end).collect::<String>();
            self.push(line[..line.len() - 1].to_string());
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl RingWriter {
    /// One formatted line into the ring, its severity parsed off the
    /// compact format, evicting the oldest past the capacity. The lock
    /// is a parking_lot mutex (§14: no poisoning) and every event's
    /// critical section is a push plus maybe a pop.
    fn push(&self, line: String) {
        let entry = LogLine {
            level: level_of(&line),
            text: line,
        };
        let mut lines = self.ring.lines.lock();
        lines.push_back(entry);
        while lines.len() > self.ring.capacity {
            lines.pop_front();
        }
        drop(lines);
        // The line is in: wake the pane. (Unconditional while the
        // logging pane is always open; the future toggle gates it.)
        self.ring.redraw.send_modify(|generation| *generation += 1);
    }
}

impl Drop for RingWriter {
    fn drop(&mut self) {
        if !self.buf.is_empty() {
            // Take first: the argument is evaluated before the receiver
            // borrow of `push` would conflict with `self.buf`.
            let leftover = std::mem::take(&mut self.buf);
            self.push(leftover);
        }
    }
}

/// Initialize TUI logging (phase 14): the global subscriber tees every
/// captured event — compact one-line format, no ANSI — into the returned
/// ring, which the TUI renders. The capacity arrives resolved (the
/// caller runs `tui::resolve_capacity`: flag > env > config > the
/// default). `RUST_LOG` tunes the capture (§14 convention), default
/// `info`.
pub fn init_tui(capacity: usize) -> RingTee {
    let tee = RingTee::new(capacity);
    tracing_subscriber::fmt()
        .compact()
        .with_ansi(false)
        .with_env_filter(env_filter("info"))
        .with_writer(tee.clone())
        .init();
    tee
}

/// Daemon tracing format (§12: `--log-format pretty|compact`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogFormat {
    Pretty,
    Compact,
}

/// Initialize daemon logging; returns the guard that must be held for the
/// process's whole life (dropping it flushes and shuts the worker down).
pub fn init_daemon(format: LogFormat) -> WorkerGuard {
    let filter = env_filter("info");
    let (writer, guard) = tracing_appender::non_blocking(std::io::stdout());
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer);
    match format {
        LogFormat::Pretty => builder.pretty().init(),
        LogFormat::Compact => builder.compact().init(),
    }
    guard
}

/// Initialize CLI logging: themes and errors to stderr, `RUST_LOG`-tunable.
pub fn init_cli() {
    tracing_subscriber::fmt()
        .with_env_filter(env_filter("warn"))
        .with_writer(std::io::stderr)
        .init();
}

/// `RUST_LOG` if set, else the role's default level.
fn env_filter(default: &str) -> EnvFilter {
    EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default))
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use tracing::Dispatch;
    use tracing_subscriber::EnvFilter;

    use super::*;

    /// Run `emit` under a scoped subscriber writing into `tee`:
    /// `with_default` installs the dispatcher for the closure only, so
    /// tests share no global state and can run in parallel. Mirrors
    /// `init_tui`'s shape (compact, no ANSI, `RUST_LOG`-style filter)
    /// minus the global install.
    fn captured(tee: &RingTee, filter: &str, emit: impl FnOnce()) {
        let subscriber = tracing_subscriber::fmt()
            .compact()
            .with_ansi(false)
            .with_env_filter(EnvFilter::new(filter))
            .with_writer(tee.clone())
            .finish();
        tracing::dispatcher::with_default(&Dispatch::new(subscriber), emit);
    }

    #[test]
    fn the_ring_evicts_its_oldest_lines() {
        let tee = RingTee::new(3);
        captured(&tee, "info", || {
            tracing::info!("first");
            tracing::info!("second");
            tracing::info!("third");
            tracing::info!("fourth");
            tracing::info!("fifth");
        });
        let lines = tee.lines();
        assert_eq!(
            lines.len(),
            3,
            "the ring holds only the capacity: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .all(|line| line.level == Level::INFO && line.text.contains("INFO")),
            "the stock compact format names the level and the ring keeps it: {lines:?}"
        );
        assert!(
            lines[0].text.contains("third") && lines[2].text.contains("fifth"),
            "oldest evicted, order preserved: {lines:?}"
        );
    }

    #[test]
    fn the_ring_keeps_each_line_severity() {
        let tee = RingTee::new(10);
        captured(&tee, "debug", || {
            tracing::error!("loud");
            tracing::warn!("cautionary");
            tracing::info!("spoken");
            tracing::debug!("quiet");
        });
        let lines = tee.lines();
        assert_eq!(lines.len(), 4);
        let levels: Vec<_> = lines.iter().map(|line| line.level).collect();
        assert_eq!(
            levels,
            vec![Level::ERROR, Level::WARN, Level::INFO, Level::DEBUG],
            "each line carries its own severity: {lines:?}"
        );
        assert!(lines[0].text.contains("loud") && lines[3].text.contains("quiet"));
    }

    #[test]
    fn a_line_without_a_level_word_defaults_to_info() {
        // The defensive path: a formatted line that is not the compact
        // shape renders uncolored rather than styled by a guess.
        let tee = RingTee::new(10);
        let mut writer = tee.make_writer();
        writer
            .write_all(b"no shape at all\n")
            .expect("the ring accepts bytes");
        drop(writer);
        assert_eq!(tee.lines()[0].level, Level::INFO);
    }

    #[test]
    fn partial_writes_stay_partial_until_the_newline() {
        let tee = RingTee::new(10);
        let mut writer = tee.make_writer();
        writer.write_all(b"hel").expect("the ring accepts bytes");
        writer
            .write_all(b"lo\nwor")
            .expect("the ring accepts bytes");
        assert_eq!(
            tee.lines()[0].text,
            "hel".to_owned() + "lo",
            "one line per newline, the partial stays buffered"
        );
        writer
            .write_all(b"ld\n".as_slice())
            .expect("the ring accepts bytes");
        assert_eq!(tee.lines().len(), 2);
        assert_eq!(tee.lines()[1].text, "world");
        drop(writer);
        assert_eq!(tee.lines().len(), 2, "no phantom line from a clean write");
    }

    #[test]
    fn a_writer_dropped_mid_line_flushes_it() {
        let tee = RingTee::new(10);
        let mut writer = tee.make_writer();
        writer
            .write_all(b"unfinished")
            .expect("the ring accepts bytes");
        drop(writer);
        assert_eq!(tee.lines()[0].text, "unfinished");
    }

    #[test]
    fn the_filter_gates_what_the_ring_captures() {
        let tee = RingTee::new(10);
        captured(&tee, "info", || {
            tracing::debug!("quiet");
            tracing::info!("spoken");
        });
        let lines = tee.lines();
        assert_eq!(lines.len(), 1, "below the filter, no line: {lines:?}");
        assert!(lines[0].text.contains("spoken"), "{lines:?}");
    }

    #[test]
    fn handles_see_the_same_ring() {
        let tee = RingTee::new(10);
        captured(&tee, "info", || tracing::info!("one ring"));
        let clone = tee.clone();
        assert_eq!(clone.lines(), tee.lines());
        assert_eq!(clone.capacity(), 10);
    }

    /// The deferred-render contract: a completed line wakes the watcher,
    /// the watcher a fresh loop subscribes starts seen (the lines already
    /// in the ring belong to the frame it will draw anyway), and the
    /// explicit bump — the monitor's parser-feed path — wakes it too.
    #[test]
    fn a_fresh_line_signals_the_redraw_wake() {
        let tee = RingTee::new(10);
        captured(&tee, "info", || tracing::info!("before the watcher"));
        let redraw = tee.redraw();
        assert!(
            !redraw.has_changed().expect("the watch never fails"),
            "a fresh watcher starts seen — history renders with the first frame"
        );
        captured(&tee, "info", || tracing::info!("after the watcher"));
        assert!(
            redraw.has_changed().expect("the watch never fails"),
            "the completed line wakes the renderer"
        );
        tee.bump();
        assert!(
            redraw.has_changed().expect("the watch never fails"),
            "the explicit bump wakes the renderer too"
        );
    }
}
