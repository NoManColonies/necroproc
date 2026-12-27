//! Resolve bare operands once per invocation, before any action or raw mode.
use std::collections::BTreeSet;
use std::io::IsTerminal;
use std::path::Path;
use std::path::PathBuf;

use crate::error::cli::Error;
use crate::error::cli::VerdictSnafu;
use crate::error::client::ClientError;
use crate::rpc::Client;
use crate::wire::WorkspaceSummary;
use crate::wire::WorkspacesResponse;

pub(super) async fn one(client: &Client, mut name: String) -> Result<String, Error> {
    resolve(client, std::slice::from_mut(&mut name)).await?;
    Ok(name)
}

pub(crate) async fn resolve(client: &Client, names: &mut [String]) -> Result<(), Error> {
    let Some(first) = names.iter().find(|name| !name.contains('/')) else {
        return Ok(());
    };
    let rows = match client.get_json::<WorkspacesResponse>("/workspaces").await {
        Ok(reply) => reply.workspaces,
        // A 0.6 daemon has no route and accepts literal names.
        Err(ClientError::Api { status: 404, .. }) => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let cwd = std::env::current_dir().map_err(|error| {
        VerdictSnafu {
            message: format!("cannot resolve working directory: {error}"),
        }
        .build()
    })?;
    let Some((dir, candidates)) = closest(&rows, &cwd) else {
        return Ok(());
    };
    let workspace = match candidates.as_slice() {
        [only] => *only,
        _ => pick(first, &dir, &candidates)?,
    };
    for name in names.iter_mut().filter(|name| !name.contains('/')) {
        *name = format!("{workspace}/{name}");
    }
    Ok(())
}

fn directory(path: &Path) -> PathBuf {
    path.canonicalize()
        .unwrap_or_else(|_| crate::config::normalize_lexical(path))
}

fn closest<'a>(rows: &'a [WorkspaceSummary], cwd: &Path) -> Option<(PathBuf, Vec<&'a str>)> {
    let cwd = directory(cwd);
    let mut directories = std::collections::BTreeMap::<_, BTreeSet<_>>::new();
    for row in rows {
        directories
            .entry(directory(&row.cwd))
            .or_default()
            .insert(row.name.as_str());
    }
    cwd.ancestors().find_map(|dir| {
        directories
            .remove(dir)
            .map(|names| (dir.to_owned(), names.into_iter().collect()))
    })
}

fn pick<'a>(name: &str, dir: &Path, candidates: &[&'a str]) -> Result<&'a str, Error> {
    if std::io::stdin().is_terminal()
        && std::io::stderr().is_terminal()
        && let Ok(Some(choice)) = inquire::Select::new(
            &format!("Workspace for {}", dir.display()),
            candidates.to_vec(),
        )
        .with_sorter(&super::prompt::original_order)
        .prompt_skippable()
    {
        return Ok(choice);
    }
    Err(VerdictSnafu {
        message: format!(
            "`{name}` matches multiple workspaces at {}: {}; use <workspace>/<name>",
            dir.display(),
            candidates.join(", ")
        ),
    }
    .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, cwd: &str) -> WorkspaceSummary {
        WorkspaceSummary {
            name: name.to_owned(),
            cwd: cwd.into(),
        }
    }

    #[test]
    fn workspace_deepest_ancestor_or_self_and_merged_directories() {
        let rows = [row("A", "/a"), row("B", "/a/b"), row("A", "/else")];
        for (path, expected) in [
            ("/a", "A"),
            ("/a/c", "A"),
            ("/a/b", "B"),
            ("/a/b/c", "B"),
            ("/else", "A"),
        ] {
            assert_eq!(closest(&rows, Path::new(path)).unwrap().1, [expected]);
        }
        assert!(closest(&rows, Path::new("/ab")).is_none());
        assert_eq!(
            closest(&[row("root", "/")], Path::new("/")).unwrap().1,
            ["root"]
        );
    }

    #[test]
    fn workspace_ties_only_at_the_deepest_directory() {
        let rows = [
            row("A", "/a"),
            row("C", "/a/b"),
            row("B", "/a/other/../b"),
            row("C", "/a/b"),
        ];
        let (dir, names) = closest(&rows, Path::new("/a/b/./nested")).unwrap();
        assert_eq!(dir, Path::new("/a/b"));
        assert_eq!(names, ["B", "C"]);
    }

    #[test]
    fn workspace_matches_symlinks_from_either_side() {
        let dir = std::env::temp_dir().join(format!("necroproc-link-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let alias = dir.join("alias");
        std::os::unix::fs::symlink(&dir, &alias).unwrap();
        let rows = [
            row("A", alias.to_str().unwrap()),
            row("B", dir.to_str().unwrap()),
        ];
        assert_eq!(closest(&rows, &alias).unwrap().1, ["A", "B"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
