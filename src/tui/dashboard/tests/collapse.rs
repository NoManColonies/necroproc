//! The collapsed face's tests: the height gate's arithmetic (the
//! recorded rects ARE the geometry every frame speaks), the RAISE law
//! (the focused half renders whole, the other half its one-row title
//! strip), the strip split under the sidebar, the strip's zero scroll
//! beside the focused half's real clamp, and the clamp that still
//! runs — the whole face without a terminal.

use super::*;

use ratatui::Terminal;
use ratatui::backend::TestBackend;

/// One dashboard render into a collapsed `width`×`height` test
/// backend over the given world — the driver pre-shaped by the caller
/// (focus, the garbage scrolls). The backend returns for the law's
/// reading.
fn draw_collapsed(
    driver: &mut DashboardDriver,
    width: u16,
    height: u16,
    world: &[ProcessSummary],
) -> TestBackend {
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
                world,
                &StatsFrame::unsampled(),
                &crate::cli::glyphs::Glyphs::ASCII,
                driver,
                &mut sink,
            )
        })
        .expect("the draw");
    terminal.backend().clone()
}

/// The backend's grid decoded line by line.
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

fn world_of(count: usize) -> Vec<ProcessSummary> {
    (0..count)
        .map(|index| summary(&format!("p{index:02}"), State::Alive))
        .collect()
}

fn fresh(world: &[ProcessSummary]) -> DashboardDriver {
    DashboardDriver::new(Box::pin(tokio_stream::pending()), world, 0, Vec::new())
}

/// THE COLLAPSED FACE RECORDS THE CLAIM: while the table's mode
/// edits, the collapsed render writes the absolute cell the
/// terminal's cursor parks at — the table rule's own row (the strip
/// fallback paints the same rect; the view clears the field each
/// frame and claims it at the tail).
#[test]
fn the_collapse_records_the_caret_claim_while_the_mode_edits() {
    let world = world_of(3);
    let mut driver = fresh(&world);
    driver.table_search.open();
    draw_collapsed(&mut driver, 80, 12, &world);
    let claim = driver.search_caret.expect("editing records the claim");
    assert_eq!(claim.1, driver.table_area.y, "the table rule's row");
    assert_eq!(
        claim.0,
        driver.table_area.x + 4 + 9 + 3 + 1,
        "the seat after the slash (the chrome, the title, the join)"
    );

    // The mode off: the render leaves the cleared field alone.
    driver.table_search.submit();
    driver.search_caret = None;
    draw_collapsed(&mut driver, 80, 12, &world);
    assert!(
        driver.search_caret.is_none(),
        "the standing fact claims no cursor"
    );
}

/// THE RAISE LAW: a 19-row glass (a 24-row terminal's body) is ONE
/// live half over the other's title strip — the boot's table focus
/// takes the room (rule bold at the half's head, the header, the
/// catalog's rows, the nav leg on the bottom rule), the tree the
/// ONE-row strip (dim, no body). The focused half's scroll clamps
/// against its real body; the strip's zeroes at its gate. Focus
/// drives the face: flipping to the tree swaps the room and the
/// strip, the bold voice and the legs with it.
#[test]
fn the_collapsed_face_raises_the_focused_half_and_strips_the_other() {
    let world = world_of(30);
    let mut driver = fresh(&world);
    driver.tree_scroll = 7;
    driver.table_scroll = 9;

    // THE BOOT'S FACE: table focused — the tree strip rides the top
    // row, the table half the rest, whole.
    let backend = draw_collapsed(&mut driver, 100, 19, &world);
    assert!(screen_of(&backend)[2].trim_end().ends_with("disk"));
    assert_eq!(
        driver.tree_area,
        Rect::new(0, 0, 100, 1),
        "the tree the one-row strip at the top"
    );
    assert_eq!(
        driver.table_area,
        Rect::new(0, 1, 100, 18),
        "the table the room below the strip"
    );
    assert_eq!(driver.sidebar_area, Rect::default(), "no sidebar at 100");
    assert_eq!(driver.tree_scroll, 0, "the strip's gate zeroes its scroll");
    assert_eq!(
        driver.table_scroll, 9,
        "the live half's scroll clamps, not zeroes: the body budget 15 \
         holds the seeded window"
    );

    let buffer = backend.buffer();
    let tree_title = &buffer[(4, 0)];
    assert_eq!(tree_title.symbol(), "t", "the tree's title rides row 0");
    assert!(
        tree_title.style().add_modifier.contains(Modifier::DIM),
        "the strip's title runs dim — the arrows answer the table"
    );
    let table_title = &buffer[(4, 1)];
    assert_eq!(table_title.symbol(), "p", "the table's rule at its head");
    assert!(
        table_title.style().add_modifier.contains(Modifier::BOLD),
        "the focused half's title bold"
    );

    // THE LIVE HALF: the header at the body's first row, the catalog
    // beneath it, the nav leg on the bottom rule — the verbs' own
    // advertisement, alive because the body is.
    let screen = screen_of(&backend);
    assert!(
        screen[2].contains("name") && screen[2].contains("preset"),
        "the header pins the body's first row: {:?}",
        screen[2]
    );
    assert!(
        screen[3].contains("p09"),
        "the seeded window's own first row renders — the scroll \
         persisted into the live body: {:?}",
        screen[3]
    );
    assert!(
        screen[18].contains("↑/↓ select"),
        "the focused half's legs speak on its bottom rule: {:?}",
        screen[18]
    );
    assert!(
        !screen[0].contains("●"),
        "the strip renders no tree body: {:?}",
        screen[0]
    );

    // THE FLIP: the tree takes the room, the table the strip — the
    // bold voice, the body, and the legs moving with the focus.
    driver.focus = Half::Tree;
    driver.tree_scroll = 5;
    let backend = draw_collapsed(&mut driver, 100, 19, &world);
    assert_eq!(driver.tree_area, Rect::new(0, 0, 100, 18));
    assert_eq!(driver.table_area, Rect::new(0, 18, 100, 1));
    assert_eq!(
        driver.tree_scroll, 5,
        "the tree's window holds against its own body now"
    );
    assert_eq!(driver.table_scroll, 0, "the table strip's gate zeroes");
    let buffer = backend.buffer();
    assert!(
        buffer[(4, 0)].style().add_modifier.contains(Modifier::BOLD),
        "the tree's rule bold at the top of its room"
    );
    assert!(
        buffer[(4, 18)].style().add_modifier.contains(Modifier::DIM),
        "the table's strip dim at the bottom"
    );
    let screen = screen_of(&backend);
    assert!(
        screen[1].contains("p04"),
        "the tree's own window renders — the seeded scroll persisted \
         into the live body: {:?}",
        screen[1]
    );
    assert!(
        screen[18].contains("processes") && !screen[18].contains("↑/↓"),
        "the strip rule-only — no legs where no body is: {:?}",
        screen[18]
    );
}

/// THE STRIP SPLIT: with the sidebar (130 columns), a collapsed TREE
/// strip is one row SPLIT — the categories rule under the sidebar's
/// width (the retired seam's cell included, 19 cells at the floor),
/// the tree rule under the rest, the TABLE's live body below. Tree
/// focused, the column rides the room beside the tree (both faces
/// whole); Categories focus takes the top half too — its caret on the
/// seat, its rule bold, the tree's title receding dim over its own
/// still-rendering body.
#[test]
fn the_collapsed_tree_strip_splits_when_the_sidebar_rides() {
    let world = world_of(3);
    let catalog = vec![crate::wire::CategorySummary {
        name: crate::entity::CategoryName::new("web"),
        members: vec![ProcessName::new("p00")],
    }];

    // THE TABLE FOCUSED: the strip splits — categories | tree — the
    // table's body alive below.
    let mut driver = DashboardDriver::new(
        Box::pin(tokio_stream::pending()),
        &world,
        0,
        catalog.clone(),
    );
    let backend = draw_collapsed(&mut driver, 130, 19, &world);
    assert_eq!(
        driver.sidebar_area,
        Rect::new(0, 0, 19, 1),
        "the column's rect: the floored 18 grown across its seam cell"
    );
    assert_eq!(
        driver.tree_area,
        Rect::new(19, 0, 111, 1),
        "the tree rule under the rest of the strip"
    );
    assert_eq!(driver.table_area, Rect::new(0, 1, 130, 18));
    let screen = screen_of(&backend);
    let strip = &screen[0];
    let head: String = strip.chars().take(19).collect();
    assert_eq!(
        head.trim_end(),
        "    categories",
        "the categories rule opens the split strip: {strip:?}"
    );
    assert!(
        strip
            .chars()
            .skip(19)
            .collect::<String>()
            .contains("─══ tree"),
        "the tree rule rides the strip's remainder: {strip:?}"
    );
    assert!(
        screen[2].contains("name"),
        "the live table's header beneath the strip: {:?}",
        screen[2]
    );

    // THE TREE FOCUSED: the column rides the room beside the tree —
    // both faces whole (the registry's rows, the caret on the seat,
    // the tree's body) — the table the one-row strip below.
    driver.focus = Half::Tree;
    let backend = draw_collapsed(&mut driver, 130, 19, &world);
    assert_eq!(driver.sidebar_area, Rect::new(0, 0, 19, 18));
    assert_eq!(driver.tree_area, Rect::new(19, 0, 111, 18));
    assert_eq!(driver.table_area, Rect::new(0, 18, 130, 1));
    let buffer = backend.buffer();
    let tree_title = &buffer[(19 + 4, 0)];
    assert_eq!(tree_title.symbol(), "t");
    assert!(
        tree_title.style().add_modifier.contains(Modifier::BOLD),
        "the tree's title bold over its room"
    );
    assert!(
        buffer[(4, 0)].style().add_modifier.contains(Modifier::DIM),
        "the categories title recedes — the arrows answer the tree"
    );
    let screen = screen_of(&backend);
    assert!(
        screen[1].starts_with("> <no filter>"),
        "the column's caret rides the seat: {:?}",
        screen[1]
    );
    assert!(
        screen[2].contains("web"),
        "the registry's rows render beside the tree: {:?}",
        screen[2]
    );
    assert!(
        screen[1..18].iter().any(|line| line.contains("● p00")),
        "the tree's body renders in its room beside the column (the \
         fitting block floating mid-glass): {screen:?}"
    );

    // CATEGORIES FOCUS: the same geometry (the sidebar lives in the
    // top half), its own title bold, the tree's dim — the tree's body
    // still rendering (unfocused is not unrendered).
    driver.focus = Half::Categories;
    let backend = draw_collapsed(&mut driver, 130, 19, &world);
    assert_eq!(driver.sidebar_area, Rect::new(0, 0, 19, 18));
    assert_eq!(driver.tree_area, Rect::new(19, 0, 111, 18));
    assert_eq!(driver.table_area, Rect::new(0, 18, 130, 1));
    let buffer = backend.buffer();
    assert!(
        buffer[(4, 0)].style().add_modifier.contains(Modifier::BOLD),
        "the categories title bold"
    );
    assert!(
        buffer[(19 + 4, 0)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the tree's title recedes"
    );
    let screen = screen_of(&backend);
    assert!(
        screen[1].starts_with("> <no filter>"),
        "the seat's caret under the categories focus: {:?}",
        screen[1]
    );

    // BELOW THE SIDEBAR'S GATE: the focus falls home to the tree, the
    // column zeroed, the face the sidebar-less split.
    driver.focus = Half::Categories;
    let _ = draw_collapsed(&mut driver, 100, 19, &world);
    assert_eq!(driver.focus, Half::Tree, "the focus fell home");
    assert_eq!(driver.sidebar_area, Rect::default(), "the column zeroed");
    assert_eq!(driver.tree_area, Rect::new(0, 0, 100, 18));
    assert_eq!(driver.table_area, Rect::new(0, 18, 100, 1));
}

/// THE CLAMP STILL RUNS: the face rides the half renderers' own
/// clamps, and the render's cursor law holds at every face — the
/// cursor and the hover settle against the filtered catalog, the
/// strip's scroll zeroes, the seat clamps to the registry it rides.
#[test]
fn the_collapsed_face_keeps_the_clamp_law_and_zeroes_the_strip_scroll() {
    let world = world_of(3);
    let mut driver = fresh(&world);
    driver.table_selected = Some(50);
    driver.hover = Some(50);
    driver.tree_scroll = 11;
    driver.table_scroll = 13;
    driver.sidebar_scroll = 17;

    let _ = draw_collapsed(&mut driver, 100, 19, &world);
    assert_eq!(
        driver.table_selected,
        Some(2),
        "the cursor settles on the last row"
    );
    assert_eq!(driver.hover, Some(2), "the hover settles too");
    assert_eq!(driver.tree_scroll, 0, "the strip's gate zeroes");
    assert_eq!(driver.table_scroll, 0, "the tiny catalog holds no window");
    assert_eq!(driver.sidebar_scroll, 0);

    // An empty catalog: no cursor at all.
    let empty: [ProcessSummary; 0] = [];
    driver.table_selected = Some(0);
    driver.hover = Some(0);
    let _ = draw_collapsed(&mut driver, 100, 19, &empty);
    assert_eq!(driver.table_selected, None, "no rows, no cursor");
    assert_eq!(driver.hover, None, "no rows, no hover");
}

/// THE GATE ITSELF: the roof compares TERMINAL rows (the chrome
/// counted back in) under the width law — 34 rows of glass collapses
/// (39 < 40), 35 rides the stack (40 stands), and the wide face is
/// immune at any height (the three columns ride their own law).
#[test]
fn the_gate_is_height_under_the_width_law() {
    let world = world_of(30);

    // 34 rows: collapsed — the tree the strip, its scroll zeroed.
    let mut driver = fresh(&world);
    driver.tree_scroll = 5;
    let _ = draw_collapsed(&mut driver, 100, 34, &world);
    assert_eq!(
        driver.tree_area,
        Rect::new(0, 0, 100, 1),
        "under the roof the face collapses"
    );
    assert_eq!(driver.table_area, Rect::new(0, 1, 100, 33));
    assert_eq!(driver.tree_scroll, 0, "the strip's gate zeroes");

    // 35 rows: the stack stands — the halves split 17/18, the tree's
    // clamp (the stacked face's own law) holding the seeded offset
    // against a body that fits it.
    let mut driver = fresh(&world);
    driver.tree_scroll = 5;
    let _ = draw_collapsed(&mut driver, 100, 35, &world);
    assert_eq!(
        driver.tree_area,
        Rect::new(0, 0, 100, 17),
        "at the roof the stack stands"
    );
    assert_eq!(driver.table_area, Rect::new(0, 17, 100, 18));
    assert_eq!(driver.tree_scroll, 5, "the stacked clamp holds the offset");

    // THE WIDE FACE'S IMMUNITY: 200 columns ride the three columns at
    // ANY height — a 14-row glass keeps its full-height columns.
    let mut driver = fresh(&world);
    let _ = draw_collapsed(&mut driver, 200, 14, &world);
    assert_eq!(driver.tree_area.height, 14, "the wide face's column");
    assert_eq!(driver.table_area.height, 14, "the wide face's column");
}
