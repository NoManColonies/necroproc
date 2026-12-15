//! The searchable catalog's E2Es — the table's live filter, the
//! real cursor riding the rule, the dropdown's composed title and
//! its ladder, the dropdown's height floor under a query, and the
//! `q`-types-never-quits law at the glass — split beside the rest
//! of the window E2Es (the house tests-file pattern; the file law).

use std::io::Write as _;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The tall window's decode — the 42-row fixture family's own
/// geometry (the fixed 24×80 decode would garble a tall frame).
fn tall_screen(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>) -> String {
    screen_text_at(captured, 42, 80)
}

/// The needle poll at the tall geometry — [`wait_until`]'s own law.
fn wait_tall(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>, needles: &[&str]) {
    let start = Instant::now();
    loop {
        let screen = tall_screen(captured);
        if needles.iter().all(|needle| screen.contains(needle)) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the window never rendered {needles:?} — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The retirement poll at the tall geometry — [`wait_until_gone`]'s
/// own law.
fn wait_tall_gone(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>, needle: &str) {
    let start = Instant::now();
    loop {
        let screen = tall_screen(captured);
        if !screen.contains(needle) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "{needle:?} never left the screen: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// THE REAL CARET'S POLL at the tall geometry: the needle text on
/// screen AND the terminal's own cursor parked `offset` cells into
/// it — the painted text carries no glyph any more, the cursor IS
/// the caret (the app claims the cell at the frame's tail; ratatui
/// hides it every frame that claims none). The needle's first line
/// and the offset name the cell; the poll waits for both (a
/// mid-frame decode retries).
fn wait_tall_caret(
    captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    needle: &str,
    offset: u16,
) {
    let start = Instant::now();
    loop {
        let lines: Vec<String> = tall_screen(captured).lines().map(String::from).collect();
        let hit = lines.iter().position(|line| line.contains(needle));
        if let Some(hit) = hit {
            let seat = lines[hit]
                .char_indices()
                .position(|(i, _)| lines[hit][i..].starts_with(needle))
                .expect("the needle's char seat");
            if cursor_at(captured, 42, 80) == Some((hit as u16, seat as u16 + offset)) {
                return;
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the caret never landed in {needle:?} at +{offset} — screen: {:?}",
            tall_screen(captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The caret's retirement poll — the mode ended, the frame hid the
/// cursor ([`cursor_hidden_at`]'s own law).
fn wait_cursor_hidden(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>) {
    let start = Instant::now();
    loop {
        if cursor_hidden_at(captured, 42, 80) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the cursor never hid after the mode ended — screen: {:?}",
            tall_screen(captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The TABLE REGION: the rows below the header — the tree keeps its
/// own truth (a filtered row can legitimately live on both halves),
/// only the region tells them apart.
fn table_region(screen: &str) -> String {
    let header = screen
        .lines()
        .position(|line| line.contains("memory"))
        .expect("the table header rules the region");
    screen
        .lines()
        .skip(header + 1)
        .collect::<Vec<_>>()
        .join("\n")
}

/// THE TABLE'S MODE: `/` opens — the caret in the rule, the mode's
/// two legs on the bottom rule, the idle legs gone — `id` filters
/// live, `q` types (never quits), the empty query renders the bare
/// body, Backspace grows the rows back, Enter submits (the caret
/// goes, the filter and the idle legs stand), and the outside esc
/// clears with the empty esc staying unmapped.
#[test]
fn the_table_search_filters_live_and_the_ladder_rolls() {
    let dir = temp_dir("search-table");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: the pin summons the
    // livers, the liveness waits (the tree keeps every alive row
    // whatever the table filters).
    post_json(&socket, "/pin", r#"{"names":["api","postgres","idler"]}"#);
    for name in ["api", "postgres", "idler"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["[1] dashboard · [2] monitor: api"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // `/` opens the mode: the caret rides the table rule's info slot
    // and the bottom rule speaks the mode's two verbs — the idle
    // legs hidden whole.
    writer.write_all(b"/").expect("open the mode");
    wait_tall(&captured, &["· /", "esc cancel · enter submit"]);
    wait_tall_caret(&captured, "· /", 3);

    // `id` filters live: only idler in the table region.
    writer.write_all(b"id").expect("type the query");
    wait_tall_caret(&captured, "· /id", 5);
    let table = table_region(&tall_screen(&captured));
    assert!(
        table.contains("idler"),
        "the match keeps its row: {table:?}"
    );
    assert!(
        !table.contains("postgres") && !table.contains("banisher"),
        "the narrowed set hides the rest: {table:?}"
    );

    // `q` types — the query "idq" matches nothing and the body goes
    // bare (the header stands), the window very much alive.
    writer.write_all(b"q").expect("type q into the mode");
    wait_tall_caret(&captured, "· /idq", 6);
    let table = table_region(&tall_screen(&captured));
    assert!(
        !table.contains("idler"),
        "the empty result renders empty: {table:?}"
    );
    assert!(
        child.try_wait().expect("the window polls").is_none(),
        "`q` typed, never quit"
    );

    // Backspace pops the `q`: the rows grow back.
    writer.write_all(b"\x7f").expect("backspace");
    wait_tall_caret(&captured, "· /id", 5);
    let table = table_region(&tall_screen(&captured));
    assert!(table.contains("idler"), "the rows grew back: {table:?}");

    // THE INPUT'S OWN ARROWS: Left walks the caret INTO the query
    // (the paint holds — the cursor is the caret) and the next char
    // inserts there.
    writer.write_all(b"\x1b[D").expect("left arrow");
    wait_tall_caret(&captured, "· /id", 4);
    writer.write_all(b"k").expect("insert at the caret");
    wait_tall_caret(&captured, "· /ikd", 5);
    let table = table_region(&tall_screen(&captured));
    assert!(
        !table.contains("idler"),
        "the inserted-at-the-caret query filters: {table:?}"
    );

    // Backspace eats BEFORE the caret: the 'k' goes, "id" stands.
    writer.write_all(b"\x7f").expect("backspace");
    wait_tall_caret(&captured, "· /id", 4);
    writer.write_all(b"\x1b[C").expect("right arrow");
    wait_tall_caret(&captured, "· /id", 5);

    // Enter submits: the caret goes, the filter stands, the idle
    // legs return (`/ search` among them) and the standing value
    // speaks its undo — `esc clear` (the typing zeroed the cursor,
    // so the rule speaks the search pair whole).
    writer.write_all(b"\r").expect("submit the search");
    wait_cursor_hidden(&captured);
    wait_tall(&captured, &["· /id", "↑/↓ select · / search · esc clear"]);

    // THE LADDER: the outside esc clears the standing search; the
    // empty esc stays the old unmapped key — the window lives.
    writer
        .write_all(b"\x1b")
        .expect("esc clears the standing search");
    wait_tall_gone(&captured, "· /id");
    writer.write_all(b"\x1b").expect("the empty esc");
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        child.try_wait().expect("the window polls").is_none(),
        "the empty esc stayed unmapped — the window lives"
    );
    wait_tall(&captured, &["[1] dashboard · [2] monitor: api"]);

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DROPDOWN'S MODE: `/` opens on the glass — the composed title
/// grows with the input, the mode's legs replace the corner's — the
/// rows filter live, the fresh cancel keeps the glass (the legs
/// return), the next esc closes, and the standing ladder rides
/// clear-then-close after a submit.
#[test]
fn the_dropdown_search_rides_the_title_and_the_ladder() {
    let dir = temp_dir("search-dropdown");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window.
    post_json(&socket, "/pin", r#"{"names":["api","postgres","idler"]}"#);
    for name in ["api", "postgres", "idler"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["[1] dashboard · [2] monitor: api"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // The monitor tab, then the glass.
    writer.write_all(b"2").expect("the monitor tab");
    wait_tall(&captured, &["[2] monitor: api"]);
    writer.write_all(b"\t").expect("the glass rises");
    wait_tall(&captured, &["processes · api"]);

    // `/` opens the mode over the glass: the composed title grows,
    // the corner speaks the mode's two verbs (the idle legs gone).
    writer.write_all(b"/").expect("open the mode");
    wait_tall(
        &captured,
        &["processes · api · /", "esc cancel · enter submit"],
    );
    wait_tall_caret(&captured, "api · /", 7);

    // `post` filters the rows live: the glass keeps only postgres.
    writer.write_all(b"post").expect("type the query");
    wait_tall_caret(&captured, "api · /post", 11);
    wait_tall_gone(&captured, "banisher");

    // THE EMPTY RESULT: a query matching nothing — the glass holds
    // the catalog's own height (the height floor: title and mode
    // legs sit under it, the rows gone bare).
    writer.write_all(b"zzz").expect("type a dead query");
    wait_tall_caret(&captured, "api · /postzzz", 14);

    // Backspace ×3 → "post"; Enter submits — the caret goes, the
    // idle legs return, the glass stays.
    writer
        .write_all(b"\x7f\x7f\x7f")
        .expect("backspace three times");
    wait_tall_caret(&captured, "api · /post", 11);
    writer.write_all(b"\r").expect("submit the search");
    wait_cursor_hidden(&captured);
    wait_tall(
        &captured,
        &["processes · api · /post", "select · esc clear"],
    );

    // THE STANDING LADDER: the first esc clears (the glass stays,
    // the corner returns to `esc close`), the second closes.
    writer
        .write_all(b"\x1b")
        .expect("esc clears the standing search");
    wait_tall_gone(&captured, "· /post");
    wait_tall(&captured, &["processes · api", "select · esc close"]);
    writer.write_all(b"\x1b").expect("esc closes the glass");
    wait_tall_gone(&captured, "processes · api");

    // THE FRESH LADDER: reopen, type, esc — the cancel exits AND
    // clears (the caret gone, the glass up, the idle legs back) —
    // and the next esc closes.
    writer.write_all(b"\t").expect("the glass rises again");
    wait_tall(&captured, &["processes · api"]);
    writer.write_all(b"/").expect("open the mode");
    wait_tall_caret(&captured, "api · /", 7);
    writer.write_all(b"api").expect("type the query");
    wait_tall_caret(&captured, "api · /api", 10);
    writer.write_all(b"\x1b").expect("the fresh cancel");
    wait_cursor_hidden(&captured);
    wait_tall_gone(&captured, "· /api");
    wait_tall(&captured, &["↑/↓ select"]);
    writer.write_all(b"\x1b").expect("esc closes the glass");
    wait_tall_gone(&captured, "processes · api");
    assert!(
        child.try_wait().expect("the window polls").is_none(),
        "the ladder never quit the window"
    );

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The tall window's line-row twin — [`line_row_of`]'s own law at
/// the tall geometry (the shared helper decodes the fixed 24×80 and
/// would garble a tall frame): the screen row (1-based) of the
/// FIRST line containing `needle`.
fn tall_line_row_of(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>, needle: &str) -> u16 {
    let lines: Vec<String> = tall_screen(captured).lines().map(String::from).collect();
    let hit = lines
        .iter()
        .position(|line| line.contains(needle))
        .expect("the needle on screen");
    (hit as u16) + 1
}

/// The glass's INNER SPAN: the columns between the top rail's two
/// corner glyphs (U+2553 and U+2556, read by code point, never
/// typed), located on the title's row. A body line's span is that
/// row's chars across the span.
fn inner_span(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>) -> (usize, usize) {
    let lines: Vec<String> = tall_screen(captured).lines().map(String::from).collect();
    let title_row = lines
        .iter()
        .find(|line| line.contains('\u{2553}'))
        .expect("the top rail");
    let start = title_row
        .chars()
        .position(|c| c == '\u{2553}')
        .expect("the left corner")
        + 1;
    let end = title_row
        .chars()
        .position(|c| c == '\u{2556}')
        .expect("the right corner");
    (start, end)
}

/// A screen line's chars across the glass's inner span.
fn span_of_line(line: &str, span: (usize, usize)) -> String {
    line.chars()
        .skip(span.0)
        .take(span.1.saturating_sub(span.0))
        .collect()
}

/// THE DROPDOWN HOLDS ITS HEIGHT UNDER A QUERY: the glass keeps the
/// catalog's own seven rows whatever the query narrows — the top
/// rail and the corner six apart at idle, at the open, under `post`
/// (the first body line names postgres, the four under it bare),
/// under a query matching nothing (all five bare), submitted — and
/// a click on a held row seats nothing; Enter fires the standing
/// choice.
#[test]
fn the_dropdown_holds_its_height_under_a_query() {
    let dir = temp_dir("search-dropdown-floor");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window.
    post_json(&socket, "/pin", r#"{"names":["api","postgres","idler"]}"#);
    for name in ["api", "postgres", "idler"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["[1] dashboard · [2] monitor: api"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // The monitor tab, then the glass.
    writer.write_all(b"2").expect("the monitor tab");
    wait_tall(&captured, &["[2] monitor: api"]);
    writer.write_all(b"\t").expect("the glass rises");
    wait_tall(&captured, &["processes · api"]);

    // IDLE: the title's row and the corner's row sit SIX apart —
    // the catalog's own seven rows (five processes over the mixed
    // world).
    let title_row = tall_line_row_of(&captured, "processes · api");
    let corner_row = tall_line_row_of(&captured, "enter select · esc close");
    assert_eq!(corner_row - title_row, 6, "the idle glass holds seven rows");
    let span = inner_span(&captured);

    // `/` OPENS: the mode's corner, both rails holding.
    writer.write_all(b"/").expect("open the mode");
    wait_tall(&captured, &["esc cancel · enter submit"]);
    assert_eq!(
        tall_line_row_of(&captured, "processes · api"),
        title_row,
        "the title holds at the open"
    );
    assert_eq!(
        tall_line_row_of(&captured, "esc cancel · enter submit"),
        corner_row,
        "the corner holds at the open"
    );

    // UNDER `post`: the first body line names postgres, the FOUR
    // under it trim empty — the room the dropped rows leave stays
    // inside the glass.
    writer.write_all(b"post").expect("type the query");
    wait_tall_caret(&captured, "api · /post", 11);
    let lines: Vec<String> = tall_screen(&captured).lines().map(String::from).collect();
    assert!(
        span_of_line(&lines[(title_row + 1) as usize - 1], span)
            .trim()
            .contains("postgres"),
        "the survivor names postgres"
    );
    for offset in 2..=5 {
        assert!(
            span_of_line(&lines[(title_row + offset) as usize - 1], span)
                .trim()
                .is_empty(),
            "the held row {offset} is bare"
        );
    }
    assert_eq!(
        tall_line_row_of(&captured, "esc cancel · enter submit"),
        corner_row,
        "the corner holds under the query"
    );

    // `zzz` APPENDED: the query matches nothing — all five spans
    // bare, the glass exactly where it stood.
    writer.write_all(b"zzz").expect("type a dead query");
    wait_tall_caret(&captured, "api · /postzzz", 14);
    let lines: Vec<String> = tall_screen(&captured).lines().map(String::from).collect();
    for offset in 1..=5 {
        assert!(
            span_of_line(&lines[(title_row + offset) as usize - 1], span)
                .trim()
                .is_empty(),
            "the empty result's row {offset} is bare"
        );
    }
    assert_eq!(
        tall_line_row_of(&captured, "esc cancel · enter submit"),
        corner_row,
        "the corner holds under the empty result"
    );

    // BACKSPACE ×3, ENTER: the caret goes, the standing corner
    // speaks the clear — the rails never moved.
    writer
        .write_all(b"\x7f\x7f\x7f")
        .expect("backspace three times");
    writer.write_all(b"\r").expect("submit the search");
    wait_cursor_hidden(&captured);
    wait_tall(&captured, &["· /post", "select · esc clear"]);
    assert_eq!(
        tall_line_row_of(&captured, "select · esc clear"),
        corner_row,
        "the corner holds submitted"
    );

    // THE HELD ROW IS INERT: a click three rows under the one
    // survivor — inside the glass, on held rows — seats nothing and
    // dismisses nothing. The title, the rails and the survivor all
    // stand.
    click_at(&mut writer, 40, title_row + 4);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(
        tall_line_row_of(&captured, "processes · api · /post"),
        title_row,
        "the title still stands"
    );
    assert_eq!(
        tall_line_row_of(&captured, "select · esc clear"),
        corner_row,
        "the rails still hold"
    );
    let lines: Vec<String> = tall_screen(&captured).lines().map(String::from).collect();
    assert!(
        span_of_line(&lines[(title_row + 1) as usize - 1], span)
            .trim()
            .contains("postgres"),
        "the survivor still names postgres"
    );

    // ENTER fires the STANDING choice: postgres monitored, the
    // glass gone.
    writer.write_all(b"\r").expect("fire the standing choice");
    wait_tall(&captured, &["[2] monitor: postgres"]);
    wait_tall_gone(&captured, "processes · api");

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE ARROWS BELONG TO THE SEARCH INPUT: while the mode edits,
/// Up/Down are swallowed — the seated choice waits for the mode to
/// end (banisher seated mode-off, one Down in the mode, then the two
/// Enters, still fires banisher — today's walk would have taken
/// crasher) — and Left/Right walk the caret through the typed text,
/// the cursor riding INSIDE the query (the paint holds), the next
/// char inserting there.
#[test]
fn the_arrows_edit_the_search_input() {
    let dir = temp_dir("search-arrows");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window.
    post_json(&socket, "/pin", r#"{"names":["api","postgres","idler"]}"#);
    for name in ["api", "postgres", "idler"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["[1] dashboard · [2] monitor: api"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // The monitor tab, then the glass. ONE Down with the mode OFF
    // seats postgres (the walk's own) — the mode's Down next must
    // NOT move it further.
    writer.write_all(b"2").expect("the monitor tab");
    wait_tall(&captured, &["[2] monitor: api"]);
    writer.write_all(b"\t").expect("the glass rises");
    wait_tall(&captured, &["processes · api"]);
    writer.write_all(b"\x1b[B").expect("seat postgres");
    writer.write_all(b"/").expect("open the mode");
    wait_tall_caret(&captured, "api · /", 7);

    // THE SWALLOW: one Down while the mode edits moves nothing —
    // the submit, then the fire, lands on the SEATED choice
    // (banisher, the live catalog's alphabetical neighbor; today's
    // walk would have taken crasher).
    writer.write_all(b"\x1b[B").expect("down arrow");
    writer.write_all(b"\r").expect("submit the empty mode");
    wait_tall(&captured, &["select · esc close"]);
    writer.write_all(b"\r").expect("fire the seated choice");
    wait_tall(&captured, &["[2] monitor: banisher"]);
    wait_tall_gone(&captured, "processes · api");

    // THE CARET: reopen (the monitor now speaks postgres), type
    // `pst` (postgres alone), walk the caret back two — the glyph
    // rides INSIDE the query — and the next char inserts there.
    writer.write_all(b"\t").expect("the glass rises again");
    wait_tall(&captured, &["processes · banisher"]);
    writer.write_all(b"/").expect("open the mode");
    wait_tall_caret(&captured, "banisher · /", 12);
    writer.write_all(b"pst").expect("type the query");
    wait_tall_caret(&captured, "banisher · /pst", 15);
    writer.write_all(b"\x1b[D\x1b[D").expect("left arrows");
    wait_tall_caret(&captured, "banisher · /pst", 13);
    writer.write_all(b"o").expect("insert at the caret");
    wait_tall_caret(&captured, "banisher · /post", 14);
    wait_tall(&captured, &["postgres"]);

    // The submit, then the fire: postgres monitored, the glass gone.
    writer.write_all(b"\r").expect("submit the query");
    wait_cursor_hidden(&captured);
    wait_tall(&captured, &["· /post", "select · esc clear"]);
    writer.write_all(b"\r").expect("fire the standing choice");
    wait_tall(&captured, &["[2] monitor: postgres"]);
    wait_tall_gone(&captured, "processes · api");

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
