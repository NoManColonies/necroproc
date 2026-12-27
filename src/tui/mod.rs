//! The TUI scrying glass (ratatui + tui-term). Landed: the
//! logging window (`L` summons the ring as a near-full live overlay),
//! the boot splash (the window's FIRST PAINT — the two-stage boot:
//! the splash holds while the daemon connection and the monitor's
//! raise run underneath it, dismissing on dwell AND snapshot, never
//! masking a failure — the shell is restored before the error reads),
//! the daemon connection (the connect story
//! reused whole: discovery, retry/backoff, auto-summon — now under
//! the splash, the error landing on the ordinary terminal after the
//! restore),
//! the read-only monitor (one chosen process's screen and live
//! state, subscriptions fanned out to every process at startup), the
//! DASHBOARD landing screen (the living tree over the full catalog
//! table, the stats frame joined by name), the tab strip (`1`/`2` and
//! label clicks trading the screens; each screen owns its loop DRIVER
//! — a hidden page's tick computation is never invoked, its state
//! persists the round-trip), the
//! freeze (`z` freezes the view onto a hardcopy page of the
//! pane, any key re-enters), the restart (`r` bounces the alive,
//! revives the crashed), the modals — including the streamed verbs'
//! progress dialog (`pin`/`r`/`R` rise it at `validated`; rows track
//! the hub live throughout, the throbber rides the border and stills
//! at the conclusion, Esc aborts nothing) — and the
//! adaptive footer. Beside the full window, [`bare`] runs
//! `necroproc tree`: the dashboard's tree view alone under the same
//! shell ritual — the reduced raise (no pane subscriptions, no aim)
//! and the widget's own key table and footer.
//!
//! Screen law: everything happens on the **alternate screen**
//! under raw mode, restored on every exit path — quit, key, or error —
//! so a failed vision never strands the shell. Mouse capture rides with
//! it: the wheel is the pane's
//! scrollback control on the monitor and the half-under-the-cursor's
//! on the dashboard (the offset steps, seated or not — the keys own
//! the cursor) and an open chooser's stored window (the confirm
//! glass immune) — the diary's
//! while its glass is up — so
//! the terminal's own wheel-scroll is taken over for the window's life
//! and handed back on every exit. The loop is a
//! tokio select with NO constant tick — deferred rendering: an
//! iteration runs only when content can have changed.
//! The GLOBAL triggers: an input event — key, resize, wheel tick, or
//! strip click (crossterm's [`EventStream`]) —, a lifecycle
//! transition (the daemon's `/sse/events`), the note carousel's
//! stored-deadline advance, the floating scrollbar's one-shot hide
//! deadline, and a control verb's settle. The screens'
//! OWN triggers live in their drivers ([`driver`]): the monitor's
//! ring redraw wake, uptime beat and dialog throb; the dashboard's
//! stats stream (`/sse/stats`, latest-value) and its own uptime beat
//! — rebuilt per pass from the stored deadlines, so the hidden
//! screen's futures are never even built (its streams wait in their
//! buffers and land on return; watch semantics carry the gaps).
//! The uptime beats sleep to the exact instant a humanized form next
//! changes (`up 15s` → `up 16s`, `up 1m` → `up 2m`) instead of
//! ticking every second — and the two
//! ANIMATIONS' stored-deadline pulses (the note carousel's walk, the
//! progress dialog's throbber) arm only while their subject
//! runs: a quiet world still draws nothing. Every iteration redraws,
//! which makes resize handling free.
//!
//! Boundary: the styled chrome stream wraps ONLY the CLI's
//! line writes. The TUI owns its screen — ratatui renders cells
//! straight to the alternate screen and the logging pane's ring holds
//! ANSI-free text by construction — so nothing here rides anstream, and
//! nothing the TUI prints can ever be mistaken for PTY passthrough.

#[cfg(test)]
fn assert_bold_circles(buffer: &ratatui::buffer::Buffer) {
    let mut seen = false;
    for cell in &buffer.content {
        if matches!(cell.symbol(), "●" | "◉" | "○" | "◌") {
            seen = true;
            assert!(
                cell.modifier.contains(ratatui::style::Modifier::BOLD),
                "{cell:?}"
            );
        }
    }
    assert!(seen, "expected at least one circle in the frame");
}

mod boot;
mod capacity;
mod dashboard;
mod driver;
mod ending;
mod float;
mod freeze;
mod herdr;
mod herdr_app;
mod hint;
mod intro;
mod keys;
mod logs;
mod modal;
mod monitor;
mod mouse;
mod note;
mod operations;
mod pager;
mod progress;
mod search;
mod session;
mod setting;
mod setting_watch;
mod shutdown;
mod splash;
mod term;
mod text;
mod theme;
mod trace;
mod view;
mod wake;
mod window;

mod bare;

pub use self::capacity::resolve_capacity;
pub use self::intro::resolve_intro;
pub use self::view::CHROME_ROWS;
// The attach viewer's shares: the laws the monitor pane and the
// minimal viewer speak identically — a pane on the terminals' seat, the
// wheel's mapping, the pane's screen bridge.
pub(crate) use monitor::Pane;
pub(crate) use mouse::wheel_delta;
pub(crate) use term::PaneScreen;

use self::driver::dashboard_beat_deadline;
use self::driver::throb_deadline;
use self::ending::Ending;
use self::monitor::Monitor;
use self::window::window;

use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use crossterm::event::DisableMouseCapture;
use crossterm::event::EnableMouseCapture;
use crossterm::execute;
use crossterm::terminal::EnterAlternateScreen;
use crossterm::terminal::LeaveAlternateScreen;
use crossterm::terminal::disable_raw_mode;
use crossterm::terminal::enable_raw_mode;
use futures_core::Stream;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use snafu::ResultExt;
use tokio::sync::watch;
use tokio_stream::StreamExt;

use crate::cli;
use crate::cli::glyphs::Glyphs;
use crate::entity::ProcessName;
use crate::error::client::ClientError;
use crate::error::tui;
use crate::rpc::Client;
use crate::rpc::sse::SseEvent;
use crate::util::logging;
use crate::wire::ResizeRequest;
use crate::wire::ResizeResponse;
use crate::wire::ResizeSeatGrant;

/// The window's seat knowledge: the grant's token once the
/// claim lands, `None` while the seat is elsewhere. The claim task
/// writes; the loop reads on every resize and clears on a freed
/// broadcast. parking_lot: an infallible lock — a poisoned seat cell
/// is not a state this window can act on.
pub(crate) type SeatToken = Arc<parking_lot::Mutex<Option<String>>>;

/// The ring's signature: the loop's log lines keep the tui face's
/// target. The callsites moved into [`window`] with the split, and
/// tracing signs them with the module they live in — the explicit
/// target holds the line text (and the diary's wrap points, which
/// the E2E needles read) byte-identical through the motion.
pub(super) const LOG_TARGET: &str = "necroproc::tui";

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
///
/// THE REFUSED FACT: `refused` — when the caller keeps one — is the
/// contest's voice: `Some(name)` lands on it the moment a claim is
/// REFUSED (the held park's entry — the refused lap's aim), `None`
/// clears at each lap's top (an aim move or a freed re-arm never
/// leaves a stale name standing) and again on the grant — beside the
/// token cell's write, so the fact and the token are mutually
/// exclusive: the warning can NEVER stand while the seat is ours.
/// The TUI window holds the receiving end (the strip's warning
/// tenant); the CLI `tail` passes `None` — no strip, no change.
pub(crate) async fn hold_resize_seat(
    client: Client,
    aim: watch::Receiver<Option<crate::config::workspace::StreamTarget>>,
    chrome_rows: u16,
    seat_token: Option<SeatToken>,
    refused: Option<tokio::sync::watch::Sender<Option<ProcessName>>>,
) {
    if crate::util::term::terminal_size().is_none() {
        return;
    }
    let mut aim = aim;
    loop {
        // The lap's top clears the contest: whatever the last lap
        // spoke — a refused name or nothing — the fresh lap speaks
        // fresh (the warning never outlives its own lap).
        if let Some(cell) = &refused {
            cell.send_replace(None);
        }
        // The lap's aim: no aimed process, no seat. Wait for one (the
        // monitor publishes every switch); the sender dying means the
        // window is ending — the ritual quiets.
        let Some(target) = aim.borrow_and_update().clone() else {
            if aim.changed().await.is_err() {
                return;
            }
            continue;
        };
        let name = target.name;
        let Ok(mut stream) = client
            .sse(&format!(
                "/sse/resize-seat?process={}",
                crate::wire::encoded(target.operand.as_str())
            ))
            .await
        else {
            // Held: the contest is a FACT — the refused lap's aim
            // lands on the channel (the strip's warning rises in the
            // window that holds one) — then park on the lifecycle
            // hub until THAT process's
            // holder lets go — the freed event NAMING our process
            // re-arms the claim instantly (another process's freed is
            // no concern of ours — the seats are per-process) — or
            // until the aim moves, which re-claims under the new name
            // at once. The events stream ends with the daemon's
            // goodbye; that ends the ritual too (a dark daemon quiets
            // the seat).
            if let Some(cell) = &refused {
                cell.send_replace(Some(name.clone()));
            }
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
        // The fact clears WITH the token: the seat is ours, the
        // contest's warning has no business standing (the two states
        // are mutually exclusive at the cell).
        if let Some(cell) = &refused {
            cell.send_replace(None);
        }
        // The takeover reconciliation: the holder's window speaks at
        // once, under the aimed process's name. `terminal_size()` reads
        // (rows, cols) — the TIOCGWINSZ order.
        if let Some((rows, cols)) = crate::util::term::terminal_size() {
            let request = ResizeRequest {
                process: grant.process,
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

/// The window: raise the alternate screen FIRST — the splash, or the
/// bare wash when the intro is skipped, is the first paint — then
/// connect to the daemon on the connect story's
/// terms UNDERNEATH it (the boot stage: discovery, retry/backoff,
/// auto-summon and the monitor's raise all run while the splash
/// holds), install the ring tee's redraw watcher before the raise,
/// run the event loop until `q` or ctrl-c, and restore the shell no
/// matter how the vision ends. The order is load-bearing: the ring
/// installs FIRST (everything this process does from here is the
/// window's own story and belongs in the pane), and the splash's LAW
/// holds — it delays nothing, dismissing only when its dwell has
/// elapsed AND the raise's snapshot landed, and a failed ritual
/// yields it at once, the shell restored BEFORE the error returns to
/// main (one readable error line on the ordinary terminal — the
/// attach rule's spirit, kept by the restore). The pane title names
/// the bound it installed (the layer chain: the knob's winner is
/// always on screen), and the body names the socket it found.
/// The migration glass's construction (the full window's boot only):
/// the offer's law consulted at the resolved setting path, the
/// values rendered once — the glass carries the exact bytes (the
/// snapshot law), the confirm's write a plain file put and nothing
/// else. The EAR'S GUARD rides the dispatch: the file may have
/// appeared since the glass rose (a hand-made file the live ear
/// already applied) — the snapshot never clobbers a file that stands.
fn migration_glass(
    explicit_setting: Option<&Path>,
    explicit_config: Option<&Path>,
) -> Option<modal::Kind> {
    let setting = crate::config::setting::resolve(explicit_setting, explicit_config);
    crate::config::setting::migration_offer(&setting, explicit_config).map(|ui| {
        let body = crate::config::setting::render(&ui);
        modal::Kind::confirm(
            " migrate settings to necroproc-setting.toml? ",
            modal::ConfirmAction::Migrate {
                path: setting,
                body,
            },
        )
    })
}

pub async fn run(
    capacity: usize,
    intro: bool,
    explicit_config: Option<&Path>,
    explicit_setting: Option<&Path>,
    mut process: Option<String>,
    glyphs: &'static Glyphs,
) -> Result<(), tui::Error> {
    let tee = logging::init_tui(capacity);
    // THE THEME'S BOOT INSTALL, before anything paints: the client's
    // layered theme read ONCE (the setting file detected owns it, the
    // yaml's `ui.theme` the legacy read beneath, the peek's leniency
    // — an absent section or an unknown name reads the mode's
    // default), the boot's MODE resolved through the source chain
    // (the env first, the config's `default` leaf, the machine's
    // appearance asked once for `system`, dark the fallback) into
    // the active palette. The splash is the palette's first reader;
    // the session's movers (the dialog's Enter, the flip) take it
    // from here — and so does the setting file's live ear (its
    // settled edits re-resolve the whole read; a yaml config apply
    // mid-session re-themes nothing).
    theme::install_boot(explicit_config, explicit_setting);
    // A bare --process can prompt. Resolve it on the ordinary terminal,
    // then reuse the connection for boot and the choice across restarts.
    let connected = if process.as_ref().is_some_and(|name| !name.contains('/')) {
        let client = cli::connect(explicit_config).await?;
        cli::workspace::resolve(&client, process.as_mut_slice())
            .await
            .map_err(|error| {
                tui::WorkspaceSnafu {
                    message: error.to_string(),
                }
                .build()
            })?;
        Some(client)
    } else {
        None
    };
    enable_raw_mode().context(tui::IoSnafu {
        action: "enter raw mode",
    })?;
    execute!(
        std::io::stdout(),
        EnterAlternateScreen,
        crossterm::cursor::SetCursorStyle::BlinkingBar
    )
    .context(tui::IoSnafu {
        action: "enter the alternate screen",
    })?;
    execute!(std::io::stdout(), EnableMouseCapture).context(tui::IoSnafu {
        action: "take over the mouse wheel",
    })?;
    // The redraw watcher arms BEFORE the raise (as ever), so every
    // bump — the fan-out's "subscribed" lines, the snapshot bytes —
    // wakes the main loop from its first pass instead of waiting on a
    // tick that no longer exists.
    let redraw = tee.redraw();

    // THE BOOT STAGE: the splash holds while the world raises
    // underneath it. The stage's LAW: first paint instantly, dismiss
    // on dwell AND snapshot, yield at once on a failure — never
    // masking a dead daemon. The terminal is the session's: raised
    // here, painted by the splash, handed to the main loop — one
    // diff memory for the whole glass.
    let mut boot = Some(Box::pin(raise_world(
        connected,
        explicit_config,
        process.as_deref(),
        &tee,
        glyphs,
    )));
    let mut terminal =
        Terminal::new(CrosstermBackend::new(std::io::stdout())).context(tui::IoSnafu {
            action: "start the renderer",
        })?;
    let raised = splash::stage(&mut terminal, &mut boot, intro, glyphs).await;
    let (client, monitor) = match raised {
        Ok(pair) => pair,
        Err(err) => {
            // The splash yielded to a dead daemon: the shell goes
            // home before the error — main's line lands on the
            // ordinary terminal.
            restore_shell();
            return Err(err);
        }
    };

    // The resize seat: the window claims `GET /sse/resize-seat`
    // as a background task — the granted stream IS the holding, its
    // token lands in the shared cell, and the release is the stream's
    // drop whenever this window ends. One window drives the geometry;
    // the others re-attempt when `resize-seat freed` lands on the
    // lifecycle stream (the loop's arm).
    let seat_token = Arc::new(parking_lot::Mutex::new(None));

    // THE SESSION LOOP: the ordinary endings break out; the version
    // dialog's RESTART runs the boot again — the daemon settled down
    // at the dialog's command, the glass came home for the re-raise
    // (the splash over the returned glass: its backdrop wash repaints
    // every cell, the diff memory stays truthful), connect's fresh
    // summon launches `current_exe` — the upgraded binary — so the
    // re-init lands matched, and the window rises on the new world.
    let mut client = client;
    let mut monitor = monitor;
    let mut terminal = terminal;
    // THE HERDR REPORTER: one per session loop, outside the laps —
    // the sequence numbers must only ever climb, so the version
    // dialog's in-app restart keeps the same face (the pane env read
    // once at the raise; the config flag reads fresh every poll).
    let mut herdr = herdr::Reporter::new(explicit_config);
    // THE HERDR RAISE: the boot truth's first report — the same
    // snapshot the drivers derive from, so a forest born at rest
    // reports idle from the raise, never waiting for the first beat.
    // The registry's seed has not landed here (the window raises
    // after) — an operation already in flight reports on the feed's
    // first frame.
    herdr.observe(&monitor.summaries, 0);
    let outcome = loop {
        // The resize seat's contest channel: the ritual speaks the
        // refused lap's aim into it, the session's strip speaks the
        // warning (a fresh pair per lap — the ritual and the window
        // of a lap share one conversation).
        let (strip_note_tx, strip_note_rx) = tokio::sync::watch::channel(None);
        tokio::spawn(hold_resize_seat(
            client.clone(),
            monitor.aim(),
            CHROME_ROWS,
            Some(Arc::clone(&seat_token)),
            Some(strip_note_tx),
        ));
        // The migration's glass, per lap: a restart's fresh boot
        // consults the offer's law again — the file still absent, the
        // offer still stands. The full window only — the bare windows
        // prompt no more than the CLI verbs do.
        let migration = migration_glass(explicit_setting, explicit_config);
        // THE EAR'S PATH: the resolved setting path, re-resolved per
        // lap — the flag, the env, and the sibling inference are the
        // boot's own chain, and a lap is a boot (the file the ear
        // watches is the file this window wears).
        let setting_path = crate::config::setting::resolve(explicit_setting, explicit_config);
        let ending = window(
            &tee,
            redraw.clone(),
            terminal,
            monitor,
            client.clone(),
            seat_token.clone(),
            process.is_some(),
            strip_note_rx,
            migration,
            &setting_path,
            explicit_config,
            &mut herdr,
        )
        .await;
        match ending {
            Ok(Ending::Goodbye(line)) => {
                // THE RELEASE BEFORE THE GOODBYE: the pane clears at
                // once (the goodbye prints after the terminal
                // restores).
                herdr.release().await;
                break Ok(line);
            }
            Ok(Ending::Restart(glass)) => {
                terminal = glass;
                let mut boot = Some(Box::pin(raise_world(
                    None,
                    explicit_config,
                    process.as_deref(),
                    &tee,
                    glyphs,
                )));
                let raised = splash::stage(&mut terminal, &mut boot, intro, glyphs).await;
                match raised {
                    Ok(pair) => {
                        client = pair.0;
                        monitor = pair.1;
                    }
                    Err(err) => {
                        // The re-raise's dead daemon: the same shape
                        // as the first boot's — the shell home before
                        // the error.
                        restore_shell();
                        return Err(err);
                    }
                }
            }
            Err(err) => break Err(err),
        }
    };
    // The shell gets its view back FIRST — the goodbye is the
    // ordinary terminal's own line (the CLI's finish-line shape, the
    // pty's raw mode already dropped). Only the shutdown's ending
    // carries one.
    restore_shell();
    if let Ok(Some(line)) = &outcome {
        print!("{line}");
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }
    outcome.map(|_| ())
}

/// The boot underneath the splash: the connect story whole —
/// discovery, retry/backoff, auto-summon — then the monitor's raise
/// (the fan-out subscriptions, the snapshot). The stage's boot
/// future: its landing IS the splash's truth, its failure the
/// splash's dismissal.
async fn raise_world(
    connected: Option<Client>,
    explicit_config: Option<&Path>,
    process: Option<&str>,
    tee: &logging::RingTee,
    glyphs: &'static Glyphs,
) -> Result<(Client, Monitor), tui::Error> {
    let client = match connected {
        Some(client) => client,
        None => cli::connect(explicit_config).await?,
    };
    tracing::info!("the daemon answers on {}", client.socket().display());
    tracing::info!("the logging window opens");
    let monitor = Monitor::raise(&client, process, tee, glyphs).await?;
    Ok((client, monitor))
}

/// The bare window's boot underneath the splash: the connect story
/// whole — discovery, retry/backoff, auto-summon — then the REDUCED
/// raise ([`Monitor::raise_bare`]: the snapshot and the lifecycle
/// stream only). The stage's boot future: its landing IS the splash's
/// truth, its failure the splash's dismissal — the same shape the
/// full boot speaks, a smaller world inside it. The tabular twin
/// below grows the stats stream beside the raise; the tree's is born
/// retired.
async fn raise_bare_world(
    explicit_config: Option<&Path>,
    tee: &logging::RingTee,
    glyphs: &'static Glyphs,
) -> Result<(Client, Monitor), tui::Error> {
    let client = cli::connect(explicit_config).await?;
    tracing::info!("the daemon answers on {}", client.socket().display());
    tracing::info!("the logging window opens");
    let monitor = Monitor::raise_bare(&client, tee, glyphs).await?;
    Ok((client, monitor))
}

/// The tabular boot underneath the splash: [`raise_bare_world`]'s
/// ritual, and the STATS STREAM subscribed beside the raise — the
/// stat columns need the telemetry (`/sse/stats`, the full window's
/// own ritual; the tree never subscribed). A refusal to open it (a
/// daemon that died between the raise and now) is a warn and a
/// born-retired pending future, never a dead window — the columns
/// speak `—` against the ring's carried news.
async fn raise_tabular_world(
    explicit_config: Option<&Path>,
    tee: &logging::RingTee,
    glyphs: &'static Glyphs,
) -> Result<
    (
        Client,
        Monitor,
        Pin<Box<dyn Stream<Item = Result<SseEvent, ClientError>> + Send>>,
    ),
    tui::Error,
> {
    let client = cli::connect(explicit_config).await?;
    tracing::info!("the daemon answers on {}", client.socket().display());
    tracing::info!("the logging window opens");
    let monitor = Monitor::raise_bare(&client, tee, glyphs).await?;
    let stats: Pin<Box<dyn Stream<Item = Result<SseEvent, ClientError>> + Send>> =
        match client.sse("/sse/stats").await {
            Ok(stream) => Box::pin(stream),
            Err(err) => {
                tracing::warn!("the stats stream did not open: {err}");
                Box::pin(tokio_stream::pending())
            }
        };
    Ok((client, monitor, stats))
}

/// The bare window (`necroproc tree`): [`run`]'s ritual exactly — the
/// alternate screen first (the splash, or the bare wash when the
/// intro is skipped, is the first paint), the reduced
/// raise running underneath it, the shell restored before any error
/// reads and on every exit — into [`bare::bare_window`]. No resize
/// seat: the seat exists for an aimed process's window, and a bare
/// window aims at nothing; no goodbye line: no bare key speaks to the
/// shutdown wire. The tree's stats stream is born retired — the tree
/// needs no telemetry ([`run_tabular`] is the subscribing twin).
pub async fn run_tree(
    capacity: usize,
    intro: bool,
    explicit_config: Option<&Path>,
    explicit_setting: Option<&Path>,
    glyphs: &'static Glyphs,
) -> Result<(), tui::Error> {
    let tee = logging::init_tui(capacity);
    // THE THEME'S BOOT INSTALL (the bare windows' own): the same
    // read-once leniency (the setting file detected owns it, the
    // yaml's `ui.theme` the legacy read beneath), the boot's mode
    // resolved through the same source chain — the splash the
    // palette's first reader. No dialog, no icon here — the bare
    // windows keep the boot's face. NO MIGRATION GLASS: the bare
    // windows prompt no more than the CLI verbs do.
    theme::install_boot(explicit_config, explicit_setting);
    // The screen comes up before anything waits on the daemon: raw
    // mode, the alternate screen, the mouse — the splash's canvas.
    enable_raw_mode().context(tui::IoSnafu {
        action: "enter raw mode",
    })?;
    execute!(
        std::io::stdout(),
        EnterAlternateScreen,
        crossterm::cursor::SetCursorStyle::BlinkingBar
    )
    .context(tui::IoSnafu {
        action: "enter the alternate screen",
    })?;
    execute!(std::io::stdout(), EnableMouseCapture).context(tui::IoSnafu {
        action: "take over the mouse wheel",
    })?;
    // The redraw watcher arms BEFORE the raise (as ever), so every
    // bump wakes the main loop from its first pass.
    let redraw = tee.redraw();

    let mut boot = Some(Box::pin(raise_bare_world(explicit_config, &tee, glyphs)));
    let mut terminal =
        Terminal::new(CrosstermBackend::new(std::io::stdout())).context(tui::IoSnafu {
            action: "start the renderer",
        })?;
    let raised = splash::stage(&mut terminal, &mut boot, intro, glyphs).await;
    let (raised_client, monitor) = match raised {
        Ok(pair) => pair,
        Err(err) => {
            // The splash yielded to a dead daemon: the shell goes
            // home before the error — main's line lands on the
            // ordinary terminal.
            restore_shell();
            return Err(err);
        }
    };
    // THE VERSION FACT: the bare window holds no RPC client (the
    // raised client drops with the raise); its `/health` answer rides
    // into the window as the version fact — the mismatch dialog's
    // subject.
    let daemon_version = raised_client.daemon_version().map(str::to_owned);
    drop(raised_client);

    let seat_token = Arc::new(parking_lot::Mutex::new(None));
    // THE SESSION LOOP: the version dialog's RESTART runs the boot
    // again (the splash over the returned glass, the fresh summon
    // landing matched), the ordinary endings break out quiet.
    let mut facts = bare::BareFacts {
        kind: bare::BareKind::Tree,
        stats: Box::pin(tokio_stream::pending()),
        daemon_version,
    };
    let mut monitor = monitor;
    let mut terminal = terminal;
    let outcome = loop {
        let ending =
            bare::bare_window(redraw.clone(), terminal, monitor, seat_token.clone(), facts).await;
        match ending {
            Ok(Ending::Goodbye(_)) => break Ok(()),
            Ok(Ending::Restart(glass)) => {
                terminal = glass;
                let mut boot = Some(Box::pin(raise_bare_world(explicit_config, &tee, glyphs)));
                let raised = splash::stage(&mut terminal, &mut boot, intro, glyphs).await;
                match raised {
                    Ok((client, raised_monitor)) => {
                        let version = client.daemon_version().map(str::to_owned);
                        drop(client);
                        monitor = raised_monitor;
                        facts = bare::BareFacts {
                            kind: bare::BareKind::Tree,
                            stats: Box::pin(tokio_stream::pending()),
                            daemon_version: version,
                        };
                    }
                    Err(err) => {
                        restore_shell();
                        return Err(err);
                    }
                }
            }
            Err(err) => break Err(err),
        }
    };
    // The shell gets its view back FIRST — the bare window's ending
    // is always quiet (no goodbye line rides out).
    restore_shell();
    outcome
}

/// The bare window (`necroproc tabular`): [`run_tree`]'s ritual
/// exactly — the same screen-first boot, the same reduced raise, the
/// same restore — into [`bare::bare_window`]'s TABLE face, with the
/// boot that grows the stats stream beside the raise (the stat
/// columns' telemetry; the tree never subscribed).
pub async fn run_tabular(
    capacity: usize,
    intro: bool,
    explicit_config: Option<&Path>,
    explicit_setting: Option<&Path>,
    glyphs: &'static Glyphs,
) -> Result<(), tui::Error> {
    let tee = logging::init_tui(capacity);
    // THE THEME'S BOOT INSTALL (the bare windows' own): the same
    // read-once leniency (the setting file detected owns it, the
    // yaml's `ui.theme` the legacy read beneath), the boot's mode
    // resolved through the same source chain — the splash the
    // palette's first reader. No dialog, no icon here — the bare
    // windows keep the boot's face. NO MIGRATION GLASS: the bare
    // windows prompt no more than the CLI verbs do.
    theme::install_boot(explicit_config, explicit_setting);
    // The screen comes up before anything waits on the daemon: raw
    // mode, the alternate screen, the mouse — the splash's canvas.
    enable_raw_mode().context(tui::IoSnafu {
        action: "enter raw mode",
    })?;
    execute!(
        std::io::stdout(),
        EnterAlternateScreen,
        crossterm::cursor::SetCursorStyle::BlinkingBar
    )
    .context(tui::IoSnafu {
        action: "enter the alternate screen",
    })?;
    execute!(std::io::stdout(), EnableMouseCapture).context(tui::IoSnafu {
        action: "take over the mouse wheel",
    })?;
    // The redraw watcher arms BEFORE the raise (as ever), so every
    // bump wakes the main loop from its first pass.
    let redraw = tee.redraw();

    let mut boot = Some(Box::pin(raise_tabular_world(explicit_config, &tee, glyphs)));
    let mut terminal =
        Terminal::new(CrosstermBackend::new(std::io::stdout())).context(tui::IoSnafu {
            action: "start the renderer",
        })?;
    let raised = splash::stage(&mut terminal, &mut boot, intro, glyphs).await;
    let (raised_client, monitor, stats) = match raised {
        Ok(triple) => triple,
        Err(err) => {
            // The splash yielded to a dead daemon: the shell goes
            // home before the error — main's line lands on the
            // ordinary terminal.
            restore_shell();
            return Err(err);
        }
    };
    // THE VERSION FACT: the bare window holds no RPC client (the
    // raised client drops with the raise); its `/health` answer rides
    // into the window as the version fact — the mismatch dialog's
    // subject.
    let daemon_version = raised_client.daemon_version().map(str::to_owned);
    drop(raised_client);

    let seat_token = Arc::new(parking_lot::Mutex::new(None));
    // THE SESSION LOOP: the version dialog's RESTART runs the boot
    // again (the splash over the returned glass, the fresh summon
    // landing matched), the ordinary endings break out quiet. The
    // re-raise re-subscribes the stats stream beside it (the raise's
    // own ritual).
    let mut facts = bare::BareFacts {
        kind: bare::BareKind::Table,
        stats,
        daemon_version,
    };
    let mut monitor = monitor;
    let mut terminal = terminal;
    let outcome = loop {
        let ending =
            bare::bare_window(redraw.clone(), terminal, monitor, seat_token.clone(), facts).await;
        match ending {
            Ok(Ending::Goodbye(_)) => break Ok(()),
            Ok(Ending::Restart(glass)) => {
                terminal = glass;
                let mut boot = Some(Box::pin(raise_tabular_world(explicit_config, &tee, glyphs)));
                let raised = splash::stage(&mut terminal, &mut boot, intro, glyphs).await;
                match raised {
                    Ok((client, raised_monitor, raised_stats)) => {
                        let version = client.daemon_version().map(str::to_owned);
                        drop(client);
                        monitor = raised_monitor;
                        facts = bare::BareFacts {
                            kind: bare::BareKind::Table,
                            stats: raised_stats,
                            daemon_version: version,
                        };
                    }
                    Err(err) => {
                        restore_shell();
                        return Err(err);
                    }
                }
            }
            Err(err) => break Err(err),
        }
    };
    // The shell gets its view back FIRST — the bare window's ending
    // is always quiet (no goodbye line rides out).
    restore_shell();
    outcome
}

/// The shell gets its view back no matter how the window ended; after
/// a vanished terminal even the restore fails — best effort from here
/// on. The wheel goes with the screen: the terminal's own scroll-back
/// resumes where the window took it over. attach shares the one
/// restore law. THE SHAPE rides it too: the boots armed the cursor
/// blinking-bar (the search mode's real caret — the claim shows it,
/// ratatui hides it every frame that claims none; the freeze
/// round-trip leaves the shape armed, the freeze page claiming no
/// cursor) and the restore hands the default back.
pub(crate) fn restore_shell() {
    let _ = execute!(
        std::io::stdout(),
        LeaveAlternateScreen,
        DisableMouseCapture,
        crossterm::cursor::SetCursorStyle::DefaultUserShape
    );
    let _ = disable_raw_mode();
    let _ = std::io::Write::flush(&mut std::io::stdout());
}
