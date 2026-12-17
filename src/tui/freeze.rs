//! The freeze — the window's hardcopy. You cannot
//! select text on the alternate screen, so `z` leaves it — raw mode
//! off, the main screen back, the mouse handed to the terminal — and
//! prints THIS page: the chosen process's pane exactly as the pane
//! renders it ([`super::term::window_start`]'s anchor law), framed by
//! a separator and closed with the re-entry hint. The pane's top/bottom
//! borders keep the pane free of side junk, so every line here is the
//! child's output, selection-ready.
//!
//! The page is ANSI-styled — the child's colors ARE necroproc's colors
//! (the styled-chrome passthrough rule the CLI and the pane already
//! speak) —
//! while the copied text stays clean: escape sequences live in the
//! stream, the terminal's clipboard takes the plain characters. The
//! writer mirrors vt100's own basic capture semantics (SGR diffs
//! between style runs, colored blanks styled, trailing blanks skipped,
//! wide glyphs one step over two columns) but owns the bytes outright,
//! windowed to the pane's rows and columns — vt100's capture API
//! speaks whole visible screens, and the page must speak the
//! operator's window.
//!
//! The key mechanics live in the window loop ([`super`]): `z` enters,
//! every keypress re-enters the coven (alt screen, raw mode, mouse), and SSE
//! consumption never pauses — the parsers keep eating bytes while the
//! page is out, so the redraw on re-entry is current. The hardcopy
//! lifts the visible pane only; a full-scrollback dump stays backlogged.

use jiff::Timestamp;
use snafu::ResultExt as _;
use vt100::Parser;

use crate::error::tui;
use crate::util::time::epoch_ms;
use crate::util::time::iso8601_utc;
use crate::wire::ProcessSummary;

use super::session::Session;

/// The hint's exact words — the plan's phrase, the page's last line.
pub(super) const REENTER_HINT: &str = "press any key to re-enter the coven";

/// The freeze handover: raw mode off, main screen, the mouse handed
/// back with the page printed — and only the painting pauses (the
/// gate reads `state.frozen` below). The keyboard's rite and the
/// hint click's own — the same dance either way, the loop's two
/// dispatch arms sharing it.
pub(super) fn hand_over_to_freeze(page: &str, state: &mut Session) -> Result<(), tui::Error> {
    crossterm::terminal::disable_raw_mode().context(tui::IoSnafu {
        action: "leave raw mode for the freeze page",
    })?;
    crossterm::execute!(
        std::io::stdout(),
        crossterm::terminal::LeaveAlternateScreen,
        crossterm::event::DisableMouseCapture,
        crossterm::cursor::Show
    )
    .context(tui::IoSnafu {
        action: "leave the alternate screen for the freeze page",
    })?;
    print!("{page}");
    std::io::Write::flush(&mut std::io::stdout()).context(tui::IoSnafu {
        action: "print the freeze page",
    })?;
    state.frozen = true;
    Ok(())
}

/// The reset that frames the page: the body carries SGR diffs between
/// style runs but never begins or ends with a reset (vt100's own
/// capture doc names the law), so the separator and the hint carry
/// their own.
const RESET: &str = "\x1b[0m";

/// The page: separator, the pane's ANSI rows, the hint. `body_rows` ×
/// `body_cols` is the pane's size — the caller's truth (the window
/// loop owns [`super::CHROME_ROWS`] and the terminal's live size), so
/// the hardcopy is always exactly the window the operator was looking
/// at, scrolled seat included.
pub(super) fn page(
    parser: &Parser,
    summary: &ProcessSummary,
    body_rows: u16,
    body_cols: u16,
) -> String {
    let screen = parser.screen();
    let mut out = String::new();

    // The page owns the real screen while it is out: clear and home
    // before anything prints, so a second dump never shares rows with
    // the last one's leftovers (or the shell's scroll-behind). The
    // capture-anchor law's no-absolute-CUP rule governs replayed
    // streams — this page is a one-shot print on OUR screen, and
    // nothing continues after it until the coven is re-entered.
    out.push_str("\x1b[2J\x1b[H");

    // The separator: the process's name, the last spawn attempt's
    // instant (the separator's ISO-8601 UTC, computed from the
    // snapshot's uptime — the daemon's only spawn-time fact, so a
    // process with no live attempt carries no stamp), and the
    // scrollback seat (`offset/capacity` — `0` names the live tail).
    // NOTHING else: no state, no pid, no preset — the dump is the
    // child's output, not the strip.
    out.push_str(RESET);
    out.push_str("─── ");
    out.push_str(&summary.name.to_string());
    if let (Some(up), Some(now)) = (summary.uptime_ms, epoch_ms(Timestamp::now()))
        && let Some(spawned) = now
            .checked_sub(up)
            .and_then(|ms| i64::try_from(ms).ok())
            .and_then(|ms| Timestamp::from_millisecond(ms).ok())
    {
        out.push_str(" · spawned ");
        out.push_str(&iso8601_utc(spawned));
    }
    out.push_str(&format!(
        " · scrollback {}/{}\n",
        screen.scrollback(),
        screen.scrollback_capacity()
    ));

    // The pane's rows, one line each — the hardcopy of the window the
    // operator was looking at, live tail or scrolled seat alike.
    let start = super::term::window_start(screen, body_rows);
    let mut style = Style::default();
    for row in 0..body_rows {
        let mut line = String::new();
        let mut blanks = 0usize;
        let mut col = 0u16;
        while col < body_cols {
            // Past the child's viewport (a pane taller or wider than
            // the screen): the rest of the row is blank, like the
            // renderer's skipped cells.
            let Some(cell) = screen.cell(start + row, col) else {
                break;
            };
            let advance = if cell.is_wide() { 2 } else { 1 };
            let next = Style::of(cell);
            if next.is_default() && !cell.has_contents() {
                // A default blank: held, not printed — trailing
                // blanks die, leading ones ride the next run.
                blanks += 1;
            } else {
                line.push_str(&" ".repeat(blanks));
                blanks = 0;
                line.push_str(&next.diff(&style));
                style = next;
                // A colored blank still earns its escape: the style
                // moved, the space carries it.
                line.push_str(if cell.has_contents() {
                    cell.contents()
                } else {
                    " "
                });
            }
            col += advance;
        }
        // The hardcopy stair: every pane row is one printed line,
        // separated by LF (the page prints to a cooked terminal — the
        // driver maps LF to CRLF).
        out.push_str(&line);
        out.push('\n');
    }

    out.push_str(RESET);
    out.push_str(REENTER_HINT);
    out.push_str(RESET);
    out.push('\n');
    out
}

/// One cell's presentation, read off vt100's public getters — the same
/// vocabulary the pane's [`super::term::PaneCell`] mapping reads. The
/// SGR diff is ours to emit: vt100's own `Attrs` writer needs its
/// internal `Attrs` value, and no public getter returns one.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Style {
    fg: vt100::Color,
    bg: vt100::Color,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
}

impl Style {
    fn of(cell: &vt100::Cell) -> Self {
        Self {
            fg: cell.fgcolor(),
            bg: cell.bgcolor(),
            bold: cell.bold(),
            dim: cell.dim(),
            italic: cell.italic(),
            underline: cell.underline(),
            inverse: cell.inverse(),
        }
    }

    /// `true` when nothing about the presentation speaks — a
    /// default-styled blank.
    fn is_default(self) -> bool {
        self == Self::default()
    }

    /// The SGR sequence moving FROM `prev` TO `self`: one escape with
    /// every changed parameter, attributes first, then foreground,
    /// then background. An all-off move collapses to the reset.
    fn diff(self, prev: &Self) -> String {
        let mut params: Vec<String> = Vec::new();
        if self.bold != prev.bold {
            params.push(if self.bold { "1" } else { "22" }.to_owned());
        }
        if self.dim != prev.dim {
            params.push(if self.dim { "2" } else { "22" }.to_owned());
        }
        if self.italic != prev.italic {
            params.push(if self.italic { "3" } else { "23" }.to_owned());
        }
        if self.underline != prev.underline {
            params.push(if self.underline { "4" } else { "24" }.to_owned());
        }
        if self.inverse != prev.inverse {
            params.push(if self.inverse { "7" } else { "27" }.to_owned());
        }
        if self.fg != prev.fg {
            params.push(color_param(self.fg, true));
        }
        if self.bg != prev.bg {
            params.push(color_param(self.bg, false));
        }
        if params.is_empty() {
            return String::new();
        }
        if self.is_default() {
            return RESET.to_owned();
        }
        format!("\x1b[{}m", params.join(";"))
    }
}

/// One SGR parameter for a vt100 color: the 8 base hues as the classic
/// codes, the bright 8 as their aixterm aliases, indexed beyond 16
/// through the 256-palette escape, and truecolor as the full `38;2` —
/// the pane's passthrough rule (the child's colors ARE necroproc's
/// colors), never a downscale. `39`/`49` hand the color back to the
/// terminal default.
fn color_param(color: vt100::Color, foreground: bool) -> String {
    let base = if foreground { 30 } else { 40 };
    let bright = if foreground { 90 } else { 100 };
    let deep = if foreground { "38" } else { "48" };
    let reset = if foreground { "39" } else { "49" };
    match color {
        vt100::Color::Default => reset.to_owned(),
        vt100::Color::Idx(i) if i < 8 => (base + i).to_string(),
        vt100::Color::Idx(i) if i < 16 => (bright + (i - 8)).to_string(),
        vt100::Color::Idx(i) => format!("{deep};5;{i}"),
        vt100::Color::Rgb(r, g, b) => format!("{deep};2;{r};{g};{b}"),
    }
}

#[cfg(test)]
mod tests {
    use super::page;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::wire::ProcessSummary;
    use vt100::Parser;

    /// A parser with `lines` printed from the top, `\r\n`-separated,
    /// cursor resting at the end of the last line — the tests' screen
    /// factory. Scrollback capacity rides the argument.
    fn parser(rows: u16, cols: u16, scrollback: usize, lines: &[String]) -> Parser {
        let mut parser = Parser::new(
            rows.try_into().expect("test rows fit"),
            cols.try_into().expect("test cols fit"),
            scrollback,
        );
        parser.process(lines.join("\r\n").as_bytes());
        parser
    }

    /// `line N` for N in `range` — the multi-line screens' factory.
    fn lines(range: std::ops::RangeInclusive<u16>) -> Vec<String> {
        range.map(|i| format!("line {i}")).collect()
    }

    /// The page's second line and onward — the body the tests inspect
    /// (everything after the separator).
    fn body(page: &str) -> &str {
        page.split_once('\n').expect("the separator is a line").1
    }

    /// The tests' summary: `monk`, no live attempt. Callers stamp
    /// `uptime_ms` when the spawn instant matters.
    fn summary() -> ProcessSummary {
        ProcessSummary {
            name: ProcessName::new("monk"),
            state: State::Idle,
            health: crate::entity::Health::None,
            geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
            },
            pid: None,
            uptime_ms: None,
            restarts: 0,
            last_death: None,
            pinned: false,
            active_preset: None,
            default_pin_preset: PresetName::new("default"),
            default_dep_preset: PresetName::new("default"),
            presets: vec![crate::wire::PresetSummary {
                name: PresetName::new("default"),
                depends_on: Vec::new(),
                deferred: false,
            }],
            depends_on: Vec::new(),
            cyclic: Vec::new(),
            deferred: false,
            cwd: None,
        }
    }

    #[test]
    fn the_page_frames_the_pane_with_name_scrollback_and_hint() {
        let parser = parser(6, 20, 1000, &[String::from("hello")]);
        let page = page(&parser, &summary(), 4, 20);
        assert!(
            page.starts_with("\x1b[2J\x1b[H\x1b[0m─── monk "),
            "the clean page, framed name: {page:?}"
        );
        assert!(
            page.contains(" · scrollback 0/1000\n"),
            "the seat: {page:?}"
        );
        assert!(page.contains("press any key to re-enter the coven"));
        assert!(page.contains("hello"), "the body holds the row");
    }

    #[test]
    fn an_alive_process_stamps_the_spawn_instant_in_iso8601_utc() {
        let mut alive = summary();
        alive.uptime_ms = Some(5_000);
        let parser = parser(6, 20, 1000, &[String::from("hello")]);
        let page = page(&parser, &alive, 4, 20);
        let stamped = page
            .split_once(" · spawned ")
            .expect("the separator carries the stamp")
            .1;
        assert!(
            stamped.starts_with("20") && stamped.contains("Z · scrollback"),
            "an ISO-8601 UTC instant: {stamped:?}"
        );
    }

    #[test]
    fn an_idle_process_carries_no_stamp() {
        let parser = parser(6, 20, 1000, &[String::from("hello")]);
        let page = page(&parser, &summary(), 4, 20);
        assert!(
            !page.contains("spawned"),
            "no live attempt, no stamp: {page:?}"
        );
    }

    #[test]
    fn the_dump_holds_the_panes_window_not_the_whole_screen() {
        // Ten lines spill a 6-row screen (five rows of history); a
        // 3-row pane, anchored at the cursor's bottom, opens on the
        // last lines — the early rows are above the window, the
        // anchor law the renderer and the dump share.
        let parser = parser(6, 20, 1000, &lines(1..=10));
        let page = page(&parser, &summary(), 3, 20);
        assert!(page.contains("line 10"), "the cursor's line: {page:?}");
        assert!(page.contains("line 8"), "the window's oldest rows");
        assert!(
            !page.contains("line 1\n"),
            "above the window, out of the dump: {page:?}"
        );
    }

    #[test]
    fn a_scrolled_pane_hardcopies_the_scrolled_seat() {
        let mut parser = parser(6, 20, 1000, &lines(1..=10));
        parser.screen_mut().set_scrollback(2);
        let page = page(&parser, &summary(), 3, 20);
        assert!(
            page.contains(" · scrollback 2/1000\n"),
            "the seat is named: {page:?}"
        );
        // Offset 2 seats the view two rows up: the pane's three rows
        // are the seat's oldest content — lines 3..5 — and both the
        // deeper history and the live tail stay out of the dump.
        assert!(page.contains("line 3"), "the seat's oldest rows");
        assert!(page.contains("line 5"), "the seat's newest rows");
        assert!(!page.contains("line 6"), "below the pane: {page:?}");
        assert!(
            !page.contains("line 10\n"),
            "the live tail is below the seat: {page:?}"
        );
    }

    #[test]
    fn styled_bytes_survive_the_dump() {
        let mut parser = parser(6, 20, 1000, &[]);
        parser.process(b"\x1b[31mred\x1b[0m plain\r\n");
        let page = page(&parser, &summary(), 4, 20);
        assert!(page.contains("\x1b[31m"), "the red rides: {page:?}");
        // The reset between style runs is the faithful shape — the
        // text is separated by it, not lost.
        assert!(
            page.contains("\x1b[31mred\x1b[0m plain"),
            "the text rides, runs apart: {page:?}"
        );
    }

    #[test]
    fn bold_and_color_ride_one_sgr_run() {
        let mut parser = parser(6, 20, 1000, &[]);
        parser.process(b"\x1b[1;31mloud\x1b[0m\r\n");
        let page = page(&parser, &summary(), 4, 20);
        assert!(
            page.contains("\x1b[1;31m"),
            "one escape, both parameters: {page:?}"
        );
    }

    #[test]
    fn a_truecolor_cell_rides_the_256_palette_escape() {
        let mut parser = parser(6, 20, 1000, &[]);
        parser.process(b"\x1b[38;2;12;34;56mdeep\x1b[0m\r\n");
        let page = page(&parser, &summary(), 4, 20);
        assert!(
            page.contains("\x1b[38;2;12;34;56m"),
            "truecolor passes through, the pane's law: {page:?}"
        );
    }

    #[test]
    fn wide_glyphs_take_two_columns_and_one_step() {
        let mut parser = parser(6, 20, 1000, &[]);
        parser.process("你a".as_bytes());
        let page = page(&parser, &summary(), 4, 20);
        assert!(page.contains("你a"), "contiguous, no gap: {page:?}");
        let body_line = body(&page).lines().next().expect("a body line");
        assert_eq!(body_line, "你a", "trailing blanks trimmed: {body_line:?}");
    }

    #[test]
    fn leading_blanks_ride_and_trailing_blanks_die() {
        let parser = parser(6, 20, 1000, &[String::from("  x")]);
        let page = page(&parser, &summary(), 4, 20);
        let body_line = body(&page).lines().next().expect("a body line");
        assert_eq!(body_line, "  x", "indented text stays indented");
    }

    #[test]
    fn a_colored_blank_keeps_its_style() {
        let mut parser = parser(6, 20, 1000, &[]);
        // A red space: no contents, a style that must survive.
        parser.process(b"\x1b[41m \x1b[0m|\r\n");
        let page = page(&parser, &summary(), 4, 20);
        assert!(
            page.contains("\x1b[41m "),
            "the space carries the red: {page:?}"
        );
    }

    #[test]
    fn a_pane_taller_than_the_screen_takes_blank_lines() {
        let parser = parser(6, 20, 1000, &[String::from("hello")]);
        // Eight requested rows on a 6-row screen: the two past the
        // viewport print as bare lines, the way the renderer skips.
        let page = page(&parser, &summary(), 8, 20);
        assert!(page.contains("hello"));
        assert_eq!(
            page.lines().count(),
            8 + 2,
            "8 body rows + separator + hint"
        );
    }
}
