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
//!   contributes nothing). The env_file's resolution is the spawn's
//!   own anchor: a RELATIVE path against the instruction's `cwd`
//!   resolved at the file's layer position (else the daemon's own
//!   directory), an ABSOLUTE or `~` path never asking for the cwd —
//!   so a process-level file resolves under each preset's cwd, and
//!   every resolution is watched. A config apply that changes the expansion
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
//! - A DIRECTORY IS A TREE: a `watchs` entry whose resolved path IS a
//!   directory is watched WHOLE — one recursive kernel request, every
//!   file under it at any depth, no further syntax — and a change
//!   ANYWHERE under it is a change to the watched thing: one settled
//!   batch, one look at the tree, one in-place restart under the same
//!   `file-change` voice. A child's coming, going or renaming moves
//!   the tree's digest like any edit. THE ANCHOR: every RELATIVE
//!   entry — file and directory alike — anchors against THE PROCESS'S
//!   CWD: declared, resolved exactly as the spawn plan resolves it
//!   (last, against the fully loaded env, anchored against the config
//!   dir); undeclared, the child inherits, so the DAEMON'S own
//!   directory is the base. A directory there is the tree's root, a
//!   file there a watched file — both at that very path. An ABSOLUTE
//!   or `~` entry anchors against the config dir as today and takes
//!   its kind from the probe. A file-kind entry that lands on a
//!   directory on disk is refused at the attach with a warn — never a
//!   silent dead watch. THE TREE'S DIGEST is the
//!   file's own law scaled: a fold over the subtree's leaves (paths
//!   from the root, sorted; symlinks as leaves, their own target path
//!   the content; empty directories carrying nothing), so a no-op
//!   rewrite lands nothing and one edit lands one restart. THE ROOT'S
//!   OWN RENAME-OVER re-issues the recursive watch before the digest —
//!   the kernel watch died with the old inode. NOTHING IS EXCLUDED,
//!   and a process WRITING into its own watched tree restart-loops
//!   (today's file law has the same exposure; a tree widens it) — the
//!   docs say so.
//! - THE CLASSIFICATION, VERBATIM, per family: an env_file
//!   change restarts when the file feeds the running attempt's own
//!   BIRTH instruction (the files it actually read at raise); a
//!   watchs change restarts when the path is in the SELECTED preset's
//!   CURRENT declaration — the view's vocabulary, not the birth
//!   snapshot's, because a field edit re-targets without a restart
//!   and the fresh declaration watches from now on. Either way the
//!   voice is the same `file-change` family; a file feeding only
//!   UNSELECTED presets does nothing — the next swap or summon reads
//!   it naturally. A tree classifies by its ROOT (the declared path
//!   is its root — no new arm).
//! - THE TEMPO: the fresh attempt re-reads its env files at
//!   raise (env resolution is spawn-time) and re-execs fresh code for
//!   the watchs family, so new state flows with no further machinery;
//!   the retiring attempt dies under the grace it was born under,
//!   writes no death banner, and records nothing in `LastDeath` — the
//!   `(file-change)` raise banner IS the boundary.
//! - ONE EDIT = ONE CLASSIFICATION: editors write through rename-over
//!   and in pieces — the parent directory is watched alongside each
//!   file and the debounce settles the storm (the config watcher's
//!   law, shared window). EVERY NAMED ENTRY IS RE-READ per batch —
//!   each digest recorded, ONE restart when any moved to a `Some` and
//!   warrants (under two watched trees a storm crossing both must not
//!   leave the second's seed stale).
//! - THE CONTENT DIGEST (the config watcher's no-op law, at the
//!   per-process scale): an event is only a CHANGE when the entry's
//!   digest moved since the watcher last looked — for a file its
//!   content, for a tree the whole subtree's fold. The debouncer's
//!   first settled batch can carry SETUP-ERA events (the backend's
//!   since-window replays them, late under load) — a replay names an
//!   entry whose content is exactly what the watcher seeded, so it
//!   classifies nothing, as does a no-op rewrite. One edit = one
//!   restart, whatever the event storm looks like.
//! - THE KERNEL'S OVERFLOW WORD: notify's Rescan-flagged notice (the
//!   backend dropped events under a write storm) arrives as its own
//!   batch one window later, carrying NO path — `touched` can never
//!   match it. The config watcher's law, arrived here: the disk is
//!   looked at. Every watched entry's digest is re-read and recorded;
//!   the first warranting change restarts, once. An unchanged look
//!   lands nothing — and a dropped edit to a watched FILE is re-seen.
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
//!   spawn — its absence is just nothing watched). A vanished tree
//!   root reads `None` the same way; a missing directory at attach
//!   warns and watches nothing. The watcher never crashes the daemon
//!   over a missing file.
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
use crate::supervisor::spawn::expand_field;

/// The debounce window: an edit batch counts as settled after this
/// much quiet. Editors write in pieces and through rename-over — the
/// parent-dir watch plus this window fold the storm into one observe
/// (one edit = one classification), and rapid successive edits land
/// ONE restart.
const DEBOUNCE: Duration = Duration::from_millis(250);

/// One entry of the watched set: its resolved path, and whether that
/// path is a DIRECTORY'S ROOT — a tree watched whole (every file under
/// it, at any depth, no further syntax) rather than a single file.
/// The set's sort, dedup and the re-derive tick's set-moved guard
/// compare the kind too.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Watched {
    path: PathBuf,
    tree: bool,
}

/// One watched entry a settled batch speaks: the entry, the batch path
/// that named it, and whether that path was the entry ITSELF (the tree
/// root's own event — the parent watch hearing the whole directory
/// swapped by a rename-over).
#[derive(Debug)]
struct Named {
    entry: Watched,
    named_by: PathBuf,
    itself: bool,
}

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
    // THE INHERITED BASE: the DAEMON'S own directory — an undeclared
    // `cwd` is inherited (the child spawns wherever the daemon
    // stands), so a relative watchs DIRECTORY anchors there. Read
    // once, beside the daemon env: the daemon never changes directory.
    // A read failure leaves `.`, the degenerate the watches then warn
    // about — watching is robustness, the daemon runs on.
    let base = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut watched = watch_set(&meta, &daemon_env, &base);
    attach(&mut debouncer, &watched, &base);
    // THE SEED: what each watched entry reads NOW — a file's content
    // digest, a tree's whole-subtree fold. Every later event compares
    // against this: a digest that has not moved is a replay or a
    // no-op write, never a change.
    let mut seen = seed(&watched).await;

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
                let fresh = watch_set(&meta, &daemon_env, &base);
                if fresh != watched {
                    detach(&mut debouncer, &watched);
                    attach(&mut debouncer, &fresh, &base);
                    watched = fresh;
                    seen = seed(&watched).await;
                }
            }
            Tick::Batch(Ok(batch)) => {
                // THE KERNEL'S OVERFLOW WORD: the Rescan-flagged
                // notice (dropped events under a write storm) arrives
                // as its own batch one window later, carrying no path
                // — the touched filter can never match it. The disk is
                // looked at (the config watcher's law): every watched
                // entry re-read, its digest recorded, and the FIRST
                // warranting change restarts, once. An unchanged look
                // lands nothing — and a dropped edit to a watched file
                // is re-seen.
                if batch.iter().any(|event| event.event.need_rescan()) {
                    let moved = re_look(&watched, &mut seen).await;
                    if let Some(entry) = moved
                        .iter()
                        .find(|entry| restart_warranted(&meta, &daemon_env, &base, &entry.path))
                    {
                        restart_in_place(&grimoire, &name, entry, &entry.path).await;
                    }
                    continue;
                }
                // EVERY NAMED ENTRY IS RE-READ: each digest re-read and
                // recorded, ONE restart when any moved to a `Some` and
                // warrants (under two watched trees a storm crossing
                // both must not leave the second's seed stale — its
                // next no-op event would restart for a change already
                // acted on. One edit is still one restart).
                let named = touched(&batch, &watched);
                // THE ROOT'S OWN RENAME-OVER: a batch path that IS a
                // tree's root is the parent watch's event — the whole
                // directory was swapped under the watch, and the
                // kernel watch died with the old inode. Re-issue the
                // recursive request before the digest: the backend
                // answers a changed root by dropping the old subtree's
                // watches and walking the new one, so the watch rides
                // the new inode.
                for hit in &named {
                    if hit.itself
                        && hit.entry.tree
                        && let Err(error) =
                            debouncer.watch(&hit.entry.path, RecursiveMode::Recursive)
                    {
                        tracing::warn!(
                            dir = %hit.entry.path.display(),
                            error = %error,
                            "the replaced directory could not be \
                             re-watched; the daemon runs on"
                        );
                    }
                }
                let mut warranted: Option<Named> = None;
                for hit in named {
                    let current = digest_of_watched(&hit.entry).await;
                    if seen.get(&hit.entry.path).copied() != Some(current) {
                        seen.insert(hit.entry.path.clone(), current);
                        if current.is_some()
                            && warranted.is_none()
                            && restart_warranted(&meta, &daemon_env, &base, &hit.entry.path)
                        {
                            warranted = Some(hit);
                        }
                    }
                }
                if let Some(hit) = warranted {
                    restart_in_place(&grimoire, &name, &hit.entry, &hit.named_by).await;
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

/// THE SEED: what each watched entry reads NOW — a file's content
/// digest, a tree's whole-subtree fold. Every later event compares
/// against this: a digest that has not moved is a replay or a no-op
/// write, never a change.
async fn seed(watched: &[Watched]) -> HashMap<PathBuf, Option<u64>> {
    let mut seen = HashMap::with_capacity(watched.len());
    for entry in watched {
        seen.insert(entry.path.clone(), digest_of_watched(entry).await);
    }
    seen
}

/// The content digest of one file — `None` when it cannot be read
/// (absent or unreadable: the failure posture's look). STREAMING: a
/// fixed buffer, constant memory whatever the file weighs — one
/// digest for both scopes (the watched file's and the tree leaf's).
fn digest_of(path: &std::path::Path) -> Option<u64> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = DefaultHasher::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Some(hasher.finish()),
            Ok(read) => buffer[..read].hash(&mut hasher),
            Err(_) => return None,
        }
    }
}

/// THE TREE'S DIGEST — the file's own law, scaled: a pure fold over
/// the tree's LEAVES. Depth-first, each directory's entries sorted by
/// file name (one number whatever order the walk meets them); a true
/// directory is descended; everything else is a leaf and hashes its
/// path FROM THE ROOT, then its content: a SYMLINK hashes its own
/// target path (`read_link`) — created, removed or re-pointed it moves
/// the digest, its target's bytes are never the tree's, and no link is
/// descended (no cycles); a regular file hashes its content digest
/// ([`digest_of`], streaming — constant memory whatever a child
/// weighs). An unreadable SUBDIRECTORY is a leaf marker; the walk goes
/// on. DIRECTORIES CARRY NO CONTENT — an empty directory's coming or
/// going moves nothing. `None` only when the ROOT cannot be read as a
/// directory — gone, or now a file (the failure posture's look, as a
/// vanished file).
fn tree_digest(root: &std::path::Path) -> Option<u64> {
    let entries = std::fs::read_dir(root).ok()?;
    let mut hasher = DefaultHasher::new();
    fold_tree(root, entries, &mut hasher);
    Some(hasher.finish())
}

/// One directory's fold: the entries sorted by file name, true
/// directories descended recursively, leaves hashed as the law says —
/// the path from the root, then the content (a symlink's target path;
/// a file's content digest; an unreadable subdirectory a bare marker).
fn fold_tree(root: &std::path::Path, entries: std::fs::ReadDir, hasher: &mut DefaultHasher) {
    let mut named: Vec<(PathBuf, std::fs::FileType)> = entries
        .flatten()
        .filter_map(|entry| {
            let kind = entry.file_type().ok()?;
            Some((entry.path(), kind))
        })
        .collect();
    named.sort_by(|left, right| left.0.file_name().cmp(&right.0.file_name()));
    for (path, kind) in named {
        let from_root = path.strip_prefix(root).unwrap_or(path.as_path());
        if kind.is_dir() {
            match std::fs::read_dir(&path) {
                Ok(children) => fold_tree(root, children, hasher),
                // An unreadable subdirectory: a leaf marker — the walk
                // goes on, and its becoming readable moves the digest.
                Err(_) => {
                    from_root.hash(hasher);
                    false.hash(hasher);
                }
            }
        } else if kind.is_symlink() {
            // A symlink is a LEAF: its own target path is the content.
            // Re-pointing the link moves the digest; the target's bytes
            // never do; nothing is descended (no cycles).
            from_root.hash(hasher);
            std::fs::read_link(&path).map_err(|_| ()).hash(hasher);
        } else {
            from_root.hash(hasher);
            digest_of(&path).hash(hasher);
        }
    }
}

/// One watched entry's digest: a file's inline, a tree's through
/// `spawn_blocking` — the raise's own idiom, so the walk never parks
/// the reactor under a heavy tree.
async fn digest_of_watched(entry: &Watched) -> Option<u64> {
    if !entry.tree {
        return digest_of(&entry.path);
    }
    let root = entry.path.clone();
    tokio::task::spawn_blocking(move || tree_digest(&root))
        .await
        .unwrap_or(None)
}

/// THE RESCAN LOOK'S CORE: every watched entry's digest is re-read and
/// recorded, and the entries whose digest moved to a `Some` are
/// returned — the caller classifies, the first warranting one
/// restarting, once. An unchanged look lands nothing.
async fn re_look(watched: &[Watched], seen: &mut HashMap<PathBuf, Option<u64>>) -> Vec<Watched> {
    let mut moved = Vec::new();
    for entry in watched {
        let current = digest_of_watched(entry).await;
        if seen.get(&entry.path).copied() != Some(current) {
            seen.insert(entry.path.clone(), current);
            if current.is_some() {
                moved.push(entry.clone());
            }
        }
    }
    moved
}

/// The one in-place restart, logged and DETACHED (the batch rite's
/// law): the restart is its own task — aborting this watcher mid-walk
/// must never cut a retire-and-raise in half, and the claim
/// serializes against any rival rite. The log names the path the
/// batch named and, for a tree, its root.
async fn restart_in_place(
    grimoire: &Arc<Grimoire>,
    name: &crate::entity::ProcessName,
    entry: &Watched,
    named_by: &std::path::Path,
) {
    if entry.tree {
        tracing::info!(
            process = %name.as_str(),
            changed = %named_by.display(),
            root = %entry.path.display(),
            "a watched tree feeding the running selection changed — \
             restarting in place"
        );
    } else {
        tracing::info!(
            process = %name.as_str(),
            file = %named_by.display(),
            "a watched file feeding the running selection changed — \
             restarting in place"
        );
    }
    let walker = Arc::clone(grimoire);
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

/// Watch every entry — a FILE beside its parent directory (for
/// rename-over saves), a TREE as ONE RECURSIVE REQUEST (the backend
/// takes one kernel watch per directory under the root and adds
/// watches for directories created later); every path's parent stays
/// watched either way — the root's parent is what hears the root's
/// own rename-over. Failures warn — watching is robustness, not
/// liveness.
fn attach<W: notify_debouncer_full::notify::Watcher, C: notify_debouncer_full::FileIdCache>(
    debouncer: &mut Debouncer<W, C>,
    watched: &[Watched],
    base: &std::path::Path,
) {
    for entry in watched {
        if file_kind_directory_on_disk(entry) {
            // THE GUARD: a FILE-kind entry naming a DIRECTORY on disk
            // would watch nothing usable — notify's flat watch sees no
            // nested edit and the digest gate reads `None` for a
            // directory. Nothing is watched, and the warn says so.
            tracing::warn!(
                file = %entry.path.display(),
                "a file-kind watchs entry names a directory on disk — \
                 watching nothing; the daemon runs on"
            );
            continue;
        }
        if entry.tree {
            if !entry.path.is_dir() {
                // A missing directory at attach: the failure posture,
                // as a missing file — the warn names its base (the
                // cwd it anchored against), and nothing is watched.
                tracing::warn!(
                    dir = %entry.path.display(),
                    base = %base.display(),
                    "the declared watchs directory is missing (anchored \
                     against the shown base) — nothing is watched; the \
                     daemon runs on"
                );
                continue;
            }
            if let Err(error) = debouncer.watch(&entry.path, RecursiveMode::Recursive) {
                tracing::warn!(
                    dir = %entry.path.display(),
                    error = %error,
                    "the directory tree could not be watched; the daemon \
                     runs on"
                );
            }
            continue;
        }
        if let Err(error) = debouncer.watch(&entry.path, RecursiveMode::NonRecursive) {
            tracing::warn!(
                file = %entry.path.display(),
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

/// THE GUARD'S PREDICATE: a FILE-kind entry whose path is a directory
/// on disk. Resolution cannot produce one — the kind is probed on the
/// very path that lands — so this catches whatever else puts a file's
/// kind on a directory: a stale re-derive racing a swap, a resolve
/// and an attach disagreeing. A real file answers false.
fn file_kind_directory_on_disk(entry: &Watched) -> bool {
    !entry.tree && entry.path.is_dir()
}

/// Drop the whole watch set (the rescan's wholesale re-attach).
fn detach<W: notify_debouncer_full::notify::Watcher, C: notify_debouncer_full::FileIdCache>(
    debouncer: &mut Debouncer<W, C>,
    watched: &[Watched],
) {
    for entry in watched {
        let _ = debouncer.unwatch(&entry.path);
    }
    for dir in parent_dirs(watched) {
        let _ = debouncer.unwatch(&dir);
    }
}

/// The unique parent directories of a watch set — one watch per dir
/// however many files share it. A tree's root rides the same law: its
/// parent is what hears the root's own rename-over.
fn parent_dirs(watched: &[Watched]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = watched
        .iter()
        .filter_map(|entry| entry.path.parent().map(|dir| dir.to_path_buf()))
        .collect();
    dirs.sort();
    dirs.dedup();
    dirs
}

/// Does this settled batch speak a WATCHED entry (not a sibling)? The
/// first naming path wins per entry — one edit = one classification,
/// the debounce having already folded the storm.
fn touched(batch: &[notify_debouncer_full::DebouncedEvent], watched: &[Watched]) -> Vec<Named> {
    let mut named: Vec<Named> = Vec::new();
    for event in batch {
        for path in &event.paths {
            for entry in watched {
                if names(path, entry) && !named.iter().any(|hit| hit.entry.path == entry.path) {
                    named.push(Named {
                        entry: entry.clone(),
                        named_by: path.clone(),
                        itself: *path == entry.path,
                    });
                }
            }
        }
    }
    named
}

/// A batch path names a watched entry: a FILE's law as today — it IS
/// the file, or a rename-over in the watched parent landed with the
/// file's name (the editor's atomic replace — the old path may never
/// appear); a TREE's — the path IS the root, or the root is its
/// ANCESTOR (`starts_with` is component-wise: `conf.dold/x` is not
/// under `conf.d`).
fn names(path: &std::path::Path, entry: &Watched) -> bool {
    if entry.tree {
        path.starts_with(&entry.path)
    } else {
        path == entry.path
            || (path.file_name().is_some()
                && path.file_name() == entry.path.file_name()
                && path.parent() == entry.path.parent())
    }
}

/// Every entry the process's view + selection declare watchable, all
/// resolved, deduped, sorted. TWO FAMILIES, TWO SCOPING LAWS: the
/// env_file paths of EVERY preset in the view (the classification
/// decides at event time which preset a change feeds — a later swap
/// makes an unselected feeder live), plus the SELECTED watchs set
/// (process-level ⊕ the selected preset's — an unselected preset's
/// list watches nothing, and a swap re-targets). The env files ride
/// file-kind by construction; the watchs carry their own kinds.
fn watch_set(
    meta: &ProcessMetadata,
    daemon_env: &BTreeMap<String, String>,
    base: &std::path::Path,
) -> Vec<Watched> {
    let view = meta.config_view.read();
    let mut set: Vec<Watched> = view
        .presets
        .values()
        .flat_map(|instruction| {
            resolved_layers(instruction, daemon_env, base)
                .0
                .into_iter()
                .map(|path| Watched { path, tree: false })
        })
        .collect();
    drop(view);
    set.extend(selected_watchs(meta, daemon_env, base));
    set.sort();
    set.dedup();
    set
}

/// The SELECTED watchs set — process-level ⊕ the selected preset's
/// entries, resolved from the CURRENT view. The birth law holds the
/// attempt, but the DECLARATION is the view's: a `watchs` field edit
/// is a config sync (no restart), so the watcher reads the
/// fresh vocabulary, never the birth snapshot's. The preset name
/// comes from the selection (the watcher only exists beside a raised
/// attempt, whose walk captured the selection first); a preset the
/// view no longer holds contributes nothing (the apply's own
/// classification
/// owns the attempt).
fn selected_watchs(
    meta: &ProcessMetadata,
    daemon_env: &BTreeMap<String, String>,
    base: &std::path::Path,
) -> Vec<Watched> {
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
    resolved_layers(&current, daemon_env, base).1
}

/// The ONE layered walk — exactly what an attempt's spawn builds and
/// reads — yielding the env_file paths it would read (in order), the
/// watchs entries resolved at their layer positions, and the DECLARED
/// `cwd` resolved the spawn's own way. The process-level watchs expand
/// against the agg as of the process level (daemon env + the process
/// layers), preset-level against the completed agg (the preset's own
/// env feeds its own fields) — the same agg each saw before, at the
/// same position. The `cwd` resolves LAST, against the fully loaded
/// env, anchored against the config dir — exactly what
/// [`crate::supervisor::spawn`]'s spawn plan does; the watchs expand
/// AFTER it, so a RELATIVE directory probes under the process's
/// effective working directory (the declared cwd, else the daemon's
/// own — an undeclared `cwd` is inherited). BEST-EFFORT by the
/// failure posture: a layer whose path expansion fails (an unset
/// variable — the watcher never watches a literal `$VAR`) or whose
/// file cannot be read for the NEXT layer's inputs stops the walk;
/// the spawn itself fails the same way at raise, and the watcher has
/// nothing to watch — what the walk loaded is yielded, the cwd
/// unknown, and a relative directory contributes nothing. A watchs
/// PATH that fails to expand simply contributes nothing.
fn resolved_layers(
    instruction: &ProcessInstruction,
    daemon_env: &BTreeMap<String, String>,
    base: &std::path::Path,
) -> (Vec<PathBuf>, Vec<Watched>, Option<PathBuf>) {
    let mut agg = daemon_env.clone();
    let mut env_files = Vec::new();
    if !resolve_file_layer(
        instruction.env.process_env_file.as_deref(),
        instruction.cwd.as_deref(),
        base,
        &mut agg,
        &instruction.config_dir,
        &mut env_files,
    ) {
        return (env_files, Vec::new(), None);
    }
    // The process map joins before the preset file's path loads —
    // the same order the spawn agg walks.
    if expand_env_map(&instruction.env.process_env, &mut agg).is_err() {
        return (env_files, Vec::new(), None);
    }
    // THE PROCESS SNAPSHOT: the agg as of the process level — what the
    // process-level watchs expand against (the preset layers join
    // after, never beneath them).
    let process_agg = agg.clone();
    if !resolve_file_layer(
        instruction.env.preset_env_file.as_deref(),
        instruction.cwd.as_deref(),
        base,
        &mut agg,
        &instruction.config_dir,
        &mut env_files,
    ) {
        return (env_files, Vec::new(), None);
    }
    // The preset map joins last — the highest layer, feeding the
    // preset-level watchs expansion exactly as it feeds the preset's
    // own launcher fields. (The env_file yield above is complete
    // before this joins, so a failing map value changes nothing for
    // that family.)
    if expand_env_map(&instruction.env.preset_env, &mut agg).is_err() {
        return (env_files, Vec::new(), None);
    }
    // THE CWD, THE SPAWN'S OWN LAW: declared, it expands against the
    // fully loaded env and anchors against the config dir — what the
    // spawn plan does; undeclared, the child inherits, so the
    // DAEMON'S directory is the effective anchor. Unresolvable: the
    // spawn fails the same way at raise — unknown here, the declared
    // staying None.
    let declared = instruction.cwd.as_deref().and_then(|raw| {
        expand_and_anchor("cwd", &raw.to_string_lossy(), &agg, &instruction.config_dir).ok()
    });
    let effective = declared.clone().unwrap_or_else(|| base.to_path_buf());
    let mut watchs = Vec::new();
    expand_watchs(
        &instruction.watchs.process,
        &process_agg,
        &instruction.config_dir,
        &effective,
        &mut watchs,
    );
    expand_watchs(
        &instruction.watchs.preset,
        &agg,
        &instruction.config_dir,
        &effective,
        &mut watchs,
    );
    (env_files, watchs, declared)
}

/// THE ANCHOR — one `watchs` entry, resolved and KINDED: the raw
/// expands against its layer's agg (an unresolvable `$VAR`
/// contributes nothing — the watcher never watches a literal `$VAR`).
/// EVERY RELATIVE entry — file and directory alike — anchors against
/// THE PROCESS'S EFFECTIVE CWD (`resolve_path`'s lexical law): a
/// directory there is a TREE rooted at that very path, a file a
/// watched file at that very path. An ABSOLUTE or `~` entry anchors
/// against the config dir as today (absolute paths ignore the base,
/// the tilde finds the home) and takes its kind from the probe on
/// that path. A file-kind entry that somehow lands on a directory on
/// disk is the attach's guard, named.
fn resolve_watch(
    raw: &std::path::Path,
    agg: &BTreeMap<String, String>,
    config_dir: &std::path::Path,
    cwd: &std::path::Path,
    into: &mut Vec<Watched>,
) {
    let home = crate::util::paths::home_dir();
    let Ok(expanded) = expand_field("watchs", &raw.to_string_lossy(), agg) else {
        return;
    };
    let expanded = std::path::Path::new(&expanded);
    // A leading `~` anchors against the home (the tilde's own law) —
    // not relative, whatever follows it.
    let relative = !expanded.is_absolute() && !expanded.to_string_lossy().starts_with('~');
    if relative {
        // EVERY RELATIVE ENTRY — file and directory alike — anchors
        // under the process's effective working directory: a
        // directory there is a tree rooted at that very path, a file
        // a watched file at that very path. The config dir is not
        // consulted for a relative watchs path.
        let rooted = crate::config::anchor_path(expanded, cwd, &home);
        into.push(Watched {
            tree: rooted.is_dir(),
            path: rooted,
        });
        return;
    }
    let path = crate::config::anchor_path(expanded, config_dir, &home);
    into.push(Watched {
        tree: path.is_dir(),
        path,
    });
}

/// The watchs entries of one layer position: each expands and anchors
/// against the agg as of ITS position — the sequential law — the kind
/// taken by the cwd probe (a relative DIRECTORY under the process's
/// effective working directory is a tree). BEST-EFFORT per path: an
/// unresolvable one contributes nothing (the watcher never watches a
/// literal `$VAR`).
fn expand_watchs(
    raws: &[PathBuf],
    agg: &BTreeMap<String, String>,
    config_dir: &std::path::Path,
    cwd: &std::path::Path,
    into: &mut Vec<Watched>,
) {
    for raw in raws {
        resolve_watch(raw, agg, config_dir, cwd, into);
    }
}

/// One env-FILE layer for WATCH purposes: the path expands and
/// anchors — the spawn's own seat (`anchor_env_file`): a RELATIVE
/// path against the instruction's `cwd`
/// resolved at the file's layer position, else `base` (the daemon's
/// own, 115's construct-time read); an ABSOLUTE or `~` path never asks
/// for the cwd — the same resolution the raise builds, so a layer that
/// would fail there stops the walk here
/// (collected into `files` even when the read then fails —
/// the path is still the path), the contents joining the agg for the
/// later layers. FALSE stops the walk (the later layers would resolve
/// differently at spawn too — which fails there).
fn resolve_file_layer(
    raw: Option<&std::path::Path>,
    cwd: Option<&std::path::Path>,
    base: &std::path::Path,
    agg: &mut BTreeMap<String, String>,
    config_dir: &std::path::Path,
    files: &mut Vec<PathBuf>,
) -> bool {
    let Some(raw) = raw else {
        return true;
    };
    let Ok(path) = crate::supervisor::spawn::anchor_env_file(
        "env file",
        raw,
        cwd,
        agg,
        config_dir,
        Some(base),
    ) else {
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

/// THE RESTART CLASSIFICATION, VERBATIM, per family, for one observed
/// path. THE ENV-FILE
/// FAMILY: the running attempt's own BIRTH instruction names the files
/// it actually read at raise (env_file is an execution field — a
/// post-apply selection and view can only disagree while a classified
/// walk is in flight, and an in-flight walk completes on its own
/// birth). THE WATCHS FAMILY: the SELECTED preset's CURRENT
/// declaration — the view's vocabulary, because a field edit
/// re-targets without a restart and the fresh declaration watches
/// from now on (the new path's edit restarts; the old path's no
/// longer does). A tree's verdict needs no new arm — the declared
/// path is its root. Callers pass the digest gate first: a vanished
/// or unreadable entry (digest `None`) never reaches here — the
/// failure posture defers to the next raise.
fn restart_warranted(
    meta: &ProcessMetadata,
    daemon_env: &BTreeMap<String, String>,
    base: &std::path::Path,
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
        .map(|birth| resolved_layers(&birth, daemon_env, base).0)
        .unwrap_or_default();
    if env_files.iter().any(|file| file == path) {
        return true;
    }
    // The watchs family: the selected preset's current declaration.
    selected_watchs(meta, daemon_env, base)
        .iter()
        .any(|entry| entry.path == path)
}

#[cfg(test)]
mod tests;
