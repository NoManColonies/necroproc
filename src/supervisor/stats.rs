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
//! instead: retry table initialization, omit vanished pids, keep the
//! `JoinHandle` observed with a loud tracing error on unexpected exit
//! (the spawner's half, in `daemon`), and staleness client-visible
//! through `sampled_at_ms` (a frozen stream is distinguishable from a
//! quiet one).

use std::sync::atomic::Ordering;
use std::time::Duration;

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
    // A failed initialization isn't a sample. Leave the watch untouched
    // and warn once, even if the process table stays unavailable.
    let mut warned = false;
    let mut system = loop {
        match System::new() {
            Ok(system) => break system,
            Err(error) if !warned => {
                tracing::warn!(%error, "cannot initialize process telemetry; retrying");
                warned = true;
            }
            Err(_) => {}
        }
        tokio::time::sleep(STATS_TICK).await;
    };
    let mut tick = tokio::time::interval(STATS_TICK);
    // The telemetry truth is "the latest sample" — a tick the sampler
    // reached late is not worth catching up on; the next interval is the
    // next sample (a burst of back-to-back refreshes would lie about the
    // cpu% intervals).
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        let frame = sample(&grimoire, &mut system);
        grimoire.stats.send_replace(frame);
    }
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
            if !matches!(*meta.state.borrow(), State::Alive | State::Degraded(_)) {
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
        // sysinfo deduplicates the refresh list; keep every name in `wanted`.
        let pids: Vec<Pid> = wanted.iter().map(|(_, pid)| *pid).collect();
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
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::num::NonZeroU16;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU32;
    use std::sync::atomic::AtomicU64;

    use parking_lot::RwLock;
    use sysinfo::System;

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
                &ProcessName::new(*name),
                HashMap::new(),
                PresetName::new("default"),
                PresetName::new("default"),
                false,
                NonZeroU16::new(24).expect("nonzero"),
                NonZeroU16::new(80).expect("nonzero"),
                crate::config::DEFAULT_SCROLLBACK_CAPACITY,
            ));
            meta.state.send_replace(state.clone());
            metadata.insert(ProcessName::new(*name), meta);
        }
        Grimoire {
            tasks: Default::default(),
            metadata: RwLock::new(metadata),
            handles: RwLock::new(HashMap::new()),
            pins: RwLock::new(Vec::new()),
            events: tokio::sync::broadcast::channel(64).0,
            banner_zone: parking_lot::RwLock::new(jiff::tz::TimeZone::UTC).into(),
            boot_geometry: ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
            },
            watchdogs: parking_lot::Mutex::new(HashMap::new()),
            progress: parking_lot::Mutex::new(HashMap::new()),
            pending_raises: parking_lot::Mutex::new(HashMap::new()),
            pending_restarts: parking_lot::Mutex::new(HashMap::new()),
            deferred_shields: parking_lot::Mutex::new(Default::default()),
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
            (
                "soft",
                State::Degraded(crate::entity::DegradedReason::Check),
            ),
            ("corpse", State::Crashed(CrashReason::Exited(Some(1)))),
        ]);
        let mut system = System::new().expect("initialize process telemetry");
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
}
