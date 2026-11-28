//! The entity maps (§6): every configured process's catalog entry, the
//! daemon-wide lifecycle event hub, and — since phase 9 — the on-demand
//! handle map plus the summon path that raises a single process. Phase 10
//! completes the grimoire: the pin vec (`PinnedRoot`), the gated
//! topological spawn over dependency closures, and the prune cascade.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Weak;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread;

use parking_lot::RwLock;
use tokio::sync::broadcast;

use crate::config::EffectiveServer;
use crate::config::ResolvedConfig;
use crate::entity::ProcessHandle;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::entity::WatchEvent;
use crate::error::spawn::GateSnafu;
use crate::error::spawn::SpawnError;
use crate::error::spawn::UnknownSnafu;
use crate::supervisor::spawn::RaiseReason;
use crate::wire::LifecycleEvent;

/// tokio broadcast capacity of the daemon-wide lifecycle stream (§16's
/// bounded-memory rule, same spirit as the per-process output capacity).
/// A lagged subscriber misses events; the resync path is `GET /processes`.
const EVENT_CAPACITY: usize = 1024;

/// One summon's result: the handle (alive or corpse — the caller keeps it)
/// plus whether the attempt actually executed. `outcome: Err` means the
/// process is `Crashed(SpawnFailed)` with the wreckage on record.
pub struct Summoned {
    pub handle: Arc<ProcessHandle>,
    pub outcome: Result<(), SpawnError>,
}

/// The daemon's entity maps. `metadata` is the catalog: EVERY configured
/// process, present regardless of run state, `Arc`-shared with SSE handlers
/// (and pump & watcher threads). Metadata never holds handle Arcs — no
/// reference cycles (§6); aliveness is a weak-ref upgrade.
pub struct Grimoire {
    /// Catalog keyed by name; iteration feeds `/processes` (stable
    /// client-visible ordering comes from the handler's sort).
    pub metadata: HashMap<ProcessName, Arc<ProcessMetadata>>,
    /// Summoned entities: entries created ON DEMAND at the first spawn
    /// attempt — the handle means "has been started" (success or not,
    /// pinned or as a dependency). Weak refs only: no strong Arc ⇒ dead or
    /// dying (§6). Phase 10's pins live alongside as the strong refs.
    /// `pub`: the server's in-process tests build bare grimoires.
    pub handles: RwLock<HashMap<ProcessName, Weak<ProcessHandle>>>,
    /// The lifecycle hub every `/sse/events` subscriber fans out from.
    /// Daemon-lifetime constant — like a process's output channel, it never
    /// resets.
    pub events: broadcast::Sender<LifecycleEvent>,
}

impl Grimoire {
    /// Build the catalog from a validated config (§5: eager allocation) and
    /// open the lifecycle hub. Screens take the layered `[server]` geometry.
    pub fn from_resolved(resolved: &ResolvedConfig, server: &EffectiveServer) -> Self {
        let mut metadata = HashMap::new();
        for (name, node) in &resolved.processes {
            metadata.insert(
                name.clone(),
                Arc::new(ProcessMetadata::new(
                    node.presets.clone().into_iter().collect(),
                    node.default_pin_preset.clone(),
                    node.default_dep_preset.clone(),
                    server.rows,
                    server.cols,
                    usize::try_from(server.scrollback)
                        .expect("u32 scrollback fits usize on every unix target"),
                )),
            );
        }
        Self {
            metadata,
            handles: RwLock::new(HashMap::new()),
            events: broadcast::channel(EVENT_CAPACITY).0,
        }
    }

    /// Look up a catalog entry by name — the SSE/output handlers' 404 line.
    pub fn metadata(&self, name: &ProcessName) -> Option<Arc<ProcessMetadata>> {
        self.metadata.get(name).cloned()
    }

    /// Whether a pin holds this process. Phase 10 replaces this stub with
    /// the real pins-vec lookup; until then nothing is ever pinned.
    pub fn is_pinned(&self, _name: &ProcessName) -> bool {
        false
    }

    /// The live instantiation of a process, if one exists — the §6 weak-ref
    /// upgrade. `None` ⇒ `Idle`/`Banished`: metadata-only, no threads.
    pub fn handle(&self, name: &ProcessName) -> Option<Arc<ProcessHandle>> {
        let weak = self.handles.read().get(name).cloned()?;
        weak.upgrade()
    }

    /// Raise ONE process with the given instruction — the §7 lifecycle:
    /// whitelist claim (`Idle`/`Banished` only, atomically — concurrent
    /// summons see the other's `Summoning` and are refused), selection
    /// populated strictly before spawning, `Rising` while the attempt
    /// executes, then `Alive` (or `Crashed(SpawnFailed)` — the corpse
    /// handle stays for a phase-10 revive).
    ///
    /// `Err` = the gate refused (or the name is unknown) — no handle was
    /// created. `Ok` hands back the handle ALWAYS: the CALLER is the
    /// keeper, alive or corpse — that strong Arc is the keep-alive of
    /// phase 9's dev trigger, and phase 10's pin does the same. Drop it
    /// and the §6 Drop machinery tears the process down. Whether the
    /// attempt actually ran is [`Summoned::outcome`].
    pub fn summon(
        &self,
        name: &ProcessName,
        instruction: ProcessInstruction,
        reason: RaiseReason,
    ) -> Result<Summoned, SpawnError> {
        let meta = self
            .metadata(name)
            .ok_or_else(|| UnknownSnafu { name: name.clone() }.build())?;

        // §7 whitelist: spawn from `Idle`/`Banished`, as ONE atomic step
        // under the watch's internal lock (read old + place `Summoning`).
        let mut claimed = false;
        meta.state.send_modify(|state| {
            if matches!(state, State::Idle | State::Banished) {
                *state = State::Summoning;
                claimed = true;
            }
        });
        if !claimed {
            return GateSnafu {
                name: name.clone(),
                state: *meta.state.borrow(),
            }
            .fail();
        }

        // Selection strictly before any spawning begins (§6): clients can
        // already see what this node WILL run. The selection relay makes
        // it an SSE event.
        meta.selection.send_replace(Some(instruction.clone()));

        // The attempt executes.
        meta.state.send_replace(State::Rising);

        // §6: the handle means "has been started" — success or not. The
        // watcher starts parked; the `Adopt` (or its absence, for a failed
        // raise) decides the rest.
        let (kill_tx, kill_rx) = mpsc::channel();
        let handle = Arc::new(ProcessHandle {
            name: name.clone(),
            state: meta.state.clone(),
            pid: AtomicU32::new(0),
            spawned_at_ms: AtomicU64::new(0),
            master: parking_lot::Mutex::new(None),
            kill_tx,
            watcher: {
                let name = name.clone();
                let meta = Arc::clone(&meta);
                thread::Builder::new()
                    .name(format!("watcher:{name}"))
                    .spawn(move || crate::supervisor::watcher::run(name, meta, kill_rx))
                    .expect("spawn the watcher thread")
            },
            deps: Vec::new(),
            state_lock: parking_lot::Mutex::new(()),
        });
        self.handles
            .write()
            .insert(name.clone(), Arc::downgrade(&handle));

        // Attempt numbering: restarts counts completed attempts beyond the
        // first (§11), so this attempt is restarts + 1 — and every attempt
        // beyond the first bumps the counter once it is truly running.
        let attempt = meta.restarts.load(Ordering::Relaxed) + 1;

        match crate::supervisor::spawn::raise(name, &meta, &instruction, attempt, reason) {
            Ok(raised) => {
                *handle.master.lock() = Some(raised.master);
                handle.pid.store(raised.pid, Ordering::Release);
                handle.spawned_at_ms.store(
                    crate::util::time::epoch_ms(jiff::Timestamp::now()).unwrap_or(0),
                    Ordering::Release,
                );
                if attempt > 1 {
                    meta.restarts.fetch_add(1, Ordering::Relaxed);
                }
                // The watcher owns the attempt before the world hears Alive.
                let _ = handle.kill_tx.send(WatchEvent::Adopt {
                    child: raised.child,
                    pump: raised.pump,
                });
                meta.state.send_replace(State::Alive);
                tracing::info!(%name, pid = raised.pid, attempt, "the spirit rises");
                Ok(Summoned {
                    handle,
                    outcome: Ok(()),
                })
            }
            Err(err) => {
                // The corpse stays: handle + parked watcher + selection on
                // record, exactly what a phase-10 revive needs — and the
                // caller keeps the strong ref.
                meta.state
                    .send_replace(State::Crashed(crate::entity::CrashReason::SpawnFailed));
                tracing::warn!(%name, error = %err, "the summoning failed");
                Ok(Summoned {
                    handle,
                    outcome: Err(err),
                })
            }
        }
    }

    /// Spawn the per-process tasks that relay watch changes into the
    /// lifecycle hub — BOTH watches (state + selection, §6: selection
    /// changes fan out as SSE events). Called once at boot (async context —
    /// the tasks need the runtime). The supervisor never needs the events
    /// sender for changes: it moves the watch, the relay broadcasts.
    /// Sender-dropped (`Closed`) means the daemon is dying and the task
    /// winds down.
    pub fn relay_state_changes(self: &Arc<Self>) {
        for (name, meta) in &self.metadata {
            let mut state_rx = meta.state.subscribe();
            let events = self.events.clone();
            let state_name = name.clone();
            tokio::spawn(async move {
                loop {
                    if state_rx.changed().await.is_err() {
                        break;
                    }
                    let state = *state_rx.borrow_and_update();
                    let _ = events.send(LifecycleEvent::State {
                        name: state_name.clone(),
                        state,
                    });
                }
            });

            let mut selection_rx = meta.selection.subscribe();
            let events = self.events.clone();
            let selection_name = name.clone();
            tokio::spawn(async move {
                loop {
                    if selection_rx.changed().await.is_err() {
                        break;
                    }
                    let preset = selection_rx
                        .borrow_and_update()
                        .as_ref()
                        .map(|i| i.preset.clone());
                    let _ = events.send(LifecycleEvent::Selection {
                        name: selection_name.clone(),
                        preset,
                    });
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU16;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;
    use std::time::Instant;

    use super::Grimoire;
    use crate::config::EffectiveServer;
    use crate::config::normalize;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::error::spawn::SpawnError;
    use crate::supervisor::spawn::RaiseReason;
    use crate::wire::LifecycleEvent;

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
            scrollback: 1000,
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

    fn wait_for(mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if predicate() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("predicate never held within 3s");
    }

    /// The default-pin instruction for a process, cloned off its catalog.
    fn pin_instruction(grimoire: &Grimoire, name: &str) -> crate::entity::ProcessInstruction {
        let meta = grimoire
            .metadata(&ProcessName::new(name))
            .expect("configured");
        let default = meta.default_pin_preset.clone();
        meta.presets
            .get(&default)
            .expect("catalog complete")
            .clone()
    }

    #[test]
    fn the_catalog_is_built_eagerly_from_the_resolved_config() {
        let grimoire = grimoire_from_yaml(TWO_PROCESSES);

        assert_eq!(
            grimoire.metadata.len(),
            2,
            "every configured process, spawned or not"
        );
        let api = grimoire
            .metadata
            .get(&ProcessName::new("api"))
            .expect("api cataloged");
        assert_eq!(*api.state.borrow(), State::Idle, "born idle");
        assert_eq!(api.presets.len(), 2, "full preset catalog on the node");
        assert_eq!(
            api.default_pin_preset.as_str(),
            "production",
            "first-in-list default"
        );
        assert_eq!(api.default_dep_preset.as_str(), "production");
        assert_eq!(
            api.screen.lock().screen().size(),
            (NonZeroU16::new(24).unwrap(), NonZeroU16::new(80).unwrap()),
            "screen geometry from the layered [server]"
        );
        assert!(
            grimoire.handle(&ProcessName::new("api")).is_none(),
            "no handle before the first attempt"
        );
    }

    #[tokio::test]
    async fn summon_walks_the_lifecycle_and_lands_alive() {
        // A real child that outlives the test body until its keeper drops
        // it — the summon's returned Arc is the keep-alive.
        let grimoire = Arc::new(grimoire_from_yaml(
            "processes:\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
        ));
        let mut events = grimoire.events.subscribe();
        grimoire.relay_state_changes();
        // Let the relay tasks reach their first poll — a summon runs
        // synchronously and would otherwise collapse the whole walk into
        // one watch value before any relay is watching (watch keeps only
        // the latest value).
        tokio::time::sleep(Duration::from_millis(50)).await;

        let name = ProcessName::new("sleeper");
        let summoned = grimoire
            .summon(
                &name,
                pin_instruction(&grimoire, "sleeper"),
                RaiseReason::Spawn,
            )
            .expect("the summon succeeds");
        let handle = summoned.handle;
        summoned.outcome.expect("the attempt ran");

        assert_eq!(*handle.state.borrow(), State::Alive);
        assert!(
            handle.pid.load(std::sync::atomic::Ordering::Acquire) > 0,
            "pid recorded"
        );
        assert!(
            handle
                .spawned_at_ms
                .load(std::sync::atomic::Ordering::Acquire)
                > 0,
            "spawn instant recorded"
        );
        assert!(
            grimoire.handle(&name).is_some(),
            "the weak upgrade now lands"
        );
        assert!(
            handle.master.lock().is_some(),
            "the live attempt owns its pty"
        );
        assert_eq!(
            meta_state(&grimoire, &name),
            State::Alive,
            "the handle's channel IS the metadata channel"
        );

        // The selection watch carries the instruction.
        let meta = grimoire.metadata(&name).expect("configured");
        assert!(
            meta.selection.borrow().is_some(),
            "selected before spawning"
        );

        // The SSE fan-out saw the walk's OUTCOME. Note what watch CAN
        // guarantee: latest-value semantics — a synchronous Idle→Summoning
        // →Rising→Alive walk collapses into one version bump, so the relay
        // (even mid-poll) reports the final state plus the selection, and
        // intermediate states may legitimately coalesce away. Clients
        // resync on gaps via GET /processes (§11's notification-stream
        // contract; these asserts pin the guaranteed floor, not the best
        // case). The relay tasks live on the tokio runtime, so the wait
        // must be async (std sleeps would starve the executor).
        let mut seen = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while seen.len() < 2 && Instant::now() < deadline {
            if let Ok(event) = events.try_recv() {
                seen.push(event);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let states: Vec<_> = seen
            .iter()
            .filter_map(|event| match event {
                LifecycleEvent::State { state, .. } => Some(*state),
                _ => None,
            })
            .collect();
        assert!(
            states.contains(&State::Alive),
            "the final state is always delivered: {states:?}"
        );
        assert!(
            seen.iter().any(|event| matches!(
                event,
                LifecycleEvent::Selection {
                    preset: Some(_),
                    ..
                }
            )),
            "selection fan-out carries the preset: {seen:?}"
        );
    }

    fn meta_state(grimoire: &Grimoire, name: &ProcessName) -> State {
        *grimoire.metadata(name).expect("configured").state.borrow()
    }

    #[tokio::test]
    async fn dropping_the_keep_alive_runs_the_whole_death_path() {
        let grimoire = Arc::new(grimoire_from_yaml(
            "processes:\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
        ));
        grimoire.relay_state_changes();
        let name = ProcessName::new("sleeper");
        let handle = grimoire
            .summon(
                &name,
                pin_instruction(&grimoire, "sleeper"),
                RaiseReason::Spawn,
            )
            .expect("the summon succeeds");
        wait_for(|| meta_state(&grimoire, &name) == State::Alive);

        // The pin goes away: §6 Drop → Dying claim → watcher ladder →
        // Banished → the upgrade fails the moment the last strong ref goes.
        let pid = handle.handle.pid.load(std::sync::atomic::Ordering::Acquire);
        drop(handle);
        wait_for(|| meta_state(&grimoire, &name) == State::Banished);

        // The child really died AND was reaped: kill(pid, 0) answers ESRCH
        // only once the watcher's reap removed the zombie (macOS has no
        // /proc to probe).
        wait_for(|| !crate::util::signal::pid_alive(pid));
    }

    #[tokio::test]
    async fn a_second_summon_while_alive_is_refused_by_the_gate() {
        let grimoire = Arc::new(grimoire_from_yaml(
            "processes:\n  - name: sleeper\n    cmd: /bin/sh\n    args: [-c, 'sleep 30']\n",
        ));
        let name = ProcessName::new("sleeper");
        let keeper = grimoire
            .summon(
                &name,
                pin_instruction(&grimoire, "sleeper"),
                RaiseReason::Spawn,
            )
            .expect("first summon");
        keeper.outcome.expect("the attempt ran");
        wait_for(|| meta_state(&grimoire, &name) == State::Alive);

        let err = match grimoire.summon(
            &name,
            pin_instruction(&grimoire, "sleeper"),
            RaiseReason::Spawn,
        ) {
            Err(err) => err,
            Ok(_) => panic!("the gate must refuse a second summon"),
        };
        assert!(matches!(err, SpawnError::Gate { .. }), "{err:?}");
        assert!(err.to_string().contains("Alive"), "{err}");
    }

    #[tokio::test]
    async fn a_failed_spawn_leaves_a_crashed_corpse_and_a_gate_blocked_state() {
        let grimoire = Arc::new(grimoire_from_yaml(
            "processes:\n  - name: ghost\n    cmd: /definitely/not/executable\n",
        ));
        let name = ProcessName::new("ghost");
        let summoned = grimoire
            .summon(
                &name,
                pin_instruction(&grimoire, "ghost"),
                RaiseReason::Spawn,
            )
            .expect("the corpse handle still comes back");
        let err = summoned
            .outcome
            .expect_err("exec of a nonexistent binary must fail");
        assert!(matches!(err, SpawnError::Exec { .. }), "{err:?}");
        let _keeper = summoned.handle;

        assert_eq!(
            meta_state(&grimoire, &name),
            State::Crashed(crate::entity::CrashReason::SpawnFailed),
            "the wreckage is marked for action"
        );
        assert!(
            grimoire.handle(&name).is_some(),
            "the corpse handle stays for a revive"
        );
        let meta = grimoire.metadata(&name).expect("configured");
        assert!(
            meta.selection.borrow().is_some(),
            "the restart target is retained"
        );
    }

    #[test]
    fn an_unknown_process_cannot_be_summoned() {
        let grimoire = grimoire_from_yaml(TWO_PROCESSES);
        let err = match grimoire.summon(
            &ProcessName::new("ghost"),
            pin_instruction(&grimoire, "postgres"),
            RaiseReason::Spawn,
        ) {
            Err(err) => err,
            Ok(_) => panic!("unknown names are refused"),
        };
        assert!(matches!(err, SpawnError::Unknown { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn the_relay_broadcasts_state_changes_and_only_changes() {
        let grimoire = Arc::new(grimoire_from_yaml(TWO_PROCESSES));
        let mut events = grimoire.events.subscribe();
        grimoire.relay_state_changes();

        let api = grimoire
            .metadata
            .get(&ProcessName::new("api"))
            .expect("api cataloged");

        // No initial event: states arrive via GET /processes; the relay
        // forwards changes only.
        // (The relay task races its first poll; give it a beat to start.)
        tokio::time::sleep(Duration::from_millis(10)).await;
        api.state.send_replace(State::Summoning);
        tokio::time::sleep(Duration::from_millis(10)).await;
        let first = events.try_recv().expect("state change relayed");
        assert_eq!(
            first,
            LifecycleEvent::State {
                name: ProcessName::new("api"),
                state: State::Summoning,
            }
        );

        api.state.send_replace(State::Alive);
        tokio::time::sleep(Duration::from_millis(10)).await;
        let second = events.try_recv().expect("second change relayed");
        assert_eq!(
            second,
            LifecycleEvent::State {
                name: ProcessName::new("api"),
                state: State::Alive,
            }
        );
        assert!(
            events.try_recv().is_err(),
            "no phantom events — one broadcast per change"
        );
    }
}
