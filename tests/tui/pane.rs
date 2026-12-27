//! The pane's life: the ticking uptime, the dark daemon's quiet,
//! the `--process` aim and its unknown-name refusal, the row-aligned
//! history replay, the freeze's hardcopies.

use std::io::Write as _;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The strip's current uptime, in seconds — read off the chosen
/// process's top rule (`up Ns`). The uptime tests anchor on the READ
/// value, never an assumed boot second (the intro once held the
/// glass for its dwell; the harness skips it now — the read stays
/// the anchor regardless).
fn strip_uptime(captured: &Arc<Mutex<Vec<u8>>>) -> u32 {
    let screen = screen_text(captured);
    for line in screen.lines() {
        if let Some(at) = line.find("· up ") {
            let rest = &line[at + "· up ".len()..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<u32>() {
                return n;
            }
        }
    }
    panic!("the strip names no uptime: {screen:?}");
}

/// The deferred beat: a child that says NOTHING
/// still ticks the strip's uptime forward — three consecutive
/// humanize-boundary wakes with no output bytes, no
/// lifecycle events, and no keys between. The deferred-render law says
/// nothing else can advance the strip here: the only trigger left is
/// the beat itself, so a broken boundary computation (or a beat that
/// never arms) freezes the strip and this test names the freeze.
#[test]
fn the_uptime_keeps_ticking_while_the_child_says_nothing() {
    let dir = temp_dir("uptime");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);

    // The chosen process rises from OUTSIDE the window (the monitor
    // test's pin), its opening `echo` lands once, and then: silence —
    // the child is just `/bin/sleep 30` from here on.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "api"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_until(&captured, &["api * · alive"]);
    // The anchor is READ, not assumed (the intro once made the first
    // sight seconds into the uptime; the read stays the anchor
    // regardless), and the crossings are pinned relative to it.
    let first = strip_uptime(&captured);

    // Boundary crossings, each one a wake → sync → draw round trip
    // with nothing else happening in the world.
    let second = format!("up {}s", first + 2);
    let third = format!("up {}s", first + 3);
    wait_until(&captured, &[second.as_str()]);
    wait_until(&captured, &[third.as_str()]);

    master
        .take_writer()
        .expect("take the pty writer")
        .write_all(b"q")
        .expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A dark daemon mid-window (the retirement law, now under the
/// deferred render): the lifecycle arm retires into its pending future
/// and the window does NOT end — no spurious exit, the page names
/// every stream's end (lifecycle and both subscriptions), and `q`
/// still closes cleanly afterwards. An idle world has no beat armed,
/// so nothing here redraws but the wakes themselves.
#[test]
fn a_dark_daemon_quiets_the_window_without_ending_it() {
    let dir = temp_dir("dark");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);
    wait_until(&captured, &["api * · alive", "q quit"]);

    // The ring is the proof, and the log page is where it lives: `3`
    // opens the page BEFORE the daemon rests, so the retirement's
    // lines must surface on the standing page — liveness, on the warn
    // path. The needles are the route fragments that fit the page's
    // wrap deterministically (the fixed-width compact
    // prefix puts them inside the first chunk — the whole route never
    // sits on one row; that is the needle law).
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_page(&mut writer, &captured);
    drop(daemon);
    wait_until(
        &captured,
        // The needle law at the page's wrap: the api line's tail
        // carries the stream's end words whole on its continuation row
        // (`ream to api ended — the daemon shut down` — the fixed-width
        // compact prefix pushes the head off the row's head), the
        // operations line splits mid-word (`…ende\nd —…`), so the
        // shared tail fragment is the second needle.
        &["ream to api ended", "ended — the daemon shut down"],
    );

    // The window survived the dark daemon — the page comes down, and
    // `q` (swallowed while it was up) still closes the window.
    writer
        .write_all(b"1")
        .expect("type 1 to leave the log page");
    std::thread::sleep(Duration::from_millis(100));
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// `tui --process` aims the pane before the picker exists:
/// the named process's strip renders — the LIST ORDER does not decide —
/// while the fan-out still subscribes to every configured process (the
/// ring names both). The un-chosen strip never reaches the screen.
#[test]
fn the_process_flag_aims_the_pane_at_the_named_process() {
    let dir = temp_dir("flag");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "web");
    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "web"], &[]);

    wait_until(&captured, &["web * · alive"]);

    // The fan-out's both subscriptions are ring news — the page names
    // them both while the strip sits on `web` alone.
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_page(&mut writer, &captured);
    wait_until(
        &captured,
        &["monitor::stream", "subscribed to", " api", " web"],
    );
    writer
        .write_all(b"1")
        .expect("type 1 to leave the log page");
    std::thread::sleep(Duration::from_millis(100));
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // The negative is the point: `web` rode the flag, so the strip the
    // list order would have picked never renders.
    let decoded = screen_text_before_exit(&captured);
    assert!(
        !decoded.contains("api * · alive"), // the decoded chunk never shows the BIRTH world — alive by then
        "the default strip must not render under --process web: {decoded:?}"
    );
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// A `--process` name the catalog does not hold fails the ritual —
/// before any window: a failure exit, no alt screen ever entered, and
/// the error line naming the missing process on the ordinary terminal
/// (the attach rule, one name deeper).
#[test]
fn a_process_flag_the_catalog_does_not_hold_fails_before_any_window() {
    let dir = temp_dir("ghost-flag");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "ghost"], &[]);

    wait_for_failure(&mut child);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let raw = String::from_utf8_lossy(&guard);
    // THE YIELD (the attach rule): the boot stage rose inside
    // the alternate screen (the bare wash — the harness skips the
    // intro), the shell was restored, and the verdict
    // printed after the restore — never behind the glass.
    let enter = raw
        .find("\u{1b}[?1049h")
        .expect("the alternate screen opened for the boot");
    let leave = raw
        .find("\u{1b}[?1049l")
        .expect("the shell was restored before the error");
    let verdict = raw
        .find("no process named ghost is configured")
        .expect("the verdict printed");
    assert!(
        enter < leave && leave < verdict,
        "the boot yielded — boot, restore, verdict, in that order: {raw:?}"
    );
    assert!(
        raw.contains("no process named ghost is configured"),
        "the error line names the missing process: {raw:?}"
    );
    drop(master);
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The resume render (the reported mangling): a child fills its screen
/// with history, the window closes and RE-OPENS — the second session
/// replays the whole stored screen as its snapshot, and the replay must
/// be ROW-ALIGNED. The capture's bare-LF separators would stair every
/// row right by its predecessor's width inside a terminal (a
/// processing terminal hides the bug behind ONLCR; a decoder has
/// none), so the server's dump carries CRLF — and this test
/// reads the rendered cells: many pane rows must START with the child's
/// line. Under the stair bug not one would.
#[test]
fn a_reopened_window_replays_the_history_row_aligned() {
    let dir = temp_dir("resume");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    // One process: 30 flushes, then silence. YAML single-quoted scalars
    // carry the shell's quotes and dollars verbatim; after `wal flush
    // ok 29` the child never writes again, so the resumed pane is a
    // PURE snapshot replay — exactly the reported failure's shape.
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: wal\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: ['-c', 'i=0; while [ $$i -lt 30 ]; do echo \"wal flush ok $$i\"; i=$((i+1)); done; sleep 30']\n",
            socket.display()
        ),
    )
    .expect("write the config");
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The operator pins, then waits for the child to finish its batch —
    // the dump carries the last line only once the screen holds it.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "wal"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let dump = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
            .args(["dump", "wal"])
            .current_dir(&dir)
            .env_clear()
            .env("HOME", &dir)
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("run the dump verb");
        if String::from_utf8_lossy(&dump.stdout).contains("wal flush ok 29") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the child never finished its 30 flushes"
        );
        std::thread::sleep(Duration::from_millis(100));
    }

    // Session one: open on the live history, close. Nothing it saw
    // matters — the point is the close/re-open cycle.
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "wal"], &[]);
    wait_until(&captured, &["wal * · alive"]);
    master
        .take_writer()
        .expect("take the pty writer")
        .write_all(b"q")
        .expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // Session two: the resumed window replays the whole stored screen —
    // the rows must land at column 0.
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "wal"], &[]);
    wait_until(&captured, &["wal * · alive"]);
    let decoded = screen_text(&captured);
    let aligned = decoded
        .lines()
        .filter(|line| line.starts_with("wal flush ok"))
        .count();
    assert!(
        aligned >= 5,
        "the resumed pane must show row-aligned history, got {aligned} aligned rows: {decoded:?}"
    );

    master
        .take_writer()
        .expect("take the pty writer")
        .write_all(b"q")
        .expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The page's seat, as its separator names it — `scrollback
/// {offset}/{rows}` (129.4: the offset is the law; the rows are what
/// the terminal holds, a live count).
fn seat_of(page: &str) -> (usize, usize) {
    let line = page
        .lines()
        .find(|line| line.contains(" · scrollback "))
        .expect("the page names the seat");
    let label = line
        .rsplit(" · scrollback ")
        .next()
        .expect("the seat's label");
    let (offset, rows) = label.split_once('/').expect("offset/rows");
    let numbers = (
        offset.parse().expect("the offset"),
        rows.parse().expect("the rows"),
    );
    println!("the seat, as the page names it: scrollback {offset}/{rows}");
    numbers
}

/// The freeze: `z` leaves the coven — alternate screen,
/// raw mode, mouse capture all handed back — and hardcopies the chosen
/// process's pane onto the real screen, framed by the separator and
/// closed with the re-entry hint. The proof has two halves: the page
/// is THERE (the alt chrome is gone from the decoded screen), and SSE
/// consumption never pauses — the monk is summoned WHILE the page is
/// out, thirty verses flow into the parser with nothing painted, and
/// the re-entering keypress (any key, riding an Enter on the cooked
/// screen) redraws the CURRENT tail, not the empty pane that was
/// dumped.
#[test]
fn the_freeze_hardcopies_the_pane_and_any_key_reenters() {
    let dir = temp_dir("freeze");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_monk(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "monk"], &[]);

    // Startup: the chosen strip idle — the monk has not been summoned
    // yet.
    wait_until(&captured, &["monk · idle", "q quit"]);

    // `z` before the monk ever spoke: the page frames an empty pane —
    // the separator names the monk and the live seat, the hint closes
    // it, and the alternate screen's chrome is GONE (the decoded main
    // screen holds the page, not the window).
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"z").expect("type z into the window");
    wait_until(
        &captured,
        &[
            "─── monk",
            // 129.4: the rows the terminal HOLDS — none, before the
            // monk ever spoke.
            "scrollback 0/0",
            "press any key to re-enter the coven",
        ],
    );
    let page = screen_text(&captured);
    assert!(
        !page.contains("logging (capacity"),
        "the alt screen was left: {page:?}"
    );
    assert!(
        !page.contains("q quit"),
        "the window's chrome is not on the real screen: {page:?}"
    );

    // The operator summons from OUTSIDE while the page is out: thirty
    // verses ride the warm subscription into the parser, unpainted —
    // the deferred-render gate skips every draw while the page is on
    // the real screen.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );

    // Any key re-enters — on the cooked main screen the terminal
    // line-buffers, so the keypress rides an Enter — and the redraw is
    // the CURRENT truth: verses that arrived during the dump now fill
    // the pane, and the window's chrome is back.
    writer
        .write_all(b"x\n")
        .expect("type a key into the window");
    wait_until(&captured, &["monk * · alive", "z freeze", "verse 39"]);
    assert!(
        !screen_text(&captured).contains("press any key"),
        "the page is gone: {:?}",
        screen_text(&captured)
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The scroll seam, hardcopy edition (the wheel test's arithmetic):
/// thirty verses spill the daemon's 24-row viewport, and the 21-row
/// pane rides the cursor's bottom on the live tail. A live dump names
/// the tail (`scrollback 0/…`) and holds it; one wheel notch (three
/// rows) seats the pane off the newest rows — and the SECOND dump
/// holds that seat instead: the page hardcopies the same anchor law
/// the renderer draws, never the newest rows behind the operator's
/// back.
#[test]
fn the_freeze_hardcopies_the_scrolled_seat() {
    let dir = temp_dir("freezeseat");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_monk(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE PIN raises monk BEFORE the window: the pane opens on the
    // live tail of a running chant.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_process(&socket, "monk", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "monk"], &[]);

    wait_until(&captured, &["monk * · alive", "q quit"]);
    wait_until(&captured, &["monk * · alive", "verse 30", "verse 39"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    move_at(&mut writer, 40, 10);
    wait_until(&captured, &["┃"]);
    writer.write_all(b"\x1b[<0;80;22M").unwrap();
    drag_to(&mut writer, 80, 4);
    wait_until(&captured, &["history ↑"]);
    drag_to(&mut writer, 80, 22);
    writer.write_all(b"\x1b[<0;80;22m").unwrap();
    wait_until(&captured, &["live tail", "┃"]);

    // The live dump: the seat is the tail, and the tail is what lands
    // on the real screen.
    writer.write_all(b"z").expect("type z into the window");
    // 129.4: the label's denominator is the rows the terminal holds —
    // a live count while the monk chants — so the needle names the
    // OFFSET (the law under test) and the reader checks the shape.
    wait_until(&captured, &["scrollback 0/"]);
    let live_page = screen_text(&captured);
    assert!(!live_page.contains('┃'));
    let (offset, rows) = seat_of(&live_page);
    assert_eq!(offset, 0, "the live dump seats at the tail: {live_page:?}");
    assert!(
        rows > 0,
        "the verses spilled into a history the page names: {live_page:?}"
    );
    println!("the live seat, as the page names it: scrollback {offset}/{rows}");
    assert!(
        live_page.contains("verse 39"),
        "the tail is the page's body: {live_page:?}"
    );
    assert!(
        !live_page.contains("verse 14"),
        "the history sat above the pane's window: {live_page:?}"
    );

    // Back into the coven, then one wheel notch: the pane re-seats at
    // the window's top — verses 18..37 (the wheel test's arithmetic,
    // at the 20-row pane: the boot geometry summons the child into
    // the holder's 20×80 world).
    writer
        .write_all(b"x\n")
        .expect("type a key into the window");
    wait_until(&captured, &["monk * · alive", "z freeze"]);
    // One notch, three rows off the tail — the boot history carries
    // separator rows the old arithmetic never counted, so the seat's
    // own number (the rule names it) is the assertion, not the top
    // verse's identity.
    wheel(&mut writer, 1, true);
    wait_until(&captured, &["history ↑ 3"]);

    // The scrolled dump: the seat names itself, and the seat is what
    // lands — the live tail stayed below, out of the page.
    writer.write_all(b"z").expect("type z into the window");
    wait_until(&captured, &["scrollback 3/"]);
    let scrolled_page = screen_text(&captured);
    let (offset, rows) = seat_of(&scrolled_page);
    assert_eq!(
        offset, 3,
        "the scrolled dump names the seat: {scrolled_page:?}"
    );
    assert!(
        rows > 3,
        "the seat sits inside a history the page names: {scrolled_page:?}"
    );
    println!("the scrolled seat, as the page names it: scrollback {offset}/{rows}");
    assert!(
        !scrolled_page.contains("verse 39"),
        "the tail is below the seat: {scrolled_page:?}"
    );
    assert!(
        !scrolled_page.contains("logging (capacity"),
        "still off the alt screen: {scrolled_page:?}"
    );

    // Any key re-enters a second time; the window keeps living.
    writer
        .write_all(b"x\n")
        .expect("type a key into the window");
    wait_until(&captured, &["monk * · alive", "z freeze"]);

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FREEZE ANSWERS THE MOUSE: clicking the footer's `z freeze`
/// leg performs the same handover the key performs — the hardcopy
/// page on the real screen, the alt screen left, any key re-entering.
/// The hint click's synthesized `z` rides the loop's mouse arm, whose
/// freeze flow is the key arm's own.
#[test]
fn the_freeze_answers_the_hint_click() {
    let dir = temp_dir("freeze-click");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_monk(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "monk"], &[]);

    // Startup: the chosen strip idle, the footer advertising the
    // freeze.
    wait_until(&captured, &["monk · idle", "z freeze"]);

    // THE LEG'S COLUMN, off the footer's own words: `z freeze` sits
    // in the bottom row (SGR 1-based — the row count IS the footer's
    // row).
    let screen = screen_text(&captured);
    let footer_row = screen.lines().count() as u16;
    let freeze_col = screen
        .lines()
        .last()
        .and_then(|line| line.find("z freeze"))
        .expect("the footer advertises the freeze") as u16
        + 1;

    let mut writer = master.take_writer().expect("take the pty writer");
    click_at(&mut writer, freeze_col, footer_row);

    // THE PAGE, exactly the key's: the pane framed on the real
    // screen, the window's chrome gone with it.
    wait_until(
        &captured,
        &[
            "─── monk",
            // 129.4: the rows the terminal HOLDS — none, before the
            // monk ever spoke.
            "scrollback 0/0",
            "press any key to re-enter the coven",
        ],
    );
    let page = screen_text(&captured);
    assert!(
        !page.contains("q quit"),
        "the window's chrome is not on the real screen: {page:?}"
    );

    // Any key re-enters (the cooked screen line-buffers — the
    // keypress rides an Enter), and the window is back.
    writer
        .write_all(b"x\n")
        .expect("type a key into the window");
    wait_until(&captured, &["z freeze"]);

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE MARK IS NEVER DRAWN: the child's cursor rests on the empty row
/// under its last line — and the pane paints NOTHING there. No gray
/// block on the resting row, no REVERSED riding any body row; the
/// child's own cursor is swallowed whole (the pane is read-only to
/// it — a mark would name a place nobody can type). The decode reads
/// the block (`\u{2588}` — the mark is that code point's only source
/// on the monitor page); the pin flips with the law.
#[test]
fn the_pane_shows_no_cursor_mark() {
    let dir = temp_dir("nocursor");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_monk(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE PIN raises monk BEFORE the window: the pane opens on the
    // live tail of a running chant.
    let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(
        pin.status.success(),
        "the pin verb succeeds: {}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_process(&socket, "monk", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "monk"], &[]);

    // The chant runs to its end (`verse 39`, the child sleeping
    // after) and sleeps out: the cursor rests on the empty row under
    // the last verse — the mark's seat.
    wait_until(&captured, &["monk * · alive", "verse 39", "q quit"]);
    std::thread::sleep(Duration::from_millis(800));

    // The decode: the nineteen body rows (screen rows 3..=21 — the
    // tab strip, the horde panel and the two rules eat the rest)
    // carry no block, and the pane's bottom row — screen row 21, the
    // resting row — trims EMPTY.
    let screen = screen_text(&captured);
    let rows: Vec<&str> = screen.lines().collect();
    assert_eq!(rows.len(), 24, "the decode is the full screen");
    for row in rows.iter().take(22).skip(3) {
        assert!(
            !row.contains('\u{2588}'),
            "no cursor mark rides the body: {row:?}"
        );
    }
    assert!(
        rows[21].trim().is_empty(),
        "the resting row paints nothing: {:?}",
        rows[21]
    );

    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
