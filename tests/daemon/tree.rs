//! The streamed verbs' tree on a real pty: the drawn walks, the
//! themed face under nerd font, the pipe degradation, the dark daemon,
//! the abandoned bar, the alt-screen attach.

use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The tail --history cursor contract, on a REAL terminal of the WRONG
/// height: a 30-line history dumped into a 40-row pty — TALLER than
/// the daemon's 24-row viewport — and a LATE live line arriving after
/// the replay. The dump's cursor restore is RELATIVE (the capture ends
/// on the viewport's bottom row; CUU up to the child's row, then CHA),
/// so the cursor lands where the CONTENT says and the late line
/// APPENDS below the history. The previous absolute CUP counted 24
/// from the screen top — inside the printed block — so the late line
/// REPLACED a history row (the spawn separator shifts the layout by
/// one: the victim was `wal flush ok 22`, garbled to `wal late
/// line22`). Both facts are read off the rendered cells.
#[test]
fn tail_history_replay_appends_live_bytes_below_the_history() {
    let dir = temp_e2e_dir("necroproc-e2e-cli-tail-cursor-");
    // Bound at the dir's root: the macOS UDS path cap (~103 bytes)
    // rules out the nested .necroproc spelling for a tag this long.
    // The follow discovers it through the cwd's ./necroproc.yaml (the
    // pty spawn carries the cwd — the config search order).
    let socket = dir.join("daemon.sock");
    // 30 flushes in a burst, one breath (the window in which the
    // follow subscribes and replays), then the LATE line, then silence
    // for the assertion window. The shell child keeps the batch and
    // the pause in one command — the poltergeist flags cannot pause
    // mid-chant. The shell script's `$i` rides the arg as DATA: under
    // the inline-expansion law a literal dollar escapes as `$$`
    // (`$((` opens no reference and stays literal).
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: wal\n    cmd: /bin/sh\n    args: ['-c', 'i=0; while [ $$i -lt 30 ]; do echo \"wal flush ok $$i\"; i=$((i+1)); done; sleep 2; echo \"wal late line\"; sleep 60']\n",
            socket.display()
        ),
    )
    .expect("write the config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    post_json(&socket, "/pin", r#"{"names":["wal"]}"#);
    wait_for_process(&socket, "wal", |p| p["state"] == "alive");
    wait_for_dump(&socket, "wal", "wal flush ok 29");

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["tail", "wal", "--history"], 40, 80);
    wait_pty(&captured, 40, 80, &["wal late line"]);

    // The late line appended BELOW the history — and every history
    // row the absolute CUP would have overwritten is still standing.
    // `wal flush ok 22` is the exact victim: the spawn separator
    // rides the screen's first row, so the dump's 24;1H address lands
    // one row shy of where the naive count puts it — the rendered
    // cells, not arithmetic, are the judge.
    let screen = pty_text(&captured, 40, 80);
    for intact in [
        "wal flush ok 0",
        "wal flush ok 22",
        "wal flush ok 29",
        "wal late line",
    ] {
        assert!(screen.contains(intact), "{intact} must survive: {screen:?}");
    }

    let _ = child.kill();
    let _ = child.wait();
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The tree cast: web depends on postgres (a plain poltergeist that
/// lives forever); web itself holds the kill ladder open
/// (`--ignore-int` + the grace) so a restart's `waiting-kill` stage
/// is a real second-and-a-half on the terminal.
fn write_tree_config(dir: &Path, socket: &Path) -> PathBuf {
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let path = dir.join("necroproc.yaml");
    std::fs::write(
        &path,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: postgres\n    cmd: {poltergeist}\n    args: [--stdout-text, dep-up, --stdout-every, 500]\n  - name: web\n    cmd: {poltergeist}\n    args: [--ignore-int]\n    depends_on: [postgres]\n    stop_timeout: 1500ms\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    path
}

/// The restart's tree, on a REAL terminal: the bar annotates its
/// stage through the dying window while the hub's live row stands
/// beneath it, the receipt lands beneath the stilled bars (the bar
/// swapped to the green terminal, its line back to the verb's bare
/// words — the stage annotation leaves with the walk), and the verb
/// exits clean. The tree is the walk's face; the receipt is the
/// verb's.
#[test]
fn restart_draws_the_tree_and_concludes_on_a_real_terminal() {
    let dir = temp_e2e_dir("necroproc-e2e-tree-restart-");
    let socket = dir.join("daemon.sock");
    let config = write_tree_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The pin (under pipes — the plain face) stands the cast up: web
    // alive, its dependency alive beneath it. The config rides
    // explicitly — the socket's path is the test's own.
    let config_arg = config.to_string_lossy().into_owned();
    let pinned = run_cli(&dir, &["pin", "web", "--config", &config_arg]);
    assert!(pinned.status.success(), "{:?}", pinned.status);
    wait_for_process(&socket, "web", |p| p["state"] == "alive");

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["restart", "web"], 30, 100);
    // THE TREE: the bar carries the walk's stage; the closure's row
    // rides the hub's live truth — the operation plus its living
    // context.
    wait_pty_raw(
        &captured,
        &[
            "restarting web (waiting-kill)",
            "postgres · [default] · alive · pid",
        ],
    );

    let status = child.wait().expect("the verb exits");
    assert_eq!(status.exit_code(), 0, "the restart succeeds");
    // The child can exit before the PTY reader captures its final receipt.
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    // The receipt landed BENEATH the stilled bars — the bar speaks
    // the verb's bare words under the green terminal, the receipt the
    // verb's own verdict.
    let screen = pty_text(&captured, 30, 100);
    assert!(
        screen.contains("web restarted (attempt 2)"),
        "the receipt: {screen:?}"
    );
    assert!(
        screen.contains("\u{2714} restarting web"),
        "the bar wears the success terminal beside the verb's own words: {screen:?}"
    );
    assert!(
        !screen.contains("waiting-kill") && !screen.contains("postgres ·"),
        "the stage word left with the walk and the closure row cleared: {screen:?}"
    );
    // THE DEFAULT'S FACE: not one themed glyph anywhere in the
    // capture — the plain cycle is all the ASCII column offers (the
    // themed arcs share nothing with it).
    let raw = String::from_utf8_lossy(&captured.lock().expect("the capture lock")).into_owned();
    for face in necroproc::cli::glyphs::Glyphs::NERD
        .spinners
        .iter()
        .copied()
        .flat_map(|face| face.glyphs)
    {
        assert!(!raw.contains(face), "the default stays plain: {face:?}");
    }

    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The pin's tree, gated: `waiting-healthy-deps` holds the bar while
/// postgres's row stands live beneath it — the hub feeding the rows'
/// truth while the walk waits, the receipt landing beneath the
/// stilled bar (the success terminal swapped in, the bar staying).
#[test]
fn pin_draws_the_tree_while_the_closure_gates_on_a_real_terminal() {
    let _tcp = crate::tcp_permit();
    let dir = temp_e2e_dir("necroproc-e2e-tree-pin-");
    let socket = dir.join("daemon.sock");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("pick a port")
        .local_addr()
        .expect("the port")
        .port();
    let config = write_gated_config(&dir, &socket, port);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["pin", "web"], 30, 100);
    // The tree: the bar annotated by the walk's gate, the closure's
    // row live beneath it.
    wait_pty_raw(
        &captured,
        &["pinning web", "waiting-healthy-deps", "postgres ·"],
    );

    let status = child.wait().expect("the verb exits");
    assert_eq!(status.exit_code(), 0, "the pin succeeds");
    // The reader may still be draining the receipt after child exit.
    // The success bar stays on screen alongside the complete receipt.
    wait_pty(
        &captured,
        30,
        100,
        &["\u{2714} pinning web", "pinned [", "1 process pinned"],
    );

    let _ = child.kill();
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The themed face: under `--nerd-font` the walk rolls one of the
/// palette's three themed arcs for its bars — the raw capture carries
/// a themed glyph (the roll decides which; the test only demands a
/// member of the set, which shares nothing with the plain cycle) —
/// and the walk concludes on the receipt like any other.
#[test]
fn the_tree_dresses_its_bars_in_a_themed_face_under_nerd_font() {
    let _tcp = crate::tcp_permit();
    let dir = temp_e2e_dir("necroproc-e2e-tree-nerd-");
    let socket = dir.join("daemon.sock");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("pick a port")
        .local_addr()
        .expect("the port")
        .port();
    let config = write_gated_config(&dir, &socket, port);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["pin", "web", "--nerd-font"], 30, 100);
    // The tree rides its gate — the bars spinning the rolled face.
    wait_pty_raw(
        &captured,
        &["pinning web", "waiting-healthy-deps", "postgres ·"],
    );

    // THE FACE: a themed glyph in the raw capture — any member of the
    // nerd column's arcs, riding IN COLOR: the tick strings carry the
    // face's own codes, so the capture holds a themed glyph AND its
    // SGR sequence. The capture is the byte log, not the screen:
    // conclusion clears change nothing here.
    let raw = String::from_utf8_lossy(&captured.lock().expect("the capture lock")).into_owned();
    assert!(
        necroproc::cli::glyphs::Glyphs::NERD
            .spinners
            .iter()
            .copied()
            .flat_map(|face| face.glyphs)
            .any(|glyph| raw.contains(glyph)),
        "the rolled face rode the bars"
    );
    assert!(
        necroproc::cli::glyphs::Glyphs::NERD
            .spinners
            .iter()
            .copied()
            .flat_map(|face| face.colors)
            .any(|color| raw.contains(
                anstyle::Style::new()
                    .fg_color(Some(*color))
                    .render()
                    .to_string()
                    .as_str()
            )),
        "the face rode in its color"
    );

    let status = child.wait().expect("the verb exits");
    assert_eq!(status.exit_code(), 0, "the pin succeeds");
    // Child exit can precede the PTY reader's final receipt bytes.
    wait_pty(&captured, 30, 100, &["pinned [", "1 process pinned"]);

    let _ = child.kill();
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The degradation law: the same verb under PIPES meets the plain
/// face — the plain dim lines on stdout, the receipt, and NOT A LINE
/// of tree on stderr.
#[test]
fn the_tree_degrades_to_plain_lines_under_a_pipe() {
    let _tcp = crate::tcp_permit();
    let dir = temp_e2e_dir("necroproc-e2e-tree-pipe-");
    let socket = dir.join("daemon.sock");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("pick a port")
        .local_addr()
        .expect("the port")
        .port();
    let config = write_gated_config(&dir, &socket, port);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    let config_arg = config.to_string_lossy().into_owned();
    let output = run_cli(&dir, &["pin", "web", "--config", &config_arg]);
    assert!(output.status.success(), "{:?}", output.status);
    let stdout = String::from_utf8_lossy(&output.stdout);
    for expected in [
        "validated: web",
        "waiting-healthy-deps",
        "pinned [",
        "1 process pinned",
    ] {
        assert!(
            stdout.contains(expected),
            "the plain face speaks {expected:?}: {stdout:?}"
        );
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.is_empty(), "a pipe never sees the tree: {stderr:?}");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The disconnect law, on the tree: the daemon ripped away mid-walk
/// stills every bar at the failure terminal (a dead walk must not
/// keep spinning, and a story that lost its ending wears the red
/// glyph) and the verb speaks the same dark story `tail` does, exit
/// non-zero.
#[test]
fn a_dead_daemon_wears_the_failure_terminal_and_names_the_dark() {
    let dir = temp_e2e_dir("necroproc-e2e-tree-dark-");
    let socket = dir.join("daemon.sock");
    let config = write_tree_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The pin (under pipes — the plain face) stands the cast up: web
    // alive, its dependency alive beneath it. The config rides
    // explicitly — the socket's path is the test's own.
    let config_arg = config.to_string_lossy().into_owned();
    let pinned = run_cli(&dir, &["pin", "web", "--config", &config_arg]);
    assert!(pinned.status.success(), "{:?}", pinned.status);
    wait_for_process(&socket, "web", |p| p["state"] == "alive");
    // The cast's pids — the walk's group-mates, orphaned the moment
    // the daemon dies without its goodbye; the test takes them at the
    // end so nothing leaks.
    let snapshot = processes(&socket);
    let pid_of = |name: &str| -> u32 {
        summary_opt(&snapshot, name).expect("the cast member")["pid"]
            .as_u64()
            .expect("the pid") as u32
    };
    let web_pid = pid_of("web");
    let postgres_pid = pid_of("postgres");

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["restart", "web"], 30, 100);
    wait_pty_raw(&captured, &["restarting web (waiting-kill)"]);

    // The daemon ripped away mid-kill — SIGKILL, no goodbye.
    necroproc::util::signal::signal_group(daemon.pid(), libc::SIGKILL);

    let status = child.wait().expect("the verb exits");
    // Clean up the orphaned groups before checking the terminal output.
    for pid in [web_pid, postgres_pid] {
        necroproc::util::signal::signal_group(pid, libc::SIGKILL);
    }
    assert_ne!(status.exit_code(), 0, "the dark ends the verb");
    // Child exit can precede the reader's final frame.
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    let screen = pty_text(&captured, 30, 100);
    // The bar stays, the failure terminal riding first — the walk's
    // last words beside the red cross — and no cycle stroke spins
    // over the dead walk.
    assert!(
        screen.contains("\u{10102} restarting web"),
        "the bar wears the failure terminal at the dark: {screen:?}"
    );
    assert!(
        !screen.contains("- restarting web")
            && !screen.contains("\\ restarting web")
            && !screen.contains("| restarting web")
            && !screen.contains("/ restarting web"),
        "the dead walk never keeps spinning: {screen:?}"
    );
    // The dark story: SIGKILL rips the body mid-frame — no goodbye, no
    // clean EOF — so the follower speaks the transport's own death
    // (the broke stream, the route named), exit non-zero.
    assert!(
        screen.contains("broke") && screen.contains("/processes/default%2Fweb/restart"),
        "the dark story: {screen:?}"
    );

    drop(master);
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The failure's shape, on the tree: a walk that fails mid-air
/// ABANDONS its bar — the line stays where it stood — and the verdict
/// names the liturgy, exit non-zero. The hook holds the walk a full
/// second (`waiting-pre-spawn`), so the bar draws before the verdict.
#[test]
fn a_failed_walk_abandons_the_bar_and_names_the_verdict() {
    let dir = temp_e2e_dir("necroproc-e2e-tree-fail-");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\nprocesses:\n  - name: doomed\n    cmd: {poltergeist}\n    args: [--stdout-text, doomed-up, --stdout-every, 500]\n    pre_spawn:\n      - cmd: /bin/sh\n        args: [-c, \"sleep 1; exit 7\"]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));

    // The first raise dies IN THE LITURGY — but the pin itself lands
    // (the raise is the supervisor's own arc; the selection succeeded)
    // and doomed stands as a corpse the corrective rite can target.
    let config_arg = config.to_string_lossy().into_owned();
    let pinned = run_cli(&dir, &["pin", "doomed", "--config", &config_arg]);
    assert!(pinned.status.success(), "the pin lands: {:?}", pinned);
    wait_for_process(&socket, "doomed", |p| {
        p["state"]["crashed"] == "pre_spawn_failed"
    });

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["restart", "doomed"], 30, 100);
    // The bar draws through the liturgy's whole second — then the
    // hook refuses again and the walk fails mid-air.
    wait_pty_raw(&captured, &["restarting doomed (waiting-pre-spawn)"]);

    let status = child.wait().expect("the verb exits");
    assert_ne!(status.exit_code(), 0, "the verdict ends the verb");
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    let bytes = captured.lock().expect("the capture lock").clone();
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    assert!(
        raw.contains("pre-spawn"),
        "the verdict names the liturgy: {raw:?}"
    );

    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The attach viewer's render ritual, on a REAL terminal: the enters
/// arrive (the alternate screen, SGR mouse capture), the parse is
/// RENDERED — ratatui paints the local parser's cells, monk-rune
/// readable on the glass — and ctrl-c (the signal, the terminal's own
/// semantics) quits clean with the shell restored. The order is the
/// vision: enter → render → restore.
#[test]
fn attach_paints_the_alt_screen_and_restores_on_ctrl_c() {
    let dir = temp_e2e_dir("necroproc-e2e-cli-attach-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_monk_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    settle_monk(&socket);

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["attach", "monk"], 30, 100);
    wait_pty_raw(&captured, &["\x1b[?1049h", "\x1b[?1006h"]);
    wait_pty(&captured, 30, 100, &["monk-rune"]);

    necroproc::util::signal::signal_group(
        child.process_id().expect("the viewer published its pid"),
        libc::SIGINT,
    );
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                assert!(
                    status.success(),
                    "ctrl-c is a deliberate quit: {:?}",
                    status.exit_code()
                );
                break;
            }
            Ok(None) => assert!(Instant::now() < deadline, "attach never quit"),
            Err(err) => panic!("waiting on the viewer failed: {err}"),
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let text = {
        let guard = captured.lock().expect("the capture lock");
        String::from_utf8_lossy(&guard[..]).into_owned()
    };
    let entered = text.find("\x1b[?1049h").expect("alt screen entered");
    let painted = text.find("monk-rune").expect("snapshot painted");
    let restored = text.rfind("\x1b[?1049l").expect("alt screen restored");
    assert!(
        entered < painted && painted < restored,
        "the vision ran enter → render → restore: {text:?}"
    );
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE WHEEL SCROLLS THE VIEWER'S OWN POOL — and the seat never moves.
/// attach herald (spilled: the chants have scrolled the spawn banner
/// into the daemon's scrollback) on a 30×100 window: the stored
/// geometries stay the config truth (24×80 — no seat, no PTY resize;
/// tail holds the seat, attach never asks), the spawn banner returns
/// under the wheel-up (the monitor's exact math — three rows a notch),
/// recedes under the wheel-down, and the LOCAL `q` key quits clean.
/// (The temp prefix stays SHORT: the socket path rides it, and the
/// Unix-socket address caps a path at 104 bytes.)
#[test]
fn attach_never_claims_the_seat_and_the_wheel_scrolls_back() {
    let dir = temp_e2e_dir("attach-wheel-");
    let socket = dir.join(".necroproc").join("daemon.sock");
    std::fs::create_dir_all(socket.parent().expect("parent exists")).expect("create runtime dir");
    let config = write_monk_config(&dir, &socket);

    let mut command = spawn_daemon(&config, &[]);
    let _daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket));
    settle_monk(&socket);

    // Herald chants forever: pinned now, spilled soon — the wheel's
    // pool fills while the banner retreats above the fold.
    let (status, _) = post_json(&socket, "/pin", r#"{"names":["herald"]}"#);
    assert!(status.contains("200"), "herald rises: {status}");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (_, dump) = get(&socket, "/processes/herald/output?history=true");
        if dump.matches("herald-verse").count() >= 30 {
            break;
        }
        assert!(Instant::now() < deadline, "herald never spilled");
        std::thread::sleep(Duration::from_millis(100));
    }

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(&dir, &["attach", "herald"], 30, 100);
    wait_pty(&captured, 30, 100, &["herald-verse"]);

    // THE SEAT NEVER MOVES: both stored geometries stay the config
    // truth while the viewer rides a 30×100 window.
    let (_, body) = get(&socket, "/screen?process=monk");
    assert!(body.contains("\"rows\":24"), "monk's rows unmoved: {body}");
    assert!(body.contains("\"cols\":80"), "monk's cols unmoved: {body}");
    let (_, body) = get(&socket, "/screen?process=herald");
    assert!(
        body.contains("\"rows\":24"),
        "herald's rows unmoved: {body}"
    );
    assert!(
        body.contains("\"cols\":80"),
        "herald's cols unmoved: {body}"
    );

    // THE WHEEL UP: twelve notches, thirty-six rows — the spawn
    // banner (scrolled off by the chants) back on the glass.
    let mut writer = master.take_writer().expect("take the pty writer");
    wheel(&mut writer, 12, true);
    wait_pty(&captured, 30, 100, &["· [default] · spawn #1 (spawn)"]);

    // THE WHEEL DOWN: live again — the banner recedes, the chants
    // return.
    wheel(&mut writer, 12, false);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let screen = pty_text(&captured, 30, 100);
        if !screen.contains("· [default] · spawn #1 (spawn)") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the banner never receded: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(pty_text(&captured, 30, 100).contains("herald-verse"));

    // The LOCAL key quits: `q` is the viewer's own.
    writer.write_all(b"q").expect("type q into the viewer");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                assert!(
                    status.success(),
                    "q is a deliberate quit: {:?}",
                    status.exit_code()
                );
                break;
            }
            Ok(None) => assert!(Instant::now() < deadline, "attach never quit"),
            Err(err) => panic!("waiting on the viewer failed: {err}"),
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
