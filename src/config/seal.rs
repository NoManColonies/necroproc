use super::ConfigLedger;
use super::ResolvedConfig;
use crate::supervisor::file_watch;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Checksum {
    File(Option<u64>),
    Tree(Option<u64>),
    Absent,
}

impl Checksum {
    fn read(path: &Path) -> Self {
        if path.is_dir() {
            Self::Tree(file_watch::tree_digest(path))
        } else if path.is_file() {
            Self::File(file_watch::digest_of(path))
        } else {
            Self::Absent
        }
    }
}

pub(crate) type Entries = BTreeMap<PathBuf, Checksum>;

fn resolve(config: &ResolvedConfig, dir: &Path) -> BTreeSet<PathBuf> {
    let mut bodies = config
        .processes
        .values()
        .flat_map(|p| p.presets.values())
        // A task's instruction seals exactly as a preset's does.
        .chain(config.tasks.values())
        .filter(|body| !body.seals.is_empty())
        .peekable();
    if bodies.peek().is_none() {
        return BTreeSet::new();
    }
    let cwd = std::env::current_dir().ok();
    let mut env = std::env::vars().collect();
    if let Some(server) = &config.server {
        let layer = crate::config::ServerLayer::from_server(server, dir);
        let Ok(base) = crate::config::resolve_server_layer(&layer, &env, cwd.as_deref()) else {
            return BTreeSet::new();
        };
        env = base;
    }
    bodies
        .flat_map(|body| file_watch::seal_paths(body, &env, cwd.as_deref()))
        .collect()
}

/// Identity of the applied composition. Pending edits never update it.
pub(super) struct Seal {
    digest: String,
    files: Arc<Vec<PathBuf>>,
    entries: Arc<Entries>,
    broken: bool,
}

impl Seal {
    pub fn new(digest: &str, files: &Arc<Vec<PathBuf>>, entries: Entries) -> Self {
        Self {
            digest: digest.to_owned(),
            files: files.clone(),
            entries: Arc::new(entries),
            broken: false,
        }
    }

    pub fn covers(&self, digest: &str, files: &Arc<Vec<PathBuf>>) -> bool {
        !self.broken && self.digest == digest && self.files == *files
    }

    pub fn apply(&mut self, digest: &str, files: &Arc<Vec<PathBuf>>, mut entries: Entries) {
        for (path, checksum) in &mut entries {
            if let Some(old) = self.entries.get(path) {
                *checksum = *old;
            }
        }
        self.digest = digest.to_owned();
        self.files = files.clone();
        self.entries = Arc::new(entries);
    }
}

impl ConfigLedger {
    // Publish under the ledger lock. Watcher notifications can coalesce,
    // and retargeting alone must never announce a seal change.
    pub(super) fn publish_seal(&self, sealed: bool) {
        if let Some(events) = self.seal_events.get() {
            let _ = events.send(crate::wire::LifecycleEvent::ConfigSealChanged { sealed });
        }
        self.seal_changed.notify_one();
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

    pub(crate) fn has_seal(&self) -> bool {
        self.inner.lock().seal.is_some()
    }

    pub(crate) fn seal_paths(&self) -> Vec<PathBuf> {
        let inner = self.inner.lock();
        inner
            .seal
            .iter()
            .filter(|s| !s.broken)
            .flat_map(|s| s.entries.keys().cloned())
            .collect()
    }

    pub(crate) async fn capture_entries(
        &self,
        config: Arc<ResolvedConfig>,
    ) -> Result<Entries, tokio::task::JoinError> {
        let dir = self.dir.clone();
        tokio::task::spawn_blocking(move || {
            resolve(&config, &dir)
                .into_iter()
                .map(|path| {
                    let checksum = Checksum::read(&path);
                    (path, checksum)
                })
                .collect()
        })
        .await
    }

    /// Hash outside both the ledger lock and the async runtime. A stale
    /// observation cannot break a newer explicit seal.
    pub(crate) async fn verify_seal(
        &self,
        changed: Option<Vec<PathBuf>>,
    ) -> Result<(), tokio::task::JoinError> {
        let (revision, entries) = {
            let inner = self.inner.lock();
            let Some(seal) = inner
                .seal
                .as_ref()
                .filter(|s| !s.broken && !s.entries.is_empty())
            else {
                return Ok(());
            };
            (inner.seal_revision, seal.entries.clone())
        };
        let (breaker, retarget) = tokio::task::spawn_blocking(move || {
            let mut retarget = false;
            let breaker = entries.iter().find_map(|(path, baseline)| {
                let touched = changed.as_ref().is_none_or(|paths| {
                    paths.iter().any(|p| {
                        // Follow the nearest existing parent as missing
                        // directories appear, without recursively watching
                        // an arbitrary ancestor.
                        if p != path && path.starts_with(p) {
                            retarget = true;
                            return true;
                        }
                        p.starts_with(path)
                    })
                });
                (touched && Checksum::read(path) != *baseline).then(|| path.clone())
            });
            (breaker, retarget)
        })
        .await?;
        if let Some(path) = breaker {
            let mut inner = self.inner.lock();
            if inner.seal_revision == revision
                && let Some(seal) = &mut inner.seal
                && !seal.broken
            {
                seal.broken = true;
                self.publish_seal(false);
                tracing::warn!(path = %path.display(), "configuration seal broken; run `config seal` to restore approval");
            }
        } else if retarget {
            self.seal_changed.notify_one();
        }
        Ok(())
    }

    pub(crate) fn seal(&self, revision: u64, entries: Entries) -> Option<String> {
        let mut inner = self.inner.lock();
        if inner.pending.is_some() || inner.seal_revision != revision {
            return None;
        }
        inner.seal = Some(Seal::new(
            &inner.current_digest,
            &inner.current_files,
            entries,
        ));
        inner.seal_revision += 1;
        self.publish_seal(true);
        Some(inner.current_digest.clone())
    }

    pub(crate) fn unseal(&self) {
        let mut inner = self.inner.lock();
        inner.seal = None;
        inner.seal_revision += 1;
        self.publish_seal(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_covers_the_digest_and_the_entire_composition() {
        let paths = Arc::new(vec!["root".into(), "included".into()]);
        let seal = Seal::new("a", &paths, Entries::new());
        assert!(seal.covers("a", &paths));
        assert!(!seal.covers("b", &paths));
        assert!(!seal.covers("a", &Arc::new(vec!["root".into()])));
    }
}
