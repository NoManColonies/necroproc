use super::*;

/// The old capture law over a vt100 screen — vt100 STAYS THE DECODER
/// of the dump (127.6): the file replays into a bare parser, and this
/// is that parser's own render, for the test's comparison alone (the
/// daemon's dump is the screen module's now, rebuilt over its engine).
fn vt100_capture(parser: &vt100::Parser) -> String {
    let mut out = String::new();
    parser
        .screen()
        .write_contents_formatted_basic(
            &mut out,
            vt100::capture::BasicFormattedCaptureRange::Full(&mut Default::default()),
        )
        .expect("a String writer never fails");
    out.replace('\n', "\r\n")
}

/// One bare grimoire with ONE process whose instruction carries the
/// given snapshot path — built directly (the prod path is
/// `from_resolved`, whose config-dir resolution the E2Es pin) so the
/// test drives the metadata like the runtime would.
fn snapshot_grimoire(snapshot: Option<PathBuf>) -> (Grimoire, Arc<ProcessMetadata>) {
    let mut presets = HashMap::new();
    presets.insert(
        PresetName::new("default"),
        ProcessInstruction {
            process: ProcessName::new("postgres"),
            preset: PresetName::new("default"),
            implicit_default: true,
            summary: None,
            description: None,
            cmd: "postgres".into(),
            args: Vec::new(),
            cwd: None,
            config_dir: std::env::temp_dir().canonicalize().expect("temp dir"),
            env: crate::entity::EnvLayers {
                process_env_files: Vec::new(),
                process_env: Default::default(),
                preset_env_files: Vec::new(),
                preset_env: Default::default(),
            },
            depends_on: Vec::new(),
            deferred: false,
            stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
            snapshot_file: snapshot,
            pre_spawn: Vec::new(),
            postmortem: Vec::new(),
            before_init: Vec::new(),
            post_cleanup: Vec::new(),
            check: None,
            watchs: crate::entity::WatchLayers::default(),
        },
    );
    let meta = Arc::new(ProcessMetadata::new(
        &ProcessName::new("postgres"),
        presets,
        PresetName::new("default"),
        PresetName::new("default"),
        false,
        NonZeroU16::new(24).unwrap(),
        NonZeroU16::new(80).unwrap(),
        crate::config::DEFAULT_SCROLLBACK_CAPACITY,
    ));
    let mut metadata = HashMap::new();
    metadata.insert(ProcessName::new("postgres"), meta.clone());
    let grimoire = Grimoire {
        metadata: parking_lot::RwLock::new(metadata),
        handles: parking_lot::RwLock::new(HashMap::new()),
        pins: parking_lot::RwLock::new(Vec::new()),
        events: tokio::sync::broadcast::channel(1024).0,
        boot_geometry: crate::wire::ScreenGeometry {
            rows: 24,
            cols: 80,
            scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        },
        watchdogs: parking_lot::Mutex::new(HashMap::new()),
        progress: parking_lot::Mutex::new(HashMap::new()),
        pending_raises: parking_lot::Mutex::new(HashMap::new()),
        pending_restarts: parking_lot::Mutex::new(HashMap::new()),
        deferred_shields: parking_lot::Mutex::new(Default::default()),
        stats: tokio::sync::watch::channel(crate::wire::StatsFrame::unsampled()).0,
    };
    (grimoire, meta)
}

/// THE DUMP, unit-level: a summoned process (the attempts counter is
/// the birth certificate) with a `snapshot_file` writes its file at
/// the settle ritual's tail — atomically complete (the whole printed
/// history is in it), the stamp IN THE FLOW (the row right after
/// the screen's last content, the viewport's emptiness trailing
/// it), and SELF-STYLED (the stamp row carries its own dim bytes —
/// header and reset — not a diff-continuation of the banner before
/// it).
#[test]
fn the_dump_writes_a_stamped_complete_screen_for_a_summoned_process() {
    let dir = std::env::temp_dir().join(format!("necroproc-snapshot-dump-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the temp dir");
    let snapshot = dir.join("postgres.snapshot");
    let _ = std::fs::remove_file(&snapshot);
    let (grimoire, meta) = snapshot_grimoire(Some(snapshot.clone()));
    // The life: summoned once, printed two lines. The screen is the
    // pump's — fed directly here, CRLF like a real child (the
    // cursor must sit at col 0, or the stamp would wrap mid-row).
    meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
    meta.restore_screen(b"checkpoint complete\r\nready to accept\r\n");

    grimoire.dump_snapshots();

    let content = std::fs::read_to_string(&snapshot).expect("the snapshot exists");
    assert!(
        content.contains("checkpoint complete"),
        "the whole history is in the file: {content:?}"
    );
    assert!(
        content.contains("ready to accept"),
        "the viewport's tail is in the file too: {content:?}"
    );
    // IN THE FLOW: the stamp is the row RIGHT AFTER the screen's
    // last content — no viewport padding runs before it.
    assert!(
        content.contains("ready to accept\r\n\x1b[2m─── "),
        "the stamp rides the parser's flow, directly after the last \
             content row: {content:?}"
    );
    // SELF-STYLED: the stamp row carries its own dim header AND
    // reset — the diff-based capture would otherwise leave the row
    // bare (SGR only at attribute transitions) and a tail or
    // suffix replay would read the boundary bright.
    let stamp_at = content
        .rfind("\x1b[2m─── ")
        .expect("the stamp carries its own dim header");
    let stamp = &content[stamp_at..];
    assert!(
        stamp.contains("· [default] · dumped to snapshot ───\x1b[0m"),
        "the stamp names the act and closes its own style: {stamp:?}"
    );
    // THE TRAILING SHAPE: the viewport's emptiness trails the
    // stamp, and the capture's cursor-restore follows — seating
    // where the daemon's cursor ended (the row after the stamp).
    assert!(
        stamp.contains("\r\n\r\n"),
        "the padding trails the stamp: {stamp:?}"
    );
    let restore = content
        .rfind("\x1b[1G")
        .expect("the capture carries its cursor restore");
    assert!(
        restore > stamp_at,
        "the restore seats AFTER the stamp — the replay lands on the \
             daemon's final state"
    );
    // THE SCREEN TOO: the stamp rode the parser like any banner —
    // the screen's own last spoken line names where the screen
    // went.
    assert!(
        !super::tmp_sibling(&snapshot).exists(),
        "the rename consumed the sacrificial tmp"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE REPAIR'S TWO SHAPES, pinned at the helper: a stamp row the
/// diff already gave a header (transition from a normal row) gains
/// only the reset; a stamp row that inherited the dim wordlessly
/// (following a banner) is wrapped whole; and a stamp that WRAPPED
/// on a narrow screen has no contiguous row — the capture stands
/// as-is.
#[test]
fn the_stamp_repair_knows_both_capture_shapes() {
    let body = "\u{2500}\u{2500}\u{2500} 2026-12-01T17:11:40Z \u{b7} default \u{b7} dumped to snapshot \u{2500}\u{2500}\u{2500}";

    // HEADER PRESENT (transition from a normal row): reset added,
    // header NOT duplicated. The capture's trailing padding is
    // preserved — the row gains only its reset.
    let capture = format!("ready to accept\r\n\x1b[2m{body}\r\n\r\n\r\n");
    let repaired = super::wrap_stamp_row(&capture, body).expect("the contiguous row repairs");
    assert_eq!(
        repaired,
        format!("ready to accept\r\n\x1b[2m{body}\x1b[0m\r\n\r\n\r\n\r\n"),
        "one header, one reset"
    );
    assert_eq!(repaired.matches("\x1b[2m").count(), 1, "no double header");

    // CONTINUITY (followed a dim banner, no SGR of its own): the
    // whole row wrapped.
    let capture = format!("─── earlier · banner ───\r\n{body}\r\n\r\n");
    let repaired = super::wrap_stamp_row(&capture, body).expect("the contiguous row repairs");
    assert_eq!(
        repaired,
        format!("─── earlier · banner ───\r\n\x1b[2m{body}\x1b[0m\r\n\r\n\r\n"),
        "the inherited dim becomes the row's own bytes"
    );

    // THE CAPTURE'S LAST ROW (full screen, no trailing separator):
    // repaired bare.
    let capture = format!("ready to accept\r\n\x1b[2m{body}");
    let repaired = super::wrap_stamp_row(&capture, body).expect("the last row repairs");
    assert_eq!(repaired, format!("ready to accept\r\n\x1b[2m{body}\x1b[0m"));

    // DEGENERATE (the stamp wrapped mid-row — no contiguous run):
    // None, the capture stands.
    let (head_part, tail_part) = body.split_at(20);
    let capture = format!("content\r\n{head_part}\r\n{tail_part}\r\n");
    assert_eq!(super::wrap_stamp_row(&capture, body), None);
}

/// THE ROUND TRIP — the format law proved at the unit level: what
/// 8.1 dumped is what the restore rebuilds, byte-faithfully. Dump a
/// known screen; a FRESH parser processing the file lands on the
/// original grid AND cursor exactly; then a fresh grimoire's
/// construction-tail restore seeds its screen, speaks the edge
/// AFTER the content, and keeps the counters fresh (a restore brings
/// back SCREEN CONTENT only).
#[test]
fn the_restore_rebuilds_the_dumped_screen_byte_faithfully() {
    let dir = std::env::temp_dir().join(format!("necroproc-restore-trip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the temp dir");
    let snapshot = dir.join("postgres.snapshot");
    let _ = std::fs::remove_file(&snapshot);

    // LIFE 1: a known screen, dumped at the settle tail.
    let (grimoire, meta) = snapshot_grimoire(Some(snapshot.clone()));
    meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
    meta.restore_screen(b"checkpoint complete\r\nready to accept\r\n");
    grimoire.dump_snapshots();
    let a_dump = { meta.screen_dump(true) };
    let a_cursor = meta.screen_cursor();

    // THE FAITHFUL REPLAY: a bare parser processing the file
    // lands on the same WHOLE-SCREEN state — every original row
    // present, in order, and the cursor seated where the dump left
    // it. (A full-screen capture replays as NEW lines: the
    // previous life scrolls into history and the viewport-only
    // picture shifts — but the whole-screen truth, what every dump
    // and pane shows, is what must rebuild. The replay's own
    // scroll contributes ONE scrollback row to the capture; the
    // visible-row sequence is the law.)
    let raw = std::fs::read(&snapshot).expect("the dump exists");
    let mut bare = vt100::Parser::new(
        std::num::NonZeroU16::new(24).unwrap(),
        std::num::NonZeroU16::new(80).unwrap(),
        100,
    );
    bare.process(&raw);
    let bare_dump = vt100_capture(&bare);
    let rows_of = |dump: &str| -> Vec<String> {
        dump.split("\r\n")
            .filter_map(|row| {
                // The visible text of one row: escapes stripped.
                let mut text = String::new();
                let mut chars = row.chars().peekable();
                while let Some(c) = chars.next() {
                    if c == '\u{1b}' {
                        if chars.peek() == Some(&'[') {
                            chars.next();
                        }
                        for next in chars.by_ref() {
                            if ('\u{40}'..='\u{7e}').contains(&next) {
                                break;
                            }
                        }
                    } else {
                        text.push(c);
                    }
                }
                let trimmed = text.trim_end().to_string();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                }
            })
            .collect()
    };
    assert_eq!(
        rows_of(&bare_dump),
        rows_of(&a_dump),
        "every original row lands in the fresh parser, in order: {bare_dump:?}"
    );
    assert_eq!(
        bare.screen().cursor_position(),
        a_cursor,
        "the cursor seats where the dump left it, so the next content continues below"
    );

    // THE CONSTRUCTION-TAIL RESTORE: a fresh grimoire over the same
    // path seeds its screen and speaks the edge.
    let (restored, rmeta) = snapshot_grimoire(Some(snapshot.clone()));
    restored.restore_snapshots();
    let dump = { rmeta.screen_dump(true) };
    assert!(
        dump.contains("checkpoint complete") && dump.contains("ready to accept"),
        "the previous life is in the fresh screen: {dump:?}"
    );
    let dumped_at = dump
        .find("· dumped to snapshot ───")
        .expect("the dump stamp rode the file");
    let restored_at = dump
        .rfind("· restored from snapshot ───")
        .expect("the restore edge speaks the banner grammar");
    assert!(
        dumped_at < restored_at,
        "the previous life reads as everything-before-the-line: {dump:?}"
    );
    assert!(
        dump.contains("· [default] · restored from snapshot ───"),
        "the unselected edge speaks the default-pin preset: {dump:?}"
    );
    // SCREEN ONLY: the counters stay fresh — the restored history
    // is visibly the previous life.
    assert_eq!(
        rmeta.attempts.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "a restore brings back the SCREEN only — the attempt counter stays fresh"
    );
    assert!(
        rmeta.last_death.lock().is_none(),
        "no last_death crosses the restart"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE NO-OPS: a MISSING file (the everyday first boot) and an
/// ABSENT field both restore nothing — the fresh screen as today,
/// byte-for-byte, silently. A process without `snapshot_file` never
/// touches the disk at all.
#[test]
fn a_missing_file_and_an_absent_field_restore_nothing() {
    let dir = std::env::temp_dir().join(format!("necroproc-restore-noop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the temp dir");

    // MISSING (configured, no file): silent no-op.
    let (grimoire, meta) = snapshot_grimoire(Some(dir.join("never-dumped.snapshot")));
    grimoire.restore_snapshots();
    let dump = { meta.screen_dump(true) };
    assert!(
        !dump.contains("restored from snapshot"),
        "a missing file speaks no restore edge: {dump:?}"
    );
    assert!(
        !dump.contains('\u{2500}'),
        "a missing file leaves the pristine capture — no banner anywhere: \
             {dump:?}"
    );

    // ABSENT field: nothing to read, nothing spoken, no panic.
    let (grimoire, meta) = snapshot_grimoire(None);
    grimoire.restore_snapshots();
    let dump = { meta.screen_dump(true) };
    assert!(
        !dump.contains('\u{2500}'),
        "no field, no restore, no banner: {dump:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FAILURE POSTURE: a file at `snapshot_file` that carries no
/// dump separator is NOT ours — corrupt, truncated, a stray — and
/// never bricks the boot: warned and skipped, the screen boots
/// fresh, no garbage renders, no restore edge speaks.
#[test]
fn a_foreign_file_at_snapshot_file_boots_fresh() {
    let dir =
        std::env::temp_dir().join(format!("necroproc-restore-corrupt-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the temp dir");
    let snapshot = dir.join("postgres.snapshot");
    std::fs::write(&snapshot, b"hello world, not a snapshot at all")
        .expect("plant the foreign file");
    let (grimoire, meta) = snapshot_grimoire(Some(snapshot.clone()));
    grimoire.restore_snapshots();
    let dump = { meta.screen_dump(true) };
    assert!(
        !dump.contains("restored from snapshot"),
        "a foreign file speaks no restore edge: {dump:?}"
    );
    assert!(
        !dump.contains("hello world"),
        "the foreign bytes never render: {dump:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// AT CONSTRUCTION: the restore is the grimoire's own tail — a
/// config loaded through the REAL path (`from_resolved`, the
/// config-dir resolution included) comes up with its previous life
/// already on the screen, before the daemon answers anything.
#[test]
fn the_restore_happens_at_grimoire_construction() {
    let dir = std::env::temp_dir().join(format!("necroproc-restore-boot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the temp dir");
    let snapshot = dir.join("postgres.snapshot");
    // The previous life's dump, planted where the config points.
    let (grimoire, meta) = snapshot_grimoire(Some(snapshot.clone()));
    meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
    meta.restore_screen(b"the first life\r\n");
    grimoire.dump_snapshots();

    // The REAL construction path — a config naming the snapshot,
    // normalized, from_resolved: the screen is already seeded.
    let yaml = format!(
        "processes:\n  - name: postgres\n    cmd: postgres\n    snapshot_file: {}\n",
        snapshot.display()
    );
    let restored = grimoire_from_yaml(&yaml);
    let rmeta = restored
        .metadata
        .read()
        .get(&ProcessName::new("postgres"))
        .expect("the catalog entry")
        .clone();
    let dump = { rmeta.screen_dump(true) };
    assert!(
        dump.contains("the first life"),
        "the construction-tail restore seeded the screen: {dump:?}"
    );
    assert!(
        dump.contains("· restored from snapshot ───"),
        "the edge spoke at construction: {dump:?}"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SKIPS: a never-summoned process (pristine screen — the
/// attempts counter never moved) writes nothing even with the field
/// configured, and an absent field writes nothing even for a
/// summoned one. Dumping an empty history would fabricate one;
/// every existing config keeps its meaning untouched.
#[test]
fn a_never_summoned_process_and_an_absent_field_write_nothing() {
    let dir = std::env::temp_dir().join(format!("necroproc-snapshot-skips-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the temp dir");
    let configured = dir.join("configured.snapshot");
    let _ = std::fs::remove_file(&configured);

    // Never summoned, field configured: no file.
    let (grimoire, _meta) = snapshot_grimoire(Some(configured.clone()));
    grimoire.dump_snapshots();
    assert!(
        !configured.exists(),
        "a pristine screen never dumps — no fabricated history"
    );

    // Summoned, field absent: still no file (there is nowhere to
    // write one — and no panic either).
    let (grimoire, meta) = snapshot_grimoire(None);
    meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
    grimoire.dump_snapshots();
    let _ = std::fs::remove_dir_all(&dir);
}

/// THE TMP+RENAME PROOF: the rename is the only visible step. A
/// crash in the window between the tmp write and the rename —
/// simulated by planting a partial tmp — leaves the previous good
/// snapshot intact, byte-identical; the orphaned tmp is disposable
/// and the next dump overwrites it.
#[test]
fn a_mid_write_crash_leaves_the_previous_snapshot_intact() {
    let dir = std::env::temp_dir().join(format!("necroproc-snapshot-crash-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the temp dir");
    let snapshot = dir.join("postgres.snapshot");
    let _ = std::fs::remove_file(&snapshot);
    let (grimoire, meta) = snapshot_grimoire(Some(snapshot.clone()));
    meta.attempts.store(1, std::sync::atomic::Ordering::Relaxed);
    meta.restore_screen(b"the good life\n");

    // Snapshot v1 — complete, stamped.
    grimoire.dump_snapshots();
    let good = std::fs::read(&snapshot).expect("v1 exists");

    // THE CRASH WINDOW: a partial tmp written, the rename never
    // ran. Whatever the crash left at the tmp path, the snapshot
    // never saw it.
    std::fs::write(super::tmp_sibling(&snapshot), b"the screen is ab")
        .expect("plant the partial tmp");
    assert_eq!(
        std::fs::read(&snapshot).expect("v1 survives"),
        good,
        "the previous snapshot is byte-identical through the crash"
    );

    // The next dump recovers: the tmp is replaced whole, the
    // rename lands v2, no partial byte ever visible at the target.
    meta.restore_screen(b"the second life\n");
    grimoire.dump_snapshots();
    let v2 = std::fs::read_to_string(&snapshot).expect("v2 exists");
    assert!(
        v2.contains("the second life") && v2.contains("the good life"),
        "v2 accumulates the screen's whole history: {v2:?}"
    );
    assert!(
        !super::tmp_sibling(&snapshot).exists(),
        "the rename consumed the replacement tmp"
    );
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
