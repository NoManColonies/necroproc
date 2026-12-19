//! The searchable dropdown's render pins: the corner's THREE faces
//! (idle, the standing value's clear, the mode's two verbs), the
//! width floor — the glass never shrinking below its regular
//! corner's measure, whatever the mode does to the legs and the
//! title (the layout holds while the mode opens and ends) — and the
//! HEIGHT floor: the query narrows the ROWS alone, never the glass
//! (the height is the live catalog's own, the room the dropped rows
//! leave stays inside, bare; the stale hover the floor would seat
//! is clamped at the render).

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::prelude::Rect;

use super::Kind;
use super::ProcessName;
use super::State;
use super::summary;
use crate::cli::glyphs::Glyphs;

/// The renders the kind and reads the bottom border's row — the
/// corner's one truth, trimmed of the row's tail air.
fn corner_row(
    kind: &mut Kind,
    summaries: &[crate::wire::ProcessSummary],
    terminal: &mut Terminal<TestBackend>,
) -> String {
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                summaries,
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = &frame.buffer;
    let y = (0..screen.area.height)
        .find(|&y| (0..screen.area.width).any(|x| screen[(x, y)].symbol() == "╙"))
        .expect("the bottom border row");
    let row: String = (0..screen.area.width)
        .map(|x| screen[(x, y)].symbol())
        .collect();
    row.trim_end().to_owned()
}

/// THE STANDING SEARCH'S CORNER: over a submitted value the esc leg
/// speaks its next truth — `esc clear` (the close rides the SECOND
/// esc, so `esc close` while a value stands would advertise a lie);
/// the mode's own face hides the corner whole; once the value is
/// gone the idle corner returns. The ladder's re-entry shape rides
/// the same walk — exit-only, then the clear.
#[test]
fn the_standing_search_corner_speaks_the_clear() {
    let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
    let mut kind = Kind::processes(&summaries, Some(&ProcessName::new("api"))).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    // Idle, no value: the regular corner.
    let row = corner_row(&mut kind, &summaries, &mut terminal);
    assert!(
        row.ends_with("select · esc close ╜"),
        "the idle corner closes: {row:?}"
    );

    // A SUBMITTED value: open, type, submit — the esc leg speaks
    // the clear.
    if let Kind::Processes { search, .. } = &mut kind {
        search.open();
        search.push('a');
        search.submit();
    }
    let row = corner_row(&mut kind, &summaries, &mut terminal);
    assert!(
        row.ends_with("select · esc clear ╜"),
        "the standing corner speaks the clear: {row:?}"
    );

    // THE MODE'S OWN FACE: editing hides the keybinds whole — the
    // two verbs alone.
    if let Kind::Processes { search, .. } = &mut kind {
        search.open();
    }
    let row = corner_row(&mut kind, &summaries, &mut terminal);
    assert!(
        row.contains("esc cancel · enter submit"),
        "the mode's two verbs own the corner: {row:?}"
    );

    // The ladder's clear: the value gone, the idle corner back. The
    // mode was RE-ENTERED over the standing value, so the ladder
    // rides its three steps — exit-only, then the clear.
    if let Kind::Processes { search, .. } = &mut kind {
        let exit = matches!(search.esc(), crate::tui::search::Esc::Exit);
        assert!(exit, "the re-entry's first esc exits only");
        let cleared = matches!(search.esc(), crate::tui::search::Esc::Cleared);
        assert!(cleared, "the outside esc clears the standing value");
    }
    let row = corner_row(&mut kind, &summaries, &mut terminal);
    assert!(
        row.ends_with("select · esc close ╜"),
        "the idle corner returns whole: {row:?}"
    );
}

/// THE DROPDOWN'S WIDTH FLOOR: the glass never shrinks below its
/// regular corner's measure — the search mode's two verbs measure
/// shorter, and without the floor opening the mode would collapse
/// the glass and jump the layout. Idle, open, typing, submitted,
/// cleared: one width throughout.
#[test]
fn the_search_mode_never_collapses_the_dropdown() {
    // A one-letter catalog: every other measure (the rows, the idle
    // title) sits far below the corner's own width, so the floor is
    // the width's one live term.
    let summaries = vec![summary("a", State::Idle)];
    let mut kind = Kind::processes(&summaries, None).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    let width = |kind: &mut Kind,
                 summaries: &[crate::wire::ProcessSummary],
                 terminal: &mut Terminal<TestBackend>|
     -> u16 {
        let _frame = terminal
            .draw(|frame| {
                kind.render(
                    frame,
                    frame.area(),
                    summaries,
                    &crate::tui::progress::Face {
                        glyphs: &Glyphs::ASCII,
                        throb: 0,
                    },
                    None,
                    &mut Vec::new(),
                )
            })
            .expect("the modal renders");
        match kind {
            Kind::Processes { glass, .. } => glass.expect("the render records the glass").width,
            _ => panic!("the dropdown is the Processes kind"),
        }
    };

    let idle = width(&mut kind, &summaries, &mut terminal);
    let floor = crate::tui::modal::glass::chooser_floor_width() + 2;
    assert_eq!(
        idle, floor,
        "the idle glass rides its corner's width: {idle}"
    );

    // The mode OPENS: the shorter legs never collapse the glass.
    if let Kind::Processes { search, .. } = &mut kind {
        search.open();
    }
    assert_eq!(
        width(&mut kind, &summaries, &mut terminal),
        idle,
        "the open mode holds the standing width"
    );

    // A short query: the title grows, never past the floor's truth.
    if let Kind::Processes { search, .. } = &mut kind {
        search.push('a');
    }
    assert_eq!(
        width(&mut kind, &summaries, &mut terminal),
        idle,
        "the typed query holds the standing width"
    );

    // Submitted: the caret goes, the filter stands — same width.
    if let Kind::Processes { search, .. } = &mut kind {
        search.submit();
    }
    assert_eq!(
        width(&mut kind, &summaries, &mut terminal),
        idle,
        "the submitted value holds the standing width"
    );

    // Cleared: the value gone — the width was never lost.
    if let Kind::Processes { search, .. } = &mut kind {
        search.esc();
    }
    assert_eq!(
        width(&mut kind, &summaries, &mut terminal),
        idle,
        "the clear returns to the same glass"
    );
}

/// The render that returns the painted frame's own buffer — the
/// cell-level reads' one truth (the draw's `frame.buffer`; the
/// terminal's `current_buffer_mut()` after the draw is the RESET
/// back buffer, the swap's stale twin).
fn painted_of(
    kind: &mut Kind,
    summaries: &[crate::wire::ProcessSummary],
    terminal: &mut Terminal<TestBackend>,
) -> ratatui::prelude::Buffer {
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                summaries,
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    frame.buffer.clone()
}

/// The render that returns the recorded glass — the height's and the
/// y's one truth (the painted read's own seat, [`painted_of`]).
fn glass_of(
    kind: &mut Kind,
    summaries: &[crate::wire::ProcessSummary],
    terminal: &mut Terminal<TestBackend>,
) -> Rect {
    let _ = painted_of(kind, summaries, terminal);
    match kind {
        Kind::Processes { glass, .. } => glass.expect("the render records the glass"),
        _ => panic!("the dropdown is the Processes kind"),
    }
}

/// The search's ladder walked in one breath — the mode opened, the
/// query typed, the value submitted (the standing value the esc
/// ladder then clears).
fn type_and_submit(kind: &mut Kind, query: &str) {
    if let Kind::Processes { search, .. } = kind {
        search.open();
        for c in query.chars() {
            search.push(c);
        }
        search.submit();
    }
}

/// THE QUERY NEVER SHRINKS THE DROPDOWN: the glass's height is the
/// LIVE catalog's own — five processes on 80×24 stand 7 high at y 8
/// at idle, at the open, under `a` (three rows — today's law gave
/// 5), under `post` (one row — today 3), submitted, and cleared.
/// The query narrows the rows alone; the room the dropped rows
/// leave stays inside the glass.
#[test]
fn the_query_never_shrinks_the_dropdown() {
    let summaries = vec![
        summary("api", State::Idle),
        summary("postgres", State::Idle),
        summary("idler", State::Idle),
        summary("banisher", State::Idle),
        summary("mailer", State::Idle),
    ];
    let mut kind = Kind::processes(&summaries, None).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    let idle = glass_of(&mut kind, &summaries, &mut terminal);
    assert_eq!(idle.height, 7, "five rows stand 7 high");
    assert_eq!(idle.y, 8, "the centered glass at y 8");

    // The MODE OPENS: nothing narrows.
    if let Kind::Processes { search, .. } = &mut kind {
        search.open();
    }
    let open = glass_of(&mut kind, &summaries, &mut terminal);
    assert_eq!(open.height, 7, "the open holds the catalog's height");
    assert_eq!(open.y, 8, "the top rail holds its row");

    // UNDER `a` (three rows): the floor holds 7 — today 5.
    if let Kind::Processes { search, .. } = &mut kind {
        search.push('a');
    }
    let under_a = glass_of(&mut kind, &summaries, &mut terminal);
    assert_eq!(under_a.height, 7, "three rows hold 7 — today 5");
    assert_eq!(under_a.y, 8, "the top rail holds its row");

    // UNDER `post` (one row): the floor holds 7 — today 3.
    for c in "ost".chars() {
        if let Kind::Processes { search, .. } = &mut kind {
            search.push(c);
        }
    }
    let under_post = glass_of(&mut kind, &summaries, &mut terminal);
    assert_eq!(under_post.height, 7, "one row holds 7 — today 3");
    assert_eq!(under_post.y, 8, "the top rail holds its row");

    // SUBMITTED: the caret goes, the floor stands.
    if let Kind::Processes { search, .. } = &mut kind {
        search.submit();
    }
    let submitted = glass_of(&mut kind, &summaries, &mut terminal);
    assert_eq!(submitted.height, 7, "the standing value holds 7");
    assert_eq!(submitted.y, 8, "the top rail holds its row");

    // CLEARED: the full catalog back — the same glass it never left.
    // The value STANDS (mode off): the dialog ladder's first esc IS
    // the clear.
    if let Kind::Processes { search, .. } = &mut kind {
        let cleared = matches!(search.esc(), crate::tui::search::Esc::Cleared);
        assert!(cleared, "the standing value's esc clears");
    }
    let cleared = glass_of(&mut kind, &summaries, &mut terminal);
    assert_eq!(cleared.height, 7, "the clear returns to 7");
    assert_eq!(cleared.y, 8, "the clear returns to y 8");
}

/// THE EMPTY RESULT HOLDS THE GLASS AND BLANKS THE BODY: a query
/// matching nothing keeps the catalog's 7-high glass at y 8, its
/// five inner rows bare to the rail (every cell the blank on the
/// panel's floor — no placeholder, no empty-state word), the title
/// and the mode's corner riding their rails; `selected()` is `None`
/// and `up`/`down` leave the cursor.
#[test]
fn the_empty_result_holds_the_glass_and_blanks_the_body() {
    let summaries = vec![
        summary("api", State::Idle),
        summary("postgres", State::Idle),
        summary("idler", State::Idle),
        summary("banisher", State::Idle),
        summary("mailer", State::Idle),
    ];
    let mut kind = Kind::processes(&summaries, None).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    type_and_submit(&mut kind, "post");
    if let Kind::Processes { search, .. } = &mut kind {
        search.open();
        for c in "zzz".chars() {
            search.push(c);
        }
    }
    let glass = glass_of(&mut kind, &summaries, &mut terminal);
    assert_eq!(glass.height, 7, "the empty result holds 7");
    assert_eq!(glass.y, 8, "the top rail holds its row");

    // THE FIVE INNER ROWS BARE: read off the real frame (the border
    // takes the recorded edges — the inner rows are the glass minus
    // its two rails and two walls).
    let frame = painted_of(&mut kind, &summaries, &mut terminal);
    for y in glass.y + 1..glass.y + glass.height - 1 {
        for x in glass.x + 1..glass.x + glass.width - 1 {
            let cell = &frame[(x, y)];
            assert_eq!(cell.symbol(), " ", "the bare body at {x},{y}");
            assert_eq!(cell.fg, ratatui::style::Color::Reset, "no tint at {x},{y}");
            assert_eq!(
                cell.bg,
                crate::tui::theme::panel(),
                "the panel's floor at {x},{y}"
            );
        }
    }

    // THE TITLE AND THE MODE'S CORNER ride their rails.
    let top: String = (glass.x..glass.x + glass.width)
        .map(|x| frame[(x, glass.y)].symbol())
        .collect();
    assert!(
        top.contains("postzzz"),
        "the title wears the query: {top:?}"
    );
    let bottom: String = (glass.x..glass.x + glass.width)
        .map(|x| frame[(x, glass.y + glass.height - 1)].symbol())
        .collect();
    assert!(
        bottom.contains("esc cancel · enter submit"),
        "the mode's corner rides the bottom rail: {bottom:?}"
    );

    // THE INERT CHOICE: nothing selected, the keys move nothing.
    if let Kind::Processes { cursor, .. } = &kind {
        let before = cursor.clone();
        kind.up(&summaries);
        kind.down(&summaries);
        if let Kind::Processes { cursor, .. } = &kind {
            assert_eq!(*cursor, before, "up/down leave the cursor");
        }
    }
    assert!(
        kind.selected(&summaries).is_none(),
        "the empty set selects nothing"
    );
}

/// THE HELD ROWS ARE INERT TO THE MOUSE: under `post` (one row,
/// four held beneath) a click through the REAL rendered glass seats
/// the survivor on its row and nothing else — the second and the
/// last inner rows answer `None`; over `postzzz` even the first
/// inner row is `None`.
#[test]
fn the_held_rows_are_inert_to_the_mouse() {
    let summaries = vec![
        summary("api", State::Idle),
        summary("postgres", State::Idle),
        summary("idler", State::Idle),
        summary("banisher", State::Idle),
        summary("mailer", State::Idle),
    ];
    let mut kind = Kind::processes(&summaries, None).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    type_and_submit(&mut kind, "post");
    let glass = glass_of(&mut kind, &summaries, &mut terminal);
    assert_eq!(glass.height, 7, "the held glass at the catalog's height");
    let column = glass.x + 10;

    // The FIRST inner row is the survivor.
    assert_eq!(
        kind.chooser_row(column, glass.y + 1, &summaries),
        Some(0),
        "the survivor seats on its row"
    );
    // The SECOND and the LAST inner rows are held bare — not rows.
    assert_eq!(
        kind.chooser_row(column, glass.y + 2, &summaries),
        None,
        "the first held row is inert"
    );
    assert_eq!(
        kind.chooser_row(column, glass.y + glass.height - 2, &summaries),
        None,
        "the last held row is inert"
    );

    // OVER `postzzz`: even the first inner row is `None`.
    if let Kind::Processes { search, .. } = &mut kind {
        search.open();
        for c in "zzz".chars() {
            search.push(c);
        }
        search.submit();
    }
    let empty = glass_of(&mut kind, &summaries, &mut terminal);
    assert_eq!(empty.height, 7, "the empty result holds the glass");
    assert_eq!(
        kind.chooser_row(column, empty.y + 1, &summaries),
        None,
        "the empty result's body is inert whole"
    );
}

/// THE FLOOR RIDES THE CAP AND THE SCREEN: 25 processes (`a00`…
/// `a09`, `b00`…`b14`) — on 80×40 the cap holds 20 at idle and 20
/// under `a` (ten rows; today 12); on 80×12 the screen clamps 12 at
/// idle and 12 under `a09` (one row; today 3).
#[test]
fn the_floor_rides_the_cap_and_the_screen() {
    let mut summaries = Vec::new();
    for index in 0..10 {
        summaries.push(summary(&format!("a{index:02}"), State::Idle));
    }
    for index in 0..15 {
        summaries.push(summary(&format!("b{index:02}"), State::Idle));
    }
    let mut kind = Kind::processes(&summaries, None).expect("opens");
    let mut tall = Terminal::new(TestBackend::new(80, 40)).expect("the test terminal");

    let idle = glass_of(&mut kind, &summaries, &mut tall);
    assert_eq!(idle.height, 20, "25 rows ride the cap: 20");
    assert_eq!(idle.y, 10, "the centered glass at y 10");

    type_and_submit(&mut kind, "a");
    let under_a = glass_of(&mut kind, &summaries, &mut tall);
    assert_eq!(under_a.height, 20, "ten rows hold 20 — today 12");
    assert_eq!(under_a.y, 10, "the top rail holds its row");

    // THE CLEAR, then the short screen: the screen clamp rides the
    // floor exactly as it rides real rows. The value STANDS (mode
    // off): the first esc IS the clear.
    if let Kind::Processes { search, .. } = &mut kind {
        let cleared = matches!(search.esc(), crate::tui::search::Esc::Cleared);
        assert!(cleared, "the standing value's esc clears");
    }
    let mut short = Terminal::new(TestBackend::new(80, 12)).expect("the test terminal");
    let clamped = glass_of(&mut kind, &summaries, &mut short);
    assert_eq!(clamped.height, 12, "the screen holds the idle glass");
    assert_eq!(clamped.y, 0, "the glass fills the short screen");

    type_and_submit(&mut kind, "a09");
    let one_row = glass_of(&mut kind, &summaries, &mut short);
    assert_eq!(one_row.height, 12, "one row holds 12 — today 3");
    assert_eq!(one_row.y, 0, "the top rail holds its row");
}

/// THE FLOOR IS THE LIVE CATALOG'S, NOT A SNAPSHOT: three summaries
/// under a standing `api` paint 5; the SAME kind rendered over eight
/// paints 10 — the query unchanged. (A snapshot taken at the open
/// would hold 5; today's no-floor law would paint 3.)
#[test]
fn the_floor_is_the_live_catalogs_not_a_snapshot() {
    let three = vec![
        summary("api", State::Idle),
        summary("postgres", State::Idle),
        summary("idler", State::Idle),
    ];
    let mut kind = Kind::processes(&three, None).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    type_and_submit(&mut kind, "api");
    let small = glass_of(&mut kind, &three, &mut terminal);
    assert_eq!(small.height, 5, "three summaries hold 5");

    // THE LIVE CATALOG: eight summaries, the same kind, the query
    // unchanged — the floor grows with the catalog.
    let mut eight = three.clone();
    eight.extend([
        summary("worker", State::Idle),
        summary("mailer", State::Idle),
        summary("miner", State::Idle),
        summary("packer", State::Idle),
        summary("render", State::Idle),
    ]);
    let big = glass_of(&mut kind, &eight, &mut terminal);
    assert_eq!(big.height, 10, "eight summaries hold 10");
    if let Kind::Processes { search, .. } = &kind {
        assert_eq!(search.query(), "api", "the query unchanged");
    }
}

/// A STALE HOVER NEVER LANDS ON A HELD ROW: the hover seeded over
/// the five, the query narrowed to `post` — after the render the
/// variant's hover reads `None` and the held rows' gutters carry no
/// cyan mark (the below-the-rows glass is not a row).
#[test]
fn a_stale_hover_never_lands_on_a_held_row() {
    let summaries = vec![
        summary("api", State::Idle),
        summary("postgres", State::Idle),
        summary("idler", State::Idle),
        summary("banisher", State::Idle),
        summary("mailer", State::Idle),
    ];
    let mut kind = Kind::processes(&summaries, None).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    kind.set_hover(Some(4));

    type_and_submit(&mut kind, "post");
    let glass = glass_of(&mut kind, &summaries, &mut terminal);
    assert_eq!(glass.height, 7, "the held glass at the catalog's height");

    // THE CLAMP: the variant's hover reads None after the render.
    if let Kind::Processes { hover, .. } = &kind {
        assert_eq!(*hover, None, "the stale hover clamped away");
    }

    // THE HELD GUTTERS BARE: no cyan mark on the four held rows —
    // the one survivor paints its own cursor (the yellow `>`, not
    // the hover's), the held rows carry nothing.
    let frame = painted_of(&mut kind, &summaries, &mut terminal);
    for y in glass.y + 2..glass.y + glass.height - 1 {
        let gutter = &frame[(glass.x + 1, y)];
        assert_ne!(gutter.fg, crate::tui::theme::working(), "no cyan at {y}");
        assert_ne!(gutter.symbol(), ">", "no mark at {y}");
    }
}

/// THE CARET'S CLAIM: while the mode edits the kind answers where
/// the terminal's cursor lands — the title's row, the composed
/// prefix measured to the seat off the glass's inner edge, the same
/// screen width the paint's budget speaks. The mode off claims
/// none. The head-caret's cell sits ON the char it precedes (the
/// rendered buffer's own cell read).
#[test]
fn the_caret_cell_claims_the_seat_while_the_mode_edits() {
    let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
    let mut kind = Kind::processes(&summaries, Some(&ProcessName::new("api"))).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    // The mode off: no seat.
    assert!(kind.search_caret_cell(80).is_none(), "the idle claims none");

    // The mode on: the glass renders, the claim lands on the title's
    // row — the composed prefix (the trimmed base's sixteen, the
    // join's three, the slash) off the inner edge.
    if let Kind::Processes { search, .. } = &mut kind {
        search.open();
    }
    let glass = glass_of(&mut kind, &summaries, &mut terminal);
    let cell = kind.search_caret_cell(80).expect("editing claims the seat");
    assert_eq!(cell.1, glass.y, "the title's row");
    assert_eq!(cell.0, glass.x + 1 + 16 + 4, "the bare seat");

    // Typed, the seat walks; walked to the head, the cell sits ON
    // the char it precedes — the rendered buffer's own read.
    if let Kind::Processes { search, .. } = &mut kind {
        search.push('a');
        search.left();
    }
    let _ = glass_of(&mut kind, &summaries, &mut terminal);
    let cell = kind.search_caret_cell(80).expect("the seat");
    let frame = painted_of(&mut kind, &summaries, &mut terminal);
    let seated = &frame[(cell.0, cell.1)];
    assert_eq!(seated.symbol(), "a", "the cell the caret sits before");
}
