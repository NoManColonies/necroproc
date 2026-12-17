use std::sync::Arc;

use portable_pty::PtySize;

use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::supervisor::grimoire::Grimoire;
use crate::util::signal::signal_group;
use crate::wire::LifecycleEvent;

/// THE RESIZE DRIVE — the geometry fact landed on the watchable (the
/// verb wrote it, then sent the command): apply it. The comparison
/// against the parser's LIVE grid runs HERE — the separator's own write
/// rule: an unchanged write (or a burst coalescing into one command) is
/// SILENT — no boundary, no PTY poke, no SIGWINCH, no broadcast. Screen
/// truth FIRST (parsers before PTYs — bytes at the new size must land
/// in a parser that already fits), then the live child's PTY + SIGWINCH,
/// then the `Resized` broadcast — the IT-LANDED signal clients and E2Es
/// await. NO state change: a fresh attempt inherits the fact at
/// summon-time anyway.
pub(super) fn drive_resize(grimoire: &Grimoire, name: &ProcessName, meta: &Arc<ProcessMetadata>) {
    let geometry = meta.geometry.borrow().clone();
    apply_geometry(grimoire, name, meta, &geometry);
}

/// One resize apply: the body the per-process geometry tasks used to
/// walk, now a drive of the watchdog.
/// The geometry application, shared by the drive (the living handle's
/// serialized path) and the unborn verb (the seatless node's inline
/// path — screen only, the pty comes at the raise).
pub(crate) fn apply_geometry(
    grimoire: &Grimoire,
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    geometry: &crate::wire::ScreenGeometry,
) {
    let Some(rows) = std::num::NonZeroU16::new(geometry.rows) else {
        return;
    };
    let Some(cols) = std::num::NonZeroU16::new(geometry.cols) else {
        return;
    };
    // THE comparison — the separator's own write rule, at the apply
    // site: the process's live grid is what "stored" means. The
    // screen's owning thread answers (a sync query: the drive waits for
    // the changed-or-not answer before it pokes a PTY); an unchanged
    // geometry is silent there, exactly as the comparison was.
    if !meta.resize_screen(rows, cols) {
        return;
    }
    // The live child: only a live attempt has a master to resize.
    let mut applied = false;
    if let Some(handle) = grimoire.handle(name)
        && matches!(
            *handle.state.subscribe().borrow(),
            State::Alive | State::Degraded(_)
        )
    {
        let mut master = handle.master.lock();
        if let Some(master) = master.as_mut() {
            match master.resize(PtySize {
                rows: rows.get(),
                cols: cols.get(),
                pixel_width: 0,
                pixel_height: 0,
            }) {
                Ok(()) => {
                    // SIGWINCH to the child's own process group —
                    // spawn made it a session leader, so pgid ==
                    // pid; a corpse between the state read and
                    // here makes the signal a harmless ESRCH.
                    let pid = handle.pid.load(std::sync::atomic::Ordering::SeqCst);
                    if pid != 0 {
                        signal_group(pid, libc::SIGWINCH);
                    }
                    applied = true;
                }
                Err(err) => tracing::warn!("{name} refused the resize: {err}"),
            }
        }
    }
    let _ = grimoire.events.send(LifecycleEvent::Resized {
        process: name.clone(),
        rows: rows.get(),
        cols: cols.get(),
    });
    // The applied truth, in the boot line's own vocabulary.
    tracing::info!(
        screen = %format!("{}×{}", rows.get(), cols.get()),
        child = applied,
        "{name}'s geometry moved"
    );
}
