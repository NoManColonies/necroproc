//! The shutdown's whole walk: `s` opens the confirm glass (cursor
//! born on cancel), Esc closes without a wire, and the confirm's
//! Enter fires the goodbye — the window exits clean, prints the
//! CLI's finish line on the ordinary terminal, and the daemon
//! process itself dies (the shutdown tests' poll pattern).

use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

#[test]
fn s_confirms_then_shuts_the_daemon_down_and_the_window_follows() {
    let dir = temp_dir("shutdown");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // Startup: the dashboard's footer speaks the goodbye's leg (the
    // reserved slot claiming itself).
    wait_until(&captured, &["q quit", "s shutdown"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // `s` opens the confirm: the question as title, the two rows,
    // and the arrow BORN ON CANCEL — the bare Enter is always the
    // safe close.
    writer.write_all(b"s").expect("type s into the window");
    wait_until(&captured, &[" shut down the daemon? ", "> cancel"]);

    // Esc closes without a wire: the glass leaves, the window
    // stands (the footer back, the daemon alive beneath).
    writer.write_all(b"\x1b").expect("type esc into the window");
    wait_until_gone(&captured, " shut down the daemon? ");
    wait_until(&captured, &["q quit", "s shutdown"]);
    assert!(
        !daemon.exited(),
        "the cancel closed without firing the wire"
    );

    // Again — this time the walk plus the Enter: the cursor born on
    // cancel steps up to confirm, and the goodbye fires.
    writer.write_all(b"s").expect("type s into the window");
    wait_until(&captured, &[" shut down the daemon? ", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");

    // The window exits clean, and the ordinary terminal receives the
    // finish line — the CLI's exact wording rides the raw capture
    // (printed after the shell restored, on the main screen).
    wait_for_exit(&mut child, &captured);
    let _ = reader_thread.join();
    let raw = captured.lock().expect("the capture lock").clone();
    let goodbye = String::from_utf8_lossy(&raw).into_owned();
    assert!(
        goodbye.contains("daemon shut down"),
        "the finish line lands on the ordinary terminal: {goodbye:?}"
    );

    // THE DAEMON DIES: the shutdown tests' poll — the goodbye's
    // arrival IS the settle, so the process is already on its way
    // out; the poll only proves it arrived.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut exited = false;
    while Instant::now() < deadline {
        if daemon.exited() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(exited, "the daemon process itself must exit");

    let _ = std::fs::remove_dir_all(&dir);
}

/// The slow-settle config: postgres ignores SIGINT (`--ignore-int`),
/// the kill ladder walks its three-second grace — a seconds-wide
/// settle window the goodbye page lives inside, deterministic without
/// sleeps (the daemon suite's rip fixture's shape).
pub(crate) fn write_slow_config(dir: &Path, socket: &Path) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, wal-flush, --stdout-every, \"200\", --ignore-int]\n    stop_timeout: \"3s\"\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// THE SUMMON: the boot leaves postgres idle — the default pin raises
/// it; the poll waits for the alive pid (the tree's row needs a
/// living process to drain, the settle needs a child to walk).
pub(crate) fn summon_postgres_and_wait_alive(socket: &Path) {
    let _ = post_json(socket, "/pin", r#"{"names":["postgres"]}"#);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let reply = get(socket, "/processes").1;
        if reply.contains("\"alive\"") {
            return;
        }
        assert!(Instant::now() < deadline, "postgres never rose: {reply}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn listening_window(dir: &Path) -> Window {
    let window = spawn_tui(dir, &[], &[]);
    wait_until(&window.captured, &["q quit", "s shutdown", "postgres"]);
    window
}

#[test]
fn external_cli_shutdown_closes_both_idle_windows_without_input() {
    let dir = temp_dir("shutdown-external-cli");
    let socket = dir.join("daemon.sock");
    let config = write_slow_config(&dir, &socket);
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    // Nothing is pinned: the farewell can fire in the same turn as
    // the announcement. Neither window gets a single keystroke.
    let windows = [listening_window(&dir), listening_window(&dir)];
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .arg("shutdown")
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("TMPDIR", &dir)
        .env("PATH", "/usr/bin:/bin")
        .env("NECROPROC_SOCKET", &socket)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    for mut window in windows {
        wait_for_exit(&mut window.child, &window.captured);
        window.reader_thread.join().unwrap();
        let raw = window.captured.lock().unwrap();
        assert!(String::from_utf8_lossy(&raw).contains("daemon shut down"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn check_farewell(mut window: Window) {
    wait_until_gone(&window.captured, "postgres");
    wait_for_exit(&mut window.child, &window.captured);
    window.reader_thread.join().unwrap();
    let raw = window.captured.lock().unwrap();
    assert!(String::from_utf8_lossy(&raw).contains("1 pin released — daemon shut down"));
}

#[test]
fn another_windows_shutdown_closes_both_windows() {
    let dir = temp_dir("shutdown-rival");
    let socket = dir.join("daemon.sock");
    let config = write_slow_config(&dir, &socket);
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    summon_postgres_and_wait_alive(&socket);
    let mut listener = listening_window(&dir);
    let issuer = listening_window(&dir);
    let mut writer = issuer.master.take_writer().unwrap();
    writer.write_all(b"s").unwrap();
    wait_until(&issuer.captured, &["shut down the daemon?", "> cancel"]);
    writer.write_all(b"\x1b[A\r").unwrap();
    wait_until(&issuer.captured, &["necroproc is shutting down"]);
    wait_until(
        &listener.captured,
        &["necroproc is shutting down", "postgres"],
    );
    listener
        .master
        .take_writer()
        .unwrap()
        .write_all(b"q")
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(listener.child.try_wait().unwrap().is_none());
    check_farewell(listener);
    check_farewell(issuer);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn daemon_interrupt_closes_a_listening_window() {
    let dir = temp_dir("shutdown-interrupt");
    let socket = dir.join("daemon.sock");
    let config = write_slow_config(&dir, &socket);
    let daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    summon_postgres_and_wait_alive(&socket);
    let window = listening_window(&dir);
    necroproc::util::signal::signal_group(daemon.pid(), libc::SIGINT);
    wait_until(
        &window.captured,
        &["necroproc is shutting down", "postgres"],
    );
    window
        .master
        .take_writer()
        .unwrap()
        .write_all(b"q")
        .unwrap();
    check_farewell(window);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn interrupted_shutdown_restores_the_listeners_keys() {
    let dir = temp_dir("shutdown-broken");
    let socket = dir.join("daemon.sock");
    let config = write_slow_config(&dir, &socket);
    let daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    summon_postgres_and_wait_alive(&socket);
    let mut window = listening_window(&dir);
    let mut writer = window.master.take_writer().unwrap();
    necroproc::util::signal::signal_group(daemon.pid(), libc::SIGINT);
    wait_until(&window.captured, &["necroproc is shutting down"]);
    necroproc::util::signal::signal_group(daemon.pid(), libc::SIGKILL);
    wait_until(&window.captured, &["the SSE stream for /sse/events broke"]);
    writer.write_all(b"x").unwrap();
    wait_until(&window.captured, &["q quit", "s shutdown"]);
    writer.write_all(b"q").unwrap();
    wait_for_exit(&mut window.child, &window.captured);
    window.reader_thread.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The heading, postgres and twenty short rows put the long pinned
/// root on the last visible row. Its dependencies overflow the page.
/// Postgres holds the page open while the fast pins drain.
#[test]
fn the_shutdown_page_recenters_as_the_pinned_tree_drains() {
    let dir = temp_dir("shutdown-pins");
    let socket = dir.join("daemon.sock");
    let config = write_slow_config(&dir, &socket);
    let root = "worker_with_a_long_backspace_at_the_bottom";
    let mut pins = vec!["postgres".to_owned()];
    pins.extend((1..=20).map(|i| format!("task{i:02}")));
    pins.push(root.to_owned());
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&config)
        .unwrap();
    for name in pins[1..].iter().map(String::as_str).chain(["x", "y", "z"]) {
        writeln!(
            file,
            "  - name: {name}\n    cmd: /bin/sleep\n    args: ['60']"
        )
        .unwrap();
        if name == root {
            writeln!(file, "    depends_on: [x, y, z]").unwrap();
        }
    }
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    pin_alive_all(
        &dir,
        &socket,
        &pins.iter().map(String::as_str).collect::<Vec<_>>(),
    );

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["s shutdown", "postgres"]);
    let mut writer = master.take_writer().unwrap();
    writer.write_all(b"s").unwrap();
    wait_until(&captured, &[" shut down the daemon? ", "> cancel"]);
    writer.write_all(b"\x1b[A\r").unwrap();
    wait_until(&captured, &["necroproc is shutting down", root]);
    wait_until_gone(&captured, "worker");
    wait_until(&captured, &["necroproc is shutting down", "postgres"]);
    wait_for_exit(&mut child, &captured);
    reader_thread.join().unwrap();
    let raw = captured.lock().unwrap();
    let output = String::from_utf8_lossy(&raw);
    assert!(!output.contains("index outside of buffer"));
    assert!(output.contains("daemon shut down"));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !daemon.exited() {
        assert!(Instant::now() < deadline, "daemon never exited");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// THE GOODBYE PAGE THROUGH A SLOW SETTLE: postgres ignores SIGINT,
/// so the kill ladder walks its three-second grace — the page lives
/// inside it. Risen by the keyboard's Enter, the page locks the
/// window down (`q` swallowed, the window standing), the tree drains
/// (the row leaves as its process is banished), and the reply's
/// arrival breaks the window through the farewell frame — the
/// finish line on the ordinary terminal, the daemon dead beneath.
#[test]
fn the_goodbye_page_locks_the_window_through_a_slow_settle() {
    let dir = temp_dir("shutdown-page");
    let socket = dir.join("daemon.sock");
    let config = write_slow_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE SUMMON: the tree's row needs a living process to drain.
    summon_postgres_and_wait_alive(&socket);

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["q quit", "s shutdown", "postgres"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE RISE: the glass, the walk up off the born cursor, the
    // Enter — the page replaces the whole frame.
    writer.write_all(b"s").expect("type s into the window");
    wait_until(&captured, &[" shut down the daemon? ", "> cancel"]);
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");
    wait_until(&captured, &["─══ ", "necroproc is shutting down"]);

    // THE LOCKDOWN: `q` typed under the page — the window stands,
    // the title still on the glass.
    writer.write_all(b"q").expect("type q into the lockdown");
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        child.try_wait().expect("poll the window").is_none(),
        "the lockdown swallowed the quit"
    );
    wait_until(&captured, &["necroproc is shutting down"]);

    // THE TREE DRAINS: the ladder's kill lands postgres — the row
    // leaves the page; the title alone remains until the settle.
    wait_until_gone(&captured, "postgres");

    // THE EXIT AND THE FINISH LINE: the reply's arrival breaks the
    // loop — the farewell frame the page's last sight, the CLI's
    // wording on the ordinary terminal.
    wait_for_exit(&mut child, &captured);
    let _ = reader_thread.join();
    let raw = captured.lock().expect("the capture lock").clone();
    let goodbye = String::from_utf8_lossy(&raw).into_owned();
    assert!(
        goodbye.contains("daemon shut down"),
        "the finish line lands on the ordinary terminal: {goodbye:?}"
    );

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut exited = false;
    while Instant::now() < deadline {
        if daemon.exited() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(exited, "the daemon process itself must exit");

    let _ = std::fs::remove_dir_all(&dir);
}

/// THE CONFIRM ROW'S CLICK RISES THE PAGE — the mouse's row-click
/// dispatch shares the keyboard's whole path — and CTRL-C UNDER THE
/// PAGE KEEPS ITS REFLEX: the window quits clean while the daemon's
/// own settle runs daemon-side and lays the world to rest anyway.
#[test]
fn the_confirm_row_click_rises_the_page_and_ctrl_c_keeps_its_reflex() {
    let dir = temp_dir("shutdown-page-click");
    let socket = dir.join("daemon.sock");
    let config = write_slow_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE SUMMON: a living child makes the settle seconds-wide — the
    // page catchable before the goodbye lands.
    summon_postgres_and_wait_alive(&socket);

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["q quit", "s shutdown"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE GLASS, then THE CLICK: the confirm row (the glass's first
    // row — the cursor is born on the cancel row beneath it). THE
    // SGR NUMBERS ARE ONE-BASED: cell (30, 11) is the helper's
    // (31, 12).
    writer.write_all(b"s").expect("type s into the window");
    wait_until(&captured, &[" shut down the daemon? ", "> cancel"]);
    click_at(&mut writer, 31, 12);
    wait_until(&captured, &["necroproc is shutting down"]);

    // CTRL-C UNDER THE PAGE: the reflex quits the window clean.
    writer
        .write_all(b"\x03")
        .expect("type ctrl-c into the window");
    wait_for_exit(&mut child, &captured);
    let _ = reader_thread.join();

    // THE SETTLE RUNS DAEMON-SIDE: the window's death never strands
    // the goodbye — the daemon lays the world to rest regardless.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut exited = false;
    while Instant::now() < deadline {
        if daemon.exited() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(exited, "the daemon settles without the window");

    let _ = std::fs::remove_dir_all(&dir);
}

/// A DEAD DAEMON BETWEEN THE GLASS AND ITS ENTER: the goodbye's wire
/// goes out to nobody — THE LIFT drops the page, the footer speaks
/// the refusal, and the keys return (the window stands, and `q`
/// quits it clean).
#[test]
fn a_dead_daemon_lifts_the_page_and_the_footer_speaks() {
    let dir = temp_dir("shutdown-page-dead");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);
    wait_until(&captured, &["q quit", "s shutdown"]);

    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"s").expect("type s into the window");
    wait_until(&captured, &[" shut down the daemon? ", "> cancel"]);

    // THE DAEMON DIES between the glass and its Enter.
    necroproc::util::signal::signal_group(daemon.pid(), libc::SIGKILL);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut exited = false;
    while Instant::now() < deadline {
        if daemon.exited() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(exited, "the kill lands");

    // THE WALK AND THE ENTER: the wire fails fast — the page lifts,
    // the footer speaks the refusal.
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    writer.write_all(b"\r").expect("type enter into the window");
    wait_until(&captured, &["the call to /shutdown failed"]);

    // THE KEYS RETURN: the window stood — a keypress acknowledges
    // the note, the footer speaks its legs again, and `q` quits.
    writer.write_all(b"x").expect("type a stray key");
    wait_until(&captured, &["q quit", "s shutdown"]);
    assert!(
        child.try_wait().expect("poll the window").is_none(),
        "the window stood through the refusal"
    );
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    let _ = reader_thread.join();

    let _ = std::fs::remove_dir_all(&dir);
}
