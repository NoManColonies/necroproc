//! Reading the terminal a process talks to: the raw `TIOCGWINSZ`
//! probe, and the geometry defaults the daemon's launcher passes on.
//!
//! The daemon NEVER probes — it takes its geometry defaults as
//! `--default-parser-row/-col` flags. The scan lives in the auto-exec'er
//! (§11's auto-summon, `rpc::summon`): a client running in the
//! operator's terminal has it on fd 0/1/2; one whose fds are all
//! redirected — a script's summon, log file and void — still finds its
//! controlling terminal through `/dev/tty`. A process with no terminal
//! at all (cron, a headless script) reads nothing and passes no flags.

use std::os::unix::io::AsRawFd;

/// The size behind one file descriptor, or `None` when the fd is not a
/// terminal or its size was never set (0×0 — a pty the master has not
/// sized yet reports zeroes, which is no size at all).
#[allow(unsafe_code)] // the ioctl below; scoped to this one operation
pub fn winsize_on(fd: i32) -> Option<(u16, u16)> {
    let mut ws = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: plain TIOCGWINSZ ioctl — `fd` is owned by the process and `ws`
    // is a valid, correctly-sized out-parameter.
    let rc = unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) };
    (rc == 0 && ws.ws_row != 0 && ws.ws_col != 0).then_some((ws.ws_row, ws.ws_col))
}

/// The terminal the process talks to: an explicitly attached stdin,
/// stdout, or stderr first — a real foreground terminal wins — then the
/// controlling terminal through `/dev/tty` (the summoned daemon's fds
/// are all redirected, but its session keeps the summoner's terminal).
/// `None` when none of them answers: the caller supplies the hard
/// defaults.
pub fn terminal_size() -> Option<(u16, u16)> {
    (0..=2).find_map(winsize_on).or_else(|| {
        let tty = std::fs::File::open("/dev/tty").ok()?;
        winsize_on(tty.as_raw_fd())
    })
}
