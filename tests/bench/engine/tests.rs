//! The engine bench's own pins (the file law's child file): the
//! window's cells — both engines held to one window, on the product's
//! own type — the history column's law, the gate's criteria, the lesser
//! floor, and the table's arithmetic.

use super::*;

/// Both engines' windows over the same bytes — the pins' oracle: two
/// engines, one screen, one frame each.
fn windows(bytes: &[u8]) -> (Window, Window) {
    let mut vt100 = Parser::born();
    let mut ghostty = Ghostty::born();
    Engine::feed(&mut vt100, bytes);
    Engine::feed(&mut ghostty, bytes);
    let (mut ours, mut theirs) = (
        Window::new(ROWS.get(), COLS.get()),
        Window::new(ROWS.get(), COLS.get()),
    );
    Engine::window(&mut vt100, &mut ours);
    Engine::window(&mut ghostty, &mut theirs);
    (ours, theirs)
}

/// The first cell the two windows disagree on, if any.
fn disagreement(ours: &Window, theirs: &Window) -> Option<(u16, u16, Cell, Cell)> {
    (0..ROWS.get())
        .flat_map(|row| (0..COLS.get()).map(move |col| (row, col)))
        .find_map(|(row, col)| {
            let (a, b) = (ours.cell(row, col), theirs.cell(row, col));
            (a != b).then_some((row, col, a.cloned()?, b.cloned()?))
        })
}

/// A cell none of the five attributes sits on.
fn bare(cell: &Cell) -> bool {
    !(cell.bold() || cell.italic() || cell.underline() || cell.inverse() || cell.dim())
}

/// THE WINDOW'S CELLS: one repaint frame into both engines, and each
/// window is the pane's whole room — every cell filled, the two engines
/// agreeing cell for cell (text, both colours, the five attributes) —
/// and the screen is the one the frame left: one scroll, so frame row
/// r sits at pane row r − 1 in its own truecolor, every tenth column a
/// space, and the reverse-video status row on the bottom line.
#[test]
fn the_window_holds_the_panes_cells_on_both_engines() {
    let mut frame = Vec::new();
    Tape::Repaint.push_record(0, &mut frame);
    let (ours, theirs) = windows(&frame);

    assert_eq!(
        (ours.rows(), ours.cols()),
        (ROWS.get(), COLS.get()),
        "vt100's window is the child's grid"
    );
    assert_eq!(
        (theirs.rows(), theirs.cols()),
        (ROWS.get(), COLS.get()),
        "libghostty-vt's window is the child's grid"
    );
    if let Some((row, col, a, b)) = disagreement(&ours, &theirs) {
        panic!("row {row}, col {col}: vt100 {a:?} against libghostty-vt {b:?}");
    }
    assert_eq!(ours.cursor(), theirs.cursor(), "one cursor");
    assert_eq!((ours.offset(), theirs.offset()), (0, 0), "both live");

    for pane_row in 0..ROWS.get() - 1 {
        let frame_row = usize::from(pane_row + 1);
        let letter = char::from(b'a' + u8::try_from(frame_row % 26).expect("under 26")).to_string();
        let expected = |col: u16| if col % 10 == 9 { " " } else { letter.as_str() };
        for col in 0..COLS.get() {
            let cell = ours.cell(pane_row, col).expect("a cell inside the grid");
            assert_eq!(cell.text(), expected(col), "pane row {pane_row}, col {col}");
            assert_eq!(
                cell.fg(),
                Paint::Rgb(
                    u8::try_from(100 + frame_row * 5).expect("a frame's colour fits u8"),
                    80,
                    u8::try_from(200 - frame_row * 6).expect("a frame's colour fits u8"),
                ),
                "pane row {pane_row}: frame row {frame_row}'s truecolor"
            );
            assert_eq!(cell.bg(), Paint::Default);
            assert!(bare(cell), "a repaint row carries no attribute");
        }
    }

    let status = ROWS.get() - 1;
    assert_eq!(
        ours.cell(status, 1).expect("the cell").text(),
        "n",
        "the status row's word"
    );
    assert!(
        ours.cell(status, 1).is_some_and(|cell| cell.inverse()),
        "the status row is reverse video"
    );
    assert_eq!(ours.cell(status, 1).expect("the cell").fg(), Paint::Default);
    assert_eq!(
        ours.cell(status, 0).expect("the cell").text(),
        " ",
        "the status row opens with a space"
    );
}

/// THE WINDOW'S ATTRIBUTES AND GLYPHS: bold, italic and underline on
/// one cell, inverse and dim on the next, a truecolor foreground on an
/// indexed background on the third, and the spinner's braille and the
/// wheel of dharma after them (cited by code point) — and both engines'
/// windows carry the same cells.
#[test]
fn the_window_reads_the_attributes_and_the_glyphs_on_both_engines() {
    let bytes =
        "\x1b[1;3;4mB\x1b[0m\x1b[7;2mD\x1b[0m\x1b[38;2;1;2;3;48;5;17mT\x1b[0m\u{280B}\u{2638}";
    let (ours, theirs) = windows(bytes.as_bytes());
    if let Some((row, col, a, b)) = disagreement(&ours, &theirs) {
        panic!("row {row}, col {col}: vt100 {a:?} against libghostty-vt {b:?}");
    }

    let row = |col: u16| ours.cell(0, col).expect("a cell inside the grid").clone();
    assert_eq!(
        row(0),
        Cell::new(
            "B",
            Paint::Default,
            Paint::Default,
            Cell::BOLD | Cell::ITALIC | Cell::UNDERLINE,
        )
    );
    assert_eq!(
        row(1),
        Cell::new(
            "D",
            Paint::Default,
            Paint::Default,
            Cell::INVERSE | Cell::DIM
        )
    );
    assert_eq!(
        row(2),
        Cell::new("T", Paint::Rgb(1, 2, 3), Paint::Idx(17), 0)
    );
    assert_eq!(
        row(3),
        Cell::new("\u{280B}", Paint::Default, Paint::Default, 0),
        "the braille, three bytes inline"
    );
    assert_eq!(
        row(4),
        Cell::new("\u{2638}", Paint::Default, Paint::Default, 0)
    );
    assert_eq!(
        row(5),
        Cell::blank(),
        "the rest of the row is the default blank"
    );
    assert_eq!(ours.cursor(), theirs.cursor(), "one cursor");
}

/// THE WIDE LAW ON BOTH ENGINES (129): the CJK tape — wide glyphs, a
/// fullwidth comma, a cluster with a combining mark, and a wide glyph
/// seated on the screen's last column, where it cannot fit — is ONE
/// window on both engines, cell for cell and bit for bit: a head
/// carries the wide bit, its second column is a blank, and the glyph
/// that could not fit wraps whole to the next row.
#[test]
fn the_wide_tape_is_one_window_on_both_engines() {
    let mut tape = Vec::new();
    for n in 0..ROWS.get() as usize * 3 {
        Tape::Wide.push_record(n, &mut tape);
    }
    let (ours, theirs) = windows(&tape);
    if let Some((row, col, a, b)) = disagreement(&ours, &theirs) {
        let show = |window: &Window, row: u16| {
            (0..COLS.get())
                .map(|col| window.cell(row, col).map_or("?", |cell| cell.text()))
                .collect::<String>()
        };
        panic!(
            "row {row}, col {col}: vt100 {a:?} against libghostty-vt {b:?}\n  vt100: {:?}\n  libghostty-vt: {:?}",
            show(&ours, row),
            show(&theirs, row)
        );
    }
    assert_eq!(ours.cursor(), theirs.cursor(), "one cursor");

    // THE LAYOUT of the last record: its long row ends one column
    // short — the wide glyph there could not fit — and the glyph opens
    // the row under it, two columns wide.
    // (the record's own newline scrolls the wrapped glyph one row up)
    let (long, next) = (ROWS.get() - 3, ROWS.get() - 2);
    assert_eq!(
        ours.cell(long, 0).expect("the cell").text(),
        "I",
        "the record's INFO opens the row"
    );
    assert!(
        ours.cell(long, 5).is_some_and(|cell| cell.wide()),
        "a wide head"
    );
    assert_eq!(
        *ours.cell(long, 6).expect("the spacer"),
        Cell::blank(),
        "its spacer is blank"
    );
    assert!(
        ours.cell(long, COLS.get() - 1)
            .is_some_and(|cell| !cell.has_text()),
        "the last column stays empty: the glyph could not fit"
    );
    assert!(
        ours.cell(next, 0)
            .is_some_and(|cell| cell.wide() && cell.text() == "\u{7EC8}"),
        "the glyph wraps whole (U+7EC8, cited by code point)"
    );
    assert_eq!(*ours.cell(next, 1).expect("the spacer"), Cell::blank());
}

/// THE HISTORY COLUMN's LAW: the flood leaves both engines with
/// history — vt100 exactly its configured lines, libghostty-vt what
/// its byte budget leaves: never nothing (the module doc; the exact
/// count is the table's to print) — and the spinner's frames, which
/// never scroll, leave neither a row. The flood is a few screens past
/// the old limit: the smallest tape that fills both engines' history.
#[test]
fn both_engines_keep_history_on_the_flood_and_none_on_the_spinner() {
    fn history<E: Engine>(tape: &[u8]) -> usize {
        let mut engine = E::born();
        feed(&mut engine, tape, Shape::Parse);
        engine.scrollback_rows()
    }

    let mut flood = Vec::new();
    for n in 0..4 * SCROLLBACK {
        Tape::Yes.push_record(n, &mut flood);
    }
    let mut spinner = Vec::new();
    for n in 0..2_000 {
        Tape::Spinner.push_record(n, &mut spinner);
    }

    assert_eq!(
        history::<Parser>(&flood),
        SCROLLBACK,
        "vt100 keeps exactly the configured lines"
    );
    let kept = history::<Ghostty>(&flood);
    assert!(
        kept > 0,
        "libghostty-vt's byte budget keeps the flood's history: {kept} rows"
    );
    assert_eq!(
        history::<Parser>(&spinner),
        0,
        "the spinner never scrolls a row into vt100's history"
    );
    assert_eq!(history::<Ghostty>(&spinner), 0, "nor into libghostty-vt's");
}

/// THE GATE'S ARITHMETIC: `yes` at most half — the half itself met —
/// and every real tape no more than vt100's, the equal itself met; one
/// miss closes the shape.
#[test]
fn the_gate_reads_at_most_half_and_no_more() {
    assert!(
        shape_opens(&[0.5, 1.0, 1.0, 1.0]),
        "the bounds are met, not exceeded"
    );
    assert!(shape_opens(&[0.13, 0.06, 0.16, 0.52]));
    assert!(
        !shape_opens(&[0.51, 0.06, 0.16, 0.52]),
        "`yes` past the half"
    );
    assert!(
        !shape_opens(&[0.13, 1.01, 0.16, 0.52]),
        "a real tape past vt100's"
    );
}

/// THE LESSER FLOOR's LAW: a cell keeps the lower best of its two
/// orders, engine by engine — the history comes with the sample that
/// won — so an order's cost is never read as an engine's.
#[test]
fn the_lesser_floor_is_kept_engine_by_engine() {
    let sample = |best: f64, rows: usize| {
        let mut passes = [best + 1.0; PASSES];
        passes[0] = best;
        Sample {
            passes,
            scrollback_rows: rows,
        }
    };
    let parse_first = Pair {
        vt100: sample(47.8, 1000),
        ghostty: sample(6.1, 2783),
    };
    let window_first = Pair {
        vt100: sample(43.0, 1000),
        ghostty: sample(6.9, 2783),
    };
    let kept = parse_first.better(window_first);
    assert_eq!(kept.vt100.best(), 43.0, "vt100's lesser floor won");
    assert_eq!(kept.ghostty.best(), 6.1, "libghostty-vt's lesser floor won");
    assert_eq!(kept.vt100.scrollback_rows, 1000);
    assert_eq!(kept.ghostty.scrollback_rows, 2783);
    assert_eq!(kept.ratio(), 6.1 / 43.0);
}

/// THE TABLE'S ARITHMETIC: CPU ms per MiB divides by the tape's MiB —
/// one second over 4 MiB is 250 — and records a MiB count whole
/// records over the bytes they took.
#[test]
fn the_table_reports_cpu_ms_and_records_per_mib() {
    assert_eq!(ms_per_mib(1.0, 4 * MIB), 250.0);
    assert_eq!(ms_per_mib(0.0, TAPE), 0.0);
    assert_eq!(ms_per_mib(0.25, 4 * MIB), 62.5);

    assert_eq!(records_per_mib(1_398_102, 1_398_102 * 3), 349_525);
    assert_eq!(records_per_mib(1_000, MIB), 1_000);
}
