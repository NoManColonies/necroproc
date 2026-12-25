//! The screen decode family — the raw capture through the ONE decoder
//! (`common::decode`: a terminal of the tree's own engine, fed the
//! whole capture — the full replay the monitor itself speaks), the
//! needle polls over it, and the real caret's own read (the claimed
//! cursor position and its hiding) — split beside the window machinery
//! (the house tests-file pattern; the file law).

use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use crate::common::decode;
use crate::common::decode::Paint;
use crate::helpers::GATED_BUDGET;
use crate::helpers::WAIT_BUDGET;

/// The screen as the terminal would show it: the raw capture decoded
/// whole through the decoder, ALL of it. ratatui's diff emits cursor
/// jumps between words, so prose assertions must read the rendered
/// cells, never the byte stream. There used to be a cut before the
/// closing `?1049l` here, back when that byte run only ever meant `q`
/// — the freeze (17) makes the alternate screen a switchable state
/// (`c` out, any key back), so the decode shows whatever screen is
/// CURRENT: the panes, the page, the panes again. A window that
/// actually exited paints the empty main screen, and the only decode
/// after an exit is a panic about a window that would not.
pub(crate) fn screen_text(captured: &Arc<Mutex<Vec<u8>>>) -> String {
    screen_text_at(captured, 24, 80)
}

/// The decode at an EXPLICIT geometry — the resize test's need: a
/// test that resized its master pty must decode at the NEW size, or a
/// 100-col frame replays onto an 80-cell grid as garbage. Same decoder,
/// same full-replay discipline, the grid the window actually stands on.
pub(crate) fn screen_text_at(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16) -> String {
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    decode::text(&guard[..], rows, cols)
}

/// The terminal's own cursor position at an explicit geometry — the
/// real caret's read. The app claims the position during the search
/// mode (the frame's last word after the diff), ratatui hiding the
/// cursor every frame that claims none; the decoder tracks the position
/// through the whole byte stream under the same full-replay discipline
/// the text decodes run. Zero-based row and column, the viewport's own
/// axis.
pub(crate) fn cursor_at(
    captured: &Arc<Mutex<Vec<u8>>>,
    rows: u16,
    cols: u16,
) -> Option<(u16, u16)> {
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    Some(decode::cursor(&guard[..], rows, cols))
}

/// Whether the terminal's own cursor is hidden at an explicit
/// geometry — the claim's absence (the mode ended, the frame hid
/// it). Same replay, same axis.
pub(crate) fn cursor_hidden_at(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16) -> bool {
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    decode::cursor_hidden(&guard[..], rows, cols)
}

/// The cell's foreground color at an explicit geometry — the style
/// probes (the hover's cyan, the bold) read the same full replay the
/// text decodes run: the engine's grid keeps what ratatui's diff
/// painted, basic cyan arriving as index 6. Zero-based cell, the
/// viewport's own axis.
pub(crate) fn fg_at(
    captured: &Arc<Mutex<Vec<u8>>>,
    rows: u16,
    cols: u16,
    row: u16,
    col: u16,
) -> Paint {
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    decode::fg(&guard[..], rows, cols, row, col)
}

pub(crate) fn bold_at(screen: &decode::Screen, row: u16, col: u16) -> bool {
    screen.cell(row, col).unwrap().bold()
}

pub(crate) fn dim_at(screen: &decode::Screen, row: u16, col: u16) -> bool {
    screen.cell(row, col).unwrap().dim()
}

/// The cell's background color at an explicit geometry — the
/// preview's probe (the page behind the glass and the glass floor
/// wear the caret row's palette while the theme dialog stands).
/// Same replay, same axis.
pub(crate) fn bg_at(
    captured: &Arc<Mutex<Vec<u8>>>,
    rows: u16,
    cols: u16,
    row: u16,
    col: u16,
) -> Paint {
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    decode::bg(&guard[..], rows, cols, row, col)
}

/// The geometry-aware needle poll: [`wait_until`] at an explicit decode
/// geometry — the companion of [`screen_text_at`].
pub(crate) fn wait_screen_at(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16, needle: &str) {
    let start = Instant::now();
    loop {
        let screen = screen_text_at(captured, rows, cols);
        if screen.contains(needle) {
            return;
        }
        assert!(
            start.elapsed() < WAIT_BUDGET,
            "the window never rendered {needle:?} at {rows}×{cols} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The gate-bound geometry poll: [`wait_screen_at`] at the
/// [`GATED_BUDGET`] — the acknowledgment waits (the apply's, the
/// discard's) sit behind the server's release gate, whose documented
/// worst case the default budget cannot dominate.
pub(crate) fn wait_screen_gated_at(
    captured: &Arc<Mutex<Vec<u8>>>,
    rows: u16,
    cols: u16,
    needle: &str,
) {
    let start = Instant::now();
    loop {
        let screen = screen_text_at(captured, rows, cols);
        if screen.contains(needle) {
            return;
        }
        assert!(
            start.elapsed() < GATED_BUDGET,
            "the window never rendered {needle:?} at {rows}×{cols} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The geometry-aware negative poll: the needle must LEAVE the decode.
pub(crate) fn wait_screen_gone_at(
    captured: &Arc<Mutex<Vec<u8>>>,
    rows: u16,
    cols: u16,
    needle: &str,
) {
    let start = Instant::now();
    loop {
        let screen = screen_text_at(captured, rows, cols);
        if !screen.contains(needle) {
            return;
        }
        assert!(
            start.elapsed() < WAIT_BUDGET,
            "the screen still carries {needle:?} at {rows}×{cols} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The LAST ALTERNATE-SCREEN FRAME, for decodes that run after the
/// window has exited (`q` restore and all): the capture cut before the
/// final `?1049l` — the restore only ever means the exit, so cutting it
/// leaves the pane the operator last saw instead of the shell's empty
/// main screen. Mid-run decodes (the freeze page lives here now) must use
/// [`screen_text`], the current screen.
pub(crate) fn screen_text_before_exit(captured: &Arc<Mutex<Vec<u8>>>) -> String {
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    const ALT_EXIT: &[u8] = b"\x1b[?1049l";
    let end = guard
        .windows(ALT_EXIT.len())
        .rposition(|window| window == ALT_EXIT)
        .unwrap_or(guard.len());
    decode::text(&guard[..end], 24, 80)
}

/// Block until the rendered screen contains every needle, then some —
/// the frame-after-frame poll is how a human eyeballs the pane, only
/// machine-paced.
pub(crate) fn wait_until(captured: &Arc<Mutex<Vec<u8>>>, needles: &[&str]) {
    let start = Instant::now();
    loop {
        let screen = screen_text(captured);
        if needles.iter().all(|needle| screen.contains(needle)) {
            return;
        }
        assert!(
            start.elapsed() < WAIT_BUDGET,
            "the window never rendered {needles:?} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The gate-bound [`wait_until`]: the acknowledgment needles at the
/// default decode, the same [`GATED_BUDGET`] law.
pub(crate) fn wait_until_gated(captured: &Arc<Mutex<Vec<u8>>>, needles: &[&str]) {
    let start = Instant::now();
    loop {
        let screen = screen_text(captured);
        if needles.iter().all(|needle| screen.contains(needle)) {
            return;
        }
        assert!(
            start.elapsed() < GATED_BUDGET,
            "the window never rendered {needles:?} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The negative poll: block until the rendered screen has STOPPED
/// carrying a needle — the overflow gate (the diary may not
/// detach until it holds more rows than the glass shows, because with
/// fewer rows than the glass there is nothing to scroll), and the
/// wheel's title-marker release.
pub(crate) fn wait_until_gone(captured: &Arc<Mutex<Vec<u8>>>, needle: &str) {
    let start = Instant::now();
    loop {
        let screen = screen_text(captured);
        if !screen.contains(needle) {
            return;
        }
        assert!(
            start.elapsed() < WAIT_BUDGET,
            "the screen still carries {needle:?} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The footer row's own text: the last screen line with the version
/// corner's cells carved off the tail — the corner is identity
/// chrome; the row's truth is its legs. The corner's text rides the
/// build's own version, read here so a bump never rots a pin.
pub(crate) fn footer_text(captured: &Arc<Mutex<Vec<u8>>>) -> String {
    footer_text_at(captured, 24, 80)
}

/// The geometry-aware footer row: [`footer_text`] at an explicit
/// decode geometry — the companion of [`screen_text_at`].
pub(crate) fn footer_text_at(captured: &Arc<Mutex<Vec<u8>>>, rows: u16, cols: u16) -> String {
    let row = screen_text_at(captured, rows, cols)
        .lines()
        .last()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let Some(body) = row.strip_suffix(concat!("v", env!("CARGO_PKG_VERSION"))) else {
        return row;
    };
    let body = body.trim_end();
    for suffix in [
        "○ Config open",
        "\u{f2fc} Config open",
        "⊘ Config sealed",
        "\u{f023} Config sealed",
    ] {
        if let Some(text) = body.strip_suffix(suffix) {
            return text.trim_end().to_owned();
        }
    }
    body.to_owned()
}

/// The footer-row poll: the carousel walks a WIDE note, so a
/// fragment is only ever up at SOME phase — the TEST-DETERMINISM LAW
/// says never an exact scroll offset. Poll the decode's LAST row (the
/// footer's; the ring's permanent copy stays behind `D`) until the
/// fragment surfaces, or starve at the usual budget. The needle must
/// be chosen phase-robust: visible across a run of steps, not one
/// instant of the walk.
pub(crate) fn wait_footer(captured: &Arc<Mutex<Vec<u8>>>, needle: &str) {
    let start = Instant::now();
    loop {
        let footer = screen_text(captured)
            .lines()
            .last()
            .unwrap_or_default()
            .to_owned();
        if footer.contains(needle) {
            return;
        }
        assert!(
            start.elapsed() < WAIT_BUDGET,
            "the footer never surfaced {needle:?} — last row so far: {footer:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Poll the decode until some line carries `needle`, returning that
/// line — the progress dialog title's reader (whether the throbber
/// glyph still rides it is the caller's assertion).
pub(crate) fn wait_line(captured: &Arc<Mutex<Vec<u8>>>, needle: &str) -> String {
    let start = Instant::now();
    loop {
        let screen = screen_text(captured);
        if let Some(line) = screen.lines().find(|line| line.contains(needle)) {
            return line.to_owned();
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "the needle never surfaced: {needle:?} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The screen row (1-based, the SGR mouse's coordinates) of the
/// FIRST line containing `needle` — a floating glass's title, whose
/// rows sit at fixed offsets below it.
pub(crate) fn line_row_of(
    captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    needle: &str,
) -> u16 {
    let lines: Vec<String> = screen_text(captured).lines().map(String::from).collect();
    let hit = lines
        .iter()
        .position(|line| line.contains(needle))
        .expect("the needle on screen");
    (hit as u16) + 1
}
