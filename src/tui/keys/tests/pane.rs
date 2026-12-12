//! The monitor pane's own keys: the arrows' one-row scroll walk
//! through the parser's history, the capital's live-tail snap, the
//! lowercase fetch left alone, and the catalog-less pane's
//! silence — the legs' synthesized clicks landing on these same
//! arms (the dispatch IS the table). Split beside the other
//! dispatch pins (the house tests-file pattern; the file law).

use super::*;

/// THE MONITOR'S KEYBOARD SCROLL: Up climbs into the pane's history
/// ONE row per press (the house's step — the wheel keeps its
/// three-row tick), Down walks back toward the present, and `G` —
/// the capital convention, lowercase `g` staying the category fetch
/// — snaps the live tail home in one step. The clamp is vt100's own
/// (the history's depth); a catalog-less pane moves nothing, and the
/// legs' synthesized clicks land on these same arms.
#[test]
fn the_arrows_scroll_the_pane_and_g_snaps_the_tail() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    // A pane with a history: thirty verses over the fixture's
    // 24-row screen — seven rows above the live window.
    monitor.attach_parser(&ProcessName::new("api"));
    {
        let parser = monitor.chosen_screen().expect("the pane exists");
        let mut guard = parser.lock();
        let verses: Vec<String> = (1..=30).map(|i| format!("verse {i}")).collect();
        guard.process(verses.join("\r\n").as_bytes());
    }
    let seat = |monitor: &Monitor| {
        monitor
            .chosen_screen()
            .expect("the pane exists")
            .lock()
            .screen()
            .scrollback()
    };
    let mut press = |code, state: &mut Session, monitor: &mut Monitor| -> Flow {
        handle_key(
            key(code),
            state,
            monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        )
    };

    assert_eq!(seat(&monitor), 0, "the pane opens at the tail");
    assert!(matches!(
        press(KeyCode::Up, &mut state, &mut monitor),
        Flow::Continue
    ));
    assert_eq!(seat(&monitor), 1, "Up climbs one row per press");
    assert!(matches!(
        press(KeyCode::Down, &mut state, &mut monitor),
        Flow::Continue
    ));
    assert_eq!(seat(&monitor), 0, "Down walks back toward the present");

    // The clamp is the history's depth — nine climbs walk it whole,
    // whatever the depth (the number is vt100's own row accounting).
    let depth = monitor
        .chosen_screen()
        .expect("the pane exists")
        .lock()
        .screen()
        .scrollback_len();
    assert!(depth > 0, "the verses spilled into the history");
    for _ in 0..9 {
        press(KeyCode::Up, &mut state, &mut monitor);
    }
    assert_eq!(
        seat(&monitor),
        depth,
        "the history's depth is the clamp — vt100's own"
    );

    // The capital snaps the live tail in one step.
    assert!(matches!(
        press(KeyCode::Char('G'), &mut state, &mut monitor),
        Flow::Continue
    ));
    assert_eq!(
        seat(&monitor),
        0,
        "the capital snaps the live tail in one step"
    );

    // Lowercase `g` stays the category fetch — the control flow, not
    // the pane.
    assert!(matches!(
        press(KeyCode::Char('g'), &mut state, &mut monitor),
        Flow::Control(_)
    ));
    assert_eq!(seat(&monitor), 0, "the fetch moved no seat");

    // THE CATALOG-LESS PANE: no parser behind the chosen — every key
    // answers Continue and moves nothing (the no-op the legs'
    // absence names).
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    assert!(monitor.chosen_screen().is_none(), "the bare fixture");
    let mut press = |code, state: &mut Session, monitor: &mut Monitor| {
        handle_key(
            key(code),
            state,
            monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        )
    };
    for code in [KeyCode::Up, KeyCode::Down, KeyCode::Char('G')] {
        assert!(
            matches!(press(code, &mut state, &mut monitor), Flow::Continue),
            "{code:?} no-ops without a pane"
        );
    }
}
