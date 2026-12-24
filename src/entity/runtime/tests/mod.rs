use portable_pty::PtySize;

use super::DeathReason;
use super::LastDeath;
use super::OutputChunk;
use super::ProcessHandle;
use super::ProcessMetadata;
use super::WatchEvent;
use crate::entity::instruction::CrashReason;
use crate::entity::instruction::EnvLayers;
use crate::entity::instruction::PresetName;
use crate::entity::instruction::ProcessInstruction;
use crate::entity::instruction::ProcessName;
use crate::entity::instruction::State;
use crate::screen::tail::is_banner_stamp;
use crate::screen::tail::is_resize_banner_tail;
use parking_lot::Mutex;
use portable_pty::MasterPty;
use std::collections::HashMap;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

mod deferred;
mod resize;
mod watch;

/// A real PTY master for the `master` field — a cheap, real effect (no
/// seams); the full PTY dance is integration territory.
fn test_master() -> Box<dyn MasterPty + Send> {
    portable_pty::native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("openpty in unit test")
        .master
}

/// A handle in the given state, plus the two receivers a test asserts
/// against: the command channel (unconsumed sends would linger) and
/// the state watch.
fn test_handle(
    name: &str,
    state: State,
) -> (
    ProcessHandle,
    tokio::sync::mpsc::UnboundedReceiver<WatchEvent>,
    watch::Receiver<State>,
) {
    let (kill_tx, kill_rx) = tokio::sync::mpsc::unbounded_channel();
    let (state_tx, state_rx) = watch::channel(State::Summoning);
    state_tx.send_replace(state);
    let handle = ProcessHandle {
        name: ProcessName::new(name),
        state: state_tx,
        pid: AtomicU32::new(0),
        spawned_at_ms: AtomicU64::new(0),
        master: Mutex::new(Some(test_master())),
        kill_tx,
        state_lock: Mutex::new(()),
        probe: Mutex::new(None),
    };
    (handle, kill_rx, state_rx)
}

fn sample_instruction(process: &str, preset: &str) -> ProcessInstruction {
    ProcessInstruction {
        process: ProcessName::new(process),
        preset: PresetName::new(preset),
        implicit_default: true,
        summary: None,
        description: None,
        cmd: "/bin/true".to_string(),
        args: Vec::new(),
        cwd: None,
        config_dir: std::env::temp_dir().canonicalize().expect("temp dir"),
        env: EnvLayers {
            process_env_files: Vec::new(),
            process_env: HashMap::new().into_iter().collect(),
            preset_env_files: Vec::new(),
            preset_env: HashMap::new().into_iter().collect(),
            process_env_whitelist: None,
            preset_env_whitelist: None,
            process_strip_env_prefixes: Vec::new(),
            preset_strip_env_prefixes: Vec::new(),
        },
        seals: Vec::new(),
        watches: crate::entity::WatchLayers::default(),
        depends_on: Vec::new(),
        deferred: false,
        stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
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
    }
}

/// Default test geometry — 24×80, the daemon defaults (the scrollback
/// budget is the daemon's own default, named where it is passed).
fn test_geometry() -> (std::num::NonZeroU16, std::num::NonZeroU16) {
    (
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
    )
}

fn sample_metadata() -> ProcessMetadata {
    let mut presets = HashMap::new();
    presets.insert(PresetName::new("prod"), sample_instruction("api", "prod"));
    let (rows, cols) = test_geometry();
    ProcessMetadata::new(
        &ProcessName::new("svc"),
        presets,
        PresetName::new("prod"),
        PresetName::new("prod"),
        false,
        rows,
        cols,
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    )
}

/// A preset instruction — only the fields the view laws read.
fn view_instruction(preset: &str, cmd: &str) -> ProcessInstruction {
    ProcessInstruction {
        process: ProcessName::new("svc"),
        preset: PresetName::new(preset),
        implicit_default: true,
        summary: None,
        description: None,
        cmd: cmd.to_string(),
        args: Vec::new(),
        cwd: None,
        config_dir: std::env::temp_dir().canonicalize().expect("temp dir"),
        env: EnvLayers {
            process_env_files: Vec::new(),
            process_env: Default::default(),
            preset_env_files: Vec::new(),
            preset_env: Default::default(),
            process_env_whitelist: None,
            preset_env_whitelist: None,
            process_strip_env_prefixes: Vec::new(),
            preset_strip_env_prefixes: Vec::new(),
        },
        seals: Vec::new(),
        watches: crate::entity::WatchLayers::default(),
        depends_on: Vec::new(),
        deferred: false,
        stop_timeout: Duration::from_secs(5),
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
    }
}

fn view_metadata(presets: Vec<(&str, &str)>, pin: &str, dep: &str) -> ProcessMetadata {
    let map = presets
        .into_iter()
        .map(|(preset, cmd)| (PresetName::new(preset), view_instruction(preset, cmd)))
        .collect::<HashMap<_, _>>();
    ProcessMetadata::new(
        &ProcessName::new("svc"),
        map,
        PresetName::new(pin),
        PresetName::new(dep),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    )
}

#[test]
fn metadata_births_idle_unselected_with_open_fanout() {
    let metadata = sample_metadata();

    assert_eq!(
        *metadata.state.borrow(),
        State::Idle,
        "the lazy law: the constructor births idle — nothing runs \
             until a verb claims it"
    );
    assert!(metadata.selection.borrow().is_none());
    assert!(metadata.screen_text().is_empty());
    assert_eq!(
        metadata.attempts.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "no attempts at birth"
    );
    assert!(
        metadata.deps.lock().is_empty(),
        "no keep-alive edges at birth"
    );

    // The fanout channel is open from birth: subscribe before the first
    // spawn ever happens (subscribers may exist pre-spawn).
    let mut rx = metadata.output_tx.subscribe();
    metadata
        .output_tx
        .send(OutputChunk::from(b"haunt".to_vec()))
        .expect("one subscriber, capacity far from full");
    assert_eq!(rx.try_recv().expect("just sent").as_slice(), b"haunt");
}

#[test]
fn selection_watch_carries_the_instruction_through_swaps() {
    let metadata = sample_metadata();
    let first = sample_instruction("api", "prod");
    let second = sample_instruction("api", "debug");

    // Populated strictly before any spawning begins; a node can be
    // state-Idle while already selected.
    metadata.selection.send_replace(Some(first.clone()));
    assert_eq!(metadata.selection.borrow().as_ref(), Some(&first));

    // Preset swap: send_replace, in place.
    metadata.selection.send_replace(Some(second.clone()));
    assert_eq!(metadata.selection.borrow().as_ref(), Some(&second));

    // Intentional death clears it (the watcher does this at `Banished`).
    metadata.selection.send_replace(None);
    assert!(metadata.selection.borrow().is_none());
}

#[test]
fn death_banners_speak_the_ending_in_the_shared_vocabulary() {
    // The self-exit's verdict is the SAME words the status tree and
    // the strip speak (`CrashReason::as_text`) — one vocabulary,
    // three surfaces now (banner, wire, summary row).
    assert_eq!(
        DeathReason::Crashed(CrashReason::Exited(Some(7))).body(3),
        "crashed #3 (exited (code 7))"
    );
    assert_eq!(
        DeathReason::Crashed(CrashReason::Exited(None)).body(2),
        "crashed #2 (killed by signal)"
    );
    // The daemon's own verdict: the check never passed within its
    // window — the ending is the daemon's, and it speaks the
    // operator's words.
    assert_eq!(
        DeathReason::Crashed(CrashReason::HealthcheckFailed).body(4),
        "crashed #4 (healthcheck-failed)"
    );
    // The kill-owned ending is one token for the whole unpin
    // family — the last holder's drop and the prune cascade's
    // released deps arrive as the same `Kill` event.
    assert_eq!(DeathReason::Unpin.body(1), "stopped #1 (unpin)");
    assert_eq!(DeathReason::DepsFailed.body(1), "stopped #1 (deps-failed)");
    assert_eq!(DeathReason::DepsFailed.as_words(), "deps-failed");
    // The record composes the same words — the summary row rides
    // the banner's text verbatim.
    let death = LastDeath {
        attempt: 3,
        reason: DeathReason::Unpin,
    };
    assert_eq!(death.as_text(), "stopped #3 (unpin)");
}

#[test]
fn the_death_record_round_trips_the_wire() {
    // The wire fact: the record travels as structured JSON — the
    // clients rebuild the text client-side (the wire law: facts over
    // the wire, words are the client's business). Both reason shapes.
    let crashed = LastDeath {
        attempt: 2,
        reason: DeathReason::Crashed(CrashReason::Exited(Some(1))),
    };
    let stopped = LastDeath {
        attempt: 5,
        reason: DeathReason::Unpin,
    };
    let refused = LastDeath {
        attempt: 3,
        reason: DeathReason::DepsFailed,
    };
    assert_eq!(
        serde_json::to_value(refused).unwrap(),
        serde_json::json!({"attempt":3,"reason":"deps-failed"})
    );
    for death in [crashed, stopped, refused] {
        let json = serde_json::to_value(death).expect("the record serializes");
        let back: LastDeath = serde_json::from_value(json).expect("the record parses");
        assert_eq!(back, death, "the round trip preserves the fact");
    }
}

/// The split ownership: the resize is the METADATA's — its own
/// parser takes the new grid and its own voice speaks the boundary
/// (the dim grammar, `resized to R×C` in the boot line's
/// rows×cols order), through BOTH mouths at once: the screen (the
/// dump's source) and the fan-out (the subscribers' feed).
#[test]
fn resize_screen_resizes_and_speaks_the_boundary() {
    let metadata = ProcessMetadata::new(
        &ProcessName::new("svc"),
        HashMap::new(),
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    );
    let mut fanout = metadata.output_tx.subscribe();

    metadata.resize_screen(
        std::num::NonZeroU16::new(30).unwrap(),
        std::num::NonZeroU16::new(100).unwrap(),
    );

    let (rows, cols) = metadata.screen_size();
    assert_eq!((rows, cols), (30, 100), "the parser took the new grid");
    let screen = metadata.screen_dump(false);
    assert!(
        screen.contains("resized to 30×100"),
        "the boundary speaks on the new grid: {screen:?}"
    );
    assert!(
        screen.contains("· [default] ·"),
        "the unselected edge speaks the DEFAULT-PIN preset — no \
             selection was ever set on this metadata, so the boundary \
             cannot name a last selection: {screen:?}"
    );
    let fed = fanout.try_recv().expect("the fan-out heard the boundary");
    assert!(
        String::from_utf8_lossy(fed.as_slice()).contains("resized to 30×100"),
        "the subscribers' feed carries the same line"
    );
}

/// THE SYNC LAW: the view is REPLACED WHOLESALE — the
/// fresh config's presets are the view's presets (dropped names
/// LEAVE, added names are INSTALLED), the role defaults store AS
/// WRITTEN. The diff owns
/// removals and additions at the PROCESS level; within a kept
/// process the view simply speaks the new config's vocabulary.
#[test]
fn the_sync_replaces_the_view_wholesale() {
    let meta = view_metadata(
        vec![("default", "old-default"), ("debug", "old-debug")],
        "default",
        "default",
    );

    meta.sync_config(
        &[
            (
                PresetName::new("default"),
                view_instruction("default", "new-default"),
            ),
            // added: INSTALLED.
            (PresetName::new("tuned"), view_instruction("tuned", "tuned")),
        ]
        .into_iter()
        .collect(),
        &PresetName::new("debug"),
        &PresetName::new("debug"),
        false,
        Vec::new(),
    );

    let names = meta.preset_names();
    assert_eq!(
        names,
        vec![PresetName::new("default"), PresetName::new("tuned")],
        "the view IS the fresh vocabulary: debug left it, tuned joined it"
    );
    assert_eq!(
        meta.preset(&PresetName::new("default")).expect("kept").cmd,
        "new-default",
        "the kept preset's body speaks the new config"
    );
    assert!(
        meta.preset(&PresetName::new("gone")).is_none(),
        "a preset the new config dropped LEAVES the view (no merge-back)"
    );
    let (pin, dep) = meta.default_names();
    assert_eq!(pin.as_str(), "debug", "role defaults store as written");
    assert_eq!(dep.as_str(), "debug");
}

/// A dangling role default (naming an added-only preset the sync
/// dropped) falls back at raise — deterministically, to the
/// alphabetically first preset — instead of panicking on the old
/// "normalize guarantees" assumption.
#[test]
fn a_dangling_role_default_falls_back_at_raise() {
    let meta = view_metadata(
        vec![("zeta", "zeta"), ("alpha", "alpha")],
        "tuned", // added-only: not in the view.
        "tuned",
    );

    let raised = meta.default_pin();
    assert_eq!(
        raised.preset.as_str(),
        "alpha",
        "the fallback is the alphabetically first preset"
    );
    assert_eq!(meta.default_dep().cmd, "alpha");
}

/// THE TEMPO's raise half: `fresh_instruction` re-derives the
/// birth preset's CURRENT view body — the birth capture itself
/// is never re-raised. And the sync never touches the selection:
/// the birth law holds mechanically.
#[test]
fn fresh_instruction_speaks_the_view_and_the_selection_stays_birth() {
    let meta = view_metadata(vec![("default", "old-body")], "default", "default");
    let birth = view_instruction("default", "old-body");
    meta.selection.send_replace(Some(birth.clone()));

    meta.sync_config(
        &[(
            PresetName::new("default"),
            view_instruction("default", "new-body"),
        )]
        .into_iter()
        .collect(),
        &PresetName::new("default"),
        &PresetName::new("default"),
        false,
        Vec::new(),
    );

    let fresh = meta.fresh_instruction(&birth);
    assert_eq!(fresh.cmd, "new-body", "the raise speaks the synced view");
    assert_eq!(
        meta.selection.borrow().as_ref().expect("birth").cmd,
        "old-body",
        "the selection is the birth capture — untouched by the sync"
    );
}

/// THE LANDING RULE's pins: every `rising → alive` write consults the
/// walk's dep set once — a direct dep that died mid-raise marks the
/// fresh body `degraded(dependency)` instead of seeding a stuck
/// `alive` over a dead closure.
#[test]
fn the_alive_landing_reconsults_the_dep_set() {
    let meta = sample_metadata();
    meta.state.send_replace(State::Rising);

    // Healthy closure (empty here): the ordinary landing.
    assert!(super::land_alive(&meta), "the landing writes");
    assert_eq!(*meta.state.borrow(), State::Alive);

    // The re-consult: a dead dep in the CURRENT wiring marks the
    // fresh body — the walk's one consult, the stuck-mark hole closed.
    meta.state.send_replace(State::Rising);
    let (kill_tx, _kill_rx) = tokio::sync::mpsc::unbounded_channel();
    let (dead_tx, _dead_rx) = tokio::sync::watch::channel(State::Crashed(
        crate::entity::instruction::CrashReason::Exited(Some(9)),
    ));
    meta.deps.lock().push(super::DependencyEdge::direct(
        std::sync::Arc::new(ProcessHandle {
            name: ProcessName::new("dep"),
            state: dead_tx,
            pid: AtomicU32::new(0),
            spawned_at_ms: AtomicU64::new(0),
            master: Mutex::new(Some(test_master())),
            kill_tx,
            state_lock: Mutex::new(()),
            probe: Mutex::new(None),
        }),
        false,
    ));
    assert!(super::land_alive(&meta), "the landing writes");
    assert_eq!(
        *meta.state.borrow(),
        State::Degraded(crate::entity::instruction::DegradedReason::Dependency),
        "a dep that died mid-raise marks the fresh body"
    );
}

#[test]
fn the_alive_landing_refuses_every_shape_but_rising() {
    let meta = sample_metadata();
    // Not rising: the verdict writes NOTHING (a rival owns the flow —
    // the claim guard, unchanged by the consult).
    for state in [
        State::Idle,
        State::Alive,
        State::Dying,
        State::Degraded(crate::entity::instruction::DegradedReason::Check),
    ] {
        meta.state.send_replace(state.clone());
        assert!(!super::land_alive(&meta), "{state:?} is not ours to move");
        assert_eq!(*meta.state.borrow(), state, "untouched");
    }
}

#[test]
fn the_alive_landing_ignores_a_degraded_dep() {
    // The structural one-hop law at landing: a dep's degradation is
    // not a death — the fresh body lands `alive`.
    let meta = sample_metadata();
    meta.state.send_replace(State::Rising);
    let (degraded_tx, _rx) = tokio::sync::watch::channel(State::Degraded(
        crate::entity::instruction::DegradedReason::Dependency,
    ));
    let (kill_tx, _kill_rx) = tokio::sync::mpsc::unbounded_channel();
    meta.deps.lock().push(super::DependencyEdge::direct(
        std::sync::Arc::new(ProcessHandle {
            name: ProcessName::new("dep"),
            state: degraded_tx,
            pid: AtomicU32::new(0),
            spawned_at_ms: AtomicU64::new(0),
            master: Mutex::new(Some(test_master())),
            kill_tx,
            state_lock: Mutex::new(()),
            probe: Mutex::new(None),
        }),
        false,
    ));
    assert!(super::land_alive(&meta));
    assert_eq!(*meta.state.borrow(), State::Alive);
}
