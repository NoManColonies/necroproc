//! The pager slide's pins, through the real `draw`: the mid-flight
//! glass composes the band (the outgoing rule's far cap meets the
//! incoming rule's head at the camera) while the strip already names
//! the destination; the flight starts at rest (the outgoing page
//! whole) and lands whole (the incoming one, the floor recessed).

use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::super::DashboardDriver;
use super::super::Monitor;
use super::super::Session;
use super::super::Tab;
use super::super::draw;
use super::super::theme;
use crate::tui::pager::Pager;

/// THE SLIDE'S WORLD: a quiet monitor and a quiet dashboard — the
/// pager's golden renders need no daemon (the pages render live from
/// their persisted state; a quiet world speaks the chrome alone).
fn pager_world(active: Tab) -> (Monitor, DashboardDriver, Session) {
    let monitor = Monitor::fixture(vec![], None);
    let dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    let session = Session::new(std::sync::Arc::new(parking_lot::Mutex::new(None)), active);
    (monitor, dashboard, session)
}

/// THE MID-FLIGHT GLASS: halfway through the trip out, the camera
/// sits at the band's middle — the dashboard's rule ends on the LEFT
/// half (its far cap at the camera's edge), the monitor's rule begins
/// on the RIGHT half (its head just past it), no gap between them —
/// and the chrome above stays anchored while the strip already names
/// the DESTINATION (the session's truth from the arm's instant).
#[test]
fn the_mid_flight_glass_names_the_destination_and_composes_the_band() {
    let (mut monitor, mut dashboard, mut session) = pager_world(Tab::Monitor);
    session.pager = Some(Pager::arm(
        Tab::Dashboard,
        Tab::Monitor,
        tokio::time::Instant::now() - std::time::Duration::from_millis(120),
    ));

    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");
    let buffer = terminal.backend().buffer();
    let glyph = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();

    // THE CAMERA AT THE MIDDLE: the dashboard's far cap rides the
    // left half's last column; the monitor's head opens the right
    // half's first three (the band tiled — no gap, no overlap).
    assert_eq!(
        glyph(19, 2),
        "─",
        "the dashboard's rule ends left of the camera"
    );
    assert_eq!(glyph(20, 2), "─", "the monitor's rule opens right of it");
    assert_eq!(glyph(21, 2), "═");
    assert_eq!(glyph(22, 2), "═");
    // The dashboard's body fills the left half (its rule's middle
    // ride the band's first column).
    assert_eq!(
        glyph(0, 2),
        "═",
        "the dashboard's rule body rides the left edge"
    );

    // THE STRIP NAMES THE DESTINATION: `[2] monitor` bold mid-flight
    // (the labels open past the logo's block at column 12).
    let label = &buffer[(28, 0)];
    assert_eq!(label.symbol(), "[", "the monitor's label leads at 28");
    assert!(
        label
            .style()
            .add_modifier
            .contains(ratatui::style::Modifier::BOLD),
        "the destination's label carries the bold mid-flight"
    );
}

/// THE FLIGHT'S ENTRIES: armed at rest the glass is the outgoing page
/// whole (the incoming one exactly one band offscreen — nothing of it
/// shows); past its duration the ARRIVAL — the incoming page whole at
/// the band's left edge, the outgoing one gone, the pane's floor
/// recessed beneath it.
#[test]
fn the_flight_starts_at_rest_and_lands_whole() {
    let (mut monitor, mut dashboard, mut session) = pager_world(Tab::Monitor);

    // THE ENTRY EDGE: the flight just armed — the dashboard whole.
    session.pager = Some(Pager::arm(
        Tab::Dashboard,
        Tab::Monitor,
        tokio::time::Instant::now(),
    ));
    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");
    let buffer = terminal.backend().buffer();
    let glyph = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    assert_eq!(glyph(0, 2), "─", "the dashboard's rule leads the band");
    assert_eq!(
        glyph(4, 2),
        "t",
        "the tree's title at its seat — the page whole"
    );
    assert_eq!(
        glyph(39, 2),
        "─",
        "the dashboard's rule reaches the far cap"
    );
    assert!(
        !String::from_iter((0..40).map(|x| glyph(x, 2))).contains("─══ ═"),
        "no second rule anywhere — the monitor is offscreen"
    );

    // THE ARRIVAL: the flight long past its duration — the monitor
    // whole at the band's edge, the tree title gone, the pane's
    // floor recessed.
    let (mut monitor, mut dashboard, mut session) = pager_world(Tab::Monitor);
    session.pager = Some(Pager::arm(
        Tab::Dashboard,
        Tab::Monitor,
        tokio::time::Instant::now() - std::time::Duration::from_millis(300),
    ));
    let backend = TestBackend::new(40, 12);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");
    let buffer = terminal.backend().buffer();
    let glyph = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    assert_eq!(glyph(0, 2), "─", "the monitor's rule leads the band");
    assert_eq!(glyph(1, 2), "═");
    assert_eq!(glyph(2, 2), "═");
    let row: String = (0..40).map(|x| glyph(x, 2)).collect();
    assert!(
        !row.contains(" tree "),
        "the tree's title is gone — the dashboard slid out"
    );
    assert_eq!(
        buffer[(0, 3)].bg,
        theme::panel(),
        "the pane's floor recesses"
    );
}
