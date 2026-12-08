//! The config gate on glass: the note gating the keyboard until
//! the acknowledge, the rival apply and discard lifting it, the
//! apply refresh retargeting the window.

use std::io::Write as _;
use std::time::Duration;

use crate::common::*;
use crate::helpers::*;

/// THE CONFIG GATE: the pending-change footer note owns the keyboard —
/// every keybind except `a`/`d` is swallowed (the freeze never opens,
/// the diary never opens, the note survives them), and `a` lifts the
/// gate: the note goes home, the keys answer again, and the diary
/// carries the apply's receipt.
#[test]
fn the_config_note_gates_the_keyboard_until_the_acknowledge() {
    let dir = temp_dir("config-gate");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);
    wait_until(&captured, &["api * · alive", "q quit"]);

    // THE EDIT (post-boot): a pending change is born — the note rises
    // and the gate closes with it.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace("echo api-ready", "echo api-ready-2")
        .replace("sleep 30", "sleep 60");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_footer(&captured, "config change pending");

    // `z` is SWALLOWED: the freeze page never opens, and the note
    // survives the keypress (it cannot be dismissed any other way).
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"z").expect("type z into the window");
    std::thread::sleep(Duration::from_millis(300));
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("re-enter the coven"),
        "the freeze is swallowed under the gate: {screen:?}"
    );
    assert!(
        screen.contains("config change pending"),
        "the note survives the swallowed key: {screen:?}"
    );

    // `L` is SWALLOWED: the diary never opens.
    writer.write_all(b"L").expect("type L into the window");
    std::thread::sleep(Duration::from_millis(300));
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("logging (capacity"),
        "the diary is swallowed under the gate: {screen:?}"
    );
    assert!(
        screen.contains("config change pending"),
        "the note still waits: {screen:?}"
    );

    // `a` — THE ACKNOWLEDGE, ON THE PRESS: the key dispatches the
    // wire directly (no confirm glass; the deliberate press IS the
    // confirm) — the gate lifts, the note goes home, the keys answer
    // again.
    writer.write_all(b"a").expect("type a into the window");
    wait_until_gone(&captured, "config change pending");

    // The diary answers again — and it carries the apply's receipt.
    writer.write_all(b"L").expect("type L into the window");
    wait_until(&captured, &["logging (capacity", "config applied"]);

    writer.write_all(b"L").expect("type L to close the diary");

    let _ = child.kill();
    let _ = child.wait();
    let _ = master;
    let _ = reader_thread.join();
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE OUT-OF-BAND ACKNOWLEDGE: a rival client (a CLI verb, another
/// window) APPLIES the pending change while this window's gate is up.
/// The `ConfigApplied` event reaches every window: the stale note
/// retires, the receipt speaks in its place, and the gate lifts — the
/// keys answer again.
#[test]
fn a_rival_apply_lifts_the_gate_and_retires_the_stale_note() {
    let dir = temp_dir("rival-apply");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);
    wait_until(&captured, &["api * · alive", "q quit"]);

    // THE EDIT (post-boot): the note rises, the gate closes.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("echo api-ready", "echo api-ready-2");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_footer(&captured, "config change pending");

    // THE RIVAL'S `a`: the pending is consumed out-of-band.
    let (status, body) = post_json(&socket, "/config/apply", "");
    assert!(
        status.contains("200"),
        "the rival apply landed: {status} {body}"
    );

    // The stale note retires — the receipt speaks in its place.
    wait_until_gone(&captured, "config change pending");
    wait_until(&captured, &["config applied"]);

    // THE GATE LIFTED: the diary answers again.
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"L").expect("type L into the window");
    wait_until(&captured, &["logging (capacity"]);
    writer.write_all(b"L").expect("type L to close the diary");

    let _ = child.kill();
    let _ = child.wait();
    let _ = master;
    let _ = reader_thread.join();
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE OUT-OF-BAND DISCARD (the apply's twin): a rival client throws
/// the pending change away — the `ConfigDiscarded` event reaches every
/// window: the stale note retires, the prose speaks, the gate lifts.
#[test]
fn a_rival_discard_lifts_the_gate_and_retires_the_stale_note() {
    let dir = temp_dir("rival-discard");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);
    wait_until(&captured, &["api * · alive", "q quit"]);

    // THE EDIT (post-boot): the note rises, the gate closes.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("echo api-ready", "echo api-ready-2");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_footer(&captured, "config change pending");

    // THE RIVAL'S `d`: the pending is thrown away out-of-band.
    let (status, body) = post_json(&socket, "/config/discard", "");
    assert!(
        status.contains("200"),
        "the rival discard landed: {status} {body}"
    );

    // The stale note retires — the prose speaks in its place.
    wait_until_gone(&captured, "config change pending");
    wait_until(&captured, &["config discarded"]);

    // THE GATE LIFTED: the diary answers again.
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"L").expect("type L into the window");
    wait_until(&captured, &["logging (capacity"]);
    writer.write_all(b"L").expect("type L to close the diary");

    let _ = child.kill();
    let _ = child.wait();
    let _ = master;
    let _ = reader_thread.join();
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE ACCIDENTAL-DISCARD RESCUE, THROUGH THE GLASS: an edit pends
/// (the gate closes), `d` throws it away ON THE PRESS (the dispatch
/// is the keypress — no confirm glass), and `c` — the manual stroke —
/// makes the daemon re-observe the same bytes: the SAME pending
/// re-derives (the discard never moves the no-op gate's baseline;
/// only the apply does), the handler's announce() fires the
/// `ConfigChanged` event, and the arrival arm speaks the note and
/// closes the gate again. The rescan's own settle stays quiet on the
/// pending face — no double render.
#[test]
fn c_rescans_a_discarded_pending_back_into_the_gate() {
    let dir = temp_dir("config-rescue");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);
    wait_until(&captured, &["api * · alive", "q quit"]);

    // THE EDIT (post-boot): the note rises, the gate closes.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("echo api-ready", "echo api-ready-2");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_footer(&captured, "config change pending");

    // THE DIGEST, NAMED: the note carries it in parens — the rescue
    // must re-derive the SAME pending.
    let footer = screen_text(&captured)
        .lines()
        .last()
        .unwrap_or_default()
        .to_owned();
    let open = footer.find('(').expect("the note names the digest");
    let close = footer[open..].find(')').expect("the digest's close paren");
    let digest = footer[open + 1..open + close].to_owned();
    assert!(!digest.is_empty(), "the digest: {footer:?}");

    // `d` — THE DISCARD, ON THE PRESS: the wire goes out directly
    // (no confirm glass), the gate lifts, the note goes home.
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"d").expect("type d into the window");
    wait_until_gone(&captured, "config change pending");

    // `c` — THE MANUAL STROKE: the daemon re-observes the same bytes
    // and the SAME pending re-derives. The note rises again — the
    // same digest — and the gate closes with it.
    writer.write_all(b"c").expect("type c into the window");
    wait_footer(&captured, "config change pending");
    let rescued = screen_text(&captured)
        .lines()
        .last()
        .unwrap_or_default()
        .to_owned();
    assert!(
        rescued.contains(&digest),
        "the SAME digest re-derived: {rescued:?} (was {digest:?})"
    );

    // THE GATE IS UP: the acknowledge answers again — the rescue is
    // a working pending, not a ghost.
    writer.write_all(b"a").expect("type a into the window");
    wait_until_gone(&captured, "config change pending");

    let _ = child.kill();
    let _ = child.wait();
    let _ = master;
    let _ = reader_thread.join();
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE TARGETED REFRESH: the apply's diff moves the world and the
/// window keeps its feet — the released row LEAVES the horde, the
/// added row WARMS in, the kept rows ride untouched. No re-bootstrap:
/// the window never blinks.
#[test]
fn the_apply_refresh_retargets_the_window() {
    let dir = temp_dir("config-refresh");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);
    wait_until(&captured, &["api * · alive", "q quit"]);

    // THE EDIT (post-boot): `web` becomes `newcomer` — a release and
    // an install. The note rises; the gate closes.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace("  - name: web\n", "  - name: newcomer\n")
        .replace("args: [30]", "args: [45]");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_footer(&captured, "config change pending");

    // `a` — THE ACKNOWLEDGE, ON THE PRESS: the key dispatches the
    // wire directly (no confirm glass), the diff runs (web
    // released, newcomer installed, api untouched).
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"a").expect("type a into the window");
    wait_until_gone(&captured, "config change pending");

    // THE ROW SET MOVED: the dropdown is the horde's face — the
    // released name is gone, the added name sits in. The kept chosen
    // strip rides untouched, and the window still stands (the chrome
    // never left — no re-bootstrap). THE FOOTER'S TRUTH UNDER THE
    // GLASS: the dropdown is toggleable, so the footer keeps its own
    // closing key's leg — `tab procs` alone, `q quit` gone while the
    // glass owns the keys.
    writer.write_all(b"\t").expect("type tab into the window");
    wait_until(&captured, &["newcomer"]);
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("web ·"),
        "the released row left the horde: {screen:?}"
    );
    assert!(
        screen.contains("api * · alive"),
        "the kept strip rides untouched: {screen:?}"
    );
    let footer = screen.lines().last().unwrap_or_default().trim();
    assert_eq!(
        footer, "tab procs",
        "the dropdown's own leg — the chrome never re-bootstrapped: {screen:?}"
    );

    // THE ADDED PANE IS WARM: switching to the newcomer lands —
    // `switch_to` refuses a name with no parser, so the switch IS the
    // warmth proof.
    writer
        .write_all(b"\x1b[B")
        .expect("type down into the window");
    writer.write_all(b"\r").expect("type enter into the window");
    wait_until(&captured, &["newcomer · idle"]);
    let _ = child.kill();
    let _ = child.wait();
    let _ = master;
    let _ = reader_thread.join();
    let _ = daemon.exited();
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
