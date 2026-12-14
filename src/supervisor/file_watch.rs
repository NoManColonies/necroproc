//! The per-process file watcher: the
//! process's `env_file` paths — process-level and across its presets —
//! join the watched set, and so do its `watchs` paths (process-level ⊕
//! the SELECTED preset's). One watcher task per HANDLE (the supervision
//! family's shape), classifying every settled change by the restart
//! classification.
//!
//! The rules the watch obeys:
//!
//! - RESOLVED PATHS, RE-RESOLVED: env_file and watchs paths are
//!   env-resolvable, so the watcher watches the EXPANDED
//!   paths — never a literal `$VAR` (an unresolvable one simply
//!   contributes nothing). A config apply that changes the expansion
//!   inputs can move a resolved path: the apply's classification
//!   already restarts the attempt for the env's own change, and the
//!   view's generation tick
//!   (bumped by every `sync_config`) tells this watcher to re-derive
//!   the watch list onto the newly resolved set — for the
//!   watchs family a field edit is config sync only, the attempt
//!   untouched.
//! - TWO FAMILIES, TWO SCOPING LAWS: env_file paths sit watched
//!   across ALL presets (env resolution is at-spawn, so the
//!   classification decides at event time which preset a change
//!   feeds — and a later swap makes an unselected feeder live);
//!   watchs paths follow the SELECTION — the effective set is
//!   process-level ⊕ the selected preset's, an unselected preset's
//!   list watches nothing, and a preset swap (the selection's move)
//!   re-targets the watcher onto the new selection's set.
//! - THE CLASSIFICATION, VERBATIM, per family: an env_file
//!   change restarts when the file feeds the running attempt's own
//!   BIRTH instruction (the files it actually read at raise); a
//!   watchs change restarts when the path is in the SELECTED preset's
//!   CURRENT declaration — the view's vocabulary, not the birth
//!   snapshot's, because a field edit re-targets without a restart
//!   and the fresh declaration watches from now on. Either way the
//!   voice is the same `file-change` family; a file feeding only
//!   UNSELECTED presets does nothing — the next swap or summon reads
//!   it naturally.
//! - THE TEMPO: the fresh attempt re-reads its env files at
//!   raise (env resolution is spawn-time) and re-execs fresh code for
//!   the watchs family, so new state flows with no further machinery;
//!   the retiring attempt dies under the grace it was born under,
//!   writes no death banner, and records nothing in `LastDeath` — the
//!   `(file-change)` raise banner IS the boundary.
//! - ONE EDIT = ONE CLASSIFICATION: editors write through rename-over
//!   and in pieces — the parent directory is watched alongside each
//!   file and the debounce settles the storm (the config watcher's
//!   law, shared window).
//! - THE CONTENT DIGEST (the config watcher's no-op law, at the
//!   per-process scale): an event is only a CHANGE when the file's
//!   digest moved since the watcher last looked. The debouncer's
//!   first settled batch can carry SETUP-ERA events (the backend's
//!   since-window replays them, late under load) — a replay names a
//!   file whose content is exactly what the watcher seeded, so it
//!   classifies nothing, as does a no-op rewrite. One edit = one
//!   restart, whatever the event storm looks like.
//! - THE HANDLE'S LIFE IS THE WATCHER'S LIFE: born at the construct
//!   (the first raise — beside the child watchdog thread, holding the
//!   metadata and the registry exactly as it does), retired at
//!   `Banished` (the probes' law — every death path lands there, the
//!   Kill and Cleanup arms both converge on `banish`). A corpse keeps
//!   its watcher (the revive needs it); an Idle node that was never
//!   raised has no watcher and needs none — the classification only
//!   ever acts on a RUNNING process.
//! - THE FAILURE POSTURE: a DELETED or unreadable watched file is not
//!   an event the watcher acts on — the digest gate reads `None` for
//!   it, so the failure surfaces only when it matters, at the
//!   next raise, through the existing spawn-failure family (an
//!   `env_file`'s case) or never (a `watchs` path is no input at
//!   spawn — its absence is just nothing watched). The watcher never
//!   crashes the daemon over a missing file.
//! - WATCHING IS ROBUSTNESS, NOT LIVENESS: a watcher that cannot
//!   start warns and the daemon runs on (the config watcher's law).

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use notify_debouncer_full::DebounceEventResult;
use notify_debouncer_full::Debouncer;
use notify_debouncer_full::notify::RecursiveMode;
use tokio::sync::mpsc;

use crate::config::read_env_file;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::supervisor::Grimoire;
use crate::supervisor::spawn::expand_and_anchor;
use crate::supervisor::spawn::expand_env_map;

/// The debounce window: an edit batch counts as settled after this
/// much quiet. Editors write in pieces and through rename-over — the
/// parent-dir watch plus this window fold the storm into one observe
/// (one edit = one classification), and rapid successive edits land
/// ONE restart.
const DEBOUNCE: Duration = Duration::from_millis(250);

/// One turn of the task's loop: a settled debouncer batch, or a
/// re-derive nudge — the view's generation tick (every apply's sync)
/// or the selection's move (a preset swap re-targets the watcher; a
/// plain respawn's replace is a no-op under the set-moved guard).
enum Tick {
    Batch(DebounceEventResult),
    Rescan,
}

/// The watcher task's body: one per HANDLE, spawned at the construct
/// beside the child watchdog thread (the supervision family's shape:
/// one per handle, born at the first raise, holding the metadata and
/// the registry exactly as the watchdog does). It retires like the
/// healthcheck probes do — on the shared state watchable, `Banished`
/// ends it (every death path lands there; a corpse keeps its watcher,
/// the revive needs it) — so no abort lever exists to forget. Parks on
/// the debouncer's settled batches, the view's generation tick, and
/// the state watchable.
pub(super) async fn run(
    grimoire: Arc<Grimoire>,
    name: crate::entity::ProcessName,
    meta: Arc<ProcessMetadata>,
) {
    let (batch_tx, mut batch_rx) = mpsc::unbounded_channel::<DebounceEventResult>();
    // The handler half: the debouncer's own thread forwards settled
    // batches into the tokio channel (the config watcher's shape).
    let mut debouncer = match notify_debouncer_full::new_debouncer(DEBOUNCE, None, batch_tx) {
        Ok(debouncer) => debouncer,
        Err(error) => {
            tracing::warn!(
                process = %name.as_str(),
                error = %error,
                "the file watcher could not start — file changes will not \
                 restart this process; the daemon runs on"
            );
            return;
        }
    };

    // The daemon env is the resolution's base — the same base the
    // spawn path uses (shell-faithful `PWD` included). Read once: the
    // DAEMON's env does not change while it runs (a config apply cannot
    // rewrite it; only a daemon restart does, and that rebuilds every
    // watcher too).
    let daemon_env = crate::supervisor::spawn::daemon_env();
    let mut watched = watch_set(&meta, &daemon_env);
    attach(&mut debouncer, &watched);
    // THE SEED: what each watched path reads NOW. Every later event
    // compares against this — a digest that has not moved is a replay
    // or a no-op write, never a change.
    let mut seen: HashMap<PathBuf, Option<u64>> = watched
        .iter()
        .map(|path| (path.clone(), digest_of(path)))
        .collect();

    let mut generation = meta.watch_generation.subscribe();
    // The selection watchable — the PRESET-SWAP arm: the effective
    // watchs set follows the selection, so the selection's move (a
    // swap's announce, or any raise walk's birth capture) re-derives
    // the watch list onto the new selection's set.
    let mut selection = meta.selection.subscribe();
    // The state watchable — the retirement arm's source (the probes'
    // law) and nothing else: the classification reads liveness fresh
    // per event through the metadata.
    let mut state = meta.state.subscribe();
    loop {
        enum Flow {
            Tick(Tick),
            Retire,
        }
        let flow = tokio::select! {
            batch = batch_rx.recv() => match batch {
                Some(result) => Flow::Tick(Tick::Batch(result)),
                // The sender half lives in the debouncer below —
                // unreachable while this task runs; a closed channel
                // ends the watch.
                None => Flow::Retire,
            },
            _ = generation.changed() => Flow::Tick(Tick::Rescan),
            // THE SELECTION ARM: a preset swap moved the selection —
            // the new selection's watchs take over (the set-moved
            // guard below keeps an unchanged set's digests).
            _ = selection.changed() => Flow::Tick(Tick::Rescan),
            // THE RETIREMENT ARM (the probes' law): the handle's
            // death is `Banished` — every path there lands it (the
            // Kill and Cleanup arms converge on `banish`). Any other
            // stroke — a claim, a crash, a revive — is glanced at and
            // kept: the watcher's life is the handle's, corpses
            // included.
            changed = state.changed() => match changed {
                Ok(_) => {
                    if matches!(
                        *state.borrow_and_update(),
                        crate::entity::State::Banished
                    ) {
                        Flow::Retire
                    } else {
                        continue;
                    }
                }
                // The channel closed: the metadata is gone — defensive
                // (this task holds a strong ref, so this arm is a
                // belt-and-braces shape, not a reachable one).
                Err(_) => Flow::Retire,
            },
        };
        let tick = match flow {
            Flow::Tick(tick) => tick,
            Flow::Retire => {
                tracing::debug!(process = %name.as_str(), "the handle was laid to rest — the file watcher retires");
                break;
            }
        };
        match tick {
            Tick::Rescan => {
                // The apply synced the view or the selection moved:
                // the resolved set may have moved (an env change
                // re-expands the paths; a swap or a `watchs` field
                // edit re-targets the selected set). Wholesale
                // re-attach — unwatch everything, watch the fresh
                // set. An unchanged set costs one resolution and
                // keeps its digests (edits that settled during the
                // apply stay classifiable).
                let fresh = watch_set(&meta, &daemon_env);
                if fresh != watched {
                    detach(&mut debouncer, &watched);
                    attach(&mut debouncer, &fresh);
                    watched = fresh;
                    seen = watched
                        .iter()
                        .map(|path| (path.clone(), digest_of(path)))
                        .collect();
                }
            }
            Tick::Batch(Ok(batch)) => {
                if let Some(path) = touched(&batch, &watched) {
                    // THE DIGEST GATE: the event speaks a change only
                    // when the content moved since the last look. The
                    // digest records regardless of the classification
                    // outcome (an unselected feeder's change is SEEN
                    // even though nothing restarts).
                    let current = digest_of(&path);
                    if seen.get(&path).copied() != Some(current) {
                        seen.insert(path.clone(), current);
                        if current.is_some() && restart_warranted(&meta, &daemon_env, &path) {
                            tracing::info!(
                                process = %name.as_str(),
                                file = %path.display(),
                                "a watched file feeding the running \
                                 selection changed — restarting in place"
                            );
                            // DETACHED (the batch rite's law): the
                            // restart is its own task — aborting this
                            // watcher mid-walk must never cut a
                            // retire-and-raise in half, and the claim
                            // serializes against any rival rite.
                            let walker = Arc::clone(&grimoire);
                            let walk_name = name.clone();
                            tokio::spawn(async move {
                                if let Err(error) = walker.restart_for_file(&walk_name) {
                                    tracing::warn!(
                                        process = %walk_name.as_str(),
                                        error = %error,
                                        "the file-change restart refused"
                                    );
                                }
                            });
                        }
                    }
                }
            }
            Tick::Batch(Err(errors)) => {
                for error in errors {
                    tracing::warn!(
                        process = %name.as_str(),
                        error = %error,
                        "the file watcher stumbled; a change may be missed"
                    );
                }
            }
        }
    }
}

/// The content digest of one file — `None` when it cannot be read
/// (absent or unreadable: the failure posture's look).
fn digest_of(path: &std::path::Path) -> Option<u64> {
    let bytes = std::fs::read(path).ok()?;
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    Some(hasher.finish())
}

/// Watch every file and (for rename-over saves) every parent
/// directory. Failures warn — watching is robustness, not liveness.
fn attach<W: notify_debouncer_full::notify::Watcher, C: notify_debouncer_full::FileIdCache>(
    debouncer: &mut Debouncer<W, C>,
    watched: &[PathBuf],
) {
    for path in watched {
        if let Err(error) = debouncer.watch(path, RecursiveMode::NonRecursive) {
            tracing::warn!(
                file = %path.display(),
                error = %error,
                "the file itself could not be watched; the daemon runs on"
            );
        }
    }
    for dir in parent_dirs(watched) {
        if let Err(error) = debouncer.watch(&dir, RecursiveMode::NonRecursive) {
            tracing::warn!(
                dir = %dir.display(),
                error = %error,
                "the file's directory could not be watched — rename-over \
                 saves may be missed; the daemon runs on"
            );
        }
    }
}

/// Drop the whole watch set (the rescan's wholesale re-attach).
fn detach<W: notify_debouncer_full::notify::Watcher, C: notify_debouncer_full::FileIdCache>(
    debouncer: &mut Debouncer<W, C>,
    watched: &[PathBuf],
) {
    for path in watched {
        let _ = debouncer.unwatch(path);
    }
    for dir in parent_dirs(watched) {
        let _ = debouncer.unwatch(&dir);
    }
}

/// The unique parent directories of a watch set — one watch per dir
/// however many files share it.
fn parent_dirs(watched: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = watched
        .iter()
        .filter_map(|path| path.parent().map(|dir| dir.to_path_buf()))
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

/// Does this settled batch speak a WATCHED file (not a sibling)?
/// Both the file's own events and the parent-dir rename events that
/// name it count; the first watched path touched wins (one edit = one
/// classification — the debounce has already folded the storm).
fn touched(
    batch: &[notify_debouncer_full::DebouncedEvent],
    watched: &[PathBuf],
) -> Option<PathBuf> {
    for event in batch {
        for path in &event.paths {
            if let Some(watched) = watched.iter().find(|watched| names_file(path, watched)) {
                return Some(watched.clone());
            }
        }
    }
    None
}

/// A batch path names a watched file when it IS the file, or when a
/// rename-over in the watched parent landed with the file's name
/// (the editor's atomic replace — the old path may never appear).
fn names_file(path: &std::path::Path, file: &std::path::Path) -> bool {
    path == file
        || (path.file_name().is_some()
            && path.file_name() == file.file_name()
            && path.parent() == file.parent())
}

/// Every file the process's view + selection declare watchable, all
/// resolved, deduped, sorted. TWO FAMILIES, TWO SCOPING LAWS: the
/// env_file paths of EVERY preset in the view (the classification
/// decides at event time which preset a change feeds — a later swap
/// makes an unselected feeder live), plus the SELECTED watchs set
/// (process-level ⊕ the selected preset's — an unselected preset's
/// list watches nothing, and a swap re-targets).
fn watch_set(meta: &ProcessMetadata, daemon_env: &BTreeMap<String, String>) -> Vec<PathBuf> {
    let view = meta.config_view.read();
    let mut paths: Vec<PathBuf> = view
        .presets
        .values()
        .flat_map(|instruction| resolved_layers(instruction, daemon_env).0)
        .collect();
    drop(view);
    paths.extend(selected_watchs(meta, daemon_env));
    paths.sort();
    paths.dedup();
    paths
}

/// The SELECTED watchs set — process-level ⊕ the selected preset's
/// paths, resolved from the CURRENT view. The birth law holds the
/// attempt, but the DECLARATION is the view's: a `watchs` field edit
/// is a config sync (no restart), so the watcher reads the
/// fresh vocabulary, never the birth snapshot's. The preset name
/// comes from the selection (the watcher only exists beside a raised
/// attempt, whose walk captured the selection first); a preset the
/// view no longer holds contributes nothing (the apply's own
/// classification
/// owns the attempt).
fn selected_watchs(meta: &ProcessMetadata, daemon_env: &BTreeMap<String, String>) -> Vec<PathBuf> {
    let Some(selected) = meta.selection.borrow().clone() else {
        return Vec::new(); // unselected: nothing to follow
    };
    let current = meta
        .config_view
        .read()
        .presets
        .get(&selected.preset)
        .cloned();
    let Some(current) = current else {
        return Vec::new(); // the selected preset left the view
    };
    resolved_layers(&current, daemon_env).1
}

/// The ONE layered walk — exactly what an attempt's spawn builds and
/// reads — yielding the env_file paths it would read (in order) and
/// the watchs paths resolved at their layer positions: process-level
/// paths expand against the agg as of the process level (daemon env +
/// the process layers), preset-level against the completed agg (the
/// preset's own env feeds its own fields). The spawn path's
/// sequential law, two consumers. BEST-EFFORT by the failure posture:
/// a layer whose path expansion fails (an unset variable — the
/// watcher never watches a literal `$VAR`) or whose file cannot be
/// read for the NEXT layer's inputs stops the walk; the spawn itself
/// fails the same way at raise, and the watcher has nothing to watch.
/// A watchs PATH that fails to expand simply contributes nothing.
fn resolved_layers(
    instruction: &ProcessInstruction,
    daemon_env: &BTreeMap<String, String>,
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut agg = daemon_env.clone();
    let mut env_files = Vec::new();
    let mut watchs = Vec::new();
    if !resolve_file_layer(
        instruction.env.process_env_file.as_deref(),
        &mut agg,
        &instruction.config_dir,
        &mut env_files,
    ) {
        return (env_files, watchs);
    }
    // The process map joins before both the preset file's path and
    // the process-level watchs expand — the same order the spawn agg
    // walks.
    if expand_env_map(&instruction.env.process_env, &mut agg).is_err() {
        return (env_files, watchs);
    }
    expand_watchs(
        &instruction.watchs.process,
        &agg,
        &instruction.config_dir,
        &mut watchs,
    );
    if !resolve_file_layer(
        instruction.env.preset_env_file.as_deref(),
        &mut agg,
        &instruction.config_dir,
        &mut env_files,
    ) {
        return (env_files, watchs);
    }
    // The preset map joins last — the highest layer, feeding the
    // preset-level watchs expansion exactly as it feeds the preset's
    // own launcher fields. (The env_file yield above is complete
    // before this joins, so a failing map value changes nothing for
    // that family.)
    if expand_env_map(&instruction.env.preset_env, &mut agg).is_err() {
        return (env_files, watchs);
    }
    expand_watchs(
        &instruction.watchs.preset,
        &agg,
        &instruction.config_dir,
        &mut watchs,
    );
    (env_files, watchs)
}

/// The watchs paths of one layer position: each expands and anchors
/// (relative against the config dir) against the agg as of ITS
/// position — the sequential law. BEST-EFFORT per path: an
/// unresolvable one contributes nothing (the watcher never watches a
/// literal `$VAR`).
fn expand_watchs(
    raws: &[PathBuf],
    agg: &BTreeMap<String, String>,
    config_dir: &std::path::Path,
    into: &mut Vec<PathBuf>,
) {
    for raw in raws {
        if let Ok(path) = expand_and_anchor("watchs", &raw.to_string_lossy(), agg, config_dir) {
            into.push(path);
        }
    }
}

/// One env-FILE layer for WATCH purposes: the path expands and
/// anchors (collected into `files` even when the read then fails —
/// the path is still the path), the contents join the agg for the
/// later layers. FALSE stops the walk (the later layers would resolve
/// differently at spawn too — which fails there).
fn resolve_file_layer(
    raw: Option<&std::path::Path>,
    agg: &mut BTreeMap<String, String>,
    config_dir: &std::path::Path,
    files: &mut Vec<PathBuf>,
) -> bool {
    let Some(raw) = raw else {
        return true;
    };
    let Ok(path) = expand_and_anchor("env file", &raw.to_string_lossy(), agg, config_dir) else {
        return false;
    };
    files.push(path.clone());
    let Ok(parsed) = read_env_file(&path) else {
        return false;
    };
    // The values expand against the agg as of their own position
    // (the spawn path's sequential law); a failing value stops the
    // walk the same way the spawn's raise would fail.
    for (key, raw_value) in parsed.0 {
        let Ok(value) = crate::supervisor::spawn::expand_field("env file", &raw_value, agg) else {
            return false;
        };
        agg.insert(key, value);
    }
    true
}

/// THE RESTART CLASSIFICATION, VERBATIM, per family, for one observed file. THE ENV-FILE
/// FAMILY: the running attempt's own BIRTH instruction names the files
/// it actually read at raise (env_file is an execution field — a
/// post-apply selection and view can only disagree while a classified
/// walk is in flight, and an in-flight walk completes on its own
/// birth). THE WATCHS FAMILY: the SELECTED preset's CURRENT
/// declaration — the view's vocabulary, because a field edit
/// re-targets without a restart and the fresh declaration watches
/// from now on (the new path's edit restarts; the old path's no
/// longer does). Callers pass the digest gate first: a vanished or
/// unreadable file (digest `None`) never reaches here — the failure
/// posture defers to the next raise.
fn restart_warranted(
    meta: &ProcessMetadata,
    daemon_env: &BTreeMap<String, String>,
    path: &std::path::Path,
) -> bool {
    if !matches!(
        *meta.state.borrow(),
        crate::entity::State::Alive | crate::entity::State::Degraded(_)
    ) {
        return false; // not running: nothing to restart (the classification's scope)
    }
    // The env-file family: the attempt's own birth files.
    let env_files = meta
        .selection
        .borrow()
        .clone()
        .map(|birth| resolved_layers(&birth, daemon_env).0)
        .unwrap_or_default();
    if env_files.iter().any(|file| file == path) {
        return true;
    }
    // The watchs family: the selected preset's current declaration.
    selected_watchs(meta, daemon_env)
        .iter()
        .any(|file| file == path)
}
