//! The splash's tests: the art law (the user's sculpt held whole —
//! the 8×53 floor, the alphabet, the digest computed from the
//! user's own bytes), the first paint (the bare word, the 21
//! shades, the bold), the grain's frozen oracle (the approved
//! speckle, cell for cell, and the extremes' laws), the boot line
//! and the subtitle's seats, the dwell knob, the stage's four
//! timing laws, and the TV de-sync — the schedule pinned tear by
//! tear (the opening, the default sequence, the long run), the
//! torn frames' cells pinned shade by shade, the release, and the
//! narrow glass's clip — the whole boot stage without a real
//! terminal.

use std::cell::Cell;
use std::io;
use std::rc::Rc;

use ratatui::Terminal;
use ratatui::backend::ClearType;
use ratatui::backend::TestBackend;
use ratatui::backend::WindowSize;
use ratatui::layout::Position;
use ratatui::layout::Size;
use snafu::IntoError;
use tokio::time::Duration;

use crate::cli::glyphs::Glyphs;

use super::*;

/// The tests' clock: every duration below is a virtual-time
/// fact — the stage loop runs under paused tokio time, and the
/// assertions name exact frames and exact instants.
fn io_error() -> io::Error {
    io::Error::other("the boot refused")
}

/// A draw-counting wrapper around a real `TestBackend` — the beat
/// discipline's own meter: how many frames the stage painted is
/// exactly how many times the backend saw a draw.
struct Counting {
    inner: TestBackend,
    draws: Rc<Cell<u32>>,
}

impl Backend for Counting {
    type Error = io::Error;

    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
    {
        self.draws.set(self.draws.get() + 1);
        self.inner.draw(content).map_err(|never| match never {})
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.inner.hide_cursor().map_err(|never| match never {})
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.inner.show_cursor().map_err(|never| match never {})
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        self.inner
            .get_cursor_position()
            .map_err(|never| match never {})
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        self.inner
            .set_cursor_position(position)
            .map_err(|never| match never {})
    }

    fn clear(&mut self) -> io::Result<()> {
        self.inner.clear().map_err(|never| match never {})
    }

    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        self.inner
            .clear_region(clear_type)
            .map_err(|never| match never {})
    }

    fn size(&self) -> io::Result<Size> {
        self.inner.size().map_err(|never| match never {})
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        self.inner.window_size().map_err(|never| match never {})
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush().map_err(|never| match never {})
    }
}

fn counting_terminal() -> (Terminal<Counting>, Rc<Cell<u32>>) {
    let (inner, draws) = (TestBackend::new(80, 24), Rc::new(Cell::new(0)));
    let terminal = Terminal::new(Counting {
        inner,
        draws: Rc::clone(&draws),
    })
    .expect("the terminal");
    (terminal, draws)
}

/// THE ART LAW: the user's sculpt, held whole — the 8×53 floor,
/// the ten-token alphabet single-width beside the space, 145
/// inked cells, the skull's tooth worn exactly once, every inked
/// cell inside its shape's pitch window, the absolute pins at the
/// sculpt's corners, and THE DIGEST: the composition hashes to
/// the pin computed from the user's own bytes.
#[test]
fn the_art_is_the_user_sculpt_whole() {
    let logo = compose_logo();
    assert_eq!(logo.len(), usize::from(LOGO_ROWS), "eight rows");
    assert!(
        logo.iter().all(|row| row.len() == usize::from(LOGO_COLS)),
        "53 columns a row"
    );
    // The alphabet: exactly the ten tokens' code points beside
    // the space, every one single-width (the palette law).
    let mut alphabet: Vec<char> = logo
        .iter()
        .flatten()
        .copied()
        .filter(|ch| *ch != ' ')
        .collect();
    alphabet.sort();
    alphabet.dedup();
    let expected = [
        '\u{2580}', '\u{2588}', '\u{2596}', '\u{2597}', '\u{2598}', '\u{2599}', '\u{259b}',
        '\u{259c}', '\u{259d}', '\u{259f}',
    ];
    assert_eq!(alphabet, expected, "the ten-token alphabet, no stranger");
    for ch in &alphabet {
        assert_eq!(
            unicode_width::UnicodeWidthStr::width(ch.to_string().as_str()),
            1,
            "single-width: {ch:?}"
        );
    }
    // 145 inked cells; the tooth exactly once.
    let inked = logo.iter().flatten().filter(|ch| **ch != ' ').count();
    assert_eq!(inked, 145, "the sculpt's cell count");
    assert_eq!(
        logo.iter()
            .flatten()
            .filter(|ch| **ch == '\u{259d}')
            .count(),
        1,
        "the skull's left tooth, worn once"
    );
    // The pitch: outside the nine shapes' windows the floor stays
    // bare — every inked cell belongs to a shape's six columns
    // and lift rows.
    let mut covered = vec![vec![false; usize::from(LOGO_COLS)]; usize::from(LOGO_ROWS)];
    for (pitch, (shape, lift)) in SHAPES.iter().enumerate() {
        let rows = shape.split('|').count();
        let y0 = (1 + i32::from(*lift)) as usize;
        for dy in 0..rows {
            for dx in 0..5 {
                covered[y0 + dy][6 * pitch + dx] = true;
            }
        }
    }
    for (y, row) in logo.iter().enumerate() {
        for (x, ch) in row.iter().enumerate() {
            if *ch != ' ' {
                assert!(covered[y][x], "inked cell outside the pitch: ({x}, {y})");
            }
        }
    }
    // Absolute pins, straight off the user's bytes: the sculpt's
    // corners and the skull's tooth.
    assert_eq!(logo[1][0], '\u{259f}', "n's top-left");
    assert_eq!(logo[0][52], '\u{2599}', "the final c's top-right");
    assert_eq!(logo[4][24], '\u{259d}', "the skull's left tooth");
    assert_eq!(logo[7][30], '\u{259b}', "the p descender's tail");
    // THE DIGEST — the independent pin: start
    // 0xcbf29ce484222325, per cell row-major blanks included one
    // xor+mul (wrapping u64). The transcription cannot drift past
    // this: the pin was computed from the user's message bytes,
    // not from the token table.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for row in &logo {
        for ch in row {
            h ^= u64::from(u32::from(*ch));
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    }
    assert_eq!(h, 0x5c14_c1b0_2d1c_bca2, "the sculpt's digest");
}

/// THE 21 SHADES — the three ramps' full vocabulary as the test's
/// own literals (not the theme's arithmetic): every inked cell of
/// the word must wear one of exactly these.
const SHADES: [Color; 21] = [
    // necro — light purple falling to slate
    Color::Rgb(0xd9, 0xb8, 0xff),
    Color::Rgb(0xc1, 0xa8, 0xec),
    Color::Rgb(0xaa, 0x99, 0xd9),
    Color::Rgb(0x92, 0x89, 0xc6),
    Color::Rgb(0x7a, 0x79, 0xb2),
    Color::Rgb(0x63, 0x6a, 0x9f),
    Color::Rgb(0x4b, 0x5a, 0x8c),
    // the skull — aged bone
    Color::Rgb(0xf9, 0xf2, 0xe5),
    Color::Rgb(0xe8, 0xdf, 0xcd),
    Color::Rgb(0xd7, 0xcc, 0xb6),
    Color::Rgb(0xc5, 0xb8, 0x9e),
    Color::Rgb(0xb4, 0xa5, 0x87),
    Color::Rgb(0xa3, 0x92, 0x6f),
    // proc — grey
    Color::Rgb(0xc8, 0xcb, 0xd4),
    Color::Rgb(0xb8, 0xbb, 0xc5),
    Color::Rgb(0xa7, 0xab, 0xb6),
    Color::Rgb(0x97, 0x9b, 0xa7),
    Color::Rgb(0x87, 0x8b, 0x98),
    Color::Rgb(0x77, 0x7b, 0x89),
    Color::Rgb(0x66, 0x6b, 0x7a),
    Color::Rgb(0x56, 0x5b, 0x6b),
];

/// THE FIRST PAINT, pinned: frame 0 is the COMPLETE word — the
/// bare sculpt floating centered (air on every side, no border
/// anywhere), every inked cell in one of the 21 shades and BOLD,
/// the blanks bare over the page wash — and the jaw wears its
/// hand-written shades.
#[test]
fn the_first_paint_is_the_bare_word() {
    let mut splash = Splash::new(&Glyphs::ASCII);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the terminal");
    terminal.draw(|frame| splash.paint(frame)).expect("frame 0");
    let screen = terminal.backend().buffer();
    // 53×8 centered: x 13, rows 8–15 — air on every side.
    let (x, y) = (13, 8);
    assert_eq!(screen[(12, 8)].symbol(), " ", "air left of the word");
    assert_eq!(screen[(66, 8)].symbol(), " ", "air right of the word");
    assert_eq!(screen[(13, 7)].symbol(), " ", "air above the word");
    assert_eq!(screen[(13, 16)].symbol(), " ", "air below the word");
    // The sculpt itself, cell for cell against the composition.
    let logo = compose_logo();
    for (ry, row) in logo.iter().enumerate() {
        for (rx, want) in row.iter().enumerate() {
            assert_eq!(
                screen[(x + rx as u16, y + ry as u16)]
                    .symbol()
                    .chars()
                    .next(),
                Some(*want),
                "cell ({rx}, {ry}) of the word"
            );
        }
    }
    // Every inked cell wears one of the 21 shades and stands
    // BOLD; the blanks stay bare (no bold) over the wash.
    for (ry, row) in logo.iter().enumerate() {
        for (rx, ch) in row.iter().enumerate() {
            let cell = &screen[(x + rx as u16, y + ry as u16)];
            let bold = cell
                .style()
                .add_modifier
                .contains(ratatui::style::Modifier::BOLD);
            if *ch != ' ' {
                assert!(
                    cell.style().fg.is_some_and(|fg| SHADES.contains(&fg)),
                    "an inked cell off the ramps: ({rx}, {ry})"
                );
                assert!(bold, "the word stands bold: ({rx}, {ry})");
            } else {
                assert!(!bold, "bold leaked to a blank: ({rx}, {ry})");
            }
        }
    }
    // The page wash under everything — bare corner, air, word
    // alike (the word's spans set fg only).
    assert_eq!(screen[(0, 0)].style().bg, Some(PAGE));
    assert_eq!(screen[(79, 23)].style().bg, Some(PAGE));
    assert_eq!(screen[(12, 8)].style().bg, Some(PAGE));
    assert_eq!(screen[(37, 12)].style().bg, Some(PAGE));
    // CELL-EXACT PINS on the skull's jaw (art row 4) and necro's
    // first row — hand-written literals, the grain's arithmetic
    // judged against constants:
    assert_eq!(screen[(37, 12)].symbol(), "\u{259d}", "the left tooth");
    assert_eq!(
        screen[(37, 12)].style().fg,
        Some(Color::Rgb(0xb4, 0xa5, 0x87)),
        "the tooth on the jaw's own shade"
    );
    assert_eq!(
        screen[(38, 12)].style().fg,
        Some(Color::Rgb(0xa3, 0x92, 0x6f)),
        "the dark grain sinks one step on the jaw"
    );
    assert_eq!(
        screen[(39, 12)].style().fg,
        Some(Color::Rgb(0xb4, 0xa5, 0x87)),
        "the skull's own row shade"
    );
    assert_eq!(
        screen[(13, 9)].style().fg,
        Some(Color::Rgb(0xc1, 0xa8, 0xec)),
        "necro's first row shade"
    );
}

/// THE APPROVED SPECKLE — the realization the user saw and
/// approved (`^` lighter than its row, `=` on it, `v` darker),
/// cell for cell: the grain's frozen oracle. Any drift in the
/// rule, the seed, the salt, or the bands shows here first.
#[test]
fn the_grain_walks_the_approved_speckle() {
    const SPECKLE: [&str; 8] = [
        "                                                =^^^=",
        "===^^       ===^= =^=^= ^==^=       ==^^= =^^=^ ==  =",
        "=^^=v ^==v^ ^=  = ^== = = = ^ ==^v= =^= = == ^= v^  =",
        "=   = =^ =v =v  v =     ==v^= =v ^^ v     ^= =v =v===",
        "v   = ^=vv= ==v== ^     =v==v ===v= v     =v===",
        "    = ==v=v                   v=v=v",
        "                              v",
        "                              =",
    ];
    let logo = compose_logo();
    for (y, row) in logo.iter().enumerate() {
        let mut line = String::new();
        for (x, ch) in row.iter().enumerate() {
            if *ch == ' ' {
                line.push(' ');
            } else {
                line.push(match grain_sign(x as u16, y as u16) {
                    -1 => '^',
                    1 => 'v',
                    _ => '=',
                });
            }
        }
        assert_eq!(line.trim_end(), SPECKLE[y], "the approved speckle, row {y}");
    }
}

/// THE GRAIN'S LAWS: no dark grain on a band's first row, no
/// light grain on its last — the light floats, the dark sinks —
/// and the two extreme shades are the grain's ALONE: the light
/// end only off a first row's lift, the deep end only off a last
/// row's sink, in the approved shares.
#[test]
fn the_grain_keeps_the_extremes_grain_only_and_the_edges_clean() {
    let logo = compose_logo();
    let mut light = 0usize;
    let mut dark = 0usize;
    for (y, row) in logo.iter().enumerate() {
        for (x, ch) in row.iter().enumerate() {
            if *ch == ' ' {
                continue;
            }
            let (lo, hi) = Word::at(x as u16).band();
            let d = hi - lo;
            let i = (y as u16).saturating_sub(lo).min(d);
            let sign = grain_sign(x as u16, y as u16);
            assert!(sign != 1 || i >= 1, "dark grain on a first row: ({x}, {y})");
            assert!(sign != -1 || i < d, "light grain on a last row: ({x}, {y})");
            let level = (1 + i32::from(i) + i32::from(sign)) as usize;
            if level == 0 {
                assert_eq!(sign, -1, "the light end is grain only: ({x}, {y})");
                assert_eq!(i, 0, "the light end rides a first row: ({x}, {y})");
                light += 1;
            }
            if level == usize::from(d) + 2 {
                assert_eq!(sign, 1, "the deep end is grain only: ({x}, {y})");
                assert_eq!(i, d, "the deep end rides a last row: ({x}, {y})");
                dark += 1;
            }
        }
    }
    assert_eq!(light, 10, "the light grain's approved share");
    assert_eq!(dark, 8, "the dark grain's approved share");
}

/// THE BOOT LINE: one row of air below the word, centered — the
/// session's own throbber walking the crate's rule and the plain
/// truth beside it. The throb turns on the SHARED
/// [`throb::STEP`], not the splash's own faster frames: 100ms
/// beats collect into 120ms pulses, so the first frame and the
/// first beat show the same glyph and only the third frame
/// (200ms, one full pulse) turns the cycle.
#[test]
fn the_boot_line_centers_under_the_word_and_throbs_on_the_crate_beat() {
    let mut splash = Splash::new(&Glyphs::ASCII);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the terminal");
    terminal.draw(|frame| splash.paint(frame)).expect("frame 0");
    let screen = terminal.backend().buffer();

    // The line lives at row 17 — one row of air below the word
    // (rows 8–15) — and centers: the ASCII face's glyph, one
    // space, and the truth are 43 cells; ratatui's centered line
    // puts the odd slack on the LEFT, so x starts at 19.
    assert_eq!(screen[(18, 16)].symbol(), " ", "the air between");
    assert_eq!(screen[(18, 17)].symbol(), " ", "the left padding");
    assert_eq!(screen[(19, 17)].symbol(), "-", "the throb's first glyph");
    assert_eq!(screen[(20, 17)].symbol(), " ", "the separator");
    let mut text = String::new();
    for x in 21..62 {
        text.push(screen[(x, 17)].symbol().chars().next().unwrap_or(' '));
    }
    assert_eq!(text, "Making local development awesome again...");
    assert_eq!(screen[(62, 17)].symbol(), " ", "the right padding");
    // The truth rides bare — the terminal's default fg (Reset),
    // never a themed color: only the glyph would carry one.
    assert_eq!(screen[(21, 17)].style().fg, Some(Color::Reset));

    // THE CRATE'S BEAT: one splash frame later (100ms) the throb
    // has not turned — 100ms is not yet a pulse.
    splash.tick = 1;
    terminal.draw(|frame| splash.paint(frame)).expect("frame 1");
    let screen = terminal.backend().buffer();
    assert_eq!(screen[(19, 17)].symbol(), "-", "no pulse yet");

    // Two frames (200ms): one full pulse — the cycle turns.
    splash.tick = 2;
    terminal.draw(|frame| splash.paint(frame)).expect("frame 2");
    let screen = terminal.backend().buffer();
    assert_eq!(
        screen[(19, 17)].symbol(),
        "\\",
        "one pulse — the cycle turned"
    );
}

/// THE DWELL KNOB: `NECROPROC_SPLASH_DWELL` rides over the
/// constant only when it parses as milliseconds — absent, empty,
/// or garbage falls back, so a typoed var never stretches a
/// production boot.
#[test]
fn the_dwell_knob_wins_only_when_parseable() {
    assert_eq!(dwell_from(None), DWELL, "absent is the constant");
    assert_eq!(dwell_from(Some("")), DWELL, "empty is the constant");
    assert_eq!(dwell_from(Some("soon")), DWELL, "garbage is the constant");
    assert_eq!(
        dwell_from(Some("4000")),
        Duration::from_millis(4000),
        "parseable milliseconds ride over"
    );
}

/// The tests' boot future: any payload, the stage's own error —
/// pinned, so the stage may retire it mid-loop.
type Boot = std::pin::Pin<Box<dyn Future<Output = Result<u8, tui::Error>>>>;

/// THE SUBTITLE: one row of air ABOVE the word, centered — the
/// mirror of the boot line, the splash's word in the ordinary
/// tongue.
#[test]
fn the_subtitle_sits_above_the_word_and_centers() {
    let mut splash = Splash::new(&Glyphs::ASCII);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the terminal");
    terminal.draw(|frame| splash.paint(frame)).expect("frame 0");
    let screen = terminal.backend().buffer();

    // The line lives at row 6 — one row of air above the word
    // (rows 8–15) — and centers: 28 cells, even slack, so x
    // starts at 26.
    assert_eq!(screen[(25, 6)].symbol(), " ", "the left padding");
    let mut text = String::new();
    for x in 26..54 {
        text.push(screen[(x, 6)].symbol().chars().next().unwrap_or(' '));
    }
    assert_eq!(text, "The terminal process manager");
    assert_eq!(screen[(54, 6)].symbol(), " ", "the right padding");
    // Bare — the terminal's default fg, like the truth below.
    assert_eq!(screen[(26, 6)].style().fg, Some(Color::Reset));
    // And the row between is air — the word's first row stands
    // at row 8, where only the final c's top touches (cols 48–52).
    assert_eq!(screen[(40, 7)].symbol(), " ");
    assert_eq!(screen[(13, 8)].symbol(), " ");
    assert_eq!(screen[(61, 8)].symbol().chars().next(), Some('\u{259f}'));
}
/// THE DISMISSAL LAW, both gates: the truth alone does not
/// dismiss (the splash holds its dwell), and the dwell alone does
/// not dismiss (a slow boot keeps the splash walking). With the
/// truth landing instantly, the stage returns at exactly the
/// dwell — thirty-one frames for a 3000ms dwell on the 100ms beat.
#[tokio::test(start_paused = true)]
async fn the_stage_holds_the_full_dwell_even_when_the_truth_is_early() {
    let (mut terminal, draws) = counting_terminal();
    let mut boot: Option<Boot> = Some(Box::pin(async { Ok(7) }));
    let started = tokio::time::Instant::now();
    let truth = stage(&mut terminal, &mut boot, &Glyphs::ASCII)
        .await
        .expect("the stage dismisses");
    assert_eq!(truth, 7);
    assert_eq!(
        started.elapsed(),
        DWELL,
        "the dwell held in full — the truth did not rush the splash"
    );
    // Frame 0 + one per beat: 1 + 3000/100.
    assert_eq!(draws.get(), 31, "one frame per beat, no free-running tick");
}

/// A SLOW BOOT: the dwell passes with the truth still walking —
/// the splash keeps beating (the frames keep firing) until the
/// truth lands, however late, and only then dismisses.
#[tokio::test(start_paused = true)]
async fn a_slow_boot_keeps_the_splash_walking_past_the_dwell() {
    let (mut terminal, draws) = counting_terminal();
    let mut boot: Option<Boot> = Some(Box::pin(async {
        // The slow boot must OUTLAST the dwell (3800ms > 3000ms), or
        // the dwell dismisses first and this law inverts.
        tokio::time::sleep(DWELL + Duration::from_millis(800)).await;
        Ok(3)
    }));
    let started = tokio::time::Instant::now();
    let truth = stage(&mut terminal, &mut boot, &Glyphs::ASCII)
        .await
        .expect("the stage dismisses");
    assert_eq!(truth, 3);
    assert_eq!(
        started.elapsed(),
        DWELL + Duration::from_millis(800),
        "the splash walked until the truth landed"
    );
    assert!(draws.get() > 31, "the frames kept firing past the dwell");
}

/// THE FAILURE GATE: a dead daemon yields the splash at once —
/// well before the dwell — and the first paint still happened
/// (the splash was up, never masking, never blank).
#[tokio::test(start_paused = true)]
async fn a_connect_failure_yields_the_splash_at_once() {
    let (mut terminal, draws) = counting_terminal();
    let mut boot: Option<Boot> = Some(Box::pin(async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        Err(tui::IoSnafu {
            action: "the boot refused",
        }
        .into_error(io_error()))
    }));
    let started = tokio::time::Instant::now();
    let outcome = stage(&mut terminal, &mut boot, &Glyphs::ASCII).await;
    assert!(outcome.is_err(), "the failure rode through");
    assert!(
        started.elapsed() < DWELL,
        "the splash yielded before the dwell elapsed"
    );
    assert!(draws.get() >= 1, "the first paint stood before the failure");
}

/// THE FIRST-PAINT BOUND: with the boot never landing, the stage
/// still paints — the word is on the glass while the daemon is
/// being asked, not after. The timeout only ends the loop; the
/// draw count proves the paint came first.
#[tokio::test(start_paused = true)]
async fn the_splash_paints_while_the_boot_is_still_walking() {
    let (mut terminal, draws) = counting_terminal();
    let mut boot: Option<Boot> = Some(Box::pin(std::future::pending()));
    let walk = stage(&mut terminal, &mut boot, &Glyphs::ASCII);
    tokio::time::timeout(Duration::from_secs(10), walk)
        .await
        .expect_err("a pending boot never dismisses");
    assert!(draws.get() > 1, "the frames painted while the boot walked");
}

/// THE SCHEDULE'S OPENING: ticks below 5 are always quiet — the
/// first tear is GUARANTEED 500ms after the first paint, the eye
/// taking the word before it slips — and tick 5 tears with its
/// pinned fields. The default sequence then follows literal by
/// literal (seed 100085): the seven tears of the default dwell
/// (ticks 0..=30 paint on a 3s dwell), the ticks between them
/// standing whole, the eight tears of the first five seconds past
/// the dwell, and the quiet ticks around those too.
#[test]
fn the_schedule_opens_quiet_and_tears_on_its_pin() {
    for tick in 0..FIRST_DESYNC {
        assert!(desync_at(tick).is_none(), "tick {tick} tore early");
    }
    let tears = [
        (5, (3, 2, 1, Filter::Cyan)),
        (9, (5, 2, -1, Filter::Magenta)),
        (11, (3, 1, 1, Filter::Negative)),
        (14, (5, 1, -1, Filter::Plain)),
        (21, (3, 2, 1, Filter::Plain)),
        (23, (4, 1, 1, Filter::Magenta)),
        (26, (6, 2, -1, Filter::Plain)),
    ];
    for (tick, (top, rows, dx, filter)) in tears {
        assert_eq!(
            desync_at(tick),
            Some(Desync {
                top,
                rows,
                dx,
                filter,
            }),
            "tick {tick}'s pinned tear"
        );
    }
    for tick in [
        6, 7, 8, 10, 12, 13, 15, 16, 17, 18, 19, 20, 22, 24, 25, 27, 28, 29, 30,
    ] {
        assert!(desync_at(tick).is_none(), "tick {tick} tore off the pin");
    }
    // Past the dwell the schedule keeps its law: the pinned eight
    // tears of the first five seconds, the ticks between quiet.
    for tick in [31, 32, 35, 36, 40, 41, 43, 47] {
        assert!(desync_at(tick).is_some(), "tick {tick} stood quiet");
    }
    for tick in [33, 34, 37, 38, 39, 42, 44, 45, 46, 48, 49] {
        assert!(desync_at(tick).is_none(), "tick {tick} tore off the pin");
    }
}

/// THE LONG RUN: the schedule's whole shape over ticks 5..=7999 —
/// 1989 tears of 7995 (24.88%), the four filters' shares, the two
/// directions', the one- and two-row bands', the longest
/// back-to-back run five — and EVERY tear inside the word: one or
/// two rows, the band fitting the eight, the slip ±1.
#[test]
fn the_desync_fields_stay_inside_the_word_over_the_long_run() {
    let mut tears = 0;
    let mut plain = 0;
    let mut magenta = 0;
    let mut cyan = 0;
    let mut negative = 0;
    let mut left = 0;
    let mut right = 0;
    let mut one_row = 0;
    let mut two_rows = 0;
    let mut longest = 0;
    let mut streak = 0;
    for tick in 5..8000u16 {
        match desync_at(tick) {
            None => streak = 0,
            Some(d) => {
                streak += 1;
                longest = longest.max(streak);
                tears += 1;
                assert!((1..=2).contains(&d.rows), "rows off the dial: {d:?}");
                assert!(
                    usize::from(d.top) + usize::from(d.rows) <= usize::from(LOGO_ROWS),
                    "the band left the word: {d:?}"
                );
                assert!(d.dx == 1 || d.dx == -1, "the slip off its ±1: {d:?}");
                match d.filter {
                    Filter::Plain => plain += 1,
                    Filter::Magenta => magenta += 1,
                    Filter::Cyan => cyan += 1,
                    Filter::Negative => negative += 1,
                }
                if d.dx == 1 {
                    right += 1;
                } else {
                    left += 1;
                }
                if d.rows == 1 {
                    one_row += 1;
                } else {
                    two_rows += 1;
                }
            }
        }
    }
    assert_eq!(tears, 1989, "1989 tears of 7995 (24.88%)");
    assert_eq!(plain, 489, "plain's share");
    assert_eq!(magenta, 484, "magenta's share");
    assert_eq!(cyan, 479, "cyan's share");
    assert_eq!(negative, 537, "negative's share");
    assert_eq!(left, 1015, "left slips");
    assert_eq!(right, 974, "right slips");
    assert_eq!(one_row, 1003, "one-row bands");
    assert_eq!(two_rows, 986, "two-row bands");
    assert_eq!(longest, 5, "the longest back-to-back run");
}

/// The word painted at a tick: a fresh splash, the tick set, one
/// draw on the 80×24 TestBackend — the word at x 13, rows 8–15,
/// the tear's air at x 12 and x 66.
fn painted_at(tick: u16) -> Terminal<TestBackend> {
    let mut splash = Splash::new(&Glyphs::ASCII);
    splash.tick = tick;
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the terminal");
    terminal
        .draw(|frame| splash.paint(frame))
        .expect("the paint");
    terminal
}

/// THE TORN FRAMES, cell-exact: each tear of the default sequence
/// pins its band's cells — the slip's landing, the vacated column,
/// the filter's shade — at the 80×24 glass (the pins are screen
/// cells). Every shade named is a hand-written literal, the tint
/// arithmetic judged against constants; every glyph is the art's
/// own ten — no new glyphs on any torn frame.
#[test]
fn the_torn_frames_wear_their_pinned_cells() {
    // TICK 5 — rows 3–4, RIGHT, CYAN: the tooth's still cell left
    // bare, the tooth landed one right in its cyan tint; row 3's
    // last cell spilled into the right air, its first column
    // vacated, the next cell in its tint.
    let terminal = painted_at(5);
    let screen = terminal.backend().buffer();
    assert_eq!(
        screen[(37, 12)].symbol(),
        " ",
        "tick 5: the tooth's seat vacated"
    );
    assert_eq!(
        screen[(38, 12)].symbol(),
        "\u{259d}",
        "tick 5: the tooth slipped one right"
    );
    assert_eq!(
        screen[(38, 12)].style().fg,
        Some(Color::Rgb(0x9d, 0xcb, 0xc9)),
        "tick 5: the tooth's cyan tint"
    );
    assert_eq!(
        screen[(66, 11)].symbol(),
        "\u{259b}",
        "tick 5: row 3's tail in the right air"
    );
    assert_eq!(
        screen[(66, 11)].style().fg,
        Some(Color::Rgb(0x89, 0xc0, 0xd1)),
        "tick 5: the tail's cyan tint"
    );
    assert_eq!(
        screen[(13, 11)].symbol(),
        " ",
        "tick 5: row 3's first column bare"
    );
    assert_eq!(
        screen[(14, 11)].style().fg,
        Some(Color::Rgb(0x8e, 0xbf, 0xe5)),
        "tick 5: the slip's neighbor tinted"
    );

    // TICK 9 — rows 5–6, LEFT, MAGENTA: the `n`'s row-5 cell slipped
    // into its left air, its own seat bare; the `p` descender's row-6
    // cell in its magenta tint.
    let terminal = painted_at(9);
    let screen = terminal.backend().buffer();
    assert_eq!(screen[(17, 13)].symbol(), " ", "tick 9: the seat vacated");
    assert_eq!(
        screen[(16, 13)].symbol(),
        "\u{259c}",
        "tick 9: the cell slipped one left"
    );
    assert_eq!(
        screen[(16, 13)].style().fg,
        Some(Color::Rgb(0xbb, 0x72, 0xb5)),
        "tick 9: the magenta tint"
    );
    assert_eq!(
        screen[(42, 14)].style().fg,
        Some(Color::Rgb(0xb5, 0x6c, 0x9e)),
        "tick 9: the tail's cell in its tint"
    );

    // TICK 11 — row 3, RIGHT, NEGATIVE: the tail's ramp read upside
    // down; `necro`'s middle level maps to itself; the tooth's row
    // untouched — its still shade stands.
    let terminal = painted_at(11);
    let screen = terminal.backend().buffer();
    assert_eq!(
        screen[(66, 11)].style().fg,
        Some(Color::Rgb(0x97, 0x9b, 0xa7)),
        "tick 11: the tail flipped"
    );
    assert_eq!(
        screen[(14, 11)].style().fg,
        Some(Color::Rgb(0x92, 0x89, 0xc6)),
        "tick 11: the middle shade survives the flip"
    );
    assert_eq!(
        screen[(37, 12)].style().fg,
        Some(Color::Rgb(0xb4, 0xa5, 0x87)),
        "tick 11: the tooth untouched off the band"
    );

    // TICK 14 — row 5, LEFT, PLAIN: the same slip as tick 9, only
    // the row's own shade — displacement without discoloration.
    let terminal = painted_at(14);
    let screen = terminal.backend().buffer();
    assert_eq!(
        screen[(16, 13)].style().fg,
        Some(Color::Rgb(0x63, 0x6a, 0x9f)),
        "tick 14: the cell's own shade rides"
    );

    // TICK 21 — rows 3–4, RIGHT, PLAIN: the tooth one right in its
    // own grain shade, its still cell bare.
    let terminal = painted_at(21);
    let screen = terminal.backend().buffer();
    assert_eq!(
        screen[(37, 12)].symbol(),
        " ",
        "tick 21: the still cell bare"
    );
    assert_eq!(
        screen[(38, 12)].style().fg,
        Some(Color::Rgb(0xb4, 0xa5, 0x87)),
        "tick 21: the tooth's own shade"
    );

    // TICK 23 — row 4, RIGHT, MAGENTA: the tooth one right, tinted.
    let terminal = painted_at(23);
    let screen = terminal.backend().buffer();
    assert_eq!(
        screen[(38, 12)].style().fg,
        Some(Color::Rgb(0xde, 0x8c, 0xaa)),
        "tick 23: the tooth's magenta tint"
    );

    // TICK 26 — rows 6–7, LEFT, PLAIN: the one-cell tail slips
    // alone — the descender's two cells one left in their own
    // shades, their vacated column bare both rows.
    let terminal = painted_at(26);
    let screen = terminal.backend().buffer();
    assert_eq!(
        screen[(42, 14)].symbol(),
        "\u{2588}",
        "tick 26: the tail's body slipped"
    );
    assert_eq!(
        screen[(42, 14)].style().fg,
        Some(Color::Rgb(0x56, 0x5b, 0x6b)),
        "tick 26: the body's own shade"
    );
    assert_eq!(
        screen[(42, 15)].symbol(),
        "\u{259b}",
        "tick 26: the tail's tip slipped"
    );
    assert_eq!(
        screen[(42, 15)].style().fg,
        Some(Color::Rgb(0x66, 0x6b, 0x7a)),
        "tick 26: the tip's own shade"
    );
    assert_eq!(
        screen[(43, 14)].symbol(),
        " ",
        "tick 26: the vacated column"
    );
    assert_eq!(
        screen[(43, 15)].symbol(),
        " ",
        "tick 26: the vacated column, row 7"
    );
}

/// THE RELEASE: a tear lasts exactly ONE frame — the next quiet
/// tick repaints the still over the whole 55×8 field, cell for
/// cell, symbol and style both, as does every quiet tick of the
/// dwell. The first paint is the still, and the still returns.
#[test]
fn the_release_repaints_the_still_cell_for_cell() {
    let mut splash = Splash::new(&Glyphs::ASCII);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the terminal");
    terminal
        .draw(|frame| splash.paint(frame))
        .expect("the still");
    // The field: 55 wide at x 12, rows 8–15 — the padded lines'
    // whole footprint.
    let still: Vec<ratatui::buffer::Cell> = (8..16)
        .flat_map(|y| (12..67).map(move |x| (x, y)))
        .map(|(x, y)| terminal.backend().buffer()[(x, y)].clone())
        .collect();
    splash.tick = 5;
    terminal
        .draw(|frame| splash.paint(frame))
        .expect("the tear");
    for tick in [6u16, 7, 10] {
        splash.tick = tick;
        terminal
            .draw(|frame| splash.paint(frame))
            .expect("the release");
        for (k, want) in still.iter().enumerate() {
            let x = 12 + (k % 55) as u16;
            let y = 8 + (k / 55) as u16;
            assert_eq!(
                &terminal.backend().buffer()[(x, y)],
                want,
                "tick {tick}: cell ({x}, {y}) left the still"
            );
        }
    }
}

/// THE CLIP: on a 54-column glass there is no air beside the word —
/// the field hugs the edge and the slip loses its column off the
/// glass — and the paint never panics. The word keeps its cells:
/// the quiet rows seated whole (the tooth, the word's far corner),
/// the tear's cells landed in the filter's shade.
#[test]
fn a_narrow_glass_clips_the_slip_and_never_panics() {
    // TICK 9: rows 5–6, LEFT, MAGENTA.
    let mut splash = Splash::new(&Glyphs::ASCII);
    splash.tick = 9;
    let mut terminal = Terminal::new(TestBackend::new(54, 24)).expect("the terminal");
    terminal
        .draw(|frame| splash.paint(frame))
        .expect("the torn paint on the narrow glass");
    let screen = terminal.backend().buffer();
    // The quiet rows seated whole: the tooth (art col 24, row 4 —
    // quiet on tick 9) and the word's far corner (the final c's
    // top-right, art col 52, row 0).
    assert_eq!(
        screen[(25, 12)].symbol(),
        "\u{259d}",
        "the tooth keeps its seat on the narrow glass"
    );
    assert_eq!(
        screen[(53, 8)].symbol(),
        "\u{2599}",
        "the word's far corner keeps its seat"
    );
    // The tear's cells landed: the `n`'s row-5 cell one left in its
    // tint, the `p` descender's row-6 cell in its tint.
    assert_eq!(
        screen[(4, 13)].style().fg,
        Some(Color::Rgb(0xbb, 0x72, 0xb5)),
        "the slipped cell in its tint"
    );
    assert_eq!(
        screen[(30, 14)].style().fg,
        Some(Color::Rgb(0xb5, 0x6c, 0x9e)),
        "the tail's cell in its tint"
    );
}
