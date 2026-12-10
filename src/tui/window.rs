//! The render loop: one terminal, one select. The GLOBAL arms (input
//! events, the lifecycle stream, the note carousel's advance, the
//! control verbs' settle) and ONE driver arm — the active screen's
//! own triggers ([`super::driver`]: the monitor's ring wake, beat and
//! throb; the dashboard's stats stream and beat), rebuilt per pass so
//! a hidden screen's futures are never even built. The freeze gate
//! around painting, and the dispatch delegation — the keybinding
//! table lives in [`super::keys`], the state in [`super::session`].

use std::pin::Pin;

use crossterm::event::EnableMouseCapture;
use crossterm::event::Event;
use crossterm::event::EventStream;
use crossterm::event::KeyEventKind;
use crossterm::execute;
use crossterm::terminal::EnterAlternateScreen;
use crossterm::terminal::enable_raw_mode;
use futures_core::Stream;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use snafu::ResultExt;
use tokio_stream::StreamExt;

use crate::cli::status;
use crate::error::client::ClientError;
use crate::error::tui;
use crate::rpc::Client;
use crate::rpc::sse::SseEvent;
use crate::util::logging::RingTee;
use crate::wire::CategoriesResponse;

use super::LOG_TARGET;
use super::SeatToken;
use super::boot::boot_arms;
use super::boot::post_resize_seat;
use super::dashboard_beat_deadline;
use super::driver::DashboardDriver;
use super::driver::DashboardWake;
use super::driver::MonitorDriver;
use super::driver::MonitorWake;
use super::driver::Tab;
use super::driver::Wake;
use super::driver::outcome_of;
use super::driver::rearm_throb;
use super::ending::Ending;
use super::ending::goodbye_line;
use super::freeze::hand_over_to_freeze;
use super::keys;
use super::keys::Flow;
use super::modal::Kind;
use super::monitor::Monitor;
use super::monitor::Settled;
use super::monitor::beat_deadline;
use super::note::Note;
use super::operations::FeedWake;
use super::progress;
use super::progress::Dialog;
use super::session::Session;
use super::throb_deadline;
use super::view::draw;

/// The window proper: one terminal, one select loop. Kept separate from
/// the entry ([`super::run`]) so the restore sequencing lives in exactly one place.
/// The GLOBAL arms — all of them content triggers, none of them a
/// constant tick (the deferred-render law): keys and resizes, the
/// daemon's lifecycle stream (retired into a pending future once it
/// ends, so a dark daemon quiets the arm without ending the window —
/// the ring carries the news; `q` remains the exit), the note
/// carousel's advance (the note is global chrome), the control verbs'
/// settle — and ONE DRIVER ARM for the active screen (the monitor's
/// ring wake, beat and throb; the dashboard's stats stream and beat):
/// the drivers swap by the active tab, and a hidden page's tick
/// computation is never invoked — its futures are not even built.
pub(super) async fn window(
    tee: &RingTee,
    redraw: tokio::sync::watch::Receiver<u64>,
    mut terminal: Terminal<CrosstermBackend<std::io::Stdout>>,
    mut monitor: Monitor,
    client: Client,
    seat_token: SeatToken,
    aimed: bool,
) -> Result<Ending, tui::Error> {
    // THE GLASS ARRIVES FROM THE BOOT STAGE: the same terminal the
    // splash painted — its diff memory holds the splash's last frame,
    // so the first page draw overwrites exactly what is on the glass
    // (a fresh Terminal would diff against an empty buffer and skip
    // every default-equal cell, leaving the banner ghosting under the
    // page). The freeze re-entry below is the one legitimate
    // fresh-Terminal path: it re-enters a physically blank alternate
    // screen first, so the empty back buffer's full repaint is the
    // truth again.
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
    // THE BOOT ARMS: the stats stream, the operations feed, and the
    // category catalog — subscribed/fetched at the raise
    // ([`boot_arms`]), the refusals warned into retirements, never a
    // dead window.
    let (stats, mut operations, categories) = boot_arms(&client).await;

    // THE LANDING: the dashboard unless `--process` aimed one (the
    // aimed landing keeps today's screen; its unknown-name refusal
    // already failed the raise). The drivers construct with their
    // beats derived from the boot summaries — the activation rule's
    // same arithmetic at first light.
    let landing = if aimed { Tab::Monitor } else { Tab::Dashboard };
    let mut state = Session::new(seat_token, landing);
    let mut monitor_driver = MonitorDriver::new(redraw, &monitor.summaries, state.background());
    let mut dashboard_driver =
        DashboardDriver::new(stats, &monitor.summaries, state.background(), categories);

    // THE VERSION DIALOG: a boot-time divergence owns the first
    // sight — the confirm glass asking its question before any key
    // speaks (the boot discovery's note rides behind it). `restart`
    // issues the shutdown verb and re-initializes the client — the
    // normal init path, the fresh summon launching `current_exe` (the
    // upgraded binary), the re-init landing matched; `cancel` ignores
    // the warning, the session proceeds as-is. BOOT-ONLY: the check
    // runs here, never mid-session — a daemon replaced under a live
    // window keeps its streams (the session-long watch stays
    // unscheduled).
    let verdict = crate::rpc::version_verdict(env!("CARGO_PKG_VERSION"), client.daemon_version());
    if !matches!(verdict, crate::rpc::VersionVerdict::Matched) {
        state.modal = Some(Kind::version_mismatch(&verdict));
    }

    // THE BOOT DISCOVERY: a pending change that predates the window
    // (the reconnector's GET /config/pending) opens the gate with the
    // note as the first sight — before any other key does anything.
    if let Some(prose) = monitor.config_pending_prose.take() {
        tracing::info!(target: LOG_TARGET, "{prose}");
        state.note = Some(Note::new(prose, tokio::time::Instant::now()));
        state.advance_at = state.note.as_ref().and_then(|walk| {
            walk.next_wake(super::view::footer_printable(state.cols).saturating_sub(2) as usize)
        });
        state.config_gate = true;
    }

    // The first frame rides the setup: a quiet world — an empty
    // catalog, an idle daemon — has no wake coming to paint it.
    draw(
        &mut terminal,
        &mut monitor,
        &mut dashboard_driver,
        &mut state,
    )
    .context(tui::IoSnafu {
        action: "draw the first frame",
    })?;

    // THE GOODBYE: set only by the shutdown settle — the line `run`
    // prints on the ordinary terminal after the shell restores (the
    // CLI's own finish line, the exact wording). `None` is every
    // other ending.
    let outcome = 'window: loop {
        // The carousel's wake: the same stored-deadline
        // discipline; `None` — note-free or a static-width note — is
        // a future that never completes, the ADVANCE GATE handing the
        // loop back to the ordinary idle tick.
        let advance_at = state.advance_at;
        let advance = async move {
            match advance_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending::<()>().await,
            }
        };
        // THE SLIDE'S TICK: the stored-deadline discipline — armed by
        // the pager's arm/flip, re-armed per step; `None` never wakes.
        let pager_at = state.pager_at;
        let slide = async move {
            match pager_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending::<()>().await,
            }
        };
        // THE DRIVER ARM: only the ACTIVE screen's futures exist this
        // pass — the match runs at future construction, so a hidden
        // page's deadline arithmetic and wake assembly never run (its
        // state persists in its driver struct; the streams simply wait
        // in their buffers — watch semantics carry the gaps). The tab
        // is copied out: the future borrows the drivers, never the
        // session.
        let active = state.active;
        let wake = async {
            match active {
                Tab::Monitor => Wake::Monitor(monitor_driver.wait().await),
                Tab::Dashboard => Wake::Dashboard(dashboard_driver.wait().await),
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
                    None => break 'window Ending::Goodbye(None),
                    Some(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                        // While the freeze page is out, EVERY keypress
                        // re-enters the coven — including `q`, whose
                        // quit meaning resumes only once the panes
                        // are back. (The page lives on the cooked
                        // main screen, so the terminal line-buffers
                        // input: crossterm speaks in whole lines
                        // there, and the re-entering keypress rides
                        // an Enter.)
                        if state.frozen {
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
                            state.frozen = false;
                        } else {
                            match keys::handle_key(
                                key,
                                &mut state,
                                &mut monitor,
                                &mut monitor_driver,
                                &mut dashboard_driver,
                                tee,
                            ) {
                                Flow::Continue => {}
                                Flow::Quit => break 'window Ending::Goodbye(None),
                                // The freeze handover: raw mode off,
                                // main screen, the mouse handed back
                                // with the page — and only the
                                // painting pauses (the gate below).
                                Flow::Freeze(page) => hand_over_to_freeze(&page, &mut state)?,
                                Flow::Control(call) => {
                                    state.control = call;
                                    state.control_quiet = false;
                                }
                                Flow::Quiet(call) => {
                                    state.control = call;
                                    state.control_quiet = true;
                                }
                            }
                        }
                    }
                    Some(Event::Mouse(mouse)) => {
                        // THE MOUSE'S FLOW: the choosers' row-click
                        // dispatch shares the keys' whole verb table —
                        // the control futures install exactly as the
                        // key arm's do — and since the hints answer
                        // the mouse, the freeze rides a click too:
                        // clicking `z freeze` is the keyboard's own
                        // rite replayed, the same handover either way.
                        match super::mouse::handle_mouse(
                            mouse,
                            &mut state,
                            &mut monitor,
                            &mut monitor_driver,
                            &mut dashboard_driver,
                            tee,
                        ) {
                            Flow::Continue => {}
                            Flow::Quit => break 'window Ending::Goodbye(None),
                            Flow::Freeze(page) => hand_over_to_freeze(&page, &mut state)?,
                            Flow::Control(call) => {
                                state.control = call;
                                state.control_quiet = false;
                            }
                            Flow::Quiet(call) => {
                                state.control = call;
                                state.control_quiet = true;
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
                        state.cols = found_cols;
                        // The geometry moved — the swap's frozen body
                        // no longer names the panel; the dissolve drops
                        // whole (the fresh body stands at the next
                        // paint).
                        monitor.swap.reset();
                        // The holder speaks under its AIMED process's
                        // name — the seat conversation names its
                        // process; the resize still lands on the whole
                        // world (the post lives beside the boot,
                        // [`post_resize_seat`]).
                        post_resize_seat(&client, &state, &monitor, found_rows, found_cols);
                        state.advance_at = state.note.as_ref().and_then(|walk| {
                            walk.next_wake(super::view::footer_printable(state.cols).saturating_sub(2) as usize)
                        });
                    }
                    _ => {}
                }
            }
            // The carousel's step: one char per
            // [`CAROUSEL_STEP`] while a WIDE note walks; the holds'
            // boundaries — head and tail, the walk's two breaths —
            // fire the walk's start and the restart. The stored
            // deadline is re-derived HERE — nowhere else fires this
            // arm, so unrelated wakeups never restart the cadence.
            _ = advance => {
                if let Some(walk) = &mut state.note {
                    walk.advance(
                        super::view::footer_printable(state.cols).saturating_sub(2) as usize,
                        tokio::time::Instant::now(),
                    );
                }
                state.advance_at = state.note.as_ref().and_then(|walk| {
                    walk.next_wake(
                        super::view::footer_printable(state.cols).saturating_sub(2) as usize,
                    )
                });
            }
            // THE SLIDE'S STEP: one pager tick per arm. The completion
            // lands the ARRIVAL — the incoming driver re-syncs from the
            // current summaries (the activation rule), the pager
            // retires, the next draw paints one page whole; otherwise
            // the flight re-arms the tick (nowhere else derives it).
            _ = slide => {
                let now = tokio::time::Instant::now();
                if state.pager.as_ref().is_some_and(|flight| flight.done(now)) {
                    keys::arrive(
                        &mut state,
                        &monitor,
                        &mut monitor_driver,
                        &mut dashboard_driver,
                    );
                } else if state.pager.is_some() {
                    state.pager_at = Some(now + crate::tui::pager::PAGER_TICK);
                } else {
                    state.pager_at = None;
                }
            }
            // A control verb settled: the footer note speaks
            // the refusals, the ring keeps the permanent line, and the
            // successes ride the lifecycle stream's own sync (a pin
            // flips the state; an unpin fires the Unpinned event). One
            // exception the strip cannot speak: the idempotent re-pin —
            // same root, same resolved preset — where the daemon has
            // nothing to say and correctly no event fires; the ring
            // line is that keypress's only feedback.
            settled = &mut state.control => {
                match settled {
                    Ok(Settled::Unpinned(reply)) => {
                        for name in &reply.unpinned {
                            tracing::info!(target: LOG_TARGET, "{name} unpinned");
                        }
                    }
                    Ok(Settled::Streaming(seed)) => {
                        // The streamed walk detached at `validated`:
                        // the dialog rises on the daemon's named
                        // targets — rows live from the synced
                        // summaries, the throbber pulse armed (the
                        // MONITOR driver's arm — a switch can never
                        // fire under a live dialog, a modal gates the
                        // tabs). The pump task owns the story from
                        // here (the stages as ring lines, the terminal
                        // the throbber's still). The control slot is
                        // already free for the next verb.
                        //
                        // A QUIET verb (the verb menu's dispatches)
                        // keeps its seed for the pump but never rises
                        // the glass: the tree above IS the progress
                        // view — its in-flight rows throbbing the
                        // truth (the lifecycle arm re-arms the beat
                        // and the throb as the walk's transitions
                        // land), the diary carrying the stages.
                        if !state.control_quiet {
                            state.modal =
                                Some(Kind::Progress(Dialog::new(seed, monitor.glyphs)));
                            monitor_driver.throb_at =
                                Some(tokio::time::Instant::now() + progress::THROB_STEP);
                        }
                    }
                    Ok(Settled::StreamConcluded) => {
                        // The walk concluded before it could detach
                        // (the instant conclusion — an idempotent
                        // re-pin): the receipt's ring lines already
                        // spoke; nothing left to watch, no dialog.
                    }
                    Ok(Settled::StreamFailed(reason)) => {
                        // The walk refused before anything waited: the
                        // verdict verbatim, the footer note speaks it
                        // (latest-wins, like every refusal).
                        state.note = Some(Note::new(
                            reason,
                            tokio::time::Instant::now(),
                        ));
                        state.advance_at = state.note.as_ref().and_then(|walk| {
                            walk.next_wake(super::view::footer_printable(state.cols).saturating_sub(2) as usize)
                        });
                    }
                    Ok(Settled::ConfigApplied(reply)) => {
                        // The acknowledge landed: the gate lifts, the
                        // note goes home — the pending is consumed,
                        // nothing left to choose. The diff itself is
                        // the ConfigApplied event's business (this
                        // window is subscribed too — the refresh
                        // happens there, once, for every window).
                        state.config_gate = false;
                        state.note = None;
                        state.advance_at = None;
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
                        // The acknowledge landed: the gate lifts, the
                        // note goes home. The daemon keeps the old
                        // config; the file on disk stays as the user
                        // wrote it.
                        state.config_gate = false;
                        state.note = None;
                        state.advance_at = None;
                        tracing::info!(
                            target: LOG_TARGET,
                            "config discarded — the daemon keeps the old config"
                        );
                    }
                    Ok(Settled::ConfigRescanned(reply)) => {
                        // The stroke's reply IS the truth (no
                        // re-probe): the `none` face speaks the CLI's
                        // own line — and lifts a standing gate (a gate
                        // up at this settle means the pending vanished
                        // elsewhere; the rescan proves the in-sync
                        // world). The pending/error faces stay quiet:
                        // the handler's announce() already fired the
                        // `ConfigChanged` SSE and the arrival arm
                        // spoke and gated — a second voice would
                        // render twice.
                        if matches!(reply.pending, crate::wire::PendingConfig::None) {
                            state.note = Some(Note::new(
                                String::from("config ok — nothing pending"),
                                tokio::time::Instant::now(),
                            ));
                            state.advance_at = state.note.as_ref().and_then(|walk| {
                                walk.next_wake(super::view::footer_printable(state.cols).saturating_sub(2) as usize)
                            });
                            state.config_gate = false;
                        }
                    }
                    Ok(Settled::ConfigRefused(err)) => {
                        // The config verb refused: the refusal note
                        // speaks it (the latest-wins law) — and the
                        // gate's TRUTH is re-checked: a refusal that
                        // means the pending is gone elsewhere (a CLI
                        // acknowledge, a rival window) lifts the gate;
                        // an invalid-pending refusal keeps it (`d` is
                        // the escape).
                        state.note = Some(Note::new(
                            err.to_string(),
                            tokio::time::Instant::now(),
                        ));
                        state.advance_at = state.note.as_ref().and_then(|walk| {
                            walk.next_wake(super::view::footer_printable(state.cols).saturating_sub(2) as usize)
                        });
                        if monitor.config_pending_none().await {
                            state.config_gate = false;
                        }
                    }
                    Ok(Settled::Categories(reply)) => {
                        // The registry landed: the dialog rises on the
                        // snapshot — the picker's fetch-at-open law,
                        // the glass owning its rows from open (no
                        // cache law). MONITOR-SCOPED: the key answered
                        // only on the monitor, and a racing tab switch
                        // (`1` between the press and the settle)
                        // never opens the glass over the dashboard —
                        // the reply just lands, the next `g` re-fetches.
                        if state.active != Tab::Monitor {
                            continue;
                        }
                        match Kind::categories(&reply.categories) {
                            Some(kind) => state.modal = Some(kind),
                            None => {
                                // The EMPTY registry: the refusal note
                                // speaks it — the operator aimed at a
                                // selector with nothing to select.
                                state.note = Some(Note::new(
                                    String::from("no categories declared"),
                                    tokio::time::Instant::now(),
                                ));
                                state.advance_at = state.note.as_ref().and_then(|walk| {
                                    walk.next_wake(super::view::footer_printable(state.cols).saturating_sub(2) as usize)
                                });
                            }
                        }
                    }
                    Ok(Settled::Shutdown(reply)) => {
                        if state.restarting {
                            // THE VERSION DIALOG'S RESTART settled: the
                            // daemon is down — the glass goes home with
                            // the ending and the boot re-runs above the
                            // loop (the goodbye belongs to the quitting
                            // world, not the remedy; the farewell frame
                            // is skipped — the splash repaints every
                            // cell of the glass next).
                            return Ok(Ending::Restart(terminal));
                        }
                        // The daemon's goodbye settled: the pins were
                        // released, the cascade has run to its end —
                        // the reply's arrival IS the settle (the
                        // CLI's own law). The diary keeps the line,
                        // the goodbye rides out to `run` (printed on
                        // the ordinary terminal after the shell
                        // restores), and the loop breaks — the
                        // farewell frame is the glass's last sight.
                        let line = goodbye_line(reply.unpinned);
                        tracing::info!(target: LOG_TARGET, "{}", line.trim_end());
                        break 'window Ending::Goodbye(Some(line));
                    }
                    Err(err) => {
                        tracing::warn!(target: LOG_TARGET, "the control verb failed: {err}");
                        // LATEST-WINS: the freshest refusal
                        // resets the walk — and the ADVANCE GATE
                        // re-arms only if the new prose overruns the
                        // row (a short refusal stays static, owing no
                        // wake). Arrival needs no gate beyond this:
                        // the settled verb already woke and redraws
                        // the loop.
                        state.note = Some(Note::new(
                            err.to_string(),
                            tokio::time::Instant::now(),
                        ));
                        state.advance_at = state.note.as_ref().and_then(|walk| {
                            walk.next_wake(super::view::footer_printable(state.cols).saturating_sub(2) as usize)
                        });
                    }
                }
                state.control = Box::pin(std::future::pending());
                state.control_quiet = false;
            }
            event = lifecycle.next() => {
                match event {
                    // A transition landed — decode the JSON payload,
                    // name the state in the diary, and re-sync so the
                    // strip speaks the daemon's current truth.
                    Some(Ok(event)) => {
                        match serde_json::from_str::<crate::wire::LifecycleEvent>(&event.data) {
                            Ok(crate::wire::LifecycleEvent::State { name, state }) => {
                                tracing::debug!(target: LOG_TARGET, "{name} turned {}", status::state_text(state));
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
                                            target: LOG_TARGET,
                                            screen = %format!("{}×{}", rows, cols),
                                            "{process}'s geometry moved — its parser follows"
                                        );
                                        monitor.resize_parser(&process, rows, cols);
                                    }
                                    _ => {
                                        tracing::warn!(target: LOG_TARGET, "a resize event lied: {rows}×{cols}");
                                    }
                                }
                            }
                            // The config file changed under the daemon: a
                            // PENDING change now exists — the footer note
                            // NAMES THE KEYS (the note law: a keypress
                            // acknowledges it away; `a` and `d` are the
                            // acknowledges THAT DO — apply and discard).
                            // An error pending shows the verdict verbatim;
                            // the daemon is unaffected either way.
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
                                state.note = Some(Note::new(
                                    prose,
                                    tokio::time::Instant::now(),
                                ));
                                state.advance_at = state.note.as_ref().and_then(|walk| {
                                    walk.next_wake(super::view::footer_printable(state.cols).saturating_sub(2) as usize)
                                });
                                // THE GATE CLOSES: the world waits for
                                // `a` or `d` — every other keybind
                                // swallowed until the acknowledge.
                                state.config_gate = true;
                            }
                            // THE APPLY LANDED (ours or a rival's — the
                            // event reaches every window): the diff
                            // moves the world and the window keeps its
                            // feet — released rows leave, added rows
                            // warm, the chosen re-aims only if IT was
                            // released. No re-bootstrap; the kept
                            // subscriptions ride.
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
                                // THE APPLY REFRESHES THE WIRE: the
                                // applied config may re-cut the
                                // registry and the memberships — the
                                // sidebar's catalog re-fetches HERE,
                                // the event arm (ONE point: the
                                // broadcast reaches every window, the
                                // initiator included; the discard and
                                // the rescan touch nothing applied, so
                                // they re-fetch nothing). A refresh
                                // that removes the seated category
                                // resets the filter to `<no filter>`
                                // (the stale-seat trap). A failed
                                // re-fetch warns and keeps the old
                                // catalog — a transport death never
                                // blanks the face.
                                match client
                                    .get_json::<CategoriesResponse>("/categories")
                                    .await
                                {
                                    Ok(reply) => dashboard_driver.apply_categories(reply.categories),
                                    Err(err) => tracing::warn!(
                                        target: LOG_TARGET,
                                        "the category refresh did not land: {err}"
                                    ),
                                }
                                // THE RIVAL'S ACKNOWLEDGE REACHES THIS
                                // WINDOW TOO: the gate lifts, the note
                                // speaks the receipt (the operator
                                // didn't initiate it — the prose says
                                // what happened), the keys answer
                                // again. The refresh already ran above.
                                state.config_gate = false;
                                state.note =
                                    Some(Note::new(prose, tokio::time::Instant::now()));
                                state.advance_at = state.note.as_ref().and_then(|walk| {
                                    walk.next_wake(super::view::footer_printable(state.cols).saturating_sub(2) as usize)
                                });
                            }
                            // THE RIVAL'S DISCARD: the pending is gone —
                            // the gate lifts, the note retires (nothing
                            // is left to choose); the daemon keeps the
                            // old config, the file on disk untouched.
                            Ok(crate::wire::LifecycleEvent::ConfigDiscarded { digest }) => {
                                tracing::info!(
                                    target: LOG_TARGET,
                                    "config discarded ({digest}) — the daemon keeps the old config"
                                );
                                state.config_gate = false;
                                state.note = Some(Note::new(
                                    String::from("config discarded — the daemon keeps the old config"),
                                    tokio::time::Instant::now(),
                                ));
                                state.advance_at = state.note.as_ref().and_then(|walk| {
                                    walk.next_wake(super::view::footer_printable(state.cols).saturating_sub(2) as usize)
                                });
                            }
                            // The seat's handovers re-arm through the
                            // shared ritual (hold_resize_seat parks on
                            // the hub for freed and re-claims) — the
                            // loop keeps no duplicate arm here.
                            Ok(_) => {}
                            Err(err) => {
                                tracing::warn!(target: LOG_TARGET, "a lifecycle frame lied about the wire: {err}");
                            }
                        }
                        monitor.sync().await;
                        // The beat re-arms from the fresh summaries
                        // (a spawn starts the uptime ticking, a
                        // death retires it); THE THROB's re-arm is
                        // the shared ritual below — the stage law
                        // and the registry's background voice in
                        // one derivation.
                        match state.active {
                            Tab::Monitor => {
                                monitor_driver.beat_at = beat_deadline(&monitor.summaries);
                            }
                            Tab::Dashboard => {
                                dashboard_driver.beat_at =
                                    dashboard_beat_deadline(&monitor.summaries);
                            }
                        }
                        rearm_throb(
                            &mut monitor_driver,
                            &mut dashboard_driver,
                            &monitor.summaries,
                            &state,
                        );
                    }
                    // The transport died mid-stream — same retirement,
                    // a different line in the diary.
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
            // THE OPERATIONS FEED: the registry's membership moving —
            // the seed (the snapshot at connect), a registration, a
            // conclusion. The mirror applies the fact and the ACTIVE
            // driver's pulse re-arms from the fresh truth: a 0→1 arms
            // it NOW (the registry's voice is the pulse's own — the
            // summary line's background throbber must walk even over a
            // settled world), and a settle disarms at the next pulse
            // (the stage law's own retirement). A stage frame never
            // reaches this arm — the label counts tasks, not stages.
            // A rise from empty is a session's OPENING — the
            // walk-throbber's face re-rolls exactly there, one roll
            // per appearance (a new session, a new face). With the
            // summary dialog up, the facts ride the glass too: a
            // registration grows its section, a conclusion freezes it
            // at the world tick the stroke landed on.
            wake = operations.wait() => {
                match wake {
                    FeedWake::Seeded { entries, opened } => {
                        // The opening's re-roll, before the session's
                        // first stroke: the face draws from the
                        // window's own glyph column, the dialog's
                        // machinery.
                        if opened {
                            monitor.roll_horde_face();
                        }
                        state.operations = entries;
                        rearm_throb(
                            &mut monitor_driver,
                            &mut dashboard_driver,
                            &monitor.summaries,
                            &state,
                        );
                    }
                    FeedWake::Registered { entry, opened } => {
                        if opened {
                            monitor.roll_horde_face();
                        }
                        // The summary dialog, when it is up, grows
                        // the operation's section at the birth.
                        if let Some(Kind::Operations(summary)) = state.modal.as_mut() {
                            summary.append(&entry, monitor.glyphs);
                        }
                        state.operations.push(entry);
                        rearm_throb(
                            &mut monitor_driver,
                            &mut dashboard_driver,
                            &monitor.summaries,
                            &state,
                        );
                    }
                    FeedWake::Concluded { id, terminal } => {
                        state.operations.retain(|entry| entry.id != id);
                        // The section swaps to the verdict's terminal
                        // glyph — and STAYS until the close. A frame
                        // that is somehow no terminal freezes nothing
                        // (the forgotten id's own law).
                        if let Some(outcome) = outcome_of(&terminal)
                            && let Some(Kind::Operations(summary)) = state.modal.as_mut()
                        {
                            summary.freeze(id, outcome);
                        }
                        rearm_throb(
                            &mut monitor_driver,
                            &mut dashboard_driver,
                            &monitor.summaries,
                            &state,
                        );
                    }
                    // The feed ended — a dark daemon: retire into
                    // pending and quiet, the mirror reading empty (no
                    // registry, no pending tasks — the label vanishes
                    // with the daemon it mirrored).
                    FeedWake::Ended => {
                        operations.retire();
                        state.operations.clear();
                        rearm_throb(
                            &mut monitor_driver,
                            &mut dashboard_driver,
                            &monitor.summaries,
                            &state,
                        );
                    }
                }
            }
            // THE ACTIVE SCREEN'S ARMS: whichever driver is up answers.
            wake = wake => match wake {
                // — THE MONITOR'S —
                // Fresh content: a completed log line or fed parser
                // bytes bumped the tee's channel. A burst coalesces
                // into one wake.
                Wake::Monitor(MonitorWake::Redraw) => {}
                // The uptime beat: exactly when a humanized form next
                // changes. The sync refreshes the strip's other facts
                // too (drift repair), then re-arms from the fresh
                // truth.
                Wake::Monitor(MonitorWake::Beat) => {
                    monitor.sync().await;
                    monitor_driver.beat_at = beat_deadline(&monitor.summaries);
                }
                // The progress dialog's throbber pulse: one tick per
                // [`THROB_STEP`] while the walk runs. The deadline
                // re-derives HERE — nowhere else fires this arm — and
                // disarms the moment the walk concluded (`advance`
                // answers false) or the dialog closed: the quiet world
                // draws nothing again.
                Wake::Monitor(MonitorWake::Throb) => {
                    // ONE PULSE, ONE TICK: every monitor-page pulse
                    // advances the world's throb tick — the horde
                    // line's in-flight bucket (and the dashboard's
                    // tree rows, on its return) take their frames
                    // from it. The arm's re-derivation follows the
                    // pulse's owner: the dialog's walk governs its
                    // own advance; everything else re-arms while the
                    // stage holds in-flight work.
                    dashboard_driver.throb_tick += 1;
                    monitor_driver.throb_at = match state.modal.as_mut() {
                        Some(Kind::Progress(dialog)) => {
                            if dialog.advance() {
                                Some(tokio::time::Instant::now() + progress::THROB_STEP)
                            } else {
                                None
                            }
                        }
                        // The dropdown's rows keep their own frame
                        // count — the modal tick the rows read —
                        // walking the same two frames the world tick
                        // just advanced.
                        Some(Kind::Processes { tick, .. }) => {
                            *tick += 1;
                            throb_deadline(&monitor.summaries, state.background())
                        }
                        _ => throb_deadline(&monitor.summaries, state.background()),
                    };
                }
                // The swap dissolve's frame beat: the deadline's
                // arithmetic lives at the post-draw site (below) — the
                // arm itself only quiets the frozen world, where no
                // frames run and a standing deadline would fire hot on
                // a past instant. The unfreeze pass re-arms at its own
                // post-draw derive.
                Wake::Monitor(MonitorWake::Swap) => {
                    if state.frozen {
                        monitor_driver.swap_at = None;
                    }
                }
                // — THE DASHBOARD'S —
                // A fresh frame: the sampler's latest telemetry. The
                // table joins it by name against the synced summaries
                // at the draw; the frame itself is the whole update.
                Wake::Dashboard(DashboardWake::Frame(frame)) => {
                    dashboard_driver.latest = frame;
                }
                // The table's uptime beat: the same drift repair the
                // monitor's beat runs — sync, then re-arm from the
                // fresh truth (the dashboard's own rule: every attempt
                // that renders an uptime).
                Wake::Dashboard(DashboardWake::Beat) => {
                    monitor.sync().await;
                    dashboard_driver.beat_at = dashboard_beat_deadline(&monitor.summaries);
                }
                // The tree rows' throbber pulse: one tick per
                // [`progress::THROB_STEP`] while a process holds the
                // stage in flight. The counter is THE WORLD'S tick —
                // the horde summary's in-flight bucket takes its
                // frame from it too, above both pages; the deadline
                // re-derives from the current summaries — the moment
                // the world settles, the arm disarms and the quiet
                // world draws nothing again.
                Wake::Dashboard(DashboardWake::Throb) => {
                    dashboard_driver.throb_tick += 1;
                    dashboard_driver.throb_at = throb_deadline(&monitor.summaries, state.background());
                }
                // The stream ended — a dark daemon: retire into
                // pending and quiet (the lifecycle's own discipline).
                // The last frame stays on the glass; the next `1`
                // press renders `—` stats against the ring's carried
                // news.
                Wake::Dashboard(DashboardWake::Ended) => {
                    dashboard_driver.retire();
                }
            }
        }
        // While the freeze page is out, the world keeps spinning but
        // the painting pauses — there is no alt screen to paint on.
        if !state.frozen {
            draw(
                &mut terminal,
                &mut monitor,
                &mut dashboard_driver,
                &mut state,
            )
            .context(tui::IoSnafu {
                action: "draw the panes",
            })?;
            // THE SWAP'S BEAT: the dissolve's stored deadline, armed
            // after each draw — one beat per frame while the flight
            // runs, the one heal beat past its end, silence after.
            // NOWHERE else derives it (the frozen wake disarms — the
            // deadline would fire hot on a past instant while no
            // frames run).
            monitor_driver.swap_at = monitor.swap.next_wake();
        }
    };
    // THE RESTART'S GLASS IS GONE: the ending carries the terminal
    // home for the re-raise — no farewell frame (the splash repaints
    // every cell of the glass next). Every other ending keeps the
    // glass, and the farewell rides one last frame — and at DEBUG it
    // doubles as the severity-styling canary: it only reaches the ring
    // under `RUST_LOG=debug`, and it renders dim — through the log
    // modal, whose glass still stands when ctrl-c breaks the loop (the
    // modal is the ring's only render site, so the canary needs the
    // modal up at the farewell; `q` closes its modal first, ctrl-c
    // does not).
    if matches!(outcome, Ending::Restart(_)) {
        return Ok(outcome);
    }
    tracing::debug!(target: LOG_TARGET, "the logging window closes");
    draw(
        &mut terminal,
        &mut monitor,
        &mut dashboard_driver,
        &mut state,
    )
    .context(tui::IoSnafu {
        action: "draw the farewell frame",
    })?;
    Ok(outcome)
}
