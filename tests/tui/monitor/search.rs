use super::*;
use crate::common::decode::Paint;
use crate::screen::bold_at;
use crate::screen::dim_at;
use portable_pty::PtySize;

#[test]
fn slash_freezes_before_the_first_key_and_hardcopies_the_committed_page() {
    let dir = temp_dir("search-monk");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_monk(&config, &socket);
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "monk"], &[]);
    let mut writer = master.take_writer().unwrap();
    wait_until(&captured, &["monk · idle", "/ search"]);
    assert!(
        screen_text(&captured)
            .lines()
            .nth(22)
            .unwrap()
            .contains("/ search")
    );
    assert!(!footer_text(&captured).contains("/ search"));
    writer.write_all(b"/").unwrap();
    wait_until(&captured, &["monk · idle /"]);
    let screen = screen_text(&captured);
    let title = screen.lines().nth(2).unwrap();
    let slash = title.chars().position(|c| c == '/').unwrap() as u16;
    assert_eq!(fg_at(&captured, 24, 80, 2, slash), Paint::Idx(3));
    assert_eq!(cursor_at(&captured, 24, 80), Some((2, slash + 1)));
    pin_alive(&dir, &socket, "monk");
    wait_until(&captured, &["monk * · alive"]);
    writer.write_all(b"verse").unwrap();
    wait_until(&captured, &["/verse", "0 matches"]);
    assert!(!screen_text(&captured).contains("verse 39"));
    writer.write_all(b"\x1b").unwrap();
    wait_until(&captured, &["verse 39", "live tail"]);
    writer.write_all(b"/verse 3").unwrap();
    wait_until(
        &captured,
        &["10 matches", "@@@ 13 ", "verse 27", "verse 39"],
    );
    let screen = screen_text(&captured);
    assert_eq!(screen.matches("@@@ 13 ").count(), 1);
    assert!(screen.contains("@@@ end"));
    assert!(!screen.contains("p unpin") && !screen.contains("z freeze"));
    assert!(!screen.contains("verse 26"));
    let opening = line_row_of(&captured, "@@@ 13 ");
    let end = line_row_of(&captured, "@@@ end");
    let check_rules = |hovered: bool| {
        let start = std::time::Instant::now();
        loop {
            let frame = decode::screen(&captured.lock().unwrap(), 24, 80);
            let style = |row: u16, col| {
                let y = row - 1;
                (
                    frame.cell(y, col).unwrap().fg(),
                    bold_at(&frame, y, col),
                    dim_at(&frame, y, col),
                )
            };
            let dim = (Paint::Default, false, true);
            let expected = if hovered {
                (Paint::Idx(6), true, false)
            } else {
                dim
            };
            if [0, 69, 79]
                .into_iter()
                .all(|col| style(opening, col) == expected && style(end, col) == dim)
            {
                return;
            }
            assert!(
                start.elapsed() < WAIT_BUDGET,
                "hovered={hovered}, opening={:?}, end={:?}",
                style(opening, 0),
                style(end, 0)
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    check_rules(false);
    move_at(&mut writer, 70, opening);
    check_rules(true);
    move_at(&mut writer, 70, end);
    check_rules(false);
    click_at(&mut writer, 70, end);
    move_at(&mut writer, 70, opening);
    click_at(&mut writer, 70, opening);
    wait_until(&captured, &["@@@ 16 ", "verse 24", "10 matches ↑ 1"]);
    assert!(!screen_text(&captured).contains("verse 23"));
    click_at(&mut writer, 70, opening);
    wait_until(&captured, &["@@@ 19 ", "verse 21", "10 matches ↑ 4"]);
    assert!(!screen_text(&captured).contains("verse 20"));
    writer.write_all(b"\x7f").unwrap();
    wait_until(&captured, &["30 matches", "verse 39"]);
    assert!(!screen_text(&captured).contains("verse 10"));
    move_at(&mut writer, 40, 10);
    wait_until(&captured, &["┃"]);
    writer.write_all(b"\x1b[<0;80;22M").unwrap();
    drag_to(&mut writer, 80, 4);
    wait_until(&captured, &["30 matches ↑", "verse 10"]);
    drag_to(&mut writer, 80, 22);
    writer.write_all(b"\x1b[<0;80;22m").unwrap();
    wait_until(&captured, &["verse 39", "┃"]);
    wheel(&mut writer, 1, true);
    wait_until(&captured, &["30 matches ↑ 3"]);
    writer.write_all(b"\r").unwrap();
    writer.write_all(b"z").unwrap();
    wait_until(
        &captured,
        &[
            "search verse  · 30 matches",
            "press any key to re-enter",
            "verse 21",
        ],
    );
    assert!(!screen_text(&captured).contains("q quit"));
    assert!(!screen_text(&captured).contains('┃'));
    // The hardcopy hands the terminal back in cooked mode.
    writer.write_all(b"\n").unwrap();
    wait_until(&captured, &["30 matches ↑ 3", "z freeze"]);
    let screen = screen_text(&captured);
    assert!(!screen.contains("q quit") && !screen.contains("p unpin"));
    assert!(screen.contains("/ search") && screen.contains("↑/↓ scroll"));
    writer.write_all(b"\x1b").unwrap();
    wait_until(&captured, &["live tail", "verse 39", "q quit", "p unpin"]);
    writer.write_all(b"q").unwrap();
    wait_for_exit(&mut child, &captured);
    reader_thread.join().unwrap();
}

#[test]
fn coloured_sections_scroll_and_reflow_on_master_resize() {
    let dir = temp_dir("search-scribe");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    crate::configs::extend_with_scribe(&config, &socket);
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "scribe"], &[]);
    let mut writer = master.take_writer().unwrap();
    wait_until(&captured, &["scribe · idle"]);
    pin_alive(&dir, &socket, "scribe");
    wait_until(&captured, &["context 39"]);
    writer.write_all(b"/ink\r").unwrap();
    wait_until(&captured, &["3 matches", "@@@ 8 ", "@@@ 12 ", "InkMark 35"]);
    assert!(!screen_text(&captured).contains("InkMark 15"));
    wheel(&mut writer, 4, true);
    wait_until(
        &captured,
        &[
            "@@@ 28 ",
            "@@@ 22 ",
            "@@@ 18 ",
            "InkMark 15",
            "3 matches ↑ 11",
        ],
    );
    let y = line_row_of(&captured, "InkMark 15") - 1;
    assert_eq!(fg_at(&captured, 24, 80, y, 0), Paint::Idx(4));
    assert_eq!(bg_at(&captured, 24, 80, y, 0), Paint::Idx(1));
    assert_eq!(fg_at(&captured, 24, 80, y, 3), Paint::Idx(1));
    assert_eq!(bg_at(&captured, 24, 80, y, 3), Paint::Idx(4));
    // The closing rule sits four rows below the hit. Three new
    // context rows fill the gap to the next section exactly.
    click_at(&mut writer, 1, y + 5);
    wait_until(&captured, &["context 19", "context 21", "InkMark 25"]);
    let merged = screen_text(&captured);
    assert!(merged.contains("@@@ 28 ") && merged.contains("@@@ 12 "));
    assert!(!merged.contains("@@@ 22 ") && !merged.contains("@@@ 18 "));
    master
        .resize(PtySize {
            rows: 24,
            cols: 50,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    wait_screen_at(&captured, 24, 50, "@@@ 12 ");
    let screen = screen_text_at(&captured, 24, 50);
    assert!(
        screen.contains("InkMark 35") && !screen.contains("InkMark 15"),
        "{screen}"
    );
    assert!(!screen.contains("matches ↑"));
    writer.write_all(b"q").unwrap();
    wait_for_exit(&mut child, &captured);
    reader_thread.join().unwrap();
}
