//! The category dialog's E2E: `g` fetches the registry and the glass
//! rises on the snapshot — rows `name · N`, the corner speaking the
//! dialog's own verbs; a click seats the cursor and nothing else (the
//! dialog is the seating-only chooser); `p` closes the glass and rides
//! the LOUD walk — the streamed dialog rising on the validated frame,
//! the RESOLVED set named; `P` releases settle-whole. An EMPTY
//! registry speaks the refusal note instead of a dead glass.

use std::io::Write as _;

use crate::common::*;
use crate::helpers::*;

/// The categories world: three INDEPENDENT poltergeist children (a
/// category walk's cast is exactly its members, no closure riders) —
/// `data` → [alpha, beta]; `web` → [beta, solo].
fn write_categories_config(dir: &std::path::Path, socket: &std::path::Path) -> std::path::PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             categories: [data, web]\n\n\
             processes:\n\
             \x20 - name: alpha\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, alpha-verse, --stdout-every, 200]\n\
             \x20   categories: [data]\n\
             \x20 - name: beta\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, beta-verse, --stdout-every, 200]\n\
             \x20   categories: [data, web]\n\
             \x20 - name: solo\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, solo-verse, --stdout-every, 200]\n\
             \x20   categories: [web]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// THE DIALOG'S FULL ARC: `g` raises the glass on the fetched
/// snapshot; a click on the `web` row SEATS the cursor (and nothing
/// else — the glass stays, the dialog is the seating-only chooser);
/// `p` closes it and the walk names the RESOLVED set (`pin · beta,
/// solo` — the catalog's name order),
/// the pin landing; `g` again pins `data` — `pin · alpha, beta` the
/// resolved pair named; `P` releases it and the latch walks both to
/// `banished` (nothing else holds them) while the unaimed `solo`
/// stays pinned and alive.
#[test]
fn the_dialog_pins_by_category_and_the_walk_names_the_resolved_set() {
    let dir = temp_dir("categories-dialog");
    let socket = dir.join("daemon.sock");
    let config = write_categories_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "alpha"], &[]);

    wait_until(&captured, &["alpha · idle"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // `g` raises the dialog on the fetched registry — the rows speak
    // the members' counts, the corner speaks the dialog's own verbs.
    writer.write_all(b"g").expect("type g into the window");
    wait_until(
        &captured,
        &[
            " categories ",
            "data · 2",
            "web · 2",
            "p pin · P unpin · esc close",
        ],
    );

    // THE SEAT: a click on the `web` row seats the cursor — and
    // nothing else. Enter plays no part in this dialog (the hint is
    // the whole map), so the glass STAYS.
    let row = line_row_of(&captured, "web · 2");
    click_at(&mut writer, 30, row);
    std::thread::sleep(std::time::Duration::from_millis(150));
    let glass = screen_text(&captured);
    assert!(
        glass.contains(" categories "),
        "the click seated without dispatching — the glass stays: {glass:?}"
    );

    // THE PIN: `p` closes the glass and rides the LOUD walk — the
    // streamed dialog rising on the validated frame, the RESOLVED
    // set named (the daemon resolved `web` to its one member).
    writer.write_all(b"p").expect("type p into the window");
    wait_line(&captured, "pin · beta, solo");
    wait_process(&socket, "solo", |row| row["state"] == "alive");
    wait_process(&socket, "solo", |row| row["pinned"] == true);

    // The walk dialog owns the keys until Esc — the second `g` waits
    // behind it (a modal owns the keyboard). Close it, then pin the
    // OTHER category: the cursor opens on the first row, `data` —
    // its resolved pair named together.
    writer.write_all(b"\x1b").expect("type esc into the window");
    wait_until_gone(&captured, "pin · beta, solo");
    writer.write_all(b"g").expect("type g into the window");
    wait_until(&captured, &[" categories ", "data · 2"]);
    writer.write_all(b"p").expect("type p into the window");
    wait_line(&captured, "pin · alpha, beta");
    wait_process(&socket, "alpha", |row| row["state"] == "alive");
    wait_process(&socket, "beta", |row| row["state"] == "alive");

    // THE RELEASE: `P` on the cursor's category (still `data`) —
    // settle-whole, no dialog; the latch walks both members to
    // `banished` (nothing else holds them) while the unaimed `solo`
    // keeps its pin.
    writer.write_all(b"\x1b").expect("type esc into the window");
    wait_until_gone(&captured, "pin · alpha, beta");
    writer.write_all(b"g").expect("type g into the window");
    wait_until(&captured, &[" categories "]);
    writer.write_all(b"P").expect("type P into the window");
    wait_process(&socket, "alpha", |row| row["state"] == "banished");
    wait_process(&socket, "beta", |row| row["state"] == "banished");
    let world = processes_json(&socket);
    let solo = world["processes"]
        .as_array()
        .expect("processes array")
        .iter()
        .find(|row| row["name"] == "solo")
        .expect("the unaimed member");
    assert_eq!(solo["pinned"], true, "the unaimed member keeps its pin");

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

/// THE EMPTY REGISTRY: `g` on a world with no categories fetches an
/// empty list and the refusal NOTE speaks it — no dead glass rises.
#[test]
fn the_empty_registry_speaks_the_refusal_note_instead_of_a_glass() {
    let dir = temp_dir("categories-empty");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    wait_until(&captured, &["[1] dashboard"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // The MONITOR first (the key is monitor-scoped — `2`), then `g`:
    // the reply's settle finds the registry empty and the footer
    // speaks the refusal.
    writer.write_all(b"2").expect("type 2 into the window");
    wait_until(&captured, &["q quit · tab procs"]);
    writer.write_all(b"g").expect("type g into the window");
    wait_footer(&captured, "no categories declared");
    let screen = screen_text(&captured);
    assert!(
        !screen.contains("╓ categories"),
        "no dead glass over the empty registry: {screen:?}"
    );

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
