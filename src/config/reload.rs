//! The config ledger — CURRENT vs PENDING under one lock, the daemon's
//! hot-reload foundation. The daemon watches its resolved config
//! path; a file event re-reads → parses → validates → lands as the
//! PENDING state (LAST ONE WINS: rapid successive edits leave one
//! pending — the newest content — never a queue). An INVALID new
//! config is a pending state too (a pending ERROR, surfaced verbatim);
//! the daemon keeps running on the old config without interruption.
//!
//! APPLY is accounting only: the pending swaps into CURRENT (the
//! pointer moves) and the grimoire's views sync (shape-stable — see
//! [`crate::supervisor::grimoire::Grimoire::sync_catalog`]); nothing
//! runs, nothing kicks, nothing disconnects. DISCARD throws the
//! pending away — the file on disk stays exactly as the user wrote
//! it. Both verbs refuse with nothing pending (the server's 409).
//!
//! The digest fingerprints the FILE BYTES (FNV-1a 64) — deterministic,
//! defined even for unparseable content, stable across daemon runs.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;

use crate::config::EffectiveServer;
use crate::config::normalize::ResolvedConfig;
use crate::error::config::ConfigError;

/// The fingerprint of a file's bytes — FNV-1a 64, hex, 16 wide.
fn digest_bytes(raw: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in raw {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// What a pending config holds: the parsed-and-validated result the
/// apply would install, or the verbatim verdict a broken file earned.
#[derive(Debug)]
pub enum PendingKind {
    /// Parses, validates, and resolves — the apply's payload.
    New {
        resolved: Arc<ResolvedConfig>,
        server: EffectiveServer,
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
    },
    Error {
        message: String,
        digest: String,
    },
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
    /// What the daemon has been respecting since boot or the last
    /// apply.
    current: Arc<ResolvedConfig>,
    /// The current content's fingerprint — the no-op gate: an observe
    /// whose digest matches is not a change (the watchers' boot-time
    /// event replay, a save-without-edit) and never becomes a pending.
    current_digest: String,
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
    /// The boot stroke: what the daemon loaded IS the current config.
    pub fn boot(
        path: PathBuf,
        current: ResolvedConfig,
        server: EffectiveServer,
        home: PathBuf,
        parser_defaults: (Option<u16>, Option<u16>),
    ) -> Self {
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        // The boot content's fingerprint — the no-op gate's baseline.
        // The file just parsed fine; a raced read degrades to the
        // empty digest (the next observe then simply lands a pending).
        let raw = std::fs::read(&path).unwrap_or_default();
        Self {
            path,
            dir,
            home,
            parser_defaults,
            inner: Mutex::new(LedgerInner {
                current: Arc::new(current),
                current_digest: digest_bytes(&raw),
                last_observed_digest: digest_bytes(&raw),
                server,
                pending: None,
            }),
        }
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

    /// The watcher's stroke: fresh file bytes → parse → validate →
    /// THE new pending. Whatever was pending is REPLACED (last one
    /// wins). The parse runs OUTSIDE the lock; only the slot swap
    /// holds it. A non-UTF8 file is a broken file like any other —
    /// its message lands verbatim.
    pub fn observe(&self, raw: &[u8]) -> Option<Announcement> {
        let digest = digest_bytes(raw);
        let mut inner = self.inner.lock();
        inner.last_observed_digest = digest.clone();
        if digest == inner.current_digest {
            // A no-op write (the watchers' boot-time event replay, a
            // save without an edit) — or the file edited BACK to what
            // the daemon respects: either way there is nothing pending.
            inner.pending = None;
            return None;
        }
        drop(inner);
        let parsed = match String::from_utf8(raw.to_vec()) {
            Ok(text) => self.parse(&text).map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        let mut inner = self.inner.lock();
        let (kind, pending) = match parsed {
            Ok((resolved, server)) => {
                let kind = AnnouncementKind::Pending;
                let pending = Pending {
                    digest: digest.clone(),
                    kind: PendingKind::New {
                        resolved: Arc::new(resolved),
                        server,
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

    /// The watcher's stroke when the file could not even be READ
    /// (deleted mid-edit, permissions) — the io error's own words are
    /// the pending verdict; the digest is the empty-content basis
    /// (no bytes were seen).
    pub fn observe_unreadable(&self, message: String) -> Option<Announcement> {
        let digest = digest_bytes(&[]);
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
    /// bytes among them) re-observes as NOTHING — a discard stays
    /// discarded — while content a silently-lost event never delivered
    /// lands its pending exactly once. The manual rescan's observe, by
    /// contrast, re-derives a discarded pending by design.
    pub fn reconcile(&self, raw: &[u8]) -> Option<Announcement> {
        {
            let inner = self.inner.lock();
            if inner.last_observed_digest == digest_bytes(raw) {
                return None;
            }
        }
        self.observe(raw)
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
    pub fn take_appliable(&self) -> Option<(Arc<ResolvedConfig>, EffectiveServer, String)> {
        let mut inner = self.inner.lock();
        match inner.pending.take() {
            Some(Pending {
                digest,
                kind: PendingKind::New { resolved, server },
            }) => Some((resolved, server, digest)),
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
            PendingKind::New { resolved, server } => Taken::New {
                resolved,
                server,
                digest: pending.digest,
            },
            PendingKind::Error { message } => Taken::Error {
                message,
                digest: pending.digest,
            },
        })
    }

    /// The apply's commit: the applied copy becomes CURRENT — its
    /// `[server]` stored wholesale (the socket cannot move mid-flight;
    /// the comparison warn is the apply's honesty) and its digest
    /// moves the no-op gate's baseline (a re-observe of the applied
    /// content is then a no-op, not a pending).
    pub fn store_applied(&self, server: EffectiveServer, digest: String) {
        let mut inner = self.inner.lock();
        inner.server = server;
        inner.current_digest = digest;
    }

    /// The full pipeline a file event runs — the SAME loaders the
    /// boot used, so a pending config is exactly as trustworthy as a
    /// booted one: parse → normalize → resolve `[server]`.
    fn parse(&self, text: &str) -> Result<(ResolvedConfig, EffectiveServer), ConfigError> {
        let loaded = crate::config::parse_loaded(text, &self.path)?;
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

    #[test]
    fn an_edit_becomes_a_pending_and_last_one_wins() {
        let (ledger, _path) = ledger_with(GOOD);
        assert_eq!(ledger.state(), PendingState::None, "boot: nothing pending");

        // THE NO-OP GATE: the watchers' boot-time event replay carries
        // the boot content — observing it is not a change, never a
        // pending.
        assert!(
            ledger.observe(GOOD.as_bytes()).is_none(),
            "the current content never becomes a pending"
        );
        assert_eq!(ledger.state(), PendingState::None);

        let first = ledger
            .observe(GOOD_OTHER.as_bytes())
            .expect("a different content is a change");
        assert_eq!(first.kind, AnnouncementKind::Pending);
        let PendingState::Pending { digest } = ledger.state() else {
            panic!("pending after observe");
        };

        // The second edit REPLACES the first — one pending, the newest.
        let second = ledger
            .observe(GOOD_THIRD.as_bytes())
            .expect("still a change");
        assert_eq!(second.kind, AnnouncementKind::Pending);
        assert_ne!(second.digest, digest, "the newest content's digest");
        let PendingState::Pending { digest: now } = ledger.state() else {
            panic!("pending after two edits");
        };
        assert_eq!(now, second.digest, "last one wins");
    }

    #[test]
    fn a_broken_file_is_a_pending_error_verbatim() {
        let (ledger, path) = ledger_with(GOOD);
        let announcement = ledger
            .observe(BAD.as_bytes())
            .expect("a broken file is a change");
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
        let (ledger, _path) = ledger_with(GOOD);
        ledger.observe(GOOD_OTHER.as_bytes());
        let (_, server, digest) = ledger.take_appliable().expect("appliable");
        ledger.store_applied(server, digest);
        // The applied content is now CURRENT — re-observing it is a
        // no-op, not a pending.
        assert!(ledger.observe(GOOD_OTHER.as_bytes()).is_none());
        assert_eq!(ledger.state(), PendingState::None);
    }

    /// THE RESCAN'S LAW: the discard never moves the no-op gate's
    /// baseline — a discarded pending RE-DERIVES when the same bytes
    /// are observed again (the manual rescan's rescue; only the apply
    /// moves the baseline, the test above).
    #[test]
    fn a_discarded_pending_is_re_derived_by_a_fresh_observe() {
        let (ledger, _path) = ledger_with(GOOD);
        let first = ledger
            .observe(GOOD_OTHER.as_bytes())
            .expect("the edit lands");
        assert_eq!(first.kind, AnnouncementKind::Pending);
        let PendingState::Pending { digest } = ledger.state() else {
            panic!("pending before the discard");
        };
        let _ = ledger.take_any().expect("the discard takes it");
        assert_eq!(ledger.state(), PendingState::None, "discarded");

        // THE RESCUE: the same bytes observed again — a pending, the
        // SAME digest (the manual rescan re-derives exactly what was
        // dropped).
        let again = ledger
            .observe(GOOD_OTHER.as_bytes())
            .expect("the discarded pending re-derives");
        assert_eq!(again.kind, AnnouncementKind::Pending);
        assert_eq!(again.digest, digest, "the same content, the same digest");
    }

    /// THE BEAT'S LAW — the loss detector, never the re-litigator:
    /// content the ledger already observed re-observes through
    /// `reconcile` as NOTHING (the boot's own bytes, a held pending's,
    /// a DISCARDED pending's — the discard stays discarded), while
    /// content a silently-lost event never delivered lands its pending
    /// exactly once. The rescan's re-derive above is the EVENT path's
    /// law; this is the beat's, and the two never meet.
    #[test]
    fn the_reconcile_beat_skips_observed_bytes_and_lands_unseen_ones() {
        let (ledger, _path) = ledger_with(GOOD);
        // The boot's own content: quiet.
        assert!(ledger.reconcile(GOOD.as_bytes()).is_none(), "boot bytes");
        // The edit lands its pending; the beat over the SAME content
        // is quiet — the slot holds, nothing announces twice.
        assert!(ledger.observe(GOOD_OTHER.as_bytes()).is_some());
        assert!(
            ledger.reconcile(GOOD_OTHER.as_bytes()).is_none(),
            "the held pending's bytes"
        );
        // THE DISCARD: the pending leaves, the beat STAYS quiet — the
        // discarded bytes never re-derive through the beat (the
        // regression this stroke exists to prevent).
        let _ = ledger.take_any().expect("the discard takes it");
        assert_eq!(ledger.state(), PendingState::None, "discarded");
        assert!(
            ledger.reconcile(GOOD_OTHER.as_bytes()).is_none(),
            "the discarded bytes stay discarded"
        );
        // Back to the respected content: the no-op gate holds.
        assert!(ledger.reconcile(GOOD.as_bytes()).is_none());
        // A genuinely unseen edit lands exactly once — then quiet.
        assert!(
            ledger.reconcile(GOOD_THIRD.as_bytes()).is_some(),
            "unseen content lands"
        );
        assert!(ledger.reconcile(GOOD_THIRD.as_bytes()).is_none());
    }

    #[test]
    fn apply_takes_only_an_appliable_pending() {
        let (ledger, _path) = ledger_with(GOOD);
        ledger.observe(BAD.as_bytes());
        assert!(
            ledger.take_appliable().is_none(),
            "an error pending is not appliable"
        );
        // The error pending SURVIVES the refused apply (the discard or
        // a newer edit is its escape).
        assert!(matches!(ledger.state(), PendingState::Error { .. }));

        ledger.observe(GOOD_OTHER.as_bytes());
        let (_, _, _digest) = ledger.take_appliable().expect("appliable now");
        assert_eq!(ledger.state(), PendingState::None, "the take is atomic");
    }

    #[test]
    fn discard_takes_either_kind() {
        let (ledger, _path) = ledger_with(GOOD);
        assert!(ledger.take_any().is_none(), "nothing pending: refuse");
        ledger.observe(BAD.as_bytes());
        let taken = ledger.take_any().expect("the error pending discards");
        let Taken::Error { .. } = taken else {
            panic!("error taken");
        };
        assert_eq!(ledger.state(), PendingState::None);
    }

    #[test]
    fn the_digest_is_stable_across_runs_and_content_sensitive() {
        assert_eq!(digest_bytes(GOOD.as_bytes()), digest_bytes(GOOD.as_bytes()));
        assert_ne!(
            digest_bytes(GOOD.as_bytes()),
            digest_bytes(GOOD_OTHER.as_bytes())
        );
        assert_eq!(
            digest_bytes(&[]),
            "cbf29ce484222325",
            "the FNV offset basis"
        );
    }
}
