//! The pane's history walks under a REAL pty: the wheel's
//! three-row notches and the keyboard's one-row steps — two
//! vocabularies over one parser, the rule's right slot naming
//! the seat either way. Split beside the monitor's other
//! walks (the house tests-file pattern; the file law).

use std::time::Duration;

use super::*;

/// THE WHEEL: the mouse wheel is the monitor pane's
/// scrollback control. The monk chants thirty verses — more than the
/// daemon's 24-row viewport holds — and sleeps, so the parser holds
/// history the pane cannot show. Up-notches walk the pane back through
/// it (part-way first, then to the spawn separator at the very
/// top), and down-notches return the live tail; the raw `?1000h`
/// proves the window took the wheel over from the terminal for its
/// lifetime.
///
/// The arithmetic this test rides: the separator plus thirty CRLF
/// verses is 31 content rows plus the cursor's empty resting row — 32
/// on a 24-row viewport — so eight rows of history sit above the live
/// window (separator + verses 10..16) and the 21-row pane (the
/// fixed pane's ten rows went to the body), anchored at the cursor's
/// bottom, opens on verses 20..39. A scrolled pane seats at the
/// window's TOP, so the partial scroll still tops on `verse 11` and
/// the full clamp still opens on the separator.
#[test]
fn the_wheel_scrolls_the_pane_back_through_the_history() {
    let dir = temp_dir("wheel");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_monk(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // THE PIN raises monk before the window: the pane's verses flow
    // from the opening frame.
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
        "{}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_process(&socket, "monk", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "monk"], &[]);

    // Startup: the chosen strip ALIVE — the chant already running (the
    // fan-out's diary lines wait behind `D`; the strip's presence
    // implies the subscriptions). The strip rides the composed top
    // rule — one row BELOW the horde panel — and the bottom rule
    // speaks the live tail.
    wait_until(&captured, &["monk * · alive", "q quit", "live tail"]);
    let screen = screen_text(&captured);
    let rows = screen.lines().collect::<Vec<_>>();
    assert_eq!(rows.len(), 24, "the decode is the full screen");
    assert!(
        rows[0].starts_with(" NECROPROC  [1] dashboard · [2] monitor: monk"),
        "the tab strip rules the first row, the logo leading: {:?}",
        rows[0]
    );
    assert_eq!(
        rows[1].trim_end(),
        "    ● 1 alive",
        "the horde panel names the world, indented to the titles' column: {:?}",
        rows[1]
    );
    assert!(
        rows[2].starts_with("─══ monk * · alive"),
        "the strip hugs the top rule's LEFT edge: {:?}",
        rows[2]
    );
    assert!(
        rows[22].trim_end().ends_with("══ live tail ══─"),
        "the scroll state hugs the bottom rule's RIGHT edge: {:?}",
        rows[22]
    );

    // The operator summons from outside the window (the monitor test's
    // pin): thirty verses ride the already-warm subscription into the
    // parser, and the pane opens on the live tail — verses 30..39 with
    // the cursor's empty resting row at its bottom.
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
    wait_until(&captured, &["monk * · alive", "verse 39"]);
    // The verse stream ENDS at 39 (the child sleeps after the seq) —
    // wait it out so the scroll math is deterministic against a fixed
    // history.
    std::thread::sleep(Duration::from_millis(800));

    // The wheel capture is a raw-byte fact, not a screen cell.
    assert!(
        String::from_utf8_lossy(
            &captured
                .lock()
                .expect("the capture lock cannot be poisoned")
        )
        .contains("\u{1b}[?1000h"),
        "the window must take over the mouse wheel"
    );

    // Two up-notches, six rows — a PARTIAL scroll, no clamp: the pane
    // tops on `verse 15` and the tail has left it, and the bottom rule
    // names the walk (the scroll state IS the bottom rule). The
    // geometry is the seat's: the child summoned into the holder's 20×80
    // world (the boot takeover post), so the screen holds verses
    // 21..39 and the seat walks the scrollback's tail.
    let mut writer = master.take_writer().expect("take the pty writer");
    wheel(&mut writer, 2, true);
    wait_until(&captured, &["history ↑ 6"]);
    assert!(
        !screen_text(&captured).contains("verse 39"),
        "the tail left the pane while scrolled back: {:?}",
        screen_text(&captured)
    );

    // Two more demand the full twelve and clamp there. The rule names
    // the clamp (the top row's content rides the separator count —
    // under the birth law the resize edge precedes the spawn in the
    // history, so the clamp's top row is a verse, not the spawn line).
    wheel(&mut writer, 2, true);
    wait_until(&captured, &["history ↑ 12"]);

    // Four down-notches travel the full twelve the other way: past the
    // clamp, back to the live tail — the history leaves, the newest
    // verses return, and the rule returns to its rest.
    wheel(&mut writer, 4, false);
    wait_until(&captured, &["verse 30", "verse 39", "live tail"]);
    assert!(
        !screen_text(&captured).contains("verse 10"),
        "the history left the pane at the tail: {:?}",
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

/// THE ARROWS CYCLE THE MONITOR: `Left`/`Right` walk the chosen pane
/// through the catalog's world order — WRAPPING both ends — and the
/// switch rides the dropdown's own `switch_to` path, so the pane
/// re-points (the old body sweeps) and the strip's label follows.
/// The banner needles prove each seat: two processes, both pinned
/// alive from OUTSIDE the window, each pane speaking its own ready
/// line and nothing of its neighbor's. The footer stays quiet about
/// the walk (the surplus key, unadvertised like every other).
#[test]
fn the_arrows_cycle_the_chosen_pane_through_the_catalog() {
    let dir = temp_dir("cycle");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: api\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo api-ready; sleep 30\"]\n\
             \x20 - name: postgres\n\
             \x20   presets:\n\
             \x20     - name: default\n\
             \x20       cmd: /bin/sh\n\
             \x20       args: [-c, \"echo pg-ready; sleep 30\"]\n",
            socket.display()
        ),
    )
    .expect("write the two-banner config");
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: both pinned alive from
    // OUTSIDE, each parser warm with its own banner — the ring walk
    // below re-points between warm panes, never waiting on a raise.
    for name in ["api", "postgres"] {
        let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
            .args(["pin", name])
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
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);
    wait_until(&captured, &["api * · alive", "api-ready"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // RIGHT — the neighbor: postgres's strip label, its banner riding
    // the warm parser, and api's body SWEPT (a switch is a
    // re-render from another parser, not a re-subscribe).
    writer
        .write_all(b"\x1b[C")
        .expect("type right into the window");
    wait_until(&captured, &["postgres * · alive", "pg-ready"]);
    wait_until_gone(&captured, "api-ready");

    // RIGHT again — off the last WRAPS to the first: api's seat
    // returns whole (label, banner, pin fact).
    writer
        .write_all(b"\x1b[C")
        .expect("type right into the window");
    wait_until(&captured, &["api * · alive", "api-ready"]);
    wait_until_gone(&captured, "pg-ready");

    // LEFT — backward off the first WRAPS to the last: postgres
    // again.
    writer
        .write_all(b"\x1b[D")
        .expect("type left into the window");
    wait_until(&captured, &["postgres * · alive", "pg-ready"]);
    wait_until_gone(&captured, "api-ready");

    // LEFT again — the plain backward step lands home on api, and
    // the walk never advertised itself: the footer keeps its base
    // row (the arrows are the surplus key, unadvertised like the
    // wheel).
    writer
        .write_all(b"\x1b[D")
        .expect("type left into the window");
    wait_until(&captured, &["api * · alive", "api-ready"]);
    wait_until_gone(&captured, "pg-ready");
    let footer = footer_text(&captured);
    assert_eq!(
        footer, "q quit · tab procs · z freeze · ? hint · s shutdown · c rescan",
        "the arrows stay unadvertised: {footer:?}"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE KEYBOARD'S HISTORY WALK: Up climbs the pane's history ONE row
/// per press (the house's step — the wheel keeps its three-row tick),
/// Down walks back toward the present, and `G` — the capital; `g`
/// stays the category fetch — snaps the live tail home in one step.
/// The legs ride the rule's left slot the whole way: the arrows speak
/// while history exists, `G tail` only while the seat sits away from
/// the tail, the right slot naming the state either way.
#[test]
fn the_arrows_scroll_the_pane_one_row_per_press() {
    // The wheel walk's own rig: monk pinned before the window, the
    // second summon deepening the history, the wait-out making the
    // scroll arithmetic deterministic against a fixed past.
    let dir = temp_dir("arrow-scroll");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_monk(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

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
        "{}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_process(&socket, "monk", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "monk"], &[]);

    // At the tail with a boot history: the arrows leg speaks (the
    // pane holds rows above the window), `G tail` does not — the key
    // would do nothing here.
    wait_until(
        &captured,
        &["monk * · alive", "q quit", "live tail", "↑/↓ scroll"],
    );
    let screen = screen_text(&captured);
    let rows = screen.lines().collect::<Vec<_>>();
    assert!(
        rows[22].contains("↑/↓ scroll") && !rows[22].contains("G tail"),
        "the tail's rule: arrows yes, snap no: {:?}",
        rows[22]
    );

    // The second summon rides the warm subscription; the stream ends
    // at verse 39 and sleeps — the walk's arithmetic fixed.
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
        "{}",
        String::from_utf8_lossy(&pin.stderr)
    );
    wait_until(&captured, &["monk * · alive", "verse 39"]);
    std::thread::sleep(Duration::from_millis(800));

    let mut writer = master.take_writer().expect("take the pty writer");

    // ONE press, ONE row — the rule names the single row, the leg
    // gains the snap (the seat has a tail to return to now).
    writer
        .write_all(b"\x1b[A")
        .expect("type Up into the window");
    wait_until(&captured, &["history ↑ 1"]);
    let screen = screen_text(&captured);
    let rows = screen.lines().collect::<Vec<_>>();
    assert!(
        rows[22].contains("G tail"),
        "the scrolled rule advertises the snap: {:?}",
        rows[22]
    );

    // A second press climbs another row — one per press, neither the
    // wheel's tick nor a page.
    writer
        .write_all(b"\x1b[A")
        .expect("type Up into the window");
    wait_until(&captured, &["history ↑ 2"]);

    // Down walks back toward the present, one row.
    writer
        .write_all(b"\x1b[B")
        .expect("type Down into the window");
    wait_until(&captured, &["history ↑ 1"]);

    // The capital snaps the tail whole: the verses return, the rule
    // rests, and the snap's leg dies with the seat it named — while
    // the arrows keep speaking (the history stays).
    writer.write_all(b"G").expect("type G into the window");
    wait_until(&captured, &["verse 30", "verse 39", "live tail"]);
    let screen = screen_text(&captured);
    let rows = screen.lines().collect::<Vec<_>>();
    assert!(
        rows[22].contains("↑/↓ scroll") && !rows[22].contains("G tail"),
        "the tail again: the snap's leg died with its work: {:?}",
        rows[22]
    );

    // Lowercase `g` is NOT the pane: the category fetch dispatches —
    // on the empty registry a refusal note, the pane unscrolled.
    writer.write_all(b"g").expect("type g into the window");
    wait_until(&captured, &["no categories"]);

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE STACKING SWEEP: two swaps land within one flight — `Right`,
/// a beat of frames, then `Right` again — and the second swap STACKS
/// a layer instead of killing the first: both fronts run at once
/// (the new one from the top row, the elder still traveling below
/// it), the glass converging to the newest body row by row. The
/// proof: cedar's whole body stands past both layers' totals, and
/// nothing of ash's or birch's remains — no artifact of the pile.
#[test]
fn the_double_swap_stacks_the_flight_and_lands_the_newest_body() {
    let dir = temp_dir("stack");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_trio(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // All three pinned alive from OUTSIDE the window: each parser
    // warm with its own three lines — the swaps re-point between
    // warm panes, the sweep washing whole bodies.
    for name in ["ash", "birch", "cedar"] {
        let pin = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
            .args(["pin", name])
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
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "ash"], &[]);
    wait_until(
        &captured,
        &["ash * · alive", "ash-one", "ash-two", "ash-three"],
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // RIGHT — ash → birch: the first sweep's front starts down the
    // body. A beat of frames lets the flight BE one (several 4ms
    // beats — the swap armed, the sweep flying) before the second
    // swap lands inside it.
    writer
        .write_all(b"\x1b[C")
        .expect("type right into the window");
    wait_until(&captured, &["birch * · alive"]);
    std::thread::sleep(Duration::from_millis(30));

    // RIGHT again — birch → cedar INSIDE the flight: the stack.
    writer
        .write_all(b"\x1b[C")
        .expect("type right into the window again");
    wait_until(&captured, &["cedar * · alive"]);

    // CONVERGENCE: past both layers' totals the newest body stands
    // whole — every cedar line, the strip's label with it. The
    // polls swallow the ~150ms of stacked wash.
    wait_until(&captured, &["cedar-one", "cedar-two", "cedar-three"]);

    // NO ARTIFACTS: neither elder's body survives the pile — not
    // ash's (the seed) and not birch's (the transient band the
    // elder's front spoke below the newest). Each line gone, then
    // the whole-screen negative: no ash or birch word anywhere.
    wait_until_gone(&captured, "ash-two");
    wait_until_gone(&captured, "birch-two");
    let screen = screen_text(&captured);
    for word in [
        "ash-one",
        "ash-two",
        "ash-three",
        "birch-one",
        "birch-two",
        "birch-three",
    ] {
        assert!(
            !screen.contains(word),
            "the pile left no {word} artifact: {screen:?}"
        );
    }

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
