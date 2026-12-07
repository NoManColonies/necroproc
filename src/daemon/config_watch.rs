//! The config watcher: the daemon watches its resolved
//! config path — the file it booted from — and every settled edit
//! becomes THE pending config. The rules the watch obeys:
//!
//! - LAST ONE WINS: the ledger's pending slot is a slot, not a queue;
//!   rapid successive edits land one pending — the newest content.
//! - An INVALID config is a pending state too (a pending ERROR,
//!   verbatim) — the daemon keeps running on the old config without
//!   interruption.
//! - The FILE and its PARENT directory are both watched (editors
//!   write through rename-over; the parent catches the swap), and the
//!   debounce settles editor multi-part writes into one observe. The
//!   event filter names the config path only — a sibling file in the
//!   config dir (a snapshot, a seed) never trips the pending.
//! - Watching is robustness, not liveness: a watcher that cannot
//!   start warns and the daemon runs on (the file is still the
//!   acknowledge's source of truth — the verbs re-read nothing; the
//!   pending simply never arrives).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use notify_debouncer_full::DebounceEventResult;
use notify_debouncer_full::DebouncedEvent;
use notify_debouncer_full::notify::RecursiveMode;
use tokio::sync::broadcast;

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
/// beat re-observes the file itself: a digest match (respected, or the
/// held pending's own content) lands nothing, a lagging edit lands its
/// pending.
const RECONCILE_BEAT: Duration = Duration::from_secs(2);

/// Spawn the watch: the file + its parent, debounced, feeding the
/// ledger; every settled observe announces on the lifecycle hub.
/// Runs for the daemon's life (the sender half of the channel lives
/// in the spawned task — when the runtime drops, the task unwinds).
pub(crate) fn spawn_config_watcher(
    ledger: Arc<ConfigLedger>,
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

    let path = ledger.path().to_path_buf();
    if let Err(error) = debouncer.watch(&path, RecursiveMode::NonRecursive) {
        tracing::warn!(
            config = %path.display(),
            error = %error,
            "the config file itself could not be watched; the daemon runs on"
        );
        return;
    }
    // The parent directory: rename-over saves (the editor's atomic
    // replace) surface here. Sibling events are filtered below.
    if let Some(parent) = path.parent()
        && let Err(error) = debouncer.watch(parent, RecursiveMode::NonRecursive)
    {
        tracing::warn!(
            dir = %parent.display(),
            error = %error,
            "the config's directory could not be watched — rename-over \
             saves may be missed; the daemon runs on"
        );
    }

    // The reconcile beat: the debounced stream is the FAST path; the
    // beat is the truth. An edit the stream silently lost still lands
    // its pending within one beat.
    let beat_ledger = Arc::clone(&ledger);
    let beat_events = events.clone();
    tokio::spawn(async move {
        // The debouncer stays alive for the daemon's life.
        let _keep_alive = debouncer;
        run_watch_loop(batch_rx, ledger, events).await;
    });

    tokio::spawn(async move {
        let mut beat = tokio::time::interval(RECONCILE_BEAT);
        beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // The first tick fires immediately — the boot just read the
        // file; prime it away.
        beat.tick().await;
        loop {
            beat.tick().await;
            if let Ok(raw) = std::fs::read(beat_ledger.path())
                && let Some(announcement) = beat_ledger.reconcile(&raw)
            {
                announce_landed(&beat_events, &announcement);
            }
        }
    });
}

/// The watch loop: settled batches reconcile the ledger against the
/// file. A settled edit that names the config lands its pending. A
/// lost-events report reconciles too, in either of its two shapes:
/// the watcher backend's ERROR batch (a stumble) and the RESCAN
/// notice — FSEvents' drop demand riding an ancestor's path, which
/// the config filter can never match. Either way the file itself is
/// looked at: an unchanged file lands nothing (a digest match is a
/// no-op), a dropped edit lands its pending. The lag is reconciled,
/// never permanent.
async fn run_watch_loop(
    mut batches: tokio::sync::mpsc::UnboundedReceiver<DebounceEventResult>,
    ledger: Arc<ConfigLedger>,
    events: broadcast::Sender<LifecycleEvent>,
) {
    let path = ledger.path().to_path_buf();
    while let Some(result) = batches.recv().await {
        match result {
            Ok(batch) => {
                if touches_config(&batch, &path) || needs_rescan(&batch) {
                    announce(&ledger, &events);
                }
            }
            Err(errors) => {
                for error in errors {
                    tracing::warn!(
                        error = %error,
                        "the config watcher stumbled; the pending may lag the file"
                    );
                }
                announce(&ledger, &events);
            }
        }
    }
}

/// Does this settled batch speak the CONFIG FILE (not a sibling)?
/// Both the file's own events and the parent-dir rename events that
/// name it count.
fn touches_config(batch: &[DebouncedEvent], config: &Path) -> bool {
    batch.iter().any(|event| {
        event
            .paths
            .iter()
            .any(|path| path == config || is_rename_of(path, config))
    })
}

/// Does this settled batch speak the RESCAN notice? FSEvents reports
/// dropped events (a user- or kernel-level drop under a parallel
/// write storm) as a rescan demand at an ANCESTOR of the watches — a
/// path the config filter can never match. The contract is "assume
/// any file might have been modified": the file itself is looked at,
/// and an unchanged look lands nothing.
fn needs_rescan(batch: &[DebouncedEvent]) -> bool {
    batch.iter().any(|event| event.event.need_rescan())
}

/// A rename event names the OLD and NEW paths — the new one lands in
/// the watched parent with the config's file name.
fn is_rename_of(path: &Path, config: &Path) -> bool {
    path.file_name().is_some()
        && path.file_name() == config.file_name()
        && path.parent() == config.parent()
}

/// One settled edit: re-read → the ledger's pending (last one wins) →
/// the lifecycle announcement. The read failure (a file deleted
/// mid-edit) is a pending ERROR like any other. This is also THE
/// MANUAL RESCAN's body: `POST /config/rescan` runs this exact stroke
/// on demand (minus the debounce) — the accidental-discard rescue.
pub(crate) fn announce(ledger: &ConfigLedger, events: &broadcast::Sender<LifecycleEvent>) {
    // A no-op write (the digest matches what the daemon respects) is
    // not a change: nothing lands, nothing announces.
    let Some(announcement) = (match std::fs::read(ledger.path()) {
        Ok(raw) => ledger.observe(&raw),
        Err(error) => ledger.observe_unreadable(error.to_string()),
    }) else {
        return;
    };
    announce_landed(events, &announcement);
}

/// The announcement's send half: the landed change named on the
/// lifecycle hub (the watcher's info line and the event share one
/// truth). The event path and the reconcile beat both land through
/// here.
fn announce_landed(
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
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use notify_debouncer_full::DebounceEventResult;
    use notify_debouncer_full::DebouncedEvent;
    use tokio::sync::broadcast;

    use super::ConfigLedger;
    use super::run_watch_loop;
    use crate::config::reload::PendingState;
    use crate::wire::LifecycleEvent;

    /// A ledger over a real temp file (the stumble reconciles against
    /// the FILE — its truth is the subject).
    fn ledger_with(body: &str) -> (Arc<ConfigLedger>, PathBuf) {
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
        (
            Arc::new(ConfigLedger::boot(
                path.clone(),
                resolved,
                server,
                home,
                (None, None),
            )),
            path,
        )
    }

    const GOOD: &str = "processes:\n  - name: one\n    cmd: /usr/bin/true\n";
    const GOOD_OTHER: &str = "processes:\n  - name: two\n    cmd: /usr/bin/true\n";

    /// THE STUMBLE RECONCILES: a dropped batch (the watcher backend's
    /// report that events were lost) looks at the file itself. On an
    /// unchanged file the look is a no-op — a digest match with what
    /// the daemon respects announces nothing. On a file that changed
    /// while the watcher was blind, the dropped edit lands its
    /// pending — announced and held.
    #[tokio::test]
    async fn a_stumbled_batch_reconciles_the_pending_against_the_file() {
        let (ledger, path) = ledger_with(GOOD);
        let (events, _) = broadcast::channel(16);
        let (batch_tx, batch_rx) = tokio::sync::mpsc::unbounded_channel::<DebounceEventResult>();
        tokio::spawn(run_watch_loop(
            batch_rx,
            Arc::clone(&ledger),
            events.clone(),
        ));

        // The loop is up and the ledger at its boot digest. THE FIRST
        // STUMBLE over an UNCHANGED file lands nothing: a digest match
        // with what the daemon respects is a no-op — the reconcile
        // never invents a change.
        let mut watcher = events.subscribe();
        let dropped: DebounceEventResult =
            Err(vec![notify_debouncer_full::notify::Error::generic(
                "kernel event queue overflow (simulated)",
            )]);
        batch_tx.send(dropped).expect("the stumble feeds the loop");
        let quiet = tokio::time::timeout(Duration::from_millis(300), watcher.recv()).await;
        assert!(
            quiet.is_err(),
            "an unchanged file announces nothing: {quiet:?}"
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
    /// watches (`/`, the volume root), never the config's own path, so
    /// the config filter can never match it. An edit the watcher
    /// never saw still lands its pending when the notice arrives.
    #[tokio::test]
    async fn a_rescan_notice_reconciles_the_pending_against_the_file() {
        let (ledger, path) = ledger_with(GOOD);
        let (events, _) = broadcast::channel(16);
        let (batch_tx, batch_rx) = tokio::sync::mpsc::unbounded_channel::<DebounceEventResult>();
        tokio::spawn(run_watch_loop(
            batch_rx,
            Arc::clone(&ledger),
            events.clone(),
        ));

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
}
