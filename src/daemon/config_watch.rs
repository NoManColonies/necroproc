//! The config watcher: the daemon watches its resolved config path
//! AND every file its current composition includes — each with its
//! parent directory (editors write through rename-over) — and every
//! settled change on any member becomes THE pending config. THE
//! SERVER LAYER'S FILES (122) join the same set — watched so a
//! settled edit on one is THE HOT-RELOAD STROKE: every process's
//! watcher re-targets and no process restarts. A changed or invalid
//! workspace base also stages a pending config. The rules the watch obeys:
//!
//! - LAST ONE WINS: the ledger's pending slot is a slot, not a queue;
//!   rapid successive edits land one pending — the newest content.
//! - An INVALID composition is a pending state too (a pending ERROR,
//!   verbatim) — the daemon keeps running on the old config without
//!   interruption.
//! - Events are triggers, the DISK is the truth: a settled change on
//!   any member re-composes the whole set from disk. The composite
//!   digest's no-op gate eats replays and save-without-edit noise.
//! - The WATCH SET re-targets onto the latest composition's files (an
//!   `includes:` edit that adds or drops files is itself a root edit —
//!   the new set joins the watch at the apply and, belt-and-suspenders,
//!   at each reconcile beat) — beside the current `[server] env_files`'
//!   resolved paths (a `$VAR`-bearing entry joins when it resolves).
//! - Watching is robustness, not liveness: a watcher that cannot
//!   start warns and the daemon runs on (the files are still the
//!   acknowledge's source of truth — the verbs re-read nothing; the
//!   pending simply never arrives).

use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use notify_debouncer_full::DebounceEventResult;
use notify_debouncer_full::DebouncedEvent;
use notify_debouncer_full::Debouncer;
use notify_debouncer_full::RecommendedCache;
use notify_debouncer_full::notify::RecommendedWatcher;
use notify_debouncer_full::notify::RecursiveMode;
use tokio::sync::broadcast;

/// The debouncer's concrete type (`new_debouncer`'s return): the
/// re-target strokes hold it `&mut`.
type Watcher = Debouncer<RecommendedWatcher, RecommendedCache>;

use crate::config::reload::AnnouncementKind;
use crate::config::reload::ConfigLedger;
use crate::wire::ConfigPendingKind;
use crate::wire::LifecycleEvent;

/// The debounce window: an edit batch counts as settled after this
/// much quiet. Editors write in pieces and through rename-over — the
/// parent-dir watch plus this window fold the storm into one observe.
const DEBOUNCE: Duration = Duration::from_millis(250);

/// The reconcile beat: the watch is a hint, not a contract — a stream
/// that dies silently (a kernel-level drop without the rescan demand,
/// a start that lied) must not leave the pending stuck forever. Each
/// beat re-composes from disk (a digest match lands nothing, a lagging
/// edit lands its pending) and re-targets the watch set.
const RECONCILE_BEAT: Duration = Duration::from_secs(2);

/// Spawn the watch: the composed set — the root beside every resolved
/// include — debounced, feeding the ledger; every settled observe
/// announces on the lifecycle hub. Runs for the daemon's life (the
/// sender half of the channel lives in the spawned task — when the
/// runtime drops, the task unwinds).
pub(crate) fn spawn_config_watcher(
    ledger: Arc<ConfigLedger>,
    grimoire: Arc<crate::supervisor::Grimoire>,
    events: broadcast::Sender<LifecycleEvent>,
) {
    let (batch_tx, batch_rx) = tokio::sync::mpsc::unbounded_channel::<DebounceEventResult>();

    // The handler half: the debouncer's own thread forwards settled
    // batches into the tokio channel (an unbounded sender IS an event
    // handler — the crate ships the impl).
    let mut debouncer = match notify_debouncer_full::new_debouncer(DEBOUNCE, None, batch_tx) {
        Ok(debouncer) => debouncer,
        Err(error) => {
            tracing::warn!(
                error = %error,
                "the config watcher could not start — edits will not become \
                 pending changes; the daemon runs on"
            );
            return;
        }
    };

    // The seeds: the root file and its parent — rename-over saves (the
    // editor's atomic replace) surface in the parent. The composition's
    // includes join at the first re-target (immediately below, then
    // re-checked each beat). Sibling events are filtered by member.
    let mut watched = BTreeSet::new();
    watch_member(&mut debouncer, ledger.path(), &mut watched);

    // The first re-target joins the boot composition's files at once;
    // the beat re-checks (an apply re-targets by the same stroke).
    // THE SERVER LAYER'S FILES (122) ride the same re-target: the
    // current `[server] env_files` entries join the set, watched so a
    // settled edit hot-reloads the layer.
    retarget(&mut debouncer, &ledger, &mut watched);

    tokio::spawn(async move {
        run_watch(batch_rx, ledger, grimoire, events, &mut debouncer, watched).await;
        // The debouncer stays alive for the daemon's life.
        drop(debouncer);
    });
}

/// One watch handle: the member file itself plus its parent directory
/// (rename-over saves land in the parent). Warnings never stop the
/// daemon — watching is robustness, not liveness.
fn watch_member(debouncer: &mut Watcher, member: &Path, watched: &mut BTreeSet<PathBuf>) {
    if watched.insert(member.to_path_buf())
        && let Err(error) = debouncer.watch(member, RecursiveMode::NonRecursive)
    {
        tracing::warn!(
            config = %member.display(),
            error = %error,
            "a config file could not be watched; the daemon runs on"
        );
    }
    if let Some(parent) = member.parent()
        && watched.insert(parent.to_path_buf())
        && let Err(error) = debouncer.watch(parent, RecursiveMode::NonRecursive)
    {
        tracing::warn!(
            dir = %parent.display(),
            error = %error,
            "a config file's directory could not be watched — rename-over \
             saves may be missed; the daemon runs on"
        );
    }
}

/// THE RE-TARGET: the watch set follows the ledger's CURRENT
/// composition — new members join (an `includes:` edit that adds
/// files re-targets here); stale handles stay (a dropped file's watch
/// is harmless — its events name no member and filter out). THE
/// SERVER LAYER'S FILES (122) join beside them: the current
/// `[server] env_files` entries, RESOLVED the way the walk resolves
/// them (a `$VAR`-bearing entry joins when it resolves; an
/// unresolvable one contributes nothing — watching is robustness, not
/// liveness). An edit refreshes child environments immediately and
/// stages any change to a workspace base for apply.
fn retarget(debouncer: &mut Watcher, ledger: &ConfigLedger, watched: &mut BTreeSet<PathBuf>) {
    for member in ledger.composed_files() {
        watch_member(debouncer, &member, watched);
    }
    if let Some(layer) = crate::config::current_server_layer() {
        for path in crate::config::server_layer_watch_paths(&layer) {
            watch_member(debouncer, &path, watched);
        }
    }
}

/// Seal watches have a shorter lifetime than the daemon. Restore any
/// shared config directory to non-recursive mode when its seal goes away.
fn retarget_seals(
    debouncer: &mut Watcher,
    ledger: &ConfigLedger,
    watched: &mut BTreeSet<PathBuf>,
    previous: &mut BTreeSet<PathBuf>,
) {
    for path in std::mem::take(previous) {
        let _ = debouncer.unwatch(&path);
        watched.remove(&path);
    }
    retarget(debouncer, ledger, watched);
    let mut targets = std::collections::BTreeMap::new();
    for path in ledger.seal_paths() {
        // A missing path may have missing parents as well.
        if let Some(parent) = path.ancestors().skip(1).find(|p| p.is_dir()) {
            targets.entry(parent.to_owned()).or_insert(false);
        }
        if path.exists() {
            let tree = path.is_dir();
            targets.insert(path, tree);
        }
    }
    for (path, tree) in targets {
        if watched.contains(&path) {
            if !tree {
                continue;
            }
            let _ = debouncer.unwatch(&path);
        }
        let mode = if tree {
            RecursiveMode::Recursive
        } else {
            RecursiveMode::NonRecursive
        };
        if let Err(error) = debouncer.watch(&path, mode) {
            tracing::warn!(path = %path.display(), %error, "could not watch sealed path");
            watched.remove(&path);
        } else {
            watched.insert(path.clone());
            previous.insert(path);
        }
    }
}

async fn check_seal(ledger: &ConfigLedger, paths: Option<Vec<PathBuf>>) {
    if let Err(error) = ledger.verify_seal(paths).await {
        tracing::warn!(%error, "could not verify sealed paths");
    }
}

/// The watch loop: settled batches and the reconcile beat, one task.
/// A settled change that names any member lands its pending; a lost
/// -events report reconciles too, in either of its two shapes: the
/// watcher backend's ERROR batch (a stumble) and the RESCAN notice —
/// FSEvents' drop demand riding an ancestor's path, which the member
/// filter can never match. Either way the DISK is looked at: an
/// unchanged composition lands nothing (a digest match is a no-op), a
/// dropped edit lands its pending. The lag is reconciled, never
/// permanent — and each beat re-targets the watch set onto the latest
/// composition's files.
async fn run_watch(
    mut batches: tokio::sync::mpsc::UnboundedReceiver<DebounceEventResult>,
    ledger: Arc<ConfigLedger>,
    grimoire: Arc<crate::supervisor::Grimoire>,
    events: broadcast::Sender<LifecycleEvent>,
    debouncer: &mut Watcher,
    mut watched: BTreeSet<PathBuf>,
) {
    let root = ledger.path().to_path_buf();
    let mut seal_watches = BTreeSet::new();
    let mut beat = tokio::time::interval(RECONCILE_BEAT);
    beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The first tick fires immediately — the boot just read the
    // files; prime it away.
    beat.tick().await;
    loop {
        tokio::select! {
            _ = ledger.seal_changed.notified() => {
                retarget_seals(debouncer, &ledger, &mut watched, &mut seal_watches);
                // Cover the gap between snapshot and watch registration.
                check_seal(&ledger, None).await;
            }
            result = batches.recv() => {
                match result {
                    Some(Ok(batch)) => {
                        if ledger.seal_state().1 {
                            let paths = (!needs_rescan(&batch)).then(|| batch.iter()
                                .flat_map(|event| event.paths.iter().cloned()).collect());
                            check_seal(&ledger, paths).await;
                        }
                        let server_edit = touches_server_file(&batch);
                        if server_edit {
                            // A mixed batch needs both the ordinary watcher
                            // refresh and one comparison of the whole catalog.
                            let watchers = bump_all_watchers(&grimoire);
                            tracing::info!(
                                watchers,
                                "a server env file changed — the \
                                 daemon-wide env layer hot-reloads: \
                                 every watcher re-targets, no process \
                                 restarts"
                            );
                        }
                        if touches_config(&batch, &root, &ledger.composed_files())
                            || needs_rescan(&batch)
                        {
                            announce(&ledger, &events);
                        } else if server_edit && let Some(change) = ledger.reconcile() {
                            announce_landed(&events, &change);
                        }
                    }
                    Some(Err(errors)) => {
                        check_seal(&ledger, None).await;
                        for error in errors {
                            tracing::warn!(
                                error = %error,
                                "the config watcher stumbled; the pending may lag the files"
                            );
                        }
                        announce(&ledger, &events);
                    }
                    None => return,
                }
            }
            _ = beat.tick() => {
                retarget(debouncer, &ledger, &mut watched);
                if let Some(announcement) = ledger.reconcile() {
                    announce_landed(&events, &announcement);
                }
            }
        }
    }
}

/// Does this settled batch speak a COMPOSED FILE (not a sibling)?
/// Each member's own events and the parent-dir rename events that
/// name it count; the root rides the same law.
fn touches_config(batch: &[DebouncedEvent], root: &Path, members: &[PathBuf]) -> bool {
    batch.iter().any(|event| {
        event.paths.iter().any(|path| {
            path == root
                || is_rename_of(path, root)
                || members
                    .iter()
                    .any(|member| path == member || is_rename_of(path, member))
        })
    })
}

/// Does this settled batch speak a SERVER env file (122)? The current
/// server layer's resolved entry paths, the rename law beside them —
/// the same face [`touches_config`] reads members with. The cell read
/// per batch: a concurrent apply may have swapped the layer wholesale.
fn touches_server_file(batch: &[DebouncedEvent]) -> bool {
    let Some(layer) = crate::config::current_server_layer() else {
        return false;
    };
    let server_files = crate::config::server_layer_watch_paths(&layer);
    batch.iter().any(|event| {
        event.paths.iter().any(|path| {
            server_files
                .iter()
                .any(|file| path == file || is_rename_of(path, file))
        })
    })
}

/// THE STROKE'S HALF: every live process's watcher re-targets — the
/// extracted tick ([`ProcessMetadata::bump_watch_generation`], the
/// apply's `sync_config` stroke beside it). Returns the count, the
/// log line's fact. Kept and idle alike: an idle process's watcher
/// re-deriving its set costs one resolution.
fn bump_all_watchers(grimoire: &crate::supervisor::Grimoire) -> usize {
    let metas = grimoire.metadata.read();
    let count = metas.len();
    for meta in metas.values() {
        meta.bump_watch_generation();
    }
    count
}

/// Does this settled batch speak the RESCAN notice? FSEvents reports
/// dropped events (a user- or kernel-level drop under a parallel
/// write storm) as a rescan demand at an ANCESTOR of the watches — a
/// path the member filter can never match. The contract is "assume
/// any file might have been modified": the disk itself is looked at,
/// and an unchanged look lands nothing.
fn needs_rescan(batch: &[DebouncedEvent]) -> bool {
    batch.iter().any(|event| event.event.need_rescan())
}

/// A rename event names the OLD and NEW paths — the new one lands in
/// the watched parent with the member's file name.
fn is_rename_of(path: &Path, member: &Path) -> bool {
    path.file_name().is_some()
        && path.file_name() == member.file_name()
        && path.parent() == member.parent()
}

/// One settled change on any member: re-compose from disk (the
/// ledger's stroke — events are triggers, the disk is the truth) →
/// the pending (last one wins) → the lifecycle announcement. A
/// composition that cannot be read is a pending ERROR like any other.
/// This is also THE MANUAL RESCAN's body: `POST /config/rescan` runs
/// this exact stroke on demand (minus the debounce) — the accidental
/// -discard rescue.
pub(crate) fn announce(ledger: &ConfigLedger, events: &broadcast::Sender<LifecycleEvent>) {
    // A no-op write (the composite digest matches what the daemon
    // respects) is not a change: nothing lands, nothing announces.
    let Some(announcement) = ledger.observe() else {
        return;
    };
    announce_landed(events, &announcement);
}

/// The announcement's send half: the landed change named on the
/// lifecycle hub (the watcher's info line and the event share one
/// truth). The event path and the reconcile beat both land through
/// here.
pub(crate) fn announce_landed(
    events: &broadcast::Sender<LifecycleEvent>,
    announcement: &crate::config::reload::Announcement,
) {
    let (kind, message) = match &announcement.kind {
        AnnouncementKind::Pending => (ConfigPendingKind::Pending, None),
        AnnouncementKind::Error { message } => (ConfigPendingKind::Error, Some(message.clone())),
    };
    tracing::info!(
        digest = %announcement.digest,
        kind = %match kind {
            ConfigPendingKind::Pending => "pending",
            ConfigPendingKind::Error => "error",
        },
        "the config file changed — a pending change awaits the acknowledge"
    );
    let _ = events.send(LifecycleEvent::ConfigChanged {
        digest: announcement.digest.clone(),
        kind,
        message,
    });
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use notify_debouncer_full::DebounceEventResult;
    use notify_debouncer_full::DebouncedEvent;
    use tokio::sync::broadcast;

    use super::ConfigLedger;
    use super::Watcher;
    use super::is_rename_of;
    use super::run_watch;
    use super::touches_config;
    use super::touches_server_file;
    use crate::config::reload::PendingState;
    use crate::wire::LifecycleEvent;

    /// A ledger over a real temp file (the stumble reconciles against
    /// the DISK — its truth is the subject), beside its grimoire (the
    /// hot-reload stroke's bump target).
    fn ledger_with(body: &str) -> (Arc<ConfigLedger>, PathBuf, Arc<crate::supervisor::Grimoire>) {
        static FILE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = FILE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("necroproc-watch-{}-{seq}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("necroproc.yaml");
        std::fs::write(&path, body).expect("write config");
        let loaded = crate::config::load(&path).expect("parses");
        let dir = loaded.dir.clone();
        let home = dirs::home_dir().expect("home");
        let resolved = crate::config::normalize(loaded, &home).expect("normalizes");
        let server =
            crate::config::resolve_server(resolved.server.as_ref(), &dir, &home, (None, None))
                .expect("resolves");
        let grimoire = Arc::new(crate::supervisor::Grimoire::from_resolved(
            &resolved, &server,
        ));
        (
            Arc::new(ConfigLedger::boot(
                path.clone(),
                resolved,
                server,
                home,
                (None, None),
            )),
            path,
            grimoire,
        )
    }

    /// A real debouncer over a throwaway channel — the loop's `&mut`
    /// parameter needs one; no paths are watched (the tests feed the
    /// channel directly).
    fn idle_debouncer() -> Watcher {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<DebounceEventResult>();
        let _quiet = rx;
        notify_debouncer_full::new_debouncer(Duration::from_millis(250), None, tx)
            .expect("the test debouncer starts")
    }

    const GOOD: &str = "processes:\n  - name: one\n    cmd: /usr/bin/true\n";
    const GOOD_OTHER: &str = "processes:\n  - name: two\n    cmd: /usr/bin/true\n";

    #[tokio::test]
    async fn idle_sealed_tree_breaks_on_a_nested_creation_without_a_pending_config() {
        let _cell = crate::test_resources::server().await;
        let (ledger, path, grimoire) = ledger_with(&format!("{GOOD}    seals: [tree]\n"));
        let dir = path.parent().unwrap();
        let nested = dir.join("tree/one/two");
        std::fs::create_dir_all(&nested).unwrap();
        let entries = ledger.capture_entries(ledger.current()).await.unwrap();
        ledger.seal(ledger.seal_state().0, entries).unwrap();
        let (events, _) = broadcast::channel(16);
        super::spawn_config_watcher(ledger.clone(), grimoire, events);
        // Let registration and its initial verification settle before the edit.
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert!(ledger.seal_state().1);
        std::fs::write(nested.join("new"), "bytes").unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while ledger.seal_state().1 {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("recursive watch broke the idle process's seal");
        assert!(matches!(ledger.state(), PendingState::None));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn seal_checks_file_tree_and_absence_and_filters_unrelated_events() {
        let (ledger, path, _) = ledger_with(&format!("{GOOD}    seals: [file, tree, absent]\n"));
        let dir = path.parent().unwrap();
        let file = dir.join("file");
        let leaf = dir.join("tree/leaf");
        let absent = dir.join("absent");
        std::fs::create_dir_all(dir.join("tree")).unwrap();
        std::fs::write(&file, "one").unwrap();
        std::fs::write(&leaf, "leaf").unwrap();
        for step in 0..5 {
            let entries = ledger.capture_entries(ledger.current()).await.unwrap();
            ledger.seal(ledger.seal_state().0, entries).unwrap();
            ledger.verify_seal(None).await.unwrap();
            assert!(ledger.seal_state().1);
            match step {
                0 => {
                    std::fs::write(&file, "one").unwrap();
                    ledger.verify_seal(Some(vec![file.clone()])).await.unwrap();
                    assert!(ledger.seal_state().1, "identical rewrite");
                    std::fs::write(&file, "two").unwrap();
                }
                1 => std::fs::remove_file(&file).unwrap(),
                2 => std::fs::write(&absent, "created").unwrap(),
                3 => std::fs::write(&leaf, "edit").unwrap(),
                _ => std::fs::remove_file(&leaf).unwrap(),
            }
            ledger
                .verify_seal(Some(vec![dir.join("sibling")]))
                .await
                .unwrap();
            assert!(ledger.seal_state().1);
            ledger.verify_seal(None).await.unwrap();
            assert!(!ledger.seal_state().1, "step {step}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// THE STUMBLE RECONCILES: a dropped batch (the watcher backend's
    /// report that events were lost) looks at the DISK. On an unchanged
    /// composition the look is a no-op — a digest match with what the
    /// daemon respects announces nothing. On a file that changed while
    /// the watcher was blind, the dropped edit lands its pending —
    /// announced and held.
    #[tokio::test]
    async fn a_stumbled_batch_reconciles_the_pending_against_the_file() {
        let _cell = crate::test_resources::server().await;
        let (ledger, path, grimoire) = ledger_with(GOOD);
        let (events, _) = broadcast::channel(16);
        let (batch_tx, batch_rx) = tokio::sync::mpsc::unbounded_channel::<DebounceEventResult>();
        let mut debouncer = idle_debouncer();
        let watched = BTreeSet::new();
        let (task_ledger, task_grimoire, task_events) =
            (Arc::clone(&ledger), grimoire, events.clone());
        tokio::spawn(async move {
            run_watch(
                batch_rx,
                task_ledger,
                task_grimoire,
                task_events,
                &mut debouncer,
                watched,
            )
            .await;
        });

        // The loop is up and the ledger at its boot digest. THE FIRST
        // STUMBLE over an UNCHANGED composition lands nothing: a digest
        // match with what the daemon respects is a no-op — the
        // reconcile never invents a change.
        let mut watcher = events.subscribe();
        let dropped: DebounceEventResult =
            Err(vec![notify_debouncer_full::notify::Error::generic(
                "kernel event queue overflow (simulated)",
            )]);
        batch_tx.send(dropped).expect("the stumble feeds the loop");
        let quiet = tokio::time::timeout(Duration::from_millis(300), watcher.recv()).await;
        assert!(
            quiet.is_err(),
            "an unchanged composition announces nothing: {quiet:?}"
        );

        // THE EDIT THE WATCHER NEVER SAW: the file changes while the
        // watcher is blind — its event was never delivered; only the
        // stumble report arrives. The reconcile lands the dropped
        // edit's pending — announced and held by the ledger.
        std::fs::write(&path, GOOD_OTHER).expect("rewrite the config");
        let dropped: DebounceEventResult =
            Err(vec![notify_debouncer_full::notify::Error::generic(
                "another stumble, this time an edit slipped through",
            )]);
        batch_tx.send(dropped).expect("the stumble feeds the loop");
        let announced = tokio::time::timeout(Duration::from_secs(2), watcher.recv())
            .await
            .expect("the stumble reconciled — the dropped edit's pending announced");
        assert!(
            matches!(announced, Ok(LifecycleEvent::ConfigChanged { .. })),
            "the announcement is the pending change: {announced:?}"
        );
        assert!(
            matches!(ledger.state(), PendingState::Pending { .. }),
            "the dropped edit lands its pending: {:?}",
            ledger.state()
        );
    }

    /// THE RESCAN NOTICE RECONCILES — the drop's real face: FSEvents
    /// reports lost events as a rescan demand at an ANCESTOR of the
    /// watches (`/`, the volume root), never a member's own path, so
    /// the member filter can never match it. An edit the watcher
    /// never saw still lands its pending when the notice arrives.
    #[tokio::test]
    async fn a_rescan_notice_reconciles_the_pending_against_the_file() {
        let _cell = crate::test_resources::server().await;
        let (ledger, path, grimoire) = ledger_with(GOOD);
        let (events, _) = broadcast::channel(16);
        let (batch_tx, batch_rx) = tokio::sync::mpsc::unbounded_channel::<DebounceEventResult>();
        let mut debouncer = idle_debouncer();
        let watched = BTreeSet::new();
        let (task_ledger, task_grimoire, task_events) =
            (Arc::clone(&ledger), grimoire, events.clone());
        tokio::spawn(async move {
            run_watch(
                batch_rx,
                task_ledger,
                task_grimoire,
                task_events,
                &mut debouncer,
                watched,
            )
            .await;
        });

        // The unseen edit, then the ancestor-named rescan notice —
        // FSEvents' drop report rides the volume root's path.
        let mut watcher = events.subscribe();
        std::fs::write(&path, GOOD_OTHER).expect("rewrite the config");
        let mut rescan = notify_debouncer_full::notify::Event::new(
            notify_debouncer_full::notify::EventKind::Other,
        )
        .set_flag(notify_debouncer_full::notify::event::Flag::Rescan);
        rescan.paths.push(std::path::PathBuf::from("/"));
        let batch: DebounceEventResult = Ok(vec![DebouncedEvent {
            event: rescan,
            time: std::time::Instant::now(),
        }]);
        batch_tx.send(batch).expect("the notice feeds the loop");

        let announced = tokio::time::timeout(Duration::from_secs(2), watcher.recv())
            .await
            .expect("the rescan notice reconciled — the unseen edit's pending announced");
        assert!(
            matches!(announced, Ok(LifecycleEvent::ConfigChanged { .. })),
            "the announcement is the pending change: {announced:?}"
        );
        assert!(
            matches!(ledger.state(), PendingState::Pending { .. }),
            "the unseen edit lands its pending: {:?}",
            ledger.state()
        );
    }

    /// THE MEMBER FILTER: a batch naming the root, an include file, or
    /// a rename-over of either trips the watch; a sibling in the same
    /// directory (a snapshot, a seed) never does.
    #[test]
    fn the_touch_filter_names_members_and_their_renames_only() {
        use notify_debouncer_full::notify::Event;
        use notify_debouncer_full::notify::EventKind;
        let root = PathBuf::from("/cfg/necroproc.yaml");
        let include = PathBuf::from("/cfg/extra.yaml");
        let event_at = |path: &std::path::Path| {
            vec![DebouncedEvent {
                event: Event::new(EventKind::Other).add_path(path.to_path_buf()),
                time: std::time::Instant::now(),
            }]
        };
        let members = vec![include.clone()];

        assert!(
            touches_config(&event_at(&root), &root, &members),
            "the root"
        );
        assert!(
            touches_config(&event_at(&include), &root, &members),
            "an include file"
        );
        // THE RENAME LAW: a rename event's new path lands in the
        // member's parent WITH the member's file name — the
        // temp-then-atomic-replace shape arrives as the member's own
        // path (an exact match) or as a sibling spelling of it.
        assert!(
            is_rename_of(&PathBuf::from("/cfg/extra.yaml"), &include),
            "same name, same parent: the rename lands on the member"
        );
        assert!(
            !is_rename_of(&PathBuf::from("/cfg/renamed.yaml"), &include),
            "a different file name is never the member"
        );
        // THE SIBLING: never a member.
        assert!(
            !touches_config(
                &event_at(&PathBuf::from("/cfg/snapshot.yaml")),
                &root,
                &members
            ),
            "a sibling file in the config dir never trips the pending"
        );
    }

    /// THE RE-TARGET: the watch set follows the ledger's CURRENT
    /// composition. A ledger whose boot composed two files seeds the
    /// members; `watch_member` records every handle it took (the file
    /// beside its parent) and a second pass over the same set adds
    /// nothing (dedup).
    #[test]
    fn the_watch_set_tracks_the_composition_and_dedups() {
        let (ledger, _path, _grimoire) = ledger_with(GOOD);
        let members = ledger.composed_files();
        assert_eq!(members.len(), 1, "the single-file composition: {members:?}");

        let mut watched = Default::default();
        let mut debouncer = idle_debouncer();
        for member in &members {
            super::watch_member(&mut debouncer, member, &mut watched);
        }
        // The file beside its parent — two handles per member.
        assert_eq!(watched.len(), 2, "file + parent: {watched:?}");
        // THE DEDUP: a second pass adds nothing.
        for member in &members {
            super::watch_member(&mut debouncer, member, &mut watched);
        }
        assert_eq!(watched.len(), 2, "the second pass is a no-op");
    }

    /// A composed fixture (root + include) for the re-target's set law.
    fn ledger_with_include() -> (Arc<ConfigLedger>, PathBuf, PathBuf) {
        static FILE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = FILE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("necroproc-watch-comp-{}-{seq}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("necroproc.yaml");
        let include = dir.join("extra.yaml");
        std::fs::write(
            &path,
            "includes: [extra.yaml]\nprocesses:\n  - name: one\n    cmd: /usr/bin/true\n",
        )
        .expect("write root config");
        std::fs::write(
            &include,
            "processes:\n  - name: two\n    cmd: /usr/bin/true\n",
        )
        .expect("write include");
        let loaded = crate::config::load(&path).expect("parses");
        let dir = loaded.dir.clone();
        let home = dirs::home_dir().expect("home");
        let resolved = crate::config::normalize(loaded, &home).expect("normalizes");
        let server =
            crate::config::resolve_server(resolved.server.as_ref(), &dir, &home, (None, None))
                .expect("resolves");
        (
            Arc::new(ConfigLedger::boot(
                path.clone(),
                resolved,
                server,
                home,
                (None, None),
            )),
            path,
            include,
        )
    }

    /// THE RE-TARGET'S SET LAW over a composition: the boot's members
    /// (root + include, each beside its parent) join the watch set.
    #[test]
    fn the_watch_set_joins_every_composed_member() {
        let _cell = crate::test_resources::server_sync();
        let (ledger, path, include) = ledger_with_include();
        let members = ledger.composed_files();
        assert_eq!(
            members.len(),
            2,
            "the composed set: root beside include — {members:?}"
        );
        // Canonical spellings — the temp dir's symlinked prefix never
        // changes the law.
        let canonical = |path: &PathBuf| std::fs::canonicalize(path).expect("canonical member");
        assert!(
            members.contains(&canonical(&path)),
            "the root rides the set"
        );
        assert!(
            members.contains(&canonical(&include)),
            "the include rides the set"
        );

        let mut watched = Default::default();
        let mut debouncer = idle_debouncer();
        super::retarget(&mut debouncer, &ledger, &mut watched);
        // Two handles per member, deduped (both members share a parent).
        assert_eq!(
            watched.len(),
            3,
            "two files + the shared parent: {watched:?}"
        );
    }

    /// THE PURE STROKE (122): a settled edit speaking a SERVER env
    /// file is classified by the cell's resolved paths (the rename
    /// law beside them), and the stroke bumps every process's
    /// watcher through the extracted tick — the count is the log
    /// line's fact, no process restarts (nothing here touches the
    /// grimoire's views or the ledger's pending).
    #[test]
    fn a_settled_server_env_file_edit_bumps_the_watchers_and_restarts_nothing() {
        let _cell = crate::test_resources::server_sync();
        let (ledger, _path, grimoire) = ledger_with(GOOD);
        let dir = ledger
            .path()
            .parent()
            .expect("the fixture dir")
            .to_path_buf();
        let server_file = dir.join("daemon.env");
        std::fs::write(&server_file, "PORT=8080\n").expect("write the server env file");

        // THE CELL HOLDS THE RAW LAYER; the resolved path joins the
        // stroke's classification set.
        crate::config::install_server_layer(Some(crate::config::ServerLayer {
            root_dir: dir.clone(),
            env_files: vec![crate::config::EnvFile::Path(PathBuf::from("./daemon.env"))],
            env: crate::config::EnvMap::default(),
        }));

        // THE CLASSIFICATION: the file's own path speaks; a sibling
        // does not; a rename-over (same name, same parent) does.
        let batch = |path: &PathBuf| {
            vec![DebouncedEvent {
                event: notify_debouncer_full::notify::Event::new(
                    notify_debouncer_full::notify::EventKind::Other,
                )
                .add_path(path.clone()),
                time: std::time::Instant::now(),
            }]
        };
        assert!(
            super::touches_server_file(&batch(&server_file)),
            "the server file's own event speaks"
        );
        assert!(
            !super::touches_server_file(&batch(&dir.join("sibling.env"))),
            "a sibling's event does not"
        );
        let renamed = dir.join("daemon.env"); // the rename-over's NEW path
        assert!(
            super::touches_server_file(&batch(&renamed)),
            "the rename-over's new path speaks"
        );

        // THE STROKE: every process's watcher re-targets through the
        // extracted tick — the subscriber sees the bump, the count is
        // the grimoire's size, and nothing else moved (the pending is
        // untouched — `/config/pending` would read `none`).
        let meta = grimoire
            .metadata
            .read()
            .get(&crate::entity::ProcessName::new("one"))
            .expect("the process's metadata")
            .clone();
        let mut generation = meta.watch_generation.subscribe();
        assert_eq!(*generation.borrow_and_update(), 0, "no stroke yet");
        let count = super::bump_all_watchers(&grimoire);
        assert_eq!(count, 1, "the log line's fact: every watcher bumped");
        assert_eq!(
            *generation.borrow_and_update(),
            1,
            "the watcher's tick landed"
        );
        assert_eq!(
            ledger.state(),
            crate::config::reload::PendingState::None,
            "no pending lands — the edit is not a config edit"
        );

        // CLEANUP: the cell cleared.
        crate::config::install_server_layer(None);
    }

    /// THE EXEMPTION (148): the client's setting file is a sibling the
    /// daemon never reads — a settled edit on it (the file's own event
    /// or a rename-over's arrival in the watched parent) is neither a
    /// composed member nor a server env file: NO pending lands, NO
    /// announcement speaks. The daemon keeps its blindness even
    /// though the watched parent directory hears every event.
    #[tokio::test]
    async fn a_setting_file_edit_lands_no_pending() {
        let _cell = crate::test_resources::server().await;
        let (ledger, _path, grimoire) = ledger_with(GOOD);
        let dir = ledger
            .path()
            .parent()
            .expect("the fixture dir")
            .to_path_buf();
        let setting = dir.join(crate::config::setting::FILE_NAME);
        std::fs::write(&setting, "ring_capacity = 5\n").expect("write the sibling");

        // THE FILTER'S LAW first: the setting file's own event and
        // the rename-over's new path never speak a composed member.
        let batch = |p: &PathBuf| {
            vec![DebouncedEvent {
                event: notify_debouncer_full::notify::Event::new(
                    notify_debouncer_full::notify::EventKind::Other,
                )
                .add_path(p.clone()),
                time: std::time::Instant::now(),
            }]
        };
        assert!(
            !touches_config(&batch(&setting), ledger.path(), &ledger.composed_files()),
            "the setting file is not a member"
        );
        assert!(
            !touches_server_file(&batch(&setting)),
            "the setting file is not a server env file either"
        );

        // AND THE LOOP AGREES: the event feeds the watch, the
        // announcement channel stays silent, the ledger stays empty.
        let (events, _) = broadcast::channel(16);
        let (batch_tx, batch_rx) = tokio::sync::mpsc::unbounded_channel::<DebounceEventResult>();
        let mut debouncer = idle_debouncer();
        let watched = BTreeSet::new();
        let (task_ledger, task_grimoire, task_events) =
            (Arc::clone(&ledger), grimoire, events.clone());
        tokio::spawn(async move {
            run_watch(
                batch_rx,
                task_ledger,
                task_grimoire,
                task_events,
                &mut debouncer,
                watched,
            )
            .await;
        });
        let mut watcher = events.subscribe();
        batch_tx
            .send(Ok(batch(&setting)))
            .expect("the sibling's event feeds the loop");
        let quiet = tokio::time::timeout(Duration::from_millis(400), watcher.recv()).await;
        assert!(
            quiet.is_err(),
            "a setting-file edit announces nothing: {quiet:?}"
        );
        assert_eq!(
            ledger.state(),
            crate::config::reload::PendingState::None,
            "no pending lands — the daemon never hears the file"
        );
    }
}
