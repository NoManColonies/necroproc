//! The tty seats: the launchers' flags, the auto-exec scan, the bare
//! daemon's ignored terminal, the resize seat, the tail seat.

use necroproc::wire::ScreenGeometry;
use portable_pty::PtySize;
use serde_json::Value;
use std::io::Read;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::time::Duration;
use std::time::Instant;

use crate::common::*;
use crate::helpers::*;

/// The no-input guarantee, end to end: the child's stdin is the pty slave and the daemon
/// never takes the master writer (taking-and-dropping one would inject
/// `\n` + EOT — portable-pty's `UnixMasterWriter::drop`). A
/// `--read-stdin` child must BLOCK, never EOF: instant EOF would mean a
/// wiring regression (a null stdin) or a stray writer drop (a synthetic
/// EOT).
#[test]
fn a_child_reading_stdin_blocks_with_no_writer_ever_taken() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-stdin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config_path = dir.join("necroproc.yaml");
    std::fs::write(
        &config_path,
        format!(
            "server:\n  socket: {}\n\nprocesses:\n  - name: haunt\n    cmd: {}\n    args: [--read-stdin]\n    cwd: {}\n",
            socket.display(),
            env!("CARGO_BIN_EXE_poltergeist"),
            dir.display()
        ),
    )
    .expect("write the temp config");

    let mut command = spawn_daemon(&config_path, &[]);
    let _daemon = Daemon::spawn(&mut command);

    assert!(
        wait_for_socket(&socket),
        "the daemon never bound its socket"
    );
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["haunt"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    wait_for_process(&socket, "haunt", |haunt| haunt["state"] == "alive");

    // A completed stdin read prints `stdin: …` and exits — the process
    // must show neither: no completion marker, still alive.
    std::thread::sleep(Duration::from_millis(1500));
    let snapshot = processes(&socket);
    assert_eq!(
        summary(&snapshot, "haunt")["state"],
        "alive",
        "the stdin reader finished early: {snapshot}"
    );
    let (_, dump) = get(&socket, "/processes/haunt/output");
    assert!(
        !dump.contains("stdin:"),
        "poltergeist completed its stdin read: {dump}"
    );
}

/// THE GEOMETRY LADDER, first half — the flags are the ladder's default
/// rung. Boot A: a bare config (no rows/cols) plus the launcher's flags
/// serves 17×100. Boot B: a config pinning `rows: 24` beats the flag ON
/// THAT FIELD ONLY — the columns still fall through to the flag's 100.
/// `env < YAML < --default-parser-* < 24×80`, per field.
#[test]
fn the_launchers_flags_fill_the_unconfigured_ladder() {
    let dir = std::env::temp_dir().join(format!("necroproc-parser-flags-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");

    // Boot A: nothing configured — the flags speak.
    let socket_a = dir.join("daemon-a.sock");
    let bare = dir.join("bare.yaml");
    std::fs::write(
        &bare,
        format!(
            "server:\n  socket: {}\n  scrollback: 1000\n\nprocesses: []\n",
            socket_a.display()
        ),
    )
    .expect("write the bare config");
    let mut command_a = spawn_daemon(&bare, &[]);
    command_a.args(["--default-parser-row", "17", "--default-parser-col", "100"]);
    let daemon_a = Daemon::spawn(&mut command_a);
    assert!(wait_for_socket(&socket_a), "the flagged daemon boots");

    let (_, body) = get(&socket_a, "/screen");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse the geometry");
    assert_eq!(geometry.rows, 17, "the launcher's row default");
    assert_eq!(geometry.cols, 100, "the launcher's col default");
    drop(daemon_a);

    // Boot B: `rows: 24` in the YAML outranks the flag on its own
    // field; the unclaimed columns still take the flag's 100.
    let socket_b = dir.join("daemon-b.sock");
    let half = dir.join("half.yaml");
    std::fs::write(
        &half,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  scrollback: 1000\n\nprocesses: []\n",
            socket_b.display()
        ),
    )
    .expect("write the half-pinned config");
    let mut command_b = spawn_daemon(&half, &[]);
    command_b.args(["--default-parser-row", "17", "--default-parser-col", "100"]);
    let daemon_b = Daemon::spawn(&mut command_b);
    assert!(wait_for_socket(&socket_b), "the second daemon boots");

    let (_, body) = get(&socket_b, "/screen");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse the geometry");
    assert_eq!(geometry.rows, 24, "the config's rows outrank the flag");
    assert_eq!(geometry.cols, 100, "unclaimed cols still take the flag");
    drop(daemon_b);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE GEOMETRY LADDER'S SECOND HALF — the auto-exec'er chain: the
/// client verb (`status`, auto-summoning on first use) runs under a
/// REAL 30×100 pty with no daemon up. The summoner scans ITS OWN
/// terminal, subtracts the window's 3-row chrome (borders +
/// footer — the fixed pane retired), and execs the daemon with the
/// flags; the daemon — whose fds are all redirected to the log — never
/// probes a thing, and serves 27×100.
#[test]
fn the_auto_execer_scans_its_terminal_into_the_flags() {
    let dir = std::env::temp_dir().join(format!("necroproc-autoexec-scan-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the bare config");

    let PtyRun {
        mut child,
        master,
        reader_thread,
        ..
    } = spawn_cli_pty(
        &dir,
        &[
            "status",
            "--config",
            config.to_str().expect("utf-8 config path"),
        ],
        30,
        100,
    );
    assert!(wait_for_socket(&socket), "the verb summons the daemon");

    let (_, body) = get(&socket, "/screen");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse the geometry");
    assert_eq!(
        geometry.rows, 25,
        "30 client rows minus the 5-row window chrome (strip, rules, summary, footer)"
    );
    assert_eq!(geometry.cols, 100, "the client's width, as-is");

    // The summoned daemon is its own group leader (summon uses
    // process_group(0)) and its pid file lives under ITS home — the
    // test dir, not this process's real home.
    let pid_path = dir.join(".necroproc").join("daemon.pid");
    let pid: u32 = std::fs::read_to_string(&pid_path)
        .expect("the summoned daemon published its pid")
        .trim()
        .parse()
        .expect("the pid file holds a pid");
    necroproc::util::signal::signal_group(pid, libc::SIGINT);
    let deadline = Instant::now() + Duration::from_secs(10);
    while socket.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!socket.exists(), "the summoned daemon exited cleanly");

    child.wait().expect("reap the verb");
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The simplification guard: the daemon NO LONGER probes terminals.
/// Under a real 30×100 pty with no flags and no config, it serves the
/// hard 24×80 — a geometry rising from its own fds would mean the fd
/// jiggle crept back in; the scan is the auto-exec'er's job alone.
#[test]
fn a_bare_daemon_ignores_its_own_terminal() {
    let dir = std::env::temp_dir().join(format!("necroproc-bare-tty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  scrollback: 1000\n\nprocesses: []\n",
            socket.display()
        ),
    )
    .expect("write the bare config");

    let PtyRun {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_cli_pty(
        &dir,
        &[
            "daemon",
            "--config",
            config.to_str().expect("utf-8 config path"),
        ],
        30,
        100,
    );
    assert!(
        wait_for_socket(&socket),
        "the bare daemon boots under the pty"
    );
    // The boot line states the FINAL resolved size — here the hard
    // floor, since no flag and no config spoke.
    wait_pty(&captured, 30, 100, &["24×80"]);

    let (_, body) = get(&socket, "/screen");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse the geometry");
    assert_eq!(geometry.rows, 24, "the hard floor, NOT the pty's 30");
    assert_eq!(geometry.cols, 80, "the hard floor, NOT the pty's 100");

    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.contains("200"), "the daemon shuts down: {status}");
    child.wait().expect("reap the daemon");
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(master);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The per-process seat, end to end: TWO raw claimants hold TWO
/// processes' seats at once (the map grants one holder PER process),
/// each echo gates on its own token+process (one grant never
/// authorizes another's resize), a resize on one process leaves the
/// other's stored truth byte-identical, mixed geometries stand
/// simultaneously (each child's SIGWINCH receipt names its own size), a
/// NEW summon inherits ITS OWN stored geometry (never the other
/// process's), and a release frees ONLY the named process's seat — the
/// other holder keeps holding.
#[test]
fn the_resize_seat_drives_the_children_and_a_new_summon_inherits() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-rseat-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_config(&dir, &socket);
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n  - name: monk\n    cmd: {poltergeist}\n    args: [--stdout-text, monk-rune, --stdout-every, 200]\n  - name: hermit\n    cmd: {poltergeist}\n    args: [--stdout-text, hermit-verse, --stdout-every, 200, --winsize-at-boot]\n",
            socket.display()
        ),
    )
    .expect("write the config");
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // THE CLAIMS: two claimants, two processes, TWO seats — the map
    // grants one holder PER process, and the grants echo their claims.
    let (holder_monk, monk_head, monk_frame) =
        open_sse_and_read_frame(&socket, "/sse/resize-seat?process=monk");
    assert!(
        monk_head.contains("200"),
        "monk's claim opens as an SSE stream: {monk_head}"
    );
    let grant: Value = serde_json::from_str(sse_data(&monk_frame)).expect("the grant parses");
    let monk_token = grant["token"].as_str().expect("monk's token").to_owned();
    assert_eq!(grant["process"].as_str(), Some("monk"));
    let (holder_hermit, hermit_head, hermit_frame) =
        open_sse_and_read_frame(&socket, "/sse/resize-seat?process=hermit");
    assert!(
        hermit_head.contains("200"),
        "hermit's claim wins BESIDE monk's — the seats coexist: {hermit_head}"
    );
    let grant: Value = serde_json::from_str(sse_data(&hermit_frame)).expect("the grant parses");
    let hermit_token = grant["token"].as_str().expect("hermit's token").to_owned();
    assert_eq!(grant["process"].as_str(), Some("hermit"));

    // A simultaneous second claimant for a HELD process is refused at
    // once, and the refusal names the held process.
    let (status, body) = get(&socket, "/sse/resize-seat?process=monk");
    assert!(status.contains("409"), "a held seat refuses: {status}");
    assert!(
        body.contains("the resize seat for monk is held"),
        "the refusal names the held process: {body}"
    );
    let (status, _) = get(&socket, "/sse/resize-seat?process=hermit");
    assert!(
        status.contains("409"),
        "hermit's seat is held too: {status}"
    );

    // A claim naming an unknown process is the frozen 404 grammar.
    let (status, body) = get(&socket, "/sse/resize-seat?process=ghost");
    assert!(
        status.contains("404"),
        "an unknown process refuses: {status}"
    );
    assert!(
        body.contains("no such process: ghost"),
        "the refusal is the unknown-name grammar: {body}"
    );

    // The echo gates on token AND process: a forged token refuses, and
    // MONK's grant does not authorize HERMIT's resize.
    let (status, body) = post_json(
        &socket,
        "/resize",
        r#"{"process":"monk","rows":30,"cols":100,"token":"a-forged-token"}"#,
    );
    assert!(status.contains("409"), "a forged token refuses: {status}");
    assert!(
        body.contains("does not match"),
        "the refusal names the gate: {body}"
    );
    let (status, body) = post_json(
        &socket,
        "/resize",
        &format!(
            r#"{{"process":"hermit","rows":30,"cols":100,"token":{}}}"#,
            serde_json::to_string(&monk_token).unwrap()
        ),
    );
    assert!(
        status.contains("409"),
        "a cross-process echo refuses — one grant is no other's key: {status} {body}"
    );
    assert!(
        body.contains("does not match"),
        "the refusal names the gate: {body}"
    );

    // The shape and the catalog gate behind the token: with the RIGHT
    // token, a resize whose shape lacks the process refuses, and a
    // resize naming an unknown process is the frozen 404. Neither moves
    // the world.
    let (status, body) = post_json(
        &socket,
        "/resize",
        &format!(
            r#"{{"rows":30,"cols":100,"token":{}}}"#,
            serde_json::to_string(&monk_token).unwrap()
        ),
    );
    assert!(
        !status.contains("200") && !status.contains("409"),
        "a process-less resize refuses: {status} {body}"
    );
    let (status, body) = post_json(
        &socket,
        "/resize",
        &format!(
            r#"{{"process":"ghost","rows":30,"cols":100,"token":{}}}"#,
            serde_json::to_string(&monk_token).unwrap()
        ),
    );
    assert!(
        status.contains("404"),
        "an unknown process refuses: {status}"
    );
    assert!(
        body.contains("no such process: ghost"),
        "the refusal is the unknown-name grammar: {body}"
    );

    // THE HOLDERS SPEAK: monk pins and summons (the walk takes a
    // moment), then monk's holder resizes. The resize waits out the
    // child's signal registration — an unhandled SIGWINCH defaults to
    // IGNORE, so a receipt fired in poltergeist's first microseconds
    // would be lost (a lost receipt, not a lost resize: the TIOCSWINSZ
    // already landed). A streamed rune proves the child is up; a breath
    // more and the handler is certain.
    let pinned = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(pinned.status.success(), "monk pins");
    wait_for_process(&socket, "monk", |row| row["state"] == "alive");
    wait_for_dump(&socket, "monk", "monk-rune");
    std::thread::sleep(Duration::from_millis(500));

    // MONK'S holder speaks for MONK: 30×100, the receipt naming monk.
    let (status, body) = post_json(
        &socket,
        "/resize",
        &format!(
            r#"{{"process":"monk","rows":30,"cols":100,"token":{}}}"#,
            serde_json::to_string(&monk_token).unwrap()
        ),
    );
    assert!(
        status.contains("200"),
        "monk's holder's resize lands: {status} {body}"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&body).expect("parse")["resized"],
        serde_json::json!(["monk"]),
        "the receipt narrows to the named process: {body}"
    );

    // The applied truth lands per process: monk's PTY grew (its
    // SIGWINCH receipt names the new size), hermit's stored truth did
    // NOT move — mixed geometries are representable.
    let dump = wait_for_dump(&socket, "monk", "winsize 30x100");
    assert!(
        dump.contains("resized to 30×100"),
        "the boundary rides monk's screen: {dump}"
    );
    let (_, body) = get(&socket, "/screen?process=monk");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse");
    assert_eq!(geometry.rows, 30, "monk's stored truth moved");
    assert_eq!(geometry.cols, 100);
    let (_, body) = get(&socket, "/screen?process=hermit");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse");
    assert_eq!(
        geometry.rows, 24,
        "hermit's stored truth is untouched by monk's resize"
    );
    assert_eq!(geometry.cols, 80);

    // THE INHERITANCE IS PER-PROCESS: hermit rises into ITS OWN stored
    // geometry (the boot seed), never monk's holder's truth.
    let pinned = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "hermit"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(pinned.status.success(), "hermit pins");
    wait_for_process(&socket, "hermit", |row| row["state"] == "alive");
    wait_for_dump(&socket, "hermit", "hermit-verse");
    std::thread::sleep(Duration::from_millis(500));
    let dump = wait_for_dump(&socket, "hermit", "winsize 24x80");
    assert!(
        dump.contains("winsize 24x80"),
        "hermit was BORN at its own stored geometry: {dump}"
    );

    // HERMIT's holder speaks for HERMIT: 34×120 — and the world now
    // stands at MIXED geometries, each child's receipt naming its own
    // size.
    let (status, body) = post_json(
        &socket,
        "/resize",
        &format!(
            r#"{{"process":"hermit","rows":34,"cols":120,"token":{}}}"#,
            serde_json::to_string(&hermit_token).unwrap()
        ),
    );
    assert!(
        status.contains("200"),
        "hermit's holder's resize lands: {status} {body}"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&body).expect("parse")["resized"],
        serde_json::json!(["hermit"]),
        "the receipt names hermit alone: {body}"
    );
    let dump = wait_for_dump(&socket, "hermit", "winsize 34x120");
    assert!(
        dump.contains("resized to 34×120"),
        "the boundary rides hermit's screen: {dump}"
    );
    let (_, body) = get(&socket, "/screen?process=monk");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse");
    assert_eq!(
        (geometry.rows, geometry.cols),
        (30, 100),
        "monk stands at 30×100"
    );
    let (_, body) = get(&socket, "/screen?process=hermit");
    let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse");
    assert_eq!(
        (geometry.rows, geometry.cols),
        (34, 120),
        "hermit stands at 34×120 — mixed geometries, simultaneously"
    );

    // THE SILENT NO-OP: monk's holder re-speaks monk's OWN stored
    // geometry — the receipt answers an empty list and no new boundary
    // line appears (the write landed at the stored size; nothing
    // fired).
    let before = wait_for_dump(&socket, "monk", "monk-rune");
    let monk_boundaries = before.matches("resized to 30×100").count();
    let (status, body) = post_json(
        &socket,
        "/resize",
        &format!(
            r#"{{"process":"monk","rows":30,"cols":100,"token":{}}}"#,
            serde_json::to_string(&monk_token).unwrap()
        ),
    );
    assert!(
        status.contains("200"),
        "the unchanged write lands: {status}"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&body).expect("parse")["resized"],
        serde_json::json!([]),
        "the unchanged write answers an empty receipt: {body}"
    );
    let after = wait_for_dump(&socket, "monk", "monk-rune");
    assert_eq!(
        after.matches("resized to 30×100").count(),
        monk_boundaries,
        "the unchanged write fired nothing — no redundant epoch line"
    );

    // THE RELEASE IS SCOPED: monk's holder's stream drops (the
    // crash-shaped hard drop) and `resize_seat_freed` lands on the
    // lifecycle hub NAMING monk — while hermit's holder KEEPS holding
    // (hermit's seat still refuses).
    let mut events_stream = UnixStream::connect(&socket).expect("connect for events");
    events_stream
        .write_all(b"GET /sse/events HTTP/1.1\r\nHost: necroproc\r\n\r\n")
        .expect("write the events request");
    events_stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        events_stream
            .read_exact(&mut byte)
            .expect("events head byte");
        head.push(byte[0]);
        if head.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    assert!(
        String::from_utf8_lossy(&head).contains("200"),
        "the events stream opens"
    );
    // The liveness probe: unpin monk (its death is fine now; the
    // Unpinned receipt is the proof the pipe carries).
    let unpinned = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["unpin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the unpin verb");
    assert!(unpinned.status.success(), "monk unpins");
    let mut events_text = String::new();
    loop {
        events_text.push_str(&read_one_sse_frame(&mut events_stream));
        if events_text.contains("unpinned") {
            break;
        }
    }
    drop(holder_monk);
    // The freed must arrive on the open pipe — and it NAMES the dead
    // lease's process.
    let freed = loop {
        let frame = read_one_sse_frame(&mut events_stream);
        if frame.contains("resize_seat_freed") {
            break frame;
        }
        events_text.push_str(&frame);
    };
    assert!(
        freed.contains("monk"),
        "the freed event names whose lease died: {freed}"
    );

    // HERMIT's seat stands: hermit's holder still holds.
    let (status, _) = get(&socket, "/sse/resize-seat?process=hermit");
    assert!(
        status.contains("409"),
        "monk's release never moved hermit's seat: {status}"
    );

    // The seat is loose for MONK: the next claim wins instantly — and
    // the takeover reconciliation fires nothing (the raw claimant
    // speaks no takeover; the stored truth stands).
    let (holder2, _, frame2) = open_sse_and_read_frame(&socket, "/sse/resize-seat?process=monk");
    assert!(
        frame2.contains("granted"),
        "the freed seat re-grants: {frame2}"
    );
    drop(holder2);
    drop(holder_hermit);

    let (status, _) = post_json(&socket, "/shutdown", "");
    assert!(status.contains("200"), "the daemon shuts down: {status}");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !daemon.exited() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(daemon.exited(), "the daemon reaped");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The CLI viewport: `tail` claims the seat when alone and speaks
/// its OWN geometry — with ZERO chrome rows (raw passthrough: the
/// child's screen IS the window, so 30 tail rows summon a 30-row
/// child, not the TUI's 25) — a SIGWINCH on tail's window re-speaks
/// the truth while following, and a second tail's claim lands nowhere
/// (the seat is taken; the world stands).
#[test]
fn tail_claims_the_seat_and_its_window_drives_the_children() {
    let dir = std::env::temp_dir().join(format!("necroproc-e2e-tailseat-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = write_config(&dir, &socket);
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback: 1000\n\n\
             processes:\n  - name: monk\n    cmd: {poltergeist}\n    args: [--stdout-text, monk-rune, --stdout-every, 200, --winsize-at-boot]\n",
            socket.display()
        ),
    )
    .expect("write the config");
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    // The child rises at the daemon's floor: born 24×80.
    let pinned = std::process::Command::new(env!("CARGO_BIN_EXE_necroproc"))
        .args(["pin", "monk"])
        .current_dir(&dir)
        .env_clear()
        .env("HOME", &dir)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run the pin verb");
    assert!(pinned.status.success(), "monk pins");
    wait_for_process(&socket, "monk", |row| row["state"] == "alive");
    wait_for_dump(&socket, "monk", "winsize 24x80");

    // tail follows on a 30×100 window: the grant posts the viewport's
    // truth VERBATIM (no chrome subtracted) and the child follows.
    let mut tail = spawn_cli_pty(&dir, &["tail", "monk"], 30, 100);
    let geometry = wait_for_screen(&socket, "monk", 30, 100);
    assert_eq!(geometry.rows, 30, "tail's window is monk's truth, verbatim");
    assert_eq!(geometry.cols, 100);
    let dump = wait_for_dump(&socket, "monk", "winsize 30x100");
    assert!(
        dump.contains("resized to 30×100"),
        "the resize speaks its boundary (the separator grammar, boot-line order): {dump}"
    );

    // A SIGWINCH on tail's window re-speaks while following.
    tail.master
        .resize(PtySize {
            rows: 34,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("resize tail's window");
    wait_for_dump(&socket, "monk", "winsize 34x120");
    let dump = wait_for_dump(&socket, "monk", "resized to 34×120");
    assert!(
        dump.contains("winsize 34x120"),
        "the SIGWINCH receipt still rides beside the boundary: {dump}"
    );
    wait_for_screen(&socket, "monk", 34, 120);
    drop(dump);

    // A second tail arrives at a held seat: refused silently — its
    // 26×60 viewport changes nothing.
    let tail2 = spawn_cli_pty(&dir, &["tail", "monk"], 26, 60);
    std::thread::sleep(Duration::from_millis(700));
    let geometry = wait_for_screen(&socket, "monk", 34, 120);
    assert_eq!(
        geometry.rows, 34,
        "the seatless tail's window lands nowhere"
    );
    assert_eq!(geometry.cols, 120);

    // tail1 exits: the seat frees — tail2's takeover speaks ITS window
    // (26×60, verbatim) with no resize at all — MONK's stored geometry
    // moves to the survivor's truth.
    tail.child.kill().expect("kill the first tail");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let (_, body) = get(&socket, "/screen?process=monk");
        let geometry: ScreenGeometry = serde_json::from_str(&body).expect("parse the geometry");
        if geometry.rows == 26 && geometry.cols == 60 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the survivor's takeover never spoke: {geometry:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(tail2);
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
