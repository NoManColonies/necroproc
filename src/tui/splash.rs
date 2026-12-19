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
//! pinned cell for cell by the tests. The word is STILL but for the
//! boot line's throbber and the word's own TV de-sync
//! ([`desync_at`]): on a fixed schedule a BAND of the word — one or
//! two adjacent rows — slips one cell left or right and wears one of
//! four filters ([`Filter`]: plain, magenta, cyan, negative) for
//! exactly one frame ([`FRAME_STEP`]), the next quiet frame the word
//! standing whole again. No sweep, no ring, no RNG: the schedule is
//! a pure function of the frame tick, so every boot plays the same
//! tears — the tests pin them, and an E2E can wait for one. The
//! WHOLE SCREEN behind
//! it washes in [`theme::page()`], the active palette's wash, the
//! bare word a lit sculpture on the field, every inked cell BOLD. One row of
//! air below the word, centered, the boot line: the session's own
//! throbber (the crate's rule — the face rolled once per walk, one
//! pulse per [`throb::STEP`]) and the plain truth, `Making local
//! development awesome again...`. One row of air above the word,
//! centered, the subtitle: `The terminal process manager` — the
//! splash's word in the ordinary tongue.
//!
//! The engine: plain widgetry — the grain never drifts, the word
//! tears only on its schedule. The carousel beat discipline still
//! speaks for the throbber and the tears: one stored deadline per
//! frame ([`FRAME_STEP`], the splash's own beat, slightly quicker
//! than the dialogs'), no free-running tick, the frames stop the
//! moment the splash retires.
//!
//! THE LAW the stage may not break: **the splash delays nothing**.
//! It is the first paint, rendered instantly while the daemon
//! connection runs underneath, dismissing only when the dwell has
//! elapsed ([`DWELL`]) AND the session's first truth landed (the
//! raise's snapshot); a connect failure yields it at once — the
//! splash never masks a dead daemon, and the entry restores the shell
//! before the error reaches main's ordinary terminal.
//!
//! The stage has TWO FACES ([`stage`]): with the intro on, everything
//! above; with it skipped (`--skip-intro` / `ui.skip_intro`,
//! [`crate::tui::intro`]), the first paint is the page wash alone —
//! the splash minus its word, subtitle and boot line, one draw — and
//! the boot is awaited with no frame beat, no dwell read, no face
//! rolled. The wash and not nothing: the alternate screen is the
//! terminal's own blank on entry, so a light-themed terminal would
//! flash its background for the boot's length, and the diff memory
//! would start from a picture the glass never showed. The failure
//! gate is the same door either way.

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

/// The cell's level in its word's ramp — the band's arithmetic that
/// [`cell_shade`] wears and the negative filter's flip reads: `1 +
/// i + g`, the rows owning the middle shades, the two extremes the
/// grain's alone.
fn shade_level(x: u16, y: u16) -> usize {
    let word = Word::at(x);
    let (lo, hi) = word.band();
    let i = y.saturating_sub(lo).min(hi - lo);
    match grain_sign(x, y) {
        // i: the light grain lifts one level — level 0 (the ramp's
        // lightest, grain only) off the band's first row.
        -1 => usize::from(i),
        // i + 2: the dark grain sinks one level — the ramp's
        // deepest, grain only, off the band's last row.
        1 => usize::from(i) + 2,
        _ => usize::from(i) + 1,
    }
}

/// The cell's shade: its row's own step, grain lifted or sunk one
/// level.
fn cell_shade(x: u16, y: u16) -> Color {
    Word::at(x).shade(shade_level(x, y))
}

/// The tear's filter — the four voices a band's cells wear for
/// their one frame: the cell's own shade, or that shade tinted
/// toward one of the two Dracula neons, or the word's ramp read
/// upside down.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Filter {
    Plain,
    Magenta,
    Cyan,
    Negative,
}

impl Filter {
    /// The cell's shade through this filter: plain keeps its own
    /// (the row only displaced); the neons tint it `9/16` toward
    /// their const ([`theme::tint_toward`]); the negative flips the
    /// cell's level — level `l` of `n` wears `n - 1 - l`, never
    /// leaving the 21 shades (each word's middle level maps to
    /// itself). The flip reads the cell's OWN coordinates: the
    /// shade travels with the cell.
    fn shade(self, x: u16, y: u16) -> Color {
        let own = cell_shade(x, y);
        match self {
            Self::Plain => own,
            Self::Magenta => theme::tint_toward(own, theme::desync_magenta()),
            Self::Cyan => theme::tint_toward(own, theme::desync_cyan()),
            Self::Negative => {
                let word = Word::at(x);
                // n = the ramp's length = the band's depth + 3 (the
                // rows' own shades plus the two grain-only ends).
                let n = usize::from(word.band().1 - word.band().0) + 3;
                word.shade(n - 1 - shade_level(x, y))
            }
        }
    }
}

/// The tear's geometry: which rows (the band — one or two adjacent
/// rows), how far they slip (one cell, either way), and what they
/// wear while displaced.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Desync {
    top: u16,
    rows: u16,
    dx: i8,
    filter: Filter,
}

/// THE DE-SYNC DIALS: the first tear is GUARANTEED 500ms after the
/// first paint (every tick below [`FIRST_DESYNC`] is quiet — the eye
/// takes the word, then it slips), and every later tick tears on a
/// quarter ([`DESYNC_ODDS`] — about one tear every 400 ms). A tear
/// lasts exactly one frame and releases; the next tick rolls
/// afresh, so back-to-back tears read as a stutter. Both dials and
/// the seed are frozen constants: the tests pin the whole schedule.
const FIRST_DESYNC: u16 = 5;
const DESYNC_ODDS: u32 = 25;

/// THE DE-SYNC SEED — hand-picked: the opening reads well, the
/// first four tears cyan, magenta, negative, plain — every filter
/// on stage inside the first second and a half.
const DESYNC_SEED: u32 = 100085;

/// THE SCHEDULE — a pure function of the frame tick: no RNG, no
/// state; every boot plays the same tears, so the tests pin them
/// and an E2E can wait for one. The hash is the grain's own mixer
/// fed the tick, and each field of the tear reads its own slice:
/// the odds bucket `(h >> 20) % 100`, the band's depth bit 3, the
/// slip bit 4, the filter bits 5–6, the top row the remainder —
/// `h % 8` for a one-row band, `h % 7` for a two-row one (it must
/// still fit the word's eight). ANY row can tear — the five-cell
/// top row and the one-cell tail rows included.
fn desync_at(tick: u16) -> Option<Desync> {
    if tick < FIRST_DESYNC {
        return None;
    }
    let mut h = (u32::from(tick) ^ DESYNC_SEED).wrapping_mul(0x9E37_79B1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    // The odds bucket; tick 5 exempt — it always tears.
    if tick != FIRST_DESYNC && (h >> 20) % 100 >= DESYNC_ODDS {
        return None;
    }
    let rows = 1 + u16::try_from((h >> 3) & 1).expect("one bit");
    let top = u16::try_from(h % u32::from(LOGO_ROWS + 1 - rows))
        .expect("the band fits the word's eight rows");
    let dx = if (h >> 4) & 1 == 1 { 1 } else { -1 };
    let filter = match (h >> 5) & 3 {
        0 => Filter::Plain,
        1 => Filter::Magenta,
        2 => Filter::Cyan,
        _ => Filter::Negative,
    };
    Some(Desync {
        top,
        rows,
        dx,
        filter,
    })
}

/// THE DWELL: how long the splash stays once the truth has landed —
/// three seconds, the showcase's length: the de-sync's whole first
/// act (seven tears, all four filters on stage) plays inside it. One
/// constant, it can move. The `NECROPROC_SPLASH_DWELL`
/// env var (milliseconds) rides over it — the demo tapes' knob, a
/// longer stay for the recording (and a zeroed one for the test
/// harness, whose suites are not about the splash); a production
/// boot never sets the var and keeps the constant. The dismissal
/// gate is dwell AND truth: a fast daemon still waits out the dwell
/// (the art earns its moment), a slow daemon keeps the splash
/// walking (the frames keep beating past [`DWELL`] until the truth
/// lands).
const DWELL: Duration = Duration::from_millis(3000);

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
/// millisecond. The picture tears only on its schedule, and the
/// throbber walks on these beats — the frames' job.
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

/// One run flushed into the line's spans: a shaded run wears its fg
/// and the BOLD the whole word stands in — the band's filter shade
/// included.
fn flush_run(spans: &mut Vec<Span<'static>>, run: &mut Option<(Color, String)>) {
    if let Some((fg, text)) = run.take() {
        spans.push(Span::styled(text, Style::new().fg(fg).bold()));
    }
}

/// The composed grid into styled lines — runs of one shade share a
/// span, the blanks riding bare over the page wash, every line
/// padded ONE bare blank front and back (the tear's air: the word
/// renders in a rect one cell wider each side, so a slip spills
/// into the air beside the word and a narrow glass clips the rest,
/// as a real tear would). A quiet frame is the still, cell for
/// cell; a torn frame re-cuts only the band's rows, each inked cell
/// landing at `x + dx` in its filter's shade, the vacated column
/// bare. Rebuilt every frame — 424 cells, nothing to cache. NO NEW
/// GLYPHS: the art's ten are the whole alphabet of every frame.
fn logo_lines(grid: &[Vec<char>], desync: Option<Desync>) -> Vec<Line<'static>> {
    // The line's width: the word's floor plus one cell of air each
    // side — a ±1 slip always lands inside it.
    let wide = usize::from(LOGO_COLS) + 2;
    let mut lines = Vec::with_capacity(grid.len());
    for (y, row) in grid.iter().enumerate() {
        // The band's rows re-cut on a torn frame; the rest seat
        // their cells as the still has them.
        let band = desync
            .filter(|d| (d.top..d.top + d.rows).contains(&(u16::try_from(y).expect("eight rows"))));
        let mut cells: Vec<Option<(char, Color)>> = vec![None; wide];
        for (x, ch) in row.iter().enumerate() {
            if *ch == ' ' {
                continue;
            }
            // The seat: one in from the line's edge (the air), or
            // one further on a torn row — the slip's whole move is
            // one cell. The shade travels with the cell: the
            // filter reads the cell's OWN coordinates.
            let (seat, fg) = match band {
                None => (x + 1, cell_shade(x as u16, y as u16)),
                Some(d) if d.dx == 1 => (x + 2, d.filter.shade(x as u16, y as u16)),
                Some(d) => (x, d.filter.shade(x as u16, y as u16)),
            };
            cells[seat] = Some((*ch, fg));
        }
        let mut spans = Vec::new();
        let mut run: Option<(Color, String)> = None;
        for seat in cells {
            let (ch, fg) = match seat {
                Some(pair) => pair,
                None => {
                    flush_run(&mut spans, &mut run);
                    spans.push(Span::raw(" "));
                    continue;
                }
            };
            match run.as_mut() {
                Some((shade, text)) if *shade == fg => text.push(ch),
                _ => {
                    flush_run(&mut spans, &mut run);
                    run = Some((fg, ch.to_string()));
                }
            }
        }
        flush_run(&mut spans, &mut run);
        lines.push(Line::from(spans));
    }
    lines
}

/// The splash's own state: the frozen word (the grid composed once
/// per session — the styled lines are rebuilt every frame, the tear
/// riding the tick) and the frame tick (the beat's counter).
/// Constructed once per session, painted once per [`FRAME_STEP`].
struct Splash {
    logo: Vec<Vec<char>>,
    tick: u16,
    face: &'static Spinner,
}

impl Splash {
    /// The splash from the session's palette: the word composed
    /// fresh (the token table walked once), and — the dialog's own
    /// rule — the throbber's face rolled ONCE per walk, so a session
    /// breathes as one organism.
    fn new(glyphs: &'static Glyphs) -> Self {
        Self {
            logo: compose_logo(),
            tick: 0,
            face: throb::roll(glyphs.spinners),
        }
    }

    /// One frame: the page wash, the word — the still, or the tear
    /// the tick's schedule names — then the boot line under and the
    /// subtitle above.
    fn paint(&mut self, frame: &mut Frame) {
        let area = frame.area();
        // The backdrop first — the whole screen washed dark. Every
        // later layer keeps this background (none of them sets one:
        // the word's spans carry fg only), so the fill shows through
        // everywhere — the word a lit object on its dark field.
        frame.render_widget(Block::default().style(Style::new().bg(theme::page())), area);
        let art = art_rect(area);
        // THE TEAR'S AIR: the word renders in a rect ONE CELL WIDER
        // each side (the lines carry the matching pad blanks), so a
        // slip spills into the air beside the word and clips at the
        // glass's edge, as a real tear would. The word itself keeps
        // its cells — the pad never takes one.
        let field_x = art.x.saturating_sub(1);
        let field = Rect {
            x: field_x,
            y: art.y,
            width: (LOGO_COLS + 2).min(area.x + area.width - field_x),
            height: art.height,
        };
        frame.render_widget(
            Paragraph::new(logo_lines(&self.logo, desync_at(self.tick))),
            field,
        );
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
///
/// The `intro` switch is the stage's two faces: false hands the boot
/// to [`skipped_stage`] — the bare wash, no beat, no dwell, no face
/// rolled; true runs the splash whole, everything this module paints.
pub(super) async fn stage<B, T, F>(
    terminal: &mut Terminal<B>,
    boot: &mut Option<F>,
    intro: bool,
    glyphs: &'static Glyphs,
) -> Result<T, tui::Error>
where
    B: Backend<Error = std::io::Error>,
    F: Future<Output = Result<T, tui::Error>> + Unpin,
{
    if !intro {
        return skipped_stage(terminal, boot).await;
    }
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

/// THE SKIPPED STAGE — the intro's second face: the first paint is
/// the page wash alone (the splash minus its word, subtitle and boot
/// line), ONE draw, then the boot is awaited with no frame beat, no
/// dwell read, no face rolled — the truth's landing dismisses at
/// once. The wash and not nothing: the alternate screen is the
/// terminal's own blank on entry, so a light-themed terminal would
/// flash its background for the boot's length, and the diff memory
/// would start from a picture the glass never showed. The failure
/// gate is the splash's own: a dead daemon yields at once, the error
/// riding out the same door, the bare glass on the screen behind it.
async fn skipped_stage<B, T, F>(
    terminal: &mut Terminal<B>,
    boot: &mut Option<F>,
) -> Result<T, tui::Error>
where
    B: Backend<Error = std::io::Error>,
    F: Future<Output = Result<T, tui::Error>> + Unpin,
{
    // THE FIRST PAINT — the bare wash, one draw, before any await.
    terminal
        .draw(|frame| {
            frame.render_widget(
                Block::default().style(Style::new().bg(theme::page())),
                frame.area(),
            );
        })
        .context(tui::IoSnafu {
            action: "draw the bare wash",
        })?;
    // The boot decides: its landing dismisses at once, its failure
    // rides out. No boot at all (a consumed future) parks forever, as
    // the splash's own loop would.
    let raised = match boot.as_mut() {
        Some(boot) => boot.await,
        None => std::future::pending::<Result<T, tui::Error>>().await,
    };
    *boot = None;
    raised
}
#[cfg(test)]
mod tests;
