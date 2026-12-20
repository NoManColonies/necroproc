//! The leaver's E2Es under a REAL pty: an unpin backspaces its tree
//! row away (the staircase's blank runs on the transcript — two
//! all-blank runs with one right end, the later beginning further
//! left, per paint), a seated category's switch leaves instantly (no
//! staircase anywhere in the tree's body) while a real departure
//! under the seat still backspaces. The file owns its probe
//! (`blank_runs` — the raw bytes walked as the pen writes them;
//! helpers.rs sits at the law).

use super::*;

/// The raw transcript's length — the byte a stroke speaks from.
fn transcript_len(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>) -> usize {
    captured
        .lock()
        .expect("the capture lock cannot be poisoned")
        .len()
}

/// THE STAIRCASE'S READER: the raw bytes walked as the pen writes
/// them — `ESC[row;colH` moves the pen and ends the run, other
/// escape sequences are skipped, printable chars are cells — and
/// every run each screen row took (its 1-based row, its start
/// column, the DRAW it landed in — the cursor-hide `ESC[?25l` ends
/// every draw, the runs' third field counts the hides seen so far —
/// and its text). Only the bytes from `skip` on.
fn blank_runs(
    captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    skip: usize,
) -> Vec<(u16, u16, u32, String)> {
    let raw = {
        let guard = captured
            .lock()
            .expect("the capture lock cannot be poisoned");
        String::from_utf8_lossy(&guard[skip.min(guard.len())..]).into_owned()
    };
    let mut runs: Vec<(u16, u16, u32, String)> = Vec::new();
    let mut chars = raw.chars().peekable();
    let mut pen = (1u16, 1u16);
    let mut draw = 0u32;
    let mut current: Option<(u16, u16, u32, String)> = None;
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    let mut params = String::new();
                    let mut final_byte = '\0';
                    for c in chars.by_ref() {
                        if c.is_ascii_alphabetic() {
                            final_byte = c;
                            break;
                        }
                        params.push(c);
                    }
                    // THE DRAW'S OWN HIDE: `?25l` closes a frame — the
                    // runs after it land in the next draw.
                    if final_byte == 'l' && params.contains("?25") {
                        draw += 1;
                    }
                    // A CUP moves the pen whole; a CHA its column.
                    if final_byte == 'H' || final_byte == 'f' {
                        let mut parts = params.split(';');
                        let row: u16 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(1);
                        let col: u16 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(1);
                        pen = (row.max(1), col.max(1));
                        if let Some(old) = current.take() {
                            runs.push(old);
                        }
                    } else if final_byte == 'G' {
                        let col: u16 = params
                            .split(';')
                            .next()
                            .and_then(|p| p.parse().ok())
                            .unwrap_or(1);
                        pen.1 = col.max(1);
                        if let Some(old) = current.take() {
                            runs.push(old);
                        }
                    }
                }
                Some(']') => {
                    // An OSC: skip to its terminator.
                    chars.next();
                    for c in chars.by_ref() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {
                    // Any other escape: its one rider byte skipped.
                    chars.next();
                }
            }
            continue;
        }
        if c == '\r' || c == '\n' || c == '\x08' || c == '\x07' || c == '\t' {
            if let Some(old) = current.take() {
                runs.push(old);
            }
            continue;
        }
        if (c as u32) < 0x20 {
            continue;
        }
        // A printable cell lands at the pen.
        let (row, col) = pen;
        match &mut current {
            Some((r, start, _, text))
                if *r == row && *start + text.chars().count() as u16 == col =>
            {
                text.push(c);
            }
            _ => {
                if let Some(old) = current.take() {
                    runs.push(old);
                }
                current = Some((row, col, draw, String::from(c)));
            }
        }
        pen.1 = pen.1.saturating_add(1);
    }
    if let Some(last) = current.take() {
        runs.push(last);
    }
    runs
}

/// A STAIRCASE PAIR on `row`: all-blank runs on the row (both
/// beginning right of `from`) landing in TWO OR MORE DRAWS. Only the
/// staircase writes it: a row's text holds no two adjacent blanks
/// and a vacated row's clear is ONE draw whole, while the
/// backspace's paints land the erased cells as blank runs draw after
/// draw — and the close's own clear follows them in a draw of its
/// own (the face's own spaces ride silent in the diff, so the runs
/// gap where the words had air).
fn staircase_pair(runs: &[(u16, u16, u32, String)], row: u16, from: u16) -> bool {
    let mut draws: Vec<u32> = runs
        .iter()
        .filter(|(r, start, _, text)| {
            *r == row && *start > from && !text.is_empty() && text.chars().all(|c| c == ' ')
        })
        .map(|(_, _, draw, _)| *draw)
        .collect();
    draws.sort_unstable();
    draws.dedup();
    draws.len() >= 2
}

/// The screen row (1-based) of the line naming `needle` at the wide
/// decode — the sidebar rows' own seats (the sidebar E2E's stroke).
fn wide_row_of(
    captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    cols: u16,
    needle: &str,
) -> u16 {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let screen = screen_text_at(captured, 42, cols);
        if let Some(row) = screen.lines().position(|line| line.contains(needle)) {
            return row as u16 + 1;
        }
        assert!(
            Instant::now() < deadline,
            "the wide screen never contained {needle:?}: {screen}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// THE UNPIN BACKSPACES THE TREE ROW: the dashboard at 24×80 (the
/// collapse face — Tab raises the tree), banisher pinned and alive;
/// the unpin verb from the suite walks it to rest, the row HOLDS ITS
/// LINE while its text is backspaced from the right (the staircase's
/// blank runs on the transcript — a pair on banisher's row), and the
/// close takes the line away.
#[test]
fn an_unpin_backspaces_the_tree_row() {
    let dir = temp_dir("leaver-unpin");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE WORLD SETTLES BEFORE THE WINDOW: banisher raised pinned and
    // alive — the window's first sight seeds silently.
    post_json(&socket, "/pin", r#"{"names":["banisher"]}"#);
    wait_process(&socket, "banisher", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_screen_at(&captured, 24, 80, "[1] dashboard");

    // TAB RAISES THE TREE: the collapse face keeps the focused half's
    // body — banisher's row reads whole.
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"\t").expect("Tab raises the tree");
    wait_screen_at(&captured, 24, 80, "banisher * ·");

    // THE ROW, and the glyph's column — where the staircase must
    // begin its descent.
    let screen = screen_text(&captured);
    let (row_index, line): (usize, &str) = screen
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("banisher * · "))
        .expect("banisher's tree row");
    let glyph_col = line
        .bytes()
        .position(|b| b != b' ')
        .expect("the row speaks") as u16
        + 1;

    // THE UNPIN, from the suite: alive → stopping → stopped — the
    // row leaves the tree and its ghost flies (~300ms of staircase).
    post_json(&socket, "/unpin", r#"{"names":["banisher"]}"#);
    wait_process(&socket, "banisher", |row| row["state"] == "banished");
    wait_until_gone(&captured, "banisher · ");

    // THE ARM: a staircase pair on banisher's row — two all-blank
    // runs, one right end, the later beginning further left.
    let runs = blank_runs(&captured, 0);
    assert!(
        staircase_pair(&runs, (row_index + 1) as u16, glyph_col),
        "the row never backspaced: runs on row {} are {:?}",
        row_index + 1,
        runs.iter()
            .filter(|(r, _, _, _)| *r == (row_index + 1) as u16)
            .collect::<Vec<_>>()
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

/// A CATEGORY SWITCH LEAVES INSTANTLY AND A REAL LEAVE UNDER THE
/// SEAT STILL BACKSPACES: the categories world at 42×130, alpha,
/// beta and solo pinned and alive — a click on `web · 2` seats the
/// category, the tree re-roots at once and alpha is gone with no
/// staircase anywhere in the tree's body (THE EXEMPTION); then the
/// unpin verb on `solo` — a real departure under the seat — its
/// ghost's staircase pair on solo's own row.
#[test]
fn a_category_switch_leaves_instantly_and_a_real_leave_under_the_seat_still_backspaces() {
    let dir = temp_dir("leaver-switch");
    let socket = dir.join("daemon.sock");
    let config = write_categories_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world alive: the tree speaks three unreferenced roots.
    post_json(&socket, "/pin", r#"{"names":["alpha","beta","solo"]}"#);
    for name in ["alpha", "beta", "solo"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 130, &[], &[]);
    wait_screen_at(&captured, 42, 130, "● alpha *");

    // SOLO'S SEAT: the screen row its tree row stands on — the pair's
    // home when it leaves under the seat.
    let solo_row = wide_row_of(&captured, 130, "● solo *");

    // THE CLICK'S BYTE: everything after is the switch's transcript.
    let at_click = transcript_len(&captured);
    let mut writer = master.take_writer().expect("take the pty writer");
    let web_row = wide_row_of(&captured, 130, "web · 2");
    click_at(&mut writer, 5, web_row);
    wait_screen_at(&captured, 42, 130, "tree · web");
    wait_screen_gone_at(&captured, 42, 130, "● alpha");

    // THE EXEMPTION: from the click's byte on, NO row of the tree's
    // body (the rows between the two rules, right of the sidebar's
    // nineteen cells) carries a staircase pair — alpha left at once.
    let lines: Vec<String> = screen_text_at(&captured, 42, 130)
        .lines()
        .map(String::from)
        .collect();
    let tree_rule = lines
        .iter()
        .position(|line| line.contains(" tree "))
        .expect("the tree rule");
    let table_rule = lines
        .iter()
        .position(|line| line.contains(" processes "))
        .expect("the table rule");
    let runs = blank_runs(&captured, at_click);
    for row in (tree_rule + 2)..=table_rule {
        assert!(
            !staircase_pair(&runs, row as u16, 19),
            "the switch backspaced row {row} — runs: {:?}",
            runs.iter()
                .filter(|(r, _, _, _)| *r == row as u16)
                .collect::<Vec<_>>()
        );
    }

    // THE REAL LEAVE: the unpin verb on `solo` (the seated category
    // selects it) — its ghost's staircase pair on solo's own row.
    post_json(&socket, "/unpin", r#"{"names":["solo"]}"#);
    wait_process(&socket, "solo", |row| row["state"] == "banished");
    wait_screen_gone_at(&captured, 42, 130, "solo · ");
    let runs = blank_runs(&captured, 0);
    assert!(
        staircase_pair(&runs, solo_row, 19),
        "solo's row never backspaced: runs on row {solo_row} are {:?}",
        runs.iter()
            .filter(|(r, _, _, _)| *r == solo_row)
            .collect::<Vec<_>>()
    );

    // The farewell.
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
