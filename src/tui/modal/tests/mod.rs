use std::io::Write as _;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::text::Line;
use tracing_subscriber::fmt::MakeWriter as _;

use super::ConfirmAction;
use super::Kind;
use super::Payload;
use crate::cli::glyphs::Glyphs;
use crate::entity::CrashReason;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::tui::driver::Tab;
use crate::util::logging::RingTee;
use crate::wire::ProcessSummary;

mod catalog;
mod diary;
mod field;
mod render;
mod rows;
mod search;
mod seat;
mod theme;

fn preset_item(name: impl Into<String>) -> crate::wire::PresetSummary {
    crate::wire::PresetSummary {
        name: PresetName::new(name),
        depends_on: Vec::new(),
        deferred: false,
    }
}

fn summary(name: &str, state: State) -> ProcessSummary {
    ProcessSummary {
        name: ProcessName::new(name),
        state,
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
        presets: vec![preset_item("default"), preset_item("pool")],
        depends_on: Vec::new(),
        cyclic: Vec::new(),
        deferred: false,
        cwd: None,
    }
}

fn name(line: &Line<'_>) -> String {
    line.spans
        .iter()
        .map(|span| span.content.to_string())
        .collect()
}

/// A whole-screen read of a TestBackend frame: one string per row,
/// the loop the diary units compare their frames with. The title
/// row and the glass interior are asserted separately there — the
/// title MOVES with the seat, the interior is where the law holds.
fn rows_of(kind: &mut Kind, terminal: &mut Terminal<TestBackend>) -> Vec<String> {
    rows_of_in(kind, &[], terminal)
}

/// The same read with the LIVE summaries the dropdown renders
/// from.
fn rows_of_in(
    kind: &mut Kind,
    summaries: &[ProcessSummary],
    terminal: &mut Terminal<TestBackend>,
) -> Vec<String> {
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                summaries,
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = &frame.buffer;
    (0..screen.area.height)
        .map(|y| {
            (0..screen.area.width)
                .map(|x| screen[(x, y)].symbol())
                .collect::<String>()
        })
        .collect()
}

/// THE GUTTER STANDS WHILE THE MARK WAITS: the wheel drifting the
/// cursor out of the glass leaves the selection unspoken — but the
/// two-cell gutter column STANDS (the spacing pinned always), every
/// row's text at its own column, and the hover's patched carets
/// landing in the gutter, never on the words (the operator's catch:
/// the collapsed column shoved the rows left and the cyan `>` onto
/// the text).
#[test]
fn the_gutter_stands_while_the_mark_waits() {
    let presets: Vec<crate::wire::PresetSummary> = (0..26)
        .map(|index| preset_item(format!("t{:02}", index + 1)))
        .collect();
    let mut kind =
        Kind::presets(&presets, None, &ProcessName::new("choir"), None).expect("the catalog opens");
    kind.set_hover(Some(10)); // t11 — in view after the drift.
    let mut terminal = Terminal::new(TestBackend::new(60, 24)).expect("the terminal");
    let first = rows_of(&mut kind, &mut terminal);
    // The opening glass parks the window on the cursor: the mark on
    // t01, the text column three cells inside the border (the rail,
    // then the gutter's two cells).
    assert!(
        first.iter().any(|row| row.contains("> t01")),
        "the opening mark on t01: {first:?}"
    );
    let text_at = first
        .iter()
        .find(|row| row.contains("t01"))
        .expect("t01 painted")
        .find("t01")
        .expect("the name's column");

    // THE DRIFT: one notch past the ceiling — the window at 8, the
    // cursor (t01) drifted out of the glass, its mark unspoken; the
    // hover holds its row (t11 now on the glass).
    kind.scroll_window(9, &[]);
    let second = rows_of(&mut kind, &mut terminal);
    let marked: Vec<&String> = second.iter().filter(|row| row.contains("> t")).collect();
    assert_eq!(
        marked.len(),
        1,
        "only the hover's row speaks a gutter mark — the drifted cursor's mark waits: {second:?}"
    );
    assert!(
        !second.iter().any(|row| row.contains("t01")),
        "the drifted cursor's row scrolled away: {second:?}"
    );
    // THE GUTTER STANDS: t09's text at the SAME column — the rows
    // never shifted left.
    let t09 = second
        .iter()
        .find(|row| row.contains("t09"))
        .expect("t09 painted");
    assert_eq!(
        t09.find("t09"),
        Some(text_at),
        "the text column held — the gutter never collapsed: {t09:?}"
    );
    assert!(!t09.contains("> "), "no mark on the unhovered row: {t09:?}");
    // THE HOVER'S CARETS IN THE GUTTER: t11's row speaks the patched
    // `>` head at the gutter's own cell and the ` <` tail — its text
    // at the very column its siblings keep.
    let t11 = second
        .iter()
        .find(|row| row.contains("t11"))
        .expect("t11 painted");
    assert!(
        t11.contains("> t11"),
        "the hover's patched head in the gutter: {t11:?}"
    );
    assert_eq!(
        t11.find("t11"),
        Some(text_at),
        "the hovered row's text at its own column: {t11:?}"
    );
    assert!(
        t11.contains("t11 <"),
        "the hover's tail closing t11: {t11:?}"
    );
}

/// The cursor's mark (the operator's ruling): a yellow `>` in the
/// gutter, the rows' own styles untouched — and no cell of the
/// modal inverts foreground/background.
#[test]
fn the_cursor_is_a_yellow_arrow_and_nothing_inverts() {
    let mut kind = Kind::presets(
        &[preset_item("chant"), preset_item("hum")],
        None,
        &ProcessName::new("choir"),
        None,
    )
    .expect("the catalog opens");
    let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = frame.buffer;

    // Exactly one cursor arrow, and it speaks yellow, bare of any
    // modifier.
    let arrows: Vec<(u16, u16)> = (0..screen.area.height)
        .flat_map(|y| (0..screen.area.width).map(move |x| (x, y)))
        .filter(|&(x, y)| screen[(x, y)].symbol() == ">")
        .collect();
    assert_eq!(arrows.len(), 1, "one cursor arrow: {arrows:?}");
    let (x, y) = arrows[0];
    let arrow = screen[(x, y)].style();
    assert_eq!(arrow.fg, Some(Color::Yellow));
    assert_eq!(arrow.add_modifier, Modifier::empty());

    // The rows keep their own styles: the cursor row's name wears
    // exactly what the sibling row's name wears (the gutter is two
    // cells, so the names open two cells past the arrow).
    let name_at = |row: u16| screen[(x + 2, row)].style();
    assert_eq!(name_at(y), name_at(y + 1));

    // Nothing anywhere inverts.
    for row in 0..screen.area.height {
        for col in 0..screen.area.width {
            assert!(
                !screen[(col, row)]
                    .style()
                    .add_modifier
                    .contains(Modifier::REVERSED),
                "no cell inverts at ({col}, {row})"
            );
        }
    }
}

/// THE HOVER WRAP: the `Moved` pick's row wraps `> row <` in the
/// wrap's cyan — the `<` hugging the row's line, the `>` patched
/// into its gutter — nothing else changes face.
#[test]
fn the_hovered_row_wraps_in_cyan_and_its_siblings_do_not() {
    let mut kind = Kind::presets(
        &[
            preset_item("chant"),
            preset_item("hum"),
            preset_item("drone"),
        ],
        None,
        &ProcessName::new("choir"),
        None,
    )
    .expect("the catalog opens");
    kind.set_hover(Some(1));
    let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = frame.buffer;

    // Two gutter arrows: the cursor's yellow and the hover's cyan,
    // the hover one row under the cursor (the picker opens its
    // cursor at 0; the hover sits at 1).
    let arrows: Vec<(u16, u16)> = (0..screen.area.height)
        .flat_map(|y| (0..screen.area.width).map(move |x| (x, y)))
        .filter(|&(x, y)| screen[(x, y)].symbol() == ">")
        .collect();
    assert_eq!(arrows.len(), 2, "one arrow per role: {arrows:?}");
    let yellow = arrows
        .iter()
        .copied()
        .find(|&(x, y)| screen[(x, y)].style().fg == Some(Color::Yellow))
        .expect("the cursor's yellow stands");
    let cyan = arrows
        .iter()
        .copied()
        .find(|&(x, y)| screen[(x, y)].style().fg == Some(Color::Cyan))
        .expect("the hover's cyan stands");
    assert_eq!(
        cyan.1,
        yellow.1 + 1,
        "the hover marks the row under the cursor's own"
    );

    // The hovered row's line carries the cyan tail: `hum <` — the
    // space of air, the marker, both speaking the wrap's face
    // (located by SYMBOL — byte indexes lie where the title's `·`
    // lives).
    let tail = (0..screen.area.width)
        .find(|&x| screen[(x, cyan.1)].symbol() == "<")
        .expect("the wrap hugs the row's tail");
    assert_eq!(
        screen[(tail, cyan.1)].style().fg,
        Some(Color::Cyan),
        "the `<` speaks the wrap's cyan"
    );
    assert_eq!(screen[(tail - 1, cyan.1)].symbol(), " ", "one air cell");
    assert_eq!(
        screen[(tail - 1, cyan.1)].style().fg,
        Some(Color::Cyan),
        "the air rides the wrap's span"
    );

    // The siblings stay bare — no marker anywhere but the hovered
    // row (the hint's words carry none, the title neither).
    for y in 0..screen.area.height {
        if y == cyan.1 {
            continue;
        }
        let row: String = (0..screen.area.width)
            .map(|x| screen[(x, y)].symbol())
            .collect();
        assert!(!row.contains('<'), "row {y} stays bare: {row:?}");
    }
}

/// THE YIELD AND THE RETURN: hover the cursor's own row and the
/// gutter goes cyan — the cursor's yellow yields while the mouse
/// holds it — and when the mouse leaves, the same single arrow is
/// back in its own yellow.
#[test]
fn the_hover_takes_the_gutter_on_coincide_and_the_yellow_returns() {
    let mut kind = Kind::presets(
        &[preset_item("chant"), preset_item("hum")],
        None,
        &ProcessName::new("choir"),
        None,
    )
    .expect("the catalog opens");
    kind.set_hover(Some(0)); // the cursor's own row
    let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");

    // On coincide: one arrow, and it speaks the wrap's cyan — the
    // yellow nowhere on the glass.
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = &frame.buffer;
    let arrows: Vec<(u16, u16)> = (0..screen.area.height)
        .flat_map(|y| (0..screen.area.width).map(move |x| (x, y)))
        .filter(|&(x, y)| screen[(x, y)].symbol() == ">")
        .collect();
    assert_eq!(arrows.len(), 1, "one role on one row: {arrows:?}");
    let (x, y) = arrows[0];
    assert_eq!(
        screen[(x, y)].style().fg,
        Some(Color::Cyan),
        "the hover wins the gutter on coincide"
    );
    let no_yellow = !(0..screen.area.height).any(|row| {
        (0..screen.area.width).any(|col| screen[(col, row)].style().fg == Some(Color::Yellow))
    });
    assert!(no_yellow, "the yellow yields wholly");

    // The mouse leaves: the same arrow back in its own yellow.
    kind.set_hover(None);
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = &frame.buffer;
    assert_eq!(screen[(x, y)].style().fg, Some(Color::Yellow), "it returns");
}

/// THE CHOOSER'S COLUMN LAW: the glass is content-fit centered — its
/// y band spans the screen's width, so the row axis alone cannot
/// tell a pointer BESIDE the glass from one ON it (every screen row
/// aligned with a glass row would light the hover). The column
/// gates against the glass's x extent: on-glass columns hit their
/// row, off-glass columns — left and right alike — answer nothing.
/// The hover and the row clicks ride this one hit-test.
#[test]
fn the_chooser_rows_column_gates_the_glasss_x_extent() {
    let mut kind = Kind::presets(
        &[preset_item("chant"), preset_item("hum")],
        None,
        &ProcessName::new("choir"),
        None,
    )
    .expect("the catalog opens");
    // The painted glass, pre-seated (the slot is the tests' stand-in
    // for the render's write-back): x 20..60, the title border y 5,
    // the two rows y 6 and 7, the bottom border y 8.
    *kind
        .modal_glass_slot()
        .expect("the chooser owns a glass slot") = Some(ratatui::layout::Rect {
        x: 20,
        y: 5,
        width: 40,
        height: 4,
    });

    // THE GLASS: an on-glass column hits its row — the edges
    // inclusive (the glass's own cells are the surface).
    assert_eq!(kind.chooser_row(20, 6, &[]), Some(0));
    assert_eq!(kind.chooser_row(30, 6, &[]), Some(0));
    assert_eq!(kind.chooser_row(59, 7, &[]), Some(1));

    // THE X GATE: rows aligned with the glass, columns beside it —
    // the old world lit these; the law blanks them.
    assert_eq!(
        kind.chooser_row(19, 6, &[]),
        None,
        "a column left of the glass is not the chooser"
    );
    assert_eq!(
        kind.chooser_row(60, 6, &[]),
        None,
        "a column past the right edge is not the chooser"
    );

    // THE Y GATE rides unchanged: the borders and the off-glass rows
    // answer nothing even on an on-glass column.
    assert_eq!(kind.chooser_row(30, 5, &[]), None, "the title border");
    assert_eq!(kind.chooser_row(30, 8, &[]), None, "the bottom border");
    assert_eq!(kind.chooser_row(30, 9, &[]), None, "below the glass");
    assert_eq!(kind.chooser_row(30, 4, &[]), None, "above the glass");
}

/// THE SCROLLED GLASS'S ONE ARITHMETIC: paint and hit-test speak the
/// STORED WINDOW — the walk settles it (the keys drag the view; the
/// answer clamped to the ceiling — the flush park), the hit-test
/// reading the same truth, so a click maps to the PAINTED index,
/// never the raw geometry. Without the shared window a scrolled
/// click seats the wrong row — the latent mis-seat, killed here
/// before a long catalog ever bites.
#[test]
fn the_scrolled_chooser_maps_the_painted_index() {
    let presets: Vec<crate::wire::PresetSummary> = (0..40)
        .map(|index| crate::wire::PresetSummary {
            name: PresetName::new(format!("preset-{index:02}")),
            depends_on: Vec::new(),
            deferred: false,
        })
        .collect();
    let mut kind =
        Kind::presets(&presets, None, &ProcessName::new("choir"), None).expect("the catalog opens");
    // The capped glass (the slot the tests' stand-in): the title
    // border y 5, twenty-two body rows, the bottom border y 28 — a
    // catalog of forty needs the window.
    *kind
        .modal_glass_slot()
        .expect("the chooser owns a glass slot") = Some(ratatui::layout::Rect {
        x: 20,
        y: 5,
        width: 40,
        height: 24,
    });

    // THE WALK to the last row — the picker's own wrap walk. The
    // settle parks at the CEILING (40 − 22 = 18, not the old 20).
    for _ in 0..39 {
        kind.down(&[]);
    }

    // THE WINDOW: the law parks the last row ON the bottom border —
    // offset 18, flush. The FIRST body row is preset 18 (the raw
    // geometry would have said 0: the mis-seat itself); the cursor's
    // own row preset 39 on the border's shoulder; the borders answer
    // nothing.
    assert_eq!(
        kind.chooser_row(30, 6, &[]),
        Some(18),
        "the first painted row is the window's own head"
    );
    for index in 19..=39 {
        let row = 6 + (index - 18) as u16;
        assert_eq!(kind.chooser_row(30, row, &[]), Some(index), "row {row}");
    }
    assert_eq!(
        kind.chooser_row(30, 27, &[]),
        Some(39),
        "the last row flush on the border's shoulder"
    );
    assert_eq!(
        kind.chooser_row(30, 28, &[]),
        None,
        "the bottom border is chrome"
    );
}

/// THE WRAP FITS: hovering the widest row — the row the glass's
/// width was cut to — grows the glass the wrap's own two cells, so
/// the `<` lands whole. A wrap clipped is a wrap half-true: the
/// hint floor's own law.
#[test]
fn the_wrap_never_clips_the_widest_row() {
    let wide = "a-preset-name-long-enough-to-bind-the-glasss-width";
    let mut kind = Kind::presets(
        &[preset_item(wide), preset_item("hum")],
        None,
        &ProcessName::new("choir"),
        None,
    )
    .expect("the catalog opens");
    kind.set_hover(Some(0)); // the binding row itself
    let mut terminal = Terminal::new(TestBackend::new(80, 10)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = &frame.buffer;
    let row_y = (0..screen.area.height)
        .find(|&y| {
            let line: String = (0..screen.area.width)
                .map(|x| screen[(x, y)].symbol())
                .collect();
            line.contains("a-preset-name")
        })
        .expect("the wide row renders");
    let row: String = (0..screen.area.width)
        .map(|x| screen[(x, row_y)].symbol())
        .collect();
    assert!(
        row.contains(&format!("{wide} <")),
        "the tail lands whole on the row that binds the width: {row:?}"
    );
}

/// THE CHOOSER KEYS' HINT: every selector glass names its map at the
/// bottom border's right corner — the walk, the dispatch, the close
/// — in the template's own face (key white, action dim), and the
/// glass grows to hold it (a hint clipped is a hint half-true).
#[test]
fn the_choosers_hint_their_keys_at_the_bottom_right() {
    let mut kind = Kind::presets(
        &[preset_item("chant"), preset_item("hum")],
        None,
        &ProcessName::new("choir"),
        None,
    )
    .expect("the catalog opens");
    let mut terminal = Terminal::new(TestBackend::new(60, 10)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = &frame.buffer;
    let y = (0..screen.area.height)
        .find(|&y| (0..screen.area.width).any(|x| screen[(x, y)].symbol() == "╙"))
        .expect("the bottom border row");
    let row: String = (0..screen.area.width)
        .map(|x| screen[(x, y)].symbol())
        .collect();
    assert!(
        row.trim_end().ends_with("select · esc close ╜"),
        "the hint rides the right corner: {row:?}"
    );

    // The template's own face on the cells: the walk's key white,
    // its action dim.
    let at = row.find("↑/↓ select").expect("the walk leg");
    let x = row[..at].chars().count() as u16;
    assert_eq!(
        screen[(x, y)].style().fg,
        Some(Color::White),
        "the key speaks white"
    );
    let action = x + "↑/↓ ".chars().count() as u16;
    assert!(
        screen[(action, y)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the action recedes dim"
    );
}

/// THE GLASS'S FRAME RECEDES: the border glyphs speak DIM — the
/// patch walks the perimeter after the render and dims the face's
/// own glyphs alone — while the speech riding the frame keeps the
/// faces it spoke: the title's prose bright, the hint's keys white
/// (the template's own law), its actions dim as ever.
#[test]
fn the_glass_border_dim_while_the_speech_keeps_its_face() {
    let mut kind = Kind::presets(
        &[preset_item("chant"), preset_item("hum")],
        None,
        &ProcessName::new("choir"),
        None,
    )
    .expect("the catalog opens");
    let mut terminal = Terminal::new(TestBackend::new(60, 10)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = &frame.buffer;

    // The frame's rows, named by their corners.
    let row_of = |needle: &str| -> (u16, String) {
        for y in 0..screen.area.height {
            let row: String = (0..screen.area.width)
                .map(|x| screen[(x, y)].symbol())
                .collect();
            if row.contains(needle) {
                return (y, row);
            }
        }
        panic!("the {needle:?} row never surfaced");
    };
    let (top_y, top_row) = row_of("╓");
    let (bottom_y, bottom_row) = row_of("╙");
    // The column of a glyph: the row string's byte find mapped
    // through chars (the multibyte corners shift the count).
    let col = |row: &str, needle: &str, name: &str| -> u16 {
        let at = row
            .find(needle)
            .unwrap_or_else(|| panic!("the {name} never surfaced"));
        row[..at].chars().count() as u16
    };

    // THE FRAME: a corner, a rail, a side — all dim.
    let corner_x = col(&top_row, "╓", "top-left corner");
    assert!(
        screen[(corner_x, top_y)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the corner recedes dim"
    );
    let rail_x = col(&top_row, "─", "top rail");
    assert!(
        screen[(rail_x, top_y)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the rail recedes dim"
    );
    let side_y = (top_y + 1).min(bottom_y - 1);
    assert!(
        screen[(corner_x, side_y)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the side recedes dim"
    );

    // THE SPEECH: the title's word bright, the hint's key white
    // WITHOUT the dim — the border's face never leaks under it — and
    // the action dim as ever.
    let title_x = col(&top_row, "presets", "title's word");
    assert_eq!(
        screen[(title_x, top_y)].style().add_modifier,
        Modifier::empty(),
        "the title keeps its own bright face"
    );
    let key_x = col(&bottom_row, "↑", "walk's key");
    assert_eq!(
        screen[(key_x, bottom_y)].style().fg,
        Some(Color::White),
        "the key speaks white"
    );
    assert_eq!(
        screen[(key_x, bottom_y)].style().add_modifier,
        Modifier::empty(),
        "the key stays bright — the frame's dim never leaks under the speech"
    );
    let action_x = col(&bottom_row, "select", "walk's action");
    assert!(
        screen[(action_x, bottom_y)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the action recedes dim as ever"
    );
}

#[test]
fn an_empty_catalog_never_opens() {
    let summaries: Vec<ProcessSummary> = Vec::new();
    assert!(Kind::processes(&summaries, None).is_none());
    assert!(Kind::presets(&[], None, &ProcessName::new("choir"), None).is_none());
}

/// THE COUNT IS THE GATE: a chooser of ONE has nothing to choose,
/// `default` or not — the constructor answers `None` and every raise
/// path no-ops through its `if let Some` fallthrough. Two presets
/// open (the satisfied side's contrast; normalize guarantees at
/// least one, so `< 2` is the whole law).
#[test]
fn a_chooser_of_one_never_opens() {
    let one = [preset_item("default")];
    assert!(
        Kind::presets(&one, None, &ProcessName::new("choir"), None).is_none(),
        "one preset, no choice"
    );
    let two = [preset_item("default"), preset_item("pool")];
    assert!(
        Kind::presets(&two, None, &ProcessName::new("choir"), None).is_some(),
        "two presets, a choice"
    );
}

#[test]
fn the_dropdown_opens_on_the_chosen_process() {
    let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
    let chosen = Some(ProcessName::new("web"));
    let kind = Kind::processes(&summaries, chosen.as_ref()).expect("opens");

    let Kind::Processes { title, cursor, .. } = &kind else {
        panic!("the dropdown is the Processes kind");
    };
    assert_eq!(cursor.as_str(), "web");
    assert_eq!(
        kind.selected(&summaries),
        Some(Payload::Process(ProcessName::new("web")))
    );
    assert_eq!(title, " processes · web ");
}

#[test]
fn the_picker_opens_on_the_active_preset() {
    let presets = vec![preset_item("chant"), preset_item("hum")];
    let active = Some(PresetName::new("hum"));
    let kind =
        Kind::presets(&presets, active.as_ref(), &ProcessName::new("choir"), None).expect("opens");

    let Kind::Presets { cursor, .. } = &kind else {
        panic!("the picker is the Presets kind");
    };
    assert_eq!(*cursor, 1);
    assert_eq!(
        kind.selected(&[]),
        Some(Payload::Preset(PresetName::new("hum")))
    );
}

#[test]
fn the_cursor_walks_and_clamps_at_both_ends() {
    let summaries = vec![
        summary("api", State::Idle),
        summary("web", State::Idle),
        summary("job", State::Idle),
    ];
    let mut kind = Kind::processes(&summaries, None).expect("opens");
    let name = |kind: &Kind| match kind {
        Kind::Processes { cursor, .. } => cursor.as_str().to_string(),
        _ => panic!("the dropdown is the Processes kind"),
    };

    // The arrows are a carousel: past either end wraps around.
    kind.up(&summaries); // wraps: top → last
    assert_eq!(name(&kind), "job");
    kind.down(&summaries);
    kind.down(&summaries);
    assert_eq!(name(&kind), "web");
    kind.down(&summaries); // job
    kind.down(&summaries); // wraps: last → first
    assert_eq!(name(&kind), "api");
    kind.down(&summaries);
    kind.down(&summaries);
    kind.down(&summaries); // web, job, one wrap back to api
    assert_eq!(name(&kind), "api");
    kind.up(&summaries); // wraps: top → last
    kind.up(&summaries);
    kind.up(&summaries); // web, api, one wrap back to api
    assert_eq!(name(&kind), "api");
}

#[test]
fn a_one_row_modal_wraps_in_place() {
    let summaries = vec![summary("api", State::Idle)];
    let mut kind = Kind::processes(&summaries, None).expect("opens");

    kind.up(&summaries);
    kind.down(&summaries);
    kind.up(&summaries);
    let Kind::Processes { cursor, .. } = &kind else {
        panic!("the dropdown is the Processes kind");
    };
    assert_eq!(cursor.as_str(), "api");
}

/// The log modal's kind facts: its OWN toggle target (`d`), and
/// no chooser — no cursor for Enter, no dropdown/picker identity
/// for the other toggle keys; the cursor methods stay defensive
/// no-ops on a cursorless kind.
#[test]
fn the_log_modal_is_a_kind_without_a_cursor() {
    let kind = Kind::logs(RingTee::new(8));
    assert!(kind.is_logs());
    assert!(!kind.is_processes());
    assert!(!kind.is_presets());
    assert!(kind.selected(&[]).is_none());
    // The carousel arms must no-op, not panic, on a cursorless kind.
    let mut kind = kind;
    kind.up(&[]);
    kind.down(&[]);
}

/// THE DROPDOWN'S LIVE LAW, part one: the same summaries render
/// the same rows — the render is a pure function of the synced
/// truth, frame over frame.
#[test]
fn the_dropdown_renders_the_same_rows_from_the_same_summaries() {
    let summaries = vec![summary("api", State::Alive), summary("web", State::Idle)];
    let mut kind = Kind::processes(&summaries, Some(&ProcessName::new("api"))).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    let first = rows_of_in(&mut kind, &summaries, &mut terminal);
    let again = rows_of_in(&mut kind, &summaries, &mut terminal);
    assert_eq!(
        &first[10..14] as &[String],
        &again[10..14],
        "identical truth, identical glass"
    );
    assert!(
        first.iter().any(|row| row.contains("> ● api")),
        "the cursor rides api's row at open: {first:?}"
    );
}

/// THE DROPDOWN'S LIVE LAW, part two — the plan's pin: two
/// DIFFERENT summary sets with the SAME names render different
/// state glyphs while the cursor stays anchored on the same NAME.
/// The state flip moves the icon, never the selection.
#[test]
fn a_state_flip_moves_the_icon_and_never_the_cursor() {
    let alive = vec![summary("api", State::Alive), summary("web", State::Idle)];
    let mut kind = Kind::processes(&alive, Some(&ProcessName::new("api"))).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    let before = rows_of_in(&mut kind, &alive, &mut terminal);
    assert!(
        before.iter().any(|row| row.contains("> ● api")),
        "api alive under the cursor: {before:?}"
    );

    // The daemon's truth moves OUTSIDE the modal: api crashes.
    // Same names, flipped state — the next frame repaints the
    // truth with no close and no reopen.
    let crashed = vec![summary("api", State::Crashed(CrashReason::Exited(None)))];
    let after = rows_of_in(&mut kind, &crashed, &mut terminal);
    assert!(
        after.iter().any(|row| row.contains("> ◉ api")),
        "the glyph flipped under a STILL-ANCHORED cursor: {after:?}"
    );
    assert!(
        !after.iter().any(|row| row.contains("> ● api")),
        "no stale alive glyph survives the resync: {after:?}"
    );
    assert_eq!(
        kind.selected(&crashed),
        Some(Payload::Process(ProcessName::new("api"))),
        "the cursor is the NAME — the selection never moved"
    );
}

/// THE VERB MENU'S OPEN: the title is the process's own name, the
/// rows are the state's verdict (a crashed corpse reads the full
/// quartet), cursor at the first row, and the payloads are
/// index-aligned with the rows — Enter's dispatch is exactly what the
/// row's number names.
#[test]
fn the_menu_opens_on_the_rows_verdict() {
    let mut corpse = summary("api", State::Crashed(CrashReason::Exited(Some(1))));
    let kind = Kind::menu(
        &corpse,
        crate::tui::modal::Anchor {
            row: 0,
            band: ratatui::layout::Rect::default(),
        },
    );
    let Kind::Menu {
        title,
        name,
        payloads,
        rows,
        cursor,
        ..
    } = &kind
    else {
        panic!("the menu is the Menu kind");
    };
    assert_eq!(title.as_str(), " api ");
    assert_eq!(name.as_str(), "api");
    assert_eq!(*cursor, 0);
    assert_eq!(rows.len(), 5, "view, pin, presets, restart, revive");
    assert_eq!(
        payloads.clone(),
        vec![
            Payload::Menu(crate::tui::modal::MenuVerb::View),
            Payload::Menu(crate::tui::modal::MenuVerb::Pin),
            Payload::Menu(crate::tui::modal::MenuVerb::Presets),
            Payload::Menu(crate::tui::modal::MenuVerb::Restart),
            Payload::Menu(crate::tui::modal::MenuVerb::Revive),
        ],
        "the payloads are index-aligned with the rows"
    );
    assert_eq!(
        kind.selected(&[]),
        Some(Payload::Menu(crate::tui::modal::MenuVerb::View)),
        "Enter at open would fire the first row"
    );

    // A walk in motion opens a one-row menu — view alone.
    corpse.state = State::Rising;
    let kind = Kind::menu(
        &corpse,
        crate::tui::modal::Anchor {
            row: 0,
            band: ratatui::layout::Rect::default(),
        },
    );
    let Kind::Menu { rows, .. } = &kind else {
        panic!("the menu is the Menu kind");
    };
    assert_eq!(rows.len(), 1, "a walk sees the view alone");
}
