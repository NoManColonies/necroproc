//! The bare windows' life: the tree alone on the glass — the full
//! window's chrome absent — the footer speaking the rules' grammar
//! (`─══ q quit · ↑/↓ scroll · D debug ══─`), the wheel scrolling the
//! overflowing grove, `q` restoring the shell. And the table's face
//! (`necroproc tabular`): the full catalog under its header, the
//! walk, the menus, the stats stream's join.

use std::io::Write as _;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// THE TREE OPENS BARE: the grove's rows needled, the full window's
/// chrome absent (no strip, no horde census), the footer speaking
/// the rules' grammar (`─══ q quit · ↑/↓ scroll · D debug ══─`); the wheel
/// scrolls the
/// overflow (the window saturating at the clamp); `q` restores the
/// shell. The intro is skipped (the harness's `--skip-intro`), so the
/// page is the window's own first paint.
///
/// The grove is summoned FIRST — the tree is the living story, and
/// the never-summoned render nowhere — one pin invocation for all
/// twenty-six, waited alive on the wire, so the window opens on a
/// settled world.
#[test]
fn the_tree_opens_bare_and_the_wheel_scrolls_it() {
    let dir = temp_dir("bare-tree");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_grove(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");
    let grove: Vec<String> = (1..=26).map(|index| format!("t{index:02}")).collect();
    let names: Vec<&str> = grove.iter().map(String::as_str).collect();
    pin_alive_all(&dir, &socket, &names);

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tree(&dir, &[], &[]);

    // THE BARE GLASS: the grove's first row and the footer — the
    // rules' own grammar, the `═` fill running the row — with NO
    // chrome beside them: the strip's labels and the horde's census
    // exist only in the full window.
    wait_until(&captured, &["t01", "─══ q quit · ↑/↓ scroll · D debug ══"]);
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("[1] dashboard"),
        "no strip on the bare glass: {screen:?}"
    );
    assert!(
        !screen.contains("[2] monitor"),
        "no strip label on the bare glass"
    );
    assert!(
        !screen.contains("● 26 alive"),
        "no horde census on the bare glass: {screen:?}"
    );
    // THE OVERFLOW: twenty-six rows over a twenty-three-row body —
    // the first row at the top, the last waiting below the fold.
    assert!(screen.contains("t01"), "the grove's first row: {screen:?}");
    assert!(
        !screen.contains("t26"),
        "the last row waits below the fold: {screen:?}"
    );

    // THE WHEEL SCROLLS: one notch is three rows, and the window's
    // whole slack is three (26 rows, 23 visible) — the full scroll
    // lands in one gesture: the first rows away, the last row up.
    let mut writer = master.take_writer().expect("take the pty writer");
    wheel(&mut writer, 1, false);
    wait_until(&captured, &["t26"]);
    let scrolled = screen_text(&captured);
    assert!(
        !scrolled.contains("t01"),
        "the first rows scrolled away: {scrolled:?}"
    );

    // And the wheel back up returns the top.
    wheel(&mut writer, 1, true);
    wait_until(&captured, &["t01"]);

    // `q` restores the shell: the window exits, the reader thread
    // survives to the end.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE TABULAR OPENS BARE: the full catalog needled under its header
/// (the columns computed over the whole body — no strip, no horde
/// census, no rules), the footer naming the walk, the arrows walking
/// the selection (the first press lights, the walk wraps both edges,
/// the view dragging along), `enter` opening the walked row's verb
/// menu, the right-click opening the context menu where it lands,
/// the left click seating the cursor — and the stats frame joined by
/// name (the tabular window SUBSCRIBES: a live row grows a `%`).
/// `q` restores the shell. The intro is skipped (the harness's
/// `--skip-intro`), so the page is the window's own first paint. The
/// grove rides again (twenty-six alive rows: the walk has
/// somewhere to go).
#[test]
fn the_tabular_opens_bare_and_the_walk_opens_the_menu() {
    let dir = temp_dir("bare-tabular");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_grove(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");
    let grove: Vec<String> = (1..=26).map(|index| format!("t{index:02}")).collect();
    let names: Vec<&str> = grove.iter().map(String::as_str).collect();
    pin_alive_all(&dir, &socket, &names);

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tabular(&dir, &[], &[]);

    // THE BARE GLASS: the header's own words and the catalog's first
    // row under them, the footer naming the walk — with NO chrome:
    // the strip's labels and the horde's census exist only in the
    // full window.
    wait_until(
        &captured,
        &["t01", "preset", "─══ q quit · ↑/↓ select · D debug ══"],
    );
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("[1] dashboard") && !screen.contains("[2] monitor"),
        "no strip on the bare glass: {screen:?}"
    );
    assert!(
        !screen.contains("● 26 alive"),
        "no horde census on the bare glass: {screen:?}"
    );

    // THE WHEEL SCROLLS THE TABLE — before any walk seats a cursor
    // (the seat owns the view: a cursor on row 0 would drag the
    // window home, and now WALKS under the wheel — the seated law is
    // its own test below). One notch is three rows — the first rows
    // away, t04 up top under the header.
    let mut writer = master.take_writer().expect("take the pty writer");
    wheel(&mut writer, 1, false);
    wait_until(&captured, &["t04"]);
    wait_until_gone(&captured, "t01");
    // And the wheel back up returns the top.
    wheel(&mut writer, 1, true);
    wait_until(&captured, &["t01"]);

    // THE WALK: one ↓ lights row 0 — the gutter `>` leads t01's row
    // and the menu leg speaks (the cursor exists now), the row verbs
    // behind it (the grove summoned PINNED: the release leg, the
    // uniform restart).
    writer.write_all(b"\x1b[B").expect("arrow down");
    wait_until(
        &captured,
        &["─══ q quit · ↑/↓ select · enter menu · space presets · p unpin · r restart ════─"],
    );
    let gutter_on = |captured: &Arc<Mutex<Vec<u8>>>, name: &str| -> bool {
        screen_text(captured)
            .lines()
            .find(|line| line.contains(name))
            .is_some_and(|line| line.starts_with('>'))
    };
    let start = Instant::now();
    loop {
        if gutter_on(&captured, "t01") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the gutter never lit t01's row: {:?}",
            screen_text(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE WRAP: ↑ from row 0 lands on the LAST row (19's law) — and
    // the view drags along (the ensure-visible seat): t26 up, t01
    // below the fold.
    writer.write_all(b"\x1b[A").expect("arrow up");
    wait_until(&captured, &["t26"]);
    wait_until_gone(&captured, "t01");
    let start = Instant::now();
    loop {
        if gutter_on(&captured, "t26") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the gutter never followed the wrap: {:?}",
            screen_text(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE MENU: enter on the walked row opens its verb glass — the
    // state-appropriate rows (view, pin, restart for an alive child).
    writer.write_all(b"\r").expect("enter");
    wait_until(&captured, &["view output"]);

    // Esc closes — the modal's own key.
    writer.write_all(b"\x1b").expect("esc");
    wait_until_gone(&captured, "view output");

    // THE CONTEXT MENU: a right-click on a visible row opens the
    // same glass WHERE IT LANDED (t10's row seats the cursor and
    // names the menu). The SGR mouse speaks 1-based rows —
    // [`line_row_of`] reads the screen's truth.
    let t10_row = line_row_of(&captured, "t10");
    right_click_at(&mut writer, 11, t10_row);
    wait_until(&captured, &["view output"]);
    writer.write_all(b"\x1b").expect("esc");
    wait_until_gone(&captured, "view output");

    // THE SEAT: a left click moves the cursor to the clicked row —
    // the gutter follows (t12's row lights).
    let t12_row = line_row_of(&captured, "t12");
    click_at(&mut writer, 11, t12_row);
    let start = Instant::now();
    loop {
        if gutter_on(&captured, "t12") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the click never seated t12: {:?}",
            screen_text(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE SUBSCRIPTION: the stats frame lands (the sampler's first
    // ticks) and the live rows grow their cpu cells — the tabular
    // window is the subscribing bare window; the tree never asked.
    wait_until(&captured, &["%"]);

    // `q` restores the shell: the window exits, the reader thread
    // survives to the end.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SEATED TABLE TAKES THE WHEEL: one ↓ lights row 0, and from
/// the seat the wheel walks the SELECTION — three rows a notch, the
/// view following at the settle law, the catalog's end a wall (a
/// notch past it inert, the walk climbing back up) — while the
/// unseated free-look pins in
/// `the_tabular_opens_bare_and_the_walk_opens_the_menu` stand as
/// they are.
#[test]
fn the_seated_table_takes_the_wheel_to_the_catalogs_end() {
    let dir = temp_dir("bare-seated-wheel");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_grove(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");
    let grove: Vec<String> = (1..=26).map(|index| format!("t{index:02}")).collect();
    let names: Vec<&str> = grove.iter().map(String::as_str).collect();
    pin_alive_all(&dir, &socket, &names);

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tabular(&dir, &[], &[]);

    // THE BARE GLASS: the header's words and the catalog's first row.
    wait_until(
        &captured,
        &["t01", "preset", "─══ q quit · ↑/↓ select · D debug ══"],
    );

    let mut writer = master.take_writer().expect("take the pty writer");
    let gutter_on = |captured: &Arc<Mutex<Vec<u8>>>, name: &str| -> bool {
        screen_text(captured)
            .lines()
            .find(|line| line.contains(name))
            .is_some_and(|line| line.starts_with('>'))
    };

    // ONE ↓ LIGHTS ROW 0: the gutter `>` leads t01's row, the row
    // verbs behind it (the grove summoned PINNED: the release leg).
    writer.write_all(b"\x1b[B").expect("arrow down");
    wait_until(
        &captured,
        &["─══ q quit · ↑/↓ select · enter menu · space presets · p unpin · r restart ════─"],
    );
    let start = Instant::now();
    loop {
        if gutter_on(&captured, "t01") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the gutter never lit t01's row: {:?}",
            screen_text(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE WALK TO THE END: one notch walks the `>` three rows (t04,
    // the view parked — t01 still the head), then nine more clamp on
    // t26 with the view following (t01 scrolled away), and a notch
    // past the end is INERT — the seat holds, the window holds,
    // nothing wrapped.
    wheel(&mut writer, 1, false);
    let start = Instant::now();
    loop {
        if gutter_on(&captured, "t04") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the wheel never walked the seat to t04: {:?}",
            screen_text(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        screen_text(&captured).contains("t01"),
        "the view parked while the cursor stayed near the top"
    );
    wheel(&mut writer, 9, false);
    let start = Instant::now();
    loop {
        let screen = screen_text(&captured);
        if gutter_on(&captured, "t26") && !screen.contains("t01") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the wheel never walked the seat to the end: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    wheel(&mut writer, 1, false);
    std::thread::sleep(Duration::from_millis(300));
    let screen = screen_text(&captured);
    assert!(
        gutter_on(&captured, "t26") && !screen.contains("> t01"),
        "the wall notch moved the seat: {screen:?}"
    );

    // THE WALK BACK UP: one notch climbs three — t26 → t23.
    wheel(&mut writer, 1, true);
    let start = Instant::now();
    loop {
        if gutter_on(&captured, "t23") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the wheel never climbed back to t23: {:?}",
            screen_text(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // `q` restores the shell: the window exits, the reader thread
    // survives to the end.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE TABULAR'S ROW QUICK VERBS, bare: `p` pins the seated row (the
/// thumbtack rides it, the footer's leg flipping to the release), a
/// killed row's `r` revives — the same rites the dashboard's table
/// half walks, the dispatch QUIET (the bare window is a Dashboard
/// face; no dialog ever rises over the table). The uniform restart
/// leg rides the corpse's row too — the label uniform per the
/// rule-slot law.
#[test]
fn the_tabular_row_verbs_pin_and_revive_in_place() {
    let dir = temp_dir("tab-verbs");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: the livers up, the
    // crasher dead on schedule — the verbs' gates speak over the
    // finished truth (the corpse up lights the footer's batch leg).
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
    } = spawn_tabular(&dir, &[], &[]);

    // THE LANDING: no cursor — the row legs absent, the batch leg
    // lit over the corpse.
    wait_until(
        &captured,
        &["─══ q quit · ↑/↓ select · R revive · D debug ══"],
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE WALK: one ↓ seats api's row — the row verbs join, the
    // whole set behind the nav set (api summoned PINNED: the release
    // leg).
    writer.write_all(b"\x1b[B").expect("arrow down");
    wait_until(
        &captured,
        &["─══ q quit · ↑/↓ select · enter menu · space presets · p unpin · r restart ════─"],
    );

    // `p` ASKS THE RELEASE: the glass names the row, the walk up plus
    // Enter fires — api banishes (the bit cleared), the leg flips to
    // the summon, and the restart leg HIDES (the at-rest row: the
    // daemon's gate would not take the call).
    writer.write_all(b"p").expect("p asks the release");
    wait_until(&captured, &["unpin \"api\"?"]);
    writer.write_all(b"\x1b[A").expect("walk up to the confirm");
    writer.write_all(b"\r").expect("Enter fires the unpin");
    wait_until_gone(&captured, "unpin \"api\"?");
    wait_until(
        &captured,
        &["─══ q quit · ↑/↓ select · enter menu · space presets · p pin · R revive ═══════─"],
    );

    // `p` ASKS THE SUMMON: the glass names the row again, Enter's
    // walk fires — api comes alive (its deps stand), the thumbtack
    // rides the row, and the release and restart legs rejoin.
    writer.write_all(b"p").expect("p asks the summon");
    wait_until(&captured, &["pin \"api\"?"]);
    writer.write_all(b"\x1b[A").expect("walk up to the confirm");
    writer.write_all(b"\r").expect("Enter fires the pin");
    wait_until_gone(&captured, "pin \"api\"?");
    wait_process(&socket, "api", |row| row["state"] == "alive");
    let start = Instant::now();
    loop {
        let pinned = screen_text(&captured)
            .lines()
            .any(|line| line.contains("api") && line.trim_start().starts_with(">*"));
        if pinned {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the thumbtack never rode api's row: {:?}",
            screen_text(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    wait_until(
        &captured,
        &["─══ q quit · ↑/↓ select · enter menu · space presets · p unpin · r restart ════─"],
    );

    // THE WALK TO THE CORPSE: two Downs seat crasher — the UNIFORM
    // restart leg over the corpse's row (the menu keeps its
    // per-state faces; the rule-slot law holds here too).
    writer
        .write_all(b"\x1b[B\x1b[B")
        .expect("two Downs walk to crasher");
    wait_until(
        &captured,
        &["─══ q quit · ↑/↓ select · enter menu · space presets · p unpin · r restart ════─"],
    );

    // `r` REVIVES THE CORPSE: the glass asks after the row, Enter
    // fires — the walk runs quietly (no dialog; the wire's
    // conclusion the proof). The corpse gone, the batch leg retires.
    writer.write_all(b"r").expect("r asks the restart");
    wait_until(&captured, &["restart \"crasher\"?"]);
    writer.write_all(b"\x1b[A").expect("walk up to the confirm");
    writer.write_all(b"\r").expect("Enter fires the restart");
    wait_until_gone(&captured, "restart \"crasher\"?");
    wait_process(&socket, "crasher", |row| row["state"] == "alive");
    wait_until_gone(&captured, "R revive");
    let settled_screen = screen_text(&captured);
    assert!(
        !settled_screen.contains("restart · crasher"),
        "the row verb walked quietly — no dialog ever rose: {settled_screen:?}"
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

/// THE TABULAR'S SEATED CHOOSER: `space` on the walked row raises the
/// presets glass SEATED on the row (the bare geometry's own `+ 1` —
/// the header above the glass, no rule), and the swap walks QUIETLY
/// (the bare window is a Dashboard face — no dialog ever rises); the
/// row's preset cell flips.
#[test]
fn the_tabular_space_opens_the_presets_chooser_and_the_swap_walks_quiet() {
    let dir = temp_dir("bare-presets");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: postgres alive under its
    // default preset — the swap's own row.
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
    } = spawn_tabular(&dir, &[], &[]);

    // THE LANDING: no cursor — the row legs absent.
    wait_until(
        &captured,
        &["─══ q quit · ↑/↓ select · R revive · D debug ══"],
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE WALK: five Downs seat postgres — the chooser's leg joins
    // the row verbs (the monitor rule's own face, the bare footer
    // speaking it).
    writer
        .write_all(b"\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B")
        .expect("five Downs walk to postgres");
    wait_until(
        &captured,
        &["─══ q quit · ↑/↓ select · enter menu · space presets · p unpin · r restart"],
    );

    // THE SEAT: the row's own screen line, read before the glass.
    let row_line = screen_text(&captured)
        .lines()
        .position(|line| line.contains("postgres") && line.contains("alive"))
        .expect("the seated row is on the screen");

    // `space` RAISES THE CHOOSER, SEATED: the bare arithmetic puts
    // the title's border on the row's own line.
    writer.write_all(b" ").expect("space raises the chooser");
    wait_until(&captured, &["╓ presets · postgres "]);
    let title_line = screen_text(&captured)
        .lines()
        .position(|line| line.contains("╓ presets · postgres "))
        .expect("the seated chooser is on the screen");
    assert_eq!(
        title_line, row_line,
        "the glass seats on the row that opened it"
    );

    // THE SWAP: Down walks to `pool`, Enter fires — quiet, the bare
    // window being a Dashboard face. The row's preset cell flips.
    writer.write_all(b"\x1b[B").expect("Down walks to pool");
    writer.write_all(b"\r").expect("Enter fires the swap");
    wait_until_gone(&captured, "╓ presets · postgres ");
    wait_process(&socket, "postgres", |row| row["active_preset"] == "pool");
    wait_until(&captured, &["pool"]);
    let settled_screen = screen_text(&captured);
    assert!(
        !settled_screen.contains("pin · postgres"),
        "the swap walked quietly — no dialog ever rose: {settled_screen:?}"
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
