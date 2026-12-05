use std::path::Path;
use std::path::PathBuf;

use super::Grimoire;
use crate::entity::ProcessName;

/// The atomic snapshot write: a hidden tmp SIBLING of the target, then
/// the rename. The rename is the only visible step — a reader (and the
/// next boot's restore) sees either the previous good snapshot or the
/// new one, never a half-written file; a crash between the tmp write
/// and the rename leaves the previous snapshot intact and one orphaned
/// tmp, which the next dump overwrites anyway.
fn write_snapshot_file(path: &Path, content: &str) -> std::io::Result<()> {
    let tmp = tmp_sibling(path);
    std::fs::write(&tmp, content)?;
    std::fs::rename(&tmp, path)
}

/// Wrap the stamp row inside a screen capture so it carries the full
/// banner style. `body` is the stamp's glyph run (the banner line minus
/// its SGR wrap and row separator) — unique within the capture by its
/// timestamp. Two shapes, by the diff-capture's own law (SGR only at
/// attribute transitions):
/// - the row already starts with `\x1b[2m` (it transitioned from a
///   normal-attr row): the header stands, only the RESET is added;
/// - the row has no SGR of its own (it followed a banner and
///   inherited the dim wordlessly): the whole row is wrapped
///   `\x1b[2m…\x1b[0m`.
///
/// A row terminated by no separator (the capture's last row on a full
/// screen) is repaired without one. `None` — leave the capture as-is —
/// when the glyphs match nothing contiguous (a stamp that WRAPPED on a
/// narrow screen): the grid's truth is dim either way, so the loss is
/// cosmetic and bounded.
pub(super) fn wrap_stamp_row(capture: &str, body: &str) -> Option<String> {
    if body.is_empty() {
        return None;
    }
    let with_separator = format!("{body}\r\n");
    // The row's seat: separator-terminated, or the capture's bare last
    // row (a full screen).
    let (at, separator) = capture
        .rfind(&with_separator)
        .map(|at| (at, "\r\n"))
        .or_else(|| capture.rfind(body).map(|at| (at, "")))?;
    let glyphs_len = body.len();
    let head = &capture[..at];
    let glyphs = &capture[at..at + glyphs_len];
    let styled = if head.ends_with("\x1b[2m") {
        format!("{glyphs}\x1b[0m{separator}")
    } else {
        format!("\x1b[2m{glyphs}\x1b[0m{separator}")
    };
    Some(format!("{head}{styled}{}", &capture[at + glyphs_len..]))
}

/// The sacrificial half's path: a dotted sibling of the target
/// (`postgres.snapshot` → `.postgres.snapshot.tmp`) — same directory,
/// same filesystem, so the rename is atomic; hidden, so a directory
/// listing of the operator's snapshots shows only the real files.
pub(super) fn tmp_sibling(path: &Path) -> PathBuf {
    path.with_file_name(format!(
        ".{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("snapshot")
    ))
}

impl Grimoire {
    /// The construction's tail, the dump's mirror: seed every
    /// snapshot-configured process's fresh screen from its file. The
    /// screen-persistence rule (never reset across attempts) spans daemon
    /// restarts for snapshot processes; a restore brings back SCREEN
    /// CONTENT only —
    /// the attempt counter and `last_death` stay fresh, the restored
    /// history visibly the previous life, the summary's `restarts`
    /// counting THIS daemon's attempts.
    ///
    /// The rules, one per line:
    /// - A process without `snapshot_file` restores nothing — every
    ///   existing config keeps its meaning untouched.
    /// - A MISSING file is the everyday no-op (first boot, fresh
    ///   world): the fresh screen as today, silently.
    /// - An unreadable file (permissions, vanished parent) is warned
    ///   and skipped — never worth failing a boot over.
    /// - A file that does not carry the dump separator — the
    ///   snapshot's SIGNATURE — is not ours (corrupt, truncated by
    ///   foreign hands, a user's stray file at the path): warned and
    ///   skipped, the screen boots fresh. A snapshot is runtime data,
    ///   not config; the fail-fast law stays with explicit config,
    ///   this is the daemon's own checkpoint.
    /// - A recognized file replays BYTE-FAITHFULLY: the dump is a
    ///   replay-safe capture (SGR runs and row separators, one
    ///   trailing cursor-restore), so processing it into the fresh
    ///   parser rebuilds the visible grid AND seats the cursor exactly
    ///   where the previous daemon's sat — the previous life reads as
    ///   everything-before-the-line.
    /// - The restore edge SPEAKS: `restored from snapshot` rides the
    ///   banner voice AFTER the restored content, timestamped at the
    ///   boot. Across one restart cycle the seam reads stamped on BOTH
    ///   sides: `dumped to snapshot` at T1, `restored from snapshot`
    ///   at T2, stacking honestly across further cycles.
    pub(super) fn restore_snapshots(&self) {
        // Name-sorted: the walk order is deterministic even though the
        // catalog's iteration is not.
        let metadata = self.metadata.read();
        let mut names: Vec<&ProcessName> = metadata.keys().collect();
        names.sort();
        for name in names {
            let meta = &metadata[name];
            // Every preset's instruction carries the same PROCESS-level
            // path; any of them answers it.
            let Some(path) = meta.snapshot_file() else {
                continue;
            };
            let raw = match std::fs::read(&path) {
                Ok(raw) => raw,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    // The everyday no-op: first boot, fresh world.
                    continue;
                }
                Err(error) => {
                    tracing::warn!(
                        process = %name.as_str(),
                        snapshot = %path.display(),
                        error = %error,
                        "the screen snapshot exists but could not be read; booting fresh"
                    );
                    continue;
                }
            };
            // THE SIGNATURE: only our own dumps restore.
            let text = String::from_utf8_lossy(&raw);
            if !text.contains("dumped to snapshot") {
                tracing::warn!(
                    process = %name.as_str(),
                    snapshot = %path.display(),
                    "the file at snapshot_file carries no dump separator — not \
                     a necroproc snapshot; booting fresh"
                );
                continue;
            }
            // Byte-faithful replay: the dump's capture seats the fresh
            // parser exactly where the previous daemon's screen stood.
            meta.screen.lock().process(&raw);
            // THE EDGE: after the content — the previous life reads as
            // everything-before-the-line. Idle process, no selection:
            // the default-pin preset speaks (the default-pin ruling).
            meta.write_banner("restored from snapshot");
        }
    }

    /// The settle ritual's tail: dump every snapshot-configured
    /// process's screen to its file. Called once, inside the
    /// once-guarded shutdown cascade after the grimoire rests —
    /// children reaped, pump threads finished, so the screen is quiet
    /// and the capture is final; and before the farewell ends the SSE
    /// bodies and serve's epilogue unlinks the runtime files, so both
    /// goodbye triggers (ctrl-c and `POST /shutdown`) dump exactly
    /// once, into streams still attached.
    ///
    /// The rules, one per line:
    /// - A process without `snapshot_file` writes nothing.
    /// - A never-summoned process writes nothing — the screen is
    ///   pristine (the attempts counter is the birth certificate);
    ///   dumping an empty history would fabricate one.
    /// - The dump edge SPEAKS like any banner: the stamp rides
    ///   [`ProcessMetadata::write_banner`] — screen + fan-out, the
    ///   streams still attached — landing IN THE FLOW (the row right
    ///   after the screen's last content, the viewport's emptiness
    ///   trailing it), and the call hands back the exact bytes spoken,
    ///   the file's copy repaired against them.
    /// - The file's stamp is SELF-STYLED: the diff-based capture only
    ///   emits SGR at attribute transitions, so a stamp following a
    ///   banner would inherit its dim wordlessly and the file's stamp
    ///   row would carry no dim header of its own (a tail or suffix
    ///   replay would read the boundary bright). The capture's copy of
    ///   the stamp row — its text is verbatim the spoken line's glyphs
    ///   (one build, one speak, one timestamp) — is given the line's
    ///   own SGR wrap. A stamp that WRAPPED on a narrow screen has no
    ///   contiguous row to match: the capture stands as-is and the
    ///   stamp rides continuity-dim, cosmetic only — the grid's truth
    ///   (what the TUI renders) is dim either way.
    /// - The write is atomic (tmp + rename): a crash mid-write leaves
    ///   the previous good snapshot intact; the tmp is the sacrificial
    ///   half, the rename the only visible step.
    /// - A failure (unwritable path, vanished parent) is warned and
    ///   skipped — a snapshot is the daemon's own checkpoint, runtime
    ///   data, never worth failing a goodbye over.
    pub fn dump_snapshots(&self) {
        // Name-sorted: the walk order is deterministic even though the
        // catalog's iteration is not.
        let metadata = self.metadata.read();
        let mut names: Vec<&ProcessName> = metadata.keys().collect();
        names.sort();
        for name in names {
            let meta = &metadata[name];
            // Every preset's instruction carries the same PROCESS-level
            // path; any of them answers it.
            let Some(path) = meta.snapshot_file() else {
                continue;
            };
            if meta.attempts.load(std::sync::atomic::Ordering::Relaxed) == 0 {
                continue;
            }
            // THE STAMP, spoken like any banner — ONE call builds,
            // speaks, and hands back the exact bytes the screen
            // received, so the file's copy can be repaired against
            // them without re-building (and re-timestamping) a second
            // line.
            let line = meta.write_banner("dumped to snapshot");
            // The capture: the stamp is IN THE FLOW, the row right
            // after the screen's last content.
            let capture = {
                let screen = meta.screen.lock();
                crate::server::screen_dump(screen.screen())
            };
            // THE REPAIR: the capture's copy of the stamp row must
            // carry the line's own dim bytes. The diff-based capture
            // emits SGR only at attribute transitions, so the row
            // either already has the header (transitioning from a
            // normal row — add the reset) or inherited the dim
            // wordlessly (following a banner — wrap the row whole).
            // The glyphs match by construction — the row was this very
            // line — and the timestamp makes the match unique.
            let body = line
                .strip_prefix("\x1b[2m")
                .and_then(|rest| rest.strip_suffix("\x1b[0m\r\n"))
                .unwrap_or_default();
            let content = wrap_stamp_row(&capture, body).unwrap_or(capture);
            if let Err(error) = write_snapshot_file(&path, &content) {
                tracing::warn!(
                    process = %name.as_str(),
                    snapshot = %path.display(),
                    error = %error,
                    "the screen snapshot could not be written; continuing the goodbye"
                );
            }
        }
    }
}
