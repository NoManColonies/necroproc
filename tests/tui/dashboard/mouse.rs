//! The dashboard's mouse — the verb menu's clicks, split beside the
//! rest of the dashboard's E2Es (the house tests-file pattern; the
//! file law).

use super::*;

/// THE MOUSE'S HALF OF THE VERB MENU: a left click seats the cursor
/// (Enter proves the seat by opening the row's own glass), the right
/// click seats AND opens — the context menu on the clicked row with
/// zero keys; a modal owns the clicks as it owns the keys; the tree
/// half is click-inert.
#[test]
fn the_mouse_seats_the_cursor_and_the_right_button_opens_the_menu() {
    let dir = temp_dir("dashboard-mouse");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window (the menu E2E's fixture):
    // the two livers up, the crasher dead on schedule.
    post_json(&socket, "/pin", r#"{"names":["api","postgres","crasher"]}"#);
    for name in ["api", "postgres"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }
    wait_process(&socket, "crasher", |row| {
        row["state"].is_object() && !row["state"]["crashed"].is_null()
    });

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["[1] dashboard · [2] monitor: api"]);
    // The TABLE'S TRUTH before the rows are read for their seats: the
    // strip is chrome — it renders in the first frame, the table's
    // rows only with the first snapshot. Reading the seats before the
    // rows exist is a race under load; waiting on the rendered truth
    // is not.
    wait_tall(&captured, &["memory", "postgres", "crasher", "api"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE ROWS' SEATS (the screen never resizes): each name's
    // table-half row, SGR 1-based.
    let postgres_row = table_row_of(&captured, "postgres");
    let crasher_row = table_row_of(&captured, "crasher");
    let api_row = table_row_of(&captured, "api");

    // THE LEFT CLICK SEATS ONLY: postgres's row under the pointer —
    // no glass rises (a beat lets the loop answer; the absence after
    // it is the proof) — and Enter opens postgres's OWN verdict, the
    // seat's proof.
    click_at(&mut writer, 8, postgres_row);
    std::thread::sleep(Duration::from_millis(300));
    let screen = tall_screen(&captured);
    assert!(
        !screen.contains("╓ postgres "),
        "the left button never opens the glass: {screen:?}"
    );
    writer
        .write_all(b"\r")
        .expect("Enter opens the seated row's glass");
    wait_tall(
        &captured,
        &["╓ postgres ", "1 view output", "2 unpin", "4 restart"],
    );

    // THE SEAT: the glass rides ON the row that opened it — the
    // title's line is the seated row's own strip (the header + 1 +
    // the strip 4, scroll 0; read fresh so the tree's settle can't
    // stale the arithmetic).
    let lines: Vec<String> = tall_screen(&captured).lines().map(String::from).collect();
    let title_line = lines
        .iter()
        .position(|line| line.contains("╓ postgres "))
        .expect("the glass rose");
    let header = lines
        .iter()
        .position(|line| line.contains("memory"))
        .expect("the table header rules the bottom half");
    assert_eq!(
        title_line as u16,
        header as u16 + 5,
        "the glass seats at the row (the header + 1 + the strip): {lines:?}"
    );

    // A CLICK ON THE GLASS'S CHROME (the title border) is inert —
    // the menu holds.
    click_at(&mut writer, 40, postgres_row);
    std::thread::sleep(Duration::from_millis(300));
    let held = tall_screen(&captured);
    assert!(
        held.contains("╓ postgres "),
        "the glass's chrome is inert: {held:?}"
    );

    // THE ROW CLICK CHOOSES: `4 restart` under the pointer — the
    // cursor seats there and the verb fires QUIETLY (the walk speaks
    // in the tree; no dialog rides it). The glass closes behind the
    // choice; the wire concludes; the dialog's title absent after
    // the conclusion proves it never rose.
    click_at(&mut writer, 40, postgres_row + 4);
    wait_tall_gone(&captured, "╓ postgres ");
    wait_process(&socket, "postgres", |row| {
        row["state"] == "alive" && row["restarts"] == 1
    });
    let settled_screen = tall_screen(&captured);
    assert!(
        !settled_screen.contains("restart · postgres"),
        "the clicked verb walked quietly — no dialog ever rose: {settled_screen:?}"
    );

    // THE RIGHT CLICK OPENS DIRECTLY: crasher's row — the glass on
    // the clicked row, zero keys, the corpse's quartet with the
    // batch rite last, seated AT the clicked strip.
    right_click_at(&mut writer, 8, crasher_row);
    wait_tall(&captured, &["╓ crasher ", "5 revive"]);
    let lines: Vec<String> = tall_screen(&captured).lines().map(String::from).collect();
    let title_line = lines
        .iter()
        .position(|line| line.contains("╓ crasher "))
        .expect("the glass rose");
    // The crasher strip: 2 (name-sorted row 2, scroll 0) — the same
    // fresh-header arithmetic the first seat reads.
    let header = lines
        .iter()
        .position(|line| line.contains("memory"))
        .expect("the table header rules the bottom half");
    assert_eq!(
        title_line as u16,
        header as u16 + 3,
        "the glass seats at the clicked row (the header + 1 + the strip)"
    );

    // THE OUTSIDE CLICK DISMISSES: a right click on api's row — off
    // the glass — is Esc's mouse twin: the menu closes and the click
    // is CONSUMED (no second glass rose on api).
    right_click_at(&mut writer, 8, api_row);
    wait_tall_gone(&captured, "╓ crasher ");
    std::thread::sleep(Duration::from_millis(300));
    let after = tall_screen(&captured);
    assert!(
        !after.contains("╓ "),
        "the dismiss consumed the click: {after:?}"
    );

    // THE TREE IS CLICK-INERT: with the glass already dismissed, a
    // left press in the tree's glass seats nothing — Enter still
    // opens the seat the table holds (crasher, from the right click;
    // Enter follows the cursor, not the focus).
    click_at(&mut writer, 20, 5);
    std::thread::sleep(Duration::from_millis(300));
    let after_tree = tall_screen(&captured);
    assert!(
        !after_tree.contains("╓ "),
        "the tree click opens nothing: {after_tree:?}"
    );
    writer
        .write_all(b"\r")
        .expect("Enter on the table's still-held seat");
    wait_tall(&captured, &["╓ crasher "]);

    // The farewell: Esc first — the modal owns the keys, and `q`
    // under a live glass is swallowed.
    writer.write_all(b"\x1b").expect("Esc closes the glass");
    wait_tall_gone(&captured, "╓ crasher ");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE HOVER'S MARKS: pointer MOTION over a table row speaks the
/// seat at both ends — the gutter's `>` and the hover-end's `<` —
/// and motion off the rows clears the seat whole. Pure sight: no
/// glass rises, nothing seats (Enter still opens the seat the
/// keyboard holds, never the hover's).
#[test]
fn the_motion_marks_its_row_at_both_ends_and_clears_off_the_rows() {
    let dir = temp_dir("dashboard-hover");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window (the clicks' fixture).
    post_json(&socket, "/pin", r#"{"names":["api","postgres","crasher"]}"#);
    for name in ["api", "postgres"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }
    wait_process(&socket, "crasher", |row| {
        row["state"].is_object() && !row["state"]["crashed"].is_null()
    });

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["[1] dashboard · [2] monitor: api"]);
    // The TABLE'S TRUTH before the rows are read for their seats: the
    // strip is chrome — it renders in the first frame, the table's
    // rows only with the first snapshot. Reading the seats before the
    // rows exist is a race under load; waiting on the rendered truth
    // is not.
    wait_tall(&captured, &["memory", "postgres", "crasher", "api"]);

    let mut writer = master.take_writer().expect("take the pty writer");
    let postgres_row = table_row_of(&captured, "postgres");

    // THE MOTION MARKS: postgres's row under the pointer — its row
    // speaks the gutter's `>` (the unmarked pin beside it) and the
    // hover-end's `<`. Text-only proof (the colors live in the
    // buffer; the unit pins own them).
    move_at(&mut writer, 40, postgres_row);
    wait_tall(&captured, &[">*postgres"]);
    let screen = tall_screen(&captured);
    let lines: Vec<&str> = screen.lines().collect();
    let row = lines
        .iter()
        .find(|line| line.contains("postgres") && line.starts_with('>'))
        .expect("the hovered row");
    assert!(
        row.ends_with('<'),
        "the hover-end closes the hovered row: {row:?}"
    );

    // THE MOTION OFF THE ROWS CLEARS: the pointer over the tree
    // half (a row above the table's glass) — no gutter mark stands
    // anywhere in the table.
    move_at(&mut writer, 40, 5);
    let start = std::time::Instant::now();
    loop {
        let cleared = tall_screen(&captured);
        let lines: Vec<&str> = cleared.lines().collect();
        let none_marked = lines.iter().all(|line| !line.starts_with('>'));
        if none_marked {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the hover never cleared off the rows: {cleared:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // PURE SIGHT: the motion never seated anything — no glass rose,
    // and the keyboard's cursor still answers Enter (empty: nothing
    // was ever walked, Enter answers nothing — the proof is the
    // absence of any glass through the whole walk).
    assert!(
        !tall_screen(&captured).contains("╓ "),
        "the hover seats nothing: {screen:?}"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE HINTS ANSWER THE MOUSE: a click on a recorded hint leg fires
/// its keybind through the REAL dispatch — `L logs` opens the diary,
/// the diary's corner `esc close` closes it (the click rides inside
/// the glass, so the dismissal never sees it — the corner's own
/// work), and the grouped `tab/←/→ focus` leg's `→` cell fires its
/// OWN key (the boot's table half handing the arrows off). The
/// columns derive from the needles the screen itself speaks.
#[test]
fn the_hint_legs_answer_the_mouse() {
    let dir = temp_dir("dashboard-hints");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["[1] dashboard"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE FOOTER'S LEG, at the needle's own column: the dashboard
    // footer speaks ` L logs ` — its cell (SGR 1-based) is where the
    // click lands. THE COUNT IS IN CELLS: the palette law keeps every
    // glyph single-width, so counting CHARS to the needle counts
    // cells (a byte `find` would drift wide past the new grouped
    // leg's multibyte arrows).
    let footer_row = tall_screen(&captured).lines().count() as u16;
    let footer = tall_screen(&captured)
        .lines()
        .last()
        .expect("the footer row")
        .to_owned();
    let logs_col = footer.chars().take_while(|&ch| ch != 'L').count() as u16 + 1;

    // THE CLICK OPENS THE DIARY: the synthesized `L` rides the real
    // dispatch — the glass rises exactly as the key's press would
    // rise it, and the footer under it tells the diary's truth (the
    // lone toggle leg).
    click_at(&mut writer, logs_col, footer_row);
    wait_tall(&captured, &[" logging ", "esc close"]);

    // THE CORNER'S DISPATCH CLOSES IT: `esc close` right-aligned in
    // the glass's bottom border — a click on its cells fires Esc
    // through the same dispatch (the glass is under the click, so
    // the outside-dismissal never sees it).
    let screen = tall_screen(&captured);
    let corner_row = screen
        .lines()
        .position(|line| line.contains("esc close"))
        .expect("the diary's corner hint") as u16
        + 1;
    let corner_col = screen
        .lines()
        .find(|line| line.contains("esc close"))
        .and_then(|line| line.find("esc close"))
        .expect("the corner's column") as u16
        + 1;
    click_at(&mut writer, corner_col, corner_row);
    wait_tall_gone(&captured, " logging ");

    // THE FOCUS LEG'S ARROW CLICKS ITS OWN KEY: the grouped
    // `tab/←/→ focus` leg splits per key — the `→` cell fires the
    // synthesized Right and the focus answers: the boot's table
    // hands the arrows to the tree, the table's `↑/↓ select` leg
    // retiring whole (a hint only where the verb can work — the
    // flip's own needle, pinned at the landing below; the footer
    // keeps its one line; the slashes between the keys stay inert).
    wait_tall(&captured, &["↑/↓ select"]);
    let footer = tall_screen(&captured)
        .lines()
        .last()
        .expect("the footer row")
        .to_owned();
    let arrow_col = footer.chars().take_while(|&ch| ch != '→').count() as u16 + 1;
    click_at(&mut writer, arrow_col, footer_row);
    wait_tall_gone(&captured, "↑/↓ select");

    // The farewell: `q` quits, the reader joins, the daemon drops.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
