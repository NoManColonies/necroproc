//! The bare tree's leaver E2E: an unpin backspaces its row away —
//! the staircase's blank runs on the transcript, the file's own
//! probe (`blank_runs`; helpers.rs sits at the law).

use super::*;

/// THE STAIRCASE'S READER, the bare file's own: the raw bytes walked as the pen writes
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

/// AN UNPIN BACKSPACES THE BARE TREE: `necroproc tree` over the
/// mixed world — banisher pinned and alive; the unpin verb from the
/// suite walks it to rest, the row HOLDS ITS LINE while its text is
/// backspaced from the right (the bare loop's own arm deriving the
/// beat at the draw's tail), and the staircase's blank runs land on
/// banisher's row before the close takes the line away.
#[test]
fn an_unpin_backspaces_the_bare_tree() {
    let dir = temp_dir("bare-leaver");
    let socket = dir.join("daemon.sock");
    let config = write_mixed_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: banisher raised pinned and
    // alive — the bare window's first sight seeds silently.
    post_json(&socket, "/pin", r#"{"names":["banisher"]}"#);
    wait_process(&socket, "banisher", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tree(&dir, &[], &[]);
    wait_until(&captured, &["banisher * · "]);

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

    // THE UNPIN, from the suite: the walk to rest, the ghost's
    // flight, the close.
    post_json(&socket, "/unpin", r#"{"names":["banisher"]}"#);
    wait_process(&socket, "banisher", |row| row["state"] == "banished");
    wait_until_gone(&captured, "banisher · ");

    // THE ARM: a staircase pair on banisher's row.
    let runs = blank_runs(&captured, 0);
    assert!(
        staircase_pair(&runs, (row_index + 1) as u16, glyph_col),
        "the row never backspaced"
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
