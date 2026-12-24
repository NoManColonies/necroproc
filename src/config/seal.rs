use std::path::PathBuf;
use std::sync::Arc;

/// Identity of the applied composition. Pending edits never update it.
pub(super) struct Seal {
    digest: String,
    files: Arc<Vec<PathBuf>>,
}

impl Seal {
    pub fn new(digest: &str, files: &Arc<Vec<PathBuf>>) -> Self {
        Self {
            digest: digest.to_owned(),
            files: files.clone(),
        }
    }

    pub fn covers(&self, digest: &str, files: &Arc<Vec<PathBuf>>) -> bool {
        self.digest == digest && self.files == *files
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_covers_the_digest_and_the_entire_composition() {
        let paths = Arc::new(vec!["root".into(), "included".into()]);
        let seal = Seal::new("a", &paths);
        assert!(seal.covers("a", &paths));
        assert!(!seal.covers("b", &paths));
        assert!(!seal.covers("a", &Arc::new(vec!["root".into()])));
    }
}
