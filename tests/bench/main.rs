//! The bench target (125, 127): the two output routes measured — CPU
//! per byte and where — and the two terminal engines measured on the
//! same tapes. The measuring tests are `#[ignore]`d — the battery
//! never pays for them:
//!
//! ```sh
//! just cargo test --release --test bench -- --ignored --nocapture
//! ```
//!
//! The release build is the point (the product's own codegen — a debug
//! build would lie about every crate in the path) and it is slow (fat
//! LTO): the target belongs to no gate.
//!
//! THE SHARED TRUTH: the screen's shape and the CPU reader live here,
//! once — every harness reads the same rows and the same clock.

#[path = "../common/mod.rs"]
mod common;

mod engine;
mod streams;

/// The screen the daemon serves, the consumers parse and the engines
/// keep — one shape, every bench reads it (the worlds' configs and
/// the engines' geometry are the same truth).
pub(crate) const ROWS: std::num::NonZeroU16 =
    std::num::NonZeroU16::new(24).expect("rows never zero");
pub(crate) const COLS: std::num::NonZeroU16 =
    std::num::NonZeroU16::new(80).expect("cols never zero");
/// The OLD daemon's law, vt100's: a thousand lines of scrollback. The
/// reference engine keeps it — it is the line count the table's
/// history column is read against.
pub(crate) const SCROLLBACK: usize = 1000;
/// THE DAEMON'S LAW since the swap (127.2): a byte budget a screen —
/// the default. The engine's seat takes it and never a line count.
pub(crate) const SCROLLBACK_CAPACITY: u64 = 2 * 1024 * 1024;

/// The accumulated CPU (user + sys, seconds) of one `getrusage`
/// bucket. `RUSAGE_SELF` brackets a consumer's window or an engine's
/// pass; `RUSAGE_CHILDREN` across a raise-and-reap is that daemon's
/// whole life. THE FLOOD CHILD DOES NOT FOLD IN: `yes` dies with the
/// group signal, reparented and reaped by init — the delta reads the
/// daemon's parse cost, which is the point.
pub(crate) fn cpu_seconds(which: libc::c_int) -> f64 {
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        assert_eq!(libc::getrusage(which, &mut usage), 0, "getrusage reads");
        let user = usage.ru_utime.tv_sec as f64 + usage.ru_utime.tv_usec as f64 / 1_000_000.0;
        let sys = usage.ru_stime.tv_sec as f64 + usage.ru_stime.tv_usec as f64 / 1_000_000.0;
        user + sys
    }
}
