//! `attach <name>` — the minimal viewer. Its own file since 129 (the
//! thousand-line law was in sight in `mod.rs`), and since 129 on the
//! same seat as the monitor's panes: ONE thread owns the terminal, and
//! the viewer asks it for each frame.

use std::io::stdout;
use std::path::Path;
use std::sync::Arc;

use crossterm::event::EnableMouseCapture;
use crossterm::event::Event;
use crossterm::event::EventStream;
use crossterm::event::KeyCode;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyModifiers;
use crossterm::execute;
use crossterm::terminal::EnterAlternateScreen;
use crossterm::terminal::enable_raw_mode;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::prelude::Widget;
use snafu::prelude::*;
use tokio_stream::StreamExt;
use tui_term::widget::PseudoTerminal;

use super::Error;
use super::IoSnafu;
use super::connect;
use super::warn_version_mismatch;
use crate::error::client::StreamEndedSnafu;
use crate::rpc;
use crate::screen::terminals::Terminals;
use crate::tui::Pane;
use crate::tui::PaneScreen;
use crate::tui::restore_shell;
use crate::tui::wheel_delta;
use crate::wire::ScreenGeometry;

/// `attach <name>` — the minimal viewer: raw mode + the alternate
/// screen, a LOCAL terminal on a seat of its own seeded by the same
/// snapshot (the replayable ANSI lands in its scrollback), live chunks
/// feeding it — the monitor pane's client-side model, through the same
/// seat. tui-term's `PseudoTerminal` fullscreen, NO chrome: no rules,
/// no horde, no footer — the widget alone. The wheel scrolls the
/// terminal's history (the monitor's exact math, the owner's); `q` and
/// ctrl-c end the viewer. No stdin FORWARDING ever — the viewer stays
/// read-only to the child; the LOCAL keys are the viewer's own. The
/// daemon's server-side screen size is the summon truth (no seat, no
/// PTY resize — tail holds the seat, attach never asks); a client-side
/// resize just redraws.
pub async fn attach(name: String, config: Option<&Path>) -> Result<(), Error> {
    let client = connect(config).await?;
    let name = super::workspace::one(&client, name).await?;
    warn_version_mismatch(&client, config, &format!("attach {name}"));
    // Subscribe BEFORE entering the alternate screen: a 404 for an
    // unknown name must fail on the ordinary terminal, with the ordinary
    // error line. The output stream carries the recovery: attach's
    // terminal is reset on every reset, the new body's snapshot
    // re-seeds it.
    let target = super::request_target(&client, &name).await?;
    let name = target.operand.as_str();
    let mut stream = client.output_frames(name).await?;
    let route = stream.route().to_owned();
    // The daemon's server-side screen size is the summon truth: the
    // terminal is its exact shape — the same law the monitor's panes
    // wear (a client screen indistinguishable from the server's).
    let geometry: ScreenGeometry = client
        .get_json(&format!("/screen?process={}", crate::wire::encoded(name)))
        .await?;
    let terminals = Arc::new(Terminals::spawn());
    let pane = Pane::birth(&terminals, &geometry);

    // The TUI's ritual — raw mode, the alternate screen, the mouse
    // wheel. Every fallible step stays on the ordinary terminal.
    enable_raw_mode().context(IoSnafu)?;
    execute!(stdout(), EnterAlternateScreen, EnableMouseCapture).context(IoSnafu)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout())).context(IoSnafu)?;

    let mut events = EventStream::new();
    let outcome = view(&mut stream, &route, &pane, &mut terminal, &mut events).await;
    // The shell gets its view back no matter how the vision ended; after
    // a broken pipe even the restore fails — best effort from here on.
    restore_shell();
    match outcome {
        Ok(()) => {
            eprintln!("detached");
            Ok(())
        }
        Err(err) => Err(err),
    }
}

/// The viewer's loop: draw the pane fullscreen, then wait on the three
/// wakes — a fed frame (the snapshot seeds, live bytes continue; drawn
/// next pass), a local event (the wheel scrolls, `q` and ctrl-c quit, a
/// resize redraws), or the signal. The terminal is the owner's, alone
/// on its thread; this loop only hands it bytes and asks for frames —
/// no lock, as when a parser of its own was the loop's.
async fn view(
    stream: &mut rpc::output::OutputStream,
    route: &str,
    pane: &Pane,
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    events: &mut EventStream,
) -> Result<(), Error> {
    loop {
        terminal
            .draw(|frame| {
                let area = frame.area();
                let window = pane.window();
                let screen = PaneScreen::new(&window, area.height, area.width);
                PseudoTerminal::new(&screen).render(area, frame.buffer_mut());
            })
            .context(IoSnafu)?;
        tokio::select! {
            frame = stream.next() => {
                let Some(item) = frame else {
                    return Err(StreamEndedSnafu {
                        route: route.to_owned(),
                    }
                    .build()
                    .into());
                };
                match item? {
                    rpc::output::Output::Feed(bytes) => {
                        pane.feed(bytes);
                    }
                    rpc::output::Output::Reset => {
                        // THE GAP: the daemon dropped the body and its
                        // recovery reopened it — the terminal is reset
                        // on its owner (the engine's own `reset()`, the
                        // cap re-asked, 129.7) and the new body's
                        // snapshot re-seeds it; the loop's top redraws.
                        pane.reset();
                    }
                }
            }
            maybe_event = events.next() => {
                match maybe_event {
                    Some(Ok(Event::Key(key))) if key.kind == KeyEventKind::Press => {
                        if key.code == KeyCode::Char('q')
                            || (key.code == KeyCode::Char('c')
                                && key.modifiers.contains(KeyModifiers::CONTROL))
                        {
                            return Ok(());
                        }
                    }
                    Some(Ok(Event::Mouse(mouse))) => {
                        if let Some(delta) = wheel_delta(mouse.kind) {
                            // The wheel's math is the owner's — the
                            // monitor's exact math.
                            pane.scroll(delta);
                        }
                    }
                    // A resize redraws (the loop top); every other
                    // gesture is nobody's.
                    Some(Ok(_)) => {}
                    // The event source died — detach quietly.
                    _ => return Ok(()),
                }
            }
            _ = tokio::signal::ctrl_c() => return Ok(()),
        }
    }
}
