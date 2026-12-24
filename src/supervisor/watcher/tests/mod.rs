use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use portable_pty::CommandBuilder;
use portable_pty::PtySize;
use portable_pty::native_pty_system;
use tokio::sync::mpsc::UnboundedSender;

use super::ChildGuard;
use super::InFlight;
use super::consume_marks;
use super::retry::abort_retry;
use crate::entity::CrashReason;
use crate::entity::EnvLayers;
use crate::entity::HookScript;
use crate::entity::PresetName;
use crate::entity::ProcessHandle;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::entity::WatchEvent;
use crate::supervisor::grimoire::Grimoire;
use crate::wire::LifecycleEvent;

mod cleanup;
mod death;
mod dep;
mod gate;
mod kill;
mod postmortem;
mod raise;
mod resize;
mod walk;

const NAME: &str = "testling";

/// A real registry housing `meta` — the watchdog consults it for
/// prune attribution and materialization, so the fixture IS part
/// of the test's meaning, not ceremony. Returned bare so a test can
/// register extra processes before wrapping it.
fn grimoire(meta: Arc<ProcessMetadata>) -> Grimoire {
    let grimoire = Grimoire {
        tasks: Default::default(),
        metadata: parking_lot::RwLock::new(HashMap::new()),
        handles: parking_lot::RwLock::new(HashMap::new()),
        pins: parking_lot::RwLock::new(Vec::new()),
        events: tokio::sync::broadcast::channel(64).0,
        banner_zone: parking_lot::RwLock::new(jiff::tz::TimeZone::UTC).into(),
        boot_geometry: crate::wire::ScreenGeometry {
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
    };
    grimoire
        .metadata
        .write()
        .insert(ProcessName::new(NAME), meta);
    grimoire
}

fn env_layers() -> EnvLayers {
    EnvLayers {
        process_env_files: Vec::new(),
        process_env: Default::default(),
        preset_env_files: Vec::new(),
        preset_env: Default::default(),
        process_env_whitelist: None,
        preset_env_whitelist: None,
        process_strip_env_prefixes: Vec::new(),
        preset_strip_env_prefixes: Vec::new(),
    }
}

fn instruction(cmd: &str) -> ProcessInstruction {
    ProcessInstruction {
        process: ProcessName::new(NAME),
        preset: PresetName::new("default"),
        implicit_default: true,
        summary: None,
        description: None,
        cmd: cmd.to_string(),
        args: Vec::new(),
        cwd: None,
        config_dir: std::env::temp_dir().canonicalize().expect("temp dir"),
        env: env_layers(),
        depends_on: Vec::new(),
        deferred: false,
        stop_timeout: Duration::from_millis(300),
        conflict_with: Vec::new(),
        clear_on_start: false,
        preserve_scrollback: false,
        snapshot_file: None,
        pre_spawn: Vec::new(),
        postmortem: Vec::new(),
        before_init: Vec::new(),
        post_cleanup: Vec::new(),
        on_restart: Vec::new(),
        on_healthy: Vec::new(),
        secrets: Vec::new(),
        check: None,
        seals: Vec::new(),
        watches: crate::entity::WatchLayers::default(),
    }
}

/// The watchdog's metadata: grace window short enough for fast
/// tests; the preset's command exits instantly, so the birth raise
/// (every seat's first wake) settles into a fast, deterministic
/// corpse.
fn metadata() -> Arc<ProcessMetadata> {
    let mut presets = HashMap::new();
    presets.insert(PresetName::new("default"), instruction("/usr/bin/true"));
    Arc::new(ProcessMetadata::new(
        &ProcessName::new(NAME),
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ))
}

/// The verb's shape in the fixtures: the CLAIM (`idle` →
/// `summoning`) kick-starts the seat, and its drive raises — every
/// adopt-based test runs on the settled corpse — the raise spoke
/// its separator and its `crashed #1` banner before the test's
/// choreography begins.
async fn watcher(
    grimoire: &Arc<Grimoire>,
    meta: &Arc<ProcessMetadata>,
) -> (Arc<ProcessHandle>, UnboundedSender<WatchEvent>) {
    let name = ProcessName::new(NAME);
    // THE REGISTRY LAW'S STAGING: the birth token seats before the
    // mark (the waking drive's license) and the handle constructs at
    // the claim — this helper IS the claim, and the returned Arc is
    // the test's hold (the walk's life support; drop it and the
    // `dying` mark fires).
    grimoire.request_raise(&name);
    meta.state.send_replace(State::Summoning);
    grimoire.ensure_watchdog(&name, Arc::clone(meta));
    let keep = grimoire.ensure_handle(&name, &Arc::clone(meta));
    let tx = grimoire
        .watchdogs
        .lock()
        .get(&name)
        .expect("the seat")
        .cmd
        .clone();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if matches!(
            *meta.state.borrow(),
            State::Crashed(_) | State::Alive | State::DepsFailed | State::Banished
        ) {
            return (keep, tx);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the birth raise never landed within 3s");
}

/// An `Adopt` payload the way the raise arm builds it: a real child
/// on a real pty with a real pump ticket — plus the child's pid, so
/// a test can probe its reap.
fn adoptable(meta: &Arc<ProcessMetadata>, script: &str) -> (WatchEvent, u32) {
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("openpty");
    let mut cmd = CommandBuilder::new("/bin/sh");
    cmd.args(["-c", script]);
    let child = pair.slave.spawn_command(cmd).expect("spawn the child");
    let pid = child.process_id().expect("a spawned child has a pid");
    let reader = pair.master.try_clone_reader().expect("clone the reader");
    let mut pump =
        crate::supervisor::pump::start(&ProcessName::new(NAME), reader, Arc::clone(meta), None);
    pump.interrupt = Some(crate::supervisor::spawn::master_input(&*pair.master).unwrap());
    (WatchEvent::Adopt { child, pump }, pid)
}

/// The plain text of the attempt's screen — what the wire would carry.
fn screen_text(meta: &Arc<ProcessMetadata>) -> String {
    meta.screen_text()
}

async fn wait_for_async(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if predicate() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("predicate never held within 3s");
}
