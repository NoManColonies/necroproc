//! The resize banner's flood's end, no PTY: the tail grammar's table
//! (accepts and rejects), the flood landing ONE row with the newest
//! geometry, real output between resizes keeping both banners and the
//! child line, and the overwrite feed's exact bytes.

use super::*;

/// A seat geometry — the numbers every resize call in this file
/// speaks, wrapped once.
fn seat(rows: u16, cols: u16) -> (std::num::NonZeroU16, std::num::NonZeroU16) {
    (
        std::num::NonZeroU16::new(rows).expect("rows"),
        std::num::NonZeroU16::new(cols).expect("cols"),
    )
}

/// The screen's non-blank rows, bottom truth first — the visible
/// grid's own lines (trailing blanks never reach them).
fn screen_lines(metadata: &ProcessMetadata) -> Vec<String> {
    metadata
        .screen_rows()
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect()
}

#[test]
fn the_resize_tail_grammar_speaks_only_the_full_daemon_signed_shape() {
    // The real shape — iso8601_utc's own stamp format, a bracketed
    // preset, the multiplication sign U+00D7, the bars anchoring both
    // ends.
    assert!(is_resize_banner_tail(
        "─── 2026-12-12T10:00:00Z · [prod] · resized to 24×80 ───"
    ));
    for offset in ["+07:00", "-03:30", "+0545", "+0A:00", "+00:0"] {
        assert_eq!(
            is_resize_banner_tail(&format!(
                "─── 2026-12-12T10:00:00{offset} · [prod] · resized to 24×80 ───"
            )),
            matches!(offset, "+07:00" | "-03:30")
        );
    }
    // The preset body varies with the selection; the geometry digits
    // vary with the seat; the stamp's slots all move.
    assert!(is_resize_banner_tail(
        "─── 2026-01-01T00:00:00Z · [dev] · resized to 5×40 ───"
    ));
    assert!(is_resize_banner_tail(
        "─── 1999-12-31T23:59:59Z · [a.b-c/d] · resized to 999×9999 ───"
    ));
}

#[test]
fn the_resize_tail_grammar_rejects_the_siblings_and_the_lookalikes() {
    // THE SIBLINGS: same dim frame, not the token — every other
    // banner body the daemon speaks rejects whole.
    for sibling in [
        "─── 2026-12-12T10:00:00Z · [prod] · spawn #1 (manual) ───",
        "─── 2026-12-12T10:00:00Z · [prod] · crashed #2 (exited (code 7)) ───",
        "─── 2026-12-12T10:00:00Z · [prod] · stopped #1 (unpin) ───",
        "─── 2026-12-12T10:00:00Z · [prod] · pre-spawn #1: cargo build ───",
        "─── 2026-12-12T10:00:00Z · [prod] · pre-spawn #1 ok (exit 0) ───",
        "─── 2026-12-12T10:00:00Z · [prod] · degraded (probe failed) ───",
        "─── 2026-12-12T10:00:00Z · [prod] · recovered (probe ok) ───",
    ] {
        assert!(
            !is_resize_banner_tail(sibling),
            "a sibling shares the frame, never the token: {sibling:?}"
        );
    }
    // THE LOOKALIKES: the bare frame alone (no ` · ` at all).
    assert!(!is_resize_banner_tail("─── hello ───"));
    // A bad stamp — sub-second precision, a space separator: not the
    // exact iso8601_utc shape.
    assert!(!is_resize_banner_tail(
        "─── 2026-12-12T10:00:00.500Z · [prod] · resized to 24×80 ───"
    ));
    assert!(!is_resize_banner_tail(
        "─── 2026-12-12 10:00:00Z · [prod] · resized to 24×80 ───"
    ));
    // ASCII `x` instead of the multiplication sign.
    assert!(!is_resize_banner_tail(
        "─── 2026-12-12T10:00:00Z · [prod] · resized to 24x80 ───"
    ));
    // Trailing text past the closing bars.
    assert!(!is_resize_banner_tail(
        "─── 2026-12-12T10:00:00Z · [prod] · resized to 24×80 ─── extra"
    ));
    // THE WRAPPED TAIL: a pane narrower than the banner (~50 cols)
    // splits it, and the tail row is the split's end — the anchored
    // head never matches.
    assert!(!is_resize_banner_tail(" resized to 12×40 ───"));
}

#[test]
fn the_resize_flood_lands_one_row_and_the_newest_geometry_wins() {
    let metadata = sample_metadata();

    // THE DRAG: two geometries in a row — yesterday's append would
    // stack two banners; the overwrite lands ONE row.
    let (rows, cols) = seat(30, 100);
    metadata.resize_screen(rows, cols);
    let (rows, cols) = seat(31, 101);
    metadata.resize_screen(rows, cols);

    let lines = screen_lines(&metadata);
    assert_eq!(lines.len(), 1, "consecutive banners overwrite: {lines:?}");
    assert!(lines[0].starts_with("─── "), "the frame holds: {lines:?}");
    assert!(
        lines[0].ends_with(" · [prod] · resized to 31×101 ───"),
        "the newest geometry wins: {lines:?}"
    );
}

#[test]
fn real_output_between_resizes_keeps_both_banners_and_the_child_line() {
    let metadata = sample_metadata();

    let (rows, cols) = seat(30, 100);
    metadata.resize_screen(rows, cols);
    metadata.write_output(b"child says hi\n");
    let (rows, cols) = seat(31, 101);
    metadata.resize_screen(rows, cols);

    // The child's line is the tail when the second resize speaks —
    // it fails the grammar, so the banner APPENDS and everything
    // already on the screen stays.
    let lines = screen_lines(&metadata);
    assert_eq!(lines.len(), 3, "both banners and the child: {lines:?}");
    assert!(
        lines[0].ends_with(" · [prod] · resized to 30×100 ───"),
        "the first banner untouched: {lines:?}"
    );
    assert_eq!(lines[1], "child says hi", "the child's line untouched");
    assert!(
        lines[2].ends_with(" · [prod] · resized to 31×101 ───"),
        "the second banner appended below: {lines:?}"
    );
}

#[test]
fn the_overwrite_feed_is_cup_erase_and_the_fresh_line() {
    let metadata = sample_metadata();
    let mut fanout = metadata.output_tx.subscribe();

    // THE APPEND PATH: the bare banner line — the dim wrap, the
    // frame, the newline; no cursor dance.
    let (rows, cols) = seat(30, 100);
    metadata.resize_screen(rows, cols);
    let first = String::from_utf8(fanout.try_recv().expect("the banner fans out").into())
        .expect("the feed is utf-8");
    assert!(
        first.starts_with("\x1b[2m─── "),
        "the append is the bare line: {first:?}"
    );
    assert!(
        first.matches('\x1b').count() == 2,
        "the dim wraps are the only escapes — no cursor dance: {first:?}"
    );
    assert!(
        first.ends_with(" · [prod] · resized to 30×100 ───\x1b[0m\r\n"),
        "the body and the close: {first:?}"
    );
    let stamp = first
        .strip_prefix("\x1b[2m─── ")
        .and_then(|rest| rest.split(" · ").next())
        .expect("the stamp leads the line");
    assert!(
        is_banner_stamp(stamp) && stamp.ends_with('Z'),
        "the daemon's own stamp shape: {stamp:?}"
    );

    // THE OVERWRITE PATH: the fresh banner lands on the tail row —
    // the banner sat at row 0 (a fresh grid), so the CUP is 1-based
    // row 1, the erase-line clears it, then the line re-speaks with
    // a fresh stamp and the new geometry.
    let (rows, cols) = seat(31, 101);
    metadata.resize_screen(rows, cols);
    let second = String::from_utf8(fanout.try_recv().expect("the overwrite fans out").into())
        .expect("the feed is utf-8");
    assert!(
        second.starts_with("\x1b[1;1H\x1b[2K\x1b[2m─── "),
        "absolute CUP, erase-line, the fresh line: {second:?}"
    );
    assert!(
        second.ends_with(" · [prod] · resized to 31×101 ───\x1b[0m\r\n"),
        "the new geometry closes the overwritten line: {second:?}"
    );
    let stamp = second
        .strip_prefix("\x1b[1;1H\x1b[2K\x1b[2m─── ")
        .and_then(|rest| rest.split(" · ").next())
        .expect("the stamp leads the overwritten line");
    assert!(
        is_banner_stamp(stamp) && stamp.ends_with('Z'),
        "a fresh stamp, the same shape: {stamp:?}"
    );
}
