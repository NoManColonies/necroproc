//! The boot splash — the window's FIRST PAINT, and the boot stage's
//! whole face. One splash per session: the word `necro☠proc` in the
//! user's own block-glyph sculpt — eight rows, 53 columns
//! ([`compose_logo`], composed once per session from the ASCII token
//! table; this source carries no pasted glyphs) — standing BARE on
//! the screen: no border, no card, nothing but the word. The shade is
//! FIXED, hand-approved grain: each word shades through its own ramp
//! ([`theme::necro_shade`], [`theme::skull_shade`],
//! [`theme::proc_shade`]) — light purple falling to slate for
//! `necro`, aged bone for the skull, grey for `proc` — every row of a
//! word's band one step darker than the row above, and four buckets
//! of nine drawn off their row's shade by a hash of the cell's
//! coordinates ([`grain_bucket`], [`grain_sign`]): the light grain
//! floats toward the band's top, the dark sinks to its bottom. The
//! speckle is frozen — the approved realization the user signed off,
//! pinned cell for cell by the tests. Nothing moves: the splash is
//! STATIC but for the boot line's throbber (no sweep, no ring; the
//! frames still beat so the throbber walks). The WHOLE SCREEN behind
//! it washes in [`theme::PAGE`], a dark purple-grey, the bare word a
//! lit sculpture on a dark field, every inked cell BOLD. One row of
//! air below the word, centered, the boot line: the session's own
//! throbber (the crate's rule — the face rolled once per walk, one
//! pulse per [`throb::STEP`]) and the plain truth, `Making local
//! development awesome again...`. One row of air above the word,
//! centered, the subtitle: `The terminal process manager` — the
//! splash's word in the ordinary tongue.
//!
//! The engine: plain widgetry — the word never moves, the grain never
//! drifts. The carousel beat discipline still speaks for the
//! throbber: one stored deadline per frame ([`FRAME_STEP`], the
//! splash's own beat, slightly quicker than the dialogs'), no
//! free-running tick, the frames stop the moment the splash retires.
//!
//! THE LAW the stage may not break: **the splash delays nothing**.
//! It is the first paint, rendered instantly while the daemon
//! connection runs underneath, dismissing only when the dwell has
//! elapsed ([`DWELL`]) AND the session's first truth landed (the
//! raise's snapshot); a connect failure yields it at once — the
//! splash never masks a dead daemon, and the entry restores the shell
//! before the error reaches main's ordinary terminal.

use std::future::Future;
use std::time::Duration;

use ratatui::Frame;
use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui::layout::Alignment;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Block;
use ratatui::widgets::Paragraph;
use snafu::ResultExt;

use crate::cli::glyphs::Glyphs;
use crate::cli::glyphs::Spinner;
use crate::cli::throb;
use crate::error::tui;

use super::theme;
use super::theme::PAGE;

/// The logo's shapes — the user's sculpt, one ASCII token string per
/// shape (`|` splits rows, spaces split cells, `.` an empty cell).
/// One token, one code point ([`token`]): the quadrant blocks'
/// transcription drifted twice into box-drawing look-alikes, so no
/// block glyph is ever pasted into this source — the art is
/// composed, and the digest test holds the composition to the user's
/// own bytes.
const N: &str = "i c i F e|F F g h F|F . . . F|g . . . F|. . . . h";
const E: &str = "i F F F e|F g . h F|F F F g a|h F F F g";
const C: &str = "i F F F e|F g . . H|F e . . i|h F F F g";
const R: &str = "i c i F e|F F g . a|F . . . .|F . . . .";
const O: &str = "i F F F e|F g . h F|F e . i F|h F F F g";
const P: &str = "i F F F e|F g . h F|F F c i F|F g F g a|F . . . .|g . . . .";
const SKULL: &str = "d F F F c|F . F . F|F F g F F|b g F h a";

/// The nine shapes in reading order — `n e c r ☠ p r o c`, the skull
/// standing in for `necro`'s `o` (the ONLY replacement; every other
/// letterform is the user's own) — each with its lift off the base
/// row: the dropped `e` and `p` read darker, the lifted final `c`
/// lighter, lit from above. Six columns of pitch per shape, five
/// cells wide.
const SHAPES: [(&str, i8); 9] = [
    (N, 0),
    (E, 1),
    (C, 0),
    (R, 0),
    (SKULL, 0),
    (P, 1),
    (R, 0),
    (O, 0),
    (C, -1),
];

/// The logo's floor: eight rows, 53 columns — the word centered on
/// whatever glass it meets.
const LOGO_ROWS: u16 = 8;
const LOGO_COLS: u16 = 53;

/// One token, one code point — the sculpt's alphabet (`F` the full
/// block, `a`–`i` the quadrant blocks, `H` the upper half). The art
/// law pins the exact set; a stranger here is a transcription bug,
/// and the test refuses it.
fn token(code: u8) -> char {
    let cp = match code {
        b'F' => 0x2588,
        b'H' => 0x2580,
        b'a' => 0x2598,
        b'b' => 0x259D,
        b'c' => 0x2596,
        b'd' => 0x2597,
        b'e' => 0x2599,
        b'g' => 0x259B,
        b'h' => 0x259C,
        b'i' => 0x259F,
        other => unreachable!("the sculpt speaks the ten-token alphabet only, not {other}"),
    };
    char::from_u32(cp).expect("the alphabet sits in scalar range")
}

/// THE LOGO — the nine shapes laid on their pitch: shape `i` stands
/// six columns along, its cells lifted by its offset off the base
/// row. Composed once per session; the cells' shade is read
/// separately (see [`cell_shade`]), so this grid is the word, the
/// same every frame.
fn compose_logo() -> Vec<Vec<char>> {
    let mut grid = vec![vec![' '; usize::from(LOGO_COLS)]; usize::from(LOGO_ROWS)];
    for (pitch, (shape, lift)) in SHAPES.iter().enumerate() {
        for (y, row) in shape.split('|').enumerate() {
            for (x, tok) in row.split(' ').enumerate() {
                if tok == "." {
                    continue;
                }
                let py = (1 + i32::from(*lift) + y as i32) as usize;
                let px = 6 * pitch + x;
                grid[py][px] = token(tok.as_bytes()[0]);
            }
        }
    }
    grid
}

/// The word a column of the logo speaks — the ramp its cells shade
/// through and the band of rows that owns shades.
#[derive(Clone, Copy)]
enum Word {
    Necro,
    Skull,
    Proc,
}

impl Word {
    /// The word at an art column: the skull owns cols 24–28 (the `o`
    /// footprint it stands in), `necro` everything left of it, `proc`
    /// everything from col 30.
    fn at(x: u16) -> Self {
        match x {
            0..=23 => Self::Necro,
            24..=28 => Self::Skull,
            _ => Self::Proc,
        }
    }

    /// The band: the rows owning a shade of their own — `necro` rows
    /// 1–5, the skull 1–4, `proc` 0–5 (the `p` descender's rows 6–7
    /// clamp to the band's last: dark grain only).
    fn band(self) -> (u16, u16) {
        match self {
            Self::Necro => (1, 5),
            Self::Skull => (1, 4),
            Self::Proc => (0, 5),
        }
    }

    /// The grain's salt: the skull seasons its own cells (eighteen of
    /// them — under the shared seed its eye row drew no grain at all).
    fn salt(self) -> u32 {
        match self {
            Self::Skull => SKULL_SALT,
            _ => 0,
        }
    }

    /// The ramp shade at a level (`0` the light end).
    fn shade(self, level: usize) -> Color {
        match self {
            Self::Necro => theme::necro_shade(level),
            Self::Skull => theme::skull_shade(level),
            Self::Proc => theme::proc_shade(level),
        }
    }
}

/// THE GRAIN SEED — hand-picked so every row of `necro`/`proc` lands
/// its designed grain share with the fewest clumps. Frozen: the
/// approved speckle test pins the picture cell for cell.
const SEED: u32 = 146171;

/// The skull's own salt — its eighteen cells hash with it, so its eye
/// row keeps its grain.
const SKULL_SALT: u32 = 14694;

/// The cell's grain bucket — `0..9` from a hash of its coordinates
/// (integer only: multiply-xorshift, wrapping). Four of the nine
/// buckets leave the row's shade; which four depends on the row.
fn grain_bucket(x: u16, y: u16, salt: u32) -> u32 {
    let mut h = (u32::from(x) << 16) | u32::from(y);
    h ^= SEED ^ salt;
    h = h.wrapping_mul(0x9E37_79B1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h % 9
}

/// The cell's grain sign: `-1` a step lighter than its row, `1` a
/// step darker, `0` the row's own shade. With the band's depth `d`
/// and the row's index in it `i`: lighter iff `b·d < 4·(d - i)`,
/// darker iff `b·d ≥ 9·d - 4·i`. The light grain floats (only the
/// band's top rows draw it), the dark sinks (only its bottom): the
/// first row carries light grain only, the last dark only, and the
/// split walks 4:0 → 3:1 → 2:2 → 1:3 → 0:4 buckets down a five-row
/// band.
fn grain_sign(x: u16, y: u16) -> i8 {
    let word = Word::at(x);
    let (lo, hi) = word.band();
    let d = hi - lo;
    let i = y.saturating_sub(lo).min(d);
    let bd = grain_bucket(x, y, word.salt()) * u32::from(d);
    if bd < 4 * u32::from(d - i) {
        -1
    } else if bd >= 9 * u32::from(d) - 4 * u32::from(i) {
        1
    } else {
        0
    }
}

/// The cell's shade: its row's own step, grain lifted or sunk one
/// level. The level `1 + i + g` indexes the word's ramp — the rows
/// own the middle shades, the two extremes the grain's alone.
fn cell_shade(x: u16, y: u16) -> Color {
    let word = Word::at(x);
    let (lo, hi) = word.band();
    let i = y.saturating_sub(lo).min(hi - lo);
    let level = match grain_sign(x, y) {
        // 1 + i - 1: the light grain lifts one level — level 0 (the
        // ramp's lightest, grain only) off the band's first row.
        -1 => usize::from(i),
        // 1 + i + 1: the dark grain sinks one level — the ramp's
        // deepest, grain only, off the band's last row.
        1 => usize::from(i) + 2,
        _ => usize::from(i) + 1,
    };
    word.shade(level)
}

/// THE DWELL: how long the splash stays once the truth has landed —
/// the plan's "a second or two", one constant. The `NECROPROC_SPLASH_DWELL`
/// env var (milliseconds) rides over it — the demo tapes' knob, a
/// longer stay for the recording; a production boot never sets the
/// var and keeps the constant. The dismissal gate is dwell AND truth:
/// a fast daemon still waits out the dwell (the art earns its
/// moment), a slow daemon keeps the splash walking (the frames keep
/// beating past [`DWELL`] until the truth lands).
const DWELL: Duration = Duration::from_millis(1200);

/// The dwell from the env's raw value: parseable milliseconds win
/// over [`DWELL`]; absent, empty, or unparseable falls back to the
/// constant — a typoed var never stretches the boot.
fn dwell_from(raw: Option<&str>) -> Duration {
    raw.and_then(|value| value.parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or(DWELL)
}

/// The splash's frame cadence — its own beat, slightly faster than
/// the window's dialogs (the throbber's 120ms [`STEP`]): a boot
/// flourish moves quicker than a working indicator. Divides
/// [`DWELL`] evenly, so the dismissal lands on the dwell to the
/// millisecond. The picture is static, but the throbber walks on
/// these beats — the frames' whole remaining job.
///
/// [`STEP`]: crate::tui::progress::THROB_STEP
const FRAME_STEP: Duration = Duration::from_millis(100);

/// The art's own rect — the 53×8 word centered in the given area
/// (integer slack, so the odd remainder falls to the bottom-right as
/// everywhere else in the window). Clipped to the area: a terminal
/// narrower than the floor degrades to a clipped word, never a panic.
fn art_rect(area: Rect) -> Rect {
    Rect {
        x: area.x + area.width.saturating_sub(LOGO_COLS) / 2,
        y: area.y + area.height.saturating_sub(LOGO_ROWS) / 2,
        width: LOGO_COLS.min(area.width),
        height: LOGO_ROWS.min(area.height),
    }
}

/// One run flushed into the line's spans: a bare run rides unstyled
/// (no fg, no bold — the page wash shows through), a shaded run wears
/// its fg and the BOLD the whole word stands in.
fn flush_run(spans: &mut Vec<Span<'static>>, bare: &mut String, run: &mut Option<(Color, String)>) {
    if !bare.is_empty() {
        spans.push(Span::raw(std::mem::take(bare)));
    }
    if let Some((fg, text)) = run.take() {
        spans.push(Span::styled(text, Style::new().fg(fg).bold()));
    }
}

/// The composed grid into styled lines — runs of one shade share a
/// span, the blanks riding bare over the page wash. Built once per
/// session; every frame repaints the same frozen picture.
fn logo_lines(grid: &[Vec<char>]) -> Vec<Line<'static>> {
    let mut lines = Vec::with_capacity(grid.len());
    for (y, row) in grid.iter().enumerate() {
        let mut spans = Vec::new();
        let mut bare = String::new();
        let mut run: Option<(Color, String)> = None;
        for (x, ch) in row.iter().enumerate() {
            if *ch == ' ' {
                if run.is_some() {
                    flush_run(&mut spans, &mut bare, &mut run);
                }
                bare.push(' ');
            } else {
                if !bare.is_empty() {
                    flush_run(&mut spans, &mut bare, &mut run);
                }
                let fg = cell_shade(x as u16, y as u16);
                match run.as_mut() {
                    Some((shade, text)) if *shade == fg => text.push(*ch),
                    _ => {
                        flush_run(&mut spans, &mut bare, &mut run);
                        run = Some((fg, ch.to_string()));
                    }
                }
            }
        }
        flush_run(&mut spans, &mut bare, &mut run);
        lines.push(Line::from(spans));
    }
    lines
}

/// The splash's own state: the frozen word (composed once) and the
/// frame tick (the beat's counter). Constructed once per session,
/// painted once per [`FRAME_STEP`].
struct Splash {
    logo: Vec<Line<'static>>,
    tick: u16,
    face: &'static Spinner,
}

impl Splash {
    /// The splash from the session's palette: the logo composed fresh
    /// (the token table walked once), and — the dialog's own rule —
    /// the throbber's face rolled ONCE per walk, so a session breathes
    /// as one organism.
    fn new(glyphs: &'static Glyphs) -> Self {
        Self {
            logo: logo_lines(&compose_logo()),
            tick: 0,
            face: throb::roll(glyphs.spinners),
        }
    }

    /// One frame, and every frame the same: the page wash, the bare
    /// word standing BOLD on it in its frozen grain, then the boot
    /// line under and the subtitle above — the throbber the only
    /// thing that moves.
    fn paint(&mut self, frame: &mut Frame) {
        let area = frame.area();
        // The backdrop first — the whole screen washed dark. Every
        // later layer keeps this background (none of them sets one:
        // the word's spans carry fg only), so the fill shows through
        // everywhere — the word a lit object on its dark field.
        frame.render_widget(Block::default().style(Style::new().bg(PAGE)), area);
        let art = art_rect(area);
        frame.render_widget(Paragraph::new(self.logo.clone()), art);
        // The boot line — one row of air below the word, centered:
        // the session's own throbber walking the crate's rule (the
        // face rolled once at construction; one pulse per the shared
        // [`throb::STEP`], derived from elapsed time, so the crate's
        // beat holds however fast the splash's own frames run) and
        // the plain truth of what the splash is doing beside it.
        // Every face colors its glyph CYAN while it turns (the
        // unification law — the dialog's own crossing).
        let pulses = usize::from(self.tick) * FRAME_STEP.as_millis() as usize
            / throb::STEP.as_millis() as usize;
        let glyph = throb::glyph(self.face.glyphs, pulses);
        let mut spans = Vec::with_capacity(2);
        match self.face.color(pulses) {
            Some(color) => spans.push(Span::styled(
                glyph.to_string(),
                Style::new().fg(super::progress::glass_color(color)),
            )),
            None => spans.push(Span::raw(glyph.to_string())),
        }
        spans.push(Span::raw(" Making local development awesome again..."));
        frame.render_widget(
            Paragraph::new(Line::from(spans)).alignment(Alignment::Center),
            Rect {
                x: area.x,
                y: art.bottom() + 1,
                width: area.width,
                height: 1,
            },
        );
        // The subtitle — one row of air ABOVE the word, centered: the
        // mirror of the boot line, the splash's word in the ordinary
        // tongue, riding bare like the truth below.
        frame.render_widget(
            Paragraph::new(Line::from("The terminal process manager")).alignment(Alignment::Center),
            Rect {
                x: area.x,
                y: art.y.saturating_sub(2),
                width: area.width,
                height: 1,
            },
        );
    }
}

/// THE BOOT STAGE: the splash's own select loop — the first stage of
/// the window's two (the main loop takes over at dismissal). The
/// first paint lands before anything waits; the loop then races the
/// boot future (the connect + raise, running underneath) against the
/// frame deadline, re-derived per pass exactly like the main loop's
/// own arms. Dismissal: the dwell elapsed AND the boot landed. A boot
/// failure returns at once — the splash never masks a dead daemon.
/// Generic over the backend (the unit tests drive a `TestBackend`
/// through this very loop) and over the boot's payload (production
/// raises the world; the tests raise nothing).
pub(super) async fn stage<B, T, F>(
    terminal: &mut Terminal<B>,
    boot: &mut Option<F>,
    glyphs: &'static Glyphs,
) -> Result<T, tui::Error>
where
    B: Backend<Error = std::io::Error>,
    F: Future<Output = Result<T, tui::Error>> + Unpin,
{
    let mut splash = Splash::new(glyphs);
    // The dwell: the constant, or the env knob riding over it.
    let dwell = dwell_from(std::env::var("NECROPROC_SPLASH_DWELL").ok().as_deref());
    // THE FIRST PAINT — before any await, the word is on the glass.
    terminal
        .draw(|frame| splash.paint(frame))
        .context(tui::IoSnafu {
            action: "draw the splash",
        })?;
    let started = tokio::time::Instant::now();
    let mut truth: Option<T> = None;
    let mut failure: Option<tui::Error> = None;
    loop {
        // The failure gate first: a dead daemon dismisses the splash
        // at once, whatever the dwell says.
        if let Some(err) = failure {
            return Err(err);
        }
        // The dismissal gate: dwell AND truth, both stood.
        if started.elapsed() >= dwell
            && let Some(pair) = truth.take()
        {
            return Ok(pair);
        }
        // The beat: the next frame's stored deadline, re-derived per
        // pass (the window loop's rebuild discipline — no free tick).
        let deadline = started + FRAME_STEP * (u32::from(splash.tick) + 1);
        let raise = async {
            match boot.as_mut() {
                Some(boot) => boot.await,
                None => std::future::pending::<Result<T, tui::Error>>().await,
            }
        };
        tokio::select! {
            outcome = raise => {
                // The boot settled — the arm retires (the pool of
                // pending arms goes quiet), the gate above answers.
                *boot = None;
                match outcome {
                    Ok(pair) => truth = Some(pair),
                    Err(err) => failure = Some(err),
                }
            }
            _ = tokio::time::sleep_until(deadline) => {
                splash.tick = splash.tick.saturating_add(1);
                terminal.draw(|frame| splash.paint(frame)).context(
                    tui::IoSnafu {
                        action: "advance the splash",
                    },
                )?;
            }
        }
    }
}
#[cfg(test)]
mod tests;
