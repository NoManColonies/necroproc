//! The keychain harness: one private session bus and one unlocked
//! gnome-keyring per test, under a throwaway HOME. The recipe is the
//! probe's, the order law included: the bus first, its address
//! exported, THEN the unlock — the unlock must be the bus's first
//! client, or a locked daemon is D-Bus-activated and the later
//! unlock spawns a rival that never owns the name. THE DROP OWNS THE
//! BUS FROM ITS SPAWN: the guard exists before any fallible step, so
//! a raise that fails mid-word still SIGTERMs the group and reaps —
//! an orphaned bus inherits the suite's stderr and holds the run's
//! pipes open forever (proven by the stuck solo run of 2026-12-18).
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

/// The three binaries the recipe names, at the rig image's own
/// seats.
const BUS_DAEMON: &str = "/usr/bin/dbus-daemon";
const KEYRING_DAEMON: &str = "/usr/bin/gnome-keyring-daemon";
const DBUS_SEND: &str = "/usr/bin/dbus-send";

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
/// loudly, never silently. READY means three seals: the bus printed
/// the address we aimed it at (its guid after the comma is its own
/// business), the unlock client exited clean, and the daemon has
/// CLAIMED its name — the client's exit races the registration (the
/// name lands a poll later, proven by hand against the rig), so
/// readiness is the name on the bus, never the exit code.
pub(crate) fn raise(prefix: &str) -> Keyring {
    for binary in [BUS_DAEMON, KEYRING_DAEMON, DBUS_SEND] {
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
    let bus = Command::new(BUS_DAEMON)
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

    // OWN THE BUS FROM ITS FIRST BREATH: the guard exists before any
    // fallible step below — a raise that fails mid-word drops it, and
    // the drop tears the bus down. Without this, every raise-side
    // panic orphans the bus with the suite's inherited stderr, and
    // the run hangs after its results.
    let mut keyring = Keyring {
        bus,
        home: home.clone(),
        address: address.clone(),
    };

    let mut read = BufReader::new(keyring.bus.stdout.take().expect("the bus's address pipe"));
    let mut printed = String::new();
    read.read_line(&mut printed)
        .expect("read the bus's address");
    // The bus prints its address AND its guid, comma-separated — the
    // path is the contract; the guid is the bus's own business.
    let spoken = printed.trim().split(',').next().unwrap_or_default();
    assert_eq!(
        spoken, keyring.address,
        "the bus's printed address is the one we aimed it at"
    );

    // THE UNLOCK: the bus's first client, a blank password (it
    // creates and unlocks the login collection), HOME and the
    // address in its env. Exit 0 is the client's seal.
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

    // THE READINESS SEAL: the daemon claims org.freedesktop.secrets
    // a beat after its client exits — poll the bus's own ListNames
    // until the name is owned, loudly past the deadline.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let owned = Command::new(DBUS_SEND)
            .args([
                "--print-reply",
                "--dest=org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus.ListNames",
            ])
            .env("DBUS_SESSION_BUS_ADDRESS", &keyring.address)
            .output()
            .map(|output| {
                String::from_utf8_lossy(&output.stdout).contains("org.freedesktop.secrets")
            })
            .unwrap_or(false);
        if owned {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the keyring daemon never claimed org.freedesktop.secrets — \
             the unlock's exit raced the registration and lost; the \
             private bus is the harness's own world, so the rig is not \
             the suspect"
        );
        std::thread::sleep(Duration::from_millis(100));
    }

    keyring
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
