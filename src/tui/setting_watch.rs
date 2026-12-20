//! The setting file's ear: the TUI's live watch over its own
//! settings — the daemon watcher's discipline carried to the client's
//! file. The resolved setting path is watched (the file beside its
//! parent — editors write through rename-over), every settled change
//! re-reads the DISK (events are triggers, the disk is the truth),
//! and the read speaks a [`Stroke`] to the window loop: a good read
//! applies per field with no confirmation and no pending (the
//! daemon's pending-then-apply flow is precisely what the client file
//! skips), an unusable file speaks the footer note and the session
//! keeps its last-good face, a vanished file speaks the note too —
//! the layering re-resolves at the next boot. The laws the watch
//! obeys (the daemon watcher's own):
//!
//! - LAST ONE WINS: the strokes flow from sequential disk reads —
//!   rapid edits land one apply, the newest content, never a queue.
//! - A content no-op gate eats save-without-edit noise: a settled
//!   look whose content matches the last handled one speaks nothing.
//! - The ear is robustness, not liveness: a watcher that cannot
//!   start warns and the session keeps the boot's face until a boot
//!   re-reads. The CLI verbs watch nothing — each invocation reads
//!   fresh; the watch is the TUI window's loop alone.
//!
//! The daemon never hears the file: its watch-set is the composed
//! config members and the server layer's env files, and a sibling
//! with a different name is neither — a settled setting-file edit
//! lands no daemon pending (the daemon watcher's own member filter).

use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use notify_debouncer_full::DebounceEventResult;
use notify_debouncer_full::DebouncedEvent;
use notify_debouncer_full::Debouncer;
use notify_debouncer_full::RecommendedCache;
use notify_debouncer_full::notify::RecommendedWatcher;
use notify_debouncer_full::notify::RecursiveMode;
use tokio::sync::mpsc::UnboundedSender;

use crate::config::Ui;

use super::LOG_TARGET;
use super::monitor::Monitor;
use super::note::Note;
use super::session::Session;

/// The debouncer's concrete type (`new_debouncer`'s return): the ear
/// holds it for its life — nothing re-targets (the watched set is one
/// file and its parent, fixed at spawn).
type Watcher = Debouncer<RecommendedWatcher, RecommendedCache>;

/// The debounce window: an edit batch counts as settled after this
/// much quiet — the same shape the daemon's watcher speaks (editors
/// write in pieces and through rename-over; the parent-dir watch plus
/// this window fold the storm into one observe).
const DEBOUNCE: Duration = Duration::from_millis(250);

/// One settled look's verdict, spoken to the window loop.
#[derive(Debug)]
pub(super) enum Stroke {
    /// A good read with NEW content — the fields apply per consumer,
    /// no confirmation, no pending.
    Applied(Box<Ui>),
    /// A present-but-unusable file — the prose names the file and
    /// carries the parse error verbatim; the session keeps its face.
    Failed(String),
    /// The file vanished — the note speaks, the face keeps, the
    /// next boot re-reads the layering (the yaml's `[ui]` may speak
    /// again there).
    Removed,
}

/// Arm the ear: the resolved setting path watched for the window's
/// life, settled changes feeding the loop's channel. The boot's read
/// is already the session's face, so the file's content at spawn is
/// recorded as handled — the first settled look is a no-op unless the
/// file moved since. A watcher that cannot start warns and quits —
/// the channel drops, the loop's arm retires, the values stay the
/// boot's until a boot re-reads.
pub(super) fn spawn(path: PathBuf, strokes: UnboundedSender<Stroke>) {
    let (batch_tx, batch_rx) = tokio::sync::mpsc::unbounded_channel::<DebounceEventResult>();
    let mut debouncer = match notify_debouncer_full::new_debouncer(DEBOUNCE, None, batch_tx) {
        Ok(debouncer) => debouncer,
        Err(error) => {
            tracing::warn!(
                target: LOG_TARGET,
                error = %error,
                "the settings ear could not start — the session keeps the \
                 boot's face; the next boot re-reads the file"
            );
            return;
        }
    };
    // The watch: the file beside its parent — the rename-over saves
    // land in the parent (the daemon watcher's own shape).
    let mut watched = BTreeSet::new();
    watch_member(&mut debouncer, &path, &mut watched);
    // The seed: the boot's readers already applied this content.
    let handled = std::fs::read_to_string(&path).ok();
    tokio::spawn(async move {
        run(batch_rx, path, strokes, handled).await;
        // The debouncer stays alive for the window's life (the task's
        // own scope holds it — nothing re-targets a fixed set).
        drop(debouncer);
    });
}

/// One watch handle: the member file itself (only while it stands —
/// an absent file's watch is notify's refusal, and the parent's
/// watch below carries the appearance event) plus its parent
/// directory (rename-over saves land in the parent). Warnings never
/// stop the window — the ear is robustness, not liveness.
fn watch_member(debouncer: &mut Watcher, member: &Path, watched: &mut BTreeSet<PathBuf>) {
    if watched.insert(member.to_path_buf())
        && member.exists()
        && let Err(error) = debouncer.watch(member, RecursiveMode::NonRecursive)
    {
        tracing::warn!(
            target: LOG_TARGET,
            setting = %member.display(),
            error = %error,
            "the settings file could not be watched — edits will not apply \
             live; the session keeps the boot's face"
        );
    }
    if let Some(parent) = member.parent()
        && watched.insert(parent.to_path_buf())
        && let Err(error) = debouncer.watch(parent, RecursiveMode::NonRecursive)
    {
        tracing::warn!(
            target: LOG_TARGET,
            dir = %parent.display(),
            error = %error,
            "the settings file's directory could not be watched — rename-over \
             saves may be missed; the session keeps the boot's face"
        );
    }
}

/// The watch loop: settled batches and stumble reports, one task. A
/// settled change that names the file (or a rescan demand, or a
/// stumble report — either way the DISK is looked at) settles one
/// read. A failed send (the window ended — the receiver is gone)
/// retires the ear.
async fn run(
    mut batches: tokio::sync::mpsc::UnboundedReceiver<DebounceEventResult>,
    path: PathBuf,
    strokes: UnboundedSender<Stroke>,
    mut handled: Option<String>,
) {
    while let Some(result) = batches.recv().await {
        match result {
            Ok(batch) => {
                if (touches(&batch, &path) || needs_rescan(&batch))
                    && !settle(&path, &strokes, &mut handled)
                {
                    return;
                }
            }
            Err(errors) => {
                for error in errors {
                    tracing::warn!(
                        target: LOG_TARGET,
                        error = %error,
                        "the settings ear stumbled; the file's truth may lag"
                    );
                }
                if !settle(&path, &strokes, &mut handled) {
                    return;
                }
            }
        }
    }
}

/// Does this settled batch speak the setting file (its own events and
/// the parent-dir rename events that name it)? A sibling in the same
/// directory — a snapshot, another config — never does.
fn touches(batch: &[DebouncedEvent], member: &Path) -> bool {
    batch.iter().any(|event| {
        event
            .paths
            .iter()
            .any(|path| path == member || is_rename_of(path, member))
    })
}

/// A rename event names the OLD and NEW paths — the new one lands in
/// the watched parent with the member's file name (the temp-then-
/// atomic-replace shape arrives as the member's own path).
fn is_rename_of(path: &Path, member: &Path) -> bool {
    path.file_name().is_some()
        && path.file_name() == member.file_name()
        && path.parent() == member.parent()
}

/// Does this settled batch speak the RESCAN notice? FSEvents reports
/// dropped events as a rescan demand at an ancestor of the watches —
/// a path the member filter can never match. The disk is looked at,
/// and an unchanged look speaks nothing (the content gate).
fn needs_rescan(batch: &[DebouncedEvent]) -> bool {
    batch.iter().any(|event| event.event.need_rescan())
}

/// ONE SETTLED LOOK: read the file whole (the disk is the truth),
/// gate on the content (a match with the last handled read speaks
/// nothing — save-without-edit noise and replays die here), classify
/// what remains, and send. A read refusal reads as the absence: the
/// file is gone. `false` only when the send failed — the window
/// ended, the ear retires.
fn settle(path: &Path, strokes: &UnboundedSender<Stroke>, handled: &mut Option<String>) -> bool {
    match next_stroke(path, handled) {
        Some(stroke) => strokes.send(stroke).is_ok(),
        None => true,
    }
}

/// The pure core of the settled look — the read, the gate, the
/// classification (unit-testable without the watcher): `Some` when
/// the content moved past what was last handled.
fn next_stroke(path: &Path, handled: &mut Option<String>) -> Option<Stroke> {
    let content = std::fs::read_to_string(path).ok();
    if content == *handled {
        return None;
    }
    let stroke = match &content {
        None => Stroke::Removed,
        Some(text) => match toml::from_str::<Ui>(text) {
            Ok(ui) => Stroke::Applied(Box::new(ui)),
            Err(error) => Stroke::Failed(format!(
                "{} reads no settings ({}) — the session keeps its face",
                path.display(),
                error
            )),
        },
    };
    *handled = content;
    Some(stroke)
}

/// THE STROKE'S LANDING: the window loop's arm — each field at its
/// own consumer, the failure and the removal at the footer's note
/// (the session keeps its face either way; a broken edit never lands
/// defaults under a running window, and the ear stays alive — the
/// fixing edit applies when it settles).
pub(super) fn apply(
    stroke: Stroke,
    path: &Path,
    state: &mut Session,
    monitor: &mut Monitor,
    tee: &crate::util::logging::RingTee,
) {
    match stroke {
        Stroke::Applied(ui) => {
            // THE THEME: the snapshot swaps whole (the missing names
            // read the mode's default — the boot's own leniency, hot),
            // the mode re-resolves through the source chain (the env
            // still first; `system` re-asks the machine once), and the
            // session's own picks clear — the file is the source of
            // truth the moment it changes.
            let (snapshot, source) = super::theme::snapshot_of(&ui);
            let mode = super::theme::state_of(source);
            state.apply_file_theme(snapshot, mode);
            // THE GLYPHS: the file's layer re-resolved beneath the
            // boot's flag and the env's word — a different face
            // re-seats the chrome's.
            let face = crate::cli::glyphs::reresolve(ui.glyphs);
            if !std::ptr::eq(face, monitor.glyphs) {
                monitor.glyphs = face;
            }
            // THE RING: the file's layer re-resolved the same way — a
            // new winner re-seats the ring (a shrink keeps the newest,
            // a grow raises the ceiling) and the page's title re-cuts.
            let capacity = super::capacity::reresolve(ui.ring_capacity);
            if capacity != tee.capacity() {
                tee.reseat(capacity);
                state.logs.reseat();
            }
            // SKIP INTRO is a boot-only knob: the value stores (the
            // file holds it; the next boot reads it), nothing moves
            // mid-session.
            tracing::info!(target: LOG_TARGET, "the settings file settled — applied");
            // THE OFFER'S LAW, LIVE: the file exists now — a standing
            // migration prompt has lost its premise and retires (the
            // question answered itself).
            if matches!(
                state.modal,
                Some(super::modal::Kind::Confirm {
                    action: super::modal::ConfirmAction::Migrate { .. },
                    ..
                })
            ) {
                state.modal = None;
            }
        }
        Stroke::Failed(prose) => {
            // THE FAILURE: the parse error's prose at the footer's
            // note (latest-wins, acknowledged by the next keypress),
            // the permanent line in the ring — and the face keeps:
            // nothing applies, the last-good values stand.
            tracing::warn!(target: LOG_TARGET, "{prose}");
            state.note = Some(Note::new(prose, tokio::time::Instant::now()));
            state.rearm_note();
        }
        Stroke::Removed => {
            // THE REMOVAL: the same note shape — the session keeps its
            // face; the next boot re-reads the layering (the yaml's
            // `[ui]` may speak again there). No re-resolution to the
            // defaults mid-session.
            let prose = format!(
                "{} is gone — the session keeps its face; the next boot reads \
                 the layering anew",
                path.display()
            );
            tracing::warn!(target: LOG_TARGET, "{prose}");
            state.note = Some(Note::new(prose, tokio::time::Instant::now()));
            state.rearm_note();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::path::PathBuf;
    use std::time::Duration;

    use notify_debouncer_full::DebouncedEvent;
    use tokio::sync::mpsc::unbounded_channel;

    use super::Stroke;
    use super::is_rename_of;
    use super::next_stroke;
    use super::spawn;
    use super::touches;

    /// A temp setting file for one test — the house's own peek-test
    /// shape: write, use, clean (the manual tail keeps the passing
    /// path harmless when the unwind guard is absent).
    fn setting_with(body: &str, tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "necroproc-ear-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        let path = dir.join(crate::config::setting::FILE_NAME);
        std::fs::write(&path, body).expect("write the setting fixture");
        path
    }

    /// The ear armed over a live temp file — the real debouncer, the
    /// real watch, the strokes collected on a channel.
    fn ear(path: PathBuf) -> tokio::sync::mpsc::UnboundedReceiver<Stroke> {
        let (tx, rx) = unbounded_channel::<Stroke>();
        spawn(path, tx);
        rx
    }

    /// A settled edit arrives as the file's own event — the batch of
    /// debounced events the loop reads.
    fn edit_at(path: &Path) -> Vec<DebouncedEvent> {
        vec![DebouncedEvent {
            event: notify_debouncer_full::notify::Event::new(
                notify_debouncer_full::notify::EventKind::Other,
            )
            .add_path(path.to_path_buf()),
            time: std::time::Instant::now(),
        }]
    }

    // ----------------------------------------------------------------
    // THE PURE CORE: the settled look's read, gate, classification.
    // ----------------------------------------------------------------

    /// THE CLASSIFICATION: a good read applies, a broken one speaks
    /// the failure's prose (the file named, the error verbatim), a
    /// vanished one speaks the removal — and a read identical to the
    /// handled one speaks NOTHING (the no-op gate).
    #[test]
    fn the_settled_look_classifies_apply_failure_and_removal() {
        let path = setting_with("ring_capacity = 4321\n", "classify");

        // The seed: the boot's content is handled — the same look
        // speaks nothing.
        let mut handled = std::fs::read_to_string(&path).ok();
        assert!(
            next_stroke(&path, &mut handled).is_none(),
            "the seed's own content is a no-op"
        );

        // A good edit applies.
        std::fs::write(&path, "ring_capacity = 7\n").expect("rewrite");
        let Stroke::Applied(ui) = next_stroke(&path, &mut handled).expect("the edit applies")
        else {
            panic!("a good read is an apply");
        };
        assert_eq!(ui.ring_capacity, Some(7), "the file's truth");

        // THE GATE: the same content again — nothing.
        assert!(next_stroke(&path, &mut handled).is_none());

        // A broken edit speaks the prose.
        std::fs::write(&path, "ring_capacity = ").expect("write the broken edit");
        let Stroke::Failed(prose) = next_stroke(&path, &mut handled).expect("the failure speaks")
        else {
            panic!("a broken read is a failure");
        };
        assert!(prose.contains("reads no settings"), "{prose:?}");
        assert!(prose.contains("the session keeps its face"), "{prose:?}");

        // The removal speaks.
        std::fs::remove_file(&path).expect("remove");
        assert!(matches!(
            next_stroke(&path, &mut handled),
            Some(Stroke::Removed)
        ));

        // And the absence is the settled truth now — no second note.
        assert!(next_stroke(&path, &mut handled).is_none());
        std::fs::remove_dir_all(path.parent().expect("the temp dir")).ok();
    }

    /// THE APPEARANCE: a file absent at the seed, created under a
    /// live ear, is the same stroke as an edit — the apply lands.
    #[test]
    fn a_file_created_after_the_seed_applies() {
        let path = setting_with("seed", "appearance");
        std::fs::remove_file(&path).expect("remove the seed");
        let mut handled = None;
        assert!(next_stroke(&path, &mut handled).is_none(), "absent: quiet");
        std::fs::write(&path, "[theme]\ndefault = \"light\"\n").expect("create");
        let Stroke::Applied(ui) = next_stroke(&path, &mut handled).expect("the creation applies")
        else {
            panic!("a created file is an apply");
        };
        assert_eq!(
            ui.theme.expect("the theme set").default,
            Some(crate::config::DefaultMode::Light)
        );
        std::fs::remove_dir_all(path.parent().expect("the temp dir")).ok();
    }

    /// THE TOUCH FILTER: the file's own events and the rename-overs
    /// that name it speak; a sibling in the same directory never does.
    #[test]
    fn the_touch_filter_names_the_file_and_its_renames_only() {
        let path = setting_with("x", "filter");
        let sibling = path.parent().expect("dir").join("sibling.toml");

        assert!(touches(&edit_at(&path), &path), "the file's own event");
        assert!(
            !touches(&edit_at(&sibling), &path),
            "a sibling's event does not"
        );
        // THE RENAME LAW: same name, same parent — the rename-over's
        // new path IS the member; a different name never is.
        assert!(
            is_rename_of(&path, &path),
            "same name, same parent: the rename lands on the member"
        );
        assert!(
            !is_rename_of(&sibling, &path),
            "a different file name is never the member"
        );
        // THE RESCAN NOTICE: the ancestor-named demand is looked at
        // regardless (the disk is the truth).
        let mut rescan = notify_debouncer_full::notify::Event::new(
            notify_debouncer_full::notify::EventKind::Other,
        )
        .set_flag(notify_debouncer_full::notify::event::Flag::Rescan);
        rescan.paths.push(PathBuf::from("/"));
        let batch = vec![DebouncedEvent {
            event: rescan,
            time: std::time::Instant::now(),
        }];
        assert!(
            !touches(&batch, &path),
            "the notice names no member — the rescan arm looks instead"
        );
        std::fs::remove_dir_all(path.parent().expect("the temp dir")).ok();
    }

    // ----------------------------------------------------------------
    // THE LIVE EAR: the real debouncer over a real file.
    // ----------------------------------------------------------------

    /// THE EAR HEARS: a settled edit after the boot lands its apply —
    /// the newest content, no confirmation in sight.
    #[tokio::test]
    async fn a_settled_edit_lands_its_apply() {
        let path = setting_with("ring_capacity = 1\n", "live-apply");
        let mut strokes = ear(path.clone());

        std::fs::write(&path, "ring_capacity = 4321\n").expect("rewrite the file");
        let Some(Stroke::Applied(ui)) =
            tokio::time::timeout(Duration::from_secs(2), strokes.recv())
                .await
                .expect("the settled edit applied")
        else {
            panic!("a good edit is an apply");
        };
        assert_eq!(ui.ring_capacity, Some(4321));
        std::fs::remove_dir_all(path.parent().expect("the temp dir")).ok();
    }

    /// LAST ONE WINS: rapid successive edits land ONE apply — the
    /// newest content (the debouncer folds the storm; and a straddled
    /// batch still reads the disk, where only the newest stands).
    #[tokio::test]
    async fn rapid_edits_land_one_stroke_the_newest_content() {
        let path = setting_with("ring_capacity = 1\n", "last-one-wins");
        let mut strokes = ear(path.clone());

        std::fs::write(&path, "ring_capacity = 22\n").expect("first edit");
        std::fs::write(&path, "ring_capacity = 333\n").expect("second edit");
        let Some(Stroke::Applied(ui)) =
            tokio::time::timeout(Duration::from_secs(2), strokes.recv())
                .await
                .expect("the folded edit applied")
        else {
            panic!("the newest content applies");
        };
        assert_eq!(ui.ring_capacity, Some(333), "the newest content");

        // And the queue is empty: the settled look was one.
        let quiet = tokio::time::timeout(Duration::from_millis(400), strokes.recv()).await;
        assert!(quiet.is_err(), "one stroke, not a queue: {quiet:?}");
        std::fs::remove_dir_all(path.parent().expect("the temp dir")).ok();
    }

    /// THE NO-OP GATE, LIVE: a rewrite of the boot's own content —
    /// save-without-edit noise — speaks nothing.
    #[tokio::test]
    async fn a_no_op_rewrite_speaks_nothing() {
        let path = setting_with("ring_capacity = 5\n", "no-op");
        let mut strokes = ear(path.clone());

        std::fs::write(&path, "ring_capacity = 5\n").expect("rewrite the same bytes");
        let quiet = tokio::time::timeout(Duration::from_millis(600), strokes.recv()).await;
        assert!(quiet.is_err(), "the same bytes are a no-op: {quiet:?}");
        std::fs::remove_dir_all(path.parent().expect("the temp dir")).ok();
    }

    /// THE EAR STAYS ALIVE: a broken edit speaks the failure, and the
    /// FIXING edit applies when it settles — the ear never retires on
    /// a bad read.
    #[tokio::test]
    async fn a_broken_edit_speaks_and_the_fix_applies() {
        let path = setting_with("ring_capacity = 1\n", "broken-fix");
        let mut strokes = ear(path.clone());

        std::fs::write(&path, "ring_capacity = ").expect("write the broken edit");
        let stroke = tokio::time::timeout(Duration::from_secs(2), strokes.recv())
            .await
            .expect("the broken edit spoke");
        assert!(matches!(stroke, Some(Stroke::Failed(_))), "{stroke:?}");

        std::fs::write(&path, "ring_capacity = 9\n").expect("the fixing edit");
        let Some(Stroke::Applied(ui)) =
            tokio::time::timeout(Duration::from_secs(2), strokes.recv())
                .await
                .expect("the fixing edit applied")
        else {
            panic!("the fix applies");
        };
        assert_eq!(ui.ring_capacity, Some(9));
        std::fs::remove_dir_all(path.parent().expect("the temp dir")).ok();
    }

    /// THE REMOVAL AND THE RETURN: the file's removal speaks the
    /// removal; its re-creation applies — the appearance is the same
    /// stroke as an edit.
    #[tokio::test]
    async fn a_removal_speaks_and_a_recreation_applies() {
        let path = setting_with("ring_capacity = 1\n", "removal");
        let mut strokes = ear(path.clone());

        std::fs::remove_file(&path).expect("remove the file");
        let stroke = tokio::time::timeout(Duration::from_secs(2), strokes.recv())
            .await
            .expect("the removal spoke");
        assert!(matches!(stroke, Some(Stroke::Removed)), "{stroke:?}");

        std::fs::write(&path, "ring_capacity = 8\n").expect("recreate the file");
        let Some(Stroke::Applied(ui)) =
            tokio::time::timeout(Duration::from_secs(2), strokes.recv())
                .await
                .expect("the recreation applied")
        else {
            panic!("the recreation applies");
        };
        assert_eq!(ui.ring_capacity, Some(8));
        std::fs::remove_dir_all(path.parent().expect("the temp dir")).ok();
    }

    /// THE SIBLING'S SILENCE: the parent directory is watched (the
    /// rename-over law) — a neighbor's write never speaks a stroke.
    #[tokio::test]
    async fn a_sibling_s_write_speaks_nothing() {
        let path = setting_with("ring_capacity = 1\n", "sibling");
        let mut strokes = ear(path.clone());

        let sibling = path.parent().expect("dir").join("neighbor.toml");
        std::fs::write(&sibling, "not = mine\n").expect("write the sibling");
        let quiet = tokio::time::timeout(Duration::from_millis(600), strokes.recv()).await;
        assert!(quiet.is_err(), "a sibling never speaks: {quiet:?}");
        std::fs::remove_dir_all(path.parent().expect("the temp dir")).ok();
    }
}
