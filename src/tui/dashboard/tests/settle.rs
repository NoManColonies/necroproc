//! THE SHARED SETTLE LAW's unit table: both directions' drags, the
//! quiet interior, the wrap's jump, the tiny-budget guard's rungs,
//! and the margin-0 equivalence — the law beside
//! [`crate::tui::driver::settle_table_view`], spoken by the table
//! half, the sidebar's seat, and the choosers alike, pinned here
//! without a terminal.

use crate::tui::driver::EDGE_MARGIN;
use crate::tui::driver::hop_target;
use crate::tui::driver::settle_view;

/// THE DRAGS: the cursor nearer the top edge than the margin pulls
/// the window to its seat (the floor eating the overflow); the
/// cursor within the margin of the bottom edge pushes the window up
/// until the seat parks `margin` rows above it; the quiet interior
/// moves nothing. Each case settles TWICE — a dragged seat must
/// quiet both edges, the second settle proving the fixed point (no
/// flip-flop across frames).
#[test]
fn the_margin_drags_both_ways_and_the_interior_is_quiet() {
    let budget = 10;
    let len = 40;

    // THE INTERIOR: cursor mid-window — no drag, the clamp alone.
    let mut scroll = 8;
    settle_view(&mut scroll, budget, len, Some(12));
    assert_eq!(scroll, 8, "the quiet interior holds");
    settle_view(&mut scroll, budget, len, Some(12));
    assert_eq!(scroll, 8, "the quiet seat is the fixed point");

    // THE TOP DRAG: cursor 9, window 8 — nearer the top edge than
    // the margin of 2: the window pulls down to seat it with the
    // margin's air above (floor 0 eating any overflow).
    let mut scroll = 8;
    settle_view(&mut scroll, budget, len, Some(9));
    assert_eq!(scroll, 7, "the top drag seats the cursor margin-deep");
    settle_view(&mut scroll, budget, len, Some(9));
    assert_eq!(scroll, 7, "the top seat is the fixed point");

    // THE BOTTOM DRAG: cursor at the window's edge — the window
    // pushes up until the seat parks 2 rows above the bottom edge.
    let mut scroll = 8;
    settle_view(&mut scroll, budget, len, Some(16));
    assert_eq!(scroll, 9, "the bottom drag parks the seat margin-high");
    settle_view(&mut scroll, budget, len, Some(16));
    assert_eq!(scroll, 9, "the bottom seat is the fixed point");

    // THE FLOOR: a top drag from a shallow window eats into the 0.
    let mut scroll = 1;
    settle_view(&mut scroll, budget, len, Some(1));
    assert_eq!(scroll, 0, "the floor holds at the top");
}

/// THE WRAP: the cursor jumping window to window in ONE settle —
/// the `k` from the seat wraps to the last row — and back. The law
/// is not incremental: any jump settles whole. THE END IS FLUSH:
/// the wrap's park clamps to the ceiling `len − budget` — the last
/// row sits on the window's bottom edge, no blank air below it.
#[test]
fn the_wrap_jumps_settle_whole() {
    let budget = 17;
    let len = 30;

    // The walked-down window (the pty walk's own numbers): the
    // cursor wrapped from row 0 to the last row — the window jumps
    // to park the seat, the CEILING eating the margin's over-park
    // (the old law said 15, two empty rows under the cursor).
    let mut scroll = 0;
    settle_view(&mut scroll, budget, len, Some(29));
    assert_eq!(scroll, 13, "the wrap parks the last row on the bottom edge");
    settle_view(&mut scroll, budget, len, Some(29));
    assert_eq!(scroll, 13, "stable across the frames");

    // And the wrap back: the top drag eats to the floor.
    settle_view(&mut scroll, budget, len, Some(0));
    assert_eq!(scroll, 0, "the wrap home parks at the top");
}

/// THE GUARD'S RUNGS: the margin lives only while the fixed point
/// does — `budget ≥ 2·margin + 1` — so the working margin is
/// [`EDGE_MARGIN`] capped at `(budget − 1) / 2`: full air from
/// budget 5, one rung at budget 3, the edge-tight law at 2 and
/// below. Each rung pinned at its dragged seat, twice.
#[test]
fn the_tiny_glasses_degrade_one_rung_at_a_time() {
    // BUDGET 5: the full margin of 2 — the parked seat 2 above.
    let mut scroll = 0;
    settle_view(&mut scroll, 5, 30, Some(4));
    assert_eq!(scroll, 2, "budget 5 speaks the full margin");
    settle_view(&mut scroll, 5, 30, Some(4));
    assert_eq!(scroll, 2, "and holds");

    // BUDGET 4: one rung down — margin 1 (the plan's `/2` sketch
    // would speak 2 here and flip-flop: the bottom drag lands the
    // seat at the top, the top drag drags it back; the fixed point
    // `budget ≥ 2·margin + 1` forbids it).
    let mut scroll = 0;
    settle_view(&mut scroll, 4, 30, Some(3));
    assert_eq!(scroll, 1, "budget 4 degrades to margin 1");
    settle_view(&mut scroll, 4, 30, Some(3));
    assert_eq!(scroll, 1, "and holds");

    // BUDGET 3: margin 1 still (the cap (budget−1)/2).
    let mut scroll = 0;
    settle_view(&mut scroll, 3, 30, Some(2));
    assert_eq!(scroll, 1, "budget 3 speaks margin 1");
    settle_view(&mut scroll, 3, 30, Some(2));
    assert_eq!(scroll, 1, "and holds");

    // BUDGET 2: the guard hits 0 — the edge-tight law.
    let mut scroll = 0;
    settle_view(&mut scroll, 2, 30, Some(1));
    assert_eq!(scroll, 0, "budget 2 keeps the seat on the bottom edge");
    settle_view(&mut scroll, 2, 30, Some(1));
    assert_eq!(scroll, 0, "and holds");

    // BUDGET 1: one row, the seat always the window.
    let mut scroll = 3;
    settle_view(&mut scroll, 1, 30, Some(7));
    assert_eq!(scroll, 7, "budget 1 parks the window on the seat");
}

/// THE MARGIN-0 EQUIVALENCE: at margin 0 the law IS the old
/// ensure-visible law bit-for-bit — pinned through the guard's
/// budget-2 rung against the old arithmetic's answers, and the
/// cursorless settle (the seat not yet lit) moving the clamp alone.
#[test]
fn margin_zero_is_the_old_law_bit_for_bit() {
    // The old law's own cases at margin 0 (budget 2, the rung where
    // the guard speaks 0): above, below, at the edges.
    let mut scroll = 4;
    settle_view(&mut scroll, 2, 30, Some(1));
    assert_eq!(scroll, 1, "above: the window to the seat");
    let mut scroll = 4;
    settle_view(&mut scroll, 2, 30, Some(6));
    assert_eq!(scroll, 5, "below: the seat at the bottom edge");
    let mut scroll = 4;
    settle_view(&mut scroll, 2, 30, Some(5));
    assert_eq!(scroll, 4, "on the bottom edge: no drag");

    // THE CLAMP ALONE: no cursor, a shrunken catalog — the view
    // never stranded past the last row.
    let mut scroll = 20;
    settle_view(&mut scroll, 10, 12, None);
    assert_eq!(scroll, 2, "the clamp caps the top alone");

    // THE ZERO BUDGET: the offset parks at the top.
    let mut scroll = 9;
    settle_view(&mut scroll, 0, 30, Some(3));
    assert_eq!(scroll, 0, "a one-row glass parks at the top");

    // The margin's own constant, named: the air the table half, the
    // sidebar's seat, and the choosers all keep.
    assert_eq!(EDGE_MARGIN, 2, "the optimistic margin is 2");
}

/// THE FITS-WHOLE GUARD: a catalog that fits the window NEVER
/// scrolls — the clamp parks the offset at 0 and the guard keeps the
/// margin from dragging past it (the last option always sits within
/// the margin of the bottom edge; without the guard the bottom drag
/// shoved rows off the top of a glass that never needed to scroll).
/// The over-budget neighbor parks FLUSH (item 109: the ceiling
/// clamps the drag's answer — the last row on the bottom edge, no
/// blank air below it).
#[test]
fn a_fitting_glass_never_scrolls_and_the_over_budget_neighbor_parks_flush() {
    // THE FITS-EXACT RUNG: the window exactly the catalog — the
    // walk's own numbers (len 10, budget 10, cursor last). The
    // settled TWICE proves the fixed point: 0, the first option
    // standing.
    let mut scroll = 0;
    settle_view(&mut scroll, 10, 10, Some(9));
    assert_eq!(scroll, 0, "the fits-exact glass never scrolls");
    settle_view(&mut scroll, 10, 10, Some(9));
    assert_eq!(scroll, 0, "the parked top is the fixed point");

    // THE TIGHT RUNG: one row of air to spare — still whole, still 0.
    let mut scroll = 0;
    settle_view(&mut scroll, 10, 9, Some(8));
    assert_eq!(scroll, 0, "the tight glass never scrolls");
    settle_view(&mut scroll, 10, 9, Some(8));
    assert_eq!(scroll, 0, "and holds");

    // THE FLUSH NEIGHBOR: one row OVER the budget — the drag's
    // answer clamps to the ceiling (the last row on the bottom
    // edge; the old margin-below over-scroll is retired).
    let mut scroll = 0;
    settle_view(&mut scroll, 10, 11, Some(10));
    assert_eq!(scroll, 1, "the over-budget neighbor parks flush");
    settle_view(&mut scroll, 10, 11, Some(10));
    assert_eq!(scroll, 1, "the flush park is the fixed point");
}

/// THE FLUSH END ON A LONG LIST: the last three rows all park the
/// window at the SAME ceiling — the cursor walking DOWN the bottom
/// edge instead of scrolling empty air — and one row above the
/// margin's reach still costs one row of window. Each park settled
/// twice (the fixed point).
#[test]
fn the_flush_end_parks_the_ceiling_on_the_last_rows() {
    let budget = 10;
    let len = 40;

    // The last three rows: one answer — the ceiling, 30. The cursor
    // walks the bottom edge.
    for cursor in [39, 38, 37] {
        let mut scroll = 0;
        settle_view(&mut scroll, budget, len, Some(cursor));
        assert_eq!(scroll, 30, "cursor {cursor} parks the ceiling");
        settle_view(&mut scroll, budget, len, Some(cursor));
        assert_eq!(scroll, 30, "cursor {cursor} holds the fixed point");
    }

    // One row above the flush rung: the drag costs its own row of
    // window — 29, the seat margin-high over row 37.
    let mut scroll = 0;
    settle_view(&mut scroll, budget, len, Some(36));
    assert_eq!(scroll, 29, "the drag's own rung under the flush park");
    settle_view(&mut scroll, budget, len, Some(36));
    assert_eq!(scroll, 29, "and it holds");
}

/// THE DRIFT HOP — "the row comes to you": a cursor outside the view
/// answers its next key with a re-seat onto the nearest in-view row
/// (the margin's air included); in view, no hop is owed — the key
/// routes' own gate ([`crate::tui::driver::hop_target`]; the view
/// never moves, the walk resuming from the visible row). The raw
/// offset clamps first, the over-scrolled wheel answered with the
/// truth the next paint will speak.
#[test]
fn the_drift_hop_brings_the_row_to_the_viewport() {
    // ABOVE: cursor 2, window 8 — the hop lands margin-deep from the
    // window's head.
    assert_eq!(
        hop_target(8, 10, 40, 2),
        Some(10),
        "the drifted-above cursor hops to the margin-deep top row"
    );
    // IN VIEW: no hop owed.
    assert_eq!(
        hop_target(8, 10, 40, 12),
        None,
        "the in-view cursor owes no hop"
    );
    // BELOW: cursor 20, window 0 — the hop lands the margin-high
    // bottom row.
    assert_eq!(
        hop_target(0, 10, 40, 20),
        Some(7),
        "the drifted-below cursor hops to the margin-high bottom row"
    );
    // THE OVER-SCROLL READ: the raw offset clamps first — the wheel
    // may have overshot the ceiling between frames.
    assert_eq!(
        hop_target(50, 10, 40, 2),
        Some(32),
        "the clamped read hops from the legal window"
    );
    // THE ZERO BUDGET: no view yet — the honest pre-frame park keeps
    // the old path (no hop).
    assert_eq!(
        hop_target(3, 0, 40, 2),
        None,
        "the pre-frame park owes no hop"
    );
    // THE EDGES: a fitting catalog never drifts (the window spans
    // whole) — and budget 1 parks the hop on the window's own row.
    assert_eq!(
        hop_target(0, 10, 8, 5),
        None,
        "the fitting glass has no outside"
    );
    assert_eq!(
        hop_target(3, 1, 40, 7),
        Some(3),
        "budget 1 hops the cursor onto the window's row"
    );
}
