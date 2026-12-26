//! The columns' surplus ladder — the pure matrix over the width and
//! the catalog's two facts (content before air: the name's lift, the
//! preset's, the demoted second gap cell, the remainder), the narrow
//! band's clamps, and the catalog-scope law over the render path (a
//! scroll never reflows the header). The exact shapes are the E2Es'
//! needles' law wherever the catalogs sit within the floors.

use super::*;

use ratatui::layout::Constraint;

/// The word's column x — the CELL offset (a `find` speaks bytes;
/// the `—` cells are three of them).
fn cell_of(line: &str, word: &str) -> u16 {
    line.find(word)
        .map(|byte| line[..byte].chars().count() as u16)
        .expect("the word rides the line")
}

/// The ladder's decode: the air and the name/preset widths off the
/// constraints (every fact a plain `Length` — the numbers read out).
fn ladder(width: u16, widest_name: u16, widest_preset: u16) -> (u16, u16, u16) {
    let (air, widths) = super::super::columns(width, widest_name, widest_preset);
    let len = |constraint: &Constraint| match constraint {
        Constraint::Length(cells) => *cells,
        _ => panic!("every fact a plain Length"),
    };
    (air, len(&widths[2]), len(&widths[3]))
}

/// THE NAME'S CONTENT LIFT: the surplus lifts the name toward the
/// catalog's widest — the width can run out mid-lift (the surplus
/// cap), and the lift never passes the content (the ceiling); the
/// REMAINDER rung rides past it — the absorber's tail, unchanged.
#[test]
fn the_name_lifts_to_its_content_and_the_remainder_rides() {
    // Width 120, widest name 40: the base (the floors + the gaps'
    // first cell) leaves 30 — the lift spends it whole and the width
    // runs out: name 38, short of the content, the preset at its
    // floor, one air (the second cell demoted behind the content).
    assert_eq!(ladder(120, 40, 7), (1, 38, 7), "the surplus-capped lift");
    // Width 130, widest name 40: the lift completes (the name shows
    // the content whole) and the remainder — whatever the ladder's
    // first three rungs left — lands on the name: past the content,
    // the old absorber law as the tail.
    assert_eq!(ladder(130, 40, 7), (1, 48, 7), "the remainder to the name");
}

/// THE PRESET'S LIFT: a preset longer than its seven cells finally
/// shows whole when the width holds it — and a presetless catalog
/// (the `—` at one cell) never SHRINKS the column: the floor holds,
/// the leftover flowing on to the name.
#[test]
fn the_preset_lifts_to_its_content_and_the_floor_holds() {
    // Width 130, widest preset 12, widest name 8: the name's lift is
    // empty, the preset lifts 7 → 12, the second gap cell rides, the
    // remainder the name's.
    assert_eq!(ladder(130, 8, 12), (2, 32, 12), "the preset whole");
    // The presetless catalog: the `—` lifts nothing, the column
    // stays at its floor, the name takes the leftover.
    assert_eq!(ladder(130, 8, 1), (2, 37, 7), "the floor holds");
}

/// THE SECOND CELL DEMOTES: content outranks air — a width whose old
/// solver spent the gaps' second cell first now spends the name's
/// content first, and only the leftover buys the second cell (never
/// a third). A catalog within the floors keeps the old shape.
#[test]
fn the_second_gap_cell_demotes_behind_the_contents() {
    // Width 110, widest name 30: the old shape spent air 2 and left
    // the name 17; the ladder spends the content first — one air,
    // name 28, the second cell crowded out.
    assert_eq!(ladder(110, 30, 7), (1, 28, 7), "content before air");
    // The same width over a catalog within the floors: the old
    // shape stands — two air, the name the remainder.
    assert_eq!(ladder(110, 3, 7), (2, 17, 7), "the floors' shape unchanged");
    // Never a third: even a very wide window caps the air at two,
    // the name absorbing the rest.
    assert_eq!(ladder(300, 3, 7), (2, 207, 7), "the cap unchanged");
}

/// THE NARROW BAND: below the base the floors clamp and the renderer
/// clips — honest at any width, unchanged; and the gaps' FIRST cell
/// rides at the base, before the lift: a width holding the floors
/// plus one air grants the air even over a hungry name.
#[test]
fn the_narrow_band_clamps_and_the_first_cell_leads_the_lift() {
    // Below the floors' width: no air, the floors stand, the
    // renderer clips.
    assert_eq!(ladder(64, 40, 40), (0, 8, 7), "the floors clamp");
    // Exactly the floors: no air, no surplus.
    assert_eq!(ladder(65, 40, 40), (0, 8, 7), "the base's floor");
    assert_eq!(ladder(74, 40, 40), (0, 17, 7));
    assert_eq!(ladder(75, 40, 40), (1, 8, 7));
    assert_eq!(ladder(80, 40, 40), (1, 13, 7));
    assert_eq!(ladder(80, 10, 12), (1, 10, 10));
    assert_eq!(ladder(88, 10, 8), (2, 10, 8));
    assert_eq!(ladder(89, 10, 8), (2, 11, 8));
    // The base + one air: the FIRST gap cell outranks the lift —
    // the minimum space is the base, the surplus starts above it.
    assert_eq!(ladder(90, 40, 40), (1, 8, 7), "the first cell at the base");
    // The next cell of surplus is the name's again.
    assert_eq!(ladder(91, 40, 40), (1, 9, 7), "the lift above the base");
}

#[test]
fn disk_follows_table_width_and_the_hover_stays_last() {
    let api = summary("api", State::Alive);
    let stats = StatsFrame {
        sampled_at_ms: 1,
        processes: vec![stats_row("api", 1.3, 1024, 300_000, 0)],
    };
    for (width, disk) in [(89, false), (90, true)] {
        for content in [1, 100] {
            let (air, widths) = super::super::columns(width, content, content);
            assert_eq!(widths.len(), if disk { 12 } else { 11 });
            let visible = super::super::show_disk(width);
            let rows = table_rows(
                &[crate::tui::dashboard::Entry::Process(&api)],
                &stats,
                &crate::cli::glyphs::Glyphs::ASCII,
                None,
                Some(0),
                visible,
            );
            let table = Table::new(rows, widths)
                .header(table_header(visible))
                .column_spacing(air);
            let mut terminal = Terminal::new(TestBackend::new(width, 2)).unwrap();
            terminal
                .draw(|frame| frame.render_widget(table, frame.area()))
                .unwrap();
            let lines = screen(&terminal);
            assert_eq!(lines[0].contains("disk"), disk);
            assert_eq!(lines[1].contains("293.0KiB/0B"), disk);
            assert!(lines[1].ends_with('<'), "{lines:?}");
        }
    }
}

/// The dashboard drawn at the pin's window — the driver's table
/// scroll seated first, the screen decoded line by line.
fn draw_dashboard(world: &[ProcessSummary], scroll: usize) -> (DashboardDriver, Vec<String>) {
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), world, 0, Vec::new());
    driver.table_scroll = scroll;
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let mut terminal = Terminal::new(TestBackend::new(110, 40)).expect("the test terminal");
    terminal
        .draw(|frame| {
            let area = frame.area();
            render(
                frame.buffer_mut(),
                area,
                world,
                &StatsFrame::unsampled(),
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");
    let lines = screen(&terminal);
    (driver, lines)
}

/// The header's `preset` word x off the pure decode — the leading
/// gutter, the air, the pin, the air, the name, the air.
fn preset_x(width: u16, widest_name: u16, widest_preset: u16) -> u16 {
    let (air, widths) = super::super::columns(width, widest_name, widest_preset);
    let len = |constraint: &Constraint| match constraint {
        Constraint::Length(cells) => *cells,
        _ => panic!("every fact a plain Length"),
    };
    1 + air + 1 + air + len(&widths[2]) + air
}

/// The first row's `alive` x off the pure decode — the preset's
/// start, its whole column, one more air.
fn state_x(width: u16, widest_name: u16, widest_preset: u16) -> u16 {
    let (air, _) = super::super::columns(width, widest_name, widest_preset);
    preset_x(width, widest_name, widest_preset) + 7 + air
}

/// THE CATALOG SCOPES THE WIDTHS, NOT THE VIEWPORT: a catalog whose
/// widest name sits BELOW the fold already lifts the columns at
/// scroll 0 — the header speaks the lifted shape though the long
/// name is nowhere on screen — and a scroll never reflows them (the
/// same columns at offset 2, the long name still invisible). A
/// second catalog differing only in that one long name speaks the
/// narrower shape: the widths move only when the catalog moves.
#[test]
fn the_columns_scope_the_catalog_not_the_viewport() {
    let catalog = |long: bool| -> Vec<ProcessSummary> {
        (0..24)
            .map(|index| {
                let name = if long && index == 20 {
                    String::from("the-longest-named-process")
                } else {
                    format!("proc-{index:02}")
                };
                summary(&name, State::Alive)
            })
            .collect()
    };
    // THE SHORT CATALOG: the facts sit within the floors — the old
    // shape (two air, name 17), header and rows agreeing with the
    // pure decode.
    let (_, short) = draw_dashboard(&catalog(false), 0);
    let expected_short = preset_x(110, 7, 1);
    let header_short = short
        .iter()
        .find(|line| line.contains("preset"))
        .expect("the table's header");
    assert_eq!(
        cell_of(header_short, "preset"),
        expected_short,
        "the header over the short catalog: {header_short:?}"
    );
    let row_short = short[short
        .iter()
        .position(|line| line.contains("preset"))
        .expect("the header's row")
        + 1]
    .clone();
    assert_eq!(
        cell_of(&row_short, "alive"),
        state_x(110, 7, 1),
        "the first row's state word rides the same columns: {row_short:?}"
    );

    // THE LONG CATALOG, BELOW THE FOLD: the widest name sits at row
    // 20 — invisible at offset 0 (the 40-row window seats 17 under
    // the header) — yet the columns already lifted:
    // one air, the name 28, the header pushed right.
    let (driver_long, long) = draw_dashboard(&catalog(true), 0);
    let expected_long = preset_x(110, 25, 1);
    assert_ne!(
        expected_long, expected_short,
        "the catalog's one long name moves the columns"
    );
    let header_y = long
        .iter()
        .position(|line| line.contains("preset"))
        .expect("the table's header");
    let header_long = &long[header_y];
    assert_eq!(
        cell_of(header_long, "preset"),
        expected_long,
        "the header over the long catalog: {header_long:?}"
    );
    assert!(
        !long.join("\n").contains("the-longest-named-process"),
        "the widest name is below the fold — the lift rode the catalog, \
         not the viewport: {long:?}"
    );

    // THE SCROLL NEVER REFLOWS: at offset 2 the same columns — the
    // header where it was, the long name still below the fold.
    let (driver_scrolled, scrolled) = draw_dashboard(&catalog(true), 2);
    assert_eq!(driver_scrolled.table_scroll, 2, "the offset stays seated");
    assert_eq!(driver_long.table_scroll, 0, "offset 0 stays seated");
    let header_scrolled_y = scrolled
        .iter()
        .position(|line| line.contains("preset"))
        .expect("the table's header");
    let header_scrolled = &scrolled[header_scrolled_y];
    assert_eq!(
        cell_of(header_scrolled, "preset"),
        expected_long,
        "the scroll reflowed nothing: {header_scrolled:?}"
    );
    assert!(
        !scrolled.join("\n").contains("the-longest-named-process"),
        "still below the fold at offset 2: {scrolled:?}"
    );
}
