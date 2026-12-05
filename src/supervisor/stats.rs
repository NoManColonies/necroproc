//! The daemon-wide stats sampler (docs/architecture.md): ONE task, the
//! whole catalog's live children at a named-constant tick, feeding
//! `/sse/stats` through the grimoire's watch. Telemetry is the sampler's
//! product alone — the read surface's per-request paths never touch
//! `sysinfo`, because cpu% is an INTERVAL average (a sampled-delta
//! between two refreshes): a read-handler sampling on demand would
//! report the average of a ~0ms interval — garbage. The daemon samples
//! on a cadence; clients read the latest frame.
//!
//! NO WATCHDOG: the house watchdog is the per-node command-state
//! consumer (one per node, retired by the same ending) — the sampler is
//! daemon-wide, consumes no command states, and retires at nothing (it
//! dies with the daemon, like the server itself). Its discipline is
//! instead: infallible by construction (no unwraps — sysinfo's absence
//! paths are Options, a vanished pid just drops out of the frame), the
//! `JoinHandle` observed with a loud tracing error on unexpected exit
//! (the spawner's half, in `daemon`), and staleness client-visible
//! through `sampled_at_ms` (a frozen stream is distinguishable from a
//! quiet one).

use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use sysinfo::Networks;
use sysinfo::Pid;
use sysinfo::ProcessRefreshKind;
use sysinfo::ProcessesToUpdate;
use sysinfo::System;

use crate::entity::ProcessName;
use crate::entity::State;
use crate::supervisor::Grimoire;
use crate::wire::ProcessStats;
use crate::wire::StatsFrame;

/// The sampler's cadence — named because the wire's cpu% semantics are
/// "the average over this interval" and the interval deserves its own
/// name.
pub(crate) const STATS_TICK: Duration = Duration::from_secs(2);

/// The sampler's whole life: tick → collect the live pids (the grimoire
/// locks held ONLY for the collect — never across the refresh) → refresh
/// exactly those pids in the private `System` → mark the watch. Infallible:
/// the loop has no error path; a vanished pid drops out of the frame
/// (sysinfo simply stops listing it), and an empty live set still lands a
/// frame (an empty frame is the truth at that instant).
pub(crate) async fn run(grimoire: std::sync::Arc<Grimoire>) {
    let mut system = System::new();
    let mut networks = Networks::new();
    let mut tick = tokio::time::interval(STATS_TICK);
    // The telemetry truth is "the latest sample" — a tick the sampler
    // reached late is not worth catching up on; the next interval is the
    // next sample (a burst of back-to-back refreshes would lie about the
    // cpu% intervals).
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // The link's rates divide the interfaces' deltas by the MEASURED
    // interval between refreshes — the Skip behavior lets the real
    // spacing drift, so the nominal constant is not the truth.
    let mut last_tick = Instant::now();
    let mut first = true;
    loop {
        tick.tick().await;
        let elapsed = last_tick.elapsed();
        last_tick = Instant::now();
        let mut frame = sample(&grimoire, &mut system);
        let (up, down) = net_tick(&mut networks, elapsed, first);
        first = false;
        frame.net_up_bps = up;
        frame.net_down_bps = down;
        grimoire.stats.send_replace(frame);
    }
}

/// One tick of the link: refresh the interfaces (the list re-scanned,
/// so a VPN coming up joins the sum and a vanished one drops), collect
/// the non-loopback deltas, and rate them over the measured interval.
/// The sysinfo walk only — the arithmetic lives in [`net_rates`].
fn net_tick(networks: &mut Networks, elapsed: Duration, first: bool) -> (u64, u64) {
    networks.refresh(true);
    let mut received = 0u64;
    let mut transmitted = 0u64;
    for (name, data) in networks.iter() {
        if name.starts_with("lo") {
            continue; // the loopback is not the external link
        }
        received += data.received();
        transmitted += data.transmitted();
    }
    net_rates(received, transmitted, elapsed, first)
}

/// The link's rates in bytes per second: the summed deltas over the
/// measured interval — `up` transmitted, `down` received. The FIRST
/// tick reports the honest (0, 0): its deltas span the sampler's own
/// boot, no honest endpoint (the cpu% law at frame level). A
/// degenerate interval floors to zero — never a division by it.
fn net_rates(received: u64, transmitted: u64, elapsed: Duration, first: bool) -> (u64, u64) {
    if first {
        return (0, 0);
    }
    let secs = elapsed.as_secs_f64();
    if secs <= 0.0 {
        return (0, 0);
    }
    (
        (transmitted as f64 / secs) as u64,
        (received as f64 / secs) as u64,
    )
}

/// One sample: the live children's telemetry as a frame. `pub(crate)` for
/// the unit test below — the E2E drives the whole task.
pub(crate) fn sample(grimoire: &Grimoire, system: &mut System) -> StatsFrame {
    // THE COLLECT: walk the catalog once, snapshotting (name, pid) for
    // every LIVE child — the same gate the summary's `pid` rides
    // (alive | degraded — a degraded child is still a running child).
    // The metadata lock spans the walk; the per-name handle upgrade
    // takes the handles lock briefly inside it (the same order the
    // `/processes` handler uses — no new lock discipline).
    let wanted: Vec<(ProcessName, Pid)> = grimoire
        .metadata
        .read()
        .iter()
        .filter_map(|(name, meta)| {
            if !matches!(*meta.state.borrow(), State::Alive | State::Degraded) {
                return None;
            }
            let handle = grimoire.handle(name)?;
            let pid = handle.pid.load(Ordering::Acquire);
            (pid > 0).then(|| (name.clone(), Pid::from_u32(pid)))
        })
        .collect();
    // THE REFRESH: only the collected pids, only the telemetry fields —
    // never a whole-table scan (the daemon's own pid and every unrelated
    // process stay untouched in this `System`), and `remove_dead_processes`
    // so a vanished pid's stale entry cannot linger.
    if !wanted.is_empty() {
        // THE PID LIST IS DEDUPED: sysinfo's targeted refresh with a
        // duplicate pid lands NOTHING (the add path rejects the whole
        // batch — demonstrated empirically on macOS 0.39). Production
        // pids are unique by construction; the dedup is the sampler
        // refusing to let a corrupt catalog freeze the whole frame.
        let mut pids: Vec<Pid> = wanted.iter().map(|(_, pid)| *pid).collect();
        pids.sort_unstable();
        pids.dedup();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_disk_usage(),
        );
    }
    let mut processes: Vec<ProcessStats> = wanted
        .iter()
        .filter_map(|(name, pid)| {
            let process = system.processes().get(pid)?;
            let usage = process.disk_usage();
            Some(ProcessStats {
                name: name.clone(),
                pid: pid.as_u32(),
                cpu_percent: process.cpu_usage(),
                memory_bytes: process.memory(),
                disk_read_bytes: usage.total_read_bytes,
                disk_written_bytes: usage.total_written_bytes,
            })
        })
        .collect();
    // The catalog's iteration order is the HashMap's — the frame sorts by
    // name so clients (and tests) read a stable order.
    processes.sort_by(|a, b| a.name.as_str().cmp(b.name.as_str()));
    StatsFrame {
        sampled_at_ms: crate::util::time::epoch_ms(jiff::Timestamp::now()).unwrap_or(0),
        processes,
        // THE LINK is `run`'s half — the rates ride the measured
        // interval between ticks, which a one-shot sample has none of
        // (the unit test surface reads the honest zeros).
        net_up_bps: 0,
        net_down_bps: 0,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::num::NonZeroU16;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU32;
    use std::sync::atomic::AtomicU64;
    use std::time::Duration;

    use parking_lot::RwLock;
    use sysinfo::System;

    use super::net_rates;
    use super::sample;
    use crate::entity::CrashReason;
    use crate::entity::PresetName;
    use crate::entity::ProcessHandle;
    use crate::entity::ProcessMetadata;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::supervisor::Grimoire;
    use crate::wire::ScreenGeometry;

    /// A bare grimoire with the named process's state forced — the
    /// sampler's gate test needs no runtime and no pin walk.
    fn grimoire_with_states(states: &[(&str, State)]) -> Grimoire {
        let mut metadata = HashMap::new();
        for (name, state) in states {
            let meta = Arc::new(ProcessMetadata::new(
                HashMap::new(),
                PresetName::new("default"),
                PresetName::new("default"),
                NonZeroU16::new(24).expect("nonzero"),
                NonZeroU16::new(80).expect("nonzero"),
                1000,
            ));
            meta.state.send_replace(state.clone());
            metadata.insert(ProcessName::new(*name), meta);
        }
        Grimoire {
            metadata: RwLock::new(metadata),
            handles: RwLock::new(HashMap::new()),
            pins: RwLock::new(Vec::new()),
            events: tokio::sync::broadcast::channel(64).0,
            boot_geometry: ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            watchdogs: parking_lot::Mutex::new(HashMap::new()),
            progress: parking_lot::Mutex::new(HashMap::new()),
            pending_raises: parking_lot::Mutex::new(HashMap::new()),
            pending_restarts: parking_lot::Mutex::new(HashMap::new()),
            stats: tokio::sync::watch::channel(crate::wire::StatsFrame::unsampled()).0,
        }
    }

    /// THE LIVE GATE IS THE FRAME'S MEMBERSHIP: alive and degraded gain
    /// rows; a corpse (its stale pid stays on the handle — never cleared
    /// on death) and a rested name never do — absence is the None. The
    /// row's pid is the handle's and its stats a real refresh of a live
    /// pid (the test's own process: nonzero memory, first-tick cpu an
    /// honest 0.0).
    #[test]
    fn the_frame_carries_exactly_the_live_children() {
        let grimoire = grimoire_with_states(&[
            ("live", State::Alive),
            ("soft", State::Degraded),
            ("corpse", State::Crashed(CrashReason::Exited(Some(1)))),
        ]);
        let mut system = System::new();
        let own_pid = std::process::id();
        // THE STRONG REFS STAY IN THE ROOM: the grimoire holds weak
        // refs only (the pins/holds own the strong ones) — a test
        // without pins must hold the Arcs itself, or the upgrades
        // dangle and the frame empties (the lifetime law, demonstrated).
        let mut holds = Vec::new();
        for name in ["live", "soft", "corpse"] {
            let handle = Arc::new(ProcessHandle {
                name: ProcessName::new(name),
                state: tokio::sync::watch::channel(State::Idle).0,
                pid: AtomicU32::new(own_pid),
                spawned_at_ms: AtomicU64::new(0),
                master: parking_lot::Mutex::new(None),
                kill_tx: tokio::sync::mpsc::unbounded_channel().0,
                state_lock: parking_lot::Mutex::new(()),
                probe: parking_lot::Mutex::new(None),
            });
            grimoire
                .handles
                .write()
                .insert(ProcessName::new(name), Arc::downgrade(&handle));
            holds.push(handle);
        }

        let frame = sample(&grimoire, &mut system);
        let names: Vec<_> = frame
            .processes
            .iter()
            .map(|row| row.name.as_str())
            .collect();
        assert_eq!(
            names,
            vec!["live", "soft"],
            "the corpse never gains a row; name-sorted"
        );
        for row in &frame.processes {
            assert_eq!(row.pid, own_pid);
            assert!(row.memory_bytes > 0, "a real refresh: {row:?}");
            assert!(
                row.cpu_percent == 0.0,
                "first tick's cpu is the honest 0.0: {row:?}"
            );
        }
        assert!(frame.sampled_at_ms > 0, "a real sample is stamped");

        // Banished is rest: flip the live one, the frame loses it.
        let meta = grimoire
            .metadata
            .read()
            .get(&ProcessName::new("live"))
            .cloned()
            .expect("live is in the catalog");
        meta.state.send_replace(State::Banished);
        let frame = sample(&grimoire, &mut system);
        let names: Vec<_> = frame
            .processes
            .iter()
            .map(|row| row.name.as_str())
            .collect();
        assert_eq!(names, vec!["soft"], "banished has no row");
    }

    /// THE NET RATES DIVIDE THE DELTAS BY THE MEASURED INTERVAL: the
    /// first tick is the honest (0, 0), a real interval is bytes per
    /// second (`up` transmitted, `down` received), and a degenerate
    /// interval floors to zero — never a division by it.
    #[test]
    fn the_net_rates_divide_the_deltas_by_the_measured_interval() {
        assert_eq!(
            net_rates(1, 1, Duration::from_secs(2), true),
            (0, 0),
            "the first tick owes nothing"
        );
        assert_eq!(
            net_rates(200, 400, Duration::from_secs(2), false),
            (200, 100),
            "up = transmitted, down = received, per second"
        );
        assert_eq!(
            net_rates(200, 400, Duration::ZERO, false),
            (0, 0),
            "a degenerate interval floors to zero"
        );
    }
}
