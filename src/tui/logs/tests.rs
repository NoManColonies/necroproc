//! The log page's unit pins: the end-anchor pin, the clamps, the
//! page step, the rules' faces, the plain chrome footer, the keys
//! and their twins, the wheel — and the severity filter's strip,
//! walk, toggle, gate, and its filtered-truth ledger. Extracted
//! beside the module (the house tests-file pattern) so the file law
//! holds.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use ratatui::style::Modifier;
use std::io::Write as _;
use tracing_subscriber::fmt::MakeWriter as _;

use super::*;

/// The page drawn whole over the test glass — the rows read back
/// one String per row (the render-path proofs: frames compared,
/// never predicted) and the buffer kept beside them (the face
/// proofs read the cells' styles through the same door). The
/// filter's hover passes through (the hover pins render the bold
/// cyan through it).
fn page_of(
    page: &mut LogPage,
    terminal: &mut Terminal<TestBackend>,
    filter_hover: Option<usize>,
) -> (Vec<String>, ratatui::buffer::Buffer) {
    let frame = terminal
        .draw(|frame| {
            let area = frame.area();
            page.render(
                frame.buffer_mut(),
                area,
                None,
                filter_hover,
                false,
                &mut Vec::new(),
                &mut Vec::new(),
            );
        })
        .expect("the page renders");
    let screen = frame.buffer;
    let rows = (0..screen.area.height)
        .map(|y| {
            (0..screen.area.width)
                .map(|x| screen[(x, y)].symbol())
                .collect::<String>()
        })
        .collect();
    (rows, screen.clone())
}

/// The rows alone — the text proofs' door.
fn rows_of(
    page: &mut LogPage,
    terminal: &mut Terminal<TestBackend>,
    filter_hover: Option<usize>,
) -> Vec<String> {
    page_of(page, terminal, filter_hover).0
}

/// THE END-ANCHOR PIN (the diary's law, moved): a detached
/// window's content stands still while lines land beneath it —
/// the offset grows by exactly the rows the new lines added, the
/// body is unchanged, the newest line stays below the window,
/// and `G` releases the seat back to the tail. Render-path
/// proof via TestBackend.
#[test]
fn the_detached_page_holds_its_content_while_lines_land() {
    let tee = RingTee::new(100);
    let mut page = LogPage::new(tee.clone());
    {
        let mut writer = tee.make_writer();
        for i in 0..25 {
            writeln!(writer, "line {i:02}").expect("the ring accepts the line");
        }
    }
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    // The open frame: the ledger advances to the ring's present
    // (25 lines seen) — from here the pin has something to hold.
    rows_of(&mut page, &mut terminal, None);

    // Three rows up from the live edge — mid-ring, where the
    // CLAMP holds nothing: the pin alone must hold the window.
    page.scroll_up(3);
    let pinned = rows_of(&mut page, &mut terminal, None);
    let rule = &pinned[23];
    assert!(
        rule.contains("history ↑ 3"),
        "the rule names the distance: {rule:?}"
    );

    // Five lines land while detached: the body holds, the seat's
    // distance grows by the rows they added (five one-row lines),
    // and the newest line stays below the window.
    {
        let mut writer = tee.make_writer();
        for i in 25..30 {
            writeln!(writer, "line {i:02}").expect("the ring accepts the line");
        }
    }
    let still = rows_of(&mut page, &mut terminal, None);
    assert!(
        pinned[23].contains("history ↑ 3") && still[23].contains("history ↑ 8"),
        "the seat grew by exactly the landed rows: {:?} → {:?}",
        pinned[23],
        still[23],
    );
    assert_eq!(
        &pinned[2..23] as &[String],
        &still[2..23],
        "the window's content stood still"
    );
    assert!(
        still[2..23].iter().all(|row| !row.contains("line 29")),
        "the newest line stayed below the window"
    );

    // `G` releases the seat: the tail returns and the newest line
    // surfaces without a reopen.
    page.key(crossterm::event::KeyCode::Char('G'));
    let live = rows_of(&mut page, &mut terminal, None);
    assert!(
        live[23].contains("live tail"),
        "the released seat rides the live edge: {:?}",
        live[23]
    );
    assert!(
        live[2..23].iter().any(|row| row.contains("line 29")),
        "the live tail follows again"
    );
}

/// The seat clamps at BOTH ends: over-scrolling up seats the
/// window on the first rows (the oldest line surfaces, the rule
/// names the whole retained depth), over-scrolling down releases
/// to the live tail, and a down-scroll at the live edge stays
/// there (saturating — no underflow, no wrap).
#[test]
fn the_page_scroll_clamps_at_the_oldest_row_and_the_live_edge() {
    let tee = RingTee::new(100);
    let mut page = LogPage::new(tee.clone());
    {
        let mut writer = tee.make_writer();
        for i in 0..30 {
            writeln!(writer, "row {i:02}").expect("the ring accepts the line");
        }
    }
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    page.scroll_up(1000);
    let top = rows_of(&mut page, &mut terminal, None);
    assert!(
        top[2..23].iter().any(|row| row.contains("row 00")),
        "the oldest retained row is the window's top"
    );
    assert!(
        top[23].contains("history ↑ 9"),
        "the clamp IS the retained depth: 30 rows − 21: {:?}",
        top[23]
    );

    page.scroll_down(1000);
    let live = rows_of(&mut page, &mut terminal, None);
    assert!(
        live[2..23].iter().any(|row| row.contains("row 29")),
        "the live edge seats on the newest line"
    );
    assert!(
        live[23].contains("live tail"),
        "the live edge wears no distance: {:?}",
        live[23]
    );

    page.scroll_down(4);
    let steady = rows_of(&mut page, &mut terminal, None);
    assert_eq!(&live[2..23] as &[String], &steady[2..23]);
    assert_eq!(live[23], steady[23]);
}

/// The page step is a bodyful (the settled view), and the pin
/// cooperates with the clamp: a page past the retained depth
/// lands ON the clamp, scrolled distance holds across new lines,
/// and a page down past the live edge saturates there.
#[test]
fn the_page_pages_by_the_body_and_holds_across_landings() {
    let tee = RingTee::new(100);
    let mut page = LogPage::new(tee.clone());
    {
        let mut writer = tee.make_writer();
        for i in 0..30 {
            writeln!(writer, "row {i:02}").expect("the ring accepts the line");
        }
    }
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    rows_of(&mut page, &mut terminal, None); // the open frame: settles view = 22

    // One page: 21 rows demanded, but the retained depth is 9 —
    // the clamp seats the window on the first rows.
    page.key(crossterm::event::KeyCode::PageUp);
    let paged = rows_of(&mut page, &mut terminal, None);
    assert!(
        paged[23].contains("history ↑ 9"),
        "a page past the depth lands on the clamp: {:?}",
        paged[23]
    );

    // Three rows down, then two lines land: the body holds and
    // the seat grows by exactly those rows.
    page.key(crossterm::event::KeyCode::Char('j'));
    page.key(crossterm::event::KeyCode::Char('j'));
    page.key(crossterm::event::KeyCode::Char('j'));
    let held = rows_of(&mut page, &mut terminal, None);
    assert!(held[23].contains("history ↑ 6"), "{:?}", held[23]);
    {
        let mut writer = tee.make_writer();
        writeln!(writer, "row 30").expect("the ring accepts the line");
        writeln!(writer, "row 31").expect("the ring accepts the line");
    }
    let still = rows_of(&mut page, &mut terminal, None);
    assert_eq!(
        &held[2..23] as &[String],
        &still[2..23],
        "the pin holds a scrolled window too"
    );
    assert!(
        still[23].contains("history ↑ 8"),
        "the seat grew by the landed rows: {:?}",
        still[23]
    );

    // A page down past the live edge saturates there.
    page.key(crossterm::event::KeyCode::PageDown);
    let live = rows_of(&mut page, &mut terminal, None);
    assert!(
        live[23].contains("live tail"),
        "the page down released the seat: {:?}",
        live[23]
    );
    assert!(
        live[2..23].iter().any(|row| row.contains("row 31")),
        "the live tail shows the newest line"
    );
}

/// THE PAGE WEARS ITS RULES: the filter strip rides above them
/// (its own row, never inside the borders), the top rule names
/// the ring (the title's capacity riding the left slot), the
/// bottom rule carries the widget's own hint legs and the scroll
/// state — `live tail` at the edge.
#[test]
fn the_page_wears_its_rules() {
    let mut page = LogPage::new(RingTee::new(8));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    let screen = rows_of(&mut page, &mut terminal, None);

    assert!(
        screen[1].starts_with("─══ logging (capacity 8) "),
        "the title rides the top rule: {:?}",
        screen[1]
    );
    assert!(
        screen[23].starts_with("─══ ↑/↓ scroll · G tail · ←/→ focus · space toggle "),
        "the legs ride the bottom rule's left slot: {:?}",
        screen[23]
    );
    assert!(
        screen[23].contains(" live tail "),
        "the scroll state rides the right slot: {:?}",
        screen[23]
    );
}

/// THE WIDGET RULE'S FACE: the legs speak the house template —
/// key white, action dim — and NOTHING else: the wheel and the
/// motions stay unadvertised (the user's word), the rule names
/// exactly the four legs.
#[test]
fn the_widget_rule_names_exactly_its_four_legs_in_the_template_face() {
    let mut page = LogPage::new(RingTee::new(8));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            let area = frame.area();
            page.render(
                frame.buffer_mut(),
                area,
                None,
                None,
                false,
                &mut Vec::new(),
                &mut Vec::new(),
            );
        })
        .expect("the page renders");
    let screen = &frame.buffer;
    let row: String = (0..screen.area.width)
        .map(|x| screen[(x, 23)].symbol())
        .collect();

    let at = row.find("↑/↓ scroll").expect("the scroll leg");
    let x = row[..at].chars().count() as u16;
    assert_eq!(
        screen[(x, 23)].style().fg,
        Some(Color::White),
        "the key speaks white"
    );
    let action = x + "↑/↓ ".chars().count() as u16;
    assert!(
        screen[(action, 23)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the action recedes dim"
    );
    assert!(
        !row.contains("wheel") && !row.contains("esc"),
        "the wheel and the motions stay unadvertised: {row:?}"
    );
    assert!(
        !row.contains(" h ") && !row.contains(" l "),
        "the walk's twins stay unadvertised: {row:?}"
    );
}

/// THE FOOTER IS THE PLAIN CHROME: the four legs in the user's
/// settled order, nothing else — no process verbs, no `z
/// freeze`, no `g category`, no `t theme` (the dialog retired, the
/// setting page its successor) — and `R revive` joins under its
/// gate (crashed corpses exist), dropping when the row cannot
/// hold it.
#[test]
fn the_log_footer_is_the_plain_chrome_face() {
    let mut hits = Vec::new();
    let mut sink = HintSink::new(HintSurface::LogsFooter, None, false, &mut hits);
    let line = LogPage::footer_line(0, 200, 0, 0, &mut sink);
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(
        text, " q quit · ? hint · s shutdown · c rescan ",
        "the four legs, the settled order: {text:?}"
    );

    let mut hits = Vec::new();
    let mut sink = HintSink::new(HintSurface::LogsFooter, None, false, &mut hits);
    let line = LogPage::footer_line(2, 200, 0, 0, &mut sink);
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(
        text, " q quit · R revive · ? hint · s shutdown · c rescan ",
        "the batch rite joins under its gate: {text:?}"
    );

    let mut hits = Vec::new();
    let mut sink = HintSink::new(HintSurface::LogsFooter, None, false, &mut hits);
    let line = LogPage::footer_line(2, 50, 0, 0, &mut sink);
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(
        text, " q quit · ? hint · s shutdown · c rescan ",
        "the rite yields to the row's width: {text:?}"
    );
}

/// THE KEYS AND THEIR TWINS: `k`/`j` ride the arrows' step, PgUp
/// pages a bodyful, `End` and `G` both snap home — and the
/// horizontal twins `h`/`l` walk the filter's boxes (wrapping
/// both ends), the walk never touching the scroll seat.
#[test]
fn the_page_keys_step_page_snap_and_the_twins_walk_the_boxes() {
    let tee = RingTee::new(100);
    let mut page = LogPage::new(tee.clone());
    {
        let mut writer = tee.make_writer();
        for i in 0..30 {
            writeln!(writer, "row {i:02}").expect("the ring accepts the line");
        }
    }
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    rows_of(&mut page, &mut terminal, None); // view settles at 21

    page.key(crossterm::event::KeyCode::Char('k'));
    assert_eq!(page.offset(), 1, "k climbs one row");
    page.key(crossterm::event::KeyCode::Up);
    assert_eq!(page.offset(), 2, "the arrow rides the same step");
    page.key(crossterm::event::KeyCode::PageUp);
    assert_eq!(page.offset(), 23, "PgUp pages a bodyful");
    page.key(crossterm::event::KeyCode::Char('j'));
    assert_eq!(page.offset(), 22, "j returns one row");
    page.key(crossterm::event::KeyCode::End);
    assert_eq!(page.offset(), 0, "End snaps home");

    // THE FILTER'S WALK rides the horizontal twins: the cursor
    // circles the four boxes, the scroll seat never hears it.
    page.key(crossterm::event::KeyCode::Up);
    page.key(crossterm::event::KeyCode::Char('h'));
    assert_eq!(page.cursor(), ERROR_BOX, "h walks left, wrapping to Error");
    page.key(crossterm::event::KeyCode::Char('l'));
    page.key(crossterm::event::KeyCode::Char('l'));
    assert_eq!(
        page.cursor(),
        INFO_BOX,
        "l walks right, wrapping past Debug"
    );
    assert_eq!(page.offset(), 1, "the walk never moved the scroll seat");
    page.key(crossterm::event::KeyCode::PageDown);
    assert_eq!(page.offset(), 0, "PgDown saturates at the live edge");
}

/// THE WHEEL KEEPS THE RAW SIGN: the seat scrolls from the
/// bottom — wheel-up climbs toward the older lines, wheel-down
/// returns (the pane's own law).
#[test]
fn the_wheel_climbs_on_up_and_returns_on_down() {
    let mut page = LogPage::new(RingTee::new(8));
    page.wheel(3);
    assert_eq!(page.offset(), 3, "wheel-up climbs");
    page.wheel(-2);
    assert_eq!(page.offset(), 1, "wheel-down returns");
    page.wheel(-5);
    assert_eq!(page.offset(), 0, "the return saturates at the edge");
}

/// THE STRIP'S FACE: the page boots all four boxes checked (the
/// page unfiltered, exactly 145's face), each label wearing its
/// severity's own voice — Debug dim, Info the plain foreground,
/// Warning the transit yellow, Error the alarm red — and the
/// walked box speaking its seat as an UNDERLINE on the label's
/// own cells (no characters move for the seat).
#[test]
fn the_filter_boots_checked_and_the_boxes_wear_their_severity_voices() {
    let mut page = LogPage::new(RingTee::new(8));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            let area = frame.area();
            page.render(
                frame.buffer_mut(),
                area,
                None,
                None,
                false,
                &mut Vec::new(),
                &mut Vec::new(),
            );
        })
        .expect("the page renders");
    let screen = &frame.buffer;
    let row: String = (0..screen.area.width)
        .map(|x| screen[(x, 0)].symbol())
        .collect();

    assert!(
        row.starts_with("[x] Debug  [x] Info  [x] Warning  [x] Error"),
        "the strip boots all-checked in the user's order, no characters moved: {row:?}"
    );
    let debug_at = row.find("[x] Debug").expect("Debug's box") as u16;
    assert!(
        screen[(debug_at, 0)]
            .style()
            .add_modifier
            .contains(Modifier::UNDERLINED),
        "the walked box underlined"
    );
    assert!(
        screen[(debug_at, 0)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "Debug's label recedes dim under its underline"
    );

    let info_at = row.find("[x] Info").expect("Info's box");
    let info = row[..info_at].chars().count() as u16;
    assert_eq!(
        screen[(info, 0)].style().fg,
        Some(Color::Reset),
        "Info speaks the plain foreground (the terminal's own)"
    );
    assert!(
        !screen[(info, 0)]
            .style()
            .add_modifier
            .contains(Modifier::UNDERLINED),
        "the unwalked box stands plain"
    );
    assert!(
        !screen[(info, 0)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "Info is not dim"
    );

    let warn_at = row.find("[x] Warning").expect("Warning's box");
    let warn = row[..warn_at].chars().count() as u16;
    assert_eq!(
        screen[(warn, 0)].style().fg,
        Some(theme::warn()),
        "Warning speaks the transit yellow"
    );

    let error_at = row.find("[x] Error").expect("Error's box");
    let error = row[..error_at].chars().count() as u16;
    assert_eq!(
        screen[(error, 0)].style().fg,
        Some(theme::error()),
        "Error speaks the alarm red"
    );
}

/// THE WALK CIRCLES THE BOXES: the arrows wrap both ends (the
/// dialog walk's law) and space flips the walked box alone —
/// the walk and the toggle never touching the scroll seat, and
/// the strip's underline riding the walked box whole.
#[test]
fn the_walk_circles_the_boxes_and_space_flips_the_walked_one() {
    let mut page = LogPage::new(RingTee::new(8));
    assert_eq!(page.cursor(), DEBUG_BOX, "born on the first box");
    assert_eq!(page.boxes(), [true, true, true, true], "born all-checked");

    page.key(crossterm::event::KeyCode::Left);
    assert_eq!(page.cursor(), ERROR_BOX, "left wraps to the last box");
    page.key(crossterm::event::KeyCode::Left);
    assert_eq!(page.cursor(), WARNING_BOX);
    page.key(crossterm::event::KeyCode::Right);
    assert_eq!(page.cursor(), ERROR_BOX);
    page.key(crossterm::event::KeyCode::Right);
    assert_eq!(page.cursor(), DEBUG_BOX, "right wraps to the first box");
    page.key(crossterm::event::KeyCode::Right);
    assert_eq!(page.cursor(), INFO_BOX);

    // THE SEAT RIDES THE WALKED BOX: seated on Info, its label
    // carries the underline — the cells never moving — and the
    // older underline releases; walked on to Error, the seat moves
    // whole.
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    let (seated, screen) = page_of(&mut page, &mut terminal, None);
    let info_cell = seated[0].find("[x] Info").expect("Info's box") as u16;
    assert!(
        screen[(info_cell, 0)]
            .style()
            .add_modifier
            .contains(Modifier::UNDERLINED),
        "the underline rides the walked box: {:?}",
        seated[0]
    );
    page.key(crossterm::event::KeyCode::Right);
    page.key(crossterm::event::KeyCode::Right);
    let (far, far_screen) = page_of(&mut page, &mut terminal, None);
    let error_cell = far[0].find("[x] Error").expect("Error's box") as u16;
    let info_cell = far[0].find("[x] Info").expect("Info's box") as u16;
    assert!(
        far_screen[(error_cell, 0)]
            .style()
            .add_modifier
            .contains(Modifier::UNDERLINED),
        "the seat rides beside the walked box: {:?}",
        far[0]
    );
    assert!(
        !far_screen[(info_cell, 0)]
            .style()
            .add_modifier
            .contains(Modifier::UNDERLINED),
        "the older seat released: {:?}",
        far[0]
    );

    page.key(crossterm::event::KeyCode::Char(' '));
    assert_eq!(
        page.boxes(),
        [true, true, true, false],
        "the walked box alone flips"
    );
    page.key(crossterm::event::KeyCode::Char(' '));
    assert_eq!(page.boxes(), [true, true, true, true], "it returns");
    assert_eq!(
        page.offset(),
        0,
        "the walk and the toggle never touch the scroll seat"
    );
}

/// THE HOVER'S SIGHT: the pointer's box goes BOLD in the working
/// cyan — an unwalked box's bold waits out of view until the hover
/// calls it (the dialogs' law) — and on coincide the hover's
/// voices ride beside the walked box's underline.
#[test]
fn the_hover_bolds_the_pointed_box_in_cyan_and_rides_the_coincide() {
    let mut page = LogPage::new(RingTee::new(8));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    // The pointer on Info — unwalked: its label bolds in the cyan,
    // the walked Debug keeps its underline and its own voice.
    let (rows, screen) = page_of(&mut page, &mut terminal, Some(INFO_BOX));
    let info_cell = rows[0].find("[x] Info").expect("Info's box") as u16;
    let debug_cell = rows[0].find("[x] Debug").expect("Debug's box") as u16;
    assert_eq!(
        screen[(info_cell, 0)].style().fg,
        Some(theme::working()),
        "the hover's box speaks the working cyan"
    );
    assert!(
        screen[(info_cell, 0)]
            .style()
            .add_modifier
            .contains(Modifier::BOLD),
        "the hover's box bolds"
    );
    assert!(
        !screen[(info_cell, 0)]
            .style()
            .add_modifier
            .contains(Modifier::UNDERLINED),
        "the hover never seats the walk: {:?}",
        rows[0]
    );
    assert_ne!(
        screen[(debug_cell, 0)].style().fg,
        Some(theme::working()),
        "the walked box keeps its own voice"
    );
    assert!(
        !screen[(debug_cell, 0)]
            .style()
            .add_modifier
            .contains(Modifier::BOLD),
        "the unwalked hover never bolds the walk"
    );
    assert!(
        screen[(debug_cell, 0)]
            .style()
            .add_modifier
            .contains(Modifier::UNDERLINED),
        "the walk's underline stays"
    );

    // THE COINCIDE: the pointer on the walked box — the bold cyan
    // rides beside the underline.
    let (rows, screen) = page_of(&mut page, &mut terminal, Some(DEBUG_BOX));
    let at = rows[0].find("[x] Debug").expect("the coincident box") as u16;
    assert_eq!(
        screen[(at, 0)].style().fg,
        Some(theme::working()),
        "the hover's cyan wins the face on coincide: {:?}",
        rows[0]
    );
    let style = screen[(at, 0)].style().add_modifier;
    assert!(
        style.contains(Modifier::BOLD) && style.contains(Modifier::UNDERLINED),
        "the bold and the underline ride together"
    );
}

/// THE GATE AND THE RECORD: Debug's box hides DEBUG and TRACE
/// together (one verbose gate — the fifth severity rides its
/// box), Error's hides the alarm alone — and the ring keeps
/// every line through it all (the filter is view-only; hiding
/// at render never drops from the record).
#[test]
fn the_debug_box_gates_debug_and_trace_and_the_record_stays_whole() {
    let tee = RingTee::new(100);
    let mut page = LogPage::new(tee.clone());
    {
        let mut writer = tee.make_writer();
        writeln!(writer, "0 ERROR alarm row").expect("the ring accepts the line");
        writeln!(writer, "0 WARN caution row").expect("the ring accepts the line");
        writeln!(writer, "0 INFO common row").expect("the ring accepts the line");
        writeln!(writer, "0 DEBUG verbose row").expect("the ring accepts the line");
        writeln!(writer, "0 TRACE quiet row").expect("the ring accepts the line");
    }
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    let all = rows_of(&mut page, &mut terminal, None);
    for needle in [
        "alarm row",
        "caution row",
        "common row",
        "verbose row",
        "quiet row",
    ] {
        assert!(
            all[2..23].iter().any(|row| row.contains(needle)),
            "the unfiltered flood shows {needle:?}"
        );
    }

    // Error's box flips off: the alarm hides alone.
    page.key(crossterm::event::KeyCode::Right);
    page.key(crossterm::event::KeyCode::Right);
    page.key(crossterm::event::KeyCode::Right);
    page.key(crossterm::event::KeyCode::Char(' '));
    let no_error = rows_of(&mut page, &mut terminal, None);
    assert!(
        no_error[2..23].iter().all(|row| !row.contains("alarm row")),
        "the alarm hides: {:?}",
        &no_error[2..23]
    );
    assert!(
        no_error[2..23]
            .iter()
            .any(|row| row.contains("verbose row")),
        "Debug's flood stands untouched"
    );

    // Debug's box flips off: TRACE rides the gate — both hide
    // together, INFO standing.
    page.key(crossterm::event::KeyCode::Right); // wraps to Debug
    page.key(crossterm::event::KeyCode::Char(' '));
    let no_debug = rows_of(&mut page, &mut terminal, None);
    assert!(
        no_debug[2..23]
            .iter()
            .all(|row| !row.contains("verbose row") && !row.contains("quiet row")),
        "the verbose gate hides DEBUG and TRACE together: {:?}",
        &no_debug[2..23]
    );
    assert!(
        no_debug[2..23].iter().any(|row| row.contains("common row")),
        "INFO stands untouched"
    );

    // THE RECORD STAYS WHOLE through every flip — the filter
    // hides at render, it never drops a line.
    assert_eq!(tee.lines().len(), 5, "the ring keeps every line");

    // The flip back returns the flood without a reopen.
    page.key(crossterm::event::KeyCode::Char(' '));
    let back = rows_of(&mut page, &mut terminal, None);
    for needle in ["verbose row", "quiet row"] {
        assert!(
            back[2..23].iter().any(|row| row.contains(needle)),
            "the flood returns: {needle:?}"
        );
    }
}

/// THE PIN MEASURES THE FILTERED TRUTH: while a filter stands,
/// hidden landings add no rows below the detached window (the
/// seat grows by exactly the visible ones, the body standing
/// still), the gate hides the hidden lines at render — and the
/// clamp re-seats when a toggle shrinks or returns the flood.
#[test]
fn the_pin_measures_the_filtered_truth_while_a_filter_stands() {
    let tee = RingTee::new(100);
    let mut page = LogPage::new(tee.clone());
    {
        let mut writer = tee.make_writer();
        for i in 0..25 {
            writeln!(writer, "line {i:02}").expect("the ring accepts the line");
        }
    }
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    rows_of(&mut page, &mut terminal, None); // the open frame

    page.scroll_up(3);
    let pinned = rows_of(&mut page, &mut terminal, None);
    assert!(
        pinned[23].contains("history ↑ 3"),
        "the detached seat: {:?}",
        pinned[23]
    );

    // Debug's box flips off (the walk rides to Error first, its
    // flip a no-op on this INFO flood, then wraps on to Debug).
    page.key(crossterm::event::KeyCode::Right);
    page.key(crossterm::event::KeyCode::Right);
    page.key(crossterm::event::KeyCode::Right);
    page.key(crossterm::event::KeyCode::Char(' '));
    page.key(crossterm::event::KeyCode::Right);
    page.key(crossterm::event::KeyCode::Char(' '));
    assert_eq!(
        page.boxes(),
        [false, true, true, false],
        "Debug and Error stand flipped"
    );

    // Five land while detached: two the eye wants, three the
    // gate hides. The seat grows by exactly the visible two —
    // the hidden landings add no rows below the window.
    {
        let mut writer = tee.make_writer();
        writeln!(writer, "line 25").expect("the ring accepts the line");
        writeln!(writer, "0 DEBUG hidden one").expect("the ring accepts the line");
        writeln!(writer, "line 26").expect("the ring accepts the line");
        writeln!(writer, "0 DEBUG hidden two").expect("the ring accepts the line");
        writeln!(writer, "0 DEBUG hidden three").expect("the ring accepts the line");
    }
    let still = rows_of(&mut page, &mut terminal, None);
    assert!(
        still[23].contains("history ↑ 5"),
        "the seat grew by the visible landings alone: {:?}",
        still[23]
    );
    assert_eq!(
        &pinned[2..23] as &[String],
        &still[2..23],
        "the window's content stood still"
    );
    assert!(
        still[2..23].iter().all(|row| !row.contains("hidden one")),
        "the gate hides at render: {:?}",
        &still[2..23]
    );

    // The clamp re-seats: with Debug off the visible depth is
    // 27 rows, and a page past it lands there.
    page.scroll_up(1000);
    let narrowed = rows_of(&mut page, &mut terminal, None);
    assert!(
        narrowed[23].contains("history ↑ 6"),
        "the clamp seats on the filtered depth: 27 − 21: {:?}",
        narrowed[23]
    );

    // The flood's return re-seats the clamp deeper: the ceiling
    // grows with the visible truth.
    page.key(crossterm::event::KeyCode::Char(' ')); // Debug back on
    page.scroll_up(1000);
    let wider = rows_of(&mut page, &mut terminal, None);
    assert!(
        wider[23].contains("history ↑ 9"),
        "the clamp re-seats on the returned flood: 30 − 21: {:?}",
        wider[23]
    );
}

/// THE RECTS' HARVEST (the probe): the render's recorded boxes cover
/// exactly the cells the E2E points at — Info's rect swallows the
/// pointer's decoded cell, the strip's row rides the content band's
/// first row.
#[test]
fn the_harvested_rects_cover_the_painted_cells() {
    let mut page = LogPage::new(RingTee::new(8));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    let mut hits = Vec::new();
    terminal
        .draw(|frame| {
            let area = frame.area();
            page.render(
                frame.buffer_mut(),
                area,
                None,
                None,
                false,
                &mut Vec::new(),
                &mut hits,
            );
        })
        .expect("the page renders");
    let info = hits
        .iter()
        .find(|(_, index)| *index == 1)
        .expect("Info's rect");
    let covers = |column: u16, row: u16| {
        info.0.x <= column
            && column < info.0.x + info.0.width
            && info.0.y <= row
            && row < info.0.y + info.0.height
    };
    assert!(covers(16, 0), "the pointer's cell sits inside: {:?}", info);
    assert!(covers(11, 0) && covers(18, 0), "the whole group routes");
    assert!(!covers(10, 0), "the gap is not Info's");
}
