//! The tab dropdown: the toggle and the monitored switch, the
//! rival death's repaint of the still-open dropdown.

use std::io::Write as _;
use std::time::Duration;

use crate::common::*;
use crate::helpers::*;

/// The dropdown (Tab — the `o` alias retired): a centered modal
/// over the horde vocabulary — the theme's state icon, the pin glyph,
/// the active preset — whose Enter switches the monitored process. The switch is LOCAL
/// (the fan-out law): web's parser has been warm since boot, so the
/// pane re-points with no new subscription, and the OUTPUT the old
/// pane carried leaves the screen in the same breath. The cursor opens
/// on the monitored process; Esc closes; `q` (which a modal swallows)
/// works again after — that is the close's proof.
#[test]
fn the_tab_dropdown_toggles_and_switches_the_monitored_process() {
    let dir = temp_dir("dropdown");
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

    // Startup: both parsers warm from t=0 (their diary lines wait
    // behind `d`; the strip's presence implies the fan-out), the
    // default strip on api (the list order's first) — IDLE (the lazy
    // law).
    wait_until(&captured, &["api · idle", "q quit"]);

    // The operator summons api from OUTSIDE the window — its opening
    // line rides the warm subscription into the pane.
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
    wait_until(&captured, &["api * · alive", "api-ready"]);

    let mut writer = master.take_writer().expect("take the pty writer");

    // The retired `o` alias maps to NOTHING: a modal must not open
    // (the negative gates the Tab proof below — an `o` that still
    // worked would make this a pass even if Tab were broken).
    writer
        .write_all(b"o")
        .expect("type the retired o into the window");
    std::thread::sleep(Duration::from_millis(100));
    let retired = screen_text(&captured);
    assert!(
        !retired.contains("processes · api"),
        "the o alias is retired — no modal may open: {retired:?}"
    );

    // Tab opens the dropdown: the server-sorted list, the cursor on the
    // monitored api — the horde vocabulary in the ASCII glyph column
    // (`●` alive, `*` pin; NO emoji — the static set speaks every
    // glyph), api's pin marker and preset fact riding — and web
    // IDLE beside it (nothing ever claimed it).
    writer.write_all(b"\t").expect("Tab opens the dropdown");
    wait_until(
        &captured,
        &["processes · api", "> ● api * · [default]", "◌ web"],
    );

    // Down to web, Enter: the strip flips and the pane RE-POINTS — the
    // api output is gone in the same breath (a switch is a re-render
    // from another warm parser, not a re-subscribe; the monitor E2E
    // already proved the fan-out's one-subscription law). Web speaks
    // its idle fact — nothing ever claimed it.
    writer.write_all(b"\x1b[B").expect("arrow down to web");
    writer.write_all(b"\r").expect("Enter on web");
    wait_until(&captured, &["web · idle"]);

    // The negative is the point: the pane no longer carries api's
    // output. THE SWEEP LAW: the old body washes out row by row (a
    // ~120ms flight) before web's screen stands whole — the poll
    // waits out the swap's flight, then the decode reads the CURRENT
    // glass. (The strip needle above gates the frame; the rule flips
    // at once, the body sweeps.)
    wait_until_gone(&captured, "api-ready");
    let switched = screen_text(&captured);
    assert!(
        !switched.contains("api-ready"),
        "the pane must re-point away from api: {switched:?}"
    );

    // Switch back — the dropdown opens ON the monitored web this time,
    // and the arrows are a CAROUSEL: one Down (past the last row)
    // WRAPS to api, Enter lands there. api's screen is STILL there,
    // output and all, straight from the parser that never stopped
    // eating.
    writer.write_all(b"\t").expect("Tab opens the dropdown");
    wait_until(&captured, &["processes · web"]);
    writer
        .write_all(b"\x1b[B")
        .expect("arrow Down wraps to api");
    writer.write_all(b"\r").expect("Enter on api");
    wait_until(&captured, &["api * · alive", "api-ready"]);

    // Tab opens, Tab TOGGLES it closed — the same key both ways — and
    // `q` (swallowed while a modal is up) closes the WINDOW only after
    // the close, which is the close's proof. The write before `q` must
    // be consumed ALONE: a `q` racing the previous byte lands in the
    // same read buffer and merges (the modal's catch-all then swallows
    // the pair — the same line-riding lesson the freeze page taught
    // the harness).
    writer.write_all(b"\t").expect("Tab opens the dropdown");
    wait_until(&captured, &["processes · api"]);
    writer.write_all(b"\t").expect("Tab closes the dropdown");
    std::thread::sleep(Duration::from_millis(100));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("processes · api"),
        "Tab closed the dropdown: {closed:?}"
    );
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // The glyph THEME rides the same layer chain the CLI speaks (flag >
    // env > config > ASCII): a second window under
    // `NECROPROC_GLYPHS=nerd-font` opens the same dropdown in the Nerd
    // column — the thumbtack pin, the heart_pulse alive icon — proof
    // the modal's pictograms come from the theme, not literals.
    let Window {
        child: mut nerd_child,
        captured: nerd_captured,
        master: nerd_master,
        reader_thread: nerd_reader,
    } = spawn_tui(
        &dir,
        &["--process", "api"],
        &[("NECROPROC_GLYPHS", "nerd-font")],
    );
    // api is still pinned from the first half — the strip speaks
    // alive, the suffix the Nerd thumbtack (the strip rides the
    // theme's glyphs like every pinned surface).
    wait_until(&nerd_captured, &["api \u{f08d} · alive"]);
    let mut nerd_writer = nerd_master.take_writer().expect("take the pty writer");
    nerd_writer
        .write_all(b"\t")
        .expect("Tab opens the dropdown");
    // The state glyph is the static set's — themeless — so the column
    // shows in the PIN alone: the Nerd thumbtack suffixing api's name.
    wait_until(&nerd_captured, &["processes · api", "> ● api \u{f08d}"]);
    nerd_writer
        .write_all(b"\t")
        .expect("Tab closes the dropdown");
    nerd_writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut nerd_child, &nerd_captured);
    nerd_reader
        .join()
        .expect("the reader thread survives the run");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The dropdown is LIVE: a death driven from OUTSIDE the window — the
/// modal owns every keypress, so the corpse is signalled straight
/// from the suite — repaints the STILL-OPEN chooser: api's state icon
/// flips `+` → `x` under an unmoved cursor, with no close and no
/// reopen (no key was sent between the open and the proof, and the
/// modal title still riding the glass is the no-close's evidence).
/// The name anchor is the point: the icon moves, the selection does
/// not.
#[test]
fn a_death_outside_the_window_repaints_the_still_open_dropdown() {
    let dir = temp_dir("dropdown-live");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_catalog(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    pin_alive(&dir, &socket, "api");
    pin_alive(&dir, &socket, "web");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "api"], &[]);
    wait_until(&captured, &["api * · alive", "q quit"]);

    // The operator summons api from OUTSIDE the window — the suite's
    // CLI speaks the pin, the pane rides the warm subscription.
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
    wait_until(&captured, &["api * · alive", "api-ready"]);

    // The pid comes off the strip — the client's own truth, carried by
    // the wire — and is the handle the kill needs (the modal will own
    // the keyboard; the death cannot be typed into the window).
    let screen = screen_text(&captured);
    let strip = screen
        .lines()
        .find(|line| line.contains("api * · alive"))
        .expect("the alive strip names the process");
    let pid: String = strip
        .split("pid ")
        .nth(1)
        .expect("the strip carries the pid")
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    assert!(!pid.is_empty(), "a pid to kill: {strip:?}");

    let mut writer = master.take_writer().expect("take the pty writer");

    // Tab opens the dropdown on the monitored api: the alive icon
    // under the cursor — the frame the death will flip.
    writer.write_all(b"\t").expect("Tab opens the dropdown");
    wait_until(&captured, &["processes · api", "> ● api * · [default]"]);

    // THE DEATH, from outside: a SIGTERM straight from the suite.
    std::process::Command::new("kill")
        .args(["-TERM", &pid])
        .output()
        .expect("signal the corpse");

    // The STILL-OPEN chooser repaints the truth: the icon flips under
    // an unmoved cursor, the pin glyph and preset fact riding (the
    // pin survives a crash). No close, no reopen — no key was sent.
    wait_until(&captured, &["processes · api", "> ◉ api * · [default]"]);
    let live = screen_text(&captured);
    assert!(
        live.contains("● web"),
        "the rest of the list survives beside the flip (web alive — the birth law): {live:?}"
    );

    // Esc closes; `q` quits — the window's farewell.
    writer.write_all(b"\x1b").expect("Esc closes the dropdown");
    std::thread::sleep(Duration::from_millis(100));
    let closed = screen_text(&captured);
    assert!(
        !closed.contains("processes · api"),
        "Esc closed the dropdown: {closed:?}"
    );
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The dropdown's rows throb too: a daemon-side walk — the watcher's
/// file-change restart, no key pressed anywhere — starts UNDER the
/// open chooser, and the lifecycle transition arms the modal's pulse
/// (the tree rows' own law, transplanted). The row's glyph leaves
/// rest: the beat frame `◉` caught on the glass proves the pulse
/// advances (a dropdown stuck on the resting `○` is the bug this
/// pins). The pre-spawn liturgy holds the raise open for seconds, so
/// the 120ms pulses outlast the poll by a wide margin.
#[test]
fn the_dropdown_rows_throb_while_a_daemon_side_walk_holds_the_stage() {
    let dir = temp_dir("dropdown-throb");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    let app_conf = dir.join("app.conf");
    std::fs::write(&app_conf, "setting=one\n").expect("write the app config");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             processes:\n\
             \x20 - name: app\n\
             \x20   cmd: /bin/sh\n\
             \x20   args: [-c, \"echo app-ready; sleep 30\"]\n\
             \x20   pre_spawn:\n\
             \x20     - cmd: /bin/sh\n\
             \x20       args: [-c, \"sleep 2\"]\n\
             \x20   watchs: [./app.conf]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world settles before the window: the app raises under its
    // own pre-spawn liturgy, and the window aims at it.
    post_json(&socket, "/pin", r#"{"names":["app"]}"#);
    wait_process(&socket, "app", |row| row["state"] == "alive");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "app"], &[]);
    wait_until(&captured, &["app * · alive", "q quit"]);

    // THE DROPDOWN OPENS ON A SETTLED WORLD: the alive disk, the
    // pulse silent (nothing to animate — no timer wakeups).
    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"\t").expect("Tab opens the dropdown");
    wait_until(&captured, &["processes · app", "● app"]);

    // THE EDIT UNDER THE OPEN CHOOSER: the watcher restarts the app
    // in place — the transition arms the modal's pulse, and the BEAT
    // frame lands on the glass (the poll cannot know which beat it
    // catches; the catch itself is the proof — a dropdown stuck on
    // the resting `○` would time out here).
    std::fs::write(&app_conf, "setting=two\n").expect("rewrite the app config");
    wait_until(&captured, &["◉ app"]);

    // THE CYCLE COMPLETES: the walk concludes (the wire's own truth —
    // restarts moved by one) and the row returns to the disk.
    wait_process(&socket, "app", |row| {
        row["state"] == "alive" && row["restarts"] == 1
    });
    wait_until(&captured, &["● app"]);

    // The close (Tab toggles; `q` is swallowed while the modal is
    // up), then the farewell.
    writer.write_all(b"\t").expect("Tab closes the dropdown");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE TAB CYCLE: `H` previous and `L` next walk the strip WRAPPING
/// all three stops — the same global chrome the digits speak, the
/// labels keeping their digit faces. The walk lands on the differing
/// footers (the dashboard's `tab/←/→ focus` row, the monitor's
/// `tab procs`, the log page's plain chrome): a flip is a whole new
/// vocabulary, not a bold swap the eye could miss.
#[test]
fn the_h_and_l_cycle_the_strip_and_wrap() {
    let dir = temp_dir("tab-cycle");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // The landing is the dashboard: its footer speaks the focus row
    // (the monitor's own says `tab procs`), the strip's digit faces
    // painted over all four.
    wait_until(
        &captured,
        &[
            "tab/←/→ focus",
            "[1] dashboard",
            "[2] monitor",
            "[3] log",
            "[4] setting",
        ],
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // L: the next stop — the monitor page.
    writer.write_all(b"L").expect("type L into the window");
    wait_until(&captured, &["tab procs"]);

    // L again: the log page — the ring's third stop, the widget's
    // own rule and the plain chrome footer.
    writer.write_all(b"L").expect("type L into the window");
    wait_until(&captured, &["↑/↓ scroll · G tail", "live tail"]);
    let screen = screen_text(&captured);
    assert!(
        screen.contains(" q quit · ? hint · s shutdown · c rescan "),
        "the log page's footer is the plain chrome: {screen:?}"
    );

    // L a third time: the setting page — the ring's fourth stop,
    // the draft's block whole at the ARRIVAL (a mid-flight frame
    // clips the block; the full field's words are the settled
    // needle).
    writer.write_all(b"L").expect("type L into the window");
    wait_until(&captured, &[" setting ", "theme light: dracular-light"]);
    let screen = screen_text(&captured);
    assert!(
        screen.contains("mode system") && screen.contains("skip intro"),
        "the draft's fields painted: {screen:?}"
    );

    // L a fourth time: past the last stop, WRAPPING home to the
    // dashboard.
    writer.write_all(b"L").expect("type L into the window");
    wait_until(&captured, &["tab/←/→ focus"]);

    // H: the previous stop from the first — wrapping forward to the
    // setting page.
    writer.write_all(b"H").expect("type H into the window");
    wait_until(&captured, &["↑/↓ select · space interact"]);

    // H again: wrapping back to the log. The digit faces ride the
    // whole walk — the cycle never relabels the strip.
    writer.write_all(b"H").expect("type H into the window");
    wait_until(&captured, &["↑/↓ scroll · G tail"]);
    writer.write_all(b"H").expect("type H into the window");
    wait_until(&captured, &["tab procs"]);
    let screen = screen_text(&captured);
    assert!(
        screen.contains("[1] dashboard")
            && screen.contains("[2] monitor")
            && screen.contains("[3] log")
            && screen.contains("[4] setting"),
        "the strip keeps its digit faces: {screen:?}"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
