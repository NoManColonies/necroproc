//! The bare bodies' renders, without a terminal: the rule-free
//! body over the full rect (the tree's centered block, the
//! tabular's catalog under its header).

use super::*;

/// THE BODY RENDER IS RULE-FREE OVER A FULL RECT: the split render
/// draws the centered block alone — no title rule, no needle, no
/// focus face — the centering law over whatever area it gets, and
/// the clamp settling at the render.
#[test]
fn the_body_render_is_rule_free_over_a_full_rect() {
    let rows = vec![Line::from("alpha"), Line::from("beta"), Line::from("gamma")];
    let mut scroll = 500usize; // a stale offset the clamp must settle
    let backend = TestBackend::new(40, 10);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            super::dashboard::render_tree_body(frame, frame.area(), &rows, &mut scroll);
        })
        .expect("the draw");
    assert_eq!(scroll, 0, "the clamp settles against the real content");

    // NO RULE ANYWHERE: not one `─` on the glass — the body render
    // spends nothing on chrome.
    let buffer = terminal.backend().buffer();
    for y in 0..10u16 {
        for x in 0..40u16 {
            assert_ne!(buffer[(x, y)].symbol(), "─", "no rule at {x},{y}");
        }
    }
    // THE CENTERING: three rows into ten — half the slack, floored,
    // opens the view; the block floats mid-glass, its pad measured
    // against the widest row (5 cells → pad 17).
    let cell = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    let row_text = |y: u16| (0..40u16).map(|x| cell(x, y)).collect::<String>();
    assert!(row_text(0).trim().is_empty(), "the air above the block");
    assert!(row_text(2).trim().is_empty(), "the air's last row");
    assert_eq!(
        row_text(3).trim(),
        "alpha",
        "the block's first row, centered"
    );
    assert_eq!(row_text(5).trim(), "gamma", "the block's last row");
    assert!(row_text(6).trim().is_empty(), "the air below the block");
}

/// THE TABULAR BODY RENDERS THE CATALOG OVER THE WHOLE RECT: the
/// header at the very top (no rule above it), the rows striped over
/// the full width (the tail mark hugging the rect's last cell — the
/// columns computed over the whole body), the stats frame joined by
/// name (`1.5%` where a row lives, `—` where none does), the stale
/// scroll clamped, and the cursor's yellow gutter leading its row.
#[test]
fn the_tabular_body_renders_the_catalog_over_the_whole_rect() {
    let mut monitor = Monitor::fixture(
        vec![summary("api", State::Alive), summary("web", State::Alive)],
        None,
    );
    let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &monitor.summaries);
    dashboard.table_bare = true;
    dashboard.table_selected = Some(0);
    dashboard.hover = Some(1);
    dashboard.table_scroll = 99; // a stale offset the clamp must settle
    // THE TELEMETRY: one live row — the join speaks `1.5%` for api
    // and `—` for the name the frame does not carry.
    dashboard.latest = crate::wire::StatsFrame {
        sampled_at_ms: 12,
        processes: vec![crate::wire::ProcessStats {
            name: ProcessName::new("api"),
            pid: 42,
            cpu_percent: 1.5,
            memory_bytes: 1024,
            disk_read_bytes: 0,
            disk_written_bytes: 0,
        }],
        ..crate::wire::StatsFrame::default()
    };
    let backend = TestBackend::new(80, 10);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    let seat: SeatToken = Arc::new(parking_lot::Mutex::new(None));
    let mut state = Session::new(seat, Tab::Dashboard);
    draw_bare(
        &mut terminal,
        &mut monitor,
        &mut dashboard,
        &mut state,
        BareKind::Table,
    )
    .expect("the draw");

    assert_eq!(
        dashboard.table_scroll, 0,
        "the clamp settles against the catalog"
    );
    let buffer = terminal.backend().buffer();
    let cell = |x: u16, y: u16| buffer[(x, y)].symbol().to_string();
    let row_text = |y: u16| (0..80u16).map(|x| cell(x, y)).collect::<String>();

    // THE HEADER at the very top — the columns' own words, no rule
    // above it, no `═` chrome anywhere in the body.
    assert!(
        row_text(0).contains("name") && row_text(0).contains("disk"),
        "the header leads the body: {:?}",
        row_text(0)
    );
    for y in 0..9u16 {
        for x in 0..80u16 {
            assert_ne!(buffer[(x, y)].symbol(), "═", "no fill chrome at {x},{y}");
        }
    }
    // THE JOIN: api's row carries the frame's cpu; web's row (no
    // frame row) speaks the honest dash.
    let api = row_text(1);
    assert!(
        api.contains("api") && api.contains("1.5%"),
        "the live join: {api:?}"
    );
    let web = row_text(2);
    assert!(
        web.contains("web") && web.contains("—"),
        "the absent row: {web:?}"
    );
    // THE MARKS: the cursor's yellow gutter leads its row; the
    // hover's tail hugs the rect's LAST cell — the columns computed
    // over the whole body, edge to edge.
    assert_eq!(cell(0, 1), ">", "the cursor's gutter leads its row");
    assert_eq!(cell(79, 2), "<", "the hover's tail hugs the far edge");
}
