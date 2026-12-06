//! The dashboard: the no-flag landing screen — the living tree above,
//! the whole catalog as a flat table below, the tab strip over both.
//! The exclusions are the tree's law (Idle and Banished are the pid
//! census's business); the table is the full catalog with the stats
//! frame joined by name; each half scrolls alone while the other
//! holds; the tabs round-trip and keep each side's state.

use std::io::Write as _;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The screen split into its two halves' lines: the tree region from
/// its ` tree ` rule DOWN TO the table's rule (the rule line is the
/// tree's own now — the needle rides its tail — while the table's
/// rule belongs to neither region, so neither region's needle reads
/// the other's), the table region after the header. The assertions
/// ride the regions — a name can legitimately appear on both halves,
/// and only the region tells them apart.
fn halves(screen: &str) -> (Vec<&str>, Vec<&str>) {
    let lines: Vec<&str> = screen.lines().collect();
    let tree_start = lines
        .iter()
        .position(|line| line.contains(" tree "))
        .expect("the tree title rules the top half");
    let header = lines
        .iter()
        .position(|line| line.contains("memory"))
        .expect("the table header rules the bottom half");
    (
        lines[tree_start..header - 1].to_vec(),
        lines[header + 1..].to_vec(),
    )
}

/// Poll the decode until `check` holds for the split screen.
fn wait_halves(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>) -> (Vec<String>, Vec<String>) {
    let start = Instant::now();
    loop {
        let screen = screen_text(captured);
        let (tree, table) = halves(&screen);
        let tree: Vec<String> = tree.into_iter().map(String::from).collect();
        let table: Vec<String> = table.into_iter().map(String::from).collect();
        if !tree.is_empty() && !table.is_empty() {
            return (tree, table);
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the halves never both rendered — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// One wheel notch at an explicit cell — the dashboard's halves route
/// by cursor position, so the wheel's coordinates ARE the test. SGR
/// mouse: 64 up / 65 down, 1-based coordinates (crossterm's parse
/// hands the window 0-based).
fn wheel_at(writer: &mut impl std::io::Write, col: u16, row: u16, up: bool) {
    let code = if up { 64 } else { 65 };
    write!(writer, "\x1b[<{code};{col};{row}M").expect("wheel into the window");
    writer.flush().expect("flush the wheel");
}

/// The screen row (1-based, the SGR mouse's coordinates) of the
/// table-half row naming `needle` — the first line below the header
/// that does. The tree names the processes too; the search starts
/// below the header.
fn table_row_of(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>, needle: &str) -> u16 {
    let lines: Vec<String> = screen_text(captured).lines().map(String::from).collect();
    let header = lines
        .iter()
        .position(|line| line.contains("memory"))
        .expect("the table header rules the bottom half");
    let hit = header
        + 1
        + lines[header + 1..]
            .iter()
            .position(|line| line.contains(needle))
            .expect("the row in the table half");
    (hit as u16) + 1
}

/// THE EXCLUSION FIXTURE: `api` depends on `postgres` (the closure's
/// proof), `crasher` lives one second and dies (the corpse that
/// shows), `idler` is never pinned (the excluded quiet), `banisher`
/// is pinned then released (the excluded rest).
fn write_mixed_config(dir: &std::path::Path, socket: &std::path::Path) -> std::path::PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: api\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo api-ready; sleep 30\"]\n\
             \x20       depends_on: [postgres]\n\
             \x20 - name: postgres\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [30]\n\
             \x20 - name: crasher\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: {poltergeist}\n\
             \x20       args: [--crash-after, 1]\n\
             \x20 - name: idler\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [30]\n\
             \x20 - name: banisher\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sleep\n\
             \x20       args: [30]\n",
            socket.display()
        ),
    )
    .expect("write the mixed config");
    config
}

/// THE LANDING: without `--process` the first sight is the dashboard
/// — the tree holds every living member (the corpse included, the
/// closure nested) and never the Idle or the Banished; the table
/// holds the full catalog with the stats frame joined by name (`—`
/// where no row lives, a cpu cell where one does); the footer speaks
/// the read-only set.
#[test]
fn the_no_flag_landing_is_the_dashboard() {
    let dir = temp_dir("dashboard");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE WORLD SETTLES BEFORE THE WINDOW: four pins raise, the
    // crasher dies on schedule, the banisher is released into rest —
    // the window opens on the finished truth.
    post_json(
        &socket,
        "/pin",
        r#"{"names":["api","postgres","crasher","banisher"]}"#,
    );
    for name in ["api", "postgres", "crasher", "banisher"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }
    wait_process(&socket, "crasher", |row| {
        row["state"].is_object() && !row["state"]["crashed"].is_null()
    });
    post_json(&socket, "/unpin", r#"{"names":["banisher"]}"#);
    wait_process(&socket, "banisher", |row| row["state"] == "banished");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // THE STRIP IS THE LANDING'S PROOF: the dashboard tab lit, the
    // aimed monitor named beside it.
    wait_until(&captured, &["[1] dashboard · [2] monitor: api"]);

    let start = Instant::now();
    let (tree, table) = loop {
        let (tree, table) = wait_halves(&captured);
        let joined = tree.join("\n");
        if joined.contains("api * · preset default · alive")
            && joined.contains("crashed — exited (code 1)")
        {
            break (tree, table);
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "the tree never spoke the living story: {:?}",
            tree.join("\n")
        );
        std::thread::sleep(Duration::from_millis(20));
    };

    // THE TREE: the closure nests (postgres under api, the two-space
    // indent), the corpse shows (revivable — its deps are held), the
    // excluded NEVER do.
    let tree_text = tree.join("\n");
    assert!(
        tree_text.contains("api * · preset default · alive"),
        "the root's fact chain rides the dialog's face: {tree_text:?}"
    );
    // THE PIN'S SUFFIX: api rides pinned — its tree row (and table
    // name cell) wear the ASCII thumbtack; the ASCII theme reserves
    // `*` for the pin alone, so the needle is exact, and it hugs the
    // NAME — the fact chain after it, never the line's tail.
    let api_tree_row = tree
        .iter()
        .find(|row| row.contains("api * · preset"))
        .expect("api's tree row");
    assert!(
        api_tree_row.contains("api * · preset"),
        "the pinned root wears the pin suffix beside its name: {api_tree_row:?}"
    );
    assert!(
        tree_text.contains("  ● postgres"),
        "the dependency closure nests beneath its root: {tree_text:?}"
    );
    assert!(
        tree_text.contains("crasher") && tree_text.contains("crashed — exited"),
        "the corpse shows — the tree is the living story, not the pid census: {tree_text:?}"
    );
    assert!(
        !tree_text.contains("idler"),
        "the never-summoned is the census's business: {tree_text:?}"
    );
    assert!(
        !tree_text.contains("banisher") && !tree_text.contains("stopped"),
        "the laid-to-rest is out of the tree: {tree_text:?}"
    );

    // THE TABLE: the full catalog, every name once, the states
    // verbatim — and the stats frame joined by name: a live child's
    // row carries a cpu cell, the rested and dead rows carry `—`.
    let table_text = table.join("\n");
    for name in ["api", "postgres", "crasher", "idler", "banisher"] {
        assert!(
            table_text.contains(name),
            "the table is the FULL catalog: {table_text:?}"
        );
    }
    let idler_row = table
        .iter()
        .find(|row| row.contains("idler"))
        .expect("idler row");
    assert!(
        idler_row.contains("idle"),
        "the quiet state verbatim: {idler_row:?}"
    );
    assert!(
        idler_row.contains("—"),
        "no stats row, no numbers: {idler_row:?}"
    );
    let banisher_row = table
        .iter()
        .find(|row| row.contains("banisher"))
        .expect("banisher row");
    assert!(
        banisher_row.contains("stopped"),
        "the rest rides the table even out of the tree: {banisher_row:?}"
    );

    // THE JOIN: the frame lands within the sampler's first ticks —
    // the live children's rows grow a cpu cell (a `%`), the corpse's
    // and the rested stay `—`.
    let start = Instant::now();
    loop {
        let (_tree, table) = wait_halves(&captured);
        let api_row = table.iter().find(|row| row.contains("api"));
        if let Some(row) = api_row
            && row.contains("%")
        {
            assert!(
                !row.contains("—"),
                "a joined row spends no absence cell: {row:?}"
            );
            assert!(
                row.contains("*api"),
                "the pin glyph leads the row in its own column, the name bare behind it: {row:?}"
            );
            let corpse_row = table
                .iter()
                .find(|row| row.contains("crasher"))
                .expect("the corpse's table row");
            assert!(
                corpse_row.contains("—"),
                "absence is the None on the table too: {corpse_row:?}"
            );
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the stats frame never joined the table: {:?}",
            table.join("\n")
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // THE FOOTER: the read-only screen speaks its own set.
    wait_footer(&captured, "q quit · tab focus");

    // The farewell: `q` quits, the reader joins, the daemon drops.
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

/// THE OVERFLOW FIXTURE: fourteen sleepers — enough members that
/// BOTH halves overflow their glass at 24×80.
fn write_overflow_config(dir: &std::path::Path, socket: &std::path::Path) -> std::path::PathBuf {
    let mut yaml = format!(
        "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\nprocesses:\n",
        socket.display()
    );
    for index in 1..=14 {
        let name = format!("p{index:02}");
        yaml.push_str(&format!(
            "  - name: {name}\n    presets:\n      - name: default\n        cmd: /bin/sleep\n        args: [60]\n"
        ));
    }
    let config = dir.join("necroproc.yaml");
    std::fs::write(&config, yaml).expect("write the overflow config");
    config
}

/// EACH HALF SCROLLS ALONE: the wheel follows the cursor (the tree
/// turns while the table holds, then the reverse), and Up/Down scroll
/// the FOCUSED half — Tab moves the focus, the focused half's title
/// speaks bold.
#[test]
fn each_half_scrolls_alone_while_the_other_holds() {
    let dir = temp_dir("dashboard-scroll");
    let socket = dir.join("daemon.sock");
    let config = write_overflow_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // All fourteen alive: the tree holds fourteen rows, the table
    // fourteen under its header — both past any half's glass.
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
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE WHEEL OVER THE TREE: one notch — three rows in, the tree's
    // first visible row becomes p04 and its bottom rule grows the
    // needle; the table still opens on its header and p01.
    wheel_at(&mut writer, 40, 6, false);
    let start = Instant::now();
    loop {
        let (tree, table) = wait_halves(&captured);
        let first_tree = tree.iter().find(|row| row.contains("p0")).cloned();
        let table_text = table.join("\n");
        if first_tree.as_deref().is_some_and(|row| row.contains("p04"))
            && tree.join("\n").contains("↑ 3")
            && table_text.contains("p01")
            && !table_text.contains("↑ ")
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the tree never scrolled alone: tree {:?} table {:?}",
            tree.join("\n"),
            table_text
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE WHEEL OVER THE TABLE: the table turns (its needle grows,
    // its first data row becomes p04), the tree holds its three.
    wheel_at(&mut writer, 40, 17, false);
    let start = Instant::now();
    loop {
        let (tree, table) = wait_halves(&captured);
        let tree_text = tree.join("\n");
        let table_text = table.join("\n");
        let first_table_row = table.iter().find(|row| row.contains("p0")).cloned();
        if table_text.contains("↑ 3")
            && first_table_row
                .as_deref()
                .is_some_and(|row| row.contains("p04"))
            && tree_text.contains("↑ 3")
            && tree.iter().any(|row| row.contains("p04"))
            && !tree.iter().any(|row| row.contains("p01"))
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the table never scrolled alone: tree {:?} table {:?}",
            tree_text,
            table_text
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE FOCUSED HALF: the arrows belong to the FOCUS — and the
    // dashboard's focus starts on the tree, whose scroll is still
    // the arrows' law. One Down steps the tree (p04 → p05) while
    // the table holds its header-and-p01 window: the other half's
    // law is untouched (the table's arrows are the selection's now —
    // its own E2E's business).
    writer
        .write_all(b"\x1b[B")
        .expect("type Down into the window");
    let start = Instant::now();
    loop {
        let (tree, table) = wait_halves(&captured);
        let first_tree = tree.iter().find(|row| row.contains("p0")).cloned();
        let first_table = table.iter().find(|row| row.contains("p0")).cloned();
        if first_tree.as_deref().is_some_and(|row| row.contains("p05"))
            && first_table
                .as_deref()
                .is_some_and(|row| row.contains("p04"))
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the arrow never stepped the focused half alone: tree {:?} table {:?}",
            tree.join("\n"),
            table.join("\n")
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

/// THE ROUND-TRIP: `1`/`2` (and a strip click) trade the screens, the
/// footers speak each side's set, and each side's state survives the
/// trip — the tree's scroll comes home where it left.
#[test]
fn the_tabs_round_trip_and_keep_each_side() {
    let dir = temp_dir("dashboard-tabs");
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
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE DASHBOARD'S STATE FIRST: the tree scrolled three rows in.
    wheel_at(&mut writer, 40, 6, false);
    let start = Instant::now();
    loop {
        let (tree, _table) = wait_halves(&captured);
        if tree.iter().any(|row| row.contains("p04")) && tree.join("\n").contains("↑ 3") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the tree never scrolled: {:?}",
            tree.join("\n")
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // `2` OPENS THE AIMED MONITOR: the strip highlights the monitor,
    // the pane speaks p01's living screen, the footer is the
    // monitor's.
    writer.write_all(b"2").expect("type 2 into the window");
    wait_until(
        &captured,
        &["[2] monitor: p01", "p01 * · alive", "tab procs"],
    );

    // THE CLICK: a press on the dashboard's label goes home — and the
    // tree's scroll came home with it (the state persisted in the
    // driver across the trip).
    click_at(&mut writer, 8, 1);
    wait_until(&captured, &["[1] dashboard", "tab focus"]);
    let start = Instant::now();
    loop {
        let (tree, _table) = wait_halves(&captured);
        if tree.iter().any(|row| row.contains("p04")) && tree.join("\n").contains("↑ 3") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the tree's scroll never came home: {:?}",
            tree.join("\n")
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // AND BACK: `2` again — the monitor keeps its aim (p01) without
    // re-raising anything (the parser was warm all along).
    writer.write_all(b"2").expect("type 2 into the window");
    wait_until(&captured, &["[2] monitor: p01", "tab procs"]);

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The tree's in-flight rows throb: a daemon-side walk — the watcher's
/// file-change restart, a voice no key pressed — flips a row in flight
/// while the dashboard is already up, and the row's glyph ALTERNATES.
/// The beat frame `◉` caught on the glass proves the pulse advanced
/// past rest (a tree stuck on the resting `○` is the bug this pins:
/// the transition never armed the deadline); the pre-spawn liturgy
/// holds the raise open for seconds, so the 120ms pulses outlast the
/// poll by a wide margin. The walk concluding returns the row to the
/// alive disk.
#[test]
fn the_tree_rows_throb_while_a_daemon_side_walk_holds_the_stage() {
    let dir = temp_dir("dashboard-throb");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let app_conf = dir.join("app.conf");
    std::fs::write(&app_conf, "setting=one\n").expect("write the app config");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n\
             \x20 - name: app\n\
             \x20   cmd: /bin/sh\n\
             \x20   args: [-c, \"echo app-ready; sleep 30\"]\n\
             \x20   pre_spawn:\n\
             \x20     - cmd: /bin/sh\n\
             \x20       args: [-c, \"sleep 2\"]\n\
             \x20   watchs: [./app.conf]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE WORLD SETTLES BEFORE THE WINDOW: the app raises under its
    // own pre-spawn liturgy — the dashboard opens on the alive truth.
    post_json(&socket, "/pin", r#"{"names":["app"]}"#);
    wait_process(&socket, "app", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // The alive disk on the tree: the settled world's resting face.
    wait_until(&captured, &["[1] dashboard", "● app"]);

    // THE EDIT: the watched file changes under the run — the daemon
    // restarts the app in place, no key pressed anywhere. The row
    // goes in flight WHILE THE DASHBOARD IS UP: the transition arms
    // the pulse, and the BEAT frame lands on the glass (the poll
    // cannot know which beat it catches; the catch itself is the
    // proof — a stuck resting `○` would time out here).
    std::fs::write(&app_conf, "setting=two\n").expect("rewrite the app config");
    wait_until(&captured, &["◉ app"]);

    // THE CYCLE COMPLETES: the walk concludes (the wire's own truth —
    // restarts moved by one), and the row returns to the disk.
    wait_process(&socket, "app", |row| {
        row["state"] == "alive" && row["restarts"] == 1
    });
    wait_until(&captured, &["● app"]);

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

/// THE SELECTION AND ITS MENU: Down lights the table's cursor and
/// walks it, Enter opens the row's verb menu — the corpse's glass
/// carries the GLOBAL batch rite, the pinned alive's carries the
/// unpin flip — Esc closes (the cursor stays), and Enter on
/// `view output` is the procs modal's path: the pane selects and
/// opens. The footer speaks `enter menu` — the dashboard's one
/// advertised dispatch.
#[test]
fn the_selection_opens_the_menu_and_view_output_opens_the_pane() {
    let dir = temp_dir("dashboard-menu");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: the two livers up, the
    // crasher dead on schedule — the menu's verdicts speak over the
    // finished truth.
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
    wait_until(&captured, &["[1] dashboard · [2] monitor: api"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE CORPSE'S GLASS: Tab hands the arrows to the table — the
    // footer's `enter menu` leg rides that focus (the tree half's
    // Enter is unmapped) — then three Downs walk the cursor to
    // crasher (name-sorted: api, banisher, crasher), Enter opens the
    // state's verdict — the quartet with the batch rite last.
    writer
        .write_all(b"\t")
        .expect("Tab hands the arrows to the table");
    wait_footer(&captured, "enter menu");
    writer
        .write_all(b"\x1b[B\x1b[B\x1b[B")
        .expect("walk Down to crasher");
    writer.write_all(b"\r").expect("Enter opens the menu");
    wait_until(
        &captured,
        &["┌ crasher ", "1 view output", "4 restart crashed"],
    );

    // ESC CLOSES: the glass leaves, the cursor keeps its row.
    writer.write_all(b"\x1b").expect("Esc closes the menu");
    wait_until_gone(&captured, "1 view output");

    // THE WALK BACK: two Ups re-seat api's row; Enter opens the
    // pinned flip's verdict (unpin rides where the bit is set).
    writer.write_all(b"\x1b[A\x1b[A").expect("walk Up to api");
    writer.write_all(b"\r").expect("Enter reopens the menu");
    wait_until(&captured, &["┌ api ", "2 unpin", "3 restart"]);

    // THE QUIET DISPATCH: `3` jumps to restart, Enter fires — the
    // menu closes, the walk runs, and NO dialog rises. The tree
    // above speaks the walk (its in-flight rows throbbing); the
    // dialog never self-closes, so its title being absent AFTER the
    // wire's own conclusion proves it never rose at all.
    writer
        .write_all(b"3\r")
        .expect("jump to restart and fire it");
    wait_until_gone(&captured, "┌ api ");
    wait_process(&socket, "api", |row| {
        row["state"] == "alive" && row["restarts"] == 1
    });
    let settled_screen = screen_text(&captured);
    assert!(
        !settled_screen.contains("restart · api"),
        "the menu's verb walked quietly — no dialog ever rose: {settled_screen:?}"
    );

    // THE LOUD VERB: the menu reopens on the still-selected row, and
    // Enter on `1 view output` — the procs modal's path. The pane
    // selects and opens on the monitor screen.
    writer.write_all(b"\r").expect("Enter reopens the menu");
    wait_until(&captured, &["┌ api ", "1 view output"]);
    writer.write_all(b"\r").expect("Enter fires view output");
    wait_until(&captured, &["[2] monitor: api", "─══ api * · alive"]);

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE DASHBOARD'S GLOBALS: `R` fires the batch rite from the
/// dashboard QUIETLY (daemon-wide — no chosen pane needed; the walk
/// speaks through the tree's throbbing rows, no dialog), `z` holds
/// still here (the freeze is the monitor's own key — the dashboard
/// keeps painting), and the TABLE half advertises its selection walk
/// and its menu key only while it owns the focus (the keybind-table
/// law: the hint never lies).
#[test]
fn the_dashboard_fires_the_batch_holds_still_and_hints_the_selection() {
    let dir = temp_dir("dashboard-verbs");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: the two livers up, the
    // crasher dead on schedule — the census speaks on the landing.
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
    wait_until(&captured, &["[1] dashboard · [2] monitor: api"]);

    // THE CENSUS CHROME: the horde's crashed bucket, the footer's
    // batch leg — and the table's rule BARE (the tree owns the
    // arrows; a selection hint here would lie).
    wait_until(&captured, &["◉ 1 crashed"]);
    wait_footer(&captured, "R restart crashed");
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("↑↓ select"),
        "the unfocused table hints nothing: {screen:?}"
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // `z` HERE: inert — the dashboard keeps painting (the freeze is
    // the monitor's own; the footer standing after the beat is the
    // proof).
    writer.write_all(b"z").expect("type z into the dashboard");
    std::thread::sleep(std::time::Duration::from_millis(400));
    let screen = screen_text(&captured);
    assert!(
        screen.contains("q quit · tab procs") || screen.contains("q quit"),
        "z holds still on the dashboard — no freeze rose: {screen:?}"
    );

    // TAB: the table owns the arrows — the hint appears on the
    // table's bottom rule, and the walk answers.
    writer.write_all(b"\t").expect("Tab hands the arrows over");
    wait_until(&captured, &["↑↓ select"]);
    writer
        .write_all(b"\x1b[B")
        .expect("Down walks the selection");

    // THE WALK SEATS THE CURSOR — and the menu hint joins the walk's
    // (Enter answers wherever the cursor exists).
    wait_until(&captured, &["↑↓ select · enter menu"]);

    // TAB BACK: BOTH hints leave — the tree owns the arrows and its
    // Enter is unmapped (the menu is the table half's key); the
    // cursor persists, waiting for the table's focus to speak again.
    writer.write_all(b"\t").expect("Tab takes the arrows back");
    wait_until_gone(&captured, "↑↓ select");
    wait_until_gone(&captured, "enter menu");

    // THE BATCH, FROM THE DASHBOARD — QUIET NOW: R walks the corpse
    // back but NO dialog rises (the tree half IS the progress view —
    // its rows throb the walk); the wire's own conclusion is the
    // proof.
    writer.write_all(b"R").expect("type R into the dashboard");
    wait_process(&socket, "crasher", |row| row["state"] == "alive");
    wait_until_gone(&captured, "◉ 1 crashed");
    wait_until_gone(&captured, "R restart crashed");
    let settled_screen = screen_text(&captured);
    assert!(
        !settled_screen.contains("batch restart"),
        "the dashboard's batch rite walked quietly — no dialog ever rose: {settled_screen:?}"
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
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["[1] dashboard · [2] monitor: api"]);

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
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("┌ postgres "),
        "the left button never opens the glass: {screen:?}"
    );
    writer
        .write_all(b"\r")
        .expect("Enter opens the seated row's glass");
    wait_until(
        &captured,
        &["┌ postgres ", "1 view output", "2 unpin", "3 restart"],
    );

    // THE SEAT: the glass rides ON the row that opened it — the
    // title's line IS the selected row's own screen strip.
    let lines: Vec<String> = screen_text(&captured).lines().map(String::from).collect();
    let title_line = lines
        .iter()
        .position(|line| line.contains("┌ postgres "))
        .expect("the glass rose");
    assert_eq!(
        title_line as u16,
        postgres_row.saturating_sub(1),
        "the glass seats at the row (SGR is 1-based)"
    );

    // A CLICK ON THE GLASS'S CHROME (the title border) is inert —
    // the menu holds.
    click_at(&mut writer, 40, postgres_row);
    std::thread::sleep(Duration::from_millis(300));
    let held = screen_text(&captured);
    assert!(
        held.contains("┌ postgres "),
        "the glass's chrome is inert: {held:?}"
    );

    // THE ROW CLICK CHOOSES: `3 restart` under the pointer — the
    // cursor seats there and the verb fires QUIETLY (the walk speaks
    // in the tree; no dialog rides it). The glass closes behind the
    // choice; the wire concludes; the dialog's title absent after
    // the conclusion proves it never rose.
    click_at(&mut writer, 40, postgres_row + 3);
    wait_until_gone(&captured, "┌ postgres ");
    wait_process(&socket, "postgres", |row| {
        row["state"] == "alive" && row["restarts"] == 1
    });
    let settled_screen = screen_text(&captured);
    assert!(
        !settled_screen.contains("restart · postgres"),
        "the clicked verb walked quietly — no dialog ever rose: {settled_screen:?}"
    );

    // THE RIGHT CLICK OPENS DIRECTLY: crasher's row — the glass on
    // the clicked row, zero keys, the corpse's quartet with the
    // batch rite last, seated AT the clicked strip.
    right_click_at(&mut writer, 8, crasher_row);
    wait_until(&captured, &["┌ crasher ", "4 restart crashed"]);
    let lines: Vec<String> = screen_text(&captured).lines().map(String::from).collect();
    let title_line = lines
        .iter()
        .position(|line| line.contains("┌ crasher "))
        .expect("the glass rose");
    assert_eq!(
        title_line as u16,
        crasher_row.saturating_sub(1),
        "the glass seats at the clicked row"
    );

    // THE OUTSIDE CLICK DISMISSES: a right click on api's row — off
    // the glass — is Esc's mouse twin: the menu closes and the click
    // is CONSUMED (no second glass rose on api).
    right_click_at(&mut writer, 8, api_row);
    wait_until_gone(&captured, "┌ crasher ");
    std::thread::sleep(Duration::from_millis(300));
    let after = screen_text(&captured);
    assert!(
        !after.contains("┌ "),
        "the dismiss consumed the click: {after:?}"
    );

    // THE TREE IS CLICK-INERT: with the glass already dismissed, a
    // left press in the tree's glass seats nothing — Enter still
    // opens the seat the table holds (crasher, from the right click;
    // Enter follows the cursor, not the focus).
    click_at(&mut writer, 20, 5);
    std::thread::sleep(Duration::from_millis(300));
    let after_tree = screen_text(&captured);
    assert!(
        !after_tree.contains("┌ "),
        "the tree click opens nothing: {after_tree:?}"
    );
    writer
        .write_all(b"\r")
        .expect("Enter on the table's still-held seat");
    wait_until(&captured, &["┌ crasher "]);

    // The farewell: Esc first — the modal owns the keys, and `q`
    // under a live glass is swallowed.
    writer.write_all(b"\x1b").expect("Esc closes the glass");
    wait_until_gone(&captured, "┌ crasher ");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(_daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
