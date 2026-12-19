//! The swap's tests, beside the sweep law's own file: the wash
//! constants, the front, the canvas, the stacking and the live
//! rows — moved out of the parent under the file law (the child
//! topic-file pattern), one glob binding them back.

use ratatui::style::Color;

use super::*;

/// A buffer of `w`×`h`, every cell speaking `fill` in plain red —
/// the pins read symbols and styles off it.
fn filled(w: u16, h: u16, fill: &str) -> Buffer {
    let area = Rect::new(0, 0, w, h);
    let mut buf = Buffer::empty(area);
    for y in 0..h {
        for x in 0..w {
            buf[(x, y)].set_symbol(fill).set_fg(Color::Red);
        }
    }
    buf
}

/// The sweep risen over an `a` seed and a `b` fresh body — the
/// common rig: the overlay captures `b` as the layer's fresh and
/// stamps the `a` canvas over the frame, ready to step. The SCREEN
/// is the draw's truth (what the pane paints each frame); the FRAME
/// carries the washes.
fn rising() -> (Sweep, Buffer, Buffer) {
    let area = Rect::new(0, 0, 10, 4);
    let mut sweep = Sweep::new(filled(10, 4, "a"), area);
    let screen = filled(10, 4, "b");
    let mut buf = screen.clone();
    sweep.overlay(&mut buf);
    (sweep, screen, buf)
}

/// ONE FRAME of the real flow, at 1ms granularity: the draw paints
/// the screen WHOLE onto the frame (the pane never shows last
/// frame's wash — the draw's truth is total), the overlay splits
/// (released rows adopt the screen's cells, washing rows take the
/// canvas stamp), the step eats a millisecond. The pins ride the
/// same per-frame order view.rs speaks.
fn notch(sweep: &mut Sweep, screen: &Buffer, buf: &mut Buffer) {
    buf.clone_from(screen);
    sweep.overlay(buf);
    sweep.step(buf, Duration::from_millis(1));
}

/// `n` one-millisecond frames.
fn notches(sweep: &mut Sweep, screen: &Buffer, buf: &mut Buffer, n: usize) {
    for _ in 0..n {
        notch(sweep, screen, buf);
    }
}

/// THE CONSTANTS: the legs sit inside the user's 5–15ms band, the
/// stagger runs below a row's whole cycle (the overlap — the next
/// row's wash starts as the previous fades in), and the beat is
/// fine enough to sample the 6ms legs mid-color.
#[test]
fn the_wash_constants_keep_the_rows_overlapping_and_inside_the_band() {
    assert_eq!(ROW_OUT, Duration::from_millis(6));
    assert_eq!(ROW_IN, Duration::from_millis(6));
    for leg in [ROW_OUT, ROW_IN] {
        let ms = leg.as_millis();
        assert!(
            (5..=15).contains(&ms),
            "the leg sits in the user's band: {ms}ms"
        );
    }
    assert_eq!(STAGGER, Duration::from_millis(6));
    let row_cycle = (ROW_OUT + ROW_IN).as_millis();
    assert!(
        STAGGER.as_millis() < row_cycle,
        "the stagger overlaps: {} < {row_cycle}",
        STAGGER.as_millis()
    );
    assert_eq!(FRAME_STEP, Duration::from_millis(4));
    assert!(
        FRAME_STEP.as_millis() < ROW_OUT.as_millis() * 2,
        "the beat samples a 6ms leg mid-color"
    );
}

/// THE FRONT: rows stamp top → bottom, one stagger apart — the
/// stamped set is a prefix that only grows, never a hole, never a
/// backup.
#[test]
fn the_front_travels_top_to_bottom_and_never_backs_up() {
    let (mut sweep, screen, mut buf) = rising();
    let mut seen = Vec::new();
    for _ in 0..40 {
        notch(&mut sweep, &screen, &mut buf);
        seen.push(sweep.stamped_prefix());
    }
    // Monotone growth, prefix form throughout.
    for pair in seen.windows(2) {
        assert!(pair[1] >= pair[0], "the front never backs up: {seen:?}");
    }
    assert_eq!(seen[0], 0, "nothing stamps inside the first millisecond");
    // Row n's stamp sits at n·6+6 — the whole 4-row body stamped
    // by the 24th millisecond, and not all before the 6th.
    assert_eq!(seen[5], 1, "row 0 stamped at 6ms");
    assert_eq!(seen[11], 2, "row 1 stamped at 12ms");
    assert_eq!(seen[17], 3, "row 2 stamped at 18ms");
    assert_eq!(seen[23], 4, "row 3 stamped at 24ms");
}

/// THE BACKDROP MID-STATE, EXACT PHASES via fed 1ms steps: row 0
/// mid-out speaks the OLD symbol in a TRUE mid-color (red lerping
/// to the PANEL floor); the out→in boundary stamps the fresh
/// symbol under ≈backdrop colors — the invisible swap; the in leg
/// then walks the colors back to the fresh body's own.
#[test]
fn the_backdrop_mid_state_walks_out_to_the_floor_and_back_in() {
    let (mut sweep, screen, mut buf) = rising();

    // 3ms: row 0 mid-out — the old symbol, a true mid-color.
    notches(&mut sweep, &screen, &mut buf, 3);
    assert_eq!(
        buf[(0, 0)].symbol(),
        "a",
        "the old symbol rides the wash out"
    );
    // A TRUE mid-color: off both endpoints (the wash runs in
    // tachyonfx's own color space — the exact mix is its law, not
    // an RGB average this pin would second-guess).
    let mid = buf[(0, 0)].style().fg.expect("a color stands");
    assert_ne!(mid, Color::Red, "the wash left the seed red");
    assert_ne!(mid, theme::panel(), "and has not reached the floor");

    // 6ms: the out leg completes — the stamp lands the fresh
    // symbol under the floor's colors (the invisible swap), the
    // in leg's wash to follow. Colors never reach the seed's red
    // again on this row.
    notches(&mut sweep, &screen, &mut buf, 3);
    assert!(sweep.row_stamped(0, 0), "the stamp at the boundary");
    assert!(sweep.row_out_done(0, 0), "the out leg done");
    assert_eq!(buf[(0, 0)].symbol(), "b", "the fresh symbol stands");
    let boundary = buf[(0, 0)].style().fg.expect("a color stands");
    assert_ne!(boundary, Color::Red, "the boundary left the seed red");

    // 9ms: the in leg mid-flight — the fresh symbol in a color
    // between the floor and the fresh body's own.
    notches(&mut sweep, &screen, &mut buf, 3);
    assert_eq!(buf[(0, 0)].symbol(), "b", "the fresh symbol stands");
    let nine = buf[(0, 0)].style().fg.expect("a color stands");
    assert_ne!(nine, theme::panel(), "the wash left the floor");
    assert_ne!(nine, Color::Red, "and has not reached the fresh red");

    // 12ms: the in leg done — the fresh body's own colors stand.
    notches(&mut sweep, &screen, &mut buf, 3);
    assert_eq!(
        buf[(0, 0)].style().fg,
        Some(Color::Red),
        "the fresh red lands"
    );
    assert!(sweep.row_out_done(0, 1), "the front moved on");
}

/// THE LANDING: swept past its whole cycle, every body cell is
/// the fresh body cell-for-cell — symbols and styles — and the
/// sweep ends ON content (no blank tail to heal into place).
#[test]
fn the_sweep_lands_cell_for_cell_on_the_fresh_body() {
    let (mut sweep, screen, mut buf) = rising();
    let fresh = filled(10, 4, "b");
    let total = STAGGER.as_millis() * 3 + (ROW_OUT + ROW_IN).as_millis();
    notches(&mut sweep, &screen, &mut buf, total as usize + 1);
    assert!(sweep.is_done(), "done past the whole cycle");
    for y in 0..4 {
        for x in 0..10 {
            assert_eq!(buf[(x, y)].symbol(), fresh[(x, y)].symbol(), "({x}, {y})");
            assert_eq!(buf[(x, y)].style(), fresh[(x, y)].style(), "({x}, {y})");
        }
    }
}

/// THE CAPTURE, ONCE: a layer takes the frame's fresh body at its
/// FIRST overlay — later overlays never re-read, so a body that
/// changed between frames cannot bend an already-flying layer.
#[test]
fn the_capture_happens_once_at_the_first_overlay() {
    let (mut sweep, _screen, mut buf) = rising();
    assert_eq!(
        sweep.fresh_symbol(0, 0, 0),
        "b",
        "the first overlay captured"
    );

    // The glass moved on — a third body renders. The overlay runs
    // every frame; the capture does not.
    let mut third = filled(10, 4, "c");
    sweep.overlay(&mut third);
    assert_eq!(
        sweep.fresh_symbol(0, 0, 0),
        "b",
        "the capture happened once"
    );

    // And the stamp proves it: row 0's stamp lands the FIRST
    // fresh body, not the frame's newest paint.
    sweep.step(&mut buf, ROW_OUT + Duration::from_millis(1));
    assert_eq!(buf[(0, 0)].symbol(), "b", "the first fresh body stamped");
}

/// THE STACKING LAW: a swap landing mid-flight stacks a layer —
/// two begins, two layers — and the glass carries the double
/// front: the newest body above the new front, the first swap's
/// body in the band between the fronts, the seed below the elder.
#[test]
fn a_mid_flight_arm_stacks_a_layer_and_the_double_front_bands() {
    let area = Rect::new(0, 0, 10, 4);
    let mut sweep = Sweep::new(filled(10, 4, "a"), area);

    // Layer 1: seed `a` → fresh `b`, front descending.
    let screen = filled(10, 4, "b");
    let mut buf = screen.clone();
    sweep.overlay(&mut buf);
    notches(&mut sweep, &screen, &mut buf, 10);
    assert_eq!(sweep.layer_count(), 1, "one layer flies");

    // Layer 2 stacks: seed unchanged, fresh `c` captured at this
    // frame's overlay.
    let screen = filled(10, 4, "c");
    let mut buf = screen.clone();
    sweep.stack();
    sweep.overlay(&mut buf);
    assert_eq!(sweep.layer_count(), 2, "the swap stacked a layer");
    assert_eq!(sweep.fresh_symbol(1, 0, 0), "c", "the new layer captured c");

    // The band: 10ms into layer 2's own flight — its row 0 has
    // stamped (at its 6ms), its row 1 has not (22ms absolute);
    // layer 1's rows 1 and 2 stamped below the new front (12ms,
    // 18ms) and row 3 still speaks the seed. The glass reads —
    // top to bottom — `c`, `b`, `b`, `a`.
    notches(&mut sweep, &screen, &mut buf, 10);
    assert_eq!(buf[(0, 0)].symbol(), "c", "the newest front, topmost");
    assert_eq!(buf[(0, 1)].symbol(), "b", "the band speaks layer 1's body");
    assert_eq!(buf[(0, 2)].symbol(), "b", "the band's other row");
    assert_eq!(buf[(0, 3)].symbol(), "a", "the seed below the elder front");
}

/// THE PILE SELF-BOUNDS AND CONVERGES: past both layers' totals
/// every row is the newest body cell-for-cell; the elder layer
/// dropped first (its stamps absorbed into the canvas), the sweep
/// ended on the newest, and the heal is owed exactly once.
#[test]
fn the_pile_self_bounds_and_converges_to_the_newest_body() {
    let area = Rect::new(0, 0, 10, 4);
    let mut sweep = Sweep::new(filled(10, 4, "a"), area);
    let screen = filled(10, 4, "b");
    let mut buf = screen.clone();
    sweep.overlay(&mut buf);
    notches(&mut sweep, &screen, &mut buf, 10);
    let screen = filled(10, 4, "c");
    let mut buf = screen.clone();
    sweep.stack();
    sweep.overlay(&mut buf);

    // Past layer 1's total (30ms absolute): it dropped, layer 2
    // still flies.
    notches(&mut sweep, &screen, &mut buf, 20);
    assert_eq!(sweep.layer_count(), 1, "the elder layer dropped first");
    assert!(!sweep.is_done(), "the newest layer still flies");

    // Past layer 2's total (40ms absolute): every row the newest
    // body, the sweep done.
    let fresh = filled(10, 4, "c");
    notches(&mut sweep, &screen, &mut buf, 11);
    assert!(sweep.is_done(), "the sweep ends on the newest body");
    for y in 0..4 {
        for x in 0..10 {
            assert_eq!(buf[(x, y)].symbol(), fresh[(x, y)].symbol(), "({x}, {y})");
            assert_eq!(buf[(x, y)].style(), fresh[(x, y)].style(), "({x}, {y})");
        }
    }
}

/// THE LIVE ROWS: past row 0's whole cycle (twelve notches — in leg
/// done at 12ms) the row is RELEASED — a live cell the draw paints
/// into it stands the very next overlay, while the rows behind the
/// front keep their truths (row 1 the capture, row 3 the seed) and
/// the canvas follows the glass onto the released row.
#[test]
fn a_swept_row_goes_live_while_the_front_travels_on() {
    let (mut sweep, mut screen, mut buf) = rising();
    notches(&mut sweep, &screen, &mut buf, 12);
    // The child printed a delta on the released row — the screen's
    // truth changes under the travelling front.
    screen[(0, 0)].set_symbol("z");
    notch(&mut sweep, &screen, &mut buf);
    assert_eq!(
        buf[(0, 0)].symbol(),
        "z",
        "the live cell stands on the released row"
    );
    assert_eq!(buf[(0, 1)].symbol(), "b", "row 1 still the capture");
    assert_eq!(buf[(0, 3)].symbol(), "a", "row 3 still the seed");
    assert_eq!(
        sweep.canvas_symbol(0, 0),
        "z",
        "the canvas follows the glass"
    );
}

/// THE CAPTURE-HOLD: a row MID-WASH keeps its captured snapshot — a
/// delta painted onto it mid-flight never shows (the in leg lerps
/// toward canvas truth; a symbol changing under it would break the
/// invisible swap). The frame reads the capture, the canvas keeps it.
#[test]
fn a_row_mid_wash_keeps_its_captured_snapshot() {
    let (mut sweep, mut screen, mut buf) = rising();
    notches(&mut sweep, &screen, &mut buf, 9); // row 0 stamped at 6ms, mid-wash at 9ms
    screen[(0, 0)].set_symbol("z");
    notch(&mut sweep, &screen, &mut buf);
    assert_eq!(
        buf[(0, 0)].symbol(),
        "b",
        "the frame reads the capture, not the delta"
    );
    assert_eq!(
        sweep.canvas_symbol(0, 0),
        "b",
        "the canvas keeps the captured truth"
    );
}

/// THE RELEASE IS PER FRAME, NEVER ONCE: a released row keeps
/// accepting deltas — each overlay re-reads the live paint into the
/// canvas and leaves the frame alone, so the second delta rides the
/// same as the first.
#[test]
fn a_live_row_s_delta_rides_every_frame() {
    let (mut sweep, mut screen, mut buf) = rising();
    notches(&mut sweep, &screen, &mut buf, 12);
    screen[(0, 0)].set_symbol("z");
    notch(&mut sweep, &screen, &mut buf);
    assert_eq!(buf[(0, 0)].symbol(), "z", "the first delta stands");
    screen[(0, 0)].set_symbol("w");
    notch(&mut sweep, &screen, &mut buf);
    assert_eq!(
        buf[(0, 0)].symbol(),
        "w",
        "the second delta rides too — per frame"
    );
    assert_eq!(sweep.canvas_symbol(0, 0), "w", "the canvas keeps following");
}

/// THE STACK RECLAIMS: a layer stacked onto a flight whose row 0
/// went live — the new front's verdict retakes the row, the stack
/// frame reads the live cell (the canvas's truth, one beat old at
/// most), and the flight converges cell-for-cell to the newest body,
/// row 0's stamp landing the newest truth.
#[test]
fn a_stacked_layer_reclaims_a_live_row_and_washes_from_its_truth() {
    let area = Rect::new(0, 0, 10, 4);
    let mut sweep = Sweep::new(filled(10, 4, "a"), area);
    let mut screen = filled(10, 4, "b");
    let mut buf = screen.clone();
    sweep.overlay(&mut buf);
    notches(&mut sweep, &screen, &mut buf, 12);
    screen[(0, 0)].set_symbol("z");
    notch(&mut sweep, &screen, &mut buf);
    assert_eq!(
        sweep.canvas_symbol(0, 0),
        "z",
        "the canvas holds the live cell"
    );

    // The stack: the draw paints the new body whole — the screen
    // moves — and the new front reclaims row 0, the canvas's live
    // truth stamping back over the frame.
    let screen = filled(10, 4, "c");
    let mut buf = screen.clone();
    sweep.stack();
    sweep.overlay(&mut buf);
    assert_eq!(
        buf[(0, 0)].symbol(),
        "z",
        "the stack frame reads the live cell"
    );

    // The flight converges to the newest body, row 0 included.
    let fresh = filled(10, 4, "c");
    let total = STAGGER.as_millis() * 3 + (ROW_OUT + ROW_IN).as_millis();
    notches(&mut sweep, &screen, &mut buf, total as usize + 1);
    assert!(sweep.is_done(), "done past layer 2's whole cycle");
    for y in 0..4 {
        for x in 0..10 {
            assert_eq!(buf[(x, y)].symbol(), fresh[(x, y)].symbol(), "({x}, {y})");
            assert_eq!(buf[(x, y)].style(), fresh[(x, y)].style(), "({x}, {y})");
        }
    }
    assert_eq!(
        sweep.canvas_symbol(0, 0),
        "c",
        "row 0's stamp landed the newest truth"
    );
}

/// THE STAMP LAW: a row's stamp and its out leg's completion are
/// the same step — no in leg ever runs on an unstamped row (the
/// in leg's lead is the out leg's whole span, so by the time it
/// can paint, the stamp has landed).
#[test]
fn the_stamp_lands_the_step_the_out_leg_completes_and_never_later() {
    let (mut sweep, screen, mut buf) = rising();
    for _ in 0..40 {
        notch(&mut sweep, &screen, &mut buf);
        for row in 0..4 {
            if sweep.row_out_done(0, row) {
                assert!(
                    sweep.row_stamped(0, row),
                    "row {row} stamped the step its out leg completed"
                );
            } else {
                // The in leg cannot precede the out leg: its
                // delay is the out leg's lead plus ROW_OUT.
                assert!(
                    !sweep.row_stamped(0, row),
                    "no stamp before the out leg completes"
                );
            }
        }
    }
}

/// THE SEED LAW: mid-flight paints never refresh the stash (the
/// canvas is the continuity), so a mid-sweep arm stacks a layer
/// and consumes no stash.
#[test]
fn a_mid_sweep_arm_stacks_and_consumes_no_stash() {
    let area = Rect::new(0, 0, 10, 4);
    let mut state = SwapState::new();
    state.stash(&filled(10, 4, "a"), area);
    state.arm();
    state.begin();
    assert!(!state.stashed(), "the seed was taken");
    assert!(state.flying());

    // A mid-flight paint: the stash gate refuses it.
    state.stash(&filled(10, 4, "b"), area);
    assert!(!state.stashed(), "the canvas is the continuity");

    // The mid-sweep arm: stacks, consumes nothing.
    state.arm();
    state.begin();
    assert!(state.flying());
    assert!(!state.stashed(), "a mid-sweep arm consumes no stash");
    let sweep = state.flight().expect("the flight");
    assert_eq!(sweep.layer_count(), 2, "the arm stacked a layer");
}

/// THE GATES: no arm, no flight; an arm without a stash, no
/// flight; an empty body, no flight; the reset drops everything —
/// and THE FLIP: a swap landing in the end-breath is a REAL sweep
/// from the final body (the sweep ends on content — the old
/// goes-instant gate is retired).
#[test]
fn begin_gates_on_the_arm_the_stash_and_the_empty_body_and_the_end_breath_flips() {
    let area = Rect::new(0, 0, 10, 4);
    // No arm — the stash alone never flies.
    let mut state = SwapState::new();
    state.stash(&filled(10, 4, "a"), area);
    state.begin();
    assert!(!state.flying(), "no arm, no flight");

    // An arm without a stash — the first-ever body — no flight.
    let mut state = SwapState::new();
    state.arm();
    state.begin();
    assert!(!state.flying(), "no stash, no flight");
    assert!(!state.armed_stands(), "the arm consumed");

    // An empty body — nothing to sweep.
    let mut state = SwapState::new();
    state.stash(&Buffer::empty(Rect::new(0, 0, 0, 3)), Rect::new(0, 0, 0, 3));
    state.arm();
    state.begin();
    assert!(!state.flying(), "an empty body goes instant");

    // The reset drops everything — the tab flipped away.
    let mut state = SwapState::new();
    state.stash(&filled(10, 4, "a"), area);
    state.arm();
    state.reset();
    state.begin();
    assert!(!state.flying(), "the reset swept the arm");

    // THE END-BREATH FLIP: the flight concluded, the concluding
    // paint stashed its final (content-bearing) body — the next
    // arm sweeps from it, and the heal beat still fires.
    let mut state = SwapState::new();
    state.stash(&filled(10, 4, "a"), area);
    state.arm();
    state.begin();
    state.conclude();
    state.stash(&filled(10, 4, "z"), area);
    state.arm();
    state.begin();
    assert!(state.flying(), "the end-breath arm is a real sweep");
    assert!(state.next_wake().is_some(), "and the beat runs");
}

/// THE CANVAS OVER THE FRESH PAINT: the overlay stamps the canvas
/// — the glass's last quiet truth — over whatever the draw
/// painted, cell for cell, wherever the body sits in the frame.
#[test]
fn the_overlay_stamps_the_canvas_over_the_fresh_paint() {
    let area = Rect::new(0, 0, 10, 4);
    let mut state = SwapState::new();
    let old = filled(10, 4, "a");
    state.stash(&old, area);
    state.arm();
    state.begin();
    assert!(state.flying(), "the arm became a flight");

    // The glass moved on: the fresh body speaks differently.
    let mut fresh = filled(10, 4, "b");
    let sweep = state.flight().expect("the flight");
    sweep.overlay(&mut fresh);
    for y in 0..4 {
        for x in 0..10 {
            assert_eq!(fresh[(x, y)].symbol(), "a", "cell ({x}, {y}) restored");
            assert_eq!(fresh[(x, y)].style().fg, Some(Color::Red));
        }
    }
}

/// THE OFF-ORIGIN BODY: the panel's body never sits at the
/// buffer's origin (the strip and horde rows above it) — the
/// stash freezes it and the overlay restores it by absolute frame
/// coordinates against origin-anchored canvas cells. The buffer
/// index law (absolute positions, one area), pinned where it
/// bit: the crate's Buffer indexes by position INSIDE its area,
/// not by offset.
#[test]
fn the_off_origin_body_stashes_and_overlays_by_absolute_frame_coordinates() {
    let rect = Rect::new(0, 3, 80, 19);
    let glass = filled(80, 24, "a");
    let mut state = SwapState::new();
    state.stash(&glass, rect);
    state.arm();
    state.begin();
    assert!(state.flying(), "the off-origin body flies");

    // The fresh frame speaks differently; the overlay restores
    // the canvas rows — and one notch of the wash runs against
    // the absolute rect without a panic.
    let mut fresh = filled(80, 24, "b");
    let sweep = state.flight().expect("the flight");
    sweep.overlay(&mut fresh);
    for y in 0..19 {
        for x in 0..80 {
            assert_eq!(fresh[(x, 3 + y)].symbol(), "a", "cell ({x}, {})", 3 + y);
        }
    }
    // Above the body: the frame's own rows, untouched.
    assert_eq!(fresh[(0, 2)].symbol(), "b", "above the body stands");
    // One notch of the wash against the absolute rect — it runs
    // (the panic is the assert) and only ever touches body rows.
    sweep.step(&mut fresh, FRAME_STEP);
    let left = fresh
        .content()
        .iter()
        .filter(|cell| cell.symbol() == "a")
        .count();
    assert!(left <= 19 * 80, "the wash ate into the body");
}

/// THE BEAT: the driver's deadline exists while the flight runs
/// and once past its end — the heal beat that lays the fresh
/// body's live deltas — then silence. A quiet world parks on
/// `None`.
#[test]
fn the_next_wake_beats_while_flying_and_heals_once_past_the_end() {
    let area = Rect::new(0, 0, 10, 4);
    let mut state = SwapState::new();
    assert_eq!(state.next_wake(), None, "a quiet world wakes nothing");

    state.stash(&filled(10, 4, "a"), area);
    state.arm();
    state.begin();
    assert!(state.next_wake().is_some(), "the flight beats");
    assert!(state.next_wake().is_some(), "and again — the flight holds");

    state.conclude();
    assert!(
        state.next_wake().is_some(),
        "the heal beat — one past the end"
    );
    assert_eq!(state.next_wake(), None, "the heal spent, silence");
}
