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

/// THE LIFECYCLE WALK: the book-end hooks across one process's whole
/// arc — the gate speaks on the pin's birth, stays silent on a manual
/// restart, re-speaks exactly when an apply CHANGES the array, stays
/// silent when an apply moves only the exec fields, the sweep rides
/// the unpin's banish, and the re-pin's re-summon — a birth again —
/// speaks the gate once more. THE COUNT IS THE PROOF: the raw
/// append-only capture counts every streamed word (the rendered
/// screen scrolls; the capture never lies), and every needle is
/// runtime-assembled in the fixture so only streams can match.
#[test]
fn the_bookends_speak_the_whole_lifecycle_arcs() {
    let dir = temp_dir("bookend-hooks");
    let socket = dir.join("daemon.sock");
    let config = write_config(&dir, &socket);
    extend_with_bookend(&config, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots");

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui(&dir, &["--process", "bookend"], &[]);
    wait_until(&captured, &["bookend · idle", "q quit"]);

    // The counters: plain-word occurrences on the DAEMON's own stored
    // screen (the dump — the append-honest surface the E2Es count on;
    // the TUI's rendered OUTPUT bytes split runs with cursor moves,
    // and the rendered GLASS scrolls). Every needle is runtime-
    // assembled in the fixture: the separators echo the quoted argv,
    // so the plain words are streams' alone.
    let dump = |name: &str| {
        let (_, body) = get(&socket, &format!("/processes/{name}/output?history=true"));
        body
    };
    let count = |needle: &str| dump("bookend").matches(needle).count();
    let wait_count = |needle: &str, want: usize| {
        let start = std::time::Instant::now();
        loop {
            let have = count(needle);
            if have >= want {
                return;
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(8),
                "`{needle}` never reached {want} (at {have}) — dump: {}",
                dump("bookend")
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };

    // 1. THE PIN BIRTH: the gate speaks its frame, then its settle;
    // the body rises behind it.
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["bookend"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "the pin fires: {head}");
    wait_count("born-one", 1);
    wait_count("body-one", 1);
    assert_eq!(
        count("before-init #"),
        2,
        "one liturgy pair — separator and settle — at the birth"
    );

    // 2. THE MANUAL RESTART: the body re-runs, the gate stays SILENT.
    let (restart, head, _) = open_progress(&socket, "/processes/bookend/restart", "{}");
    assert!(head.contains("200"), "the restart fires: {head}");
    drop(restart);
    wait_count("body-one", 2);
    assert_eq!(
        count("before-init #"),
        2,
        "a restart never re-speaks the init"
    );

    // 3. THE CHANGED APPLY: the liturgy AND the exec move — the
    // in-place restart re-speaks the init, the new frame beside the
    // old one's.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited
        .replace("born-o''ne", "born-t''wo")
        .replace("body-o''ne", "body-t''wo");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_footer(&captured, "config change pending");
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply lands: {status}");
    wait_count("born-two", 1);
    wait_count("body-two", 1);
    assert_eq!(
        count("before-init #"),
        4,
        "the changed array spoke its second pair"
    );
    assert_eq!(
        count("born-one"),
        1,
        "the birth's own speech stands, undoubled"
    );

    // 4. THE UNCHANGED APPLY: only the exec moves, the array stands —
    // the restart fires (the new verse proves it) and the gate is
    // silent.
    let edited = std::fs::read_to_string(&config).expect("read the config");
    let edited = edited.replace("body-t''wo", "body-th''ree");
    std::fs::write(&config, edited).expect("rewrite the config");
    wait_footer(&captured, "config change pending");
    let (status, _) = post_json(&socket, "/config/apply", "");
    assert!(status.contains("200"), "the apply lands: {status}");
    wait_count("body-three", 1);
    assert_eq!(
        count("before-init #"),
        4,
        "the unchanged array re-rises silent"
    );
    assert_eq!(
        count("born-two"),
        1,
        "no re-speak — the init spoke once, at the changed apply"
    );

    // 5. THE UNPIN: the banish rides the sweep — the ended attempt's
    // cleanup frame lands after the death.
    let (head, _) = post_json(&socket, "/unpin", r#"{"names":["bookend"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "the unpin fires: {head}");
    wait_count("swept-clean", 1);
    wait_count("post-cleanup #", 2);

    // 6. THE RE-PIN: the re-summon is a BIRTH — the gate speaks the
    // view's (changed) init again, and no second sweep rides.
    let (head, _) = post_json(&socket, "/pin", r#"{"names":["bookend"]}"#);
    assert!(head.starts_with("HTTP/1.1 200"), "the re-pin fires: {head}");
    wait_count("born-two", 2);
    wait_count("body-three", 2);
    assert_eq!(
        count("before-init #"),
        6,
        "the re-summon spoke its third pair"
    );
    assert_eq!(
        count("swept-clean"),
        1,
        "the sweep rode the banish only — a re-summon never sweeps"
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
