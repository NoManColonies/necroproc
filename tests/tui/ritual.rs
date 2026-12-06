//! The connect ritual on glass: the shared story naming the socket,
//! the summon from nothing, the failed ritual on the ordinary
//! terminal, the broken catalog's refusal.

use std::io::Write as _;
use std::time::Duration;
use std::time::Instant;

use crate::helpers::*;

/// The window connects through the SHARED story and says so.
/// A daemon on a custom socket (the dir's config names it), the TUI
/// spawned bare — discovery answers `./necroproc.yaml`, the first probe
/// succeeds (no summon, no retry), and the pane carries the proof: the
/// answers line names the socket the connection came up on. The temp
/// path is longer than the pane, so the line WRAPS — and the path's
/// tail riding its own wrapped row is the wrapping's proof: the
/// needle is the tail FRAGMENT `.sock`:
/// the exact chunk boundary shifts with the temp path's pid digits, but
/// the last row always carries the socket name's ending.
#[test]
fn the_window_connects_through_the_shared_story_and_names_the_socket() {
    let dir = temp_dir("connect");
    let (_daemon, _config) = raise_daemon(&dir);
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // The first frame: the dashboard (the no-flag landing) and its
    // footer — the connect story's proof of paint.
    wait_until(&captured, &["[1] dashboard", "q quit"]);

    // The answers line is diary — `L` opens the glass it rides in.
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_modal(&mut writer, &captured);
    wait_until(&captured, &["the daemon answers ", ".sock"]);

    writer.write_all(b"L").expect("type L to close the diary");
    std::thread::sleep(Duration::from_millis(100));
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The rpc story, reused whole: no daemon anywhere — the
/// window's first probe finds nothing, the ritual raises the daemon by
/// re-execing this very binary detached, and the retries wait out its
/// boot. The daemon boots from the config fallback answer — this dir seeds
/// the XDG config (minimal, no server section: the socket lands on the
/// home-anchored default, where discovery looks too; the boot
/// treats a missing file everywhere as a failed boot, so a seed is what
/// "raising from nothing" means). Its scrubbed HOME puts socket + pid
/// under the temp dir. The pane's answers line is the proof the
/// connection came up; bind → pid → serve means the pid file already
/// stands when it renders. The window quits; the SUMMONED daemon
/// outlives it by design — the harness plays operator, lays it to rest
/// via its pid (the published handle), and the graceful exit unlinks both
/// artifacts.
#[test]
fn the_window_summons_the_daemon_when_none_answers() {
    let dir = temp_dir("summon");
    let xdg = dir.join(".config/necroproc");
    std::fs::create_dir_all(&xdg).expect("create the xdg config dir");
    std::fs::write(xdg.join("necroproc.yaml"), "processes: []\n")
        .expect("seed the fallback config");
    let runtime_dir = dir.join(".necroproc");
    let socket = runtime_dir.join("daemon.sock");
    let pid_path = runtime_dir.join("daemon.pid");
    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    // The first frame: the dashboard's strip and footer — the
    // summoned daemon's window proof of paint.
    wait_until(&captured, &["[1] dashboard", "q quit"]);

    // The answers line rides the diary; the artifacts land on disk
    // before the glass could name the socket.
    let mut writer = master.take_writer().expect("take the pty writer");
    open_log_modal(&mut writer, &captured);
    wait_until(&captured, &["the daemon answers "]);
    assert!(
        pid_path.exists(),
        "the summoned daemon published its pid before the pane could name the socket"
    );
    assert!(
        socket.exists(),
        "the summoned daemon bound the default socket"
    );

    writer.write_all(b"L").expect("type L to close the diary");
    std::thread::sleep(Duration::from_millis(100));
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // Graceful rest via the operator's handle. The daemon is its own
    // group leader (summon uses process_group(0)), so the SIGINT lands
    // like a user's ctrl-c; the corpse-pid liveness polls lie (the child
    // is unwaited), so the UNLINKED artifacts are the exit's proof.
    let pid: u32 = std::fs::read_to_string(&pid_path)
        .expect("the pid file still stands")
        .trim()
        .parse()
        .expect("the pid file holds a pid");
    necroproc::util::signal::signal_group(pid, libc::SIGINT);
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && pid_path.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!pid_path.exists(), "the pid file was unlinked on exit");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && socket.exists() {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!socket.exists(), "the socket was unlinked on exit");
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The attach rule, now the splash's: the alternate screen rises
/// FIRST (the splash is the first paint), the connect runs underneath
/// it, and a ritual that cannot answer yields the splash at once —
/// the shell restored, `main`'s styled error line on the ordinary
/// terminal, a failure exit code. An explicit `--config` at garbage
/// is the cheapest way to stop discovery (an unparsable config
/// fails the surface — no daemon the client could find is really
/// listening on garbage, so summoning would be a lie).
#[test]
fn a_failed_ritual_fails_on_the_ordinary_terminal() {
    let dir = temp_dir("bad-config");
    let config = dir.join("necroproc.yaml");
    std::fs::write(&config, "\tserver: [unclosed").expect("write the garbage");
    let config_arg = config.to_str().expect("utf-8 temp dir");
    let Window {
        mut child,
        captured,
        master: _master,
        reader_thread,
    } = spawn_tui(&dir, &["--config", config_arg], &[]);

    wait_for_failure(&mut child);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // The prose rode the same pty (stderr is the child's
    // terminal — a canvas, so the styled line keeps its codes and the
    // vt100 decode reads the words back). Decode FIRST — the raw-capture
    // guard below must never be held across `screen_text` (the capture
    // mutex is not reentrant; the q-path test documents the law).
    let decoded = screen_text(&captured);
    assert!(
        decoded.contains("could not parse config"),
        "the discovery failure renders on the ordinary terminal: {decoded:?}"
    );
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let raw = String::from_utf8_lossy(&guard);
    // THE YIELD: the splash rose (the first paint, even on a doomed
    // run), then the shell came home — the alternate screen LEFT —
    // and only then did the verdict print. The order is the law: the
    // splash never masks the failure, the error never hides behind
    // the glass.
    let banner = raw
        .find(BANNER_ROW)
        .expect("the splash rose before the connect ran");
    let enter = raw
        .find("\u{1b}[?1049h")
        .expect("the alternate screen opened for the splash");
    let leave = raw
        .find("\u{1b}[?1049l")
        .expect("the shell was restored before the error");
    let verdict = raw
        .find("could not parse config")
        .expect("the verdict printed");
    assert!(
        enter < banner,
        "the splash painted inside the alternate screen"
    );
    assert!(
        leave > enter && leave < verdict,
        "the restore sits between the splash and the verdict: {raw:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// The pre-flight's face in the window: a catalog fault the discovery
/// peek cannot see (duplicate names — they parse, the socket field is
/// clean) stops the ritual at the summon, BEFORE the exec. The verdict
/// rides the ordinary terminal verbatim (`main`'s styled error line),
/// the window never opens, and nothing was exec'd — no daemon log, no
/// socket, no pid file.
#[test]
fn a_broken_catalog_refuses_the_window_on_the_ordinary_terminal() {
    let dir = temp_dir("guard-tui");
    let config_dir = dir.join(".config").join("necroproc");
    std::fs::create_dir_all(&config_dir).expect("create the xdg config dir");
    std::fs::write(
        config_dir.join("necroproc.yaml"),
        "processes:\n  - name: twice\n    cmd: /bin/true\n  - name: twice\n    cmd: /bin/true\n",
    )
    .expect("write the broken catalog");
    let Window {
        mut child,
        captured,
        master: _master,
        reader_thread,
    } = spawn_tui(&dir, &[], &[]);

    wait_for_failure(&mut child);
    reader_thread
        .join()
        .expect("the reader thread survives the run");

    // The verdict on the ordinary terminal — the same words the CLI's
    // error line carries.
    let decoded = screen_text(&captured);
    assert!(
        decoded.contains("declared more than once"),
        "the verdict renders on the ordinary terminal: {decoded:?}"
    );
    let guard = captured
        .lock()
        .expect("the capture lock cannot be poisoned");
    let raw = String::from_utf8_lossy(&guard);
    // THE YIELD (the attach rule's new face): the splash rose, the
    // shell was restored, and the verdict printed after the restore —
    // never behind the glass.
    let leave = raw
        .find("\u{1b}[?1049l")
        .expect("the shell was restored before the error");
    let verdict = raw
        .find("declared more than once")
        .expect("the verdict printed");
    assert!(leave < verdict, "the restore precedes the verdict: {raw:?}");
    let runtime = dir.join(".necroproc");
    assert!(
        !runtime.join("daemon.log").exists() && !runtime.join("daemon.pid").exists(),
        "nothing was exec'd — the pre-flight stopped the summon"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
