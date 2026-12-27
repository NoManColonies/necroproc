//! The wire's own pins: the screen geometry across its two generations
//! (the client's conversion retired at 129 — the clients seat bytes).

use serde_json::json;

use super::ScreenGeometry;

#[test]
fn shutdown_announcement_round_trips() {
    let event = super::LifecycleEvent::ShuttingDown { unpinned: 3 };
    let value = json!({"type":"shutting_down", "unpinned":3});
    assert_eq!(serde_json::to_value(&event).unwrap(), value);
    assert_eq!(
        serde_json::from_value::<super::LifecycleEvent>(value).unwrap(),
        event
    );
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

    // AN OLDER DAEMON: its lines are taken as the lines they are —
    // a row of `cols` columns costs the engine at least `8 × cols + 8`
    // bytes, so five thousand lines at eighty columns are the budget
    // that holds them (the arithmetic the client's conversion once
    // owned, 129.5: now the wire's alone).
    let older: ScreenGeometry =
        serde_json::from_value(json!({ "rows": 24, "cols": 80, "scrollback": 5000 }))
            .expect("an older daemon's geometry parses");
    assert_eq!(
        older.scrollback_capacity,
        5000 * (8 * 80 + 8),
        "the old count is taken as the count it is"
    );
    let older_zero: ScreenGeometry =
        serde_json::from_value(json!({ "rows": 24, "cols": 80, "scrollback": 0 }))
            .expect("an older daemon's zero parses");
    assert_eq!(older_zero.scrollback_capacity, 0);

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
