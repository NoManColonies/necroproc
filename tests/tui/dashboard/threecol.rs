//! The dashboard's three-column face under a REAL wide pty: past 180
//! columns the panels lay out side by side (sidebar · tree · table,
//! left to right, the tree│table seam between), and the pointer
//! routes by column — the wheel turns the pane UNDER THE CURSOR
//! alone (the tree's notch leaves the table, the table's leaves the
//! tree, the sidebar's bleeds nowhere), the click's seat rides the
//! table's hit-test at its new address.

use std::time::Duration;
use std::time::Instant;

use super::*;

/// The window's geometry under test: 14 rows — strip, horde row,
/// eleven rows of content, footer — and 200 columns, the gate's
/// arithmetic landing the sidebar on its floored 18 grown across its
/// retired seam's cell (the overflow world has no categories; the
/// column rides 0..19 seamless), the tree the floor half (19..109),
/// the surviving seam at 109, the table the ceiling (110..200).
const ROWS: u16 = 14;
const COLS: u16 = 200;
const TREE_FROM: usize = 19;
const TREE_TO: usize = 109;
const TABLE_FROM: usize = 110;

/// The screen decoded into the three columns' bands — rows aligned,
/// the sidebar's band through its retired seam's cell (the column's
/// own air now), the tree's at its edge, the surviving seam's cell
/// cut between tree and table (the bands are disjoint, so a needle
/// in one band is that pane's alone).
fn columns_of(
    captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let lines: Vec<String> = screen_text_at(captured, ROWS, COLS)
        .lines()
        .map(String::from)
        .collect();
    let band = |from: usize, to: usize| -> Vec<String> {
        lines
            .iter()
            .map(|line| line.chars().skip(from).take(to - from).collect())
            .collect()
    };
    (
        band(0, TREE_FROM),
        band(TREE_FROM, TREE_TO),
        band(TABLE_FROM, COLS as usize),
    )
}

/// The band's first process row — the pane's top row once the pane
/// overflows. THE CHROME RIDES EVERY BAND (a column split keeps the
/// screen's rows): the strip names the monitor's aim — `p01` itself —
/// so the search skips the chrome rows (strip, horde, rules) and
/// reads the body alone.
fn first_row(band: &[String]) -> String {
    band.iter()
        .skip(3)
        .find(|line| line.contains("p0"))
        .cloned()
        .expect("the pane's first process row")
}

/// The screen row (1-based, the SGR mouse's coordinates) of the
/// table's row naming `needle` — searched in the TABLE BAND alone:
/// the three columns share the screen's rows, and an overflowing
/// tree names the same processes beside the table (a whole-line
/// search would find the tree's row and seat one high).
fn table_row_of(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>, needle: &str) -> u16 {
    let (_sidebar, _tree, table) = columns_of(captured);
    let header = table
        .iter()
        .position(|line| line.contains("memory"))
        .expect("the table header rules the right band");
    let hit = header
        + 1
        + table[header + 1..]
            .iter()
            .position(|line| line.contains(needle))
            .expect("the row in the table band");
    (hit as u16) + 1
}

/// Poll the decode until `check` holds for the three bands.
fn wait_columns(
    captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    check: impl Fn(&[String], &[String], &[String]) -> bool,
    why: &'static str,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let start = Instant::now();
    loop {
        let (sidebar, tree, table) = columns_of(captured);
        if check(&sidebar, &tree, &table) {
            return (sidebar, tree, table);
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{why} — screen so far: {:?}",
            screen_text_at(captured, ROWS, COLS)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// THE THREE COLUMNS ROUTE THE POINTER COLUMN BY COLUMN: the wide
/// glass lays the three panes side by side; the wheel over the tree
/// turns the tree alone, the wheel over the table turns the table
/// alone, the wheel over the sidebar bleeds nowhere; a click on a
/// table row in the far band seats the cursor through the same
/// hit-test the stacked face speaks.
#[test]
fn the_three_columns_route_the_pointer_column_by_column() {
    let dir = temp_dir("dashboard-threecol");
    let socket = dir.join("daemon.sock");
    let config = write_overflow_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // All fourteen alive: the tree holds fourteen rows — past any
    // column's glass at this height — and the table fourteen under
    // its header.
    let names: Vec<String> = (1..=14).map(|index| format!("p{index:02}")).collect();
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
    } = spawn_tui_at(&dir, ROWS, COLS, &[], &[]);
    wait_screen_at(&captured, ROWS, COLS, "[1] dashboard");

    // THE LAYOUT: three panes side by side — the sidebar's rule in
    // the left band, the tree's rule in the middle, the table's
    // header at the right, the seams riding the body rows between.
    let (sidebar, tree, table) = wait_columns(
        &captured,
        |sidebar, tree, table| {
            sidebar.iter().any(|line| line.contains("    categories"))
                && tree.iter().any(|line| line.contains(" tree "))
                && table.iter().any(|line| line.contains("memory"))
        },
        "the three panes never laid out side by side",
    );
    assert!(
        table
            .iter()
            .any(|line| line.contains("memory") && line.trim_end().ends_with("disk"))
    );
    assert!(
        first_row(&tree).contains("p01"),
        "the tree opens on its first row: {tree:?}"
    );
    assert!(
        first_row(&table).contains("p01"),
        "the table opens on its first row: {table:?}"
    );
    assert!(
        sidebar.iter().any(|line| line.contains("<no filter>")),
        "the category-less registry leaves the column its one row: {sidebar:?}"
    );
    let raw = screen_text_at(&captured, ROWS, COLS);
    for line in raw.lines().take(ROWS as usize).skip(3).take(8) {
        assert_ne!(
            line.chars().nth(18),
            Some('│'),
            "the sidebar's seam retired: {line:?}"
        );
        assert_eq!(
            line.chars().nth(109).expect("the seam cell"),
            '│',
            "the tree│table seam rides the body rows: {line:?}"
        );
    }

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE WHEEL OVER THE TABLE: one notch — the table turns (its
    // bottom rule grows the needle, its first row becomes p04), the
    // tree holds. (The wheels ride FIRST — no cursor seated anywhere,
    // so the ensure-visible settle has nothing to drag.)
    wheel_at(&mut writer, 160, 6, false);
    wait_columns(
        &captured,
        |_sidebar, tree, table| {
            table.iter().any(|line| line.contains("↑ 3"))
                && first_row(table).contains("p04")
                && first_row(tree).contains("p01")
                && !tree.iter().any(|line| line.contains("↑ 3"))
        },
        "the table's notch never turned the table alone",
    );

    // THE WHEEL OVER THE TREE: one notch — the tree turns (the
    // footer grows the needle, its first row becomes p03), the table
    // holds. (The tree no longer holds the boot focus — the flip
    // seats the table — so its rule speaks the needle alone; the
    // scroll pair rides the focus, the hint's own law.)
    wheel_at(&mut writer, 60, 6, false);
    wait_columns(
        &captured,
        |_sidebar, tree, table| {
            tree[12].contains("↑ 3")
                && !tree[12].contains("↑/↓ scroll")
                && !tree[2].contains("↑ 3")
                && first_row(tree).contains("p03")
                && first_row(table).contains("p04")
                && !table.iter().any(|line| line.contains("↑ 6"))
        },
        "the tree's notch never turned the tree alone",
    );

    // THE CLICK'S SEAT: a press on p05's row in the FAR band (the
    // table's scrolled view holds it) seats the cursor through the
    // table's hit-test — the gutter speaks.
    let row = table_row_of(&captured, "p05");
    click_at(&mut writer, 160, row);
    wait_columns(
        &captured,
        |_sidebar, _tree, table| {
            table
                .iter()
                .skip(3)
                .find(|line| line.contains("p05"))
                .is_some_and(|line| line.trim_start().starts_with('>'))
        },
        "the far-band click never seated the cursor",
    );

    // THE WHEEL OVER THE SIDEBAR: the one-row column cannot scroll,
    // and the notch must bleed NOWHERE — after a settle window both
    // panes hold their exact state. The table's exact state is the
    // CLICK'S OWN SEAT (item 109: the mouse never drags the view to
    // the cursor — the keys do): the click seated p05 where it
    // painted, the window holding the tree-wheel's scroll 3 (head
    // p04) — no margin shift, the old law's drag retired. The notch
    // itself moved neither pane.
    wheel_at(&mut writer, 6, 6, false);
    std::thread::sleep(Duration::from_millis(400));
    let (_sidebar, tree, table) = columns_of(&captured);
    assert!(
        tree.iter().any(|line| line.contains("↑ 3")) && first_row(&tree).contains("p03"),
        "the sidebar's notch bled into the tree: {tree:?}"
    );
    assert!(
        table.iter().any(|line| line.contains("↑ 3"))
            && first_row(&table).contains("p04")
            && table
                .iter()
                .skip(3)
                .find(|line| line.contains("p05"))
                .is_some_and(|line| line.trim_start().starts_with('>')),
        "the sidebar's notch bled into the table: {table:?}"
    );

    // The farewell: `q` quits, the reader joins, the daemon drops.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE HOVER STOPS AT ITS GLASS IN THE THREE COLUMNS: the panes
/// share screen rows — the row axis alone would let the pointer
/// resting in the TREE's band keep the TABLE's mark lit. The
/// table's own band marks its row; the tree's band, on the very
/// same screen row, blanks it (the hit-test's x gate — the bare
/// body inherits it, any future layout for free).
#[test]
fn the_hover_stops_at_its_glass_in_the_three_columns() {
    let dir = temp_dir("threecol-hover");
    let socket = dir.join("daemon.sock");
    let config = write_overflow_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // All fourteen alive: both body panes overflow their glasses at
    // this height, every screen row shared by tree and table.
    let names: Vec<String> = (1..=14).map(|index| format!("p{index:02}")).collect();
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
    } = spawn_tui_at(&dir, ROWS, COLS, &[], &[]);
    wait_screen_at(&captured, ROWS, COLS, "[1] dashboard");
    wait_columns(
        &captured,
        |sidebar, tree, table| {
            sidebar.iter().any(|line| line.contains("    categories"))
                && tree.iter().any(|line| line.contains(" tree "))
                && table.iter().any(|line| line.contains("memory"))
        },
        "the three panes never laid out side by side",
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE TABLE'S OWN BAND MARKS: p05's row under the pointer at the
    // far band — the gutter speaks (the positive control: the
    // harness sends the hover and the table answers it).
    let row = table_row_of(&captured, "p05");
    move_at(&mut writer, 160, row);
    wait_columns(
        &captured,
        |_sidebar, _tree, table| {
            table
                .iter()
                .skip(3)
                .find(|line| line.contains("p05"))
                .is_some_and(|line| line.trim_start().starts_with('>'))
        },
        "the table's own band never marked its row",
    );

    // THE TREE'S BAND, THE SAME SCREEN ROW, BLANKS IT: the pointer
    // moves to the tree's column — the panes share the row, and the
    // row axis alone would keep the table's mark standing here.
    move_at(&mut writer, 60, row);
    let start = Instant::now();
    loop {
        let (_sidebar, _tree, table) = columns_of(&captured);
        let clear = table
            .iter()
            .skip(3)
            .all(|line| !line.trim_start().starts_with('>'));
        if clear {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the tree-band motion never cleared the table's hover: {:?}",
            screen_text_at(&captured, ROWS, COLS)
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // PURE SIGHT both ways: the hover never seated — no menu glass
    // rose through the whole walk.
    assert!(
        !screen_text_at(&captured, ROWS, COLS).contains("╓ "),
        "the hover seats nothing"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE WIDE FACE'S SEATS HUG THEIR PANEL: the verb menu and the
/// preset chooser raised from the table's band seat INSIDE it — the
/// glass centering its x within the raising pane's rect, not the
/// whole screen (the stacked faces' band IS the screen, the
/// arithmetic degenerating to the center those faces always spoke).
#[test]
fn the_wide_faces_seats_hug_their_panel() {
    let dir = temp_dir("threecol-seats");
    let socket = dir.join("daemon.sock");
    let config = write_overflow_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let names: Vec<String> = (1..=14).map(|index| format!("p{index:02}")).collect();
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
    } = spawn_tui_at(&dir, ROWS, COLS, &[], &[]);
    wait_screen_at(&captured, ROWS, COLS, "[1] dashboard");
    wait_columns(
        &captured,
        |sidebar, tree, table| {
            sidebar.iter().any(|line| line.contains("    categories"))
                && tree.iter().any(|line| line.contains(" tree "))
                && table.iter().any(|line| line.contains("memory"))
        },
        "the three panes never laid out side by side",
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE CONTEXT MENU: the right click on p05's row opens the verb
    // glass SEATED at the row — and its cap rides inside the table's
    // band (110..200), never the screen's middle the old centering
    // spoke (the screen-centered cap lands near 80 — tree country).
    let row = table_row_of(&captured, "p05");
    right_click_at(&mut writer, 160, row);
    wait_screen_at(&captured, ROWS, COLS, "╓ p05 ");
    let lines: Vec<String> = screen_text_at(&captured, ROWS, COLS)
        .lines()
        .map(String::from)
        .collect();
    let title = lines
        .iter()
        .find(|line| line.contains("╓ p05 "))
        .expect("the menu's glass");
    let cap = title.find('╓').expect("the cap");
    assert!(
        cap >= TABLE_FROM,
        "the menu's cap rides the table's band, not the screen: {title:?}"
    );

    // THE PRESET CHOOSER: the click seats the row (the focus rides),
    // `space` raises the seated chooser — the same band law.
    writer.write_all(b"\x1b").expect("tap escape");
    wait_screen_gone_at(&captured, ROWS, COLS, "╓ p05 ");
    click_at(&mut writer, 160, row);
    wait_columns(
        &captured,
        |_sidebar, _tree, table| {
            table
                .iter()
                .skip(3)
                .find(|line| line.contains("p05"))
                .is_some_and(|line| line.trim_start().starts_with('>'))
        },
        "the click never seated the row",
    );
    writer
        .write_all(b" ")
        .expect("space raises the seated chooser");
    wait_screen_at(&captured, ROWS, COLS, "presets · p05");
    let lines: Vec<String> = screen_text_at(&captured, ROWS, COLS)
        .lines()
        .map(String::from)
        .collect();
    let title = lines
        .iter()
        .find(|line| line.contains("╓ presets · p05 "))
        .expect("the chooser's glass");
    let cap = title.find('╓').expect("the cap");
    assert!(
        cap >= TABLE_FROM,
        "the chooser's cap rides the table's band, not the screen: {title:?}"
    );

    // The farewell: Esc closes the chooser, `q` quits, the reader
    // joins, the daemon drops. The negative poll rides THIS window's
    // geometry (the decoder discipline): a default-geometry read of a
    // 200-column frame is garbage, and a wait on garbage returns at
    // once — `q` typed on Esc's heels is then ONE key to the TUI
    // (Alt+q), the chooser stays up, and the window never quits.
    writer.write_all(b"\x1b").expect("tap escape");
    wait_screen_gone_at(&captured, ROWS, COLS, "presets · p05");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
