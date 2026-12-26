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

mod leaver;
mod mouse;
mod ripple;
mod sidebar;
mod threecol;
mod verbs;
mod workspace;

/// The screen split into its two halves' lines: the tree region from
/// its ` tree ` rule DOWN TO the table's rule (the rule line is the
/// tree's own now — the needle rides its tail — while the table's
/// rule belongs to neither region, so neither region's needle reads
/// the other's), the table region after the header. The assertions
/// ride the regions — a name can legitimately appear on both halves,
/// and only the region tells them apart.
fn halves(screen: &str) -> Option<(Vec<&str>, Vec<&str>)> {
    let lines: Vec<&str> = screen.lines().collect();
    let tree_start = lines.iter().position(|line| line.contains(" tree "))?;
    let header = lines
        .iter()
        .enumerate()
        .skip(tree_start + 2)
        .find_map(|(index, line)| line.contains("memory").then_some(index))?;
    Some((
        lines[tree_start..header - 1].to_vec(),
        lines[header + 1..].to_vec(),
    ))
}

/// THE TALL WINDOW'S DECODE: the churned 42-row fixtures replay the
/// capture at their own geometry — the fixed 24×80 decode would run a
/// tall frame's rows past 24 through the parser's scroll and garble
/// every row pin. The tall family is these four; the collapsed-face
/// fixture (a 24-row window) rides the default decode.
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

/// The footer poll at the tall geometry — [`wait_footer`]'s own law.
fn wait_tall_footer(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>, needle: &str) {
    let start = Instant::now();
    loop {
        let footer = tall_screen(captured)
            .lines()
            .last()
            .unwrap_or_default()
            .to_owned();
        if footer.contains(needle) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the footer never surfaced {needle:?} — last row so far: {footer:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Poll the decode until `check` holds for the split screen.
fn wait_halves(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>) -> (Vec<String>, Vec<String>) {
    let start = Instant::now();
    loop {
        let screen = tall_screen(captured);
        if let Some((tree, table)) = halves(&screen)
            && !tree.is_empty()
            && !table.is_empty()
        {
            return (
                tree.into_iter().map(String::from).collect(),
                table.into_iter().map(String::from).collect(),
            );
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
    let lines: Vec<String> = tall_screen(captured).lines().map(String::from).collect();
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
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);

    // THE STRIP IS THE LANDING'S PROOF: the dashboard tab lit, the
    // aimed monitor named beside it.
    wait_tall(&captured, &["[1] dashboard · [2] monitor: api"]);

    let start = Instant::now();
    let (tree, table) = loop {
        let (tree, table) = wait_halves(&captured);
        let joined = tree.join("\n");
        if joined.contains("api * · [default] · alive")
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

    assert!(
        tall_screen(&captured)
            .lines()
            .any(|line| line.trim_end().ends_with("memory"))
    );
    // THE TREE: the closure nests (postgres under api, the two-space
    // indent), the corpse shows (revivable — its deps are held), the
    // excluded NEVER do.
    let tree_text = tree.join("\n");
    assert!(
        tree_text.contains("api * · [default] · alive"),
        "the root's fact chain rides the dialog's face: {tree_text:?}"
    );
    // THE PIN'S SUFFIX: api rides pinned — its tree row (and table
    // name cell) wear the ASCII thumbtack; the ASCII theme reserves
    // `*` for the pin alone, so the needle is exact, and it hugs the
    // NAME — the fact chain after it, never the line's tail.
    let api_tree_row = tree
        .iter()
        .find(|row| row.contains("api * · ["))
        .expect("api's tree row");
    assert!(
        api_tree_row.contains("api * · [default]"),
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
                row.contains("* api"),
                "the pin glyph rides beside the name past the gutter's \
                 air, the name bare behind it: {row:?}"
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
    wait_tall_footer(&captured, "q quit · tab/←/→ focus");

    // THE CORNERS: the logo leads the strip, the version trails the
    // footer — the build's own fact, read here so a bump never rots
    // the pin.
    let screen = tall_screen(&captured);
    let rows: Vec<&str> = screen.lines().collect();
    assert!(
        rows.first().unwrap_or(&"").starts_with(" NECROPROC "),
        "the logo leads the strip: {:?}",
        rows.first()
    );
    assert!(
        rows.last()
            .unwrap_or(&"")
            .trim_end()
            .ends_with(&format!("v{}", env!("CARGO_PKG_VERSION"))),
        "the version trails the footer: {:?}",
        rows.last()
    );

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

/// THE SHORT WINDOW COLLAPSES: under the roof ([`collapse`]'s 40
/// terminal rows, the chrome counted back in) the dashboard is ONE
/// live half over the other's title strip — and focus keeps its
/// panel's interior at any height: the boot's table raised, Tab
/// raising the tree in its place. A resize never strands the work;
/// the panel under the cursor stays whole.
#[test]
fn the_short_window_lands_collapsed() {
    let dir = temp_dir("dashboard-collapse");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: the livers up, the
    // crasher dead on schedule — the body the face withholds would
    // have had rows to speak.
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

    // THE FACE: at 24 rows the dashboard is ONE live half over the
    // other's title strip — the boot's table focus keeps the room:
    // the tree's strip rule at row 2, the table's rule at row 3, its
    // header at row 4 and the catalog beneath, the nav leg on the
    // half's bottom rule. The strip renders no body of its own.
    let start = Instant::now();
    loop {
        let screen = screen_text_at(&captured, 24, 80);
        let lines: Vec<&str> = screen.lines().collect();
        let raised = lines.len() == 24
            && lines[2].contains(" tree ")
            && lines[3].contains(" processes ")
            && lines[4].contains("name")
            && lines[4].trim_end().ends_with("memory")
            && (5..22).any(|row| lines[row].contains("api"))
            && lines[22].contains("↑/↓ select");
        if raised {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the short window never collapsed to the raised face: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE RAISE FOLLOWS THE FOCUS: Tab hands the arrows to the tree —
    // the tree's body renders (the living story beneath its rule),
    // the table retires to its strip rule-only, the nav leg gone with
    // its body. The interior a resize withheld was the FOCUS's to
    // keep back.
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"\t").expect("Tab raises the tree");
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
            "the flip never raised the tree's body: {screen:?}"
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

/// THE PIN FAMILY'S FOREST: the pinned dependency roots BESIDE its
/// parent — `postgres` pinned while `api` holds it rides shallow
/// under `api` (the row alone; its subtree lives in its own root
/// row) and grows its own root row beside, both live. The ownership
/// law's live proof.
#[test]
fn the_pinned_dependency_roots_beside_its_parent() {
    let dir = temp_dir("dashboard-forest");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE PINS SUMMON THE PAIR: postgres alone is the law under
    // proof — pinned while `api` (unpinned) holds it — and api's own
    // pin is only the summon (its root row is where it stood anyway,
    // unreferenced).
    post_json(&socket, "/pin", r#"{"names":["api","postgres"]}"#);
    for name in ["api", "postgres"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["[1] dashboard"]);

    // THE TREE SPEAKS THE FOREST: api's row, postgres's shallow row
    // (one nest deeper), and postgres's own root row at api's own
    // edge — the pin roots regardless of nesting.
    let start = Instant::now();
    let tree = loop {
        let (tree, _table) = wait_halves(&captured);
        let joined = tree.join("\n");
        if joined.contains("api * · [default] · alive")
            && joined.contains("postgres ↩ * · [default] · alive · pid ")
            && joined.contains("postgres * · [default] · alive · pid ")
        {
            break tree;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "the tree never spoke the forest: {joined:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    let lead = |row: &str| row.len() - row.trim_start().len();
    let api_lead = tree
        .iter()
        .find(|row| row.contains("api * · [default] · alive"))
        .map(|row| lead(row))
        .expect("api's root row");
    let postgres_leads: Vec<usize> = tree
        .iter()
        .filter(|row| row.contains("postgres "))
        .map(|row| lead(row))
        .collect();
    assert_eq!(
        postgres_leads.len(),
        2,
        "the pinned dependency rides twice — shallow and rooted: {tree:?}"
    );
    assert!(
        postgres_leads.contains(&(api_lead + 2)),
        "the shallow row nests one step under its parent: {tree:?}"
    );
    assert!(
        postgres_leads.contains(&api_lead),
        "its own root row rides beside its parent's: {tree:?}"
    );
    // THE EXCLUDED STAY OUT: the never-summoned and the never-risen
    // render nowhere — the forest changes nothing else.
    let tree_text = tree.join("\n");
    assert!(
        !tree_text.contains("idler") && !tree_text.contains("banisher"),
        "the excluded stay out: {tree_text:?}"
    );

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

/// THE OVERFLOW FIXTURE: fourteen sleepers — enough members that
/// BOTH halves overflow their glass at 24×80.
fn write_overflow_config(dir: &std::path::Path, socket: &std::path::Path) -> std::path::PathBuf {
    let mut yaml = format!(
        "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n",
        socket.display()
    );
    for index in 1..=30 {
        let name = format!("p{index:02}");
        yaml.push_str(&format!(
            "  - name: {name}\n    presets:\n      - name: default\n        cmd: /bin/sleep\n        args: [60]\n      - name: pool\n        cmd: /bin/sleep\n        args: [75]\n"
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

    // All thirty alive: the tree holds a heading and thirty rows, the table thirty
    // under its header — both past any half's glass at the 42-row
    // window (the tree's body 18, the table's window 17).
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
    wait_tall(&captured, &["[1] dashboard"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE WHEEL OVER THE TREE: one notch — three rows in, the tree's
    // first visible row becomes p03 and its top rule grows the
    // needle; the table still opens on its header and p01.
    wheel_at(&mut writer, 40, 6, false);
    let start = Instant::now();
    loop {
        let (tree, table) = wait_halves(&captured);
        let first_tree = tree.iter().find(|row| row.contains("p0")).cloned();
        let table_text = table.join("\n");
        if first_tree.as_deref().is_some_and(|row| row.contains("p03"))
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
    wheel_at(&mut writer, 40, 30, false);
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
            && tree.iter().any(|row| row.contains("p03"))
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
    // dashboard's focus starts on the TABLE (the flip); Tab hands
    // them to the tree, whose scroll is the arrows' law. One Down
    // steps the tree (p03 → p04) while the table holds its
    // header-and-p01 window: the other half's law is untouched (the
    // table's arrows are the selection's now — its own E2E's
    // business).
    writer
        .write_all(b"\t")
        .expect("Tab hands the arrows to the tree");
    writer
        .write_all(b"\x1b[B")
        .expect("type Down into the window");
    let start = Instant::now();
    loop {
        let (tree, table) = wait_halves(&captured);
        let first_tree = tree.iter().find(|row| row.contains("p0")).cloned();
        let first_table = table.iter().find(|row| row.contains("p0")).cloned();
        if first_tree.as_deref().is_some_and(|row| row.contains("p04"))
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
    wait_tall(&captured, &["[1] dashboard"]);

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
    // monitor's. The slide's bound waits out first — the landing is
    // the only truth the polls read.
    writer.write_all(b"2").expect("type 2 into the window");
    wait_slide_landed();
    wait_tall(
        &captured,
        &["[2] monitor: p01", "p01 * · alive", "tab procs"],
    );

    // THE CLICK: a press on the dashboard's label goes home — the
    // logo's cells leading the strip are chrome, the label's own
    // cells start past them — and the tree's scroll came home with
    // it (the state persisted in the driver across the trip).
    click_at(&mut writer, 16, 1);
    wait_slide_landed();
    wait_tall(&captured, &["[1] dashboard", "tab/←/→ focus"]);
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
    wait_slide_landed();
    wait_tall(&captured, &["[2] monitor: p01", "tab procs"]);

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
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: app\n\
             \x20   cmd: /bin/sh\n\
             \x20   args: [-c, \"echo app-ready; sleep 30\"]\n\
             \x20   pre_spawn:\n\
             \x20     - cmd: /bin/sh\n\
             \x20       args: [-c, \"sleep 2\"]\n\
             \x20   watches: [./app.conf]\n",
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
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);

    // The alive disk on the tree: the settled world's resting face.
    wait_tall(&captured, &["[1] dashboard", "● app"]);

    // THE EDIT: the watched file changes under the run — the daemon
    // restarts the app in place, no key pressed anywhere. The row
    // goes in flight WHILE THE DASHBOARD IS UP: the transition arms
    // the pulse, and the BEAT frame lands on the glass (the poll
    // cannot know which beat it catches; the catch itself is the
    // proof — a stuck resting `○` would time out here).
    std::fs::write(&app_conf, "setting=two\n").expect("rewrite the app config");
    wait_tall(&captured, &["◉ app"]);

    // THE CYCLE COMPLETES: the walk concludes (the wire's own truth —
    // restarts moved by one), and the row returns to the disk.
    wait_process(&socket, "app", |row| {
        row["state"] == "alive" && row["restarts"] == 1
    });
    wait_tall(&captured, &["● app"]);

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

/// THE FLUSH PARK: the table's cursor wrapped to the last row
/// of the thirty — the KEYS drag the window (the settle law at key
/// time) until the answer clamps at the CEILING (`len − budget`):
/// the seat parks ON the bottom rule's shoulder, the catalog's last
/// row the window's floor — no blanks where the catalog ends (the
/// old law parked the seat two rows above the rule over two rows of
/// empty air).
#[test]
fn the_cursor_parks_flush_on_the_bottom_rule() {
    let dir = temp_dir("dashboard-park");
    let socket = dir.join("daemon.sock");
    let config = write_overflow_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // All thirty alive: the table thirty under its header, seventeen
    // the body's budget at the 42-row window — the walk's own rig.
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
    wait_tall(&captured, &["[1] dashboard"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE FIRST PRESS lights row 0 — the `>` on p01 at the body's
    // head (header 22, body 23), no window moved.
    writer
        .write_all(b"\x1b[B")
        .expect("type Down into the window");
    let start = Instant::now();
    loop {
        let lines: Vec<String> = tall_screen(&captured).lines().map(String::from).collect();
        let lit = lines.len() == 42 && lines[23].starts_with("> * p01 ");
        if lit {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the first press never lit row 0: {:?}",
            lines.join("\n")
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE WRAP: Up from row 0 wraps to the last row — the law drags
    // the window to the CEILING (30 − 17 = 13; the flush park): the
    // `>` parks at row 39 (the last data row, ON the bottom rule's
    // shoulder at 40), p14 the window's new head, rows 38 and 39
    // NAMING p29 and p30 where the old law asserted empty air, the
    // nav leg still on the rule.
    writer
        .write_all(b"\x1b[A")
        .expect("type Up into the window");
    let start = Instant::now();
    loop {
        let lines: Vec<String> = tall_screen(&captured).lines().map(String::from).collect();
        let parked = lines.len() == 42
            && lines[23].starts_with("  * p14 ")
            && lines[38].contains("p29")
            && lines[39].starts_with("> * p30 ")
            && lines[40].contains("↑/↓ select");
        if parked {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the cursor never parked flush on the bottom rule: {:?}",
            lines.join("\n")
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
