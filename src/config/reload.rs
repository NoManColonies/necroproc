//! The config ledger — CURRENT vs PENDING under one lock, the daemon's
//! hot-reload foundation. The daemon watches its resolved config path
//! AND every file its composition includes; a settled change on any
//! member re-composes from disk (events are triggers, the disk is the
//! truth) → validates → lands as the PENDING state (LAST ONE WINS:
//! rapid successive edits leave one pending — the newest content —
//! never a queue). An INVALID composition is a pending state too (a
//! pending ERROR, surfaced verbatim); the daemon keeps running on the
//! old config without interruption.
//!
//! APPLY is accounting only: the pending swaps into CURRENT (the
//! pointer moves) and the grimoire's views sync (shape-stable — see
//! [`crate::supervisor::grimoire::Grimoire::sync_catalog`]); nothing
//! runs, nothing kicks, nothing disconnects. DISCARD throws the
//! pending away — the files on disk stay exactly as the user wrote
//! them. Both verbs refuse with nothing pending (the server's 409).
//!
//! The digest fingerprints the COMPOSED SET (FNV-1a 64 over every
//! composed file's canonical path + bytes, in walk order) —
//! deterministic, defined even for unparseable content, stable across
//! daemon runs.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;

use crate::config::EffectiveServer;
use crate::config::Loaded;
use crate::config::normalize::ResolvedConfig;
use crate::error::config::ConfigError;

/// The COMPOSITE digest: every composed file's canonical path and
/// bytes, in walk order (deterministic), separated by sentinels so no
/// concatenation of two files can collide with one. The empty set
/// digests to the FNV offset basis — the unreadable-file's mark.
fn digest_composed(files: &[(PathBuf, Vec<u8>)]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut absorb = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for (path, bytes) in files {
        absorb(&path.to_string_lossy().into_owned().into_bytes());
        absorb(&[0x00]);
        absorb(bytes);
        absorb(&[0xff]);
    }
    format!("{hash:016x}")
}

/// What a pending config holds: the parsed-and-validated result the
/// apply would install, or the verbatim verdict a broken file earned.
/// The pending carries its composition's file list — the apply's
/// watch-set re-target reads it.
#[derive(Debug)]
pub enum PendingKind {
    /// Parses, validates, and resolves — the apply's payload.
    New {
        resolved: Arc<ResolvedConfig>,
        server: EffectiveServer,
        files: Arc<Vec<PathBuf>>,
    },
    /// Refused by the loader or the normalizer — the message is the
    /// error's own words, verbatim.
    Error { message: String },
}

/// One pending state — the digest it came from plus its kind.
#[derive(Debug)]
pub struct Pending {
    pub digest: String,
    pub kind: PendingKind,
}

impl Pending {
    /// The wire's vocabulary: `pending {digest}` | `error {message}`.
    pub fn state(&self) -> PendingState {
        match &self.kind {
            PendingKind::New { .. } => PendingState::Pending {
                digest: self.digest.clone(),
            },
            PendingKind::Error { message } => PendingState::Error {
                message: message.clone(),
            },
        }
    }
}

/// The ledger's pending face — the wire mirrors this directly.
#[derive(Clone, Debug, PartialEq)]
pub enum PendingState {
    None,
    Pending { digest: String },
    Error { message: String },
}

/// What the watcher announces to the lifecycle hub after an observe.
#[derive(Clone, Debug, PartialEq)]
pub struct Announcement {
    pub digest: String,
    pub kind: AnnouncementKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AnnouncementKind {
    /// An appliable change is pending.
    Pending,
    /// A broken file is pending — the message is the verbatim verdict.
    Error { message: String },
}

/// What a verb took out of the slot. Apply refuses an `Error` pending
/// (409 — nothing appliable); discard takes either kind.
#[derive(Debug)]
pub enum Taken {
    New {
        resolved: Arc<ResolvedConfig>,
        server: EffectiveServer,
        digest: String,
        files: Arc<Vec<PathBuf>>,
    },
    Error {
        message: String,
        digest: String,
    },
}

/// What the apply takes out of the slot — the resolved config, its
/// `[server]`, its digest, and its composition's files (the watcher's
/// watch-set re-target).
#[derive(Debug)]
pub struct Appliable {
    pub resolved: Arc<ResolvedConfig>,
    pub server: EffectiveServer,
    pub digest: String,
    pub files: Arc<Vec<PathBuf>>,
}

/// CURRENT + PENDING under one lock. The daemon is the lock: every
/// transition — a watcher event replacing pending, the apply, the
/// discard — serializes here.
pub struct ConfigLedger {
    /// The resolved config path the daemon booted from (and watches).
    path: PathBuf,
    /// Its directory — the anchor every relative path resolves
    /// against (the same dir the boot's normalize used).
    dir: PathBuf,
    home: PathBuf,
    parser_defaults: (Option<u16>, Option<u16>),
    inner: Mutex<LedgerInner>,
}

struct LedgerInner {
    seal: Option<super::seal::Seal>,
    seal_revision: u64,
    /// What the daemon has been respecting since boot or the last
    /// apply.
    current: Arc<ResolvedConfig>,
    /// The current content's fingerprint — the no-op gate: an observe
    /// whose digest matches is not a change (the watchers' boot-time
    /// event replay, a save-without-edit) and never becomes a pending.
    current_digest: String,
    /// The current composition's files (canonical, walk order) — the
    /// watcher's watch set; the apply re-targets it.
    current_files: Arc<Vec<PathBuf>>,
    /// The last content the ledger OBSERVED — the reconcile beat's
    /// skip gate: already-seen bytes (a discarded pending's among
    /// them) re-observe as nothing, so a lost event is detected by
    /// its CONTENT, never re-litigated.
    last_observed_digest: String,
    /// The CURRENT `[server]` copy — wholesale-stored at apply (the
    /// socket cannot move mid-flight; the warn is the apply's honesty).
    server: EffectiveServer,
    pending: Option<Pending>,
}

impl ConfigLedger {
    pub fn boot(
        path: PathBuf,
        current: ResolvedConfig,
        server: EffectiveServer,
        home: PathBuf,
        parser_defaults: (Option<u16>, Option<u16>),
    ) -> Self {
        let snapshot = crate::config::load(&path)
            .map(|loaded| Self::snapshot(&loaded))
            .unwrap_or_else(|_| (digest_composed(&[]), Arc::new(Vec::new())));
        Self::from_snapshot(path, current, server, home, parser_defaults, snapshot)
    }

    pub(crate) fn snapshot(loaded: &Loaded) -> (String, Arc<Vec<PathBuf>>) {
        (
            digest_composed(&loaded.composition.composed_bytes()),
            Arc::new(loaded.composition.paths()),
        )
    }

    pub(crate) fn from_snapshot(
        path: PathBuf,
        current: ResolvedConfig,
        server: EffectiveServer,
        home: PathBuf,
        parser_defaults: (Option<u16>, Option<u16>),
        (digest, files): (String, Arc<Vec<PathBuf>>),
    ) -> Self {
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        Self {
            path,
            dir,
            home,
            parser_defaults,
            inner: Mutex::new(LedgerInner {
                seal: None,
                seal_revision: 0,
                current: Arc::new(current),
                current_digest: digest.clone(),
                current_files: files,
                last_observed_digest: digest,
                server,
                pending: None,
            }),
        }
    }

    pub(crate) fn seal_state(&self) -> (u64, bool) {
        let inner = self.inner.lock();
        (
            inner.seal_revision,
            inner
                .seal
                .as_ref()
                .is_some_and(|s| s.covers(&inner.current_digest, &inner.current_files)),
        )
    }

    /// A concurrent unseal cancels even a first seal still in its dialog.
    pub(crate) fn seal(&self, revision: u64) -> Option<String> {
        let mut inner = self.inner.lock();
        if inner.pending.is_some() || inner.seal_revision != revision {
            return None;
        }
        inner.seal = Some(super::seal::Seal::new(
            &inner.current_digest,
            &inner.current_files,
        ));
        inner.seal_revision += 1;
        Some(inner.current_digest.clone())
    }

    pub(crate) fn unseal(&self) {
        let mut inner = self.inner.lock();
        inner.seal = None;
        inner.seal_revision += 1;
    }

    /// The CURRENT config — what the daemon has been respecting since
    /// boot or the last apply. The apply's sync installs a taken
    /// pending into the grimoire's views; the diff consumes
    /// this copy beside it.
    pub fn current(&self) -> Arc<ResolvedConfig> {
        Arc::clone(&self.inner.lock().current)
    }

    /// The watched path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The CURRENT `[server]` copy — the apply's comparison base.
    pub fn server(&self) -> EffectiveServer {
        self.inner.lock().server.clone()
    }

    /// The CURRENT composition's files (canonical, walk order) — the
    /// watcher's watch set, re-targeted at the apply.
    pub fn composed_files(&self) -> Vec<PathBuf> {
        self.inner.lock().current_files.as_ref().clone()
    }

    /// The watcher's stroke: events are triggers, the DISK is the
    /// truth — the composition re-reads from its files (root +
    /// includes), the composite digest gates the no-op, and THE new
    /// pending lands. Whatever was pending is REPLACED (last one
    /// wins). The compose+parse runs OUTSIDE the lock; only the slot
    /// swap holds it. A composition that cannot even be READ (the
    /// root deleted mid-edit, an include missing) is a broken file
    /// like any other — its message lands verbatim.
    pub fn observe(&self) -> Option<Announcement> {
        match crate::config::load(&self.path) {
            Ok(loaded) => self.observe_composed(loaded),
            Err(error) => self.observe_unreadable(error.to_string()),
        }
    }

    /// The observe's body over a fresh composition: the composite
    /// digest gates, the pipeline settles, the slot swaps.
    fn observe_composed(&self, loaded: Loaded) -> Option<Announcement> {
        let digest = digest_composed(&loaded.composition.composed_bytes());
        let files = Arc::new(loaded.composition.paths());
        {
            let mut inner = self.inner.lock();
            inner.last_observed_digest = digest.clone();
            if digest == inner.current_digest {
                // A no-op write (the watchers' boot-time event replay, a
                // save without an edit) — or the files edited BACK to
                // what the daemon respects: either way there is nothing
                // pending.
                inner.pending = None;
                return None;
            }
        }
        let parsed = self.settle(loaded).map_err(|error| error.to_string());
        self.slot(digest, files, parsed)
    }

    /// The watcher's stroke when the composition could not even be
    /// READ — the io error's own words are the pending verdict; the
    /// digest is the empty-set basis (no files were seen).
    pub fn observe_unreadable(&self, message: String) -> Option<Announcement> {
        let digest = digest_composed(&[]);
        let mut inner = self.inner.lock();
        inner.last_observed_digest = digest.clone();
        let kind = AnnouncementKind::Error {
            message: message.clone(),
        };
        inner.pending = Some(Pending {
            digest: digest.clone(),
            kind: PendingKind::Error { message },
        });
        Some(Announcement { digest, kind })
    }

    /// The RECONCILE BEAT's stroke — the loss detector, not the rescue:
    /// content the ledger has already observed (the discarded pending's
    /// among it) re-observes as NOTHING — a discard stays discarded —
    /// while content a silently-lost event never delivered lands its
    /// pending exactly once. The manual rescan's observe, by contrast,
    /// re-derives a discarded pending by design.
    pub fn reconcile(&self) -> Option<Announcement> {
        match crate::config::load(&self.path) {
            Ok(loaded) => {
                let digest = digest_composed(&loaded.composition.composed_bytes());
                {
                    let inner = self.inner.lock();
                    if inner.last_observed_digest == digest {
                        return None;
                    }
                }
                self.observe_composed(loaded)
            }
            Err(error) => {
                let digest = digest_composed(&[]);
                {
                    let inner = self.inner.lock();
                    if inner.last_observed_digest == digest {
                        return None;
                    }
                }
                self.observe_unreadable(error.to_string())
            }
        }
    }

    /// `GET /config/pending`'s truth.
    pub fn state(&self) -> PendingState {
        let inner = self.inner.lock();
        match inner.pending.as_ref() {
            None => PendingState::None,
            Some(pending) => pending.state(),
        }
    }

    /// THE APPLY's take: removes an APPLIABLE pending atomically (one
    /// lock hold — a watcher event landing mid-apply slots a NEWER
    /// pending into the vacated place and nothing is lost). `None`:
    /// nothing pending, or a pending ERROR (nothing appliable — the
    /// server refuses 409 and the error pending stays for the discard).
    pub fn take_appliable(&self) -> Option<Appliable> {
        self.take_matching(None)
    }

    pub(crate) fn pending_config(&self) -> Option<Arc<ResolvedConfig>> {
        match &self.inner.lock().pending.as_ref()?.kind {
            PendingKind::New { resolved, .. } => Some(resolved.clone()),
            PendingKind::Error { .. } => None,
        }
    }

    pub(crate) fn take_matching(
        &self,
        expected: Option<&Arc<ResolvedConfig>>,
    ) -> Option<Appliable> {
        let mut inner = self.inner.lock();
        if let Some(expected) = expected
            && !matches!(inner.pending.as_ref().map(|p| &p.kind),
                Some(PendingKind::New { resolved, .. }) if Arc::ptr_eq(expected, resolved))
        {
            return None;
        }
        match inner.pending.take() {
            Some(Pending {
                digest,
                kind:
                    PendingKind::New {
                        resolved,
                        server,
                        files,
                    },
            }) => Some(Appliable {
                resolved,
                server,
                digest,
                files,
            }),
            Some(pending) => {
                // Put the error pending back — it stays until a newer
                // edit supersedes it or the discard takes it.
                inner.pending = Some(pending);
                None
            }
            None => None,
        }
    }

    /// THE DISCARD's take: removes WHATEVER is pending (an appliable
    /// change or a broken-file error alike — the discard is the
    /// escape from both). `None` refuses (409).
    pub fn take_any(&self) -> Option<Taken> {
        let mut inner = self.inner.lock();
        inner.pending.take().map(|pending| match pending.kind {
            PendingKind::New {
                resolved,
                server,
                files,
            } => Taken::New {
                resolved,
                server,
                digest: pending.digest,
                files,
            },
            PendingKind::Error { message } => Taken::Error {
                message,
                digest: pending.digest,
            },
        })
    }

    /// The apply's commit: the applied copy becomes CURRENT — its
    /// `[server]` stored wholesale (the socket cannot move mid-flight;
    /// the comparison warn is the apply's honesty), its digest
    /// moves the no-op gate's baseline (a re-observe of the applied
    /// content is then a no-op, not a pending), and its composition's
    /// files become the watch set (an `includes:` edit that adds or
    /// drops files re-targets the watcher here) — and the RESOLVED
    /// copy itself takes `current`'s seat: the registry the category
    /// wire and the category verbs read (a stale seat would have
    /// `/categories` speaking the boot world forever). THE SERVER
    /// LAYER'S CELL (122) re-installs here too: the applied
    /// `[server]` `env_files` and `env` — the RAW vocabulary, the
    /// root dir beside it — become the daemon-wide layer the walks
    /// read fresh from the next resolve on. One storage stroke: the
    /// ledger's CURRENT and the daemon-wide env layer can never
    /// disagree about which `[server]` section is respected. The
    /// diff's own truth is untouched (a server-only apply reads as an
    /// empty diff — no instruction changed).
    pub fn store_applied(
        &self,
        server: EffectiveServer,
        digest: String,
        files: Arc<Vec<PathBuf>>,
        current: Arc<ResolvedConfig>,
    ) {
        let mut inner = self.inner.lock();
        inner.server = server;
        if inner.seal.is_some() {
            inner.seal = Some(super::seal::Seal::new(&digest, &files));
        }
        inner.seal_revision += 1;
        inner.current = current.clone();
        inner.current_digest = digest;
        inner.current_files = files;
        crate::config::install_server_layer(
            current
                .server
                .as_ref()
                .map(|section| crate::config::ServerLayer::from_server(section, &self.dir)),
        );
    }

    /// The pending's slot swap: the digest, the file set, and the
    /// settled pipeline verdict under one lock hold.
    fn slot(
        &self,
        digest: String,
        files: Arc<Vec<PathBuf>>,
        parsed: Result<(ResolvedConfig, EffectiveServer), String>,
    ) -> Option<Announcement> {
        let mut inner = self.inner.lock();
        let (kind, pending) = match parsed {
            Ok((resolved, server)) => {
                let kind = AnnouncementKind::Pending;
                let pending = Pending {
                    digest: digest.clone(),
                    kind: PendingKind::New {
                        resolved: Arc::new(resolved),
                        server,
                        files,
                    },
                };
                (kind, pending)
            }
            Err(message) => {
                let kind = AnnouncementKind::Error {
                    message: message.clone(),
                };
                let pending = Pending {
                    digest: digest.clone(),
                    kind: PendingKind::Error { message },
                };
                (kind, pending)
            }
        };
        inner.pending = Some(pending);
        Some(Announcement { digest, kind })
    }

    /// The full pipeline a settled composition runs — the SAME loaders
    /// the boot used, so a pending config is exactly as trustworthy as
    /// a booted one: the composition (already parsed) → normalize →
    /// resolve `[server]` (the root's anchor).
    fn settle(&self, loaded: Loaded) -> Result<(ResolvedConfig, EffectiveServer), ConfigError> {
        let resolved = crate::config::normalize(loaded, &self.home)?;
        let server = crate::config::resolve_server(
            resolved.server.as_ref(),
            &self.dir,
            &self.home,
            self.parser_defaults,
        )?;
        Ok((resolved, server))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cell's test lock (122): `store_applied` re-installs the
    /// daemon-wide layer — a process-global. The two tests that drive
    /// the stroke share one mutex so a sibling's clear cannot race an
    /// assert.
    static CELL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn ledger_with(body: &str) -> (ConfigLedger, PathBuf) {
        static FILE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = FILE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("necroproc-ledger-{}-{seq}", std::process::id(),));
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
            ConfigLedger::boot(path.clone(), resolved, server, home, (None, None)),
            path,
        )
    }

    const GOOD: &str = "processes:\n  - name: one\n    cmd: /usr/bin/true\n";
    const GOOD_OTHER: &str = "processes:\n  - name: two\n    cmd: /usr/bin/true\n";
    const GOOD_THIRD: &str = "processes:\n  - name: three\n    cmd: /usr/bin/true\n";
    const BAD: &str = "processes:\n  - name: one\n    cmd: /usr/bin/true\n    junk_field: 1\n";

    /// THE COMPOSED FIXTURE: a root with an include beneath it — the
    /// composite laws' world (the digest over BOTH files, the watch
    /// set naming both).
    fn ledger_with_include() -> (ConfigLedger, PathBuf, PathBuf) {
        static FILE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = FILE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "necroproc-ledger-comp-{}-{seq}",
            std::process::id()
        ));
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
            ConfigLedger::boot(path.clone(), resolved, server, home, (None, None)),
            path,
            include,
        )
    }

    #[test]
    fn an_edit_becomes_a_pending_and_last_one_wins() {
        let (ledger, path) = ledger_with(GOOD);
        assert_eq!(ledger.state(), PendingState::None, "boot: nothing pending");

        // THE NO-OP GATE: the watchers' boot-time event replay carries
        // the boot content — observing it is not a change, never a
        // pending.
        assert!(
            ledger.observe().is_none(),
            "the current content never becomes a pending"
        );
        assert_eq!(ledger.state(), PendingState::None);

        std::fs::write(&path, GOOD_OTHER).expect("rewrite the config");
        let first = ledger.observe().expect("a different content is a change");
        assert_eq!(first.kind, AnnouncementKind::Pending);
        let PendingState::Pending { digest } = ledger.state() else {
            panic!("pending after observe");
        };

        // The second edit REPLACES the first — one pending, the newest.
        std::fs::write(&path, GOOD_THIRD).expect("rewrite the config again");
        let second = ledger.observe().expect("still a change");
        assert_eq!(second.kind, AnnouncementKind::Pending);
        assert_ne!(second.digest, digest, "the newest content's digest");
        let PendingState::Pending { digest: now } = ledger.state() else {
            panic!("pending after two edits");
        };
        assert_eq!(now, second.digest, "last one wins");
    }

    /// THE COMPOSITE LAW: an edit to an INCLUDE file — the root never
    /// touched — is a change. The digest fingerprints the composed set,
    /// so the include's new bytes move it and a pending lands, and the
    /// pending's file set names every composed file (the apply's
    /// watch-set re-target reads it).
    #[test]
    fn an_include_edit_lands_a_pending_and_the_file_set_rides_it() {
        let (ledger, _path, include) = ledger_with_include();
        assert_eq!(ledger.state(), PendingState::None, "boot: nothing pending");
        assert!(
            ledger.observe().is_none(),
            "the boot composition re-observes as nothing"
        );

        // THE INCLUDE EDITS: the root's bytes are untouched — the
        // composite digest still moves.
        std::fs::write(
            &include,
            "processes:\n  - name: two\n    cmd: /usr/bin/false\n",
        )
        .expect("rewrite the include");
        let announcement = ledger
            .observe()
            .expect("an include edit is a change on the composed set");
        assert_eq!(announcement.kind, AnnouncementKind::Pending);

        // THE FILE SET RIDES THE PENDING: the apply's re-target reads
        // both composed files from the taken pending.
        let Appliable { files, .. } = ledger.take_appliable().expect("appliable");
        assert_eq!(
            files.len(),
            2,
            "the composed set: the root beside the include — {files:?}"
        );
    }

    /// THE NO-OP GATE IS COMPOSITE TOO: an include edited BACK to the
    /// applied bytes is not a change — the composed set's digest
    /// matches again and nothing lands.
    #[test]
    fn an_include_edited_back_to_the_applied_bytes_is_a_no_op() {
        let (ledger, _path, include) = ledger_with_include();
        let original = std::fs::read_to_string(&include).expect("read the include");
        let _ = ledger.observe(); // quiet boot re-observe

        std::fs::write(&include, "processes:\n  - name: two\n    cmd: /bin/echo\n")
            .expect("edit the include");
        assert!(
            ledger.observe().is_some(),
            "the include edit lands its pending"
        );

        // THE REVERT: the include's applied bytes are back — the
        // composed set matches what the daemon respects. Nothing
        // pending (the stale pending is cleared by the gate).
        std::fs::write(&include, original).expect("restore the include");
        assert!(ledger.observe().is_none(), "the revert is a no-op");
        assert_eq!(ledger.state(), PendingState::None);
    }

    #[test]
    fn a_broken_file_is_a_pending_error_verbatim() {
        let (ledger, path) = ledger_with(GOOD);
        std::fs::write(&path, BAD).expect("write the broken config");
        let announcement = ledger.observe().expect("a broken file is a change");
        let AnnouncementKind::Error { message } = announcement.kind else {
            panic!("error kind");
        };
        assert!(
            message.to_lowercase().contains("unknown"),
            "the loader's own words, verbatim: {message}"
        );
        let PendingState::Error { message: view } = ledger.state() else {
            panic!("error pending");
        };
        assert_eq!(view, message);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn the_applied_digest_moves_the_no_op_gate() {
        // The cell guard: `store_applied` re-installs the daemon-wide
        // layer (122) — a global. The two tests that drive the stroke
        // share one lock so a sibling's clear cannot race an assert.
        let _cell = CELL_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (ledger, path) = ledger_with(GOOD);
        std::fs::write(&path, GOOD_OTHER).expect("rewrite the config");
        ledger.observe();
        let Appliable {
            server,
            digest,
            files,
            resolved,
            ..
        } = ledger.take_appliable().expect("appliable");
        ledger.store_applied(server, digest, files, resolved);
        // The applied content is now CURRENT — re-observing it is a
        // no-op, not a pending.
        assert!(ledger.observe().is_none());
        assert_eq!(ledger.state(), PendingState::None);
    }

    /// THE RESCAN'S LAW: the discard never moves the no-op gate's
    /// baseline — a discarded pending RE-DERIVES when the same bytes
    /// are observed again (the manual rescan's rescue; only the apply
    /// moves the baseline, the test above).
    #[test]
    fn a_discarded_pending_is_re_derived_by_a_fresh_observe() {
        let (ledger, path) = ledger_with(GOOD);
        std::fs::write(&path, GOOD_OTHER).expect("rewrite the config");
        let first = ledger.observe().expect("the edit lands");
        assert_eq!(first.kind, AnnouncementKind::Pending);
        let PendingState::Pending { digest } = ledger.state() else {
            panic!("pending before the discard");
        };
        let _ = ledger.take_any().expect("the discard takes it");
        assert_eq!(ledger.state(), PendingState::None, "discarded");

        // THE RESCUE: the same bytes observed again — a pending, the
        // SAME digest (the manual rescan re-derives exactly what was
        // dropped).
        let again = ledger.observe().expect("the discarded pending re-derives");
        assert_eq!(again.kind, AnnouncementKind::Pending);
        assert_eq!(again.digest, digest, "the same content, the same digest");
    }

    /// THE BEAT'S LAW — the loss detector, never the re-litigator:
    /// content the ledger already observed re-observes through
    /// `reconcile` as NOTHING (the boot's own content, a held pending's,
    /// a DISCARDED pending's — the discard stays discarded), while
    /// content a silently-lost event never delivered lands its pending
    /// exactly once. The rescan's re-derive above is the EVENT path's
    /// law; this is the beat's, and the two never meet.
    #[test]
    fn the_reconcile_beat_skips_observed_bytes_and_lands_unseen_ones() {
        let (ledger, path) = ledger_with(GOOD);
        // The boot's own content: quiet.
        assert!(ledger.reconcile().is_none(), "boot content");
        // The edit lands its pending; the beat over the SAME content
        // is quiet — the slot holds, nothing announces twice.
        std::fs::write(&path, GOOD_OTHER).expect("rewrite the config");
        assert!(ledger.observe().is_some());
        assert!(ledger.reconcile().is_none(), "the held pending's content");
        // THE DISCARD: the pending leaves, the beat STAYS quiet — the
        // discarded content never re-derives through the beat (the
        // regression this stroke exists to prevent).
        let _ = ledger.take_any().expect("the discard takes it");
        assert_eq!(ledger.state(), PendingState::None, "discarded");
        assert!(
            ledger.reconcile().is_none(),
            "the discarded content stays discarded"
        );
        // Back to the respected content: the no-op gate holds.
        std::fs::write(&path, GOOD).expect("restore the config");
        assert!(ledger.reconcile().is_none());
        // A genuinely unseen edit lands exactly once — then quiet.
        std::fs::write(&path, GOOD_THIRD).expect("rewrite the config again");
        assert!(ledger.reconcile().is_some(), "unseen content lands");
        assert!(ledger.reconcile().is_none());
    }

    #[test]
    fn apply_takes_only_an_appliable_pending() {
        let (ledger, path) = ledger_with(GOOD);
        std::fs::write(&path, BAD).expect("write the broken config");
        ledger.observe();
        assert!(
            ledger.take_appliable().is_none(),
            "an error pending is not appliable"
        );
        // The error pending SURVIVES the refused apply (the discard or
        // a newer edit is its escape).
        assert!(matches!(ledger.state(), PendingState::Error { .. }));

        std::fs::write(&path, GOOD_OTHER).expect("rewrite the config");
        ledger.observe();
        let _appliable = ledger.take_appliable().expect("appliable now");
        assert_eq!(ledger.state(), PendingState::None, "the take is atomic");
    }

    #[test]
    fn discard_takes_either_kind() {
        let (ledger, path) = ledger_with(GOOD);
        assert!(ledger.take_any().is_none(), "nothing pending: refuse");
        std::fs::write(&path, BAD).expect("write the broken config");
        ledger.observe();
        let taken = ledger.take_any().expect("the error pending discards");
        let Taken::Error { .. } = taken else {
            panic!("error taken");
        };
        assert_eq!(ledger.state(), PendingState::None);
    }

    /// THE COMPOSITE DIGEST'S OWN LAW: content-sensitive, path
    /// -sensitive, order-sensitive, sentinel-separated (no two files'
    /// concatenation collides with one), and the empty set is the FNV
    /// offset basis.
    #[test]
    fn the_composite_digest_is_stable_and_content_sensitive() {
        let one = (PathBuf::from("/a/root.yaml"), GOOD.to_owned().into_bytes());
        let two = (
            PathBuf::from("/a/extra.yaml"),
            GOOD_OTHER.to_owned().into_bytes(),
        );
        let solo = [one.clone()];
        let pair = [one.clone(), two.clone()];
        let swapped = [two.clone(), one.clone()];
        let joined_pair = [one.clone(), two];
        assert_eq!(digest_composed(&solo), digest_composed(&solo));
        assert_ne!(
            digest_composed(&solo),
            digest_composed(&pair),
            "different bytes"
        );
        assert_ne!(
            digest_composed(&pair),
            digest_composed(&swapped),
            "walk order matters"
        );
        assert_ne!(
            digest_composed(&solo),
            digest_composed(&joined_pair),
            "a joined member moves the digest"
        );
        // THE SENTINEL: root bytes "ab" alone never collide with a
        // split "a" + "b" pair — the separators fence the members.
        let joined = [(PathBuf::from("/f"), b"ab".to_vec())];
        let split = [
            (PathBuf::from("/f"), b"a".to_vec()),
            (PathBuf::from("/f"), b"b".to_vec()),
        ];
        assert_ne!(digest_composed(&joined), digest_composed(&split));
        assert_eq!(
            digest_composed(&[]),
            "cbf29ce484222325",
            "the FNV offset basis — the unreadable mark"
        );
    }

    /// THE APPLIED SERVER LAYERS REACH THE CELL (122): the apply's
    /// storage stroke re-installs the daemon-wide layer — the applied
    /// `[server]` `env_files` and `env` (the RAW vocabulary) and the
    /// root dir beside it — under the same commit that moves CURRENT.
    /// A server-only apply's diff is empty by the classifier's own
    /// truth; the cell is the sync's whole face.
    #[test]
    fn the_applied_server_layers_reach_the_cell() {
        let _cell = CELL_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let boot_yaml = "server:\n  socket: /tmp/necro122-cell.sock\n  env:\n    PORT: \"3000\"\nprocesses:\n  - name: one\n    cmd: /usr/bin/true\n";
        let applied_yaml = "server:\n  socket: /tmp/necro122-cell.sock\n  env:\n    PORT: \"4000\"\n    LOG: quiet\n  env_files: [./daemon.env]\nprocesses:\n  - name: one\n    cmd: /usr/bin/true\n";
        let (ledger, path) = ledger_with(boot_yaml);
        // The boot's install is `prepare`'s (the daemon's stroke) — the
        // pin starts from an empty cell and watches the APPLY land it.
        crate::config::install_server_layer(None);
        let dir = path.parent().expect("the ledger's dir").to_path_buf();
        std::fs::write(dir.join("daemon.env"), "FROM_FILE=yes\n")
            .expect("write the server env file beside the root config");

        // The apply: the file rewritten, the applied copy re-derived
        // from disk, committed — the real flow's three strokes.
        std::fs::write(&path, applied_yaml).expect("rewrite the config");
        let loaded = crate::config::load(&path).expect("parses");
        let home = dirs::home_dir().expect("home");
        let applied =
            Arc::new(crate::config::normalize(loaded, &home).expect("the applied copy normalizes"));
        let server = crate::config::EffectiveServer {
            socket: PathBuf::from("/tmp/necro122-cell.sock"),
            rows: std::num::NonZeroU16::new(24).expect("rows"),
            cols: std::num::NonZeroU16::new(80).expect("cols"),
            scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        };
        ledger.store_applied(
            server,
            String::from("digest-necro122"),
            Arc::new(Vec::new()),
            applied,
        );

        // THE CELL CARRIES THE APPLIED LAYER: the root dir, the RAW
        // files list, the map's values — and CURRENT names the same
        // section (one storage stroke).
        let layer =
            crate::config::current_server_layer().expect("the cell carries the applied layer");
        assert_eq!(
            layer.root_dir, dir,
            "the root config's directory is the anchor"
        );
        assert_eq!(layer.env_files.len(), 1, "the RAW files list rides");
        assert_eq!(
            layer.env_files[0].path(),
            Path::new("./daemon.env"),
            "carried AS WRITTEN — the walks expand and re-read fresh"
        );
        assert_eq!(layer.env.get("PORT").map(String::as_str), Some("4000"));
        assert_eq!(layer.env.get("LOG").map(String::as_str), Some("quiet"));
        assert_eq!(
            ledger
                .current()
                .server
                .as_ref()
                .expect("CURRENT carries the section")
                .env
                .get("PORT")
                .map(String::as_str),
            Some("4000"),
            "the cell and CURRENT moved in one stroke"
        );

        // CLEANUP: the cell cleared — no sibling test inherits layers.
        crate::config::install_server_layer(None);
        assert!(crate::config::current_server_layer().is_none());
    }
}
