//! The deprecation registry: deprecated YAML keys collected at load,
//! taught at two surfaces (the daemon's boot log; `config verify`).
//!
//! THE MECHANISM — A REGISTRY, NOT SCATTERED WARNS: one const table of
//! deprecated key → teaching message; a future deprecation is one row.
//! THE COLLECTION — THE VALUE-LINT LAW: each file's text parses to a
//! [`yaml_serde::Value`] BEFORE the typed parse (the walker rides every
//! text, includes included), and a recursive walk over the mapping keys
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
const TABLE: &[(&str, &str)] = &[(
    "stdout_as_env_bequest",
    "`stdout_as_env_bequest` is deprecated — write `stdout_piped_to: \
     env_bequest` instead (the old key's `false` was the default \
     `screen`)",
)];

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
pub(crate) fn lint(text: &str, file: &Path) -> Vec<Deprecation> {
    let Ok(value) = yaml_serde::from_str::<Value>(text) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    walk(&value, &mut Vec::new(), file, &mut found);
    found
}

/// The recursive walk over the raw tree, naming each descent in the
/// config's vocabulary: a `processes:` element contributes `process
/// '<name>'` (the element's `name` key — `#N` when nameless), a
/// `pre_spawn:` / `postmortem:` element a numbered hook; every other
/// level contributes its key. A deprecated key collects at the address
/// it SITS AT — the leaf is not part of the address, the message names
/// it — then the walk descends past it (a deprecated key may nest
/// deprecated ones; the table is flat, the tree is not).
fn walk(value: &Value, address: &mut Vec<String>, file: &Path, found: &mut Vec<Deprecation>) {
    let Value::Mapping(map) = value else {
        // A bare sequence at this position (an unshaped list): its
        // elements walk unnamed — the table's keys live in mappings.
        if let Value::Sequence(items) = value {
            for item in items {
                walk(item, address, file, found);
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
            ("processes", Value::Sequence(items)) => {
                for (index, item) in items.iter().enumerate() {
                    let named = item
                        .as_mapping()
                        .and_then(|map| map.get("name"))
                        .and_then(Value::as_str);
                    address.push(match named {
                        Some(name) => format!("process '{name}'"),
                        None => format!("#{}", index + 1),
                    });
                    walk(item, address, file, found);
                    address.pop();
                }
            }
            ("pre_spawn" | "postmortem", Value::Sequence(items)) => {
                let voice = if key == "pre_spawn" {
                    "pre-spawn"
                } else {
                    "postmortem"
                };
                for (index, item) in items.iter().enumerate() {
                    address.push(format!("{voice} hook #{}", index + 1));
                    walk(item, address, file, found);
                    address.pop();
                }
            }
            (_, child) => {
                address.push(key.to_string());
                walk(child, address, file, found);
                address.pop();
            }
        }
    }
}

#[cfg(test)]
mod tests;
