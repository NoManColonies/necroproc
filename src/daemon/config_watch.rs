//! The config watcher (Phase 11.1): the daemon watches its resolved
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

    tokio::spawn(async move {
        // The debouncer stays alive for the daemon's life.
        let _keep_alive = debouncer;
        let mut batches = batch_rx;
        while let Some(result) = batches.recv().await {
            match result {
                Ok(batch) => {
                    if touches_config(&batch, &path) {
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
                }
            }
        }
    });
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
        digest: announcement.digest,
        kind,
        message,
    });
}
