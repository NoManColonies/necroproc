//! The keybind catalog on glass: `?` raises the active page's
//! listing — the sentences speaking whole — the footer keeping the
//! toggle's own leg (`? hint`) under the glass, `?` itself toggling
//! it closed, Esc returning the live footer. And the footer's truth
//! under the modal family: the glass speaks its leg, the verb menu
//! (non-toggleable) blanks the row whole.

use std::io::Write as _;

use crate::common::*;
use crate::helpers::*;

/// The screen decode at the tall geometry — the dashboard landing's
/// 42-row window ([`spawn_tui_at`]'s explicit ritual).
fn tall_screen(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>) -> String {
    screen_text_at(captured, 42, 80)
}

/// The needle poll at the tall geometry — [`wait_until`]'s own law.
fn wait_tall(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>, needles: &[&str]) {
    let start = std::time::Instant::now();
    loop {
        let screen = tall_screen(captured);
        if needles.iter().all(|needle| screen.contains(needle)) {
            return;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(20),
            "the window never rendered {needles:?} — screen so far: {screen:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// The retirement poll at the tall geometry — [`wait_until_gone`]'s
/// own law.
fn wait_tall_gone(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>, needle: &str) {
    let start = std::time::Instant::now();
    loop {
        if !tall_screen(captured).contains(needle) {
            return;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(20),
            "{needle:?} never left the screen"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// THE CATALOG'S ARC, THE DASHBOARD PAGE: `?` opens on the no-flag
/// landing — the sentences whole (the `q` row's full sentence and
/// the H/L rows beside the tab family, unwrapped at this width, the
/// dashboard's own surfaces naming the listing) — and the footer
/// under the glass keeps the toggle's own leg (`? hint`), the one
/// control that still answers. `?` itself closes the glass — the
/// live footer returning — a third press raising it again, and Esc
/// closing in one tap.
#[test]
fn the_keybind_catalog_opens_speaks_and_toggles_closed() {
    let dir = temp_dir("keybind-catalog");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_forest(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["q quit"]);

    let mut writer = master.take_writer().expect("take the pty writer");
    // `?` OPENS: the catalog rises on the dashboard's listing — the
    // `q` row's full sentence whole (a wrap would split it across
    // lines and the needle would never land), the H/L rows riding
    // beside the tab family.
    writer.write_all(b"?").expect("type ? into the window");
    wait_tall(
        &captured,
        &[
            "keybinds",
            "Categories",
            "Quit application (leave daemon continue running)",
            "Previous tab",
            "Next tab",
            "↑/↓ scroll · esc close",
        ],
    );

    let initial = tall_screen(&captured);
    let (top, title) = initial
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("keybinds"))
        .unwrap();
    let x = title.chars().position(|c| c == '\u{2512}').unwrap() as u16;
    assert_eq!(
        fg_at(&captured, 42, 80, top as u16, x),
        decode::Paint::Rgb(0xbd, 0x93, 0xf9)
    );
    let col = x + 1;
    let first = top as u16 + 1;
    let last = first + 19;
    click_at(&mut writer, col, last);
    wait_tall(
        &captured,
        &[
            "esc close \u{251a}",
            "Open preset selector for the selected process",
        ],
    );
    write!(writer, "\x1b[<0;{col};{last}M").unwrap();
    drag_to(&mut writer, col, last - 3);
    wait_tall(&captured, &["esc close \u{255c}"]);
    let mid = tall_screen(&captured);
    let edge = |y| mid.lines().nth(y).unwrap().chars().nth(x as usize).unwrap();
    assert_eq!(edge(top), '\u{2556}');
    assert_eq!(edge(top + 3), '\u{2503}');
    drag_to(&mut writer, col, last - 6);
    write!(writer, "\x1b[<0;{col};{}m", last - 6).unwrap();
    writer.flush().unwrap();
    wait_tall(
        &captured,
        &[
            "\u{2512}",
            "Quit application (leave daemon continue running)",
        ],
    );

    // THE CAPPED GLASS SCROLLS ON DOWN/UP: Dashboard's 25-row catalog
    // caps at 20 cells (18 inner rows), so the bottom rows sit below
    // the fold until Down scrolls them into view, and Up brings the
    // top back.
    let before_scroll = tall_screen(&captured);
    assert!(
        !before_scroll.contains("Open preset selector for the selected process"),
        "bottom catalog row starts below the 20-cell cap: {before_scroll:?}"
    );
    writer
        .write_all(b"\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B\x1b[B")
        .expect("scroll down to catalog tail");
    wait_tall(
        &captured,
        &["Table", "Open preset selector for the selected process"],
    );
    writer
        .write_all(b"\x1b[A\x1b[A\x1b[A\x1b[A\x1b[A\x1b[A\x1b[A\x1b[A")
        .expect("scroll back up to catalog top");
    wait_tall(
        &captured,
        &["Quit application (leave daemon continue running)"],
    );
    // Silent vim aliases `j`/`k` ride the same scroll seat.
    writer
        .write_all(b"jjjjjjjj")
        .expect("scroll down with j to catalog tail");
    wait_tall(
        &captured,
        &["Open preset selector for the selected process"],
    );
    writer
        .write_all(b"kkkkkkkk")
        .expect("scroll back up with k to catalog top");
    wait_tall(
        &captured,
        &["Quit application (leave daemon continue running)"],
    );

    // THE FOOTER'S TRUTH UNDER THE GLASS: the catalog is toggleable —
    // the row speaks the toggle's own leg alone.
    let footer = footer_text_at(&captured, 42, 80);
    assert_eq!(footer, "? hint", "the glass keeps its toggle leg");

    // THE TOGGLE: `?` a second time closes the glass — the live
    // footer returns — and a third raises the catalog again.
    writer
        .write_all(b"?")
        .expect("type ? again to toggle close");
    wait_tall_gone(&captured, "keybinds");
    wait_tall(&captured, &["q quit"]);
    writer
        .write_all(b"?")
        .expect("type ? a third time to re-open");
    wait_tall(&captured, &["keybinds", "esc close"]);

    // ESC CLOSES: the live footer returns, the glass gone.
    writer.write_all(b"\x1b").expect("tap escape");
    wait_tall_gone(&captured, "keybinds");
    wait_tall(&captured, &["q quit"]);

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FOOTER'S TRUTH UNDER THE MODALS: under the verb menu —
/// non-toggleable — the row blanks whole (nothing it names answers);
/// under the keybind glass it speaks the toggle's own leg, `? hint`,
/// word for word.
#[test]
fn the_footer_blanks_under_the_menu_and_speaks_the_hint_leg_under_the_glass() {
    let dir = temp_dir("footer-under-modals");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_forest(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 80, &[], &[]);
    wait_tall(&captured, &["q quit"]);

    let mut writer = master.take_writer().expect("take the pty writer");
    // THE VERB MENU: the table half holds the focus by birth — a
    // down-stroke seats the cursor, Enter opens the menu, and the
    // footer blanks whole while it owns the keys.
    writer.write_all(b"\x1b[B").expect("arrow down");
    writer.write_all(b"\r").expect("type enter into the window");
    wait_tall(&captured, &["view output"]);
    let footer = footer_text_at(&captured, 42, 80);
    assert_eq!(footer, "", "the menu blanks the footer whole");

    // Esc closes the menu — the live footer returns — and `?` opens
    // the catalog: the toggle's own leg, word for word.
    writer.write_all(b"\x1b").expect("tap escape");
    wait_tall_gone(&captured, "view output");
    wait_tall(&captured, &["q quit"]);
    writer.write_all(b"?").expect("type ? into the window");
    wait_tall(&captured, &["keybinds"]);
    let footer = footer_text_at(&captured, 42, 80);
    assert_eq!(footer, "? hint", "the glass speaks its toggle leg");

    writer.write_all(b"\x1b").expect("tap escape");
    wait_tall_gone(&captured, "keybinds");
    wait_tall(&captured, &["q quit"]);
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
