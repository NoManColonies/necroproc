//! The lib's ONLY signal-send site: two safe wrappers over `kill(2)` —
//! §6's group ladder and the unreaped probe. `kill(2)` itself is total:
//! no pid/signal pair causes UB, so its `unsafe extern "C"` signature is
//! a formality, not a hazard. The real hazard is POLICY — never signal a
//! reaped pid, the OS may have recycled it onto an innocent process — and
//! that guard lives at the call sites (§6: the watcher owns the child, so
//! `try_wait` on our own zombie makes the guard exact). The workspace's
//! other unsafe FFI is poltergeist's documented `TIOCGWINSZ` ioctl (§14).
#![allow(unsafe_code)]

/// Send `sig` to the whole process GROUP `pgid` (pgid == pid: portable-pty
/// raises the child as a session leader). The result is deliberately
/// ignored: the only reachable failure is `ESRCH` — the child died between
/// the caller's unreaped-guard and this call, leaving nothing to signal.
pub fn signal_group(pgid: u32, sig: i32) {
    // SAFETY: kill(2) is total; the policy guards live at the call sites.
    unsafe {
        libc::kill(-(pgid as libc::pid_t), sig);
    }
}

/// Signal-0 probe: `true` while `pid` still sits in the process table. A
/// zombie counts as alive — exactly the unreaped-guard semantic: the
/// watcher's reap removes the zombie and the probe turns false.
pub fn pid_alive(pid: u32) -> bool {
    // SAFETY: sig 0 delivers nothing; this is a pure existence probe.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

#[cfg(test)]
mod tests {
    use super::pid_alive;
    use super::signal_group;

    #[test]
    fn our_own_pid_probes_alive_and_an_impossible_one_does_not() {
        assert!(pid_alive(std::process::id()), "our own pid is alive");
        // Beyond every real pid_max (Linux caps at 2^22, macOS far lower):
        // kill(2) must answer ESRCH, i.e. not alive.
        assert!(!pid_alive(999_999_999));
    }

    #[test]
    fn signaling_a_bogus_group_is_an_ignored_no_op() {
        // ESRCH (nothing there) — the wrapper ignores the result by design.
        signal_group(999_999_999, libc::SIGTERM);
        // SIGCONT on our own group: harmless (we are running, not stopped).
        signal_group(std::process::id(), libc::SIGCONT);
    }
}
