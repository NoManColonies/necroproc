//! The engine bench's own pins (the file law's child file): the
//! window's cells on the product's own type, the WRITTEN WINDOWS —
//! vt100's reading of each tape's final window, set down before the
//! crate left the tree (130) — the history column's law, the watch, the
//! lesser floor, and the table's arithmetic.

use std::fmt::Write as _;

use necroproc::screen::Cell;
use necroproc::screen::Paint;

use super::*;

/// The engine's window over some bytes: fed whole, read once.
fn window(bytes: &[u8]) -> Window {
    let mut engine = Engine::born();
    engine.feed(bytes);
    let mut into = Window::new(ROWS.get(), COLS.get());
    engine.window(&mut into);
    into
}

/// A whole tape through the client's shape, its FINAL window — the
/// window a pane is handed when the tape runs out.
fn final_window(tape: Tape) -> Window {
    let (bytes, _) = tape.build();
    let mut engine = Engine::born();
    feed(&mut engine, &bytes, Shape::ParseAndWindow);
    let mut into = Window::new(ROWS.get(), COLS.get());
    engine.window(&mut into);
    into
}

/// A cell none of the five attributes sits on.
fn bare(cell: &Cell) -> bool {
    !(cell.bold() || cell.italic() || cell.underline() || cell.inverse() || cell.dim())
}

// ---- THE WRITTEN WINDOWS ----

/// A window as the written windows hold it — THE RENDITION, readable:
/// the seat on two lines, then a row a line — its columns as text
/// (spaces up to a cell that carries a cluster, the cluster, a wide
/// head in two), a bar, and the styles that sit on its columns: a run
/// of cells in one style a piece, `c` naming its first and last column
/// and the parts that are not the terminal's default alone; a bar and
/// nothing else on a row that carries none. The history is not written
/// — the two engines kept it by different laws, and the table prints
/// the engine's own.
fn rendition(window: &Window) -> String {
    let mut out = String::new();
    let (row, col) = window.cursor();
    let _ = writeln!(out, "cursor {row} {col}");
    let _ = writeln!(out, "offset {}", window.offset());
    for row in 0..window.rows() {
        let mut text = String::new();
        let mut seated = 0u16;
        let mut runs = Vec::new();
        let mut open: Option<(u16, String)> = None;
        for at in 0..window.cols() {
            let cell = window.cell(row, at).expect("a cell inside the grid");
            if cell.has_text() {
                while seated < at {
                    text.push(' ');
                    seated += 1;
                }
                text.push_str(cell.text());
                seated += if cell.wide() { 2 } else { 1 };
            }
            let style = style_of(cell);
            let same =
                matches!((&open, &style), (Some((_, running)), Some(here)) if running == here);
            if same {
                continue;
            }
            if let Some((first, running)) = open.take() {
                runs.push(format!("c{first}-{} {running}", at - 1));
            }
            open = style.map(|here| (at, here));
        }
        if let Some((first, running)) = open {
            runs.push(format!("c{first}-{} {running}", window.cols() - 1));
        }
        let styles = if runs.is_empty() {
            "-".to_owned()
        } else {
            runs.join(" ")
        };
        let _ = writeln!(out, "{row:>2}|{text}|{styles}");
    }
    out
}

/// A cell's style beside the default — `None` when it carries none: the
/// two colours that are not the terminal's, the attributes that sit.
fn style_of(cell: &Cell) -> Option<String> {
    let mut parts = Vec::new();
    if cell.fg() != Paint::Default {
        parts.push(format!("fg={:?}", cell.fg()));
    }
    if cell.bg() != Paint::Default {
        parts.push(format!("bg={:?}", cell.bg()));
    }
    for (on, name) in [
        (cell.bold(), "bold"),
        (cell.italic(), "italic"),
        (cell.underline(), "underline"),
        (cell.inverse(), "inverse"),
        (cell.dim(), "dim"),
    ] {
        if on {
            parts.push(name.to_owned());
        }
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// The five written windows, a file a tape.
const WRITTEN: [(&str, &str); 5] = [
    ("yes", include_str!("../fixtures/yes.window")),
    ("build-log", include_str!("../fixtures/build-log.window")),
    ("repaint", include_str!("../fixtures/repaint.window")),
    ("spinner", include_str!("../fixtures/spinner.window")),
    ("wide", include_str!("../fixtures/wide.window")),
];

/// THE WRITTEN WINDOWS: before vt100 left the tree its reading of each
/// tape's final window was set down — the whole tape, the pump's
/// chunks, a window after every chunk — and the engine's is the same
/// writing, cell for cell: every cluster, both colours, the five
/// attributes, the cursor and the seat.
#[test]
fn the_tapes_read_their_written_windows() {
    for (name, written) in WRITTEN {
        let tape = Tape::ALL
            .into_iter()
            .find(|tape| tape.label() == name)
            .expect("a tape of the bench");
        let ours = rendition(&final_window(tape));
        let theirs: String = written
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(|line| format!("{line}\n"))
            .collect();
        let mut at = 1usize;
        let mut ours_lines = ours.lines();
        let mut theirs_lines = theirs.lines();
        while let (Some(a), Some(b)) = (ours_lines.next(), theirs_lines.next()) {
            assert_eq!(
                a, b,
                "the `{name}` tape's final window, line {at}: the writing against the engine"
            );
            at += 1;
        }
        assert_eq!(
            (ours_lines.next(), theirs_lines.next()),
            (None, None),
            "the `{name}` tape's final window: the writing and the engine's end together"
        );
    }
}

// ---- THE WINDOW'S CELLS ----

/// THE WINDOW'S CELLS: one repaint frame into the engine, and the
/// window is the pane's whole room — every cell filled — and the screen
/// is the one the frame left: one scroll, so frame row r sits at pane
/// row r − 1 in its own truecolor, every tenth column a space, and the
/// reverse-video status row on the bottom line.
#[test]
fn the_window_holds_the_panes_cells() {
    let mut frame = Vec::new();
    Tape::Repaint.push_record(0, &mut frame);
    let ours = window(&frame);

    assert_eq!(
        (ours.rows(), ours.cols()),
        (ROWS.get(), COLS.get()),
        "the window is the child's grid"
    );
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
    assert_eq!(
        (ours.offset(), ours.history()),
        (0, 1),
        "live, and the frame's one scroll in the history"
    );
}

/// THE WINDOW'S ATTRIBUTES AND GLYPHS: bold, italic and underline on
/// one cell, inverse and dim on the next, a truecolor foreground on an
/// indexed background on the third, and the spinner's braille and the
/// wheel of dharma after them (cited by code point) — and the window
/// carries each as it was written.
#[test]
fn the_window_reads_the_attributes_and_the_glyphs() {
    let bytes =
        "\x1b[1;3;4mB\x1b[0m\x1b[7;2mD\x1b[0m\x1b[38;2;1;2;3;48;5;17mT\x1b[0m\u{280B}\u{2638}";
    let ours = window(bytes.as_bytes());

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
    assert_eq!(ours.cursor(), (0, 5), "the cursor sits past the last glyph");
}

/// THE WIDE LAW (129): the CJK tape — wide glyphs, a fullwidth comma, a
/// cluster with a combining mark, and a wide glyph seated on the
/// screen's last column, where it cannot fit: a head carries the wide
/// bit, its second column is a blank, and the glyph that could not fit
/// wraps whole to the next row.
#[test]
fn the_wide_tape_wraps_a_wide_glyph_whole() {
    let mut tape = Vec::new();
    for n in 0..ROWS.get() as usize * 3 {
        Tape::Wide.push_record(n, &mut tape);
    }
    let ours = window(&tape);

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

/// THE HISTORY COLUMN's LAW: the flood leaves the engine with history
/// — what its byte budget leaves: never nothing (the module doc; the
/// exact count is the table's to print) — and the spinner's frames,
/// which never scroll, leave not a row. The flood is a few screens past
/// the old daemon's thousand lines: the smallest tape that fills the
/// budget.
#[test]
fn the_engine_keeps_history_on_the_flood_and_none_on_the_spinner() {
    let mut flood = Vec::new();
    for n in 0..4_000 {
        Tape::Yes.push_record(n, &mut flood);
    }
    let mut spinner = Vec::new();
    for n in 0..2_000 {
        Tape::Spinner.push_record(n, &mut spinner);
    }
    let history = |tape: &[u8]| {
        let mut engine = Engine::born();
        feed(&mut engine, tape, Shape::Parse);
        engine.scrollback_rows()
    };

    let kept = history(&flood);
    assert!(
        kept > 0,
        "the byte budget keeps the flood's history: {kept} rows"
    );
    assert_eq!(
        history(&spinner),
        0,
        "the spinner never scrolls a row into history"
    );
}

// ---- THE WATCH, THE FLOOR, THE TABLE ----

/// THE WATCH'S ARITHMETIC: a cell inside its sealed range is `Within`
/// — the floor and the ceiling themselves within — under the floor
/// `Below`, over the ceiling `Above`; and every tape of the seal holds
/// both its shapes.
#[test]
fn the_watch_reads_within_below_and_above() {
    assert_eq!(
        watch(5.99, [5.91, 5.99]),
        Verdict::Within,
        "the ceiling is within"
    );
    assert_eq!(
        watch(5.91, [5.91, 5.99]),
        Verdict::Within,
        "the floor is within"
    );
    assert_eq!(watch(6.1, [5.91, 5.99]), Verdict::Above);
    assert_eq!(watch(5.9, [5.91, 5.99]), Verdict::Below);
    for tape in Tape::ALL {
        assert_ne!(
            Shape::Parse.sealed(tape.label()),
            Shape::ParseAndWindow.sealed(tape.label()),
            "{}: the seal holds a range a shape",
            tape.label()
        );
    }
}

/// THE LESSER FLOOR's LAW: a cell keeps the lower best of its two
/// orders — the history comes with the sample that won — so an order's
/// cost is never read as the engine's.
#[test]
fn the_lesser_floor_is_kept() {
    let sample = |best: f64, rows: usize| {
        let mut passes = [best + 1.0; PASSES];
        passes[0] = best;
        Sample {
            passes,
            scrollback_rows: rows,
        }
    };
    let parse_first = sample(6.9, 2819);
    let window_first = sample(6.1, 2783);
    let kept = parse_first.better(window_first);
    assert_eq!(kept.best(), 6.1, "the lesser floor won");
    assert_eq!(
        kept.scrollback_rows, 2783,
        "with the history of the sample that won"
    );
    assert_eq!(
        window_first.better(parse_first).best(),
        6.1,
        "whichever order is asked first"
    );
    let equal = sample(6.1, 2783).better(sample(6.1, 2819));
    assert_eq!(
        (equal.best(), equal.scrollback_rows),
        (6.1, 2783),
        "an equal floor keeps the first asked"
    );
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
