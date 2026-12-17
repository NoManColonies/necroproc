//! The bench target (125, 127, 128): the two output routes measured — CPU
//! per byte, and where, thread by thread — and the two terminal
//! engines measured on the same tapes, in the daemon's shape and the
//! client's. The measuring tests are `#[ignore]`d — the battery never
//! pays for them:
//!
//! ```sh
//! just cargo test --release --test bench -- --ignored --nocapture
//! ```
//!
//! The release build is the point (the product's own codegen — a debug
//! build would lie about every crate in the path) and it is slow (fat
//! LTO): the target belongs to no gate.
//!
//! THE SHARED TRUTH: the screen's shape and the CPU readers live here,
//! once — every harness reads the same rows and the same clocks.

#[path = "../common/mod.rs"]
mod common;

mod engine;
mod streams;
mod tapes;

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
/// whole life — THE FLOOD CHILD INCLUDED: `yes` runs behind its PTY in
/// a session of its own, the group's SIGINT is not its to take, and the
/// daemon waits for it at the reap, so its CPU folds into the delta.
/// The floor's table reads the daemon's own share beside it, from its
/// threads at the exit's door; the rest of the delta is the flood's.
pub(crate) fn cpu_seconds(which: libc::c_int) -> f64 {
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        assert_eq!(libc::getrusage(which, &mut usage), 0, "getrusage reads");
        let user = usage.ru_utime.tv_sec as f64 + usage.ru_utime.tv_usec as f64 / 1_000_000.0;
        let sys = usage.ru_stime.tv_sec as f64 + usage.ru_stime.tv_usec as f64 / 1_000_000.0;
        user + sys
    }
}

// ---- THE PER-THREAD CLOCK (128) ----

/// One thread of a process as Linux's `/proc` tells it: its id, its
/// name (`comm`, fifteen bytes at most — a thread that never took a
/// name carries its process's own), and the CPU it has spent so far,
/// user + sys, in the kernel's clock ticks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ThreadCpu {
    pub tid: u32,
    pub name: String,
    /// The kernel's own letter for the thread (`stat`'s third field):
    /// `R` running, `S` sleeping — and `Z` gone, waiting to be reaped,
    /// its clock final.
    pub state: char,
    pub ticks: u64,
}

/// Every thread of `pid`, read once, lowest id first. Linux alone has
/// `/proc` — and the rig, where the bench runs, is Linux; elsewhere the
/// answer is empty and the floor's table says so.
#[cfg(target_os = "linux")]
pub(crate) fn threads(pid: u32) -> Vec<ThreadCpu> {
    let Ok(entries) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
        return Vec::new();
    };
    let mut read = Vec::new();
    for entry in entries.flatten() {
        let Some(tid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        if let Some((name, state, ticks)) = parse_stat(&stat) {
            read.push(ThreadCpu {
                tid,
                name: name.to_owned(),
                state,
                ticks,
            });
        }
    }
    read.sort_by_key(|thread| thread.tid);
    read
}

/// No `/proc` here: nothing to read.
#[cfg(not(target_os = "linux"))]
pub(crate) fn threads(_pid: u32) -> Vec<ThreadCpu> {
    Vec::new()
}

/// Seconds a clock tick is — the kernel's `CLK_TCK` (100 on the rig).
#[cfg(target_os = "linux")]
pub(crate) fn tick_s() -> f64 {
    // SAFETY: `sysconf` reads a system constant and touches no memory
    // of ours.
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    assert!(ticks > 0, "the kernel's clock tick is a positive count");
    1.0 / ticks as f64
}

/// No ticks read here.
#[cfg(not(target_os = "linux"))]
pub(crate) fn tick_s() -> f64 {
    0.0
}

/// One `stat` line: the name sits in parentheses and may hold spaces
/// and parentheses of its own, so the LAST closing parenthesis ends it;
/// the fields after it begin with `state`, the kernel's letter, and
/// `utime` and `stime` are the eleventh and twelfth from there. The
/// answer is the name, the state and the two clocks summed, in ticks.
fn parse_stat(line: &str) -> Option<(&str, char, u64)> {
    let open = line.find('(')?;
    let close = line.rfind(')')?;
    let name = line.get(open + 1..close)?;
    let mut fields = line[close + 1..].split_whitespace();
    let state = fields.next()?.chars().next()?;
    let utime = fields.nth(10)?.parse::<u64>().ok()?;
    let stime = fields.next()?.parse::<u64>().ok()?;
    Some((name, state, utime + stime))
}

/// A process's threads at their last readings, FOLDED: a thread's
/// clock only grows, so the greatest ticks seen for a thread are its
/// last — and a thread gone from a later reading (the pump and the
/// screen's thread leave before the main one) keeps them. This is the
/// reader for a REAP: the daemon's own whole CPU, read where the
/// children accounting cannot reach it.
#[derive(Debug, Default)]
pub(crate) struct LastReading {
    threads: std::collections::BTreeMap<u32, ThreadCpu>,
}

impl LastReading {
    /// Fold one reading in.
    pub(crate) fn fold(&mut self, reading: &[ThreadCpu]) {
        for thread in reading {
            let slot = self
                .threads
                .entry(thread.tid)
                .or_insert_with(|| thread.clone());
            slot.ticks = slot.ticks.max(thread.ticks);
            slot.state = thread.state;
        }
    }

    /// The threads' CPU summed, in seconds.
    pub(crate) fn cpu_s(&self) -> f64 {
        let ticks: u64 = self.threads.values().map(|thread| thread.ticks).sum();
        ticks as f64 * tick_s()
    }
}

/// One thread's CPU across a window: the thread's clock read at both
/// ends of it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ThreadDelta {
    pub tid: u32,
    pub name: String,
    pub cpu_s: f64,
}

/// A window's threads, split.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct ThreadSplit {
    /// The threads alive at the window's end, the largest share first.
    pub movers: Vec<ThreadDelta>,
    /// The threads that ended inside the window: their share left with
    /// them, out of this table's reach — named apart, never folded into
    /// another thread's number.
    pub vanished: Vec<u32>,
}

/// The per-thread deltas between two reads of one process. A thread
/// BORN inside the window spent its whole clock there (it had none
/// before); one that DIED inside it is named in `vanished`.
pub(crate) fn thread_split(before: &[ThreadCpu], after: &[ThreadCpu], tick_s: f64) -> ThreadSplit {
    let mut split = ThreadSplit::default();
    for gone in before {
        if !after.iter().any(|thread| thread.tid == gone.tid) {
            split.vanished.push(gone.tid);
        }
    }
    for thread in after {
        let was = before
            .iter()
            .find(|old| old.tid == thread.tid)
            .map_or(0, |old| old.ticks);
        split.movers.push(ThreadDelta {
            tid: thread.tid,
            name: thread.name.clone(),
            cpu_s: thread.ticks.saturating_sub(was) as f64 * tick_s,
        });
    }
    split
        .movers
        .sort_by(|a, b| b.cpu_s.total_cmp(&a.cpu_s).then(a.tid.cmp(&b.tid)));
    split
}

// ---- THE READER'S OWN PINS (un-ignored — the battery carries them;
// the ignored tests skip there, and the skip is the assertion) ----

/// A `stat` line parses past a name that holds spaces and parentheses
/// of its own — nothing may confuse the fields: the last closing
/// parenthesis ends the name, and `utime` + `stime` is the answer, in
/// ticks.
#[test]
fn a_stat_line_parses_past_a_parenthesised_name() {
    let line = "4211 (screen:flood (x) y) S 4211 4211 4211 34816 4211 4194304 100 0 0 0 12 34 0 0 20 0 1 0 5 7 0 0 0 0 0 0 0 17 0 0 0 0 0 0 0 0 0 0 0 0 0 0";
    assert_eq!(parse_stat(line), Some(("screen:flood (x) y", 'S', 46)));

    let line = "1 (necroproc) S 0 1 1 0 -1 4194560 200 0 0 0 7 3 0 0 20 0 1 0 0 3 0 0 0 0 0 0 0 17 0 0 0 0 0 0 0 0 0 0 0 0 0 0";
    assert_eq!(parse_stat(line), Some(("necroproc", 'S', 10)));

    assert_eq!(
        parse_stat("4211 screen:flood S 1"),
        None,
        "a line without the parentheses is no stat line"
    );
    assert_eq!(
        parse_stat("4211 (short) S 1 2"),
        None,
        "a line without both clocks is no stat line"
    );
}

/// THE SPLIT's LAW: a thread's share is its clock's move across the
/// window, in seconds; a thread born inside the window brings its whole
/// clock; one that died inside it is named apart, its share never
/// folded into another's; the largest share stands first.
#[test]
fn the_thread_split_names_the_movers_and_the_vanished() {
    let thread = |tid: u32, name: &str, ticks: u64| ThreadCpu {
        tid,
        name: name.to_owned(),
        state: 'S',
        ticks,
    };
    let before = [
        thread(4211, "pump:flood", 100),
        thread(4212, "screen:flood", 50),
        thread(9, "necroproc", 0),
    ];
    let after = [
        thread(4211, "pump:flood", 350),
        thread(4212, "screen:flood", 60),
        thread(5000, "necroproc", 5),
    ];
    let split = thread_split(&before, &after, 0.5);
    assert_eq!(
        split.vanished,
        vec![9],
        "the thread that ended inside the window is named apart"
    );
    let delta = |tid: u32, name: &str, cpu_s: f64| ThreadDelta {
        tid,
        name: name.to_owned(),
        cpu_s,
    };
    assert_eq!(
        split.movers,
        vec![
            delta(4211, "pump:flood", 125.0),
            delta(4212, "screen:flood", 5.0),
            delta(5000, "necroproc", 2.5),
        ]
    );
}

/// THE LAST READING's LAW: a thread gone from a later reading keeps
/// its last clock — the daemon's own CPU is not lost with the threads
/// that leave first — and a thread still read moves up to its greater
/// ticks, never down.
#[test]
fn a_thread_gone_from_a_later_reading_keeps_its_clock() {
    let thread = |tid: u32, state: char, ticks: u64| ThreadCpu {
        tid,
        name: format!("t{tid}"),
        state,
        ticks,
    };
    let mut last = LastReading::default();
    last.fold(&[thread(1, 'S', 10), thread(2, 'S', 30), thread(3, 'S', 5)]);
    // The pump (2) and the screen's thread (3) leave; the main thread
    // (1) stands as a zombie with its final clock.
    last.fold(&[thread(1, 'Z', 12)]);
    assert_eq!(last.threads.len(), 3, "no thread is forgotten");
    assert!(
        (last.cpu_s() - 47.0 * tick_s()).abs() < 1e-9,
        "{}",
        last.cpu_s()
    );
    assert_eq!(last.threads[&1].state, 'Z');
    // A stale reading never moves a clock back.
    last.fold(&[thread(1, 'S', 4)]);
    assert_eq!(last.threads[&1].ticks, 12);
    assert_eq!(last.threads[&2].ticks, 30);
}

/// THE READER, LIVE: this process has at least its main thread under
/// `/proc`, every name is read whole, and real work moves a thread's
/// clock. (Linux — the rig; elsewhere there is no `/proc` and no pin.)
#[cfg(target_os = "linux")]
#[test]
fn every_thread_of_this_process_is_read() {
    let pid = std::process::id();
    let before = threads(pid);
    assert!(
        before.iter().any(|thread| thread.tid == pid),
        "the main thread is this process's own first citizen: {before:?}"
    );
    assert!(
        before.iter().all(|thread| !thread.name.is_empty()),
        "every thread carries a name: {before:?}"
    );

    let mut acc = 0u64;
    for i in 0..50_000_000u64 {
        acc = acc.wrapping_add(i.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    }
    std::hint::black_box(acc);
    let after = threads(pid);
    let split = thread_split(&before, &after, tick_s());
    let total: f64 = split.movers.iter().map(|mover| mover.cpu_s).sum();
    assert!(
        total > 0.0,
        "real work moved a thread's clock across the window: {split:?}"
    );
}
