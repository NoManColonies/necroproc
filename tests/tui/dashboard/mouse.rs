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
/// its keybind through the REAL dispatch — `D debug` opens the diary,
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
    // footer speaks ` t theme ` — its cell (SGR 1-based) is where the
    // click lands. THE COUNT IS IN CELLS: the palette law keeps every
    // glyph single-width, so counting CHARS to the needle counts
    // cells (a byte `find` would drift wide past the grouped legs'
    // multibyte arrows).
    let footer_row = tall_screen(&captured).lines().count() as u16;
    let footer = tall_screen(&captured)
        .lines()
        .last()
        .expect("the footer row")
        .to_owned();
    let theme_col = footer.chars().count() as u16
        - footer.chars().rev().take_while(|&ch| ch != 't').count() as u16;

    // THE CLICK OPENS THE SELECTOR: the synthesized `t` rides the
    // real dispatch — the glass rises exactly as the key's press
    // would rise it, and the footer under it tells the toggleable
    // glass's truth (the lone toggle leg).
    click_at(&mut writer, theme_col, footer_row);
    wait_tall(&captured, &[" themes ", "esc close"]);

    // THE CORNER'S DISPATCH CLOSES IT: `esc close` right-aligned in
    // the glass's bottom border — a click on its cells fires Esc
    // through the same dispatch (the glass is under the click, so
    // the outside-dismissal never sees it).
    let screen = tall_screen(&captured);
    let corner_row = screen
        .lines()
        .position(|line| line.contains("esc close"))
        .expect("the selector's corner hint") as u16
        + 1;
    let corner_col = screen
        .lines()
        .find(|line| line.contains("esc close"))
        .and_then(|line| {
            let byte = line.find("esc close")?;
            Some(line[..byte].chars().count())
        })
        .expect("the corner's column") as u16
        + 1;
    click_at(&mut writer, corner_col, corner_row);
    wait_tall_gone(&captured, " themes ");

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

/// THE TITLE CLICK IS THE RAISE GESTURE: on the collapsed face a
/// left press on the tree's one-row strip hands the room to the tree
/// — the body Tab raises, raised by the mouse — the table retiring
/// to its strip; a press on the table's strip hands the room back.
/// The strip IS the half's rule (row 0 of its recorded area), the
/// titles otherwise chrome inert.
#[test]
fn the_title_click_raises_the_tree() {
    let dir = temp_dir("dashboard-titles");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: the livers up, the
    // crasher dead on schedule.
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
    } = spawn_tui(&dir, &[], &[]);
    wait_screen_at(&captured, 24, 80, "[1] dashboard · [2] monitor: api");

    // THE BOOT'S FACE: the table raised whole — the tree strip at row
    // 2, the table's rule at row 3, the header at row 4, the catalog
    // beneath, the nav leg on the half's bottom rule.
    let start = Instant::now();
    loop {
        let screen = screen_text_at(&captured, 24, 80);
        let lines: Vec<&str> = screen.lines().collect();
        let raised = lines.len() == 24
            && lines[2].contains(" tree ")
            && lines[3].contains(" processes ")
            && lines[4].contains("name")
            && lines[22].contains("↑/↓ select");
        if raised {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the short window never raised the table: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE STRIP CLICK: the tree's title row under the pointer — the
    // raise follows. The tree's body renders (the living story),
    // the table retires rule-only (the header gone, the nav leg with
    // it), its strip the face's last row.
    click_at(&mut writer, 6, 3);
    let start = Instant::now();
    loop {
        let screen = screen_text_at(&captured, 24, 80);
        let lines: Vec<&str> = screen.lines().collect();
        let raised = lines.len() == 24
            && lines[2].contains(" tree ")
            && (3..22).any(|row| lines[row].contains("● api"))
            && !lines.iter().any(|line| line.contains("preset state"))
            && lines[22].contains(" processes ")
            && !lines[22].contains("↑/↓");
        if raised {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the strip click never raised the tree: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE ROOM HANDS BACK: the table's strip now the click's target —
    // its rule at row 22, one press and the table is whole again
    // (header, catalog, the nav leg on its bottom rule).
    click_at(&mut writer, 6, 23);
    let start = Instant::now();
    loop {
        let screen = screen_text_at(&captured, 24, 80);
        let lines: Vec<&str> = screen.lines().collect();
        let raised = lines.len() == 24
            && lines[3].contains(" processes ")
            && lines[4].contains("name")
            && lines.iter().any(|line| line.contains("api"))
            && lines[22].contains("↑/↓ select");
        if raised {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the table's strip click never raised the table: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE STACKED TITLE CLICK MOVES THE FOCUS: a press on the tree's
/// strip hands the arrows over at any height — the table's nav leg
/// retires whole (a hint only where the verb can work) and the
/// tree's own needle answers its wheel. Focus by mouse: the same
/// raise the Tab cycle walks, aimed by the pointer.
#[test]
fn the_stacked_title_click_moves_the_focus() {
    let dir = temp_dir("dashboard-title-stack");
    let socket = dir.join("daemon.sock");
    let config = write_overflow_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // All thirty alive: the tree overflows its half at the 42-row
    // window, the wheel something to answer.
    let names: Vec<String> = (1..=30).map(|index| format!("p{index:02}")).collect();
    let pinned: Vec<String> = names.iter().map(|name| format!("\"{name}\"")).collect();
    post_json(
        &socket,
        "/pin",
        &format!("{{\"names\":[{}]}}", pinned.join(",")),
    );
    for name in &names {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["[1] dashboard", "p01"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE BOOT'S LEGS: the table owns the arrows, its own bottom rule
    // (the stacked half's, one row above the window's footer) speaks
    // the nav leg.
    wait_tall(&captured, &["↑/↓ select"]);

    // THE STRIP CLICK: the tree's title under the pointer — the
    // arrows move, the table's leg retires (no verb where the focus
    // is not), the face otherwise standing.
    click_at(&mut writer, 6, 3);
    wait_tall_gone(&captured, "↑/↓ select");

    // THE TREE'S OWN NEEDLE: one wheel notch over its body and the
    // strip's rule grows `↑ 3` — the focused half's scroll alive
    // under the same hand that moved the focus.
    wheel_at(&mut writer, 40, 6, false);
    let start = Instant::now();
    loop {
        let screen = tall_screen(&captured);
        let lines: Vec<&str> = screen.lines().collect();
        let needle = lines.len() == 42 && lines[2].contains(" tree ") && lines[2].contains("↑ 3");
        if needle {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the tree's needle never answered its wheel: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE TITLE'S HOVER MARK: the pointer resting on a rule row arms
/// that half's title cyan — the working color over the dim receding
/// and over the focus's bold alike (hover wins: cyan bold) — and the
/// mark retires the moment the pointer leaves the chrome. The style
/// probe reads the same replay the text decodes run.
#[test]
fn the_title_hover_marks_the_rule_cyan() {
    let dir = temp_dir("dashboard-title-hover");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window.
    post_json(&socket, "/pin", r#"{"names":["api","postgres","crasher"]}"#);
    for name in ["api", "postgres"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    // THE HEADER IN THE NEEDLES: "memory" rides the wait like the
    // wheel tests' lists — the page's frame reaches the pty in
    // chunks, and a needle set that omits the header can pass on a
    // prefix while the read below still misses it (the splash's dwell
    // once guaranteed the frame was whole).
    wait_tall(&captured, &["[1] dashboard", "postgres", "memory"]);

    // THE RULE CELLS: the tree's title rides the strip's row 2 (the
    // grammar's seat, column 4); the table's rule one row above its
    // header (read off the screen — the stack's arithmetic stable,
    // the read honest).
    let tree_title_row = 2;
    let tree_title_col = 4;
    let table_rule_row = tall_screen(&captured)
        .lines()
        .position(|line| line.contains("memory"))
        .expect("the table header rules the bottom half") as u16
        - 1;

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE RESTING TITLES: dim and bold carry no color — both cells
    // default before the pointer moves.
    assert_eq!(
        fg_at(&captured, 42, 80, tree_title_row, tree_title_col),
        crate::common::decode::Paint::Default,
        "the resting tree title carries no color"
    );
    assert_eq!(
        fg_at(&captured, 42, 80, table_rule_row, tree_title_col),
        crate::common::decode::Paint::Default,
        "the resting table title carries no color"
    );

    // THE MARK: the pointer on the tree's rule — cyan, over the dim.
    move_at(&mut writer, tree_title_col + 1, tree_title_row + 1);
    let start = Instant::now();
    loop {
        let marked = fg_at(&captured, 42, 80, tree_title_row, tree_title_col)
            == crate::common::decode::Paint::Idx(6);
        if marked {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the tree's title never marked cyan under the pointer"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // HOVER WINS ON THE FOCUSED RULE: the pointer onto the table's
    // rule — cyan bold there (the boot's focus keeping its bold
    // under the color) — and the tree's mark retired by the same
    // motion (theMoved arm's own clearing).
    move_at(&mut writer, tree_title_col + 1, table_rule_row + 1);
    let start = Instant::now();
    loop {
        let marked = fg_at(&captured, 42, 80, table_rule_row, tree_title_col)
            == crate::common::decode::Paint::Idx(6)
            && fg_at(&captured, 42, 80, tree_title_row, tree_title_col)
                == crate::common::decode::Paint::Default;
        if marked {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the table's title never marked cyan (or the tree's never \
             retired) — the Moved arm's own clearing missed"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SEATED HALF WHEELS THE CONTENT — NOTHING ELSE MOVES: with
/// api's row seated and the tree holding the arrows (its title
/// click), a wheel notch over the table is the FREE LOOK (item 109,
/// one law seated or not): the seat holds api, the view holds (the
/// five-row catalog fits whole), the nav leg STAYS retired — and
/// Enter under the tree's focus stays dead (108's inversion: the
/// wheel no longer walks, so nothing for it to answer). The keys
/// own the cursor: a click re-seats, and the arrows walk the seat.
#[test]
fn the_seated_half_wheels_the_content_and_the_keys_own_the_seat() {
    let dir = temp_dir("dashboard-seated-wheel");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: the two livers up, the
    // crasher dead on schedule.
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
    wait_tall(&captured, &["[1] dashboard", "postgres", "memory"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE TABLE'S GUTTER, read below the header (the tree names the
    // processes too; the search starts below the header's rule).
    let gutter_on = |captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>, name: &str| -> bool {
        let lines: Vec<String> = tall_screen(captured).lines().map(String::from).collect();
        let header = lines
            .iter()
            .position(|line| line.contains("memory"))
            .expect("the table header rules the bottom half");
        lines[header + 1..]
            .iter()
            .find(|line| line.contains(name))
            .is_some_and(|line| line.starts_with('>'))
    };

    // THE SEAT: a left click on api's row — the gutter lights, the
    // nav leg speaking (the boot's focus is the table's).
    let api_row = table_row_of(&captured, "api");
    click_at(&mut writer, 8, api_row);
    let start = Instant::now();
    loop {
        if gutter_on(&captured, "api") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the click never seated api: {:?}",
            tall_screen(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE TREE TAKES THE ARROWS: its title click — the table's nav
    // leg retires, the SEAT persisting (the title is chrome: it
    // moves the focus, nothing else).
    click_at(&mut writer, 6, 3);
    wait_tall_gone(&captured, "↑/↓ select");
    assert!(
        gutter_on(&captured, "api"),
        "the seat held through the focus move"
    );

    // THE WHEEL IS THE FREE LOOK — SEATED TOO: one notch down over
    // the table moves NOTHING but the offset, and the offset has
    // nowhere to go (the catalog fits the half whole): the seat
    // holds api (the old walk would have lit idler), the view
    // holds, and the nav leg STAYS retired. The sleep before the
    // assert: a poll can pass before a notch is consumed.
    wheel_at(&mut writer, 40, api_row, false);
    std::thread::sleep(Duration::from_millis(300));
    let screen = tall_screen(&captured);
    assert!(
        gutter_on(&captured, "api"),
        "the wheel moved the seat — the walk is retired: {screen:?}"
    );
    assert!(
        !screen.contains("↑/↓ select"),
        "the wheel carried the focus — the free look leaves it: {screen:?}"
    );
    writer
        .write_all(b"\r")
        .expect("Enter under the tree's focus");
    std::thread::sleep(Duration::from_millis(300));
    let screen = tall_screen(&captured);
    assert!(
        !screen.contains("╓ api ") && gutter_on(&captured, "api"),
        "Enter answered under a retired nav leg: {screen:?}"
    );

    // THE KEYS OWN THE CURSOR: a click re-seats and CARRIES THE
    // FOCUS (the nav leg returns), and the arrows walk the seat —
    // api → banisher, one row down the sorted catalog.
    click_at(&mut writer, 8, api_row);
    wait_tall(&captured, &["↑/↓ select"]);
    writer.write_all(b"\x1b[B").expect("arrow down");
    let start = Instant::now();
    loop {
        if gutter_on(&captured, "banisher") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the arrow never walked the seat to banisher: {:?}",
            tall_screen(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // The farewell: `q` (no glass rose to swallow it).
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
