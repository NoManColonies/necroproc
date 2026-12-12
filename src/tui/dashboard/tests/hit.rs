//! The dashboard's hit-test pins: the table half's click-to-catalog
//! arithmetic — the rules and the header spent around the glass, the
//! scroll window's conversion, the below-last-row clamp — BOTH AXES
//! gating (the row against the glass's y band, the column against
//! its x extent — the three-column face and the bare body alike);
//! and the title chrome's own hit-test — row 0 of a recorded half's
//! area, the zero rects routing nowhere, the collapsed split strip's
//! two rules answering by their x extents. Pure geometry, no
//! terminal.

use super::super::table_hit;
use super::super::title_hit;

use crate::tui::driver::Half;

/// THE TABLE'S HIT-TEST: the rule and the header spent above the
/// glass, the scroll window converting the clicked strip to a
/// catalog index, the below-last-row glass clamping to the end —
/// both axes gating (the column against the band's x extent) — and
/// `None` off the glass entirely.
#[test]
fn the_table_hit_test_maps_the_click_to_the_catalog() {
    // The half's geometry (the render's write-back shape): rule at
    // 10, header at 11, the data rows 12..21, the bottom rule at 21.
    let area = ratatui::layout::Rect {
        x: 0,
        y: 10,
        width: 80,
        height: 12,
    };

    // THE GLASS: row 12 is the first data row — index 0 at scroll 0.
    assert_eq!(table_hit(area, 0, 5, 5, 12, false), Some(0));
    assert_eq!(table_hit(area, 0, 5, 5, 13, false), Some(1));

    // THE SCROLL WINDOW: the same strips resolve deeper into the
    // catalog once the view is scrolled (the render's offset is the
    // hit-test's base).
    assert_eq!(table_hit(area, 3, 8, 5, 12, false), Some(3));
    assert_eq!(table_hit(area, 3, 8, 5, 14, false), Some(5));

    // THE CLAMP: a click on the below-last-row glass seats the last
    // row (the cursor lands at the end, never past it) — with and
    // without scroll pushing the math over.
    assert_eq!(
        table_hit(area, 0, 5, 5, 20, false),
        Some(4),
        "the glass clamps"
    );
    assert_eq!(
        table_hit(area, 3, 5, 5, 12, false),
        Some(3),
        "the clamp caps the scroll too"
    );

    // THE CHROME: the top rule, the header, the bottom rule, and
    // everything off the half answer nothing.
    assert_eq!(table_hit(area, 0, 5, 5, 10, false), None, "the top rule");
    assert_eq!(table_hit(area, 0, 5, 5, 11, false), None, "the header");
    assert_eq!(table_hit(area, 0, 5, 5, 21, false), None, "the bottom rule");
    assert_eq!(table_hit(area, 0, 5, 5, 9, false), None, "above the half");
    assert_eq!(table_hit(area, 0, 5, 5, 22, false), None, "below the half");

    // THE EMPTY CATALOG: nothing to seat anywhere.
    assert_eq!(table_hit(area, 0, 0, 5, 13, false), None);

    // THE BARE BODY'S LAW (`necroproc tabular`): the header spends
    // the rect's first row alone — no top rule above, no bottom rule
    // inside (the footer lives outside the body) — so the glass is
    // the rect's second row through its last. Same rect, one row
    // earlier open, one row later closed.
    assert_eq!(
        table_hit(area, 0, 5, 5, 11, true),
        Some(0),
        "the bare glass opens right under the header"
    );
    assert_eq!(
        table_hit(area, 0, 5, 5, 21, true),
        Some(4),
        "the bare glass reaches the last row"
    );
    assert_eq!(
        table_hit(area, 0, 5, 5, 10, true),
        None,
        "the header is chrome in the bare body too"
    );
    assert_eq!(
        table_hit(area, 0, 5, 5, 22, true),
        None,
        "the footer's row is outside the bare body"
    );
    assert_eq!(
        table_hit(area, 2, 8, 5, 13, true),
        Some(4),
        "the scroll window rides the bare glass the same"
    );

    // THE X GATE, THE THREE-COLUMN FACE: past 180 columns the table
    // sits BESIDE the tree — the panes share screen rows, and the
    // row axis alone would light the table's hover from the tree's
    // band. The same glass re-anchored at the face's right column:
    // the table's own band hits, the tree's band answers nothing,
    // and the bare body inherits the gate (inert at the stacked
    // face's full width, honest law here).
    let face = ratatui::layout::Rect {
        x: 110,
        y: 10,
        width: 90,
        height: 12,
    };
    assert_eq!(
        table_hit(face, 0, 5, 160, 12, false),
        Some(0),
        "the table's own band hits as before"
    );
    assert_eq!(
        table_hit(face, 0, 5, 60, 12, false),
        None,
        "a tree-band column on an aligned row is not the table"
    );
    assert_eq!(
        table_hit(face, 0, 5, 109, 12, false),
        None,
        "the seam's last cell is the tree's, not the table's"
    );
    assert_eq!(
        table_hit(face, 0, 5, 200, 12, false),
        None,
        "past the glass's right edge"
    );
    assert_eq!(
        table_hit(face, 0, 5, 160, 11, true),
        Some(0),
        "the bare body's glass opens right under its header, on its band"
    );
    assert_eq!(
        table_hit(face, 0, 5, 60, 11, true),
        None,
        "the bare body's x gate: the tree's band answers nothing"
    );

    // THE DEGENERATE HALF: a body too short for rule + header + one
    // row has no glass at all.
    let stub = ratatui::layout::Rect {
        x: 0,
        y: 10,
        width: 80,
        height: 2,
    };
    assert_eq!(table_hit(stub, 0, 5, 5, 12, false), None);
}

/// THE TITLE CHROME'S HIT-TEST: row 0 of a recorded half's area is
/// that half's — both axes gating — and the zero rects route nowhere
/// (below the sidebar's gate, before the first frame). The collapsed
/// face's split strip answers by the x extents (the categories rule
/// under the column's width, the tree rule under the rest), and a
/// body row never reads as its half's title.
#[test]
fn the_title_hit_test_names_the_half_under_the_rule_row() {
    let tree = ratatui::layout::Rect {
        x: 0,
        y: 2,
        width: 80,
        height: 19,
    };
    let table = ratatui::layout::Rect {
        x: 0,
        y: 21,
        width: 80,
        height: 20,
    };
    let sidebar = ratatui::layout::Rect::default();

    // THE HEADS: each half's own row 0 answers, by its x extent.
    assert_eq!(title_hit(tree, table, sidebar, 5, 2), Some(Half::Tree));
    assert_eq!(title_hit(tree, table, sidebar, 79, 2), Some(Half::Tree));
    assert_eq!(title_hit(tree, table, sidebar, 5, 21), Some(Half::Table));

    // BOTH AXES GATE: one row down is the body (the row arms' law),
    // past the width is nothing.
    assert_eq!(
        title_hit(tree, table, sidebar, 5, 3),
        None,
        "the body's first row is no title"
    );
    assert_eq!(title_hit(tree, table, sidebar, 80, 2), None);
    assert_eq!(title_hit(tree, table, sidebar, 5, 22), None);

    // THE ZERO RECTS ROUTE NOWHERE: the sidebar below its gate, the
    // whole face before the first frame.
    assert_eq!(
        title_hit(tree, table, sidebar, 5, 0),
        None,
        "the zeroed sidebar is not a title"
    );
    assert_eq!(
        title_hit(
            ratatui::layout::Rect::default(),
            ratatui::layout::Rect::default(),
            ratatui::layout::Rect::default(),
            5,
            0
        ),
        None,
        "no frame, no titles"
    );

    // THE COLLAPSED SPLIT STRIP: sidebar (0..19) and tree (19..130)
    // share row 0 — the x extents split them, the table's strip
    // answers at ITS row 0 below.
    let sidebar = ratatui::layout::Rect {
        x: 0,
        y: 0,
        width: 19,
        height: 1,
    };
    let tree = ratatui::layout::Rect {
        x: 19,
        y: 0,
        width: 111,
        height: 1,
    };
    let table = ratatui::layout::Rect {
        x: 0,
        y: 1,
        width: 130,
        height: 18,
    };
    assert_eq!(
        title_hit(tree, table, sidebar, 18, 0),
        Some(Half::Categories),
        "the categories rule's last cell — the seam cell rides its rect"
    );
    assert_eq!(
        title_hit(tree, table, sidebar, 19, 0),
        Some(Half::Tree),
        "the tree rule opens at the seam"
    );
    assert_eq!(title_hit(tree, table, sidebar, 129, 0), Some(Half::Tree));
    assert_eq!(
        title_hit(tree, table, sidebar, 5, 1),
        Some(Half::Table),
        "the table's strip is its own row 0"
    );
    assert_eq!(title_hit(tree, table, sidebar, 5, 2), None);
}
