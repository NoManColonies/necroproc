//! The TUI scrying glass (ratatui + tui-term). Landed: the
//! logging window (`d` summons the ring as a near-full live overlay),
//! the daemon connection (the connect story
//! reused whole: discovery, retry/backoff, auto-summon, before the
//! alternate screen so a failed ritual fails on the ordinary terminal),
//! the read-only monitor (one chosen process's screen and live
//! state, subscriptions fanned out to every process at startup), the
//! freeze (`z` freezes the view onto a hardcopy page of the
//! pane, any key re-enters), the restart (`r` bounces the alive,
//! revives the crashed), the modals, and the adaptive
//! footer.
//!
//! Screen law: everything happens on the **alternate screen**
//! under raw mode, restored on every exit path — quit, key, or error —
//! so a failed vision never strands the shell. Mouse capture rides with
//! it (the wheel amendment): the wheel is the pane's
//! scrollback control — the diary's while its glass is up — so
//! the terminal's own wheel-scroll is taken over for the window's life
//! and handed back on every exit. The loop is a
//! tokio select with NO constant tick — deferred rendering: an
//! iteration runs only when content can have changed.
//! The four triggers: an input event — key, resize, or wheel tick
//! (crossterm's [`EventStream`]) —, new bytes in a parser or a fresh
//! line in the ring (both bump the ring's redraw `watch` — one
//! channel, one arm, bursts coalesce), a lifecycle transition (the
//! daemon's `/sse/events`), and the uptime beat, which sleeps to the
//! exact instant a humanized form next changes (`up 15s` → `up 16s`,
//! `up 1m` → `up 2m`) instead of ticking every second. A quiet world
//! draws nothing. Every iteration redraws, which makes resize handling
//! free.
//!
//! Boundary: the styled chrome stream wraps ONLY the CLI's
//! line writes. The TUI owns its screen — ratatui renders cells
//! straight to the alternate screen and the logging pane's ring holds
//! ANSI-free text by construction — so nothing here rides anstream, and
//! nothing the TUI prints can ever be mistaken for PTY passthrough.

use std::future::Future;
use std::io::Stdout;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use crossterm::cursor::Show;
use crossterm::event::DisableMouseCapture;
use crossterm::event::EnableMouseCapture;
use crossterm::event::Event;
use crossterm::event::EventStream;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyModifiers;
use crossterm::event::MouseEventKind;
use crossterm::execute;
use crossterm::terminal::EnterAlternateScreen;
use crossterm::terminal::LeaveAlternateScreen;
use crossterm::terminal::disable_raw_mode;
use crossterm::terminal::enable_raw_mode;
use crossterm::terminal::size;
use futures_core::Stream;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Constraint;
use ratatui::layout::Layout;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use snafu::ResultExt;
use tokio_stream::StreamExt;
use tracing::Level;
use tui_term::widget::PseudoTerminal;
use unicode_truncate::UnicodeTruncateStr;
use unicode_width::UnicodeWidthStr;

use crate::cli;
use crate::cli::glyphs::Glyphs;
use crate::cli::status;
use crate::config;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::client::ClientError;
use crate::error::tui;
use crate::rpc::Client;
use crate::rpc::sse::SseEvent;
use crate::util::logging;
use crate::util::logging::DEFAULT_RING_CAPACITY;
use crate::util::logging::LogLine;
use crate::util::logging::RingTee;
use crate::wire::ProcessSummary;
use crate::wire::ResizeRequest;
use crate::wire::ResizeResponse;
use crate::wire::ResizeSeatGrant;
use tokio::sync::watch;

/// The window's seat knowledge: the grant's token once the
/// claim lands, `None` while the seat is elsewhere. The claim task
/// writes; the loop reads on every resize and clears on a freed
/// broadcast. parking_lot: an infallible lock — a poisoned seat cell
/// is not a state this window can act on.
pub(crate) type SeatToken = Arc<parking_lot::Mutex<Option<String>>>;

/// The resize-seat claim ritual, shared by the TUI window and
/// the CLI's `tail` — any live viewport may drive the world. The
/// conversation names its process: the claim goes out for the AIMED
/// process (`aim` — the TUI's monitor publishes every dropdown
/// switch; tail's aim never moves), and when the aim moves the lease
/// drops — the release — and the next lap claims under the new name.
/// Claims `GET /sse/resize-seat?process={name}`: granted, the token
/// lands in the cell (when the caller keeps one) and the holder's
/// CURRENT geometry posts at once — the takeover reconciliation,
/// `chrome_rows` subtracted (the TUI's window furniture; tail's raw
/// passthrough has none) — then the task parks on the stream: its
/// drop IS the release. Refused (a window holds the seat; the world
/// stays theirs): a debug line, and the task parks on the lifecycle
/// hub — the freed broadcast re-arms the holder's loop, an aim move
/// re-claims at once, and tail simply follows without the seat. No
/// terminal, no claim; no aimed process, no claim — the seat
/// exists for a process's window.
pub(crate) async fn hold_resize_seat(
    client: Client,
    aim: watch::Receiver<Option<ProcessName>>,
    chrome_rows: u16,
    seat_token: Option<SeatToken>,
) {
    if crate::util::term::terminal_size().is_none() {
        return;
    }
    let mut aim = aim;
    loop {
        // The lap's aim: no aimed process, no seat. Wait for one (the
        // monitor publishes every switch); the sender dying means the
        // window is ending — the ritual quiets.
        let Some(name) = aim.borrow_and_update().clone() else {
            if aim.changed().await.is_err() {
                return;
            }
            continue;
        };
        let Ok(mut stream) = client
            .sse(&format!("/sse/resize-seat?process={name}"))
            .await
        else {
            // Held: park on the lifecycle hub until THAT process's
            // holder lets go — the freed event NAMING our process
            // re-arms the claim instantly (another process's freed is
            // no concern of ours — the seats are per-process) — or
            // until the aim moves, which re-claims under the new name
            // at once. The events stream ends with the daemon's
            // goodbye; that ends the ritual too (a dark daemon quiets
            // the seat).
            let Ok(mut events) = client.sse("/sse/events").await else {
                return;
            };
            // When the aim's sender dies (tail's never moves; the
            // window's means it is ending) the freed wait carries on
            // alone — the branch retires, nothing busy-polls.
            let mut aim_alive = true;
            loop {
                tokio::select! {
                    outcome = events.next() => match outcome {
                        Some(Ok(event)) => {
                            if let Ok(crate::wire::LifecycleEvent::ResizeSeatFreed {
                                process,
                            }) = serde_json::from_str::<crate::wire::LifecycleEvent>(&event.data)
                                && process == name
                            {
                                break;
                            }
                        }
                        _ => return,
                    },
                    changed = aim.changed(), if aim_alive => {
                        match changed {
                            Ok(_) => break,
                            Err(_) => aim_alive = false,
                        }
                    }
                }
            }
            continue;
        };
        // The grant is the stream's FIRST event; without it the claim
        // is voiceless — release by dropping (a dead claim stream ends
        // the ritual; a dark daemon quiets every arm).
        let Some(Ok(event)) = stream.next().await else {
            return;
        };
        let Ok(grant) = serde_json::from_str::<ResizeSeatGrant>(&event.data) else {
            tracing::warn!("a resize grant lied about the wire: {:?}", event.data);
            return;
        };
        tracing::info!("the resize seat is ours");
        if let Some(cell) = &seat_token {
            *cell.lock() = Some(grant.token.clone());
        }
        // The takeover reconciliation: the holder's window speaks at
        // once, under the aimed process's name. `terminal_size()` reads
        // (rows, cols) — the TIOCGWINSZ order.
        if let Some((rows, cols)) = crate::util::term::terminal_size() {
            let request = ResizeRequest {
                process: name.clone(),
                rows: (rows.saturating_sub(chrome_rows)).max(1),
                cols: cols.max(1),
                token: grant.token,
            };
            if let Err(err) = client
                .post_json::<ResizeRequest, ResizeResponse>("/resize", &request)
                .await
            {
                tracing::warn!("the takeover resize refused: {err}");
            }
        }
        // Park: the lease lives exactly as long as this connection —
        // or until the aim moves, which drops the stream (the drop IS
        // the release under the old name) and the next lap claims under
        // the new one. When the aim's sender dies the connection's own
        // end stays the release — the branch retires, the park carries
        // on. The goodbye (or the holder's end) closes the stream the
        // same way: the daemon reads the drop as the release, the cell
        // clears, and the walk re-arms (a live daemon answers the next
        // claim; a dark one ends it).
        let mut aim_alive = true;
        loop {
            tokio::select! {
                outcome = stream.next() => match outcome {
                    Some(Ok(_)) => {}
                    Some(Err(err)) => {
                        tracing::warn!("the resize-seat stream failed: {err}");
                        break;
                    }
                    None => break,
                },
                changed = aim.changed(), if aim_alive => {
                    match changed {
                        Ok(_) => break,
                        Err(_) => aim_alive = false,
                    }
                }
            }
        }
        if let Some(cell) = &seat_token {
            *cell.lock() = None;
        }
    }
}

mod freeze;
mod modal;
mod monitor;
mod term;

use self::modal::Kind;
use self::modal::Payload;
use self::monitor::Monitor;
use self::monitor::Settled;
use self::monitor::beat_deadline;
use self::monitor::bottom_border;
use self::monitor::top_border;
use self::monitor::truncate_spans;
use self::term::PaneScreen;

/// The ceiling of the valid capacity range: a fat-fingered knob must not
/// eat the machine. Above it every layer falls through to the default.
const RING_CAPACITY_CEILING: usize = 1_000_000;

/// The ring capacity resolution — the same config-search
/// chain the glyph theme rides: the `--ring-capacity` flag >
/// `NECROPROC_RING_CAPACITY` env > the config's `ui.ring_capacity` >
/// [`DEFAULT_RING_CAPACITY`]. One validity rule covers every layer
/// (1..=[`RING_CAPACITY_CEILING`]): an out-of-range or unparsable value
/// skips THAT layer. The config layer is LENIENT like the glyphs peek —
/// a missing file, an unparsable config, or a bad value is a layer
/// absent, because a cosmetic knob never fails a window. (The flag
/// itself is typed, so clap still rejects non-numeric spellings.)
pub fn resolve_capacity(flag: Option<usize>, explicit_config: Option<&Path>) -> usize {
    let env = std::env::var_os("NECROPROC_RING_CAPACITY")
        .map(|value| value.to_string_lossy().into_owned());
    let config = read_config_capacity(explicit_config);
    pick(flag, env.as_deref(), config)
}

/// The pure chain the layers feed — the env string parses here so the
/// layers above [`pick`] stay uniform.
fn pick(flag: Option<usize>, env: Option<&str>, config: Option<usize>) -> usize {
    if let Some(capacity) = flag.filter(valid_capacity) {
        return capacity;
    }
    if let Some(capacity) = env.and_then(parse_capacity).filter(valid_capacity) {
        return capacity;
    }
    if let Some(capacity) = config.filter(valid_capacity) {
        return capacity;
    }
    DEFAULT_RING_CAPACITY
}

fn valid_capacity(capacity: &usize) -> bool {
    (1..=RING_CAPACITY_CEILING).contains(capacity)
}

fn parse_capacity(value: &str) -> Option<usize> {
    value.trim().parse().ok()
}

/// The config layer of [`resolve_capacity`]: the same config search the
/// boot uses, read for `ui.ring_capacity` only; any failure means the
/// layer is absent.
fn read_config_capacity(explicit_config: Option<&Path>) -> Option<usize> {
    let path = config::resolve_path(explicit_config);
    if !path.exists() {
        return None;
    }
    config::read_ui_ring_capacity(&path).unwrap_or(None)
}

/// The window: connect to the daemon on the connect story's
/// terms, install the ring tee at the resolved capacity, raise the
/// monitor (the fan-out subscriptions — also before the alternate
/// screen, same attach rule), run the event loop until `q` or ctrl-c,
/// and restore the shell no matter how the vision ends. The order is
/// load-bearing: the ring installs FIRST (everything this process does
/// from here is the window's own story and belongs in the pane), the
/// connect + monitor raise run BEFORE the alternate screen (the
/// `attach` rule: a failed ritual — no daemon, an unparsable config,
/// a vanished daemon, a `--process` name the catalog does not hold —
/// fails on the ordinary terminal, where `main`'s styled error line is
/// readable), and errors leave with the screen already restored. The
/// pane title names the bound it installed (the layer chain: the knob's
/// winner is always on screen), and the body names the socket it found.
pub async fn run(
    capacity: usize,
    explicit_config: Option<&Path>,
    process: Option<String>,
    glyphs: &'static Glyphs,
) -> Result<(), tui::Error> {
    let tee = logging::init_tui(capacity);
    let client = cli::connect(explicit_config).await?;
    tracing::info!("the daemon answers on {}", client.socket().display());
    tracing::info!("the logging window opens");
    // The redraw watcher arms BEFORE the monitor raises, so every bump
    // from here on — the fan-out's "subscribed" lines, the snapshot
    // bytes — wakes the loop from the start instead of waiting on a
    // tick that no longer exists.
    let redraw = tee.redraw();
    let monitor = Monitor::raise(&client, process.as_deref(), &tee, glyphs).await?;

    enable_raw_mode().context(tui::IoSnafu {
        action: "enter raw mode",
    })?;
    execute!(std::io::stdout(), EnterAlternateScreen).context(tui::IoSnafu {
        action: "enter the alternate screen",
    })?;
    execute!(std::io::stdout(), EnableMouseCapture).context(tui::IoSnafu {
        action: "take over the mouse wheel",
    })?;

    // The resize seat: the window claims `GET /sse/resize-seat`
    // as a background task — the granted stream IS the holding, its
    // token lands in the shared cell, and the release is the stream's
    // drop whenever this window ends. One window drives the geometry;
    // the others re-attempt when `resize-seat freed` lands on the
    // lifecycle stream (the loop's arm).
    let seat_token = Arc::new(parking_lot::Mutex::new(None));
    tokio::spawn(hold_resize_seat(
        client.clone(),
        monitor.aim(),
        CHROME_ROWS,
        Some(Arc::clone(&seat_token)),
    ));

    let outcome = window(&tee, redraw, monitor, client, seat_token).await;

    // The shell gets its view back no matter how the window ended; after
    // a vanished terminal even the restore fails — best effort from here
    // on, exactly like `attach`. The wheel goes with the screen: the
    // terminal's own scroll-back resumes where the window took it over.
    let _ = execute!(std::io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
    let _ = disable_raw_mode();
    let _ = std::io::Write::flush(&mut std::io::stdout());
    outcome
}

/// The window's resize-seat claim. Granted: the token lands in
/// the shared cell and the window POSTs its CURRENT geometry at once —
/// the takeover reconciliation (the holder's window IS the truth; a
/// survivor that never resizes would leave the children at a dead
/// window's size forever). The stream then parks for the window's
/// life: its drop is the release. Held: the refusal logs, the task
/// ends, and the lifecycle stream's `resize-seat freed` re-spawns this
/// claim.
/// The window proper: one terminal, one select loop. Kept separate from
/// [`run`] so the restore sequencing lives in exactly one place. The
/// arms — all of them content triggers, none of them a constant tick
/// (the deferred-render law): keys and resizes, the ring's redraw wake
/// (fresh log lines and fresh parser bytes arrive through it), the
/// uptime beat (sleeping to the humanize boundary), and the daemon's
/// lifecycle stream — retired into a pending future once it ends, so a
/// dark daemon quiets the arm without ending the window (the ring
/// carries the news; `q` remains the exit).
async fn window(
    tee: &RingTee,
    mut redraw: watch::Receiver<u64>,
    mut monitor: Monitor,
    client: Client,
    seat_token: SeatToken,
) -> Result<(), tui::Error> {
    let backend = CrosstermBackend::new(std::io::stdout());
    let mut terminal = Terminal::new(backend).context(tui::IoSnafu {
        action: "start the renderer",
    })?;
    let mut events = EventStream::new();
    // The lifecycle stream as a trait object so it can retire into a
    // pending future once it ends — a dark daemon quiets the arm without
    // a select guard (and without borrowing `monitor` while polling).
    let mut lifecycle: Pin<Box<dyn Stream<Item = Result<SseEvent, ClientError>> + Send>> = Box::pin(
        monitor
            .lifecycle
            .take()
            .expect("the monitor raises with its lifecycle stream"),
    );

    let mut beat_at = beat_deadline(&monitor.summaries);
    // The freeze: true while the hardcopy page is on
    // the real screen. The loop keeps consuming every trigger — SSE
    // bytes, ring lines, the beat, lifecycle transitions — but paints
    // nothing; the panes live on the alt screen we have left.
    let mut frozen = false;
    // The modals (dropdown, picker, diary — with their key remaps): the
    // dropdown (Tab) as a centered LIVE chooser — its rows repaint
    // from the synced summaries every frame, the cursor anchored by
    // name — the preset picker (`space`) as a centered snapshot, and
    // the log modal (`d`) as a NEAR-FULL LIVE overlay —
    // each TOGGLING: the opening key's second press closes its own
    // modal; Esc closes any. While one is up it owns every keypress
    // but ctrl-c — arrows move the choosers' cursors (wrapping around
    // the ends) and scroll the diary's seat (end-anchored, `G`/
    // End releasing it back to the tail), Enter acts on the choosers
    // and no-ops on the diary; the OTHER toggle keys
    // are swallowed, and so is every verb key — `p` inside a modal is
    // swallowed, never a pin. `q` waits behind the close, because a
    // stray quit from inside a list being browsed is how windows lose
    // work.
    let mut modal: Option<Kind> = None;
    // The last refused verb's footer note (the themed error in
    // the footer). Set when a control call settles wrong; cleared by
    // the NEXT keypress — acknowledgement, not a timer (the
    // deferred-render law has no clock for it). The note
    // carries the carousel: a WIDE note breathes at the head, walks
    // its window one char per [`CAROUSEL_STEP`], breathes at the
    // tail, restarts — LATEST-WINS.
    let mut note: Option<Note> = None;
    // The carousel's stored wake: an ABSOLUTE instant,
    // re-derived only at the mutation moments (arrival,
    // acknowledgement, an advance step, a resize) — the
    // `beat_deadline` discipline — so wakeups from other arms never
    // restart the countdown. `None` is the ADVANCE GATE: note-free or
    // a static-width note owes no wake, and the loop falls back to
    // the ordinary idle tick.
    let mut advance_at: Option<tokio::time::Instant> = None;
    // The window's live width, for the gate's printable-space
    // arithmetic. Seeded once here and kept fresh by the resize arm —
    // the only thing that can move it.
    let mut cols: u16 = size().map_or(80, |(found, _)| found);
    // One control verb in flight: the pin/unpin future the
    // key arm installed, polled by its own select arm. The daemon's
    // health gate can outlast a keystroke's patience — awaiting the
    // call IN the key arm would freeze every trigger for up to the
    // gate's window — so the call runs OUTSIDE the arms and the loop
    // keeps living until it settles. Idle between verbs: a future that
    // never completes (the lifecycle arm's own retirement idiom).
    let mut control: Pin<Box<dyn Future<Output = Result<Settled, ClientError>> + Send>> =
        Box::pin(std::future::pending());

    // The first frame rides the setup: a quiet world — an empty
    // catalog, an idle daemon — has no wake coming to paint it.
    draw(&mut terminal, &monitor, modal.as_mut(), note.as_ref()).context(tui::IoSnafu {
        action: "draw the first frame",
    })?;

    loop {
        // Rebuilt each pass armed with the SAME absolute deadline, so
        // wakeups from other arms never restart the countdown; `None`
        // (an idle world) is a future that never completes.
        let beat = async move {
            match beat_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending::<()>().await,
            }
        };
        // The carousel's wake: the same stored-deadline
        // discipline; `None` — note-free or a static-width note — is
        // a future that never completes, the ADVANCE GATE handing the
        // loop back to the ordinary idle tick.
        let advance = async move {
            match advance_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            // The stream never ends — a None here would mean the event
            // thread died; treat it as the quiet quit rather than spin.
            maybe_event = events.next() => {
                let event = maybe_event
                    .transpose()
                    .context(tui::IoSnafu {
                        action: "read an event",
                    })?;
                match event {
                    // The stream never ends while the terminal lives —
                    // a None means the event thread died; quit rather
                    // than spin on an exhausted stream.
                    None => break,
                    Some(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                        // While the freeze page is out, EVERY keypress
                        // re-enters the coven — including `q`, whose
                        // quit meaning resumes only once the panes
                        // are back. (The page lives on the cooked
                        // main screen, so the terminal line-buffers
                        // input: crossterm speaks in whole lines
                        // there, and the re-entering keypress rides
                        // an Enter.)
                        if frozen {
                            enable_raw_mode().context(tui::IoSnafu {
                                action: "re-enter raw mode",
                            })?;
                            execute!(
                                std::io::stdout(),
                                EnterAlternateScreen,
                                EnableMouseCapture
                            )
                            .context(tui::IoSnafu {
                                action: "re-enter the alternate screen",
                            })?;
                            // The alt screen kept its last frame while
                            // we were away, but the renderer's diff
                            // does not know that — a fresh Terminal
                            // starts with an empty back buffer, so the
                            // next draw repaints EVERYTHING: re-entry
                            // is the CURRENT truth (the parsers never
                            // stopped eating bytes). ratatui's own
                            // `clear` is no good here: it asks the
                            // terminal where its cursor is, a
                            // round-trip (`CSI 6n`) nothing answers on
                            // a raw pty.
                            terminal = Terminal::new(CrosstermBackend::new(std::io::stdout()))
                                .context(tui::IoSnafu {
                                    action: "repaint after the freeze page",
                                })?;
                            frozen = false;
                        } else {
                            // A fresh keypress acknowledges the last
                            // refusal (the footer note is a flag, not
                            // a timer) — and the carousel's wake goes
                            // with it: the ADVANCE GATE disarms, the
                            // loop falls back to the ordinary idle
                            // tick.
                            note = None;
                            advance_at = None;
                            // Ctrl-c stays the reflex exit everywhere —
                            // raw mode swallows the terminal's own
                            // SIGINT, and a modal up is no reason to
                            // trap a panicking operator.
                            if matches!(
                                key.code,
                                crossterm::event::KeyCode::Char('c')
                                    if key.modifiers.contains(KeyModifiers::CONTROL)
                            ) {
                                break;
                            }
                            match modal.as_mut() {
                                // A modal up: it owns every keypress
                                // but the ctrl-c above. Esc closes;
                                // arrows walk the snapshot or scroll
                                // the diary's seat); Enter acts
                                // on a chooser — a switch is LOCAL
                                // (the parser is warm), a pin hands
                                // the request to the control future
                                // and closes the modal at once (the
                                // strip speaks the outcome as the
                                // lifecycle events land).
                                Some(kind) => match key.code {
                                    crossterm::event::KeyCode::Esc => modal = None,
                                    // The toggles: each modal closes on
                                    // its own key's second press — Tab
                                    // for the dropdown, `space` for the
                                    // picker (`space`), `d` for the
                                    // log modal. The OTHER
                                    // toggle keys are swallowed while a
                                    // modal is up (a modal owns the
                                    // keyboard) — and so is every verb
                                    // key: `p` inside a modal is
                                    // swallowed, never a pin.
                                    crossterm::event::KeyCode::Tab if kind.is_processes() => {
                                        modal = None
                                    }
                                    crossterm::event::KeyCode::Char(' ')
                                        if kind.is_presets() =>
                                    {
                                        modal = None
                                    }
                                    crossterm::event::KeyCode::Char('d') if kind.is_logs() => {
                                        modal = None
                                    }
                                    // The diary's scroll seat: the
                                    // arrows walk it a row at a time, a
                                    // page rides a glassful, `G`/End
                                    // release the seat back to the live
                                    // tail — and Enter stays cursorless
                                    // (the diary is not a chooser).
                                    crossterm::event::KeyCode::Up if kind.is_logs() => {
                                        kind.scroll_up(1)
                                    }
                                    crossterm::event::KeyCode::Down if kind.is_logs() => {
                                        kind.scroll_down(1)
                                    }
                                    crossterm::event::KeyCode::PageUp if kind.is_logs() => {
                                        kind.page_up()
                                    }
                                    crossterm::event::KeyCode::PageDown if kind.is_logs() => {
                                        kind.page_down()
                                    }
                                    crossterm::event::KeyCode::End
                                    | crossterm::event::KeyCode::Char('G')
                                        if kind.is_logs() =>
                                    {
                                        kind.diary_live()
                                    }
                                    crossterm::event::KeyCode::Up => kind.up(&monitor.summaries),
                                    crossterm::event::KeyCode::Down => kind.down(&monitor.summaries),
                                    // Enter acts only where a cursor
                                    // acts: the log modal has none, so
                                    // Enter no-ops there (the
                                    // diary is not a chooser).
                                    crossterm::event::KeyCode::Enter if !kind.is_logs() => {
                                        match kind.selected() {
                                            Some(Payload::Process(name)) => {
                                                monitor.switch_to(&name);
                                                modal = None;
                                            }
                                            Some(Payload::Preset(preset)) => {
                                                if let Some(pinning) =
                                                    monitor.pin_chosen(Some(preset))
                                                {
                                                    control = Box::pin(async move {
                                                        pinning.await.map(Settled::Pinned)
                                                    });
                                                }
                                                modal = None;
                                            }
                                            // An empty modal cannot open.
                                            None => modal = None,
                                        }
                                    }
                                    _ => {}
                                },
                                None => match key.code {
                                    crossterm::event::KeyCode::Char('q') => break,
                                    // The freeze: the hardcopy
                                    // mode under its operator's name —
                                    // the hardcopy. The pane's size at THIS
                                    // instant is the layout minus its
                                    // chrome; the page frames exactly
                                    // the window the operator was
                                    // looking at, live tail or scrolled
                                    // seat alike. The world keeps
                                    // spinning while the page is out —
                                    // raw mode off, main screen, the
                                    // mouse handed back — and only the
                                    // painting pauses (the gate below).
                                    crossterm::event::KeyCode::Char('z') => {
                                    let (cols, rows) = size().unwrap_or((0, 0));
                                    let body_rows = rows.saturating_sub(CHROME_ROWS);
                                    if let Some(page) = monitor.freeze_page(body_rows, cols) {
                                        disable_raw_mode().context(tui::IoSnafu {
                                            action: "leave raw mode for the freeze page",
                                        })?;
                                        execute!(
                                            std::io::stdout(),
                                            LeaveAlternateScreen,
                                            DisableMouseCapture,
                                            Show
                                        )
                                        .context(tui::IoSnafu {
                                            action: "leave the alternate screen for the freeze page",
                                        })?;
                                        print!("{page}");
                                        std::io::Write::flush(&mut std::io::stdout())
                                            .context(tui::IoSnafu {
                                                action: "print the freeze page",
                                            })?;
                                        frozen = true;
                                    }
                                }
                                    // The dropdown (Tab — the `o`
                                    // alias retired): the horde table as
                                    // a centered modal — the theme's
                                    // state icon, the pin glyph, the
                                    // active preset. An empty catalog
                                    // never opens one. Tab TOGGLES: the
                                    // second press closes.
                                    crossterm::event::KeyCode::Tab => {
                                        if let Some(kind) = Kind::processes(
                                            &monitor.summaries,
                                            monitor.chosen.as_ref(),
                                        ) {
                                            modal = Some(kind);
                                        }
                                    }
                                    // The picker (the remap —
                                    // `space` took the toggle; the
                                    // verb key took the letter): the
                                    // monitored process's presets;
                                    // Enter pins the chosen one (
                                    // the pin API IS the
                                    // preset-selection API). `space`
                                    // TOGGLES: the second press closes.
                                    crossterm::event::KeyCode::Char(' ') => {
                                        if let Some((presets, active)) = monitor.chosen_presets()
                                            && let Some(kind) =
                                                Kind::presets(presets, active, monitor.chosen.as_ref())
                                        {
                                            modal = Some(kind);
                                        }
                                    }
                                    // Pin and unpin under ONE
                                    // state-adaptive key (one
                                    // verb, one key): unpinned pins the
                                    // default-pin preset (no modal),
                                    // pinned unpins. The future
                                    // settles in its own select arm
                                    // either way; the strip speaks the
                                    // outcome as the lifecycle events
                                    // land (the `preset …` fact grows,
                                    // then drops; a running child's
                                    // unpin rides its death
                                    // banner into the pane).
                                    crossterm::event::KeyCode::Char('p') => {
                                        if monitor.chosen_is_pinned() {
                                            if let Some(unpinning) = monitor.unpin_chosen() {
                                                control = Box::pin(async move {
                                                    unpinning.await.map(Settled::Unpinned)
                                                });
                                            }
                                        } else if let Some(pinning) = monitor.pin_chosen(None)
                                        {
                                            control = Box::pin(async move {
                                                pinning.await.map(Settled::Pinned)
                                            });
                                        }
                                    }
                                    // The restart: the corrective rite
                                    // — a bounce when alive, a revive when crashed. The future settles in
                                    // its own select arm; the strip speaks
                                    // the attempt number as the lifecycle
                                    // lands, the pane opens on the fresh
                                    // attempt's separator.
                                    crossterm::event::KeyCode::Char('r') => {
                                        if let Some(restarting) = monitor.restart_chosen() {
                                            control = Box::pin(async move {
                                                restarting.await.map(Settled::Restarted)
                                            });
                                        }
                                    }
                                    // The batch rite (the capital of
                                    // `r`): revive EVERY crashed corpse in one
                                    // daemon pass, each rite its own walk. GLOBAL
                                    // — no chosen dependence, so no `if let` gate:
                                    // even an empty catalog holds the client. Zero
                                    // corpses refuses 409; the footer note speaks
                                    // the refusal (the carousel feeds on it).
                                    crossterm::event::KeyCode::Char('R') => {
                                        let batch = monitor.restart_crashed();
                                        control = Box::pin(async move {
                                            batch.await.map(Settled::BatchRestarted)
                                        });
                                    }
                                    // The logging dialog (the
                                    // letter's `L` retired, under its
                                    // operator's key): the ring's tail
                                    // as a NEAR-FULL centered overlay,
                                    // LIVE — the ring has recorded
                                    // from TUI start and the modal
                                    // repaints from it every frame;
                                    // only the old pane's render
                                    // site moved into it. `d`
                                    // TOGGLES: the second press
                                    // closes.
                                    crossterm::event::KeyCode::Char('d') => {
                                        modal = Some(Kind::logs(tee.clone()));
                                    }
                                    _ => {}
                                },
                            }
                        }
                    }
                    // The wheel (the second
                    // seat): the DIARY owns it while its modal is up —
                    // up toward older diary lines, down toward the live
                    // tail — and the chosen pane keeps it otherwise.
                    // Everything else a mouse can do (clicks, drags,
                    // motion) is unmapped; the arm falls through to the
                    // redraw.
                    Some(Event::Mouse(mouse)) => {
                        if let Some(lines) = wheel_delta(mouse.kind) {
                            match modal.as_mut() {
                                Some(kind) if kind.is_logs() => {
                                    if lines > 0 {
                                        kind.scroll_up(lines as usize);
                                    } else {
                                        kind.scroll_down(lines.unsigned_abs());
                                    }
                                }
                                _ => monitor.scroll_chosen(lines),
                            }
                        }
                    }
                    // A resize moves the gate's printable space: a
                    // static note can start walking on a shrink, a
                    // walker go static on a grow — re-derive the
                    // stored deadline from the fresh truth. The redraw
                    // rides below, with every other event. And the
                    // window's own geometry drives the
                    // daemon's: the holder's seat posts the child-sized
                    // truth (window minus chrome) fire-and-forget.
                    Some(Event::Resize(found_cols, found_rows)) => {
                        cols = found_cols;
                        // The holder speaks under its AIMED process's
                        // name — the seat conversation names its
                        // process; the resize still lands on the whole
                        // world.
                        if let Some(token) = seat_token.lock().clone()
                            && let Some(name) = monitor.chosen.clone()
                        {
                            let request = ResizeRequest {
                                process: name,
                                rows: found_rows.saturating_sub(CHROME_ROWS).max(1),
                                cols: found_cols.max(1),
                                token,
                            };
                            let poster = client.clone();
                            tokio::spawn(async move {
                                if let Err(err) =
                                    poster.post_json::<ResizeRequest, ResizeResponse>(
                                        "/resize", &request,
                                    )
                                    .await
                                {
                                    tracing::warn!("the resize did not land: {err}");
                                }
                            });
                        }
                        advance_at = note.as_ref().and_then(|walk| {
                            walk.next_wake(cols.saturating_sub(2) as usize)
                        });
                    }
                    _ => {}
                }
            }
            // Fresh content: a completed log line or fed parser bytes
            // bumped the tee's channel. A burst coalesces into one
            // wake — the sender can never drop (the tee outlives the
            // loop), so the arm's error case never fires.
            _ = redraw.changed() => {}
            // The uptime beat: exactly when a humanized form next
            // changes. The sync refreshes the strip's other facts too
            // (drift repair), then re-arms from the fresh truth.
            _ = beat => {
                monitor.sync().await;
                beat_at = beat_deadline(&monitor.summaries);
            }
            // The carousel's step: one char per
            // [`CAROUSEL_STEP`] while a WIDE note walks; the holds'
            // boundaries — head and tail, the walk's two breaths —
            // fire the walk's start and the restart. The stored
            // deadline is re-derived HERE — nowhere else fires this
            // arm, so unrelated wakeups never restart the cadence.
            _ = advance => {
                if let Some(walk) = &mut note {
                    walk.advance(cols.saturating_sub(2) as usize, tokio::time::Instant::now());
                }
                advance_at = note
                    .as_ref()
                    .and_then(|walk| walk.next_wake(cols.saturating_sub(2) as usize));
            }
            // A control verb settled: the footer note speaks
            // the refusals, the ring keeps the permanent line, and the
            // successes ride the lifecycle stream's own sync (a pin
            // flips the state; an unpin fires the Unpinned event). One
            // exception the strip cannot speak: the idempotent re-pin —
            // same root, same resolved preset — where the daemon has
            // nothing to say and correctly no event fires; the ring
            // line is that keypress's only feedback.
            settled = &mut control => {
                match settled {
                    Ok(Settled::Pinned(reply)) => {
                        for outcome in &reply.pinned {
                            tracing::info!(
                                "{} pinned (preset {})",
                                outcome.name,
                                outcome.preset
                            );
                        }
                    }
                    Ok(Settled::Unpinned(reply)) => {
                        for name in &reply.unpinned {
                            tracing::info!("{name} unpinned");
                        }
                    }
                    Ok(Settled::Restarted(reply)) => {
                        tracing::info!(
                            "{} restarted (attempt {})",
                            reply.name,
                            reply.attempt
                        );
                    }
                    Ok(Settled::BatchRestarted(reply)) => {
                        // The walks speak for themselves (each fires its
                        // own death banners and lifecycle events — the
                        // strips re-sync as the revivals land); the ring
                        // line is the keypress's own receipt.
                        let names = reply
                            .kicked
                            .iter()
                            .map(|name| name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        tracing::info!(
                            "batch restart: {} kicked ({names})",
                            reply.kicked.len()
                        );
                    }
                    Err(err) => {
                        tracing::warn!("the control verb failed: {err}");
                        // LATEST-WINS: the freshest refusal
                        // resets the walk — and the ADVANCE GATE
                        // re-arms only if the new prose overruns the
                        // row (a short refusal stays static, owing no
                        // wake). Arrival needs no gate beyond this:
                        // the settled verb already woke and redraws
                        // the loop.
                        note = Some(Note::new(
                            err.to_string(),
                            tokio::time::Instant::now(),
                        ));
                        advance_at = note.as_ref().and_then(|walk| {
                            walk.next_wake(cols.saturating_sub(2) as usize)
                        });
                    }
                }
                control = Box::pin(std::future::pending());
            }
            event = lifecycle.next() => {
                match event {
                    // A transition landed — decode the JSON payload,
                    // name the state in the diary, and re-sync so the
                    // strip speaks the daemon's current truth.
                    Some(Ok(event)) => {
                        match serde_json::from_str::<crate::wire::LifecycleEvent>(&event.data) {
                            Ok(crate::wire::LifecycleEvent::State { name, state }) => {
                                tracing::debug!("{name} turned {}", status::state_text(state));
                            }
                            // The daemon's truth moved for ONE
                            // process: that process's parser mirrors
                            // it — holder or not — so the pane stays
                            // faithful; the others keep their own
                            // stored geometries (mixed geometries are
                            // representable).
                            Ok(crate::wire::LifecycleEvent::Resized {
                                process,
                                rows,
                                cols,
                            }) => {
                                match (
                                    std::num::NonZeroU16::new(rows),
                                    std::num::NonZeroU16::new(cols),
                                ) {
                                    (Some(rows), Some(cols)) => {
                                        // The daemon's truth, in the
                                        // boot line's own vocabulary —
                                        // the diary names whose
                                        // geometry moved as its parser
                                        // follows it.
                                        tracing::info!(
                                            screen = %format!("{}×{}", rows, cols),
                                            "{process}'s geometry moved — its parser follows"
                                        );
                                        monitor.resize_parser(&process, rows, cols);
                                    }
                                    _ => {
                                        tracing::warn!("a resize event lied: {rows}×{cols}");
                                    }
                                }
                            }
                            // The seat's handovers re-arm through the
                            // shared ritual (hold_resize_seat parks on
                            // the hub for freed and re-claims) — the
                            // loop keeps no duplicate arm here.
                            Ok(_) => {}
                            Err(err) => {
                                tracing::warn!("a lifecycle frame lied about the wire: {err}");
                            }
                        }
                        monitor.sync().await;
                        // A transition re-arms the beat: a spawn makes
                        // the uptime start ticking (the deadline was
                        // None), a death retires it.
                        beat_at = beat_deadline(&monitor.summaries);
                    }
                    // The transport died mid-stream — same retirement,
                    // a different line in the diary.
                    Some(Err(err)) => {
                        tracing::warn!("the lifecycle stream failed: {err}");
                        lifecycle = Box::pin(tokio_stream::pending());
                    }
                    None => {
                        tracing::warn!("stream to /sse/events ended — the daemon shut down");
                        lifecycle = Box::pin(tokio_stream::pending());
                    }
                }
            }
        }
        // While the freeze page is out, the world keeps spinning but
        // the painting pauses — there is no alt screen to paint on.
        if !frozen {
            draw(&mut terminal, &monitor, modal.as_mut(), note.as_ref()).context(tui::IoSnafu {
                action: "draw the panes",
            })?;
        }
    }
    // The farewell rides one last frame — and at DEBUG it doubles as the
    // severity-styling canary: it only reaches the ring under
    // `RUST_LOG=debug`, and it renders dim — through the log modal,
    // whose glass still stands when ctrl-c breaks the loop (the
    // modal is the ring's only render site, so the canary needs the
    // modal up at the farewell; `q` closes its modal first, ctrl-c
    // does not).
    tracing::debug!("the logging window closes");
    draw(&mut terminal, &monitor, modal.as_mut(), note.as_ref()).context(tui::IoSnafu {
        action: "draw the farewell frame",
    })?;
    Ok(())
}

/// Rows one wheel notch travels — the terminal convention of a few
/// lines per tick, not one row per agonizing scroll.
const WHEEL_STEP: isize = 3;

/// The wheel's meaning: up toward older output, down toward newer, and
/// every other mouse gesture (clicks, drags, motion) unmapped. Pure, so
/// the mapping is unit-tested without a terminal.
fn wheel_delta(kind: MouseEventKind) -> Option<isize> {
    match kind {
        MouseEventKind::ScrollUp => Some(WHEEL_STEP),
        MouseEventKind::ScrollDown => Some(-WHEEL_STEP),
        _ => None,
    }
}

/// The severity palette: the role semantics, spoken in ratatui
/// styles — alarms red+bold (`error`), warnings yellow (the transit
/// yellow of a message that is not yet a failure), the common INFO case
/// speaks uncolored, and DEBUG/TRACE recede dim. Roles, not surfaces:
/// a re-theme revises this one function.
fn severity_style(level: Level) -> Style {
    match level {
        Level::ERROR => Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
        Level::WARN => Style::new().fg(Color::Yellow),
        Level::DEBUG | Level::TRACE => Style::new().add_modifier(Modifier::DIM),
        Level::INFO => Style::new(),
    }
}

/// Split `text` into rows of at most `width` display cells, grapheme- and
/// width-aware. THE WRAP IS THE ACCOUNTING: every chunk renders as
/// exactly one row, so the tail-follow math below never predicts what
/// ratatui would do — we own the wrap outright (hard, terminal-style,
/// like every other surface this project renders through, from the CLI's
/// passthrough to the vt100 monitor). Ring text is ANSI-free by
/// construction (the styled-chrome boundary), so cell widths are trustworthy.
pub(super) fn wrap_chunks(text: &str, width: u16) -> Vec<&str> {
    if width == 0 {
        return vec![text];
    }
    let mut chunks = Vec::new();
    let mut rest = text;
    loop {
        let (chunk, _) = rest.unicode_truncate(width as usize);
        if chunk.is_empty() && !rest.is_empty() {
            // A lone grapheme wider than the whole pane: give it its own
            // row and force-advance — the renderer clips the spill.
            let boundary = rest
                .char_indices()
                .nth(1)
                .map(|(index, _)| index)
                .unwrap_or(rest.len());
            chunks.push(&rest[..boundary]);
            rest = &rest[boundary..];
        } else {
            chunks.push(chunk);
            rest = &rest[chunk.len()..];
        }
        if rest.is_empty() {
            return chunks;
        }
    }
}

/// The diary's body: the ring's tail as pre-wrapped rows, newest at the
/// bottom. The view is a contiguous suffix of the ring — older lines
/// drop whole rather than break the story — with one concession: a
/// newest line longer than the glass shows its LAST rows, the way a
/// terminal at the bottom does, so the event being watched is never
/// fully hidden. Wrapping means one log line can occupy several rows;
/// accounting rides [`wrap_chunks`], never a prediction. Shared by the
/// log modal's glass (the render site the old pane
/// retired into).
pub(super) fn tail_rows<'a>(lines: &'a [LogLine], view: usize, width: u16) -> Vec<Line<'a>> {
    if view == 0 {
        return Vec::new();
    }
    let mut rows: Vec<Line<'a>> = Vec::with_capacity(view);
    for line in lines.iter().rev() {
        let mut chunks = wrap_chunks(&line.text, width);
        if rows.len() + chunks.len() > view {
            if rows.is_empty() {
                chunks.drain(..chunks.len() - view);
            } else {
                break;
            }
        }
        let style = severity_style(line.level);
        rows.extend(
            chunks
                .into_iter()
                .rev()
                .map(|chunk| Line::styled(chunk, style)),
        );
    }
    rows.reverse();
    rows
}

/// The diary's FULL wrapped grid at this width: every line wrapped
/// into rows, oldest first, each row wearing its line's severity.
/// The live tail ([`tail_rows`]) is a suffix view of this with
/// terminal concessions (whole lines at the top edge, the watched
/// event's last rows at the bottom); a DETACHED scroll window
/// reads the grid straight — rows cut at the glass edges the way a
/// pager cuts a page. Shared with the log modal's scroll math, whose
/// clamp and pin both count these rows.
pub(super) fn diary_rows<'a>(lines: &'a [LogLine], width: u16) -> Vec<Line<'a>> {
    let mut rows = Vec::new();
    for line in lines {
        let style = severity_style(line.level);
        rows.extend(
            wrap_chunks(&line.text, width)
                .into_iter()
                .map(|chunk| Line::styled(chunk, style)),
        );
    }
    rows
}

/// The window's fixed chrome, in rows: the horde summary takes the
/// topmost row (the world at a glance, above the title), the
/// monitor pane spends a row on each of its borders and the footer
/// takes the bottom row. The old logging pane retired —
/// the ring's only render site is the `d` modal now. The
/// auto-exec'er (`rpc::summon`)
/// subtracts [`CHROME_ROWS`] from ITS terminal height before passing
/// `--default-parser-row` to the daemon, so a same-sized window shows a
/// child's screen border-to-border — no instant scrollback, no clipped
/// tail. The sum is compile-checked against the layout below; change
/// the layout here or the launcher's default geometry lies.
const FOOTER_ROWS: u16 = 1;
pub const CHROME_ROWS: u16 = FOOTER_ROWS + 3; // + horde row + top/bottom rules

/// The footer carousel's cadence: one char per step while a
/// WIDE note walks its window.
const CAROUSEL_STEP: Duration = Duration::from_millis(300);
/// The breath at each end (the user's addendum): the head seat
/// before the walk begins, the tail seat before the walk restarts —
/// the prose sits still long enough to be read at both ends.
const CAROUSEL_HOLD: Duration = Duration::from_millis(1500);

/// The footer note's carousel state: the last refusal's prose,
/// LATEST-WINS — a fresh note resets the walk. A note WIDER than the
/// printable space (width−2) breathes at the head ([`CAROUSEL_HOLD`],
/// so the opening can be read), walks one char per [`CAROUSEL_STEP`]
/// through that window, breathes at the tail once it is fully up,
/// then restarts from the head — where it breathes again — forever
/// (no TTL: the note persists until the next keypress acknowledges
/// it, exactly as the old flag did). A shorter note renders static
/// and owes no wake at all — the ADVANCE GATE: the loop's next-wake
/// computation falls back to the ordinary idle tick, and the carousel
/// neither mutates its state nor forces a redraw (the ordinary tick
/// is NOT lowered for the carousel's sake; a note's ARRIVAL needs no
/// gate either — it rides the refusal event that already wakes and
/// redraws the loop). The wake itself is an ABSOLUTE instant,
/// re-derived only at the mutation moments — arrival, acknowledgement,
/// an advance step, a resize — the `beat_deadline` discipline:
/// wakeups from other arms never restart the countdown, so the walk
/// keeps its cadence under event traffic.
struct Note {
    text: String,
    scroll: usize,
    phase: Phase,
}

/// Which end a hold is parked at — the two breaths behave differently
/// when their wake fires: the head's starts the walk, the tail's
/// restarts it (back at the head, which breathes first).
enum Seat {
    Head,
    Tail,
}

enum Phase {
    /// Walking: the next [`CAROUSEL_STEP`] advances one char.
    Scrolling,
    /// Parked at one end until `until` — the head seat lets the
    /// opening be read before the walk starts, the tail seat lets the
    /// close be read before the walk restarts.
    Holding {
        seat: Seat,
        until: tokio::time::Instant,
    },
}

/// The ADVANCE GATE's predicate: only a note WIDER than the window
/// walks — measured in cells (what the operator sees), not chars.
fn walks(text: &str, window: usize) -> bool {
    text.width() > window
}

impl Note {
    fn new(text: String, now: tokio::time::Instant) -> Self {
        Self {
            text,
            scroll: 0,
            // The cycle opens on the head breath: the prose sits
            // still long enough to be read before the walk begins.
            phase: Phase::Holding {
                seat: Seat::Head,
                until: now + CAROUSEL_HOLD,
            },
        }
    }

    /// One step at a fired wake. The gate holds defensively here too —
    /// the loop never arms the wake for a static note, but a resize
    /// between arming and firing can shrink the world under the walk.
    fn advance(&mut self, window: usize, now: tokio::time::Instant) {
        if !walks(&self.text, window) {
            return;
        }
        match self.phase {
            Phase::Scrolling => {
                self.scroll += 1;
                // The end: the tail from here fits the window — hold
                // it a breath, then the next wake restarts the walk.
                if self.tail_width() <= window {
                    self.phase = Phase::Holding {
                        seat: Seat::Tail,
                        until: now + CAROUSEL_HOLD,
                    };
                }
            }
            Phase::Holding {
                seat: Seat::Head, ..
            } => {
                // The opening has had its breath: the walk begins.
                self.phase = Phase::Scrolling;
            }
            Phase::Holding {
                seat: Seat::Tail, ..
            } => {
                // The close has had its breath: back to the head —
                // which breathes again before the walk resumes.
                self.scroll = 0;
                self.phase = Phase::Holding {
                    seat: Seat::Head,
                    until: now + CAROUSEL_HOLD,
                };
            }
        }
    }

    /// The next wake the carousel owes — `None` when it owes nothing
    /// (note-free or a static-width note): the ADVANCE GATE hands the
    /// loop back to the ordinary idle tick.
    fn next_wake(&self, window: usize) -> Option<tokio::time::Instant> {
        if !walks(&self.text, window) {
            return None;
        }
        match self.phase {
            // The absolute boundary — evaluated at the derivation
            // moment (arrival, an advance step, a resize), stored by
            // the loop so unrelated firings never restart it.
            Phase::Scrolling => Some(tokio::time::Instant::now() + CAROUSEL_STEP),
            Phase::Holding { until, .. } => Some(until),
        }
    }

    /// The window's cells: chars from `scroll` on, clamped to the
    /// printable space — one char of walk per [`CAROUSEL_STEP`].
    fn visible(&self, window: usize) -> String {
        let rest = self.tail();
        let (chunk, _) = rest.unicode_truncate(window);
        chunk.to_owned()
    }

    /// The chars from `scroll` on.
    fn tail(&self) -> String {
        self.text.chars().skip(self.scroll).collect()
    }

    /// The tail's width in cells.
    fn tail_width(&self) -> usize {
        self.tail().width()
    }
}

/// The keybinding footer: state-adaptive — the law that hints
/// appear only when the verb can work. The always set is `q quit · tab
/// procs · z freeze`, `d logs` riding with it (the diary is
/// one key away in every state); `space presets` joins only when the
/// chosen process has a preset catalog to pick from; `p pin`/`p
/// unpin` names the toggle's CURRENT action (the state-adaptive
/// verb); and `r restart` joins only where the daemon's restart gate
/// would take the call — an `Alive` process bounces, a `Crashed`
/// corpse revives, but an `Idle` process was never summoned and a
/// `Banished` one lost its pin's handle, so either way the verb would
/// 409 (`NotSummoned`). The transitional states (`Summoning`/`Rising`)
/// hide it too — no restart inside a restart. `R batch` joins
/// only when crashed corpses exist somewhere in the world — the verb
/// is GLOBAL, it needs no chosen process — AND the row still holds
/// the whole line with it: the leg yields to the budget (the wheel's
/// precedent, measured — a full footer plus the batch leg overruns
/// narrow rows, and an unadvertised-but-mapped verb still speaks its
/// refusal if pressed). A refused verb still speaks via the footer
/// note); this line merely stops advertising what cannot work.
/// Pure — the draw feeds it the chosen summary, the crash census and
/// the row's width; the unit tests pin every state's exact line.
fn footer_line(summary: Option<&ProcessSummary>, crashed: usize, width: u16) -> String {
    let mut legs = vec!["q quit", "tab procs"];
    if let Some(summary) = summary {
        if !summary.presets.is_empty() {
            legs.push("space presets");
        }
        legs.push(if summary.pinned { "p unpin" } else { "p pin" });
        if matches!(summary.state, State::Alive | State::Crashed(_)) {
            legs.push("r restart");
        }
    }
    let batch_at = legs.len();
    legs.push("d logs");
    legs.push("z freeze");
    // The batch leg rides after the single r's slot (the restart
    // family together) — but only if the row can hold the line it
    // makes. The air each side is part of the honest measure.
    if crashed > 0
        && format!(" {} ", legs.join(" · ")).width() + " · R batch".width() <= width as usize
    {
        legs.insert(batch_at, "R batch");
    }
    format!(" {} ", legs.join(" · "))
}

/// One frame (the layout's geometry): the horde summary
/// speaks the topmost row — `N alive · N crashed · N idle`, the
/// world at a glance, ABOVE the title (the crashed report's
/// home) — then the monitor pane fills everything above the footer:
/// composed `-== <information> ==-` rules, the live-state
/// strip riding the top one and the scroll state the bottom, the
/// chosen process's screen rendered by tui-term between them — and
/// the keybinding footer as the bottom-most row. The old logging
/// pane retired: the ring's only render site is the `d`
/// modal, which floats over this frame when it is up. A refused control verb speaks in the footer's
/// place (the themed error in the footer) until the next
/// keypress acknowledges it — walking its window when the prose is
/// wide (the carousel), static when it fits; an open modal floats last, over
/// everything. The monitor follows its child by construction: the
/// parsers fill from the fan-out tasks, the strip re-syncs on
/// lifecycle events and the humanize-boundary beat, and every wake
/// paints the pane fresh. The wheel scrolls the pane through the
/// child's history — or, while the diary is up, the diary itself
/// (the seat's law) — the bottom rule naming the position (`live
/// tail` / `history ↑ N`); `q` quits, `z` freezes, Tab toggles the
/// process dropdown, `space` the preset picker, `d` the log modal,
/// `p` pins and unpins (the state-adaptive verb), `r` restarts. The
/// footer itself is state-adaptive: the keybinding hints
/// appear only where the verb can work, per [`footer_line`]. The
/// modal rides the mutable seat: the scroll math settles inside
/// the render, the one site that always runs.
fn draw(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    monitor: &Monitor,
    mut modal: Option<&mut Kind>,
    note: Option<&Note>,
) -> std::io::Result<()> {
    terminal
        .draw(|frame| {
            let area = frame.area();
            let [horde_area, monitor_area, footer_area] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Min(0),
                Constraint::Length(FOOTER_ROWS),
            ])
            .areas(area);

            // The horde summary: one borderless line at the
            // very top — ABOVE the title rule — the whole world at a
            // glance: `N alive · N crashed · N idle`, the buckets
            // wearing green/red/dim, only the non-empty ones spending
            // cells. The crashed report lives HERE; the strip below
            // stays bare. Pre-truncated through the rule's own cut.
            // The pane below and every scroll needle shrink by
            // exactly this row — [`CHROME_ROWS`] carries it.
            let horde = Line::from(truncate_spans(&monitor.horde_spans(), horde_area.width));
            frame.render_widget(Paragraph::new(horde), horde_area);

            // The monitor pane: composed rules — the live-state
            // strip rides the top rule, the scroll state the bottom
            // (the rule grammar): caps and `=` fill dim, the information keeping its
            // own styles, no side junk — which the freeze (17)
            // hardcopies verbatim. No `Block`: the body is the span
            // between the two rule rows, drawn by hand.
            let top = top_border(Some(&monitor.info_spans()), monitor_area.width);
            frame.render_widget(Paragraph::new(top), monitor_area);
            let body = Rect {
                x: monitor_area.x,
                y: monitor_area.y + 1,
                width: monitor_area.width,
                height: monitor_area.height.saturating_sub(2),
            };
            if let Some(parser) = monitor.chosen_screen() {
                let guard = parser.lock();
                // The scroll state reads under THIS lock — the ruling:
                // the bottom rule names exactly the window the body
                // renders, one consistent snapshot.
                let bottom = bottom_border(guard.screen().scrollback(), monitor_area.width);
                let pane = PaneScreen::new(guard.screen(), body.height, body.width);
                frame.render_widget(PseudoTerminal::new(&pane), body);
                frame.render_widget(
                    Paragraph::new(bottom),
                    Rect {
                        y: monitor_area.y + monitor_area.height.saturating_sub(1),
                        height: 1,
                        ..monitor_area
                    },
                );
            } else {
                let bottom = bottom_border(0, monitor_area.width);
                frame.render_widget(
                    Paragraph::new(bottom),
                    Rect {
                        y: monitor_area.y + monitor_area.height.saturating_sub(1),
                        height: 1,
                        ..monitor_area
                    },
                );
            }

            // The footer: the window's mapped controls, one row — or
            // the last refusal's line, red (a 409's prose has no
            // manners). The note is a carousel: a WIDE
            // prose walks its printable window (the loop advances it
            // on the stored deadline; this render only reads the
            // current seat), a short one sits static. Controls return
            // on the next keypress.
            let footer = match note {
                Some(note) => {
                    let text = note.visible(footer_area.width.saturating_sub(2) as usize);
                    Line::styled(text, Style::new().fg(Color::Red))
                }
                None => Line::from(footer_line(
                    monitor.chosen_summary(),
                    monitor.crashed_count(),
                    footer_area.width,
                )),
            };
            frame.render_widget(Paragraph::new(footer), footer_area);

            // The modal floats LAST, over everything (a centered
            // modal list overlay) — the loop's own arms keep the world
            // spinning underneath it. The dropdown repaints its rows
            // from the synced summaries every frame — the live
            // chooser; the picker and diary paint from their owned
            // truths.
            if let Some(kind) = modal.as_mut() {
                kind.render(frame, area, &monitor.summaries, monitor.glyphs);
            }
        })
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use crossterm::event::MouseButton;
    use crossterm::event::MouseEventKind;
    use ratatui::style::Color;
    use ratatui::style::Modifier;
    use ratatui::style::Style;

    use unicode_truncate::UnicodeTruncateStr;
    use unicode_width::UnicodeWidthStr;

    use super::CAROUSEL_HOLD;
    use super::Note;
    use super::Phase;
    use super::Seat;
    use super::WHEEL_STEP;
    use super::footer_line;
    use super::parse_capacity;
    use super::pick;
    use super::severity_style;
    use super::tail_rows;
    use super::walks;
    use super::wheel_delta;
    use super::wrap_chunks;
    use crate::entity::CrashReason;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::util::logging::DEFAULT_RING_CAPACITY;
    use crate::util::logging::LogLine;
    use crate::wire::ProcessSummary;
    use tracing::Level;

    fn log(text: &str) -> LogLine {
        LogLine {
            level: Level::INFO,
            text: text.to_owned(),
        }
    }

    fn summary(name: &str, state: State) -> ProcessSummary {
        ProcessSummary {
            name: ProcessName::new(name),
            state,
            geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            pid: None,
            uptime_ms: None,
            restarts: 0,
            last_death: None,
            pinned: false,
            active_preset: None,
            default_pin_preset: PresetName::new("default"),
            default_dep_preset: PresetName::new("default"),
            presets: vec![PresetName::new("default")],
            depends_on: Vec::new(),
            cwd: None,
        }
    }

    #[test]
    fn the_footer_without_a_chosen_process_speaks_only_the_always_set() {
        assert_eq!(
            footer_line(None, 0, 80),
            " q quit · tab procs · d logs · z freeze ",
        );
    }

    #[test]
    fn the_footer_names_the_toggle_action_and_offers_the_restart_when_it_can_work() {
        let mut alive = summary("api", State::Alive);
        assert_eq!(
            footer_line(Some(&alive), 0, 80),
            " q quit · tab procs · space presets · p pin · r restart · d logs · z freeze ",
        );
        alive.pinned = true;
        assert_eq!(
            footer_line(Some(&alive), 0, 80),
            " q quit · tab procs · space presets · p unpin · r restart · d logs · z freeze ",
        );
    }

    #[test]
    fn the_footer_hides_the_restart_where_the_daemon_would_refuse_it() {
        for state in [
            State::Idle,
            State::Summoning,
            State::Rising,
            State::Banished,
        ] {
            let quiet = summary("api", state);
            assert_eq!(
                footer_line(Some(&quiet), 0, 80),
                " q quit · tab procs · space presets · p pin · d logs · z freeze ",
                "no restart hint at {state:?} — the verb would 409"
            );
        }
        let corpse = summary("api", State::Crashed(CrashReason::LostDependency));
        assert_eq!(
            footer_line(Some(&corpse), 0, 80),
            " q quit · tab procs · space presets · p pin · r restart · d logs · z freeze ",
            "the corpse revive is the restart's own case"
        );
    }

    /// The batch leg: the crash census advertises the GLOBAL
    /// verb wherever corpses exist — with the chosen process idle
    /// (no restart leg of its own) — and the budget yields it: the
    /// full footer plus the leg overruns 80 columns, so the widest
    /// state drops the leg while a wider row holds it.
    #[test]
    fn the_footer_offers_the_batch_rite_where_crashes_exist_and_the_row_holds_it() {
        let quiet = summary("api", State::Idle);
        assert_eq!(
            footer_line(Some(&quiet), 1, 80),
            " q quit · tab procs · space presets · p pin · R batch · d logs · z freeze ",
            "the global verb rides with an idle chosen process"
        );
        assert_eq!(
            footer_line(Some(&quiet), 0, 80),
            " q quit · tab procs · space presets · p pin · d logs · z freeze ",
            "no census, no batch leg"
        );

        // The budget law: the full footer (presets + unpin + restart)
        // plus the leg is 91 cells — over the 80-col row, the leg
        // stays home; a 100-col row holds it, right after the single
        // r's slot.
        let mut alive = summary("api", State::Alive);
        alive.pinned = true;
        assert_eq!(
            footer_line(Some(&alive), 1, 80),
            " q quit · tab procs · space presets · p unpin · r restart · d logs · z freeze ",
            "the leg yields to the budget (the wheel's precedent)"
        );
        assert_eq!(
            footer_line(Some(&alive), 1, 100),
            " q quit · tab procs · space presets · p unpin · r restart · R batch · d logs · z freeze ",
            "the wider row holds the leg"
        );

        // A bare catalog (no presets) frees the cells: the leg fits at
        // 80 again.
        let mut bare = summary("api", State::Idle);
        bare.presets.clear();
        assert_eq!(
            footer_line(Some(&bare), 2, 80),
            " q quit · tab procs · p pin · R batch · d logs · z freeze ",
            "the bare footer holds the leg at 80"
        );
    }

    #[test]
    fn the_footer_hides_the_picker_hint_when_the_catalog_is_empty() {
        let mut bare = summary("api", State::Idle);
        bare.presets.clear();
        assert_eq!(
            footer_line(Some(&bare), 0, 80),
            " q quit · tab procs · p pin · d logs · z freeze "
        );
    }

    #[test]
    fn a_short_line_is_one_row() {
        assert_eq!(wrap_chunks("hello", 78), vec!["hello"]);
        assert_eq!(
            wrap_chunks("", 78),
            vec![""],
            "an empty line still renders one row"
        );
    }

    #[test]
    fn a_long_line_splits_at_the_cell_width_without_loss() {
        let text = "x".repeat(200);
        let chunks = wrap_chunks(&text, 78);
        assert_eq!(chunks.len(), 3, "78 + 78 + 44");
        assert_eq!(chunks[0].len(), 78);
        assert_eq!(chunks[1].len(), 78);
        assert_eq!(chunks[2].len(), 44);
        assert_eq!(chunks.concat(), text, "the wrap loses nothing");
    }

    #[test]
    fn wide_graphemes_count_two_cells_and_never_split() {
        // 你 is two cells wide: a width-3 pane fits one per row.
        assert_eq!(wrap_chunks("你好", 4), vec!["你好"]);
        assert_eq!(wrap_chunks("你好", 3), vec!["你", "好"]);
        // A grapheme wider than the whole pane still advances — one
        // row of its own, never an infinite loop.
        assert_eq!(wrap_chunks("你", 1), vec!["你"]);
    }

    #[test]
    fn the_tail_shows_the_newest_whole_lines_in_order() {
        let lines = vec![log("one"), log("two"), log("three")];
        let rows = tail_rows(&lines, 2, 78);
        let text: Vec<_> = rows.iter().map(|row| row.to_string()).collect();
        assert_eq!(
            text,
            vec!["two", "three"],
            "a contiguous suffix, newest last"
        );
    }

    #[test]
    fn a_line_that_cannot_fit_whole_is_dropped_not_split() {
        // The middle line needs three rows; two are free after the
        // newest — the whole line steps aside (older content would
        // misorder the story), the newest stays.
        let lines = vec![log("old"), log("a b c d e f g h i j"), log("new")];
        let rows = tail_rows(&lines, 3, 6);
        let text: Vec<_> = rows.iter().map(|row| row.to_string()).collect();
        assert_eq!(text, vec!["new"]);
    }

    #[test]
    fn a_newest_line_longer_than_the_pane_shows_its_last_rows() {
        // A terminal at the bottom: the event being watched keeps its
        // tail visible even when it alone overflows the pane.
        let lines = vec![log("0123456789")];
        let rows = tail_rows(&lines, 3, 3);
        let text: Vec<_> = rows.iter().map(|row| row.to_string()).collect();
        assert_eq!(text, vec!["345", "678", "9"]);
    }

    #[test]
    fn the_severity_style_rides_every_wrapped_row() {
        let lines = vec![LogLine {
            level: Level::ERROR,
            text: "loud loud loud loud loud loud".to_owned(),
        }];
        let rows = tail_rows(&lines, 10, 10);
        assert!(rows.len() > 1, "the line wrapped: {:?}", rows.len());
        for row in &rows {
            assert_eq!(row.style, severity_style(Level::ERROR));
        }
    }

    #[test]
    fn an_empty_viewport_renders_nothing() {
        let lines = vec![log("one")];
        assert!(tail_rows(&lines, 0, 78).is_empty());
    }

    #[test]
    fn the_severity_palette_names_its_meanings() {
        // The role semantics in ratatui clothes: alarms loud,
        // warnings the message-yellow, INFO uncolored, the quiet tail
        // dim.
        let error = severity_style(Level::ERROR);
        assert_eq!(error.fg, Some(Color::Red));
        assert!(error.add_modifier.contains(Modifier::BOLD));

        assert_eq!(severity_style(Level::WARN).fg, Some(Color::Yellow));

        assert_eq!(
            severity_style(Level::INFO),
            Style::new(),
            "the common case speaks uncolored"
        );

        for quiet in [Level::DEBUG, Level::TRACE] {
            let style = severity_style(quiet);
            assert_eq!(style.fg, None);
            assert!(style.add_modifier.contains(Modifier::DIM));
        }
    }

    #[test]
    fn the_capacity_layers_stack_flag_over_env_over_config() {
        // The law is the glyphs theme's: flag > env > config > default.
        assert_eq!(pick(Some(7), Some("5"), Some(9)), 7);
        assert_eq!(pick(None, Some("5"), Some(9)), 5);
        assert_eq!(pick(None, None, Some(9)), 9);
        assert_eq!(pick(None, None, None), DEFAULT_RING_CAPACITY);
    }

    #[test]
    fn an_invalid_layer_skips_to_the_next() {
        // One validity rule (1..=ceiling) covers every layer: zero, the
        // ceiling's breach, and unparsable spellings all drop THAT layer.
        assert_eq!(pick(Some(0), Some("5"), Some(9)), 5);
        assert_eq!(pick(Some(2_000_000), Some("5"), Some(9)), 5);
        assert_eq!(pick(Some(7), Some("garbage"), Some(9)), 7);
        assert_eq!(pick(Some(7), Some("0"), Some(9)), 7);
        assert_eq!(pick(None, Some("garbage"), Some(9)), 9);
        assert_eq!(pick(None, None, Some(0)), DEFAULT_RING_CAPACITY);
        assert_eq!(pick(None, Some(" 300 "), None), 300);
    }

    #[test]
    fn the_env_string_parses_with_room_to_breathe() {
        assert_eq!(parse_capacity("42"), Some(42));
        assert_eq!(
            parse_capacity(" 42 "),
            Some(42),
            "surrounding blanks forgiven"
        );
        assert_eq!(parse_capacity("forty-two"), None);
        assert_eq!(parse_capacity("-1"), None, "usize rejects the sign");
    }

    #[test]
    fn the_wheel_means_up_for_older_and_down_for_newer() {
        // Up scrolls INTO the history, down returns toward the live
        // tail, and no other gesture is mapped — clicks, drags, and
        // motion fall through.
        assert_eq!(wheel_delta(MouseEventKind::ScrollUp), Some(WHEEL_STEP));
        assert_eq!(wheel_delta(MouseEventKind::ScrollDown), Some(-WHEEL_STEP));
        assert_eq!(WHEEL_STEP, 3, "a few rows per notch, the terminal way");
        for gesture in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Right),
            MouseEventKind::Drag(MouseButton::Left),
            MouseEventKind::Moved,
            MouseEventKind::ScrollLeft,
            MouseEventKind::ScrollRight,
        ] {
            assert_eq!(wheel_delta(gesture), None, "{gesture:?} is unmapped");
        }
    }

    /// A refusal prose of `chars` one-cell letters — the carousel's
    /// fixture.
    fn prose(chars: usize) -> String {
        "x".repeat(chars)
    }

    #[test]
    fn a_wide_note_breathes_at_both_ends_walks_and_restarts() {
        // 100 cells of prose against a 78-cell window: it walks. The
        // cycle OPENS on the head breath — the seat sits still until
        // the breath's wake, the walk then runs one char per step
        // until the tail fits, the tail breathes, and the restart
        // re-seats the head for its own breath before walking again.
        let now = tokio::time::Instant::now();
        let mut note = Note::new(prose(100), now);
        assert!(walks(&note.text, 78), "100 > 78: the note walks");
        let Phase::Holding {
            seat: Seat::Head,
            until: head_breath,
        } = note.phase
        else {
            panic!("the cycle opens on the head breath");
        };
        assert_eq!(head_breath, now + CAROUSEL_HOLD, "the breath is the HOLD");
        assert_eq!(
            note.next_wake(78),
            Some(head_breath),
            "the wake is the breath's end"
        );

        // The head's wake fires the walk's start (the seat unchanged).
        note.advance(78, head_breath);
        assert!(matches!(note.phase, Phase::Scrolling));
        assert_eq!(note.scroll, 0);
        assert!(
            note.visible(78).width() == 78,
            "the window is always full while walking"
        );

        // The walk: 100 − 78 = 22 chars until the tail fits. Step 21
        // still walks; step 22 reaches the end and holds the tail.
        for _ in 0..21 {
            note.advance(78, head_breath);
            assert!(matches!(note.phase, Phase::Scrolling));
        }
        assert_eq!(note.scroll, 21, "one char per step, nothing else");
        let tail = prose(100);
        let (expect, _) = tail.unicode_truncate(78);
        assert_eq!(note.visible(78), expect, "the seat reads the tail");
        note.advance(78, head_breath);
        let Phase::Holding {
            seat: Seat::Tail,
            until: tail_breath,
        } = note.phase
        else {
            panic!("the tail now fits: hold");
        };
        assert!(
            tail_breath >= head_breath + CAROUSEL_HOLD,
            "the tail breathes the whole HOLD"
        );
        assert_eq!(
            note.next_wake(78),
            Some(tail_breath),
            "the wake is the breath's end"
        );

        // The tail's wake fires the restart — back at the head seat,
        // which breathes again before the walk resumes.
        note.advance(78, tail_breath);
        assert_eq!(note.scroll, 0, "the walk restarts from the head");
        let Phase::Holding {
            seat: Seat::Head,
            until: second_breath,
        } = note.phase
        else {
            panic!("the restart re-seats the head breath");
        };
        assert!(second_breath >= tail_breath + CAROUSEL_HOLD);
        assert_eq!(note.next_wake(78), Some(second_breath));
        note.advance(78, second_breath);
        assert!(matches!(note.phase, Phase::Scrolling), "the walk resumes");
    }

    #[test]
    fn a_static_note_owes_no_wake_and_never_moves() {
        // The ADVANCE GATE's law: a note that fits the printable
        // space is static — no wake owed (the loop keeps the ordinary
        // idle tick), and an advance step (defensively fired, or a
        // resize shrinking the world under it — the gate re-checks)
        // neither moves the seat nor flips the phase. Exactly
        // window-wide fits: only WIDER walks.
        let now = tokio::time::Instant::now();
        let mut note = Note::new(prose(78), now);
        assert!(
            !walks(&note.text, 78),
            "exactly the window's width fits — static"
        );
        assert_eq!(note.next_wake(78), None, "static: no wake owed");
        let seat = note.visible(78);
        note.advance(78, now);
        assert_eq!(note.visible(78), seat, "the seat never moves");
        assert!(
            matches!(
                note.phase,
                Phase::Holding {
                    seat: Seat::Head,
                    ..
                }
            ),
            "the gate holds the phase wherever it stands"
        );

        // The same prose in a narrower window walks — the gate is the
        // geometry's, not the text's. Its first wake is the head
        // breath's end, set at the arrival.
        assert!(walks(&note.text, 77));
        assert_eq!(
            note.next_wake(77),
            Some(now + CAROUSEL_HOLD),
            "a walker's first wake is its opening breath"
        );
    }

    #[test]
    fn the_freshest_refusal_resets_the_walk() {
        // LATEST-WINS: the arrival arm REPLACES a standing note
        // whole — the exact assignment `note = Some(Note::new(..))` —
        // so the freshest refusal speaks from the head (on a fresh
        // breath); the old walk's position never bleeds into the new
        // prose (a constructor that carried a seat across arrivals
        // starves here).
        let now = tokio::time::Instant::now();
        let mut note = Note::new(prose(100), now);
        note.advance(78, now); // the head breath spent
        note.advance(78, now);
        note.advance(78, now);
        assert_eq!(note.scroll, 2);

        // The arrival: the assignment the loop performs on a fresh
        // refusal.
        note = Note::new(prose(90), now);
        assert_eq!(note.scroll, 0, "the walk starts from the head");
        assert!(
            matches!(
                note.phase,
                Phase::Holding {
                    seat: Seat::Head,
                    ..
                }
            ),
            "the fresh prose breathes before walking"
        );
        assert_eq!(note.visible(78).width(), 78, "the new prose fills the row");
        assert_eq!(
            note.next_wake(78),
            Some(now + CAROUSEL_HOLD),
            "the fresh walk's first wake is its breath"
        );
    }
}
