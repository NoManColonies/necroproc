//! The dashboard's hit-test pins: the table half's click-to-catalog
//! arithmetic — the rules and the header spent around the glass, the
//! scroll window's conversion, the below-last-row clamp — BOTH AXES
//! gating (the row against the glass's y band, the column against
//! its x extent — the three-column face and the bare body alike).
//! Pure geometry, no terminal.

use super::super::table_hit;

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
