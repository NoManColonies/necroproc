//! The verb progress dialog on glass: the tree rising and tracking
//! the hub live.

use std::io::Write as _;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

#[test]
fn references_in_the_dialog_dashboard_and_bare_tree() {
    let dir = temp_dir("tree-references");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    std::fs::write(
        &config,
        format!(
            r#"
server:
  socket: {}
processes:
  - {{name: app, cmd: /bin/sleep, args: ['60'], depends_on: [a, b, pin]}}
  - {{name: a, cmd: /bin/sleep, args: ['60'], depends_on: [shared]}}
  - {{name: b, cmd: /bin/sleep, args: ['60'], depends_on: [shared]}}
  - {{name: shared, cmd: /bin/sleep, args: ['60'], depends_on: [leaf]}}
  - {{name: leaf, cmd: /bin/sleep, args: ['60']}}
  - {{name: pin, cmd: /bin/sleep, args: ['60']}}
"#,
            socket.display()
        ),
    )
    .unwrap();
    let _daemon = Daemon::spawn(&mut spawn_daemon(&config, &[]));
    assert!(wait_for_socket(&socket));
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "app"], &[]);
    wait_until(&captured, &["app · idle", "q quit"]);
    let mut writer = master.take_writer().unwrap();
    writer.write_all(b"p").unwrap();
    wait_until(&captured, &["pin \"app\"?"]);
    writer.write_all(b"\x1b[A").unwrap();
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").unwrap();
    // Only app is in the dialog's affected set. Its two branches
    // share a dependency, so the first expands and the second stops.
    wait_until(
        &captured,
        &["pin · app", "● app *", "● shared ↩ ·", "● shared ·"],
    );
    writer.write_all(b"\x1b").unwrap();
    wait_until_gone(&captured, "pin · app");
    writer.write_all(b"q").unwrap();
    wait_for_exit(&mut child, &captured);
    reader_thread.join().unwrap();

    pin_alive_all(&dir, &socket, &["pin"]);
    for bare in [true, false] {
        let Window {
            mut child,
            captured,
            master,
            reader_thread,
        } = if bare {
            spawn_tree(&dir, &[], &[])
        } else {
            spawn_tui(&dir, &[], &[])
        };
        let mut writer = master.take_writer().unwrap();
        if !bare {
            wait_until(&captured, &["[1] dashboard"]);
            writer.write_all(b"\t").unwrap();
        }
        wait_until(
            &captured,
            &["● pin ↩ * ·", "● pin * ·", "● shared ·", "● shared ↩ ·"],
        );
        let screen = screen_text(&captured);
        assert_eq!(screen.matches("● shared ↩ ·").count(), 2, "{screen}");
        assert_eq!(screen.matches('↩').count(), 3, "{screen}");
        writer.write_all(b"q").unwrap();
        wait_for_exit(&mut child, &captured);
        reader_thread.join().unwrap();
    }
}

/// The verb progress dialog (the pin family, the TREE shape): `p`
/// streams the walk and the dialog rises at `validated` — the title
/// naming the verb and the target, the throbber riding the border
/// while the walk runs. The rows are the operation's cast with the
/// dependency closure NESTED beneath its dependent, live from the
/// synced summaries — the dep's pid lands while the dialog still
/// throbs (the walk raises postgres, then api's pre-spawn liturgy
/// holds it open for two seconds) — and live ALL the way: the
/// conclusion swaps the throbber to its terminal glyph, the glass
/// keeps tracking the
/// hub, so a kill outside the window (the dep-watchdog marking the
/// dependent degraded deps, the child still running)
/// repaints the dialog like any other beat. Esc closes it, aborting
/// nothing.
#[test]
fn the_pin_dialog_rises_the_tree_tracks_the_hub_live() {
    let dir = temp_dir("progress-dialog");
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
    } = spawn_tui(&dir, &["--process", "api"], &[]);
    wait_until(&captured, &["api · idle", "q quit"]);

    let mut writer = master.take_writer().expect("take the pty writer");
    // THE PIN, BY ITS CONFIRM: the glass asks after the process, the
    // walk up plus Enter fires the walk — it claims the idle forest,
    // postgres rises beneath api, api's pre-spawn liturgy holds the
    // walk open — and the dialog lives for the whole arc. THE
    // FOOTER'S TRUTH UNDER THE GLASS: the confirm is non-toggleable,
    // so the footer blanks whole — nothing it names answers while
    // the glass owns the keys.
    writer.write_all(b"p").expect("type p into the window");
    wait_until(&captured, &["pin \"api\"?", "> cancel"]);
    let under = screen_text(&captured);
    let footer = footer_text(&captured);
    assert_eq!(footer, "", "the confirm glass blanks the footer: {under:?}");
    writer
        .write_all(b"\x1b[A")
        .expect("type up into the window");
    wait_until(&captured, &["> confirm"]);
    writer.write_all(b"\r").expect("type enter into the window");

    // THE DIALOG: the title names the verb and the target — and the
    // throbber rides it while the walk runs (the poll cannot know
    // which beat it caught; the cycle is the assertion). The footer
    // stays blank under it too — the progress dialog owns the keys
    // until Esc.
    let title = wait_line(&captured, "pin · api");
    assert!(
        throbbed(&title, "pin"),
        "the throbber rides the border while the walk runs: {title:?}"
    );
    // The close hint rides the bottom border's right corner — the
    // dialog's one key, spoken where the hand rests.
    wait_until(&captured, &["esc close"]);
    let under = screen_text(&captured);
    let footer = footer_text(&captured);
    assert_eq!(
        footer, "",
        "the progress dialog blanks the footer: {under:?}"
    );

    // THE ROWS THROB IN STEP: api's pre-spawn liturgy holds the walk
    // open — its row sits in flight for seconds, and the BEAT frame
    // lands on the glass beside the title's spinner (the poll cannot
    // know which beat it catches; the catch itself is the proof).
    wait_until(&captured, &["◉ api"]);

    // THE TREE, LIVE: the rows nest the closure and track the hub —
    // postgres's pid lands in its (indented) row while the title
    // STILL THROBS (api's pre-spawn liturgy — sleep 2 — holds the
    // walk open around it).
    let start = Instant::now();
    let live = loop {
        let screen = screen_text(&captured);
        let row = screen
            .lines()
            .find(|line| line.contains("postgres · [default]") && line.contains(" · pid "));
        let title = screen.lines().find(|line| line.contains("pin · api"));
        if let (Some(row), Some(title)) = (row, title)
            && throbbed(title, "pin")
        {
            break row.to_owned();
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "the dep's pid never landed while the walk lived — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(
        live.contains("● postgres"),
        "the dep's row nested under its dependent, alive glyph and all: {live:?}"
    );

    // THE CONCLUSION: the receipt swaps the throbber to its terminal
    // — and the rows, live throughout, carry the whole risen cast
    // (both rows with their pids). Nothing is captured: this is
    // convergence, not a frame.
    let start = Instant::now();
    loop {
        let screen = screen_text(&captured);
        let title = screen.lines().find(|line| line.contains("pin · api"));
        let postgres = screen
            .lines()
            .find(|line| line.contains("postgres · [default]") && line.contains(" · pid "));
        let api = screen
            .lines()
            .find(|line| line.contains("● api * · [default]") && line.contains(" · pid "));
        if let Some(title) = title
            && postgres.is_some()
            && api.is_some()
            && !throbbed(title, "pin")
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "the walk never concluded — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // THE LIVE GLASS: postgres dies OUTSIDE the window and the
    // dep-watchdog marks api `degraded deps` (the child
    // never died — the corpse count stays one), and the open dialog
    // repaints the verdicts like any other beat: postgres speaks
    // `crashed`, api speaks the degraded mark.
    let pg_pid = processes_json(&socket)["processes"]
        .as_array()
        .expect("processes array")
        .iter()
        .find(|row| row["name"] == "postgres")
        .expect("postgres on the wire")["pid"]
        .as_u64()
        .expect("the alive dep's pid");
    necroproc::util::signal::signal_group(pg_pid as u32, libc::SIGKILL);
    wait_until(&captured, &["● 1 degraded · ◉ 1 crashed"]);
    let start = Instant::now();
    loop {
        let screen = screen_text(&captured);
        let pg_dead = screen
            .lines()
            .any(|line| line.contains("postgres · [default]") && line.contains(" · crashed"));
        let api_marked = screen
            .lines()
            .any(|line| line.contains("api * · [default]") && line.contains(" · degraded deps"));
        if pg_dead && api_marked {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "the dialog never repainted the verdicts — screen so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // ESC: closes and aborts nothing — the walk was long concluded.
    writer.write_all(b"\x1b").expect("tap escape");
    wait_until_gone(&captured, "pin · api");

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
