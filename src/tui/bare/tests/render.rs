//! The bare bodies' renders, without a terminal: the rule-free
//! body over the full rect (the tree's centered block, the
//! tabular's catalog under its header).

use super::*;

#[test]
fn floating_thumbs_use_the_bare_rows_and_leave_header_and_footer_alone() {
    use crossterm::event::MouseButton::Left;
    use crossterm::event::MouseEvent;
    use crossterm::event::MouseEventKind::Down;
    use crossterm::event::MouseEventKind::Drag;
    use crossterm::event::MouseEventKind::Moved;

    for kind in [BareKind::Tree, BareKind::Table] {
        let (mut monitor, mut state, mut driver, mut dashboard) = world();
        monitor.summaries = (0..32)
            .map(|i| summary(&format!("p{i}"), State::Alive))
            .collect();
        dashboard.table_bare = kind == BareKind::Table;
        let mut terminal = Terminal::new(TestBackend::new(80, 10)).unwrap();
        let first = u16::from(dashboard.table_bare);
        let mut event = |action, row| {
            crate::tui::mouse::handle_mouse(
                MouseEvent {
                    kind: action,
                    column: 79,
                    row,
                    modifiers: KeyModifiers::NONE,
                },
                &mut state,
                &mut monitor,
                &mut driver,
                &mut dashboard,
            );
            draw_bare(
                &mut terminal,
                &mut monitor,
                &mut dashboard,
                &mut state,
                kind,
            )
            .unwrap();
            terminal.backend().buffer().clone()
        };
        event(Moved, 9);
        let start = event(Moved, first);
        assert_eq!(start[(79, first)].symbol(), "┃");
        if first == 1 {
            assert_ne!(start[(79, 0)].symbol(), "┃");
        }
        event(Down(Left), first);
        let end = event(Drag(Left), 9);
        assert_eq!(end[(79, 8)].symbol(), "┃");
        assert_ne!(end[(79, 9)].symbol(), "┃");
    }
}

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
            let area = frame.area();
            super::dashboard::render_tree_body(
                frame.buffer_mut(),
                area,
                &rows,
                &[],
                &mut scroll,
                None,
                &mut super::dashboard::leaver::Leavers::new(),
                &crate::tui::dashboard::ripple::Ripples::new(),
                std::time::Instant::now(),
            );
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
    let mut dashboard = DashboardDriver::new(
        Box::pin(tokio_stream::pending()),
        &monitor.summaries,
        0,
        Vec::new(),
    );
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
        row_text(0).contains("name") && row_text(0).trim_end().ends_with("memory"),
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

/// THE BARE FACE INHERITS THE LADDER: the tabular's columns decode
/// through the ONE fn the dashboard's half speaks — a catalog whose
/// widest name outgrows the floor lifts the name column (the preset
/// header pushed right, the long name shown whole), a catalog within
/// the floors keeps the old shape. Render-path proof via TestBackend
/// over [`super::super::bare_table_body`]'s draw.
#[test]
fn the_tabular_lifts_the_name_to_its_catalog() {
    let cell_of = |line: &str, word: &str| -> u16 {
        line.find(word)
            .map(|byte| line[..byte].chars().count() as u16)
            .expect("the word rides the line")
    };
    let draw = |long: bool| -> Vec<String> {
        let mut summaries: Vec<ProcessSummary> = (0..4)
            .map(|index| {
                let name = format!("proc-{index}");
                summary(&name, State::Alive)
            })
            .collect();
        if long {
            summaries[0] = summary("the-longest-named-process", State::Alive);
        }
        let mut monitor = Monitor::fixture(summaries, None);
        let mut dashboard = DashboardDriver::new(
            Box::pin(tokio_stream::pending()),
            &monitor.summaries,
            0,
            Vec::new(),
        );
        dashboard.table_bare = true;
        let seat: SeatToken = Arc::new(parking_lot::Mutex::new(None));
        let mut state = Session::new(seat, Tab::Dashboard);
        let mut terminal = Terminal::new(TestBackend::new(110, 10)).expect("the test terminal");
        draw_bare(
            &mut terminal,
            &mut monitor,
            &mut dashboard,
            &mut state,
            BareKind::Table,
        )
        .expect("the draw");
        (0..10u16)
            .map(|y| {
                (0..110u16)
                    .map(|x| terminal.backend().buffer()[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect()
    };

    // THE SHORT CATALOG: the facts sit within the floors — the old
    // shape (two air, name 17), the preset header at the decode's x.
    let short = draw(false);
    assert!(short[0].trim_end().ends_with("disk"));
    let (air, widths) = crate::tui::dashboard::columns(110, 6, 1);
    let expected = 1
        + air
        + 1
        + air
        + match &widths[2] {
            ratatui::layout::Constraint::Length(cells) => *cells,
            _ => panic!("every fact a plain Length"),
        }
        + air;
    assert_eq!(
        cell_of(&short[0], "preset"),
        expected,
        "the short catalog: {:?}",
        short[0]
    );

    // THE LONG CATALOG: the widest name lifts the column — one air,
    // the name 28, the preset header pushed right, the long name
    // shown WHOLE (the honesty law holds it never was the ladder's
    // job to truncate).
    let long = draw(true);
    let (air_long, widths_long) = crate::tui::dashboard::columns(110, 25, 1);
    let expected_long = 1
        + air_long
        + 1
        + air_long
        + match &widths_long[2] {
            ratatui::layout::Constraint::Length(cells) => *cells,
            _ => panic!("every fact a plain Length"),
        }
        + air_long;
    assert_ne!(
        expected_long, expected,
        "the catalog's facts move the columns"
    );
    assert_eq!(
        cell_of(&long[0], "preset"),
        expected_long,
        "the long catalog: {:?}",
        long[0]
    );
    assert!(
        long[1].contains("the-longest-named-process"),
        "the lifted column holds the name whole: {:?}",
        long[1]
    );
}
