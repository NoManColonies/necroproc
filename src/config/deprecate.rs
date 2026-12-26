//! The deprecation registry: deprecated YAML keys collected at load,
//! taught at two surfaces (the daemon's boot log; `config verify`).
//!
//! THE MECHANISM — A REGISTRY, NOT SCATTERED WARNS: one const table of
//! deprecated key → teaching message; a future deprecation is one row.
//! THE SECOND SPECIES — THE ABSENCE: the table speaks keys, and the
//! absence of one is a sighting too — an instruction without a
//! declared or inherited `cwd` warns: it runs where `PWD` points — the declaring file's
//! own directory unless a layer above rewrote it (121's fallback) —
//! and every path anchored to the working directory follows. A future
//! deprecation is one row; the absence is one const.
//! THE COLLECTION — THE VALUE-LINT LAW: each file's text parses to a
//! [`yaml_serde::Value`] once the composer knows the file's effective
//! workspace. A recursive walk over the mapping keys
//! collects one [`Deprecation`] per sighting — the warning names its
//! exact address in the config's vocabulary (`process 'api' pre-spawn
//! hook #2`). Comments are not values, so a comment mentioning a
//! deprecated key is never a sighting; unknown keys are the typed
//! parse's refusals, not the lint's business; the DTOs are never
//! touched (no wire-type gymnastics — the lint reads the text's shape).

use std::fmt;
use std::path::Path;
use std::path::PathBuf;

use yaml_serde::Value;

/// THE TABLE: deprecated key → the message that teaches the write.
/// A new deprecation is one row here — nothing else moves.
const TABLE: &[(&str, &str)] = &[
    (
        "stdout_as_env_bequest",
        "`stdout_as_env_bequest` is deprecated — write `stdout_piped_to: \
         env_bequest` instead (the old key's `false` was the default \
         `screen`)",
    ),
    (
        "env_file",
        "`env_file` is deprecated — write `env_files:` with the path as \
         its one item (a list; each entry a path or `{path, optional, prefix}`)",
    ),
    // THE TOMBSTONE (127.2): the key parses on `[server]` and sets
    // nothing — this row is the only thing it still does.
    (
        "scrollback",
        "`scrollback` is deprecated — it no longer sets anything; write \
         `scrollback_capacity:` (a byte count: `\"2MiB\"`, `\"512KiB\"` or a \
         bare number)",
    ),
];

/// One row's words, by key — the schema's hand-marked tombstones speak
/// the registry's own message, so the two surfaces cannot drift.
pub(crate) fn row(key: &str) -> Option<&'static str> {
    TABLE
        .iter()
        .find(|(deprecated, _)| *deprecated == key)
        .map(|(_, message)| *message)
}

/// THE ABSENCE'S WORDS: the message the second species teaches, one
/// const. The fallback IS the message's subject: where `PWD` points —
/// this file's own directory unless a layer above rewrites it (121's
/// law); the declarations are `.` (this file's own directory) and the
/// two home forms — the QUOTED tilde (a bare `~` is YAML's null,
/// judged exactly as no `cwd` at all) and the daemon's own `$HOME`.
const NO_CWD: &str = "declares no `cwd` — it runs where `PWD` points, \
    this file's own directory unless a layer above rewrites it, and \
    every path anchored to the working directory follows; declare \
    `cwd` to pin it — `.` is this file's own directory; a process \
    that does not care where it runs takes \"~\" (quoted — a bare `~` \
    is YAML's null) or `$HOME`: the home directory, wherever \
    necroproc is launched";

/// One sighting of a deprecated key: the file it sits in, its address
/// in the config's vocabulary, and the table row's teaching message.
#[derive(Debug)]
pub struct Deprecation {
    pub file: PathBuf,
    pub address: String,
    pub message: String,
}

impl fmt::Display for Deprecation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} ({})",
            self.address,
            self.message,
            self.file.display()
        )
    }
}

/// The lint: parse the text to a raw [`Value`] (comments already gone
/// — YAML's parser eats them) and walk it. A text that does not parse
/// lint to nothing: a broken config's fix is its parse error, not its
/// warnings.
pub(crate) fn lint(
    text: &str,
    file: &Path,
    workspace: Option<&super::Workspace>,
) -> Vec<Deprecation> {
    let Ok(value) = yaml_serde::from_str::<Value>(text) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    walk(&value, &mut Vec::new(), file, workspace, &mut found);
    found
}

/// The recursive walk over the raw tree, naming each descent in the
/// config's vocabulary: a `processes:` element contributes `process
/// '<name>'` (the element's `name` key — `#N` when nameless), a
/// non-empty `presets:` a shaped variant (`preset '<name>'` — `#N`
/// nameless), a lifecycle hook element a numbered hook;
/// every other level contributes its key. A deprecated key collects
/// at the address it SITS AT — the leaf is not part of the address,
/// the message names it — then the walk descends past it (a
/// deprecated key may nest deprecated ones; the table is flat, the
/// tree is not).
fn walk(
    value: &Value,
    address: &mut Vec<String>,
    file: &Path,
    workspace: Option<&super::Workspace>,
    found: &mut Vec<Deprecation>,
) {
    let Value::Mapping(map) = value else {
        // A bare sequence at this position (an unshaped list): its
        // elements walk unnamed — the table's keys live in mappings.
        if let Value::Sequence(items) = value {
            for item in items {
                walk(item, address, file, workspace, found);
            }
        }
        return;
    };
    for (key, child) in map {
        let Some(key) = key.as_str() else {
            continue; // non-string keys: the table never speaks them
        };
        if let Some((_, message)) = TABLE.iter().find(|(dep, _)| *dep == key) {
            // The sighting's address: where it sits. A root-level key
            // has no address to speak of — the key itself stands in.
            let address = if address.is_empty() {
                key.to_string()
            } else {
                address.join(" ")
            };
            found.push(Deprecation {
                file: file.to_path_buf(),
                address,
                message: (*message).to_string(),
            });
        }
        match (key, child) {
            // THE SHAPED LEVELS: the container's name is replaced by
            // its per-element vocabulary — `processes` and the hook
            // lists never read as bare keys in an address.
            ("processes" | "tasks", Value::Sequence(items)) => {
                for (index, item) in items.iter().enumerate() {
                    let named = item
                        .as_mapping()
                        .and_then(|map| map.get("name"))
                        .and_then(Value::as_str);
                    address.push(match named {
                        Some(name) => {
                            let kind = if key == "tasks" { "task" } else { "process" };
                            match workspace {
                                Some(ws) => format!("{kind} '{}/{name}'", ws.name),
                                None => format!("{kind} '{name}'"),
                            }
                        }
                        None => format!("#{}", index + 1),
                    });
                    // THE ABSENCE SPECIES: the instructions this
                    // element shapes are judged on their `cwd` —
                    // with explicit presets each preset judges on
                    // ITSELF (the shaped level below lands their
                    // addresses), without them the process alone
                    // does. `cwd: .` and every non-empty string
                    // declare; a bare `~` parses null — judged,
                    // exactly as an absent key is.
                    let preset_list = item
                        .as_mapping()
                        .and_then(|map| map.get("presets"))
                        .and_then(Value::as_sequence)
                        .filter(|presets| !presets.is_empty());
                    if preset_list.is_none() {
                        judge(item, address, file, workspace, found);
                    }
                    walk(item, address, file, workspace, found);
                    address.pop();
                }
            }
            ("presets", Value::Sequence(presets)) if !presets.is_empty() => {
                // THE SHAPED PRESET LEVEL: each variant's address
                // names it — `preset '<name>'`, `#N` nameless — the
                // absence's judgement riding the same landing (a
                // cwd-less preset warns on itself; the address the
                // env-file family's sightings take too).
                for (index, preset) in presets.iter().enumerate() {
                    let named = preset
                        .as_mapping()
                        .and_then(|map| map.get("name"))
                        .and_then(Value::as_str);
                    address.push(match named {
                        Some(name) => format!("preset '{name}'"),
                        None => format!("#{}", index + 1),
                    });
                    judge(preset, address, file, workspace, found);
                    walk(preset, address, file, workspace, found);
                    address.pop();
                }
            }
            (
                "pre_spawn" | "postmortem" | "before_init" | "post_cleanup" | "on_restart"
                | "on_healthy",
                Value::Sequence(items),
            ) => {
                let voice = key.replace('_', "-");
                for (index, item) in items.iter().enumerate() {
                    address.push(format!("{voice} hook #{}", index + 1));
                    walk(item, address, file, workspace, found);
                    address.pop();
                }
            }
            (_, child) => {
                address.push(key.to_string());
                walk(child, address, file, workspace, found);
                address.pop();
            }
        }
    }
}

/// THE ABSENCE'S JUDGEMENT: a mapping carrying no `cwd` — or carrying
/// it null (a bare `~` is YAML's null) or empty — is ONE sighting at
/// its landed address, the const's words. Every non-empty string is a
/// declaration (`.` first among them; the quoted `"~"` and `$HOME`
/// the taught home forms); a non-mapping element is never judged.
fn judge(
    value: &Value,
    address: &[String],
    file: &Path,
    workspace: Option<&super::Workspace>,
    found: &mut Vec<Deprecation>,
) {
    let Some(map) = value.as_mapping() else {
        return;
    };
    let unset = match map.get("cwd") {
        None | Some(Value::Null) => workspace
            .and_then(|ws| ws.cwd.as_ref())
            .is_none_or(|cwd| cwd.as_os_str().is_empty()),
        Some(Value::String(text)) => text.is_empty(),
        Some(_) => false,
    };
    if unset {
        found.push(Deprecation {
            file: file.to_path_buf(),
            address: address.join(" "),
            message: NO_CWD.to_string(),
        });
    }
}

#[cfg(test)]
mod tests;
