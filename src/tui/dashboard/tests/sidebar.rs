//! The sidebar's law tests: the column's rows (the `<no filter>`
//! head, the registry's `name · N` faces, the seat's caret), the
//! rule's own chrome-less face, the width's cap, the hit-test's
//! geometry, the filter's catalog view, and the seat/filter's
//! driver arithmetic — the model without a terminal.

use super::*;

use super::super::sidebar::SIDEBAR_CAP;
use super::super::sidebar::filtered_catalog;
use super::super::sidebar::render_sidebar_half;
use super::super::sidebar::sidebar_hints;
use super::super::sidebar::sidebar_hit;
use super::super::sidebar::sidebar_rows;
use super::super::sidebar::sidebar_width;

use crate::tui::search::Search;

use std::collections::BTreeSet;

use crate::entity::ProcessName;
use crate::wire::CategorySummary;

/// A category's face: the name and its members (the wire's own
/// truth — the count derives from the list).
fn category(name: &str, members: &[&str]) -> CategorySummary {
    CategorySummary {
        name: crate::entity::CategoryName::new(name),
        members: members
            .iter()
            .map(|member| ProcessName::new(*member))
            .collect(),
    }
}

/// The names a rows list speaks, one per row.
fn row_texts(rows: &[Line<'static>]) -> Vec<String> {
    rows.iter().map(|row| row.to_string()).collect()
}

/// THE COLUMN'S ROWS: `<no filter>` first, then the registry in its
/// resolved order, each row the item-50 face (`name · N`, the count
/// dim beside the name); the SEAT wears the table's single yellow
/// `>` (no tail — the chooser's own doc), the HOVER its cyan `>` and
/// `<` — hover winning the head — and every other row its blank head
/// cell: the text column never shifts. An empty registry is ONE row.
#[test]
fn the_column_speaks_the_registry_and_the_seat_wears_the_caret() {
    let catalog = [
        category("data", &["alpha", "beta"]),
        category("web", &["beta", "solo"]),
    ];
    let rows = sidebar_rows(2, None, &catalog);
    assert_eq!(
        row_texts(&rows),
        vec![
            String::from("  <no filter>"),
            String::from("  data · 2"),
            String::from("> web · 2"),
        ],
        "the seat rides the second registry row; the counts derive \
         from the members; no tail — the seat is the gutter's `>` \
         alone"
    );

    // THE MARKS' COLORS: the seat's head the selection's yellow, the
    // hover's head AND tail the cyan — hover winning when both land
    // on one row (the chooser law).
    let seat_head = &rows[2].spans[0];
    assert_eq!(seat_head.content, String::from("> "));
    assert_eq!(
        seat_head.style.fg,
        Some(super::super::super::theme::caret())
    );
    let hovered = sidebar_rows(2, Some(1), &catalog);
    let hover_head = &hovered[1].spans[0];
    let hover_tail = hovered[1].spans.last().expect("the hover's tail");
    assert_eq!(hover_head.content, String::from("> "));
    assert_eq!(
        hover_head.style.fg,
        Some(super::super::super::theme::working())
    );
    assert_eq!(hover_tail.content, String::from(" <"));
    assert_eq!(
        hover_tail.style.fg,
        Some(super::super::super::theme::working())
    );
    let both = sidebar_rows(2, Some(2), &catalog);
    assert_eq!(
        both[2].spans[0].style.fg,
        Some(super::super::super::theme::working()),
        "hover wins the head when both land on one row"
    );
    assert_eq!(row_texts(&both)[2], String::from("> web · 2 <"));

    // THE DEFAULT SEAT: nothing selected — `<no filter>` wears the
    // caret.
    let rows = sidebar_rows(0, None, &catalog);
    assert_eq!(row_texts(&rows)[0], String::from("> <no filter>"));

    // THE EMPTY REGISTRY: the lone `<no filter>` — the column's
    // presence is width's business alone.
    assert_eq!(
        row_texts(&sidebar_rows(0, None, &[])),
        vec![String::from("> <no filter>")],
        "an empty registry is one row"
    );

    // A SEAT PAST THE CATALOG (the keys can run between the render's
    // clamps): no caret anywhere, every row whole.
    let rows = sidebar_rows(9, None, &catalog);
    assert!(
        row_texts(&rows)
            .iter()
            .all(|row| !row.starts_with("> ") && !row.ends_with(" <")),
        "an out-of-range seat seats nothing: {rows:?}"
    );
}

/// THE WIDTH'S RESERVE: the widest row plus the tail's two cells —
/// every row may grow the hover's ` <`, so the column never shifts
/// on a hover or a seat — and the cap clamps a wide registry (the
/// rows truncate honestly). The lone `<no filter>` always fits: it
/// can never scroll.
#[test]
fn the_width_fits_the_widest_row_and_the_cap_clamps() {
    use super::super::sidebar::SIDEBAR_FLOOR;
    let catalog = [
        category("data", &["alpha", "beta"]),
        category("web", &["beta", "solo"]),
    ];
    let rows = sidebar_rows(2, None, &catalog);
    let widest = rows
        .iter()
        .map(|row| row.width())
        .max()
        .expect("rows exist");
    assert_eq!(
        sidebar_width(&rows) as usize,
        widest + 2,
        "the raw width reserves the hover tail's cells — stable \
         across seat and hover"
    );
    let hovered = sidebar_rows(0, Some(1), &catalog);
    assert_eq!(
        sidebar_width(&hovered),
        sidebar_width(&rows),
        "a hovered row grows its tail INTO the reserve: the width \
         does not move"
    );
    assert!(
        widest + 2 < SIDEBAR_FLOOR as usize,
        "this catalog's rows sit under the floor: the clamp is the \
         caller's"
    );

    let long = [category(
        "a-very-long-category-name-that-overruns-every-budget",
        &[],
    )];
    let wide = sidebar_rows(1, None, &long);
    assert!(
        sidebar_width(&wide) > SIDEBAR_CAP,
        "the cap's clamp is the caller's: the raw width overruns"
    );
    assert!(
        sidebar_width(&sidebar_rows(0, None, &[])) <= SIDEBAR_FLOOR.min(SIDEBAR_CAP),
        "the lone <no filter> fits the floor"
    );
}

/// THE HIT-TEST: the rule row and the float row are chrome, the
/// body's rows map through the scroll window, the below-last-row
/// glass clamps to the end (the table's own law), and off the column
/// is nothing.
#[test]
fn the_hit_test_maps_the_rows_and_the_chrome_is_chrome() {
    let area = Rect {
        x: 2,
        y: 4,
        width: 12,
        height: 5, // the rule + three body rows + the float
    };
    assert_eq!(sidebar_hit(area, 0, 3, 4), None, "the rule is chrome");
    assert_eq!(sidebar_hit(area, 0, 3, 5), Some(0), "the first body row");
    assert_eq!(sidebar_hit(area, 0, 3, 7), Some(2), "the last body row");
    assert_eq!(
        sidebar_hit(area, 0, 3, 8),
        None,
        "the float row is chrome — its cells answer its hint targets"
    );
    assert_eq!(sidebar_hit(area, 0, 3, 9), None, "past the rect is nothing");
    assert_eq!(
        sidebar_hit(area, 1, 5, 7),
        Some(3),
        "the scroll window rides the map"
    );

    // THE BELOW-LAST GLASS: a body taller than the catalog — the
    // glass rows clamp to the end, the float stays chrome, off the
    // rect is still nothing.
    let tall = Rect {
        height: 7, // the rule + five body rows + the float, three named
        ..area
    };
    assert_eq!(sidebar_hit(tall, 0, 3, 9), Some(2), "the glass clamps");
    assert_eq!(sidebar_hit(tall, 0, 3, 10), None, "the float is chrome");
    assert_eq!(sidebar_hit(tall, 0, 3, 11), None, "past the rect");
}

/// THE COLUMN'S OWN RULE: air, the word at the grammar's seat
/// (column 4), air — the chrome the shared grammar paints retired to
/// whitespace of the same width — and the voice kept: bold under the
/// focus, dim beside it.
#[test]
fn the_rule_is_the_word_at_its_seat_between_air() {
    use super::super::sidebar::sidebar_rule;

    let focused = sidebar_rule(true, false, 18);
    assert_eq!(
        focused.to_string(),
        "    categories    ",
        "air, the word, air — the line lands exactly on the width"
    );
    assert!(
        focused.spans[0].content == "    " && focused.spans[0].style.add_modifier.is_empty(),
        "the leading air is plain"
    );
    assert_eq!(focused.spans[1].content, String::from("categories"));
    assert!(
        focused.spans[1]
            .style
            .add_modifier
            .contains(ratatui::style::Modifier::BOLD),
        "the focused face speaks"
    );

    let unfocused = sidebar_rule(false, false, 18);
    assert_eq!(unfocused.to_string(), "    categories    ");
    assert!(
        unfocused.spans[1]
            .style
            .add_modifier
            .contains(ratatui::style::Modifier::DIM),
        "the dim face beside the focus"
    );

    let wide = sidebar_rule(true, false, 28);
    assert_eq!(
        wide.to_string(),
        "    categories              ",
        "the trailing air fills the width"
    );

    // THE HOVER VOICE: the pointer resting on the rule row speaks the
    // working cyan in the word's own style — over the dim, and CYAN
    // BOLD over the focus (the ladder top_rule speaks, the column's
    // face kept whole: air, the word, air).
    let hovered = sidebar_rule(false, true, 18);
    assert_eq!(hovered.to_string(), "    categories    ");
    assert_eq!(
        hovered.spans[1].style.fg,
        Some(crate::tui::theme::working()),
        "the hover speaks the working cyan"
    );
    let both = sidebar_rule(true, true, 18);
    assert_eq!(
        both.spans[1].style.fg,
        Some(crate::tui::theme::working()),
        "the hover wins the color over the focus"
    );
    assert!(
        both.spans[1]
            .style
            .add_modifier
            .contains(ratatui::style::Modifier::BOLD),
        "and keeps the focus's bold — cyan bold"
    );
}

/// THE FILTER'S CATALOG VIEW: the selected subset in catalog order;
/// `None` is the whole catalog (the unfiltered law bit-for-bit) —
/// and an idle search narrows nothing (the composition's neutral).
#[test]
fn the_filtered_catalog_is_the_selected_subset_in_order() {
    let mut alpha = summary("alpha", State::Alive);
    alpha.pinned = true;
    let beta = summary("beta", State::Alive);
    let solo = summary("solo", State::Alive);
    let world = [alpha, beta, solo];

    let members: BTreeSet<ProcessName> = ["beta", "solo"]
        .iter()
        .map(|name| ProcessName::new(*name))
        .collect();
    let idle = Search::new();
    let visible: Vec<String> = filtered_catalog(&world, Some(&members), &idle)
        .into_iter()
        .map(|row| row.name.to_string())
        .collect();
    assert_eq!(
        visible,
        vec![String::from("beta"), String::from("solo")],
        "the subset in catalog order"
    );
    assert_eq!(
        filtered_catalog(&world, None, &idle).len(),
        3,
        "no filter, no loss"
    );
    // THE SEARCH'S LEG: the query narrows WITHIN the seated subset —
    // the composition's own truth.
    let mut searching = Search::new();
    searching.set_query("so");
    let searched: Vec<String> = filtered_catalog(&world, Some(&members), &searching)
        .into_iter()
        .map(|row| row.name.to_string())
        .collect();
    assert_eq!(
        searched,
        vec![String::from("solo")],
        "search narrows within the seated subset"
    );
}

/// THE SEAT'S ARITHMETIC: the walk wraps over `<no filter>` included;
/// the filter follows the seat; the apply's refresh keeps a seat the
/// fresh registry holds (by NAME) and resets a vanished one.
#[test]
fn the_seat_wraps_the_filter_follows_and_the_refresh_respects_the_name() {
    let catalog = vec![
        category("data", &["alpha", "beta"]),
        category("web", &["beta", "solo"]),
    ];
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, catalog);

    assert_eq!(driver.filter_set(), None, "the default seat is <no filter>");

    driver.move_seat(1);
    let data: BTreeSet<ProcessName> = ["alpha", "beta"]
        .iter()
        .map(|name| ProcessName::new(*name))
        .collect();
    assert_eq!(
        driver.seated_category().map(|name| name.to_string()),
        Some(String::from("data"))
    );
    assert_eq!(
        driver.filter_set(),
        Some(data),
        "the filter follows the seat"
    );

    // THE WRAP: two more steps land back on `<no filter>`, one more
    // back on `data` — the ring turns over the column.
    driver.move_seat(1);
    driver.move_seat(1);
    assert_eq!(driver.filter_set(), None, "the ring returns to <no filter>");
    driver.move_seat(-1);
    assert_eq!(
        driver.seated_category().map(|name| name.to_string()),
        Some(String::from("web")),
        "the top wraps back to the last row"
    );

    // THE REFRESH: a fresh wire holding `web` keeps the seat; one
    // without it resets to `<no filter>`.
    driver.move_seat(1); // web -> <no filter>
    driver.move_seat(1); // <no filter> -> data
    driver.apply_categories(vec![category("data", &["alpha"])]);
    assert_eq!(
        driver.seated_category().map(|name| name.to_string()),
        Some(String::from("data")),
        "the seat keeps its row by name"
    );
    driver.apply_categories(vec![category("web", &["solo"])]);
    assert_eq!(
        driver.filter_set(),
        None,
        "a vanished seat resets to <no filter>"
    );
}

/// THE FLOAT'S GATE: the quick verbs' hint legs speak only where
/// they can work — focused over a REAL seat, no modal up. Over `<no
/// filter>` (the verbs cannot aim), unfocused, under a modal, or on
/// a seat past a shrunken catalog: the slot empties. The legs
/// themselves are uniform labels (the column aims by seat, not by a
/// row's pin bit), composing to the template's own face.
#[test]
fn the_float_speaks_the_verbs_only_where_they_can_work() {
    let legs = sidebar_hints(true, 1, 2, false);
    assert_eq!(
        legs.as_deref(),
        Some(&[("p", "pin"), ("P", "unpin")][..]),
        "focused over a real seat: the pair"
    );
    let face: String = crate::tui::hint::compose(&legs.expect("the pair"), None)
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(face, "p pin · P unpin", "the template's own face");

    assert_eq!(
        sidebar_hints(true, 0, 2, false),
        None,
        "over <no filter> the verbs cannot aim — the slot empties"
    );
    assert_eq!(
        sidebar_hints(false, 1, 2, false),
        None,
        "unfocused, the float advertises nothing"
    );
    assert_eq!(
        sidebar_hints(true, 1, 2, true),
        None,
        "a modal owns the keys — the slot hides whole"
    );
    assert_eq!(
        sidebar_hints(true, 3, 2, false),
        None,
        "a seat past a shrunken catalog is no seat"
    );
}

/// THE SEAT'S CHURN through the SHARED SETTLE LAW: a five-row body
/// over a twelve-row registry — the seat walking one row at a time
/// past the margin's seat drags the window one row at a time (the
/// keys drag the view — `move_seat`'s own settle — and the render
/// clamps only), the last row's park CLAMPED TO THE CEILING (the
/// flush park — the last row on the float's shoulder, no blank body
/// below the registry's end), and the walk home eating back to the
/// floor. The column's own render, no terminal.
#[test]
fn the_seat_churn_drags_the_window_and_parks_margin_high() {
    use ratatui::buffer::Buffer;

    let area = Rect {
        x: 0,
        y: 0,
        width: 20,
        height: 7, // the rule + five body rows + the float
    };
    let rows: Vec<Line<'static>> = (0..12)
        .map(|index| Line::raw(format!("row {index:02}")))
        .collect();
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::SidebarRule,
        None,
        false,
        &mut hits,
    );

    // THE KEY-TIME LAW, then the paint: the seat's settle runs
    // against the body's budget (the height minus the rule and the
    // float — `move_seat`'s own arithmetic), the render clamping
    // only after.
    let budget = (area.height - 2) as usize;
    let mut churn = |seat: usize, scroll: &mut usize| {
        crate::tui::driver::settle_view(scroll, budget, rows.len(), Some(seat));
        let mut buf = Buffer::empty(area);
        render_sidebar_half(&mut buf, area, true, false, &rows, seat, scroll, &mut sink);
        buf
    };

    // THE QUIET WALK: seats 0..=2 sit inside the margin's patience —
    // the window holds at the floor.
    let mut scroll = 0usize;
    for seat in 0..=2 {
        churn(seat, &mut scroll);
        assert_eq!(scroll, 0, "seat {seat} rides the floor window");
    }

    // THE DRAG: from the margin's seat on, one row of seat costs one
    // row of window — the seat parked two body rows above the float.
    for (step, seat) in (3..=6).enumerate() {
        churn(seat, &mut scroll);
        assert_eq!(scroll, step + 1, "seat {seat} drags the window");
        let buf = churn(seat, &mut scroll);
        let body_row = |index: u16| {
            (0..area.width)
                .map(|x| buf[(x, area.y + 1 + index)].symbol())
                .collect::<String>()
        };
        assert!(
            body_row(2).contains(&format!("row {seat:02}")),
            "the seat parks at body row 2: {:?}",
            body_row(2)
        );
    }

    // THE LAST ROW'S PARK — THE CEILING: the window clamps at
    // `len − budget` (7, not the old 9), the seat on the float's
    // shoulder at body row 4 and the registry's last rows filling
    // the body flush — no blank air below the end.
    churn(11, &mut scroll);
    assert_eq!(scroll, 7, "the last seat parks the window at the ceiling");
    let buf = churn(11, &mut scroll);
    let body_row = |index: u16| {
        (0..area.width)
            .map(|x| buf[(x, area.y + 1 + index)].symbol())
            .collect::<String>()
    };
    assert!(
        body_row(4).contains("row 11"),
        "the seat on the float's shoulder: {:?}",
        body_row(4)
    );
    assert!(
        body_row(3).contains("row 10"),
        "the row above the seat: {:?}",
        body_row(3)
    );
    assert!(
        body_row(0).trim().ends_with("row 07"),
        "the window's head at the ceiling"
    );

    // THE WALK HOME: the top drag eats the whole window back to the
    // floor (the 0 floor eating the margin's overflow).
    churn(0, &mut scroll);
    assert_eq!(scroll, 0, "the walk home parks at the floor");
}
