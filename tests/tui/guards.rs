//! THE GUARDS' TEETH: the two drop laws the E2E suites lean on,
//! pinned on cheap stand-ins — the dir guard cleaning THROUGH an
//! unwind (a failing assert's litter stops at the assertion) and the
//! window's drop reaping a child the test never got to reap. No
//! daemon, no window verb: a panicking closure and a sleeping child
//! carry the proofs.

use std::io::Read;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use portable_pty::CommandBuilder;
use portable_pty::PtySize;
use portable_pty::native_pty_system;

use crate::common::TempDir;
use crate::helpers::Window;
use crate::helpers::WindowChild;
use crate::helpers::temp_dir;

/// THE DIR GUARD CLEANS THROUGH THE UNWIND: the suite's own fixture
/// arms the guard inside a panicking frame — the guard drops as the
/// unwind tears the frame down, the dir is gone after the panic is
/// caught, canary file and all. The idempotency law rides the tail: a
/// second clean on the gone dir is the guard's `let _ =`, silent.
#[test]
fn the_dir_guard_cleans_through_the_unwind() {
    // The fixture's own naming, outside the guard: the outer frame
    // needs the path to plant the canary and to assert the absence —
    // no guard may hold it here.
    let path = std::env::temp_dir().join(format!(
        "necroproc-e2e-tui-{}-guard-tooth",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).expect("create the tooth's dir");
    std::fs::write(path.join("canary"), b"the tooth").expect("write the canary");

    // The quiet hook: the tooth's panic is the POINT — its print is
    // not. The prior hook returns after the catch.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let dir = temp_dir("guard-tooth");
        assert!(
            dir.join("canary").exists(),
            "the canary rides into the frame"
        );
        panic!("the tooth");
    }));
    std::panic::set_hook(previous);

    assert!(caught.is_err(), "the tooth panicked");
    assert!(!path.exists(), "the guard cleaned through the unwind");

    // The idempotency law's own beat: a manual tail may have removed
    // the dir before the guard fires — forge-and-drop on the gone dir
    // is the swallowed second clean, no error spoken.
    drop(TempDir::forge(path));
}

/// THE WINDOW'S DROP REAPS THE CHILD: a sleep-child in the seat (the
/// pty ritual, no daemon — the sleeper holds the pty open for an
/// hour), the whole `Window` dropped with no test tail behind it —
/// the drop law's SIGINT lands on the session leader, the child
/// exits, the reaping `wait` runs, and the pid goes silent (a
/// signal-zero probe errors — no zombie, no stray spinner) within
/// the grace.
#[test]
fn the_window_drop_reaps_the_child() {
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("open the pty pair");
    let mut command = CommandBuilder::new("/bin/sleep");
    command.arg("3600");
    command.cwd(std::env::temp_dir());
    command.env_clear();
    command.env("PATH", "/usr/bin:/bin");
    let child = pair
        .slave
        .spawn_command(command)
        .expect("spawn the sleeper");
    let pid = child.process_id().expect("the sleeper's pid");
    drop(pair.slave);
    let reader = pair
        .master
        .try_clone_reader()
        .expect("clone the pty reader");
    let captured = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&captured);
    let reader_thread = std::thread::spawn(move || {
        let mut reader = reader;
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => sink
                    .lock()
                    .expect("the capture lock cannot be poisoned")
                    .extend_from_slice(&chunk[..n]),
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                // The pin's reader quits at the drop law's teardown,
                // not panics — the helper's own reader keeps its
                // stricter law; this stand-in only has to end.
                Err(_) => break,
            }
        }
    });
    let window = Window {
        child: WindowChild(child),
        captured,
        master: pair.master,
        reader_thread,
    };
    // The sleeper is alive in the seat: the pid answers a signal-zero
    // probe (and the pid IS the group — a session leader by
    // construction, the portable-pty spawn `setsid`s). The raw probe,
    // not the lib's `signal_group` — that one deliberately swallows
    // the `ESRCH` this pin exists to observe.
    assert_eq!(
        unsafe { libc::kill(pid as libc::pid_t, 0) },
        0,
        "the sleeper holds the seat"
    );

    drop(window);

    // The reaping: the pid stops answering — `ESRCH`, not the live
    // child's zero. Polled, because the grace law gives the SIGINT a
    // beat to land.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut reaped = false;
    while Instant::now() < deadline {
        if unsafe { libc::kill(pid as libc::pid_t, 0) } != 0 {
            reaped = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(reaped, "the drop law reaped the sleeper");
}
