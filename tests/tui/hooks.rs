//! The screen voice's live stream on glass: a pre-spawn hook speaks
//! WHILE its walk still runs — the line rides `output_tx` per line,
//! the SSE feed carries it to the pane mid-hook, and the prefix it
//! spoke stands after its timeout crashes the raise.

use std::io::Write as _;

use crate::common::*;
use crate::helpers::*;

/// THE PTY WALK: a hook that heralds, then hangs past its timeout.
/// The heralded line is caught on the glass BEFORE the timeout banner
/// can exist — speech during the hook, not after it — then the banner
/// lands, the raise crashes `pre_spawn_failed`, and the spoken prefix
/// STANDS on the glass (the capture-then-dump world dropped it with
/// the `TimedOut` arm). The needle is runtime-assembled in the
/// fixture: the separator echoes `hooked-li''ve`, so only the STREAM
/// can match.
#[test]
fn the_hook_speaks_while_its_walk_still_runs_and_the_prefix_stands() {
    let dir = temp_dir("live-hooks");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_herald(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "herald"], &[]);
    wait_until(&captured, &["herald · idle", "q quit"]);

    // The pin, by HTTP: the raise begins its liturgy. The glass is
    // live BEFORE the walk starts — the stream's catch is honest.
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["herald"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "the pin fires: {head}");

    // THE LIVE SPEECH: the heralded line arrives while the walk still
    // runs. THE ORDER IS THE PROOF — the raw capture is append-only,
    // so the line's bytes preceding the banner's bytes (or the banner
    // not having landed yet at all) is the speech-happened-during-
    // the-walk fact itself; a rendered-screen absence here would race
    // the render, not the stream.
    wait_until(&captured, &["hooked-live"]);
    let raw = captured.lock().expect("the capture lock").clone();
    let spoken = raw
        .windows(b"hooked-live".len())
        .position(|w| w == b"hooked-live")
        .expect("wait_until caught the spoken line");
    if let Some(at) = raw
        .windows(b"pre-spawn #1 failed".len())
        .position(|w| w == b"pre-spawn #1 failed")
    {
        assert!(
            spoken < at,
            "the stream spoke before the timeout banner — never after"
        );
    }

    // The timeout lands: the banner names it between the separators.
    wait_until(&captured, &["pre-spawn #1 failed (timeout after 1s)"]);
    wait_process(&socket, "herald", |row| {
        row["state"]["crashed"] == "pre_spawn_failed"
    });

    // THE PREFIX STANDS: what the hook said before its death stays on
    // the glass beside the verdict.
    let after = screen_text(&captured);
    assert!(
        after.contains("hooked-live"),
        "the spoken prefix stands after the timeout: {after:?}"
    );

    let mut writer = master.take_writer().expect("take the pty writer");
    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
