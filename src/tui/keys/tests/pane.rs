//! The monitor pane's own keys: the arrows' one-row scroll walk
//! through the parser's history, the capital's live-tail snap, the
//! lowercase fetch left alone, the vim j/k aliases riding the same
//! arms, the h/l gears riding the process cycle, and the
//! catalog-less pane's silence — the legs' synthesized clicks
//! landing on these same arms (the dispatch IS the table). Split
//! beside the other dispatch pins (the house tests-file pattern;
//! the file law).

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

    // THE VIM ALIASES ride the same arms: k climbs, j descends —
    // one row per press, the house's step.
    assert!(matches!(
        press(KeyCode::Char('k'), &mut state, &mut monitor),
        Flow::Continue
    ));
    assert_eq!(seat(&monitor), 1, "k climbs exactly as Up");
    assert!(matches!(
        press(KeyCode::Char('j'), &mut state, &mut monitor),
        Flow::Continue
    ));
    assert_eq!(seat(&monitor), 0, "j descends exactly as Down");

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
    for code in [
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Char('G'),
        KeyCode::Char('j'),
        KeyCode::Char('k'),
        KeyCode::Char('h'),
        KeyCode::Char('l'),
    ] {
        assert!(
            matches!(press(code, &mut state, &mut monitor), Flow::Continue),
            "{code:?} no-ops without a pane"
        );
    }
    assert_eq!(
        monitor.chosen.as_ref().map(|name| name.as_str()),
        Some("api"),
        "the h/l gears moved no aim either — the catalog is one"
    );
}

/// THE CYCLE'S VIM GEARS: `h` rides the reverse exactly as Left,
/// `l` the forward exactly as Right — the chosen process flipping
/// through the catalog, wrapping both ends (Left claims the last
/// from the head, Right wraps home from the tail). Silent aliases:
/// no leg names them (the absence pins hold that line).
#[test]
fn the_h_and_l_ride_the_cycles_gears() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    // The real window fans out one pane per configured process at
    // boot — the switch_to the cycle rides re-aims only under a
    // warm pane — so the fixture stands both parsers in.
    monitor.attach_parser(&ProcessName::new("api"));
    monitor.attach_parser(&ProcessName::new("web"));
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

    assert_eq!(
        monitor.chosen.as_ref().map(|name| name.as_str()),
        Some("api"),
        "the fixture seats api"
    );

    // The forward gear: l walks api → web, then wraps home.
    assert!(matches!(
        press(KeyCode::Char('l'), &mut state, &mut monitor),
        Flow::Continue
    ));
    assert_eq!(
        monitor.chosen.as_ref().map(|name| name.as_str()),
        Some("web"),
        "l rides the forward gear"
    );
    assert!(matches!(
        press(KeyCode::Char('l'), &mut state, &mut monitor),
        Flow::Continue
    ));
    assert_eq!(
        monitor.chosen.as_ref().map(|name| name.as_str()),
        Some("api"),
        "l wraps home at the tail"
    );

    // The reverse gear: h walks api → the last (web), wrapping the
    // head — then back to api.
    assert!(matches!(
        press(KeyCode::Char('h'), &mut state, &mut monitor),
        Flow::Continue
    ));
    assert_eq!(
        monitor.chosen.as_ref().map(|name| name.as_str()),
        Some("web"),
        "h wraps the head to the last"
    );
    assert!(matches!(
        press(KeyCode::Char('h'), &mut state, &mut monitor),
        Flow::Continue
    ));
    assert_eq!(
        monitor.chosen.as_ref().map(|name| name.as_str()),
        Some("api"),
        "h rides the reverse gear"
    );

    // The pane's seat is NOT the cycle: the gears left the parser
    // where it stood (the walk's own test owns the pane; here the
    // one-process catalog's no-op law holds for the vim gears too).
    let mut lone = Monitor::fixture(
        vec![summary("solo", State::Idle)],
        Some(ProcessName::new("solo")),
    );
    let mut state = Session::new(
        std::sync::Arc::new(parking_lot::Mutex::new(None)),
        Tab::Monitor,
    );
    let mut monitor_driver = MonitorDriver::new(tee_redraw(), &lone.summaries, 0);
    let mut press_lone = |code, state: &mut Session, monitor: &mut Monitor| -> Flow {
        handle_key(
            key(code),
            state,
            monitor,
            &mut monitor_driver,
            &mut dashboard_driver,
            &tee,
        )
    };
    for code in [KeyCode::Char('h'), KeyCode::Char('l')] {
        assert!(matches!(
            press_lone(code, &mut state, &mut lone),
            Flow::Continue
        ));
    }
    assert_eq!(
        lone.chosen.as_ref().map(|name| name.as_str()),
        Some("solo"),
        "a one-process catalog is a no-op for the vim gears"
    );
}
