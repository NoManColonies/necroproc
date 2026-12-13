//! The searchable catalog's E2Es — the table's live filter, the
//! caret riding the rule, the dropdown's composed title and its
//! ladder, and the `q`-types-never-quits law at the glass — split
//! beside the rest of the window E2Es (the house tests-file pattern;
//! the file law).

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
    wait_tall(&captured, &["· /|", "esc cancel · enter submit"]);

    // `id` filters live: only idler in the table region.
    writer.write_all(b"id").expect("type the query");
    wait_tall(&captured, &["· /id|"]);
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
    wait_tall(&captured, &["· /idq|"]);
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
    wait_tall(&captured, &["· /id|"]);
    let table = table_region(&tall_screen(&captured));
    assert!(table.contains("idler"), "the rows grew back: {table:?}");

    // Enter submits: the caret goes, the filter stands, the idle
    // legs return (`/ search` among them) and the standing value
    // speaks its undo — `esc clear` (the typing zeroed the cursor,
    // so the rule speaks the search pair whole).
    writer.write_all(b"\r").expect("submit the search");
    wait_tall_gone(&captured, "/id|");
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
        &["processes · api · /|", "esc cancel · enter submit"],
    );

    // `post` filters the rows live: the glass keeps only postgres.
    writer.write_all(b"post").expect("type the query");
    wait_tall(&captured, &["processes · api · /post|"]);
    wait_tall_gone(&captured, "banisher");

    // THE EMPTY RESULT: a query matching nothing — the glass at its
    // minimum (the regular corner's floor: title and mode legs sit
    // under it, the rows gone).
    writer.write_all(b"zzz").expect("type a dead query");
    wait_tall(&captured, &["processes · api · /postzzz|"]);

    // Backspace ×3 → "post"; Enter submits — the caret goes, the
    // idle legs return, the glass stays.
    writer
        .write_all(b"\x7f\x7f\x7f")
        .expect("backspace three times");
    wait_tall(&captured, &["processes · api · /post|"]);
    writer.write_all(b"\r").expect("submit the search");
    wait_tall_gone(&captured, "/post|");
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
    wait_tall(&captured, &["processes · api · /|"]);
    writer.write_all(b"api").expect("type the query");
    wait_tall(&captured, &["processes · api · /api|"]);
    writer.write_all(b"\x1b").expect("the fresh cancel");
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
