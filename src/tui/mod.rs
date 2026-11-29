//! The TUI scrying glass (ratatui + tui-term), phases 14–21. Landed: the
//! logging window (14) and the daemon connection (15 — the §12 story
//! reused whole: discovery, retry/backoff, auto-summon, before the
//! alternate screen so a failed ritual fails on the ordinary terminal).
//! Next: the read-only monitor (16), copy mode (17), controls (18–20),
//! and styling (21).
//!
//! Screen law (§13): everything happens on the **alternate screen**
//! under raw mode, restored on every exit path — quit, key, or error —
//! so a failed vision never strands the shell. The loop is a tokio
//! select: crossterm's [`EventStream`] for keys and resizes, a tick for
//! redraws that only fresh log lines need (the ring grows without
//! events of its own). Every iteration redraws, which makes resize
//! handling free.
//!
//! Boundary (§12/13.4): the styled chrome stream wraps ONLY the CLI's
//! line writes. The TUI owns its screen — ratatui renders cells
//! straight to the alternate screen and the logging pane's ring holds
//! ANSI-free text by construction — so nothing here rides anstream, and
//! nothing the TUI prints can ever be mistaken for PTY passthrough.

use std::io::Stdout;
use std::path::Path;
use std::time::Duration;

use crossterm::event::Event;
use crossterm::event::EventStream;
use crossterm::event::KeyEventKind;
use crossterm::event::KeyModifiers;
use crossterm::execute;
use crossterm::terminal::EnterAlternateScreen;
use crossterm::terminal::LeaveAlternateScreen;
use crossterm::terminal::disable_raw_mode;
use crossterm::terminal::enable_raw_mode;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Block;
use ratatui::widgets::Borders;
use ratatui::widgets::Paragraph;
use snafu::ResultExt;
use tokio_stream::StreamExt;
use tracing::Level;
use unicode_truncate::UnicodeTruncateStr;

use crate::cli;
use crate::config;
use crate::error::tui;
use crate::util::logging;
use crate::util::logging::DEFAULT_RING_CAPACITY;
use crate::util::logging::LogLine;
use crate::util::logging::RingTee;

/// The redraw cadence: fresh log lines arrive from tracing calls in this
/// process, so a quarter-second pane refresh is instantaneous at human
/// pace and costs one string clone per tick (bounded by the ring).
const TICK: Duration = Duration::from_millis(250);

/// The ceiling of the valid capacity range: a fat-fingered knob must not
/// eat the machine. Above it every layer falls through to the default.
const RING_CAPACITY_CEILING: usize = 1_000_000;

/// The ring capacity resolution (phase 14 amendment) — the same §10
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

/// The config layer of [`resolve_capacity`]: the same §10 search the
/// boot uses, read for `ui.ring_capacity` only; any failure means the
/// layer is absent.
fn read_config_capacity(explicit_config: Option<&Path>) -> Option<usize> {
    let path = config::resolve_path(explicit_config);
    if !path.exists() {
        return None;
    }
    config::read_ui_ring_capacity(&path).unwrap_or(None)
}

/// The logging window (phases 14–15): connect to the daemon on the §12
/// story's terms, install the ring tee at the resolved capacity, run the
/// event loop until `q` or ctrl-c, and restore the shell no matter how
/// the vision ends. The order is load-bearing: the ring installs FIRST
/// (everything this process does from here — the connect ritual
/// included — is the window's own story and belongs in the pane), the
/// connect runs BEFORE the alternate screen (the `attach` rule: a failed
/// ritual — no daemon, an unparsable config — fails on the ordinary
/// terminal, where `main`'s styled error line is readable), and errors
/// leave with the screen already restored. The pane title names the
/// bound it installed (§10's chain: the knob's winner is always on
/// screen), and the body names the socket it found.
pub async fn run(capacity: usize, explicit_config: Option<&Path>) -> Result<(), tui::Error> {
    let tee = logging::init_tui(capacity);
    let client = cli::connect(explicit_config).await?;
    tracing::info!("the daemon answers on {}", client.socket().display());
    tracing::info!("the logging window opens");

    enable_raw_mode().context(tui::IoSnafu {
        action: "enter raw mode",
    })?;
    execute!(std::io::stdout(), EnterAlternateScreen).context(tui::IoSnafu {
        action: "enter the alternate screen",
    })?;

    let outcome = window(&tee).await;

    // The shell gets its view back no matter how the window ended; after
    // a vanished terminal even the restore fails — best effort from here
    // on, exactly like `attach`.
    let _ = execute!(std::io::stdout(), LeaveAlternateScreen);
    let _ = disable_raw_mode();
    let _ = std::io::Write::flush(&mut std::io::stdout());
    outcome
}

/// The window proper: one terminal, one select loop. Kept separate from
/// [`run`] so the restore sequencing lives in exactly one place.
async fn window(tee: &RingTee) -> Result<(), tui::Error> {
    let backend = CrosstermBackend::new(std::io::stdout());
    let mut terminal = Terminal::new(backend).context(tui::IoSnafu {
        action: "start the renderer",
    })?;
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(TICK);

    loop {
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
                    Some(Event::Key(key)) if key.kind == KeyEventKind::Press => match key.code {
                        crossterm::event::KeyCode::Char('q') => break,
                        // Raw mode swallows the terminal's own SIGINT;
                        // ctrl-c stays the reflex exit.
                        crossterm::event::KeyCode::Char('c')
                            if key.modifiers.contains(KeyModifiers::CONTROL) =>
                        {
                            break
                        }
                        _ => {}
                    },
                    // Resizes and every other event redraw below.
                    _ => {}
                }
            }
            _ = tick.tick() => {}
        }
        draw(&mut terminal, tee).context(tui::IoSnafu {
            action: "draw the pane",
        })?;
    }
    // The farewell rides one last frame — and at DEBUG it doubles as the
    // severity-styling canary: it only reaches the ring under
    // `RUST_LOG=debug`, and it renders dim.
    tracing::debug!("the logging window closes");
    draw(&mut terminal, tee).context(tui::IoSnafu {
        action: "draw the farewell frame",
    })?;
    Ok(())
}

/// The severity palette: the 13.4 role semantics, spoken in ratatui
/// styles — alarms red+bold (`error`), warnings yellow (the transit
/// yellow of a message that is not yet a failure), the common INFO case
/// speaks uncolored, and DEBUG/TRACE recede dim. Roles, not surfaces:
/// phase 21's theming revises this one function.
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
/// passthrough to phase 16's vt100 monitor). Ring text is ANSI-free by
/// construction (the 13.4 boundary), so cell widths are trustworthy.
fn wrap_chunks<'a>(text: &'a str, width: u16) -> Vec<&'a str> {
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

/// The pane's body: the ring's tail as pre-wrapped rows, newest at the
/// bottom. The view is a contiguous suffix of the ring — older lines
/// drop whole rather than break the story — with one concession: a
/// newest line longer than the pane shows its LAST rows, the way a
/// terminal at the bottom does, so the event being watched is never
/// fully hidden. Wrapping means one log line can occupy several rows;
/// accounting rides [`wrap_chunks`], never a prediction.
fn tail_rows<'a>(lines: &'a [LogLine], view: usize, width: u16) -> Vec<Line<'a>> {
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

/// One frame: the ring's tail as the pane body, newest at the bottom,
/// each line styled by its severity and wrapped into the pane's width —
/// nothing clips. The pane follows the tail by construction — the body
/// is the last rows that fit — so the view shows what just happened even
/// once the ring holds more than a screenful. No scrolling yet: that is
/// the monitor's `f`/PgUp/PgDn territory (§13, phase 16+); the window
/// quits with `q` and nothing else is mapped.
fn draw(terminal: &mut Terminal<CrosstermBackend<Stdout>>, tee: &RingTee) -> std::io::Result<()> {
    terminal
        .draw(|frame| {
            let area = frame.area();
            let lines = tee.lines();
            let view = area.height.saturating_sub(2) as usize;
            let width = area.width.saturating_sub(2);
            let body = tail_rows(&lines, view, width);
            let pane = Paragraph::new(body).block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(format!(" logging (capacity {}) ", tee.capacity()))
                    .title_bottom(Line::from(" q quit ").right_aligned()),
            );
            frame.render_widget(pane, area);
        })
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use ratatui::style::Color;
    use ratatui::style::Modifier;
    use ratatui::style::Style;

    use super::parse_capacity;
    use super::pick;
    use super::severity_style;
    use super::tail_rows;
    use super::wrap_chunks;
    use crate::util::logging::DEFAULT_RING_CAPACITY;
    use crate::util::logging::LogLine;
    use tracing::Level;

    fn log(text: &str) -> LogLine {
        LogLine {
            level: Level::INFO,
            text: text.to_owned(),
        }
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
        // The 13.4 role semantics in ratatui clothes: alarms loud,
        // warnings the message-yellow, INFO uncolored, the quiet tail
        // dim.
        let error = severity_style(Level::ERROR);
        assert_eq!(error.fg, Some(Color::Red.into()));
        assert!(error.add_modifier.contains(Modifier::BOLD));

        assert_eq!(severity_style(Level::WARN).fg, Some(Color::Yellow.into()));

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
}
