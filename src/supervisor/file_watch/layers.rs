//! The ONE layered walk — the watcher's mirror of the spawn's own
//! resolution ([`super`]'s classification consumes its yield): the
//! env_files entries it would read (in order), the watches entries
//! resolved at their layer positions, and the EFFECTIVE `cwd` — the
//! declared one resolved the spawn's way, else where the chain's
//! `PWD` points (121). The env entry's resolution is the spawn's own
//! anchor, seated beside `crate::supervisor::spawn::anchor_env_file`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::Watched;
use crate::config::read_env_file;
use crate::supervisor::spawn::expand_and_anchor;
use crate::supervisor::spawn::expand_env_map;

/// The ONE layered walk — exactly what an attempt's spawn builds and
/// reads — yielding the env_files entries it would read (in order,
/// each with its `optional` posture riding), the watches entries
/// resolved at their layer positions, and the EFFECTIVE `cwd` (the
/// DECLARED `cwd` resolved the spawn's own way, else the `PWD` the
/// chain holds — 121's rule 4, the spawn's fallback verbatim). THE
/// ENV-RESOLVING LAW (120/121), the spawn walk's third copy: the walk
/// OPENS with the chain's own variables (`PWD` = the declaring
/// config's directory, `DAEMON_PWD` = the daemon's own), then the
/// `cwd` step — the shorthand's against the daemon env and the
/// opening, a preset's after the process layers (the FILES then the
/// map, 122's rule 4 fallen; the shape flag
/// keys the order) — and a declared cwd rewrites `PWD` before the
/// layers load (the layers' `$PWD` is the child's). The server layer
/// is already in the base (122: `daemon_env()` folded it; the second
/// stroke's `PWD` rewrite sits above it). The process-level
/// watches expand against the agg as of the process level (the cwd
/// step's agg ⊕ the process layers),
/// preset-level against the completed agg (the preset's own env feeds
/// its own fields) — the same agg each saw before, at the same
/// position. The env_files entries anchor against the `PWD` the chain
/// holds at their positions (the resolved cwd, else the opening's);
/// the watches anchor under the EFFECTIVE cwd — the declared
/// resolution, else that same `PWD` (the daemon's own directory is no
/// fallback: a layer without a `cwd` runs where the chain points).
/// BEST-EFFORT by
/// the failure posture: a layer whose path expansion fails (an unset
/// variable — the watcher never watches a literal `$VAR`) or whose
/// file cannot be read for the NEXT layer's inputs stops the walk;
/// the spawn itself fails the same way at raise, and the watcher has
/// nothing to watch — what the walk loaded is yielded, the cwd
/// unknown, and a relative directory contributes nothing. A watches
/// PATH that fails to expand simply contributes nothing. THE ONE
/// EXCUSE (119): a missing OPTIONAL entry neither stops the walk nor
/// joins the agg — the path is collected (the path is still the path)
/// and the walk goes on, the spawn skipping it the same way.
pub(super) fn resolved_layers(
    instruction: &crate::entity::ProcessInstruction,
    daemon_env: &BTreeMap<String, String>,
    daemon_cwd: Option<&std::path::Path>,
) -> (Vec<(PathBuf, bool)>, Vec<Watched>, Option<PathBuf>) {
    walk(
        instruction,
        daemon_env,
        daemon_cwd,
        &instruction.watches.process,
        &instruction.watches.preset,
    )
}

/// A separate consumer of the same walk. Seal paths never enter the
/// restart watch set, and the preset cannot supply or override them.
pub(crate) fn seal_paths(
    instruction: &crate::entity::ProcessInstruction,
    daemon_env: &BTreeMap<String, String>,
    daemon_cwd: Option<&std::path::Path>,
) -> impl Iterator<Item = PathBuf> {
    walk(instruction, daemon_env, daemon_cwd, &instruction.seals, &[])
        .1
        .into_iter()
        .map(|entry| entry.path)
}

fn walk(
    instruction: &crate::entity::ProcessInstruction,
    daemon_env: &BTreeMap<String, String>,
    daemon_cwd: Option<&std::path::Path>,
    process_paths: &[PathBuf],
    preset_paths: &[PathBuf],
) -> (Vec<(PathBuf, bool)>, Vec<Watched>, Option<PathBuf>) {
    let mut agg = daemon_env.clone();
    // THE OPENING (121): the chain's own variables join first — the
    // SERVER LAYER is already in the base (122: `daemon_env()` folded
    // it; this stroke's `PWD` rewrite sits above it).
    crate::supervisor::spawn::open_env_chain(&mut agg, &instruction.config_dir, daemon_cwd);
    let mut env_files = Vec::new();
    // Law 3's head (122, rule 4 FALLEN): the preset shape's process
    // layers open the walk — the FILES then the map (rule 2's letter),
    // the files anchored at the `PWD` the second stroke wrote.
    if !instruction.implicit_default
        && !resolve_file_layer(
            &instruction.env.process_env_files,
            &mut agg,
            &instruction.config_dir,
            &mut env_files,
        )
    {
        return (env_files, Vec::new(), None);
    }
    if !instruction.implicit_default
        && expand_env_map(&instruction.env.process_env, &mut agg).is_err()
    {
        return (env_files, Vec::new(), None);
    }
    // THE CWD STEP — the law's first step of its layer; declared, the
    // `PWD` rewrite joins before the layers load. Unresolvable: the
    // spawn fails the same way at raise — unknown here, the declared
    // staying None.
    let declared = instruction.cwd.as_deref().and_then(|raw| {
        expand_and_anchor("cwd", &raw.to_string_lossy(), &agg, &instruction.config_dir).ok()
    });
    if let Some(dir) = declared.as_deref() {
        agg.insert(String::from("PWD"), dir.to_string_lossy().into_owned());
    }
    if instruction.implicit_default
        && !resolve_file_layer(
            &instruction.env.process_env_files,
            &mut agg,
            &instruction.config_dir,
            &mut env_files,
        )
    {
        return (env_files, Vec::new(), None);
    }
    // The process map joins where the law seats it — after the cwd
    // step under the shorthand (it already joined above under
    // presets, after its files), before the preset file's path loads
    // either way.
    if instruction.implicit_default
        && expand_env_map(&instruction.env.process_env, &mut agg).is_err()
    {
        return (env_files, Vec::new(), None);
    }
    // THE PROCESS SNAPSHOT: the agg as of the process level — what the
    // process-level watches expand against (the preset layers join
    // after, never beneath them).
    let process_agg = agg.clone();
    if !resolve_file_layer(
        &instruction.env.preset_env_files,
        &mut agg,
        &instruction.config_dir,
        &mut env_files,
    ) {
        return (env_files, Vec::new(), None);
    }
    // The preset map joins last — the highest layer, feeding the
    // preset-level watches expansion exactly as it feeds the preset's
    // own launcher fields. (The env_files yield above is complete
    // before this joins, so a failing map value changes nothing for
    // that family.)
    if expand_env_map(&instruction.env.preset_env, &mut agg).is_err() {
        return (env_files, Vec::new(), None);
    }
    // The watches' anchor: the EFFECTIVE cwd (121, rule 4) — the
    // declared resolution, else the `PWD` the chain holds after every
    // layer (the opening's unless a layer's own `PWD` write moved it).
    let effective = declared
        .clone()
        .or_else(|| agg.get("PWD").map(std::path::PathBuf::from));
    let Some(effective) = effective else {
        // Unreachable in a real walk (the opening owns `PWD`) — the
        // walk yields nothing rather than guess a directory.
        return (env_files, Vec::new(), None);
    };
    let mut watches = Vec::new();
    expand_watches(
        process_paths,
        &process_agg,
        &instruction.config_dir,
        &effective,
        &mut watches,
    );
    expand_watches(
        preset_paths,
        &agg,
        &instruction.config_dir,
        &effective,
        &mut watches,
    );
    (env_files, watches, Some(effective))
}

/// The watches entries of one layer position: each expands and anchors
/// against the agg as of ITS position — the sequential law — the kind
/// taken by the cwd probe (a relative DIRECTORY under the process's
/// effective working directory is a tree). BEST-EFFORT per path: an
/// unresolvable one contributes nothing (the watcher never watches a
/// literal `$VAR`).
fn expand_watches(
    raws: &[PathBuf],
    agg: &BTreeMap<String, String>,
    config_dir: &std::path::Path,
    cwd: &std::path::Path,
    into: &mut Vec<Watched>,
) {
    for raw in raws {
        resolve_watch(raw, agg, config_dir, cwd, into);
    }
}

/// THE ANCHOR — one `watches` entry, resolved and KINDED: the raw
/// expands against its layer's agg (an unresolvable `$VAR`
/// contributes nothing — the watcher never watches a literal `$VAR`).
/// EVERY RELATIVE entry — file and directory alike — anchors against
/// THE PROCESS'S EFFECTIVE CWD (`resolve_path`'s lexical law): a
/// directory there is a TREE rooted at that very path, a file a
/// watched file at that very path. An ABSOLUTE or `~` entry anchors
/// against the config dir as today (absolute paths ignore the base,
/// the tilde finds the home) and takes its kind from the probe on
/// that path. A file-kind entry that somehow lands on a directory on
/// disk is the attach's guard, named.
pub(super) fn resolve_watch(
    raw: &std::path::Path,
    agg: &BTreeMap<String, String>,
    config_dir: &std::path::Path,
    cwd: &std::path::Path,
    into: &mut Vec<Watched>,
) {
    let home = crate::util::paths::home_dir();
    let Ok(expanded) =
        crate::supervisor::spawn::expand_field("watches", &raw.to_string_lossy(), agg)
    else {
        return;
    };
    let expanded = std::path::Path::new(&expanded);
    // A leading `~` anchors against the home (the tilde's own law) —
    // not relative, whatever follows it.
    let relative = !expanded.is_absolute() && !expanded.to_string_lossy().starts_with('~');
    if relative {
        // EVERY RELATIVE ENTRY — file and directory alike — anchors
        // under the process's effective working directory: a
        // directory there is a tree rooted at that very path, a file
        // a watched file at that very path. The config dir is not
        // consulted for a relative watches path.
        let rooted = crate::config::anchor_path(expanded, cwd, &home);
        into.push(Watched {
            tree: rooted.is_dir(),
            path: rooted,
            optional: false,
        });
        return;
    }
    let path = crate::config::anchor_path(expanded, config_dir, &home);
    into.push(Watched {
        tree: path.is_dir(),
        path,
        optional: false,
    });
}

/// One env-FILE layer for WATCH purposes: the entries load IN ORDER,
/// each path expanding and anchoring — the spawn's own seat
/// (`anchor_env_file`): a RELATIVE path against the `PWD` the chain
/// holds at the entry's position (the walk opens with that variable;
/// the lazy re-read is gone); an ABSOLUTE or `~` path never asks for
/// it — the same resolution the raise builds, so a layer that would
/// fail there stops the walk here (collected into `files` even when
/// the read then fails — the path is still the path), the contents
/// joining the agg for the later layers. FALSE stops the walk (the
/// later layers would resolve differently at spawn too — which fails
/// there). THE ONE EXCUSE (119): a missing OPTIONAL entry is
/// collected — its `optional` posture riding the pair — and the walk
/// goes on, the agg untouched (the spawn skips it the same way); a
/// file present but unreadable, or a malformed one, still stops the
/// walk.
fn resolve_file_layer(
    entries: &[crate::config::EnvFile],
    agg: &mut BTreeMap<String, String>,
    config_dir: &std::path::Path,
    files: &mut Vec<(PathBuf, bool)>,
) -> bool {
    for entry in entries {
        let Ok(path) =
            crate::supervisor::spawn::anchor_env_file("env file", entry.path(), agg, config_dir)
        else {
            return false;
        };
        files.push((path.clone(), entry.optional()));
        let parsed = match read_env_file(&path) {
            Ok(parsed) => parsed,
            // THE ONE EXCUSE: a missing OPTIONAL file — the walk goes
            // on, the agg as if the entry were absent.
            Err(crate::config::EnvFileError::Io {
                kind: std::io::ErrorKind::NotFound,
                ..
            }) if entry.optional() => continue,
            Err(_) => return false,
        };
        // The values expand against the agg as of their own position
        // (the spawn path's sequential law); a failing value stops the
        // walk the same way the spawn's raise would fail.
        for (key, raw_value) in parsed.0 {
            let Ok(value) = crate::supervisor::spawn::expand_field("env file", &raw_value, agg)
            else {
                return false;
            };
            agg.insert(key, value);
        }
    }
    true
}
