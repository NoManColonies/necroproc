//! The tear suite: the schedule pinned tick by tick, the long
//! run's whole shape, the torn frames cell-exact, the release
//! repainting the still, the narrow glass's clip — the word's TV
//! de-sync held against its every law.

use ratatui::Terminal;
use ratatui::backend::TestBackend;

use crate::cli::glyphs::Glyphs;

use super::*;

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
