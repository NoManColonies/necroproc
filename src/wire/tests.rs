//! The wire's own pins: the screen geometry across its two generations.

use serde_json::json;

use super::ScreenGeometry;
use super::scrollback_lines;

/// THE CLIENT'S CONVERSION (127.2, ruled — the wire carries bytes, a
/// client that still counts lines converts): the arithmetic speaks
/// the width, rounds UP to the next thousand, never falls below the
/// old default of a thousand lines for a non-zero budget, and takes
/// the engine's two-page floor into account for a tiny one.
#[test]
fn the_client_conversion_speaks_the_width_and_never_falls_below_a_thousand() {
    let mib = 1024 * 1024u64;
    let two = 2 * mib;
    assert_eq!(scrollback_lines(two, 80), 4_000, "the ledger's own example");
    assert_eq!(
        scrollback_lines(two, 400),
        1_000,
        "a wall holds about a thousand"
    );
    assert_eq!(scrollback_lines(two, 200), 2_000);
    assert_eq!(scrollback_lines(two, 10), 24_000, "a sliver holds the most");
    assert_eq!(scrollback_lines(0, 80), 0, "zero is zero on either side");
    assert_eq!(
        scrollback_lines(1000, 80),
        scrollback_lines(800 * 1024, 80),
        "a budget under the engine's two-page floor reads as the floor"
    );
    assert_eq!(scrollback_lines(1000, 400), 1_000);
    // Monotone in the budget: more bytes never mean fewer lines.
    let mut previous = 0;
    for budget in [1u64, 1000, 800 * 1024, mib, two, 4 * mib, 1024 * mib] {
        let lines = scrollback_lines(budget, 120);
        assert!(lines >= previous, "{budget} bytes: {lines} < {previous}");
        previous = lines;
    }
}

/// THE WIRE'S TWO GENERATIONS, READ AT ONCE: this daemon speaks the
/// capacity in bytes and nothing else; a daemon from before 127.2
/// spoke `scrollback` in LINES and is read as the lines it is (126's
/// direction — in the client, for older daemons); the capacity wins
/// when both are spoken; neither is a skewed frame.
#[test]
fn the_geometry_speaks_the_capacity_and_reads_both_generations() {
    let mine = ScreenGeometry {
        rows: 24,
        cols: 80,
        scrollback_capacity: 2 * 1024 * 1024,
    };
    assert_eq!(
        serde_json::to_value(&mine).expect("serializes"),
        json!({ "rows": 24, "cols": 80, "scrollback_capacity": 2_097_152 }),
        "no line count rides the wire"
    );
    let read: ScreenGeometry = serde_json::from_value(json!({
        "rows": 24, "cols": 80, "scrollback_capacity": 2_097_152
    }))
    .expect("this daemon's voice parses");
    assert_eq!(read, mine);

    // AN OLDER DAEMON: its thousand lines are at least a thousand.
    let older: ScreenGeometry =
        serde_json::from_value(json!({ "rows": 24, "cols": 80, "scrollback": 5000 }))
            .expect("an older daemon's geometry parses");
    assert!(
        older.scrollback_lines() >= 5000,
        "the old count is taken as the count it is: {}",
        older.scrollback_lines()
    );
    let older_zero: ScreenGeometry =
        serde_json::from_value(json!({ "rows": 24, "cols": 80, "scrollback": 0 }))
            .expect("an older daemon's zero parses");
    assert_eq!(older_zero.scrollback_lines(), 0);

    // BOTH: the capacity is read when it is spoken.
    let both: ScreenGeometry = serde_json::from_value(json!({
        "rows": 24, "cols": 80, "scrollback": 9999, "scrollback_capacity": 2_097_152
    }))
    .expect("both keys parse");
    assert_eq!(both.scrollback_capacity, 2_097_152);

    // NEITHER: a skewed frame is refused, not defaulted.
    assert!(
        serde_json::from_value::<ScreenGeometry>(json!({ "rows": 24, "cols": 80 })).is_err(),
        "a geometry without any scrollback fact is not a geometry"
    );
}
