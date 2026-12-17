//! The keychain harness: one private session bus and one unlocked
//! gnome-keyring per test, under a throwaway HOME. The recipe is the
//! probe's, the order law included: the bus first, its address
//! exported, THEN the unlock — the unlock must be the bus's first
//! client, or a locked daemon is D-Bus-activated and the later
//! unlock spawns a rival that never owns the name. The drop law:
//! SIGTERM the bus child and reap it — the keyring daemon follows
//! its bus down (both proven in the throwaway containers, 2026-12).
//! No daemon sweep ever: a `pkill` would reach a sibling test's
//! keyring.

use std::io::BufRead;
use std::io::BufReader;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;

/// The two binaries the recipe names, at the rig image's own seats.
const BUS_DAEMON: &str = "/usr/bin/dbus-daemon";
const KEYRING_DAEMON: &str = "/usr/bin/gnome-keyring-daemon";

/// One test's private keychain world: its temp HOME, its session bus
/// (a child), its unlocked login collection. READY only when this
/// returns; the drop tears the bus down and the keyring follows.
pub(crate) struct Keyring {
    bus: std::process::Child,
    pub(crate) home: PathBuf,
    pub(crate) address: String,
}

/// Raise the pair: a temp home, the session bus at a socket inside
/// it, the unlock as the bus's first client. Panics in words when a
/// binary is missing — a rig without the recreated image says so
/// loudly, never silently.
pub(crate) fn raise(prefix: &str) -> Keyring {
    for binary in [BUS_DAEMON, KEYRING_DAEMON] {
        assert!(
            Path::new(binary).exists(),
            "the keychain harness needs {binary} — the rig's image installs \
             dbus + gnome-keyring; recreate the rig (`just dev`) after the \
             Dockerfile's keyring packages land"
        );
    }
    let home = std::env::temp_dir().join(format!("{prefix}-keyring-{}", std::process::id()));
    std::fs::create_dir_all(&home).expect("create the keyring home");
    let seat = home.join(".cache");
    std::fs::create_dir_all(&seat).expect("create the bus seat");
    let socket = seat.join("bus");
    let address = format!("unix:path={}", socket.display());

    // THE BUS: a child, its address on stdout the readiness gate —
    // the line prints only when the daemon listens.
    let mut bus = Command::new(BUS_DAEMON)
        .args([
            "--session",
            &format!("--address={address}"),
            "--print-address",
        ])
        .env("HOME", &home)
        .process_group(0)
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the session bus");
    let mut read = BufReader::new(bus.stdout.take().expect("the bus's address pipe"));
    let mut printed = String::new();
    read.read_line(&mut printed)
        .expect("read the bus's address");
    assert_eq!(
        printed.trim(),
        address,
        "the bus's printed address is the one we aimed it at"
    );

    // THE UNLOCK: the bus's first client, a blank password (it
    // creates and unlocks the login collection), HOME and the
    // address in its env. Exit 0 is the readiness seal.
    let mut unlock = Command::new(KEYRING_DAEMON)
        .args(["--unlock", "--components=secrets"])
        .env("HOME", &home)
        .env("DBUS_SESSION_BUS_ADDRESS", &address)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the unlock client");
    unlock
        .stdin
        .take()
        .expect("the unlock's stdin")
        .write_all(b"\n")
        .expect("feed the blank password");
    let status = unlock.wait().expect("wait for the unlock client");
    assert!(status.success(), "the unlock client failed: {status}");

    Keyring { bus, home, address }
}

impl Drop for Keyring {
    fn drop(&mut self) {
        // SIGTERM the bus's group and reap it — the keyring daemon
        // follows its bus down. The kill fallback keeps a wedged bus
        // from stranding the suite.
        necroproc::util::signal::signal_group(self.bus.id(), libc::SIGTERM);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut exited = false;
        while Instant::now() < deadline {
            match self.bus.try_wait() {
                Ok(Some(_)) => {
                    exited = true;
                    break;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => break,
            }
        }
        if !exited {
            let _ = self.bus.kill();
            let _ = self.bus.wait();
        }
        let _ = std::fs::remove_dir_all(&self.home);
    }
}
