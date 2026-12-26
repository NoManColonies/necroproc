//! The leaver's tests: the step and the flight (the length IS the
//! clock), the staircase (one cell a step from the right, the clock
//! the clock's), the indent never erased, the close (never an empty
//! row), the hold (the modelled scene, cell for cell), the sight
//! (the silent seed, the switch silent, the real leave under a
//! seat, the off-glass silence, the shared owner's first line), the
//! beat (the boundary answers, the disarm), and the interrupted
//! ghost spent on return — the whole model without a terminal.

use std::time::Duration;
use std::time::Instant;

use ratatui::buffer::Buffer;
use ratatui::buffer::Cell;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Widget;
use tachyonfx::Duration as FxDuration;

use crate::cli::glyphs::Glyphs;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::tui::dashboard::leaver::BACKSPACE_STEP;
use crate::tui::dashboard::leaver::Leavers;
use crate::tui::dashboard::leaver::backspace;
use crate::tui::dashboard::ripple::Ripples;
use crate::tui::theme;

use super::super::tree::tree_rows_named;
use super::DashboardDriver;
use super::Membership;
use super::render_tree_body;
use super::summary;

/// THE WORLD'S TWO LIVERS: api and monk, pids on — the sketches'
/// own rows (21 and 22 cells).
fn the_pair() -> (crate::wire::ProcessSummary, crate::wire::ProcessSummary) {
    let mut api = summary("api", State::Alive);
    api.pid = Some(1);
    let mut monk = summary("monk", State::Alive);
    monk.pid = Some(2);
    (api, monk)
}

/// The named rows of a world — the walk's own face, lines beside
/// their owners, the rigs' one input.
fn named(world: &[crate::wire::ProcessSummary]) -> (Vec<Line<'static>>, Vec<Option<ProcessName>>) {
    tree_rows_named(
        world,
        &[],
        None,
        &Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    )
    .into_iter()
    // Model the body below its fixed processes heading.
    .skip(1)
    .unzip()
}

/// One paint of the modelled body — the honest flow the render
/// speaks: sight, hold, strip feeds, in one call. A fresh ripple
/// pile rides in (no ripple in flight — the wash silent).
fn paint(
    buf: &mut Buffer,
    area: Rect,
    rows: &[Line<'static>],
    owners: &[Option<ProcessName>],
    scroll: &mut usize,
    leavers: &mut Leavers,
    now: Instant,
) {
    render_tree_body(
        buf,
        area,
        rows,
        owners,
        scroll,
        None,
        leavers,
        &Ripples::new(),
        now,
    );
}

/// A heading and seventeen survivors above a pinned root and seven
/// dependencies. Only the first five departing rows fit the shutdown
/// page. Each expires one step before its successor.
#[test]
fn the_shutdown_tree_recenters_while_the_bottom_ghost_flies() {
    let area = Rect::new(0, 1, 80, 23);
    let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
    let mut leavers = Leavers::new();
    let mut scroll = 0;
    let now = Instant::now();
    let mut rows = vec![Line::from("processes")];
    let mut owners = vec![None];
    for i in 1..26 {
        let name = format!("p{i:02}");
        let text = if i < 18 {
            name.clone()
        } else {
            format!("{name}{}", "x".repeat(i))
        };
        rows.push(Line::from(text));
        owners.push(Some(ProcessName::new(name)));
    }
    paint(
        &mut buf,
        area,
        &rows,
        &owners,
        &mut scroll,
        &mut leavers,
        now,
    );
    for step in 0..=25 {
        buf.reset();
        let tick = now + Duration::from_millis(step * BACKSPACE_STEP);
        paint(
            &mut buf,
            area,
            &rows[..18],
            &owners[..18],
            &mut scroll,
            &mut leavers,
            tick,
        );
        let spent = (step as usize).saturating_sub(20);
        let air = spent / 2;
        assert_eq!(leavers.flying().len(), 5 - spent);
        for (i, ghost) in leavers.flying().iter().enumerate() {
            assert_eq!(ghost.slot, 18 + i);
            assert_eq!(ghost.line, rows[18 + spent + i]);
        }
        for (i, line) in rows[..18].iter().chain(&rows[18 + spent..23]).enumerate() {
            let text = line.to_string();
            let erased = if i < 18 { 0 } else { step as usize };
            let y = area.y + (air + i) as u16;
            assert_eq!(
                row_text(&buf, y, 0, 80).trim(),
                &text[..text.len() - erased],
                "step {step}, row {y}"
            );
        }
    }
    assert!(leavers.flying().is_empty());
}

#[test]
fn a_scrolled_out_ghost_waits_for_its_next_visible_feed() {
    let area = Rect::new(0, 0, 8, 2);
    let mut buf = Buffer::empty(area);
    let mut leavers = Leavers::new();
    let now = Instant::now();
    let mut scroll = 0;
    let rows = ["gone", "stay", "here"].map(Line::from);
    let owners = ["gone", "stay", "here"].map(|name| Some(ProcessName::new(name)));
    paint(
        &mut buf,
        area,
        &rows,
        &owners,
        &mut scroll,
        &mut leavers,
        now,
    );
    for (offset, steps) in [(0, 0), (1, 1), (0, 2)] {
        scroll = offset;
        buf.reset();
        let tick = now + Duration::from_millis(steps * BACKSPACE_STEP);
        paint(
            &mut buf,
            area,
            &rows[1..],
            &owners[1..],
            &mut scroll,
            &mut leavers,
            tick,
        );
        assert_eq!(
            leavers.flying()[0].last,
            if offset == 1 { now } else { tick }
        );
        if offset == 1 {
            assert_eq!(row_text(&buf, 0, 2, 4), "stay");
            assert_eq!(row_text(&buf, 1, 2, 4), "here");
        }
    }
    assert_eq!(row_text(&buf, 0, 2, 4), "go  ");
}

#[test]
fn a_backspace_past_the_buffer_leaves_it_untouched() {
    let mut buf = Buffer::with_lines(["safe"]);
    let before = buf.clone();
    backspace(4).process(FxDuration::from_millis(5), &mut buf, Rect::new(0, 1, 4, 1));
    assert_eq!(buf, before);
}

/// A line's cells read off the buffer — the pins' read of one row.
fn row_text(buf: &Buffer, y: u16, from: u16, len: usize) -> String {
    (0..len)
        .map(|i| buf[(from + i as u16, y)].symbol())
        .collect()
}

/// A summary's row face — the text the walk speaks for it.
fn face_of(of: &crate::wire::ProcessSummary) -> String {
    crate::tui::progress::summary_row(of, 0, &Glyphs::ASCII, 0, false).to_string()
}

/// THE BACKSPACE'S STEP IS FIVE MILLISECONDS AND THE FLIGHT IS THE
/// ROW: the constant the user's interval, and the length the text's
/// own — a 21-cell row takes 105ms, a 40-cell row 200ms — read off
/// the ghosts the sight births.
#[test]
fn the_backspace_step_is_five_milliseconds_and_the_flight_is_the_row() {
    assert_eq!(BACKSPACE_STEP, 5, "the user's interval");
    let t0 = Instant::now();
    let mut leavers = Leavers::new();
    let rows = vec![Line::from("x".repeat(21))];
    let owners = vec![Some(ProcessName::new("api"))];
    leavers.sight(&rows, &owners, None, t0, &|_| true);
    leavers.hold(&rows, &owners);
    let empty: Vec<Line<'static>> = Vec::new();
    let nobody: Vec<Option<ProcessName>> = Vec::new();
    leavers.sight(&empty, &nobody, None, t0, &|_| true);
    leavers.hold(&empty, &nobody);
    let ghost = leavers.flying().last().expect("the ghost flies");
    assert_eq!(ghost.slot, 0, "the row's own slot held");
    assert_eq!(ghost.line.width() - ghost.lead as usize, 21, "21 cells");
    assert_eq!(
        (ghost.line.width() - ghost.lead as usize) as u64 * BACKSPACE_STEP,
        105,
        "a 21-cell row takes 105ms"
    );

    // A 40-CELL ROW TAKES 200MS — the length the row's own.
    let mut leavers = Leavers::new();
    let rows = vec![Line::from("x".repeat(40))];
    leavers.sight(&rows, &owners, None, t0, &|_| true);
    leavers.hold(&rows, &owners);
    leavers.sight(&empty, &nobody, None, t0, &|_| true);
    leavers.hold(&empty, &nobody);
    let ghost = leavers.flying().last().expect("the ghost flies");
    assert_eq!(
        (ghost.line.width() - ghost.lead as usize) as u64 * BACKSPACE_STEP,
        200,
        "a 40-cell row takes 200ms"
    );
}

/// ONE CELL FALLS EACH STEP FROM THE RIGHT: api's real row (21
/// cells — `@ api · alive · pid 1`) over `Rect(29, 0, 21, 1)`, one
/// 5ms feed a frame — frame 1 blanks column 49, frame 5 columns
/// 45–49, frame 20 columns 30–49; the survivors read the text's
/// prefix with their styles, every blank the air.
#[test]
fn one_cell_falls_each_step_from_the_right() {
    let (api, _) = the_pair();
    let row = crate::tui::progress::summary_row(&api, 0, &Glyphs::ASCII, 0, false);
    assert_eq!(row.width(), 21, "the sketch's own row");
    let area = Rect::new(29, 0, 21, 1);
    let mut buf = Buffer::empty(Rect::new(0, 0, 60, 1));
    Paragraph::new(row.clone()).render(area, &mut buf);
    let mut fresh = Buffer::empty(Rect::new(0, 0, 60, 1));
    Paragraph::new(row).render(area, &mut fresh);
    let mut air = Cell::default();
    air.set_bg(theme::page());

    // FRAME 1: the last cell falls.
    let mut effect = backspace(21);
    effect.process(FxDuration::from_millis(5), &mut buf, area);
    assert_eq!(buf[(49, 0)], air, "column 49 the air");
    for x in 29..49 {
        assert_eq!(buf[(x, 0)], fresh[(x, 0)], "the prefix stands at {x}");
    }

    // FRAME 5: columns 45–49.
    for _ in 1..5 {
        effect.process(FxDuration::from_millis(5), &mut buf, area);
    }
    for x in 45..=49 {
        assert_eq!(buf[(x, 0)], air, "column {x} the air");
    }
    for x in 29..45 {
        assert_eq!(buf[(x, 0)], fresh[(x, 0)], "the prefix stands at {x}");
    }

    // FRAME 20: columns 30–49 — the glyph alone survives.
    for _ in 5..20 {
        effect.process(FxDuration::from_millis(5), &mut buf, area);
    }
    for x in 30..=49 {
        assert_eq!(buf[(x, 0)], air, "column {x} the air");
    }
    assert_eq!(buf[(29, 0)], fresh[(29, 0)], "the glyph stands");
}

/// THE LAST BACKSPACE REMOVES THE ROW: `done()` at 105ms — and a
/// feed short of it not done — the sight prunes the spent, the held
/// list is the new rows alone, `next_wake` `None`; the frame before
/// still held one cell.
#[test]
fn the_last_backspace_removes_the_row() {
    // done() AT 105MS — twenty feeds not done, twenty-one done.
    let mut probe = Buffer::empty(Rect::new(0, 0, 21, 1));
    let strip = Rect::new(0, 0, 21, 1);
    let mut effect = backspace(21);
    for _ in 0..20 {
        effect.process(FxDuration::from_millis(5), &mut probe, strip);
    }
    assert!(!effect.done(), "one cell still standing");
    effect.process(FxDuration::from_millis(5), &mut probe, strip);
    assert!(effect.done(), "spent at the flight's end");

    // THE SIGHT PRUNES IT: the world api and monk, API leaves — the
    // flight paints to one cell, the next paint shuts the line.
    let (api, monk) = the_pair();
    let (rows, owners) = named(&[api.clone(), monk.clone()]);
    let (rows2, owners2) = named(std::slice::from_ref(&monk));
    let mut leavers = Leavers::new();
    let mut scroll = 0usize;
    let area = Rect::new(0, 0, 80, 10);
    let t0 = Instant::now();
    let mut before = Buffer::empty(area);
    paint(
        &mut before,
        area,
        &rows,
        &owners,
        &mut scroll,
        &mut leavers,
        t0,
    );
    // THE LEAVE: the birth frame — the ghost whole, nothing erased.
    let mut birth = Buffer::empty(area);
    paint(
        &mut birth,
        area,
        &rows2,
        &owners2,
        &mut scroll,
        &mut leavers,
        t0,
    );
    let mut one_left = Buffer::empty(area);
    paint(
        &mut one_left,
        area,
        &rows2,
        &owners2,
        &mut scroll,
        &mut leavers,
        t0 + Duration::from_millis(100),
    );
    assert_eq!(
        leavers.next_wake(t0 + Duration::from_millis(100)),
        Some(t0 + Duration::from_millis(105)),
        "the last cell's boundary owed"
    );
    // THE FRAME BEFORE: the ghost's row — slot 0, air 4 → row 4 —
    // holds ONE cell; monk's fresh line sits below at row 5.
    assert_eq!(one_left[(29, 4)].symbol(), "\u{25cf}", "the glyph stands");
    for x in 30..=49 {
        assert_eq!(one_left[(x, 4)].bg, theme::page(), "the tail erased at {x}");
    }
    assert_eq!(row_text(&one_left, 5, 29, 22), face_of(&monk), "monk below");

    // THE CLOSE: the paint at 105 finds the ghost spent — monk's
    // fresh line moves up into the held slot, the ghost's line
    // nowhere, the row never shown empty.
    let mut closed = Buffer::empty(area);
    paint(
        &mut closed,
        area,
        &rows2,
        &owners2,
        &mut scroll,
        &mut leavers,
        t0 + Duration::from_millis(105),
    );
    assert_eq!(
        row_text(&closed, 4, 29, 22),
        face_of(&monk),
        "monk moved up"
    );
    assert_eq!(
        row_text(&closed, 5, 29, 22),
        " ".repeat(22),
        "the ghost's line shut"
    );
    assert_eq!(
        leavers.next_wake(t0 + Duration::from_millis(105)),
        None,
        "the arm silent"
    );
    let held = leavers.hold(&rows2, &owners2);
    assert_eq!(held.len(), 1, "the held list the new rows alone");
}

/// THE CLOCK IS THE CLOCK'S: one 55ms feed blanks eleven at once; a
/// burst of six 1ms feeds blanks one.
#[test]
fn the_clock_is_the_clocks() {
    let area = Rect::new(0, 0, 21, 1);
    let mut air = Cell::default();
    air.set_bg(theme::page());
    // ONE 55MS PAINT ERASES ELEVEN.
    let mut buf = Buffer::empty(area);
    Paragraph::new(Line::from("x".repeat(21))).render(area, &mut buf);
    let mut effect = backspace(21);
    effect.process(FxDuration::from_millis(55), &mut buf, area);
    for x in 10..21 {
        assert_eq!(buf[(x, 0)], air, "the stalled paint drops eleven at {x}");
    }
    for x in 0..10 {
        assert_eq!(buf[(x, 0)].symbol(), "x", "the prefix stands at {x}");
    }
    // SIX 1MS PAINTS ERASE ONE.
    let mut buf = Buffer::empty(area);
    Paragraph::new(Line::from("x".repeat(21))).render(area, &mut buf);
    let mut effect = backspace(21);
    for _ in 0..6 {
        effect.process(FxDuration::from_millis(1), &mut buf, area);
    }
    assert_eq!(buf[(20, 0)], air, "one cell fell");
    for x in 0..20 {
        assert_eq!(buf[(x, 0)].symbol(), "x", "no fast-forward at {x}");
    }
}

/// THE NESTING INDENT IS NOT BACKSPACED: the depth-2 row — four
/// indent cells, twenty-one of text — flies 105ms, not 125ms, its
/// indent untouched at every frame, the strip starting at its
/// glyph.
#[test]
fn the_nesting_indent_is_not_backspaced() {
    let mut root = summary("root", State::Alive);
    root.pid = Some(1);
    let mut mid = summary("mid", State::Alive);
    mid.pid = Some(2);
    mid.depends_on = vec![ProcessName::new("api")];
    root.depends_on = vec![ProcessName::new("mid")];
    let mut leaf = summary("api", State::Alive);
    leaf.pid = Some(3);
    let (rows, owners) = named(&[root, mid, leaf]);
    assert_eq!(rows.len(), 3, "the chain nests");
    assert_eq!(rows[2].width(), 25, "four indent cells, twenty-one text");

    let mut leavers = Leavers::new();
    let mut scroll = 0usize;
    let area = Rect::new(0, 0, 80, 10);
    let t0 = Instant::now();
    let mut warm = Buffer::empty(area);
    paint(
        &mut warm,
        area,
        &rows,
        &owners,
        &mut scroll,
        &mut leavers,
        t0,
    );
    // THE LEAF LEAVES: its ghost flies 105ms — the text's cells, the
    // indent never counted. The birth frame first (the ghost whole),
    // then the facts.
    let mut root = summary("root", State::Alive);
    root.pid = Some(1);
    root.depends_on = vec![ProcessName::new("mid")];
    let mut mid = summary("mid", State::Alive);
    mid.pid = Some(2);
    mid.depends_on = vec![ProcessName::new("api")];
    let (rows2, owners2) = named(&[root, mid]);
    let mut birth = Buffer::empty(area);
    paint(
        &mut birth,
        area,
        &rows2,
        &owners2,
        &mut scroll,
        &mut leavers,
        t0,
    );
    let ghost = leavers.flying().last().expect("the ghost flies");
    assert_eq!(ghost.slot, 2, "the leaf's own slot held");
    assert_eq!(ghost.lead, 4, "the depth-2 indent");
    assert_eq!(ghost.line.width() - ghost.lead as usize, 21);
    assert_eq!(
        (ghost.line.width() - ghost.lead as usize) as u64 * BACKSPACE_STEP,
        105,
        "105ms, not 125ms"
    );

    // THE STRIP STARTS AT THE GLYPH: at +55ms the text's tail is
    // falling and the four indent cells stand untouched.
    let mut flying = Buffer::empty(area);
    paint(
        &mut flying,
        area,
        &rows2,
        &owners2,
        &mut scroll,
        &mut leavers,
        t0 + Duration::from_millis(55),
    );
    let pad = 27u16; // the widest row 25 — the block's own centering
    for x in pad..pad + 4 {
        assert_eq!(
            flying[(x, 5)].bg,
            Color::Reset,
            "the indent never erased at {x}"
        );
    }
    assert_eq!(flying[(pad + 4, 5)].bg, Color::Reset, "the glyph stands");
    for x in pad + 20..pad + 25 {
        assert_eq!(flying[(x, 5)].bg, theme::page(), "the tail erased at {x}");
    }
    let _ = warm; // the seed frame seeded seen; its own face unpinned
}

/// THE HOLD KEEPS EVERY LINE IN ITS PLACE: the modelled 80×10 scene
/// over api, monk, web (pad 29, air 3, rows 3–5) — monk leaves —
/// the birth frame equals the frame before cell for cell, at +25ms
/// monk's line (row 4) reads the sketch's seventeen cells with
/// columns 46–50 the air, and at +110ms two rows float, api on row
/// 4 and web on row 5, monk nowhere.
#[test]
fn the_hold_keeps_every_line_in_its_place() {
    let (api, monk) = the_pair();
    let mut web = summary("web", State::Alive);
    web.pid = Some(3);
    let (rows3, owners3) = named(&[api.clone(), monk.clone(), web.clone()]);
    let (rows2, owners2) = named(&[api.clone(), web.clone()]);
    assert_eq!(rows3[1].to_string(), face_of(&monk), "monk's row second");
    assert_eq!(rows3[1].width(), 22, "the widest row, the pad's basis");

    let mut leavers = Leavers::new();
    let mut scroll = 0usize;
    let area = Rect::new(0, 0, 80, 10);
    let t0 = Instant::now();
    let mut frame_before = Buffer::empty(area);
    paint(
        &mut frame_before,
        area,
        &rows3,
        &owners3,
        &mut scroll,
        &mut leavers,
        t0,
    );
    // THE BIRTH FRAME equals the frame before cell for cell — no
    // ripple in flight, nothing erased yet.
    let mut birth = Buffer::empty(area);
    paint(
        &mut birth,
        area,
        &rows2,
        &owners2,
        &mut scroll,
        &mut leavers,
        t0,
    );
    for y in 0..10 {
        for x in 0..80 {
            assert_eq!(
                birth[(x, y)],
                frame_before[(x, y)],
                "the birth frame whole at {x},{y}"
            );
        }
    }

    // +25MS: monk's line (row 4) reads the sketch's seventeen cells;
    // 46–50 are the air.
    let mut half = Buffer::empty(area);
    paint(
        &mut half,
        area,
        &rows2,
        &owners2,
        &mut scroll,
        &mut leavers,
        t0 + Duration::from_millis(25),
    );
    let face = face_of(&monk);
    assert_eq!(
        row_text(&half, 4, 29, 17),
        face.chars().take(17).collect::<String>(),
        "the sketch's cells"
    );
    for x in 46..=50 {
        assert_eq!(half[(x, 4)].bg, theme::page(), "the air at {x}");
    }

    // +110MS: the close — two rows float, api on 4, web on 5, monk
    // nowhere.
    let mut closed = Buffer::empty(area);
    paint(
        &mut closed,
        area,
        &rows2,
        &owners2,
        &mut scroll,
        &mut leavers,
        t0 + Duration::from_millis(110),
    );
    assert_eq!(row_text(&closed, 4, 29, 21), face_of(&api), "api on row 4");
    assert_eq!(row_text(&closed, 5, 29, 21), face_of(&web), "web on row 5");
    for y in 0..10 {
        assert!(
            !row_text(&closed, y, 29, 22).contains("monk"),
            "monk nowhere at row {y}"
        );
    }
}

/// THE FIRST PAINT SEEDS SILENTLY AND A DEPARTURE BIRTHS A GHOST:
/// an empty `Leavers` over [api, monk] births nothing; over [api]
/// one ghost, carrying monk's LAST line, born at the sight's `now`.
#[test]
fn the_first_paint_seeds_silently_and_a_departure_births_a_ghost() {
    let (api, monk) = the_pair();
    let (rows, owners) = named(&[api, monk.clone()]);
    let (rows2, owners2) = named(&[summary("api", State::Alive)]);
    let mut leavers = Leavers::new();
    let t0 = Instant::now();
    leavers.sight(&rows, &owners, None, t0, &|_| true);
    leavers.hold(&rows, &owners);
    assert!(leavers.flying().is_empty(), "the seed silent");
    let t1 = t0 + Duration::from_millis(20);
    leavers.sight(&rows2, &owners2, None, t1, &|_| true);
    leavers.hold(&rows2, &owners2);
    assert_eq!(leavers.flying().len(), 1, "one ghost for monk");
    let ghost = &leavers.flying()[0];
    assert_eq!(ghost.slot, 1, "monk's own slot held");
    assert_eq!(
        ghost.line.to_string(),
        face_of(&monk),
        "the LAST painted line"
    );
    assert_eq!(ghost.born, t1, "born at the sight's now");
}

/// A FILTER SWITCH BIRTHS NOTHING AND DROPS THE FLYING: [api, monk,
/// web] seen unfiltered, a ghost already flying, sighted under
/// `{api}` — nothing born, monk and web gone at once, the flying
/// dropped.
#[test]
fn a_filter_switch_births_nothing_and_drops_the_flying() {
    let (api, monk) = the_pair();
    let mut web = summary("web", State::Alive);
    web.pid = Some(3);
    let (rows3, owners3) = named(&[api.clone(), monk, web]);
    let (rows1, owners1) = named(std::slice::from_ref(&api));
    let mut leavers = Leavers::new();
    let t0 = Instant::now();
    leavers.sight(&rows3, &owners3, None, t0, &|_| true);
    leavers.hold(&rows3, &owners3);
    // MONK leaves alone: one ghost flying.
    let rest = [api.clone(), summary("web", State::Alive)];
    let (rows2, owners2) = named(&rest);
    leavers.sight(&rows2, &owners2, None, t0, &|_| true);
    leavers.hold(&rows2, &owners2);
    assert_eq!(leavers.flying().len(), 1, "monk's ghost flying");

    // THE SWITCH: the seated category {api}.
    let seat: std::collections::BTreeSet<ProcessName> =
        [ProcessName::new("api")].into_iter().collect();
    leavers.sight(&rows1, &owners1, Some(&seat), t0, &|_| true);
    leavers.hold(&rows1, &owners1);
    assert!(
        leavers.flying().is_empty(),
        "nothing born, the flying dropped"
    );
}

/// A REAL LEAVE UNDER A SEATED CATEGORY STILL BACKSPACES: seen
/// `{api, monk}` under the same seat, monk leaves — one ghost.
#[test]
fn a_real_leave_under_a_seated_category_still_backspaces() {
    let (api, monk) = the_pair();
    let seat: std::collections::BTreeSet<ProcessName> =
        [ProcessName::new("api"), ProcessName::new("monk")]
            .into_iter()
            .collect();
    let (rows2, owners2) = named(&[api.clone(), monk]);
    let (rows1, owners1) = named(&[api]);
    let mut leavers = Leavers::new();
    let t0 = Instant::now();
    leavers.sight(&rows2, &owners2, Some(&seat), t0, &|_| true);
    leavers.hold(&rows2, &owners2);
    assert!(leavers.flying().is_empty(), "the seed silent");
    leavers.sight(&rows1, &owners1, Some(&seat), t0, &|_| true);
    leavers.hold(&rows1, &owners1);
    assert_eq!(leavers.flying().len(), 1, "the real leave backspaces");
    assert_eq!(leavers.flying()[0].slot, 1, "monk's own slot");
}

/// A LINE OFF THE GLASS LEAVES SILENTLY: budget 3, five rows,
/// scroll 0 — the fifth line's departure births nothing, the second
/// line's one ghost.
#[test]
fn a_line_off_the_glass_leaves_silently() {
    let line_of = |c: char| Line::from(c.to_string());
    let owner_of = |c: char| Some(ProcessName::new(c.to_string()));
    let letters = ['a', 'b', 'c', 'd', 'e'];
    let five: Vec<Line<'static>> = letters.iter().map(|c| line_of(*c)).collect();
    let five_owners: Vec<Option<ProcessName>> = letters.iter().map(|c| owner_of(*c)).collect();
    let visible = |slot: usize| slot < 3;
    let mut leavers = Leavers::new();
    let t0 = Instant::now();
    leavers.sight(&five, &five_owners, None, t0, &visible);
    leavers.hold(&five, &five_owners);
    // THE SECOND LINE leaves: a ghost.
    let rest = ['a', 'c', 'd', 'e'];
    let four: Vec<Line<'static>> = rest.iter().map(|c| line_of(*c)).collect();
    let four_owners: Vec<Option<ProcessName>> = rest.iter().map(|c| owner_of(*c)).collect();
    leavers.sight(&four, &four_owners, None, t0, &visible);
    leavers.hold(&four, &four_owners);
    assert_eq!(leavers.flying().len(), 1, "the second line's ghost");
    assert_eq!(leavers.flying()[0].slot, 1);
    // THE FIFTH LINE leaves: off the glass — silently.
    let head = ['a', 'c', 'd'];
    let three: Vec<Line<'static>> = head.iter().map(|c| line_of(*c)).collect();
    let three_owners: Vec<Option<ProcessName>> = head.iter().map(|c| owner_of(*c)).collect();
    leavers.sight(&three, &three_owners, None, t0, &visible);
    leavers.hold(&three, &three_owners);
    assert_eq!(leavers.flying().len(), 1, "the fifth line left silently");
}

/// A SHARED OWNER KEEPS ITS FIRST LINE AND LEAVES THE REST: db under
/// two referents with a closure of its own — three lines behind the
/// separator's law — web's apply drops it: db's first line survives,
/// the rest leave as ghosts, the separator gone at once.
#[test]
fn a_shared_owner_keeps_its_first_line_and_leaves_the_rest() {
    let mut api = summary("api", State::Alive);
    api.pid = Some(1);
    let mut web = summary("web", State::Alive);
    web.pid = Some(2);
    let mut db = summary("db", State::Alive);
    db.pid = Some(3);
    db.depends_on = vec![ProcessName::new("c")];
    let mut c = summary("c", State::Alive);
    c.pid = Some(4);
    api.depends_on = vec![db.name.clone()];
    web.depends_on = vec![db.name.clone()];
    let (rows_old, owners_old) = named(&[api.clone(), web.clone(), db.clone(), c.clone()]);
    // THE OLD TREE: api, db's shallow row, web, db's shallow row, the
    // separator, db's promoted row, c under it.
    assert_eq!(rows_old.len(), 7);
    assert!(
        rows_old[4].to_string().contains('\u{2500}'),
        "the separator"
    );
    assert!(
        owners_old[1]
            .as_ref()
            .is_some_and(|o| o.to_string() == "db"),
        "the shallow row db's"
    );
    // THE APPLY DROPS WEB: db single-referent — nests whole, no
    // promotion, no separator.
    let (rows_new, owners_new) = named(&[api, db, c]);
    assert_eq!(rows_new.len(), 3);
    let mut leavers = Leavers::new();
    let t0 = Instant::now();
    leavers.sight(&rows_old, &owners_old, None, t0, &|_| true);
    leavers.hold(&rows_old, &owners_old);
    leavers.sight(&rows_new, &owners_new, None, t0, &|_| true);
    let held = leavers.hold(&rows_new, &owners_new);
    // db's FIRST line survives; the rest leave; the separator gone.
    let slots: Vec<usize> = leavers.flying().iter().map(|ghost| ghost.slot).collect();
    assert_eq!(slots, vec![2, 3, 5], "web's line and db's other two");
    let ghosts = leavers.flying();
    let cells = |i: usize| ghosts[i].line.width() - ghosts[i].lead as usize;
    assert_eq!(ghosts[1].line, rows_old[3]);
    assert!(ghosts[1].line.to_string().contains("db ↩"));
    assert_eq!(cells(1), cells(2) + 2, "the suffix takes two extra steps");
    assert_eq!(held.len(), 6, "the new tree with the ghosts standing");
    assert_eq!(
        held.iter()
            .map(|(_, owner)| owner.is_none())
            .collect::<Vec<_>>(),
        vec![false, false, true, true, false, true],
        "the ghosts ride ownerless"
    );
    assert!(
        !held
            .iter()
            .any(|(line, _)| line.to_string().contains('\u{2500}')),
        "the separator gone at once"
    );
    assert_eq!(held[0].0, rows_new[0], "api's fresh line first");
    assert_eq!(held[1].0, rows_new[1], "db's first line survives fresh");
    assert_eq!(
        held[5].0, rows_old[5],
        "the promoted line's ghost carries db's LAST painted face"
    );
}

/// THE BEAT DERIVES AT THE NEXT BOUNDARY: a 21-cell ghost born at
/// `t0` answers `t0 + 5ms`, read at `t0 + 55ms` answers `t0 +
/// 60ms`, `t0 + 100ms` answers `t0 + 105ms`, and `None` at `t0 +
/// 105ms`; two ghosts apart: the elder's boundary answers while it
/// lives, then the younger's alone; `activate()` clears `leaver_at`.
#[test]
fn the_beat_derives_at_the_next_boundary() {
    let t0 = Instant::now();
    let mut leavers = Leavers::new();
    let rows = vec![Line::from("x".repeat(21))];
    let owners = vec![Some(ProcessName::new("api"))];
    let empty: Vec<Line<'static>> = Vec::new();
    let nobody: Vec<Option<ProcessName>> = Vec::new();
    leavers.sight(&rows, &owners, None, t0, &|_| true);
    leavers.hold(&rows, &owners);
    leavers.sight(&empty, &nobody, None, t0, &|_| true);
    leavers.hold(&empty, &nobody);
    assert_eq!(leavers.next_wake(t0), Some(t0 + Duration::from_millis(5)));
    assert_eq!(
        leavers.next_wake(t0 + Duration::from_millis(55)),
        Some(t0 + Duration::from_millis(60))
    );
    assert_eq!(
        leavers.next_wake(t0 + Duration::from_millis(100)),
        Some(t0 + Duration::from_millis(105))
    );
    assert_eq!(
        leavers.next_wake(t0 + Duration::from_millis(105)),
        None,
        "the close silences the arm"
    );

    // TWO GHOSTS: the elder born t0 (21 cells), the younger at
    // t0 + 50ms (30 cells) — the elder's boundary answers while it
    // lives, then the younger's alone.
    let mut leavers = Leavers::new();
    let rows_b = vec![Line::from("x".repeat(30))];
    leavers.sight(&rows, &owners, None, t0, &|_| true);
    leavers.hold(&rows, &owners);
    leavers.sight(&empty, &nobody, None, t0, &|_| true);
    leavers.hold(&empty, &nobody);
    leavers.sight(
        &rows_b,
        &owners,
        None,
        t0 + Duration::from_millis(50),
        &|_| true,
    );
    leavers.hold(&rows_b, &owners);
    leavers.sight(
        &empty,
        &nobody,
        None,
        t0 + Duration::from_millis(50),
        &|_| true,
    );
    leavers.hold(&empty, &nobody);
    assert_eq!(
        leavers.next_wake(t0 + Duration::from_millis(20)),
        Some(t0 + Duration::from_millis(25)),
        "the elder's boundary answers while it lives"
    );
    assert_eq!(
        leavers.next_wake(t0 + Duration::from_millis(190)),
        Some(t0 + Duration::from_millis(195)),
        "then the younger's alone"
    );

    // THE DISARM: activate() clears leaver_at.
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
    driver.leaver_at = Some(tokio::time::Instant::now());
    driver.activate(&[], 0);
    assert_eq!(driver.leaver_at, None, "the standing instant gone");
}

/// A LEAVER INTERRUPTED IS SPENT ON RETURN: born, next painted 5s
/// later — pruned, no staircase frame, the arm silent.
#[test]
fn a_leaver_interrupted_is_spent_on_return() {
    let (api, monk) = the_pair();
    let (rows, owners) = named(&[api, monk]);
    let (rows2, owners2) = named(&[summary("api", State::Alive)]);
    let mut leavers = Leavers::new();
    let t0 = Instant::now();
    let mut scroll = 0usize;
    let area = Rect::new(0, 0, 80, 10);
    let mut warm = Buffer::empty(area);
    paint(
        &mut warm,
        area,
        &rows,
        &owners,
        &mut scroll,
        &mut leavers,
        t0,
    );
    let mut flying = Buffer::empty(area);
    paint(
        &mut flying,
        area,
        &rows2,
        &owners2,
        &mut scroll,
        &mut leavers,
        t0,
    );
    assert_eq!(leavers.flying().len(), 1, "the ghost flying");

    // THE RETURN, five seconds late: the sight prunes the spent
    // before any paint — no staircase, no strip, the arm silent.
    let mut back = Buffer::empty(area);
    paint(
        &mut back,
        area,
        &rows2,
        &owners2,
        &mut scroll,
        &mut leavers,
        t0 + Duration::from_secs(5),
    );
    assert!(leavers.flying().is_empty(), "the spent pruned");
    assert_eq!(leavers.next_wake(t0 + Duration::from_secs(5)), None);
    for y in 0..10 {
        for x in 0..80 {
            assert_ne!(
                back[(x, y)].bg,
                theme::page(),
                "no staircase frame at {x},{y}"
            );
        }
    }
}
