//! The file law's teeth: no Rust file in the crate — `src/` or
//! `tests/`, test modules included — runs past 1,000 lines. A file that
//! crosses the line is split into its own module directory before
//! anything else grows beside it. This guard exists because clippy has
//! no file-length lint to turn on; the measure is the plain `wc -l`
//! count, blanks included. The allowlist is empty — both integration
//! suites live under the law — and nothing joins it without a
//! deliberate edit here.

use std::fs;
use std::path::Path;
use std::path::PathBuf;

/// The line the law draws.
const LIMIT: usize = 1000;

/// The files outside the law. None — both integration suites were
/// split under the law, and the list never grows by accident.
const OUTSIDE_THE_LAW: [&str; 0] = [];

#[test]
fn no_rust_file_runs_past_the_thousand_line_law() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));

    // The allowlist stays honest: a name it carries must exist.
    for gone in OUTSIDE_THE_LAW {
        assert!(
            root.join(gone).is_file(),
            "the allowlist names {gone}, but the file is gone — prune the list"
        );
    }

    let mut files = Vec::new();
    for dir in ["src", "tests"] {
        collect_rust_files(&root.join(dir), &mut files);
    }
    files.sort();

    let offenders: Vec<(String, usize)> = files
        .iter()
        .filter_map(|path| {
            let rel = path
                .strip_prefix(root)
                .expect("every walked file sits under the manifest")
                .display()
                .to_string();
            if OUTSIDE_THE_LAW.contains(&rel.as_str()) {
                return None;
            }
            let lines = fs::read_to_string(path)
                .unwrap_or_else(|_| panic!("{rel} reads"))
                .lines()
                .count();
            (lines > LIMIT).then_some((rel, lines))
        })
        .collect();

    assert!(
        offenders.is_empty(),
        "the file law draws its line at {LIMIT} — these run past it:\n{}",
        offenders
            .iter()
            .map(|(path, lines)| format!("  {path}: {lines}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
}

/// Every `.rs` under `dir`, recursively.
fn collect_rust_files(dir: &Path, into: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|_| panic!("{} reads", dir.display()));
    for entry in entries {
        let entry = entry.expect("the directory entry reads");
        let path = entry.path();
        if path.is_dir() {
            collect_rust_files(&path, into);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            into.push(path);
        }
    }
}
