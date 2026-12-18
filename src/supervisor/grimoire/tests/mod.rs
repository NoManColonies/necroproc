use std::collections::HashMap;
use std::num::NonZeroU16;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use super::Grimoire;
use super::RestartPlan;
use super::restart::claim_retry;
use super::snapshot::tmp_sibling;
use super::snapshot::wrap_stamp_row;
use crate::config::EffectiveServer;
use crate::config::normalize;
use crate::entity::CrashReason;
use crate::entity::PresetName;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::forest::ForestError;
use crate::error::spawn::SpawnError;
use crate::supervisor::spawn::RaiseReason;
use crate::wire::LifecycleEvent;

mod apply;
mod at_rest;
mod catalog;
mod cyclic;
mod deferred;
mod pin;
mod raise_tokens;
mod restart;
mod seats;
mod snapshot;
mod summon;
mod swap;

const TWO_PROCESSES: &str = "
processes:
  - name: postgres
    cmd: postgres
  - name: api
    presets:
      - name: production
        cmd: node
        args: [server.js]
        depends_on: [postgres]
      - name: debug
        cmd: node
        args: [--verbose]
        depends_on: [postgres]
";

fn grimoire_from_yaml(yaml: &str) -> Grimoire {
    let loaded = crate::config::load(&write_temp(yaml)).expect("load");
    let resolved = normalize(loaded, &crate::util::paths::home_dir()).expect("normalize");
    let server = EffectiveServer {
        socket: Path::new("/tmp/unused.sock").to_path_buf(),
        rows: NonZeroU16::new(24).unwrap(),
        cols: NonZeroU16::new(80).unwrap(),
        scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    };
    Grimoire::from_resolved(&resolved, &server)
}

/// Unique temp config per call: a fixed name truncates under a
/// concurrent reader (empty file → empty grimoire → mysterious
/// assertion).
fn write_temp(yaml: &str) -> std::path::PathBuf {
    static FILE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = FILE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "necroproc-grimoire-{}-{seq}.yaml",
        std::process::id()
    ));
    std::fs::write(&path, yaml).expect("write the temp config");
    path
}

/// The apply's payload, built the way the ledger builds it: the
/// same loaders, a fresh yaml text.
fn resolved_from_yaml(yaml: &str) -> crate::config::ResolvedConfig {
    let loaded = crate::config::load(&write_temp(yaml)).expect("load");
    normalize(loaded, &crate::util::paths::home_dir()).expect("normalize")
}

/// The async wait — the only one: the watchdog drives are runtime
/// tasks now, so a std sleep here would starve the current-thread
/// executor and the predicate could never be observed.
async fn wait_for_named(what: &str, mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if predicate() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{what}: predicate never held within 3s");
}

#[allow(dead_code, unused_mut)]
async fn wait_for(mut predicate: impl FnMut() -> bool) {
    wait_for_named("a wait", predicate).await;
}

/// The default-pin instruction for a process, cloned off its catalog.
fn pin_instruction(grimoire: &Grimoire, name: &str) -> crate::entity::ProcessInstruction {
    let meta = grimoire
        .metadata(&ProcessName::new(name))
        .expect("configured");
    meta.preset(&meta.default_pin_name())
        .expect("catalog complete")
}

fn meta_state(grimoire: &Grimoire, name: &ProcessName) -> State {
    grimoire
        .metadata(name)
        .expect("configured")
        .state
        .borrow()
        .clone()
}

/// The str-keyed variant the forest tests use.
fn state_of(grimoire: &Grimoire, name: &str) -> State {
    meta_state(grimoire, &ProcessName::new(name))
}

// ---- Pin & forest ----

/// The pin-flow config: api's production preset needs postgres; its
/// debug preset needs redis instead. All children are real /bin/sh
/// sleepers (real PTYs, real watchers — the no-fakes rule of
/// docs/development.md).
const FOREST: &str = "
processes:
  - name: postgres
    cmd: /bin/sh
    args: [-c, 'sleep 30']
  - name: redis
    cmd: /bin/sh
    args: [-c, 'sleep 30']
  - name: api
    presets:
      - name: production
        cmd: /bin/sh
        args: [-c, 'sleep 30']
        depends_on: [postgres]
      - name: debug
        cmd: /bin/sh
        args: [-c, 'sleep 30']
        depends_on: [redis]
";

const GATE: Duration = Duration::from_secs(3);

fn spawn_at(grimoire: &Grimoire, name: &str) -> u64 {
    grimoire
        .handle(&ProcessName::new(name))
        .expect("handle exists")
        .spawned_at_ms
        .load(std::sync::atomic::Ordering::Acquire)
}

fn pid_of(grimoire: &Grimoire, name: &str) -> u32 {
    grimoire
        .handle(&ProcessName::new(name))
        .expect("handle exists")
        .pid
        .load(std::sync::atomic::Ordering::Acquire)
}
