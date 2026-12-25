//! The three-column face's tests: the wide gate's arithmetic (the
//! recorded rects ARE the geometry every frame speaks), the seams'
//! cells, and the stacked faces riding unchanged under the gate —
//! the whole law without a terminal.

use super::*;

use ratatui::Terminal;
use ratatui::backend::TestBackend;

/// One dashboard render into a `width`×`height` test backend — no
/// categories, so the sidebar runs its floored width (the `<no
/// filter>` row alone under the 18 floor) — over a world of
/// `processes` members (the overflow the tree's scroll needs). The
/// driver's recorded areas and the buffer return for the law's
/// reading.
fn draw_at(driver: &mut DashboardDriver, width: u16, height: u16, processes: usize) -> TestBackend {
    let world: Vec<ProcessSummary> = (0..processes)
        .map(|index| summary(&format!("p{index:02}"), State::Alive))
        .collect();
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("the test terminal");
    terminal
        .draw(|frame| {
            let area = frame.area();
            render(
                frame.buffer_mut(),
                area,
                &world,
                &StatsFrame::unsampled(),
                &crate::cli::glyphs::Glyphs::ASCII,
                driver,
                &mut sink,
            )
        })
        .expect("the draw");
    terminal.backend().clone()
}

/// The backend's grid decoded line by line — the cell math the
/// seams' columns read by (chars, never bytes — the `│` and `═` are
/// multi-byte).
fn screen_of(backend: &TestBackend) -> Vec<String> {
    let buffer = backend.buffer();
    let area = buffer.area;
    (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect()
}

/// The line's chars from `from` up to (not including) `to`.
fn cells(line: &str, from: usize, to: usize) -> String {
    line.chars().skip(from).take(to - from).collect()
}

fn fresh_driver() -> DashboardDriver {
    DashboardDriver::new(
        Box::pin(tokio_stream::pending()),
        &[summary("api", State::Alive)],
        0,
        Vec::new(),
    )
}

/// THE WIDE FACE: past 180 the three columns lay out left to right,
/// the recorded rects exact — the sidebar full height at the left
/// (its floored width over a category-less registry, GROWN across
/// its retired seam's cell), the tree the floor half of the rest
/// (paying the cell still), one seam cell, the table the ceiling —
/// and the rules naming their own columns in order.
#[test]
fn the_wide_glass_lays_out_three_columns() {
    let mut driver = fresh_driver();
    let backend = draw_at(&mut driver, 200, 20, 1);

    // THE ARITHMETIC: sidebar floored 18 (no categories) plus the
    // retired seam's cell, the rest 180 split half/half — tree 90
    // (from 19, the cell paid), table 90, each full height.
    assert_eq!(
        driver.sidebar_area,
        Rect::new(0, 0, 19, 20),
        "the sidebar rides the left column grown by the retired seam's cell"
    );
    assert_eq!(
        driver.tree_area,
        Rect::new(19, 0, 90, 20),
        "the tree the floor half, the cell still its recede"
    );
    assert_eq!(
        driver.table_area,
        Rect::new(110, 0, 90, 20),
        "the table the ceiling half at the right"
    );

    // THE SEAMS: the sidebar's retired (the cell air now), the
    // tree│table's `│` at 109, every row of the glass.
    let screen = screen_of(&backend);
    assert!(screen[1].trim_end().ends_with("disk"));
    let narrower = draw_at(&mut driver, 198, 20, 1);
    assert_eq!(driver.table_area.width, 89);
    assert!(screen_of(&narrower)[1].trim_end().ends_with("memory"));
    for (index, row) in screen.iter().enumerate() {
        assert_ne!(
            cells(row, 18, 19),
            "│",
            "the sidebar's seam retired at row {index}"
        );
        assert_eq!(cells(row, 109, 110), "│", "the seam at row {index}");
    }

    // THE ORDER: sidebar · tree · table — the rules speak their own
    // columns, left to right. THE SIDEBAR'S FACE: air, the word at
    // its seat, air — across the grown band, no chrome anywhere.
    let rule_row = &screen[0];
    assert_eq!(
        cells(rule_row, 0, 19),
        "    categories     ",
        "the sidebar's rule: the word at column 4 between air: {rule_row:?}"
    );
    let tree_rule = cells(rule_row, 19, 109);
    assert!(
        tree_rule.contains(" tree "),
        "the tree's rule rides the middle column: {tree_rule:?}"
    );
    assert!(
        cells(rule_row, 110, 124).starts_with("─══ processes"),
        "the table's rule rides the right column: {rule_row:?}"
    );
}

/// THE FLOOR'S EXTENT: the PANEL backdrop covers the rule row (from
/// the column's top edge, not below it) and runs out across the
/// former seam's cell — the cell the tree still pays, now the
/// column's own air, painted and routed alike.
#[test]
fn the_floor_covers_the_rule_row_and_the_former_seam_cell() {
    let mut driver = fresh_driver();
    let backend = draw_at(&mut driver, 200, 20, 1);
    let buffer = backend.buffer();
    let bg = |x: u16, y: u16| buffer[(x, y)].bg;
    assert_eq!(
        bg(5, 0),
        crate::tui::theme::panel(),
        "the rule row rides the floor"
    );
    assert_eq!(
        bg(18, 0),
        crate::tui::theme::panel(),
        "the rule row's grown band rides the floor"
    );
    assert_eq!(
        bg(18, 10),
        crate::tui::theme::panel(),
        "the former seam cell rides the floor"
    );
    assert_eq!(
        bg(0, 5),
        crate::tui::theme::panel(),
        "the body rides the floor"
    );
    assert_ne!(
        bg(19, 0),
        crate::tui::theme::panel(),
        "the tree's band keeps the page"
    );
}

/// THE ODD WIDTH: the rest after the sidebar and the two seams is
/// odd at 201 — the tree takes the FLOOR half, the table the odd
/// cell's ceiling (the stacked face's own precedent: the tree half's
/// floor-half). The second seam lands exactly between the halves.
#[test]
fn the_odd_width_gives_the_tree_the_floor_half() {
    let mut driver = fresh_driver();
    draw_at(&mut driver, 201, 20, 1);

    // 201 − 18 − 2 = 181: the tree 90, the table 91.
    assert_eq!(driver.tree_area.width, 90, "the tree the floor half");
    assert_eq!(driver.table_area.width, 91, "the table the ceiling");
    assert_eq!(
        driver.tree_area.x + driver.tree_area.width + 1,
        driver.table_area.x,
        "the second seam sits exactly between the halves"
    );
    assert_eq!(
        driver.table_area.x + driver.table_area.width,
        201,
        "the columns close the glass with no gap"
    );
}

/// THE STACKED FACES UNCHANGED: 120–179 keeps today's law — the
/// sidebar beside the tree HALF alone (its rect riding the tree
/// half's height), the table the full width below — and below 120
/// the sidebar-less stack, the column zeroed, the seat reset, the
/// focus fallen home.
#[test]
fn the_mid_and_narrow_glasses_keep_the_stacked_faces() {
    let mut driver = fresh_driver();
    draw_at(&mut driver, 179, 40, 1);

    assert_eq!(
        driver.sidebar_area,
        Rect::new(0, 0, 19, 20),
        "the sidebar rides the tree half's height grown by the retired seam's cell"
    );
    assert_eq!(
        driver.tree_area,
        Rect::new(19, 0, 160, 20),
        "the tree recedes by the column and its seam"
    );
    assert_eq!(
        driver.table_area,
        Rect::new(0, 20, 179, 20),
        "the table the full width below"
    );

    // THE NARROW GLASS: the sidebar-less stack — the shrink law's
    // reset riding the gate (the stale seat and focus set after the
    // mid draw, the render the one site that clears them).
    driver.seat = 2;
    driver.focus = Half::Categories;
    draw_at(&mut driver, 119, 40, 1);

    assert_eq!(driver.sidebar_area, Rect::default(), "the column zeroed");
    assert_eq!(driver.seat, 0, "the seat reset");
    assert_eq!(driver.focus, Half::Tree, "the focus fell home");
    assert_eq!(driver.tree_area.height, 20, "the stack keeps the split");
    assert_eq!(
        driver.table_area,
        Rect::new(0, 20, 119, 20),
        "the table the full width below the tree"
    );
}

/// THE WIDE TREE'S FOOTER: the three-columns face spends the tree
/// column's last row on the bottom rule — the needle's slot moving
/// DOWN with it (the top rule runs title-alone) and the scroll pair
/// speaking where the verbs can work: the focus on the tree, the
/// tree overflowing its glass (a fit tree has nothing to walk). The
/// stacked face keeps today's law bit-for-bit: the needle in the top
/// rule's tail, no footer row.
#[test]
fn the_wide_trees_footer_carries_the_needle_and_the_scroll_pair() {
    // THE FULL FACE: scrolled, focused — the footer speaks both
    // slots, the top rule bare-tailed.
    let mut driver = fresh_driver();
    driver.tree_scroll = 3;
    driver.focus = Half::Tree;
    let screen = screen_of(&draw_at(&mut driver, 200, 20, 30));
    let footer = cells(&screen[19], 19, 109);
    assert!(
        footer.contains("↑ 3"),
        "the needle rides the footer's right slot: {footer:?}"
    );
    assert!(
        footer.contains("↑/↓ scroll"),
        "the scroll pair rides the footer's left slot: {footer:?}"
    );
    let rule = cells(&screen[0], 19, 109);
    assert!(
        !rule.contains("↑"),
        "the needle left the top rule's tail: {rule:?}"
    );

    // UNFOCUSED: the pair retires (the arrows answer the focused
    // half), the needle stays.
    driver.focus = Half::Table;
    let screen = screen_of(&draw_at(&mut driver, 200, 20, 30));
    let footer = cells(&screen[19], 19, 109);
    assert!(
        footer.contains("↑ 3"),
        "the needle keeps its slot: {footer:?}"
    );
    assert!(
        !footer.contains("↑/↓"),
        "the pair rides the focus alone: {footer:?}"
    );

    // THE FIT TREE: nothing to walk — the pair retires over a glass
    // the tree fits (and the clamp zeroes the needle with it). A
    // FRESH driver: the leaver's own law would hold a SHRUNK world's
    // slots as flying ghosts (this draw's one-row world leaves the
    // thirty), and a fresh dashboard seeds silently — the fit tree's
    // own face.
    let mut driver = fresh_driver();
    driver.focus = Half::Tree;
    let screen = screen_of(&draw_at(&mut driver, 200, 20, 1));
    let footer = cells(&screen[19], 19, 109);
    assert!(
        !footer.contains("↑/↓") && !footer.contains("↑"),
        "a fit tree advertises no scroll: {footer:?}"
    );

    // THE STACKED FACE: the needle rides the top rule's tail, the
    // half's last row a body row — no footer frame anywhere. (The
    // stacked tree spans to the glass's edge — the band rides ITS
    // width, not the wide face's.)
    let mut driver = fresh_driver();
    driver.tree_scroll = 3;
    let screen = screen_of(&draw_at(&mut driver, 179, 40, 30));
    let rule = cells(&screen[0], 19, 179);
    assert!(
        rule.contains("↑ 3"),
        "the stacked needle rides the tail slot: {rule:?}"
    );
    let last_body = cells(&screen[18], 19, 179);
    assert!(
        !last_body.contains("══"),
        "the stacked half grows no footer: {last_body:?}"
    );
}
