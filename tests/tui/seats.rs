//! The seats: the holder window driving the children and the
//! survivor taking over.

use portable_pty::PtySize;
use std::io::Write as _;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The seat, end to end through the window, PER PROCESS: the holder's
/// pty resize drives ITS process's geometry (the pane shows the child's
/// own winsize receipts), the focus switch re-claims under the new name
/// (the old seat frees — a raw claimant wins it), the switches back and
/// forth at a constant window are SILENT (each screen holds exactly one
/// boundary — the separator dedup rule), a second window aimed at the
/// held process is refused (its resize lands nowhere, though it still
/// mirrors the stored truth through the wire), and the holder's quit
/// hands THAT process's seat to the survivor — whose takeover
/// reconciliation speaks its own window at once.
#[test]
fn the_holder_window_drives_the_children_and_the_survivor_takes_over() {
    let dir = temp_dir("resize-window");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n  - name: hermit\n    cmd: {poltergeist}\n    args: [--stdout-text, hermit-verse, --stdout-every, 2000]\n  - name: monk\n    cmd: {poltergeist}\n    args: [--stdout-text, monk-rune, --stdout-every, 2000, --winsize-at-boot]\n",
            socket.display()
        ),
    )
    .expect("write the config");
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // Window A: it claims the seat for its AIMED process at boot (the
    // `--process` aim names monk — the catalog's second name; the
    // claim conversation carries it) and its takeover
    // reconciliation posts its own window (24 − the 4 chrome rows =
    // 20) before anything is summoned.
    // HERMIT is claimed live before the window (its strip must speak
    // alive when the switch lands there); MONK stays idle — its
    // summon must happen INSIDE the holder's geometry.
    let hermit_pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "hermit"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the hermit pin");
    assert!(hermit_pin.status.success(), "hermit pins");
    wait_process(&socket, "hermit", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "monk"], &[]);
    wait_until(&captured, &["monk · idle", "q quit"]);

    // The child summons INTO the holder's geometry: its boot receipt
    // names the size it was born at.
    let pinned = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(pinned.status.success(), "monk pins");
    wait_process(&socket, "monk", |row| row["state"] == "alive");
    wait_until(&captured, &["winsize 19x80"]);

    // A resizes its pty: the window's truth drives the daemon — the
    // child re-winsizes and its SIGWINCH receipt names the new size in
    // the pane (26 = 30 minus the chrome).
    master
        .resize(PtySize {
            rows: 30,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("resize the holder's window");
    // Every decode from here on rides the NEW geometry — the window
    // writes 100-col frames now, and the fixed 24×80 decoder would
    // replay them as garbage.
    wait_screen_at(&captured, 30, 100, "winsize 25x100");
    // The boundary rode the fan-out into the PANE (the subscriber feed):
    // the dim boundary line, in the boot line's rows×cols order, at the
    // CHILD-sized truth.
    wait_screen_at(&captured, 30, 100, "resized to 25×100");
    let mut writer = master.take_writer().expect("take the pty writer");

    // The window SPEAKS the applied truth: `3` lands the log page
    // and the resize line stands in it — the daemon's geometry in the
    // boot line's own vocabulary.
    writer.write_all(b"3").expect("land the log page");
    wait_screen_at(&captured, 30, 100, "geometry moved");
    writer.write_all(b"2").expect("walk to the monitor");
    wait_screen_gone_at(&captured, 30, 100, "geometry moved");

    // THE SWITCH MOVES THE CLAIM: the dropdown re-aims the pane —
    // hermit here (the list sorts hermit, monk; the cursor opens on
    // the monitored monk, Down wraps to hermit) — and the window
    // releases monk's seat and re-claims HERMIT's. Tab opens, Down
    // moves, Enter switches.
    writer.write_all(b"\t").expect("open the dropdown");
    wait_screen_at(&captured, 30, 100, "processes · monk");
    writer.write_all(b"\x1b[B").expect("arrow down to hermit");
    writer.write_all(b"\r").expect("switch the pane to hermit");
    wait_screen_at(&captured, 30, 100, "hermit * · alive");

    // The re-claim, proven by the refusal's prose: HERMIT's seat is
    // held (by this very window — the refusal names it), and MONK's
    // seat is now FREE — a raw claimant wins it at once, and its drop
    // (the connection's end) releases it again. Two seats, two lives.
    let deadline = Instant::now() + Duration::from_secs(10);
    let (mut status, mut body) = (String::new(), String::new());
    while Instant::now() < deadline {
        let attempt = get(&socket, "/sse/resize-seat?process=hermit");
        status = attempt.0;
        body = attempt.1;
        if status.contains("409") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        status.contains("409") && body.contains("the resize seat for hermit is held"),
        "the window re-claimed hermit's seat: {status} {body}"
    );
    // MONK's seat is now FREE — a raw claimant wins it at once (the
    // attempt polls: the switch's handover is brief), and its drop (the
    // connection's end) releases it again. Two seats, two lives.
    let deadline = Instant::now() + Duration::from_secs(10);
    let (mut holder, mut granted_frame) = (None, String::new());
    while Instant::now() < deadline {
        let (stream, head, frame) =
            open_sse_and_read_frame(&socket, "/sse/resize-seat?process=monk");
        if head.contains("200") {
            holder = Some(stream);
            granted_frame = frame;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        holder.is_some(),
        "monk's seat is free after the switch — the raw claimant wins it"
    );
    assert!(
        granted_frame.contains("granted"),
        "the raw claimant's grant: {granted_frame}"
    );
    drop(holder);

    // THE SWITCH-BACK IS SILENT: monk's stored geometry is ALREADY the
    // window's truth (25×100) — the takeover re-speaking it fires
    // nothing (the separator dedup rule): no new boundary, no PTY poke,
    // no broadcast. Tab, Down (wraps to monk), Enter.
    writer.write_all(b"\t").expect("open the dropdown");
    wait_screen_at(&captured, 30, 100, "processes · hermit");
    writer.write_all(b"\x1b[B").expect("arrow down to monk");
    writer
        .write_all(b"\r")
        .expect("switch the pane back to monk");
    wait_screen_at(&captured, 30, 100, "monk * · alive");

    // AND BACK TO HERMIT — same silent law, and the test's end state:
    // A holds HERMIT's seat (monk's seat stands free, as the raw
    // claimant proved).
    writer.write_all(b"\t").expect("open the dropdown");
    wait_screen_at(&captured, 30, 100, "processes · monk");
    writer.write_all(b"\x1b[B").expect("arrow down to hermit");
    writer
        .write_all(b"\r")
        .expect("switch the pane to hermit again");
    wait_screen_at(&captured, 30, 100, "hermit * · alive");

    // The silence, proven in the daemon's stored screens: each process
    // carries EXACTLY ONE boundary line at the window's truth — monk's
    // from its original resize, hermit's from its switch-in takeover —
    // and the switches back and forth added none.
    let (_, body) = get(&socket, "/processes/monk/output?history=true");
    assert_eq!(
        body.matches("resized to 25×100").count(),
        1,
        "monk's screen holds exactly one 25×100 boundary: {body:?}"
    );
    let (_, body) = get(&socket, "/processes/hermit/output?history=true");
    assert_eq!(
        body.matches("resized to 25×100").count(),
        1,
        "hermit's screen holds exactly one 25×100 boundary — the takeover spoke once, the switch-back stayed silent: {body:?}"
    );

    // Window B aims HERMIT — whose seat A now holds. B's claim is
    // refused (the per-process seat map grants it nothing while A
    // holds), its resize lands NOWHERE, and its parsers still seed from
    // each process's OWN stored geometry.
    let Window {
        child: mut child_b,
        captured: captured_b,
        master: master_b,
        reader_thread: reader_b,
    } = spawn_tui(&dir, &["--process", "hermit"], &[]);
    wait_until(&captured_b, &["hermit * · alive"]);
    let mut writer_b = master_b.take_writer().expect("take B's pty writer");
    master_b
        .resize(PtySize {
            rows: 34,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("resize the pretender's window");
    std::thread::sleep(Duration::from_millis(700));
    let screen_b = screen_text_at(&captured_b, 34, 120);
    assert!(
        !screen_b.contains("resized to 29×120"),
        "the seatless window's resize lands nowhere: {screen_b:?}"
    );
    assert!(
        screen_b.contains("resized to 25×100"),
        "the pretender still mirrors hermit's stored truth: {screen_b:?}"
    );

    // A quits: HERMIT's seat frees — B's re-claim wins instantly — and
    // the TAKEOVER RECONCILIATION posts B's own window (34 − 4 = 30)
    // for hermit with no resize event at all (the boundary speaks it).
    writer.write_all(b"q").expect("type q into the holder");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    wait_screen_at(&captured_b, 34, 120, "resized to 29×120");

    // The survivor's own farewell.
    writer_b.write_all(b"q").expect("type q into the survivor");
    wait_for_exit(&mut child_b, &captured_b);
    reader_b
        .join()
        .expect("the survivor's reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE CONTESTED SEAT SPEAKS ON THE STRIP, the resize-lock warning
/// end to end: the CLI `tail` claims hermit's seat FIRST (the same
/// ritual, its aim fixed, under its own pty — no terminal, no
/// claim), the TUI aims hermit at boot and is REFUSED — the fact
/// lands, and the strip's warning walks (the head breath's opening,
/// then a mid-sentence fragment proving the walk at the strip's own
/// cadence); `1` to the dashboard hides the tail whole (the page
/// gate's visible face) while the machine keeps breathing behind the
/// scenes; `2` back shows the walk where it stands; the holder's
/// exit frees the seat — the parked ritual re-claims and GRANTS, the
/// fact clears, the note drops WHOLE (no walk-out), the label
/// returns plain. Automatic, no user action, no dismissal.
#[test]
fn the_contested_seat_speaks_its_warning_and_frees_clean() {
    let dir = temp_dir("resize-strip-warning");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n  - name: hermit\n    cmd: {poltergeist}\n    args: [--stdout-text, hermit-verse, --stdout-every, 2000]\n",
            socket.display()
        ),
    )
    .expect("write the config");
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // THE HOLDER: the CLI tail under its own pty. Its claim landing
    // is proven by the raw probe's refusal — the seat is held before
    // the window exists.
    let tail = spawn_tail(&dir, &["hermit"], &[]);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut status = String::new();
    while Instant::now() < deadline {
        let (attempt, _) = get(&socket, "/sse/resize-seat?process=hermit");
        status = attempt;
        if status.contains("409") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        status.contains("409"),
        "the tail holds hermit's seat before the window: {status}"
    );

    // THE CONTESTED WINDOW: hermit aimed at boot — the claim refused,
    // the fact lands, the strip's warning rises with the labels.
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 100, &["--process", "hermit"], &[]);
    wait_screen_at(&captured, 42, 100, "[2] monitor: hermit");
    wait_screen_at(&captured, 42, 100, "Warning: Other session is holding");

    // THE WALK: the head breath sits its 3s, then one char per step —
    // a mid-sentence fragment proves the chunk is MOVING, not parked.
    wait_screen_at(&captured, 42, 100, "mangled");

    // THE PAGE GATE, VISIBLE: `1` to the dashboard — the warning
    // hides whole (the labels plain); the machine is tab-blind, the
    // walk breathing behind the scenes.
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"1").expect("type 1 into the window");
    wait_screen_gone_at(&captured, 42, 100, "Warning: Other session is holding");
    wait_screen_at(&captured, 42, 100, "[2] monitor: hermit");

    // BACK: the walk where it stands — the note survived the
    // round-trip (a dropped note would never speak again).
    writer.write_all(b"2").expect("type 2 into the window");
    wait_screen_at(&captured, 42, 100, "mangled");

    // THE DISAPPEARANCE LAW: the holder exits — freed fires, the
    // parked ritual re-claims and GRANTS, the fact clears, the note
    // drops whole — the warning gone, the label plain, nobody
    // touching a key.
    drop(tail);
    wait_screen_gone_at(&captured, 42, 100, "Warning");
    wait_screen_at(&captured, 42, 100, "[2] monitor: hermit");

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
