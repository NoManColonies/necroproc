//! The bare windows: the dashboard's halves alone, under the same
//! shell ritual as the full window — raw mode, the alternate screen,
//! the mouse, the splash as the boot's first paint, the shell
//! restored on every exit. NO CHROME: no strip, no horde line, no
//! rules, no page — the widget's body over the whole frame minus one
//! row, and the bare window's OWN footer below it (`─══ q quit ·
//! ↑/↓ scroll ══─` in the tree, `r refresh` for finished tasks and
//! `R revive` for failed processes — the chrome dim, the legs the
//! hint template's — since the hints answer the mouse,
//! every leg a click target, hover-bold riding).
//!
//! TWO KINDS ride this one machinery ([`BareKind`]): the TREE
//! (`necroproc tree`) — the tree half's body alone, the arrows
//! scrolling, click-inert — and the TABLE (`necroproc tabular`) —
//! the table half's body alone (the header + the full catalog, the
//! columns computed over the whole body's width, the surplus ladder
//! and the name-floor law holding — the SAME fn the full window's
//! table half speaks, both faces inheriting), the arrows walking
//! the selection cursor (19's wrap),
//! `enter` opening the row's verb menu, the table's full reactive
//! mouse set alive (the hover's cyan, the click's seat, the
//! right-click's context menu — the body IS the table's geometry).
//!
//! THE RAISE IS REDUCED ([`super::monitor::Monitor::raise_bare`]):
//! the `/processes` and `/tasks` snapshots and the lifecycle stream — no
//! parsers, no output subscriptions, no aim — so a bare client
//! coexists with a running full TUI like every CLI verb. The
//! TABULAR window grows the stats stream (`/sse/stats`) beside the
//! raise — the stat columns need the telemetry (the tree never
//! subscribed); a refusal is a warn and a retirement, the columns
//! speaking `—`. The LOOP keeps the full window's bones (the redraw
//! watcher, the uptime tick, the lifecycle sync, the throb beat, the
//! control verbs' settles) and drops the chrome-only arms: no note
//! carousel (a refresh refusal replaces the hints until the next
//! key), no config gate (a pending change
//! speaks its prose to the ring; another window acknowledges it), no
//! swap sweep, no freeze, no pages. THE KEYS are the widget's own
//! table ([`handle_key`]): `q`/ctrl-c quit, the arrows their kind's
//! verb (scroll or select), `enter` the tabular menu, `r` tree refresh
//! or table restart, `R` the revive, `a`/`d` the config verbs (dispatching on
//! the press, gate-free here) — everything else
//! swallowed (no pages, no `s`, no monitor keys). A modal up rides
//! the SHARED modal remap whole; the mouse rides the shared
//! [`super::mouse::handle_mouse`] whole — its strip arm is
//! structurally inert here (no strip hits recorded), and the table
//! arms come alive only in the tabular window (the tree writes no
//! table geometry).

use std::pin::Pin;

use crossterm::event::Event;
use crossterm::event::EventStream;
use crossterm::event::KeyCode;
use crossterm::event::KeyEvent;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyModifiers;
use futures_core::Stream;
use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Constraint;
use ratatui::layout::Layout;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use snafu::ResultExt;
use tokio_stream::StreamExt;

use crate::entity::State;
use crate::error::client::ClientError;
use crate::error::tui;
use crate::rpc::sse::SseEvent;
use crate::wire::ProcessSummary;

use super::LOG_TARGET;
use super::SeatToken;
use super::dashboard;
use super::dashboard::Membership;
use super::dashboard_beat_deadline;
use super::driver::DashboardDriver;
use super::driver::DashboardWake;
use super::driver::MonitorDriver;
use super::driver::Tab;
use super::ending::Ending;
use super::keys;
use super::keys::Flow;
use super::modal::ConfirmAction;
use super::modal::Kind;
use super::monitor::Monitor;
use super::monitor::Settled;
use super::progress;
use super::session::Session;
use super::theme;
use super::throb_deadline;

mod table;

/// The bare windows' own hint legs — the widget's own table,
/// advertised, plus the global chrome the full footers speak:
/// `q quit · ↑/↓ scroll · R revive` in the tree. THE
/// GATES (the keybind-table law — a hint only where the verb can
/// work): `R revive` joins only when crashed corpses exist somewhere
/// in the world — the batch rite is daemon-wide, it needs no
/// selection, and an unadvertised-but-mapped verb still speaks its
/// refusal if pressed. The verb's whole mapped set is wider (`a`/`d` —
/// the config verbs, the wheel precedent), but the footer names
/// exactly what the window answers.
fn tree_legs(corpses: usize, refresh: bool) -> Vec<(&'static str, &'static str)> {
    let mut legs: Vec<(&'static str, &'static str)> = vec![("q", "quit"), ("↑/↓", "scroll")];
    if refresh {
        legs.push(("r", "refresh"));
    }
    if corpses > 0 {
        legs.push(("R", "revive"));
    }
    legs
}

/// The bare window's kind: the TREE (`necroproc tree`) — the tree
/// half alone, the arrows scrolling, click-inert — or the TABLE
/// (`necroproc tabular`) — the table half alone, the arrows walking
/// the selection, `enter` the row's verb menu, the table's mouse set
/// alive. The one machinery, two faces: the draw, the key table, and
/// the footer's legs differ; the loop, the raise's bones, and the
/// modal law are shared whole.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BareKind {
    Tree,
    Table,
}

/// The tabular footer's legs — the keybind-table law, the same
/// gates the full window's table half speaks (minus the focus gate:
/// the bare table always owns the arrows): `q quit` always;
/// `↑/↓ select` over a catalog to walk (an empty table has no cursor
/// to move); `enter menu` riding the CURSOR's existence — no
/// selection, the key is unmapped, like every gated verb; THE ROW'S
/// QUICK VERBS behind the nav set, the monitor rule's own face —
/// `space presets` over a seated row whose catalog holds TWO OR MORE
/// presets (the count is the gate — a chooser of one has nothing to
/// choose), `p
/// pin`/`p unpin` by the bit, `r restart` uniform over the daemon's
/// restart gate (the at-rest states hiding the leg, the label
/// uniform per the rule-slot law); `R revive` over corpses (the
/// batch rite is daemon-wide — no row-scoped revive repeats it).
/// The legs speak the hint template — the
/// compose (the hover's bold) and the targets' recording live at
/// the footer's render. Pure, unit-tested.
fn tabular_legs(
    catalog: usize,
    selected: Option<&ProcessSummary>,
    corpses: usize,
) -> Vec<(&'static str, &'static str)> {
    let mut legs: Vec<(&'static str, &'static str)> = vec![("q", "quit")];
    if catalog > 0 {
        legs.push(("↑/↓", "select"));
    }
    if selected.is_some() {
        legs.push(("enter", "menu"));
    }
    if let Some(summary) = selected {
        if summary.presets.len() >= 2 {
            legs.push(("space", "presets"));
        }
        legs.push(("p", if summary.pinned { "unpin" } else { "pin" }));
        if matches!(
            summary.state,
            State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed
        ) {
            legs.push(("r", "restart"));
        }
    }
    if corpses > 0 {
        legs.push(("R", "revive"));
    }
    legs
}

/// The bare window proper: the full window's select with the
/// chrome-only arms gone. The terminal arrives from the boot stage —
/// the splash's own glass, its diff memory holding the splash's last
/// frame (a fresh Terminal would diff against an empty buffer and
/// let the banner ghost). No resize seat: the bare window claims
/// nothing — the seat exists for an aimed process's window, and a
/// bare window aims at nothing. No goodbye: no bare key speaks to
/// the shutdown wire, so the ending is always quiet. The KIND picks
/// the face (the tree or the tabular table); the STATS stream rides
/// in from the boot — the tabular window's telemetry, the tree's a
/// born-retired pending future (the stat columns' one difference).
/// The bare window's own facts, bundled: the kind's face, the stats
/// stream riding in from the boot (the tabular's telemetry, the
/// tree's born-retired stand-in), and the version fact the mismatch
/// dialog reads. One bundle instead of three drifting parameters —
/// the re-raise rebuilds it whole.
pub(super) struct BareFacts {
    pub(super) kind: BareKind,
    pub(super) stats: Pin<Box<dyn Stream<Item = Result<SseEvent, ClientError>> + Send>>,
    pub(super) daemon_version: Option<String>,
}

pub(super) async fn bare_window(
    redraw: tokio::sync::watch::Receiver<u64>,
    mut terminal: Terminal<CrosstermBackend<std::io::Stdout>>,
    mut monitor: Monitor,
    seat_token: SeatToken,
    facts: BareFacts,
) -> Result<Ending, tui::Error> {
    let mut events = EventStream::new();
    // The lifecycle stream as a trait object so it can retire into a
    // pending future once it ends — the full window's own discipline.
    let mut lifecycle: Pin<Box<dyn Stream<Item = Result<SseEvent, ClientError>> + Send>> = Box::pin(
        monitor
            .lifecycle
            .take()
            .expect("the bare raise carries its lifecycle stream"),
    );
    // THE DASHBOARD DRIVER: the stats stream rides in from the boot —
    // LIVE in the tabular window (the stat columns' telemetry), born
    // retired in the tree (a pending future stands in, so the
    // Frame/Ended arms cannot fire and the beat and throb arms are
    // the driver's whole voice). The driver's TABLE GEOMETRY LAW
    // follows the kind: the tabular body's hit-test reads the
    // header-only bare law. THE MONITOR DRIVER exists only to ride
    // the shared dispatch signatures — the bare window never polls
    // it (no pane, no ring wake of its own; `redraw` below is the
    // loop's watcher).
    let kind = facts.kind;
    // THE DRIVERS RAISE SILENT ON THE REGISTRY: the bare window has
    // no horde line — no background bucket to feed — so its throb
    // derives from the stage law alone (the zero background; the
    // operations feed is the full window's loop-level arm).
    let mut dashboard_driver = DashboardDriver::new(facts.stats, &monitor.summaries, 0, Vec::new());
    dashboard_driver.table_bare = kind == BareKind::Table;
    let mut monitor_driver = MonitorDriver::new(redraw, &monitor.summaries, 0);
    let mut state = Session::new(seat_token, Tab::Dashboard);
    // THE VERSION DIALOG: the boot-time mismatch owns the bare
    // window's first sight — the same glass the full window speaks
    // (one machinery, one law: a stale daemon's face cannot depend on
    // which face you opened). The version rides in from the boot (the
    // bare window holds no RPC client; the raised client's `/health`
    // answer is the fact). `restart` issues the shutdown and the boot
    // re-runs above the loop; `cancel` ignores the warning.
    let verdict =
        crate::rpc::version_verdict(env!("CARGO_PKG_VERSION"), facts.daemon_version.as_deref());
    if !matches!(verdict, crate::rpc::VersionVerdict::Matched) {
        state.modal = Some(Kind::version_mismatch(&verdict));
    }

    // The first frame rides the setup: a quiet world — an empty
    // catalog — has no wake coming to paint it.
    draw_bare(
        &mut terminal,
        &mut monitor,
        &mut dashboard_driver,
        &mut state,
        kind,
    )
    .context(tui::IoSnafu {
        action: "draw the first frame",
    })?;

    let outcome = 'window: loop {
        tokio::select! {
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
                    None => break 'window Ending::Goodbye(None),
                    Some(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                        match handle_key(
                            key,
                            kind,
                            &mut state,
                            &mut monitor,
                            &mut monitor_driver,
                            &mut dashboard_driver,
                        ) {
                            Flow::Continue => {}
                            Flow::Quit => break 'window Ending::Goodbye(None),
                            // No bare key freezes — the tree has no
                            // pane to hardcopy, no `z`, and no hint
                            // site records one. The arm is honest
                            // empty; the match is exhaustive.
                            Flow::Freeze(_) => {}
                            Flow::Control(call) => {
                                state.control = call;
                                state.control_quiet = false;
                            }
                            // THE GOODBYE'S WIRE, BARE: a plain
                            // control — NO PAGE rides it (the bare
                            // windows take none; the version dialog's
                            // restart is the only route here, its
                            // mark already set).
                            Flow::Shutdown(call) => {
                                state.control = call;
                                state.control_quiet = false;
                            }
                            Flow::Quiet(call) => {
                                state.control = call;
                                state.control_quiet = true;
                            }
                        }
                    }
                    Some(Event::Mouse(mouse)) => {
                        // THE SHARED MOUSE, whole: the choosers' hover
                        // and clicks, the hints' hover and clicks, the
                        // outside dismiss, the wheel — and the strip
                        // and table arms structurally inert (the bare
                        // render records no strip hits and writes no
                        // table geometry). A hint click synthesizes
                        // only keys the bare footer and the glasses
                        // advertise (`q`, the arrows, `D`, `esc`) —
                        // the freeze cannot arrive.
                        match super::mouse::handle_mouse(
                            mouse,
                            &mut state,
                            &mut monitor,
                            &mut monitor_driver,
                            &mut dashboard_driver,
                        ) {
                            Flow::Continue => {}
                            Flow::Quit => break 'window Ending::Goodbye(None),
                            Flow::Freeze(_) => {}
                            Flow::Control(call) => {
                                state.control = call;
                                state.control_quiet = false;
                            }
                            // THE GOODBYE'S WIRE, BARE: the mouse's
                            // twin of the key arm — plain control,
                            // no page.
                            Flow::Shutdown(call) => {
                                state.control = call;
                                state.control_quiet = false;
                            }
                            Flow::Quiet(call) => {
                                state.control = call;
                                state.control_quiet = true;
                            }
                        }
                    }
                    // A resize moves the glass: the session's width
                    // follows. Nothing else answers it — the bare
                    // window holds no seat (no geometry to post), no
                    // swap (nothing to sweep), no note (nothing to
                    // re-derive). The redraw rides the loop's tail,
                    // with every other event.
                    Some(Event::Resize(found_cols, _)) => {
                        state.cols = found_cols;
                    }
                    _ => {}
                }
            }
            // A refresh refusal stays in the tree footer until the next key.
            settled = &mut state.control => {
                match settled {
                    Ok(Settled::TasksRefreshed) => monitor.sync_tasks().await,
                    Ok(Settled::Unpinned(reply)) => {
                        for name in &reply.unpinned {
                            tracing::info!(target: LOG_TARGET, "{name} unpinned");
                        }
                    }
                    // The streamed walk detached at `validated`: the
                    // pump owns the story from here — the stages as
                    // ring lines, the tree rows throbbing the truth.
                    // The bare window is quiet ALWAYS (the tree IS
                    // the progress view): no dialog ever rises.
                    Ok(Settled::Streaming(_)) => {}
                    Ok(Settled::StreamConcluded) => {}
                    Ok(Settled::StreamFailed(reason)) => {
                        tracing::warn!(target: LOG_TARGET, "{reason}");
                    }
                    Ok(Settled::SealChanged(_)) => {}
                    Ok(Settled::ConfigApplied(reply)) => {
                        tracing::info!(
                            target: LOG_TARGET,
                            "config applied (digest {}) — {} released, {} restarted, {} added",
                            reply.digest,
                            reply.diff.released.len(),
                            reply.diff.restarted.len(),
                            reply.diff.added.len()
                        );
                    }
                    Ok(Settled::ConfigDiscarded(_)) => {
                        tracing::info!(
                            target: LOG_TARGET,
                            "config discarded — the daemon keeps the old config"
                        );
                    }
                    Ok(Settled::ConfigRefused(err)) => {
                        tracing::warn!(target: LOG_TARGET, "the config verb refused: {err}");
                    }
                    Ok(Settled::ConfigRescanned(reply)) => {
                        // Dead route in practice — the bare windows
                        // never map `c` (they keep no notes and never
                        // gate; the stroke would be fire-and-log,
                        // invisible) — but the ring keeps the receipt
                        // should that ever change. The pending/error
                        // faces ride the `ConfigChanged` SSE's own
                        // line above.
                        if matches!(reply.pending, crate::wire::PendingConfig::None) {
                            tracing::info!(target: LOG_TARGET, "config ok — nothing pending");
                        }
                    }
                    // Dead route like `c` — the bare windows never map
                    // `g` (no dialog over the bare footer; the fetch
                    // would be fire-and-log, invisible).
                    Ok(Settled::Categories(_)) => {}
                    // The goodbye has no bare key — the settle's only
                    // route is the version dialog's restart mark, and
                    // THAT ending returns with the glass home for the
                    // re-raise above the loop.
                    Ok(Settled::Shutdown(_)) if state.restarting => {
                        return Ok(Ending::Restart(terminal))
                    }
                    Ok(Settled::Shutdown(_)) => {}
                    Err(err) => {
                        if kind == BareKind::Tree && let ClientError::Api { route, message, .. } = &err
                            && route == "/tasks/refresh" {
                            state.note = Some(super::note::Note::new(message.clone(), tokio::time::Instant::now()));
                        }
                        tracing::warn!(target: LOG_TARGET, "the control verb failed: {err}");
                    }
                }
                state.control = Box::pin(std::future::pending());
                state.control_quiet = false;
            }
            event = lifecycle.next() => {
                match event {
                    Some(Ok(event)) => {
                        match serde_json::from_str::<crate::wire::LifecycleEvent>(&event.data) {
                            Ok(crate::wire::LifecycleEvent::State { name, state }) => {
                                tracing::debug!(target: LOG_TARGET, "{name} turned {}",
                                    crate::cli::status::state_text(state));
                            }
                            // A pending change now exists: the prose
                            // speaks to the RING — the bare window
                            // keeps no gate and no note; the operator's
                            // full window (or the CLI) acknowledges it.
                            Ok(crate::wire::LifecycleEvent::ConfigChanged {
                                digest,
                                kind,
                                message,
                            }) => {
                                let prose = Monitor::config_note_prose(
                                    kind,
                                    &digest,
                                    message.as_deref(),
                                );
                                tracing::info!(target: LOG_TARGET, "{prose}");
                            }
                            // THE APPLY LANDED (ours or a rival's): the
                            // diff moves the world — released rows
                            // leave, added rows warm — and the tree
                            // re-renders from the synced truth.
                            Ok(crate::wire::LifecycleEvent::ConfigApplied { diff }) => {
                                let facts: Vec<String> = [
                                    (diff.released.len(), "released"),
                                    (diff.restarted.len(), "restarted"),
                                    (diff.added.len(), "added"),
                                ]
                                .iter()
                                .filter(|(count, _)| *count > 0)
                                .map(|(count, what)| format!("{count} {what}"))
                                .collect();
                                let prose = if facts.is_empty() {
                                    String::from("config applied — nothing changed")
                                } else {
                                    format!("config applied — {}", facts.join(", "))
                                };
                                tracing::info!(target: LOG_TARGET, "{prose}");
                                monitor.refresh_world(&diff).await;
                            }
                            // THE RIVAL'S DISCARD: the receipt's ring
                            // line; the daemon keeps the old config.
                            Ok(crate::wire::LifecycleEvent::ConfigDiscarded { digest }) => {
                                tracing::info!(
                                    target: LOG_TARGET,
                                    "config discarded ({digest}) — the daemon keeps the old config"
                                );
                            }
                            // The rest is the aimed window's business:
                            // geometry moves follow PARSERS and the
                            // bare window has none; the seat handovers
                            // re-arm through the shared claim ritual —
                            // which the bare window never joined.
                            Ok(_) => {}
                            Err(err) => {
                                tracing::warn!(target: LOG_TARGET, "a lifecycle frame lied about the wire: {err}");
                            }
                        }
                        monitor.sync().await;
                        // A transition re-arms the driver's beat AND
                        // throb: a spawn starts the world ticking, a
                        // walk holding the stage arms the tree rows'
                        // pulse, a settle disarming it.
                        dashboard_driver.beat_at = dashboard_beat_deadline(&monitor.summaries);
                        dashboard_driver.throb_at = throb_deadline(&monitor.summaries, 0);
                    }
                    Some(Err(err)) => {
                        tracing::warn!(target: LOG_TARGET, "the lifecycle stream failed: {err}");
                        lifecycle = Box::pin(tokio_stream::pending());
                    }
                    None => {
                        tracing::warn!(target: LOG_TARGET, "stream to /sse/events ended — the daemon shut down");
                        lifecycle = Box::pin(tokio_stream::pending());
                    }
                }
            }
            // THE DRIVER ARM: beat and throb, and — the tabular
            // window only — the stats stream's frames, joined by
            // name into the stat columns. The tree's stream is born
            // retired: its Frame and Ended arms cannot fire. The
            // beat syncs the summaries (drift repair) and re-arms;
            // the throb advances the world's tick — the tree rows'
            // pulse — and re-arms only while the stage holds
            // in-flight work.
            wake = dashboard_driver.wait() => match wake {
                DashboardWake::Frame(frame) => {
                    dashboard_driver.latest = frame;
                }
                DashboardWake::Beat => {
                    monitor.sync().await;
                    dashboard_driver.beat_at = dashboard_beat_deadline(&monitor.summaries);
                }
                DashboardWake::Throb => {
                    dashboard_driver.throb_tick += 1;
                    dashboard_driver.throb_at = throb_deadline(&monitor.summaries, 0);
                }
                // A dark daemon ends the stream: the arm retires —
                // the last frame stays on the glass, the columns
                // quiet without ending the window (the lifecycle
                // stream's own discipline; the full window's same
                // arm).
                DashboardWake::Ended => dashboard_driver.retire(),
                // The ripple's and the leaver's frame beats: the bare
                // draw derives the deadlines at its tail every pass —
                // the arms hold nothing (no freeze here to quiet).
                DashboardWake::Ripple | DashboardWake::Leaver => {}
            }
        }
        draw_bare(
            &mut terminal,
            &mut monitor,
            &mut dashboard_driver,
            &mut state,
            kind,
        )
        .context(tui::IoSnafu {
            action: "draw the bare window",
        })?;
    };
    // THE RESTART'S GLASS IS GONE: the ending carries the terminal
    // home for the re-raise — no farewell frame. Every other ending
    // keeps the glass, and the farewell rides one last frame — the
    // DEBUG canary, as ever: it only reaches the ring under
    // `RUST_LOG=debug`, through the log modal (the ring's only render
    // site).
    if matches!(outcome, Ending::Restart(_)) {
        return Ok(outcome);
    }
    tracing::debug!(target: LOG_TARGET, "the logging window closes");
    draw_bare(
        &mut terminal,
        &mut monitor,
        &mut dashboard_driver,
        &mut state,
        kind,
    )
    .context(tui::IoSnafu {
        action: "draw the farewell frame",
    })?;
    Ok(outcome)
}

/// The bare key table — the widget's own, checked BEFORE the full
/// dispatch: `q`/ctrl-c quit; the arrows their KIND'S verb (the tree
/// scrolls one row per press, saturating — the render clamps the
/// top; the table walks the selection cursor, 19's wrap — the render
/// settles the seat); `enter` the tabular row's verb menu (the
/// tree's Enter is unmapped — the tree is click-inert and owes
/// nothing to the key); `D` the diary; `R` the revive, `a`/`d` the
/// config verbs (dispatching on the press — NO confirm glass, the
/// batch rite dispatches QUIETLY — the bare window IS
/// the progress view). EVERYTHING ELSE SWALLOWED: no pages (the bare
/// window has one view), no `s` (the goodbye stays with the full
/// window), no monitor keys (no pane). A MODAL UP rides the shared
/// remap whole — [`keys::handle_key`]'s modal arm is the modal's own
/// law (its first act, the ctrl-c reflex, is this table's own; its
/// gate check reads the bare window's never-set gate; its note clear
/// is a no-op — the bare window keeps no notes).
pub(super) fn handle_key(
    key: KeyEvent,
    kind: BareKind,
    state: &mut Session,
    monitor: &mut Monitor,
    monitor_driver: &mut MonitorDriver,
    dashboard_driver: &mut DashboardDriver,
) -> Flow {
    // Ctrl-c stays the reflex exit everywhere — raw mode swallows the
    // terminal's own SIGINT, and a modal up is no reason to trap a
    // panicking operator.
    if matches!(
        key.code,
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL)
    ) {
        return Flow::Quit;
    }
    if state.modal.is_some() {
        return keys::handle_key(key, state, monitor, monitor_driver, dashboard_driver);
    }
    state.note = None;
    match key.code {
        KeyCode::Char('q') => Flow::Quit,
        KeyCode::Up => {
            match kind {
                BareKind::Tree => {
                    dashboard_driver.tree_scroll =
                        keys::step_scroll(dashboard_driver.tree_scroll, -1);
                }
                BareKind::Table => {
                    dashboard_driver.move_selection(monitor.summaries.len(), -1);
                }
            }
            Flow::Continue
        }
        KeyCode::Down => {
            match kind {
                BareKind::Tree => {
                    dashboard_driver.tree_scroll =
                        keys::step_scroll(dashboard_driver.tree_scroll, 1);
                }
                BareKind::Table => {
                    dashboard_driver.move_selection(monitor.summaries.len(), 1);
                }
            }
            Flow::Continue
        }
        // THE VERB MENU: enter on the selected row opens the
        // state-appropriate glass (the modal then owns the keys; Esc
        // closes, Enter dispatches). The glass SEATS at the selected
        // row — the bare geometry's own arithmetic: the header above
        // the glass, no rule (the full window's `+ 2` speaks its top
        // rule; this body has none). No selection — the key is
        // unmapped, like every gated verb.
        KeyCode::Enter if kind == BareKind::Table => {
            if let Some(selected) = dashboard_driver.table_selected
                && let Some(summary) = monitor.summaries.get(selected)
            {
                // THE KEYS ANSWER THE CURSOR: the settle first.
                dashboard_driver.settle_selection(monitor.summaries.len());
                let strip = selected.saturating_sub(dashboard_driver.table_scroll) as u16;
                let anchor = crate::tui::modal::Anchor {
                    row: dashboard_driver.table_area.y + 1 + strip,
                    band: dashboard_driver.table_area,
                };
                state.modal = Some(Kind::menu(summary, anchor));
            }
            Flow::Continue
        }
        // THE PRESETS CHOOSER, bare: `space` — the same chooser the
        // monitor's pane and the dashboard's row raise, built from the
        // WALKED row's own facts and bound to its name, the glass
        // SEATED on the row (the bare geometry's own arithmetic: the
        // header above the glass, no rule). Every state welcome; the
        // dispatch's tab split rides the Dashboard arm here — the
        // bare window IS a Dashboard face, already quiet.
        KeyCode::Char(' ') if kind == BareKind::Table => {
            if let Some(selected) = dashboard_driver.table_selected
                && let Some(summary) = monitor.summaries.get(selected)
            {
                // THE KEYS ANSWER THE CURSOR: the settle first.
                dashboard_driver.settle_selection(monitor.summaries.len());
                let strip = selected.saturating_sub(dashboard_driver.table_scroll) as u16;
                let anchor = crate::tui::modal::Anchor {
                    row: dashboard_driver.table_area.y + 1 + strip,
                    band: dashboard_driver.table_area,
                };
                if let Some(kind) = Kind::presets(
                    &summary.presets,
                    summary.active_preset.as_ref(),
                    &summary.name,
                    Some(anchor),
                ) {
                    state.modal = Some(kind);
                }
            }
            Flow::Continue
        }
        // THE ROW'S QUICK VERBS, bare: the same `p`/`r` pair the
        // dashboard's table half speaks — the selection the gate,
        // the pin bit naming the toggle's question (every state
        // welcome), the restart gate (`Alive`/`Degraded`/`Crashed`/
        // `DepsFailed`) hiding the key from the at-rest states. The
        // dispatch's tab split rides the Dashboard arm here — the
        // bare window IS a Dashboard face, already quiet.
        KeyCode::Char('p') if kind == BareKind::Table => {
            if let Some(summary) = dashboard_driver
                .table_selected
                .and_then(|selected| monitor.summaries.get(selected))
            {
                let name = summary.name.clone();
                state.modal = Some(if summary.pinned {
                    Kind::confirm(&format!("unpin \"{name}\"?"), ConfirmAction::Unpin(name))
                } else {
                    Kind::confirm(&format!("pin \"{name}\"?"), ConfirmAction::Pin(name))
                });
            }
            Flow::Continue
        }
        KeyCode::Char('r') if kind == BareKind::Tree => Flow::Control(monitor.refresh_tasks()),
        KeyCode::Char('r') if kind == BareKind::Table => {
            if let Some(summary) = dashboard_driver
                .table_selected
                .and_then(|selected| monitor.summaries.get(selected))
                && matches!(
                    summary.state,
                    State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed
                )
            {
                let name = summary.name.clone();
                state.modal = Some(Kind::confirm(
                    &format!("restart \"{name}\"?"),
                    ConfirmAction::Restart(name),
                ));
            }
            Flow::Continue
        }
        KeyCode::Char('R') => {
            state.modal = Some(Kind::confirm(
                "revive every crashed process?",
                ConfirmAction::Revive,
            ));
            Flow::Continue
        }
        KeyCode::Char('a') => {
            keys::config_flow(false, monitor.apply_config(), Settled::ConfigApplied)
        }
        KeyCode::Char('d') => {
            keys::config_flow(false, monitor.discard_config(), Settled::ConfigDiscarded)
        }
        _ => Flow::Continue,
    }
}

/// One bare frame: the wash, the KIND's body over the whole frame
/// minus ONE row, the bare footer in that row, and the modal — when
/// one stands — floating last over everything. No strip, no horde
/// line, no rules, no titles: the widget's body alone is the window.
/// The tree's screen geometry rides back to the driver — the whole
/// body IS the tree area, so the wheel's under-cursor routing
/// scrolls it from anywhere; the tabular body writes the table's
/// geometry instead (the tree area stays zero — the wheel routes by
/// what the glass actually shows), and the render's own law clamps
/// the cursor and the hover against the fresh catalog.
fn draw_bare<B: Backend>(
    terminal: &mut Terminal<B>,
    monitor: &mut Monitor,
    dashboard: &mut DashboardDriver,
    state: &mut Session,
    kind: BareKind,
) -> Result<(), B::Error> {
    terminal.draw(|frame| {
        let area = frame.area();
        // THE HINTS' TARGETS: cleared and refilled each frame — the
        // strip_hits law (the geometry settles at the render, the one
        // site that always runs).
        state.hint_hits.clear();
        // THE RIPPLE'S SIGHT — the bare paint's own diff at the
        // draw's head, ONE `now` captured here serving sight, wash
        // and beat: a changed state births its row's ripple (the
        // first paint seeding silently), and the flying pile prunes
        // its spent.
        let now = std::time::Instant::now();
        dashboard.ripples.sight(&monitor.summaries, now);
        // THE WASH: the splash's backdrop field, as ever — the chrome
        // speaks fg-only spans over it.
        frame
            .buffer_mut()
            .set_style(area, Style::new().bg(theme::page()));

        let [body_area, footer_area] = bare_layout(area);
        match kind {
            // THE TREE, bare: the body render over the whole frame
            // minus the footer row — the centering law over whatever
            // area it gets, the clamp settling at the render. The
            // rows ride NAMED beside their owners — the wash keyed
            // by owner ([`dashboard::ripple`]).
            BareKind::Tree => {
                dashboard.tree_area = body_area;
                dashboard.arm_tasks(&monitor.task_summaries);
                let (tree, owners): (Vec<_>, Vec<_>) = dashboard::bare_tree_rows_named(
                    &monitor.summaries,
                    &monitor.task_summaries,
                    None,
                    monitor.glyphs,
                    dashboard.throb_tick,
                    None,
                    Membership::Living,
                )
                .into_iter()
                .unzip();
                dashboard::render_tree_body(
                    frame.buffer_mut(),
                    body_area,
                    &tree,
                    &owners,
                    &mut dashboard.tree_scroll,
                    None,
                    &mut dashboard.leavers,
                    &dashboard.ripples,
                    now,
                );
            }
            // THE TABLE, bare: the header + the full catalog over the
            // whole body — the columns computed over the body's own
            // width (the name-floor law holding), the cursor's
            // gutter and the hover's marks riding, the viewport
            // settling at the render (the clamp, then the
            // ensure-visible seat), the ripple's tail wash after the
            // rows.
            BareKind::Table => {
                dashboard.table_area = body_area;
                table::bare_table_body(frame, body_area, monitor, dashboard, now);
            }
        }
        // THE RIPPLE'S BEAT, derived at the draw's tail: the earliest
        // boundary among the flying, `None` once none fly — the beat
        // spins only while ripples fly. THE LEAVER'S BEAT beside it:
        // the earliest backspace boundary among the flying ghosts.
        dashboard.ripple_at = dashboard
            .ripples
            .next_wake(now)
            .map(tokio::time::Instant::from_std);
        dashboard.leaver_at = dashboard
            .leavers
            .next_wake(now)
            .map(tokio::time::Instant::from_std);

        // THE BARE FOOTER: the window's one row of chrome — the
        // wrapped legs, every leg a click target. Under a modal the
        // truth law holds: a toggleable modal keeps its own closing
        // key's leg, a non-toggleable one blanks the row whole.
        let footer = match (state.modal.as_ref().and_then(Kind::toggle_leg), &state.note) {
            (Some(leg), _) => {
                let mut sink = crate::tui::hint::HintSink::new(
                    crate::tui::hint::HintSurface::BareFooter,
                    state.hint_hover,
                    true,
                    &mut state.hint_hits,
                );
                let hover = sink.hovered();
                bare_footer(&[leg], footer_area, hover, &mut sink)
            }
            _ if state.modal.is_some() => Line::from(""),
            (None, Some(note)) => Line::styled(
                note.visible(footer_area.width as usize),
                Style::new().fg(theme::error()),
            ),
            (None, None) => {
                let mut sink = crate::tui::hint::HintSink::new(
                    crate::tui::hint::HintSurface::BareFooter,
                    state.hint_hover,
                    false,
                    &mut state.hint_hits,
                );
                let hover = sink.hovered();
                // THE KIND'S OWN LEGS: the tree's walk set, the
                // table's gated set — each grown by the global
                // chrome (the revive leg over corpses, the diary's
                // leg always) — the keybind-table law: a hint only
                // where the verb can work.
                let legs: Vec<(&'static str, &'static str)> = match kind {
                    BareKind::Tree => tree_legs(
                        monitor.failed_count(),
                        monitor
                            .task_summaries
                            .iter()
                            .any(|t| crate::wire::TaskSummary::refreshable(&t.state)),
                    ),
                    BareKind::Table => tabular_legs(
                        monitor.summaries.len(),
                        dashboard
                            .table_selected
                            .and_then(|selected| monitor.summaries.get(selected)),
                        monitor.failed_count(),
                    ),
                };
                bare_footer(&legs, footer_area, hover, &mut sink)
            }
        };
        frame.render_widget(Paragraph::new(footer), footer_area);

        // THE MODAL floats LAST, over everything — the loop's own arms
        // keep the world spinning underneath it. The sink rides in:
        // the glasses' corner hints record their targets and bold the
        // hovered leg.
        let hover = state.hint_hover;
        let Session {
            modal, hint_hits, ..
        } = state;
        if let Some(kind) = modal.as_mut() {
            kind.render(
                frame,
                area,
                &monitor.summaries,
                &progress::Face {
                    glyphs: monitor.glyphs,
                    throb: dashboard.throb_tick,
                },
                hover,
                hint_hits,
            );
        }
    })?;
    Ok(())
}

/// The bare footer's row: `─══ <legs> <fill>─` — THE RULES' OWN
/// GRAMMAR: the `─` cap and the `══` pair recede dim behind the
/// legs, the `═` bars eat the row's surplus, the far cap hugs the
/// last cell. The legs the hint template's (key white, action dim,
/// ` · ` separators dim). THE BUDGET: eight cells of chrome the
/// wrapper always keeps (the leading `─══ `, the trailing air, the
/// two-bar floor, the cap); the legs yield whole from the tail until
/// the row holds its line. THE TARGETS: recorded against the legs'
/// own origin — four cells in (`─══ ` behind them, the rules' own
/// offset), the budget the row's own arithmetic (width minus the
/// wrapper's eight) — a yielded leg records nothing (an invisible
/// hint is no target). Pure — the unit tests pin the exact line, the
/// yield, and the targets.
fn bare_footer(
    legs: &[(&'static str, &'static str)],
    area: Rect,
    hover: Option<usize>,
    sink: &mut crate::tui::hint::HintSink,
) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let frame_cells = 8usize; // `─══ ` behind, ` ══─` after — the wrapper's floor
    let mut kept: Vec<(&str, &str)> = legs.to_vec();
    while !kept.is_empty()
        && crate::tui::hint::width(&crate::tui::hint::compose(&kept, None)) + frame_cells
            > area.width as usize
    {
        kept.pop();
    }
    let leg_cells = crate::tui::hint::width(&crate::tui::hint::compose(&kept, None)) as u16;
    let mut spans: Vec<Span<'static>> = vec![
        Span::styled("─", dim),
        Span::styled("══", dim),
        Span::styled(" ", dim),
    ];
    spans.extend(crate::tui::hint::compose(&kept, hover));
    spans.push(Span::styled(" ", dim));
    // THE FILL: the `═` bars eat the row's surplus, the far cap
    // hugging the edge — at the minimum width the floor's own two
    // bars stand, and the row holds whole either way.
    let bars = area.width.saturating_sub(4 + leg_cells + 2).max(2);
    spans.push(Span::styled("═".repeat(bars as usize), dim));
    spans.push(Span::styled("─", dim));
    sink.row(
        &kept,
        area.x.saturating_add(4),
        area.y,
        area.width.saturating_sub(8),
        false,
    );
    Line::from(spans)
}

/// The bare layout: the whole frame minus ONE row — the footer. One
/// solve — the tree body and the footer read the same truth.
fn bare_layout(area: Rect) -> [Rect; 2] {
    Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area)
}

#[cfg(test)]
mod tests;
