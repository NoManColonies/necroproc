//! The ripple's E2Es: a crash ripples its tree row and its table row
//! — the birth tint on the transcript, a rung of the page→red ladder
//! above it (the beat's own arm), the rows resting again — and a
//! summon ripples cyan then green, the order never inverting. The
//! file owns its bg probe (a vt100 cell's bgcolor; [`fg_at`]'s twin
//! — helpers.rs sits at the law).

use super::*;

/// The bg probe: one vt100 cell's bgcolor at the tall decode —
/// [`fg_at`]'s twin, owned here.
fn bg_at(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>, row: u16, col: u16) -> vt100::Color {
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let mut parser = vt100::Parser::new(
        42.try_into().expect("the probe rows fit"),
        80.try_into().expect("the probe cols fit"),
        0,
    );
    parser.process(&guard[..]);
    parser
        .screen()
        .cell(row, col)
        .expect("the probed cell sits inside the grid")
        .bgcolor()
}

/// The raw transcript, decoded lossy — the SGR bytes are the pins
/// (the birth tint and the ladder's rungs never touch the text).
fn transcript(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>) -> String {
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    String::from_utf8_lossy(&guard[..]).into_owned()
}

/// Poll the transcript until the needle lands, its byte position
/// returned.
fn wait_transcript(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>, needle: &str) -> usize {
    let start = Instant::now();
    loop {
        let raw = transcript(captured);
        if let Some(at) = raw.find(needle) {
            return at;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "the transcript never spoke {needle:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Poll until any ladder rung lands AFTER `after` — the arm's own
/// proof (a later frame painted; without the beat only the birth
/// would be). The rungs are the 0.8-peak ladder's page→red mixes:
/// the swell's rungs at the origin cells (320…800‰), the travel's
/// front tips behind them.
fn wait_rung(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>, after: usize) {
    const RUNGS: [&str; 7] = [
        "109;56;64",
        "143;63;69",
        "178;70;74",
        "212;76;79",
        "203;75;78",
        "195;73;76",
        "186;71;75",
    ];
    let start = Instant::now();
    loop {
        let raw = transcript(captured);
        for rung in RUNGS {
            let needle = format!("48;2;{rung}");
            if let Some(at) = raw.find(&needle)
                && at > after
            {
                return;
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "no ladder rung after the birth — the beat never armed"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A screen line's text extent — its first to its last non-blank
/// column (the ripple's own strip: the pad and the indent are
/// blanks on the glass too).
fn extent(line: &str) -> (u16, u16) {
    let first = line
        .bytes()
        .position(|b| b != b' ')
        .expect("the row speaks");
    let last = line
        .bytes()
        .rposition(|b| b != b' ')
        .expect("the row speaks");
    (first as u16, last as u16)
}

/// THE CRASH RIPPLES BOTH ROWS: the dashboard over a living monk —
/// its pid read off its tree row, SIGTERM straight from the suite —
/// the transcript holds the birth tint (the page's wash 160‰ toward
/// red — the 0.8 peak's first rung — on the tree row's text's LEFT
/// edge at the frame that first shows the word), a ladder rung above
/// it (a later frame painted), and within two seconds the middle of
/// monk's tree TEXT and the centre cell of its table row read their
/// rows' first cell's bg again (the heal).
#[test]
fn a_crash_ripples_the_tree_row_and_the_table_row() {
    let dir = temp_dir("ripple-crash");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    extend_with_monk(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE WORLD SETTLES BEFORE THE WINDOW: monk raised pinned and
    // alive — the window's first sight seeds silently, so the ONLY
    // change it ever diffs is the suite's SIGTERM.
    post_json(&socket, "/pin", r#"{"names":["monk"]}"#);
    wait_process(&socket, "monk", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["monk"]);

    // THE PID, off monk's tree row (the table's pid column abuts the
    // uptime's digits at seven digits — the tree's `pid N` speaks
    // unambiguous).
    let tree = wait_halves(&captured).0;
    let row = tree
        .iter()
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
    wait_tall(&captured, &["crashed"]);

    // THE BIRTH: the page's wash 160‰ toward red — the LEFT edge of
    // monk's tree text at frame 0, the frame that first shows the
    // word showing the ripple (no clock raced; the tree's ripple is
    // born at its text's left edge).
    let birth = wait_transcript(&captured, "48;2;74;49;59");
    // THE ARM: a rung of the page→red ladder above the birth's — a
    // later frame painted.
    wait_rung(&captured, birth);

    // THE REST: within two seconds the middle of monk's tree TEXT
    // and the centre cell of its table row read their rows' first
    // cell's bg again — the heal frame repainted the base.
    let start = Instant::now();
    loop {
        let screen = tall_screen(&captured);
        let lines: Vec<&str> = screen.lines().collect();
        let header = lines
            .iter()
            .position(|line| line.contains("memory"))
            .expect("the table header rules the bottom half");
        let rested = (|| {
            // THE TREE ROW: monk's line above the header, its text
            // extent's middle against the row's first cell.
            let tree = lines[..header]
                .iter()
                .rposition(|line| line.contains("monk"))?;
            let (first_col, last_col) = extent(lines[tree]);
            let mid = (first_col + last_col) / 2;
            if bg_at(&captured, tree as u16, mid) != bg_at(&captured, tree as u16, 0) {
                return None;
            }
            // THE TABLE ROW: monk's line below the header, its
            // centre cell against the row's first cell.
            let table = lines[header + 1..]
                .iter()
                .position(|line| line.contains("monk"))?
                + header
                + 1;
            if bg_at(&captured, table as u16, 40) != bg_at(&captured, table as u16, 0) {
                return None;
            }
            Some(())
        })();
        if rested.is_some() {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "the rows never rested: {:?}",
            screen
        );
        std::thread::sleep(Duration::from_millis(20));
    }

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

/// THE SUMMON RIPPLES CYAN THEN GREEN: the mixed world, `idler`
/// never summoned, the dashboard up over it — the pin verb from the
/// suite raises it, and the row that just entered the tree births
/// the GREEN ripple on the transcript (the page's wash 160‰ toward
/// green — the 0.8 peak's first rung, at the text's left edge); if
/// the walk's transit was seen the CYAN birth stands BEFORE it — the
/// order never inverts — and the text's middle rests again.
#[test]
fn a_summon_ripples_cyan_then_green() {
    let dir = temp_dir("ripple-summon");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE WORLD SETTLES BEFORE THE WINDOW: the livers up, the
    // crasher dead on schedule, `idler` never summoned — out of the
    // tree, and silent in the sight.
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
    wait_tall(&captured, &["api"]);

    // THE PIN'S SUMMON, from the suite: idler comes alive —
    // idle → summoning → rising → alive.
    post_json(&socket, "/pin", r#"{"names":["idler"]}"#);

    // THE GREEN BIRTH: the row that just entered the tree, the
    // page's wash 160‰ toward Dracula's green.
    let green = wait_transcript(&captured, "48;2;46;75;65");
    // THE CYAN BIRTH BEFORE IT — the transit seen or missed (the
    // summoning frames ride between paints), but the order never
    // inverts.
    let raw = transcript(&captured);
    if let Some(cyan) = raw.find("48;2;56;73;86") {
        assert!(cyan < green, "the order never inverts: cyan then green");
    }

    // THE REST: idler's tree text middle reads the row's first
    // cell's bg again within two seconds.
    let start = Instant::now();
    loop {
        let screen = tall_screen(&captured);
        let lines: Vec<&str> = screen.lines().collect();
        let header = lines
            .iter()
            .position(|line| line.contains("memory"))
            .expect("the table header rules the bottom half");
        let rested = lines[..header]
            .iter()
            .rposition(|line| line.contains("idler"))
            .map(|tree| {
                let (first_col, last_col) = extent(lines[tree]);
                let mid = (first_col + last_col) / 2;
                bg_at(&captured, tree as u16, mid) == bg_at(&captured, tree as u16, 0)
            });
        if rested == Some(true) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "idler's row never rested: {:?}",
            screen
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
