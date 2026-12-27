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
//! writer mirrors the old basic capture's semantics (SGR diffs between
//! style runs, colored blanks styled, trailing blanks skipped, wide
//! glyphs one step over two columns) but owns the bytes outright,
//! windowed to the pane's rows and columns — and since 129 it reads
//! them off the pane's owned window ([`crate::screen::Window`]), the
//! same frame the renderer draws: a pane and its hardcopy can never
//! disagree.
//!
//! The key mechanics live in the window loop ([`super`]): `z` enters,
//! every keypress re-enters the coven (alt screen, raw mode, mouse), and SSE
//! consumption never pauses — the parsers keep eating bytes while the
//! page is out, so the redraw on re-entry is current. The hardcopy
//! lifts the visible pane or the visible sections of a frozen search.

use jiff::Timestamp;
use snafu::ResultExt as _;

use crate::error::tui;
use crate::screen::Cell;
use crate::screen::Paint;
use crate::screen::Window;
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
    state.floating.clear();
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
    window: &Window,
    summary: &ProcessSummary,
    body_rows: u16,
    body_cols: u16,
) -> String {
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
    // scrollback seat (`offset/rows held` — `0` names the live tail;
    // the engine keeps a byte budget, so the rows it holds are the
    // only depth there is, 129.4). NOTHING else: no state, no pid, no
    // preset — the dump is the child's output, not the strip.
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
        window.offset(),
        window.history()
    ));

    // The pane's rows, one line each — the hardcopy of the window the
    // operator was looking at, live tail or scrolled seat alike.
    body(out, window, body_rows, body_cols)
}

pub(super) fn results(window: &Window, title: &str, rows: u16, cols: u16) -> String {
    body(
        format!("\x1b[2J\x1b[H{RESET}─── {title}\n"),
        window,
        rows,
        cols,
    )
}

fn body(mut out: String, window: &Window, body_rows: u16, body_cols: u16) -> String {
    let start = super::term::window_start(window, body_rows);
    let mut style = Style::default();
    for row in 0..body_rows {
        let mut line = String::new();
        let mut blanks = 0usize;
        let mut col = 0u16;
        while col < body_cols {
            // Past the child's viewport (a pane taller or wider than
            // the screen): the rest of the row is blank, like the
            // renderer's skipped cells.
            let Some(cell) = window.cell(start + row, col) else {
                break;
            };
            let advance = if cell.wide() { 2 } else { 1 };
            let next = Style::of(cell);
            if next.is_default() && !cell.has_text() {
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
                line.push_str(if cell.has_text() { cell.text() } else { " " });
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

/// One cell's presentation, read off the owned window's cell — the
/// same vocabulary the pane's mapping reads ([`super::term`]). The SGR
/// diff is ours to emit.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Style {
    fg: Paint,
    bg: Paint,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
}

impl Style {
    fn of(cell: &Cell) -> Self {
        Self {
            fg: cell.fg(),
            bg: cell.bg(),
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

/// One SGR parameter for a colour: the 8 base hues as the classic
/// codes, the bright 8 as their aixterm aliases, indexed beyond 16
/// through the 256-palette escape, and truecolor as the full `38;2` —
/// the pane's passthrough rule (the child's colors ARE necroproc's
/// colors), never a downscale. `39`/`49` hand the color back to the
/// terminal default.
fn color_param(paint: Paint, foreground: bool) -> String {
    let base = if foreground { 30 } else { 40 };
    let bright = if foreground { 90 } else { 100 };
    let deep = if foreground { "38" } else { "48" };
    let reset = if foreground { "39" } else { "49" };
    match paint {
        Paint::Default => reset.to_owned(),
        Paint::Idx(i) if i < 8 => (base + i).to_string(),
        Paint::Idx(i) if i < 16 => (bright + (i - 8)).to_string(),
        Paint::Idx(i) => format!("{deep};5;{i}"),
        Paint::Rgb(r, g, b) => format!("{deep};2;{r};{g};{b}"),
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use super::page;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::screen::terminals::Id;
    use crate::screen::terminals::Terminals;
    use crate::wire::ProcessSummary;

    /// A terminal on a seat of its own with `lines` printed from the
    /// top, `\r\n`-separated, cursor resting at the end of the last
    /// line — the tests' screen factory, the product's own path (born,
    /// fed and read back through the owner).
    fn screen(rows: u16, cols: u16, lines: &[String]) -> (Terminals, Id) {
        let terminals = Terminals::spawn();
        let id = terminals.birth(rows, cols, crate::config::DEFAULT_SCROLLBACK_CAPACITY);
        feed(&terminals, id, &lines.join("\r\n"));
        (terminals, id)
    }

    fn feed(terminals: &Terminals, id: Id, text: &str) {
        assert!(
            terminals.feed(id, Bytes::copy_from_slice(text.as_bytes())),
            "the owner takes the bytes"
        );
    }

    /// The page off the pane's frame.
    fn hardcopy(
        terminals: &Terminals,
        id: Id,
        summary: &ProcessSummary,
        body_rows: u16,
        body_cols: u16,
    ) -> String {
        page(
            &terminals
                .window(id, None)
                .expect("the owner answers a window"),
            summary,
            body_rows,
            body_cols,
        )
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
        let (terminals, id) = screen(6, 20, &[String::from("hello")]);
        let page = hardcopy(&terminals, id, &summary(), 4, 20);
        assert!(
            page.starts_with("\x1b[2J\x1b[H\x1b[0m─── monk "),
            "the clean page, framed name: {page:?}"
        );
        assert!(
            page.contains(" · scrollback 0/0\n"),
            "the seat — the rows HELD, 129.4: {page:?}"
        );
        assert!(page.contains("press any key to re-enter the coven"));
        assert!(page.contains("hello"), "the body holds the row");
    }

    #[test]
    fn an_alive_process_stamps_the_spawn_instant_in_iso8601_utc() {
        let mut alive = summary();
        alive.uptime_ms = Some(5_000);
        let (terminals, id) = screen(6, 20, &[String::from("hello")]);
        let page = hardcopy(&terminals, id, &alive, 4, 20);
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
        let (terminals, id) = screen(6, 20, &[String::from("hello")]);
        let page = hardcopy(&terminals, id, &summary(), 4, 20);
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
        let (terminals, id) = screen(6, 20, &lines(1..=10));
        let page = hardcopy(&terminals, id, &summary(), 3, 20);
        assert!(page.contains("line 10"), "the cursor's line: {page:?}");
        assert!(page.contains("line 8"), "the window's oldest rows");
        assert!(
            !page.contains("line 1\n"),
            "above the window, out of the dump: {page:?}"
        );
    }

    #[test]
    fn a_scrolled_pane_hardcopies_the_scrolled_seat() {
        let (terminals, id) = screen(6, 20, &lines(1..=10));
        terminals.scroll(id, 2);
        let page = hardcopy(&terminals, id, &summary(), 3, 20);
        assert!(
            page.contains(" · scrollback 2/4\n"),
            "the seat is named — offset 2 of the 4 rows held: {page:?}"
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
        let (terminals, id) = screen(6, 20, &[]);
        feed(&terminals, id, "\x1b[31mred\x1b[0m plain\r\n");
        let page = hardcopy(&terminals, id, &summary(), 4, 20);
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
        let (terminals, id) = screen(6, 20, &[]);
        feed(&terminals, id, "\x1b[1;31mloud\x1b[0m\r\n");
        let page = hardcopy(&terminals, id, &summary(), 4, 20);
        assert!(
            page.contains("\x1b[1;31m"),
            "one escape, both parameters: {page:?}"
        );
    }

    #[test]
    fn a_truecolor_cell_rides_the_256_palette_escape() {
        let (terminals, id) = screen(6, 20, &[]);
        feed(&terminals, id, "\x1b[38;2;12;34;56mdeep\x1b[0m\r\n");
        let page = hardcopy(&terminals, id, &summary(), 4, 20);
        assert!(
            page.contains("\x1b[38;2;12;34;56m"),
            "truecolor passes through, the pane's law: {page:?}"
        );
    }

    #[test]
    fn wide_glyphs_take_two_columns_and_one_step() {
        let (terminals, id) = screen(6, 20, &[]);
        feed(&terminals, id, "\u{4F60}a");
        let page = hardcopy(&terminals, id, &summary(), 4, 20);
        assert!(
            page.contains("\u{4F60}a"),
            "contiguous, no gap (U+4F60, cited by code point): {page:?}"
        );
        let body_line = body(&page).lines().next().expect("a body line");
        assert_eq!(
            body_line, "\u{4F60}a",
            "trailing blanks trimmed: {body_line:?}"
        );
    }

    #[test]
    fn leading_blanks_ride_and_trailing_blanks_die() {
        let (terminals, id) = screen(6, 20, &[String::from("  x")]);
        let page = hardcopy(&terminals, id, &summary(), 4, 20);
        let body_line = body(&page).lines().next().expect("a body line");
        assert_eq!(body_line, "  x", "indented text stays indented");
    }

    #[test]
    fn a_colored_blank_keeps_its_style() {
        let (terminals, id) = screen(6, 20, &[]);
        // A red space: a style that must survive.
        feed(&terminals, id, "\x1b[41m \x1b[0m|\r\n");
        let page = hardcopy(&terminals, id, &summary(), 4, 20);
        assert!(
            page.contains("\x1b[41m "),
            "the space carries the red: {page:?}"
        );
    }

    #[test]
    fn a_pane_taller_than_the_screen_takes_blank_lines() {
        let (terminals, id) = screen(6, 20, &[String::from("hello")]);
        // Eight requested rows on a 6-row screen: the two past the
        // viewport print as bare lines, the way the renderer skips.
        let page = hardcopy(&terminals, id, &summary(), 8, 20);
        assert!(page.contains("hello"));
        assert_eq!(
            page.lines().count(),
            8 + 2,
            "8 body rows + separator + hint"
        );
    }
}
