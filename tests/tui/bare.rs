//! The bare windows' life: the tree alone on the glass — the full
//! window's chrome absent — the footer speaking the rules' grammar
//! (`─══ q quit · ↑/↓ scroll ══─`), the wheel scrolling the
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

#[test]
fn tree_locks_then_closes_silently_on_daemon_interrupt() {
    let dir = temp_dir("shutdown-tree");
    let socket = dir.join("daemon.sock");
    let config = crate::shutdown::write_slow_config(&dir, &socket);
    let daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    crate::shutdown::summon_postgres_and_wait_alive(&socket);
    let mut window = spawn_tree(&dir, &[], &[]);
    let mut writer = window.master.take_writer().unwrap();
    wait_until(&window.captured, &["postgres", "q quit"]);
    // Dismissing an open modal makes the unpainted lock observable.
    writer.write_all(b"R").unwrap();
    wait_until(&window.captured, &["revive every crashed process?"]);
    necroproc::util::signal::signal_group(daemon.pid(), libc::SIGINT);
    wait_until_gone(&window.captured, "revive every crashed process?");
    writer.write_all(b"q").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(window.child.try_wait().unwrap().is_none());
    wait_for_exit(&mut window.child, &window.captured);
    window.reader_thread.join().unwrap();
    let raw = window.captured.lock().unwrap();
    let output = String::from_utf8_lossy(&raw);
    assert!(!output.contains("daemon shut down") && !output.contains("necroproc is shutting down"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_tabular_keyboard_and_mouse_address_the_same_entries() {
    let dir = temp_dir("workspace-tabular");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    std::fs::write(
        &config,
        format!(
            "server: {{socket: {}}}\nworkspace: {{name: team}}\n\
         processes: [{{name: api, cmd: /bin/true}}]\n",
            socket.display()
        ),
    )
    .unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tabular(&dir, &[], &[]);
    let mut writer = master.take_writer().unwrap();
    wait_until(&captured, &["▼ team", " api "]);
    assert!(!screen_text(&captured).contains("team/api"));
    writer.write_all(b"\x1b[B").unwrap();
    wait_footer(&captured, "enter collapse");
    writer.write_all(b" pr\r").unwrap();
    wait_footer(&captured, "enter expand");
    wait_until_gone(&captured, " api ");
    click_at(&mut writer, 8, 2);
    wait_until(&captured, &["▼ team", " api ", "enter collapse"]);
    writer.write_all(b"\x1b[B").unwrap();
    wait_footer(&captured, "enter menu");
    writer.write_all(b"q").unwrap();
    wait_for_exit(&mut child, &captured);
    reader_thread.join().unwrap();
}

/// THE TREE OPENS BARE: the grove's rows needled, the full window's
/// chrome absent (no strip, no horde census), the footer speaking
/// the rules' grammar (`─══ q quit · ↑/↓ scroll ══─`); the wheel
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
    wait_until(&captured, &["t01", "─══ q quit · ↑/↓ scroll ══"]);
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
    // slack is four (26 roots plus the heading, 23 visible).
    let mut writer = master.take_writer().expect("take the pty writer");
    wheel(&mut writer, 2, false);
    wait_until(&captured, &["t26"]);
    let scrolled = screen_text(&captured);
    assert!(
        !scrolled.contains("t01"),
        "the first rows scrolled away: {scrolled:?}"
    );

    // And the wheel back up returns the top.
    wheel(&mut writer, 2, true);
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
    wait_until(&captured, &["t01", "preset", "─══ q quit · ↑/↓ select ══"]);
    let screen = screen_text(&captured);
    assert!(
        screen
            .lines()
            .next()
            .unwrap()
            .trim_end()
            .ends_with("memory")
    );
    assert!(
        !screen.contains("[1] dashboard") && !screen.contains("[2] monitor"),
        "no strip on the bare glass: {screen:?}"
    );
    assert!(
        !screen.contains("● 26 alive"),
        "no horde census on the bare glass: {screen:?}"
    );

    // THE WHEEL SCROLLS THE TABLE — before any key seats a cursor
    // (the free look; the seated wheel answers the SAME law below —
    // item 109: one law, seated or not, the keys own the cursor).
    // One notch is three rows — the first rows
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

/// THE SEATED TABLE WHEELS THE CONTENT, THE KEYS OWN THE SEAT: one
/// ↓ lights row 0, and the wheel — seated now exactly as unseated
/// (item 109, one law) — scrolls the CONTENT under a steady seat:
/// t01's row drifts out of the glass, and one ↓ BRINGS THE ROW TO
/// THE VIEWPORT — the seat HOPS onto the nearest in-view row (the
/// margin's air included) while the window stands where the wheel
/// left it (no rewind to the scroll's origin). The next ↓ walks from
/// the visible row; the wheel to the end clamps at the ceiling (the
/// last row flush on the glass's floor, further notches inert), and
/// the seat — kept in the ceiling's window by its hop — walks the
/// tail normally. The unseated free-look pins in
/// `the_tabular_opens_bare_and_the_walk_opens_the_menu` stand as
/// they are.
#[test]
fn the_seated_table_wheels_the_content_and_the_keys_own_the_seat() {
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
    wait_until(&captured, &["t01", "preset", "─══ q quit · ↑/↓ select ══"]);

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

    // THE WHEEL MOVES THE CONTENT: one notch scrolls t04 to the head
    // — the SEAT HOLDS (t01's row itself scrolled away, gutter and
    // all: the wheel never walked the cursor).
    wheel(&mut writer, 1, false);
    let start = Instant::now();
    loop {
        let screen = screen_text(&captured);
        if screen.contains("t04") && !screen.contains("t01") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the wheel never scrolled the content: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE ROW COMES TO THE VIEWPORT: one ↓ HOPS the seat onto the
    // nearest in-view row (offset 3, the margin's air of two: t06) —
    // the window HOLDING at t04's head, t01 never returning (the old
    // rescue rewound the whole window; the hop never does).
    writer.write_all(b"\x1b[B").expect("arrow down");
    let start = Instant::now();
    loop {
        let screen = screen_text(&captured);
        if gutter_on(&captured, "t06") && !screen.contains("t01") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the arrow never hopped the seat into the viewport: {:?}",
            screen_text(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE WALK RESUMES: the next ↓ steps from the visible row —
    // t06 → t07, the window still holding.
    writer.write_all(b"\x1b[B").expect("arrow down");
    let start = Instant::now();
    loop {
        if gutter_on(&captured, "t07") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the arrow never walked the hopped seat: {:?}",
            screen_text(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE CEILING: ten notches to the end — the window clamps at
    // `len − budget`, the LAST ROW flush on the glass's floor, the
    // drifted seat holding (no gutter anywhere near the tail).
    wheel(&mut writer, 10, false);
    let start = Instant::now();
    loop {
        if screen_text(&captured).contains("t26") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the wheel never reached the catalog's end: {:?}",
            screen_text(&captured)
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE FLOOR'S WALLS: two more notches are INERT — the flush park
    // holds, nothing wraps: the seat's gutter rides the tail view
    // still on t07 (the hop kept it in the ceiling's window; the old
    // law's drift-then-rewind is gone) — and the wall notches move
    // nothing (the sleep before the assert: a poll can pass before a
    // notch is consumed).
    wheel(&mut writer, 2, false);
    std::thread::sleep(Duration::from_millis(300));
    let floor = screen_text(&captured);
    let seat_rides = floor
        .lines()
        .any(|line| line.starts_with('>') && line.contains("t07"));
    assert!(
        floor.contains("t26") && seat_rides,
        "the floor's walls broke: {floor:?}"
    );
    wheel(&mut writer, 1, false);
    std::thread::sleep(Duration::from_millis(300));
    let after = screen_text(&captured);
    assert_eq!(
        floor.lines().filter(|line| line.contains("t2")).count(),
        after.lines().filter(|line| line.contains("t2")).count(),
        "the wall notch moved the glass: {after:?}"
    );

    // THE CEILING'S WALK: one ↓ steps t07 → t08 — the seat in view
    // (the hop never stranded it far), the window standing at its
    // ceiling (t05 the head, t26 the floor).
    writer.write_all(b"\x1b[B").expect("arrow down");
    let start = Instant::now();
    loop {
        let screen = screen_text(&captured);
        if gutter_on(&captured, "t08") && screen.contains("t05") && screen.contains("t26") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the arrow never walked the seat at the ceiling: {screen:?}"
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
    wait_until(&captured, &["─══ q quit · ↑/↓ select · R revive ══"]);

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
            .any(|line| line.starts_with("> * api "));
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
    wait_until(&captured, &["─══ q quit · ↑/↓ select · R revive ══"]);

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

/// THE RIPPLE, BARE: a crash ripples the tree row — the same birth
/// tint on the transcript (the page's wash 120‰ toward red — the
/// 0.6 peak's first rung — on the row's text's LEFT edge at the
/// frame that first shows the word), a rung of the ladder above it
/// (the bare loop's own arm derives the beat at the draw's tail),
/// and the text's middle resting again. The file owns its bg probe —
/// 24×80, the bare body IS the glass ([`helpers::fg_at`]'s twin;
/// helpers.rs sits at the law).
#[test]
fn a_crash_ripples_the_bare_tree() {
    fn bg_at(
        captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
        row: u16,
        col: u16,
    ) -> decode::Paint {
        let guard = captured
            .lock()
            .expect("the capture lock cannot be poisoned");
        decode::bg(&guard[..], 24, 80, row, col)
    }
    let transcript = |captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>| {
        let guard = captured
            .lock()
            .expect("the capture lock cannot be poisoned");
        String::from_utf8_lossy(&guard[..]).into_owned()
    };

    let dir = temp_dir("bare-ripple");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    extend_with_monk(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: monk raised pinned and
    // alive — the bare window's first sight seeds silently.
    post_json(&socket, "/pin", r#"{"names":["monk"]}"#);
    wait_process(&socket, "monk", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tree(&dir, &[], &[]);
    wait_until(&captured, &["monk"]);

    // THE PID, off the tree row (the digit run after the state's
    // `pid`).
    let screen = screen_text(&captured);
    let row = screen
        .lines()
        .find(|line| line.contains("monk"))
        .expect("monk's tree row");
    let pid: String = row
        .split("pid ")
        .nth(1)
        .expect("the pid rides the row")
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    assert!(!pid.is_empty(), "a pid to kill: {row:?}");

    // THE DEATH, from outside.
    std::process::Command::new("kill")
        .args(["-TERM", &pid])
        .output()
        .expect("signal the corpse");
    wait_until(&captured, &["crashed"]);

    // THE BIRTH, then THE ARM: the birth tint (the tree's ripple
    // born at its text's left edge), then a ladder rung above it — a
    // later frame painted (the bare loop's own arm).
    let rungs = [
        "92;52;61",
        "117;57;65",
        "143;63;69",
        "169;68;73",
        "164;67;72",
        "158;66;71",
        "153;65;70",
    ];
    let start = Instant::now();
    loop {
        let raw = transcript(&captured);
        let armed = raw.find("48;2;66;47;58").is_some_and(|birth| {
            rungs.iter().any(|rung| {
                raw.find(&format!("48;2;{rung}"))
                    .is_some_and(|at| at > birth)
            })
        });
        if armed {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "the bare transcript never spoke the birth and a rung"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE REST: the middle of monk's TEXT — the trimmed screen
    // line's extent — reads the row's first cell's bg again within
    // two seconds.
    let start = Instant::now();
    loop {
        let screen = screen_text(&captured);
        let rested = screen
            .lines()
            .find(|line| line.contains("monk"))
            .map(|line| {
                let first = line
                    .bytes()
                    .position(|b| b != b' ')
                    .expect("the row speaks") as u16;
                let last = line
                    .bytes()
                    .rposition(|b| b != b' ')
                    .expect("the row speaks") as u16;
                let mid = (first + last) / 2;
                let row = screen
                    .lines()
                    .position(|l| l == line)
                    .expect("the row's screen row") as u16;
                bg_at(&captured, row, mid) == bg_at(&captured, row, 0)
            });
        if rested == Some(true) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "the bare tree row never rested: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // The farewell.
    master
        .take_writer()
        .expect("take the pty writer")
        .write_all(b"q")
        .expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

mod leaver;
