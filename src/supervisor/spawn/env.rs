//! The env vocabulary the raise and every hook build share: the
//! sequential expansion's helpers (one field's expansion, the
//! env-file and env-map layers, the anchoring law) and the two
//! delivery seats' strokes — the raise's resolved map
//! ([`resolve_attempt_env`]) and 134's delivery gate
//! ([`filter_delivered_env`]). One env-resolving law, every consumer
//! the same words; the cuts and retains call no expansion here — the
//! gate is a delivery fact, never an expansion one.

use snafu::ResultExt;

use super::SpawnPlan;
use crate::config::ParsedEnvLayers;
use crate::config::read_env_file;
use crate::config::resolve_env;
use crate::error::spawn::EnvFileSnafu;
use crate::error::spawn::MissingVarSnafu;
use crate::error::spawn::SpawnError;

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

/// The path-expansion step the env layers share: expand a field
/// against the given agg, then anchor vs the config dir.
/// Expand one path-bearing field, then anchor the result against the
/// config dir — the shared path rule (launcher fields and hook layers
/// alike: a `$VAR` may hold a relative path; the config-dir rule spans
/// it).
pub(in crate::supervisor) fn expand_and_anchor(
    field: &'static str,
    raw: &str,
    env: &BTreeMap<String, String>,
    config_dir: &Path,
) -> Result<PathBuf, SpawnError> {
    let expanded = expand_field(field, raw, env)?;
    Ok(crate::config::anchor_path(
        Path::new(&expanded),
        config_dir,
        &crate::util::paths::home_dir(),
    ))
}

/// THE ENV-FILE ANCHOR: a relative env-file entry anchors against the
/// `PWD` the chain holds AT ITS OWN POSITION (121) — the cwd step's
/// resolution when the layer declared one (the step rewrote `PWD`
/// before the files load), else the opening's (the declaring config's
/// directory), else an earlier layer's own `PWD` write. `agg`
/// arrives as the walk has built it — the opening's stroke is in
/// every real walk, so the variable is there; its absence (a bare
/// call outside a walk) fails the entry as `EnvFile`, never a panic.
/// The entry's `$VAR`s still expand against the agg at its layer
/// position first; an ABSOLUTE or `~` result anchors as always (the
/// config dir law) and asks for no `PWD` — but the anchor it once
/// sheltered is gone too: the cwd step already ran, and a variable
/// only this file defines refuses THERE, the variable named (the
/// cutoff).
pub(in crate::supervisor) fn anchor_env_file(
    field: &'static str,
    raw: &Path,
    agg: &BTreeMap<String, String>,
    config_dir: &Path,
) -> Result<PathBuf, SpawnError> {
    let expanded = expand_field(field, &raw.to_string_lossy(), agg)?;
    let expanded = Path::new(&expanded);
    let home = crate::util::paths::home_dir();
    // An ABSOLUTE or `~` entry never asks for the `PWD` — and the cwd
    // step already ran (the eager law): no lazy resolution hides here.
    if expanded.is_absolute() || expanded.to_string_lossy().starts_with('~') {
        return Ok(crate::config::anchor_path(expanded, config_dir, &home));
    }
    // RELATIVE: the `PWD` the chain holds — the walk's own variable.
    let Some(dir) = agg.get("PWD") else {
        return Err(crate::config::EnvFileError::Io {
            kind: std::io::ErrorKind::Other,
            message: String::from("no `cwd` is declared and no `PWD` stands in the env").into(),
        })
        .context(EnvFileSnafu {
            path: raw.to_path_buf(),
        });
    };
    let dir = PathBuf::from(dir);
    Ok(crate::config::anchor_path(expanded, &dir, &home))
}

pub(in crate::supervisor) type EnvFileAnchor<'a> =
    dyn Fn(&Path, &BTreeMap<String, String>) -> Result<PathBuf, SpawnError> + 'a;

/// One env-FILE layer of the sequential expansion: the entries load IN
/// ORDER, each raw path expanding against the agg SO FAR and anchoring
/// (a RELATIVE path against the `PWD` the chain holds at the entry's
/// position — [`anchor_env_file`]'s law); the file reads + parses (values RAW,
/// line order — dotenvy's substitution-against-the-daemon-env with
/// silent empties is gone); then every value expands against the agg
/// as of its own line, the EXPANDED result joining both the agg and
/// the returned map. So a file's `$HOME/logs` resolves (the daemon env
/// is the base), file lines chain (a later line may reference an
/// earlier one), and a file value referencing its own layer's env MAP
/// refuses named — the map joins AFTER the files, the sequential law's
/// position order. The paths expand BEFORE the contents load — a file
/// cannot feed its own path. THE ONE EXCUSE: an `optional: true`
/// entry whose file does not exist (`NotFound` ALONE) skips to the
/// next entry, the attempt standing; a file present but unreadable, or
/// a malformed one, fails whatever `optional` says. A later file's
/// value stands over an earlier's for one key — the returned map's own
/// law. AN ENTRY'S `prefix` RENAMES AT LOAD: every variable the file
/// defines joins under prefix + its own name, and under no other —
/// the raw name is never defined, so a later layer (map, field)
/// references the prefixed form, a sibling line referencing the raw
/// one refuses named (the cutoff law), and a `PWD=` or `NECROPROC_*=`
/// line under a prefix touches nothing of the chain's. The prefix is
/// LITERAL — a key's part, never expanded.
pub(in crate::supervisor) fn load_env_layer(
    entries: &[crate::config::EnvFile],
    agg: &mut BTreeMap<String, String>,
    anchor: &EnvFileAnchor,
) -> Result<BTreeMap<String, String>, SpawnError> {
    let mut joined = BTreeMap::new();
    for entry in entries {
        let anchored = anchor(entry.path(), agg)?;
        let parsed = match read_env_file(&anchored) {
            Ok(parsed) => parsed,
            // THE ONE EXCUSE: a missing OPTIONAL file — `NotFound`
            // alone — is skipped, the walk going on.
            Err(crate::config::EnvFileError::Io {
                kind: std::io::ErrorKind::NotFound,
                ..
            }) if entry.optional() => continue,
            Err(err) => {
                return Err(err).context(EnvFileSnafu {
                    path: anchored.clone(),
                });
            }
        };
        for (key, raw_value) in parsed.iter() {
            let value = expand_field("env file", raw_value, agg)?;
            // THE PREFIXED NAME IS THE NAME: the entry's `prefix`
            // joins every name the file defines, at the stroke itself
            // — the raw name is never defined, so a sibling line
            // referencing it refuses named (the cutoff law), and
            // every later layer references the prefixed form.
            let key = format!("{}{key}", entry.prefix());
            joined.insert(key.clone(), value.clone());
            agg.insert(key.clone(), value);
        }
    }
    Ok(joined)
}

/// One env MAP layer of the sequential expansion: every value expands
/// against the agg as of its own position (declaration order), the
/// EXPANDED result joins both the agg and the returned map — the child
/// receives resolved strings, and later entries (and layers) reference
/// the expanded form.
pub(in crate::supervisor) fn expand_env_map(
    map: &crate::config::EnvMap,
    agg: &mut BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, SpawnError> {
    let mut expanded = BTreeMap::new();
    for (key, raw) in map.iter() {
        let value = expand_field("env", raw, agg)?;
        expanded.insert(key.clone(), value.clone());
        agg.insert(key.clone(), value);
    }
    Ok(expanded)
}

/// The args error names the element (`args[3]`), not just the field.
pub(in crate::supervisor) fn field_of_args(index: usize) -> &'static str {
    // The leak-free bound: args lists are config-bounded and small; the
    // common indices (0..=8) cover every real invocation and stay
    // 'static.
    const SMALL: [&str; 9] = [
        "args[0]", "args[1]", "args[2]", "args[3]", "args[4]", "args[5]", "args[6]", "args[7]",
        "args[8]",
    ];
    SMALL.get(index).copied().unwrap_or("args")
}

/// One field's expansion; a failure names the field, the pattern as
/// written, and the first missing variable.
pub(in crate::supervisor) fn expand_field(
    field: &'static str,
    raw: &str,
    env: &BTreeMap<String, String>,
) -> Result<String, SpawnError> {
    match crate::config::expand(raw, env) {
        Ok(value) => Ok(value),
        Err(missing) => MissingVarSnafu {
            field,
            pattern: raw.to_string(),
            var: missing.var,
        }
        .fail(),
    }
}

/// The child env, resolved fresh: the SAME parsed file maps the
/// expansion agg loaded (one read per attempt — the env the fields
/// expanded against is the env the child receives), merged over the
/// attempt's captured daemon base env by [`resolve_env`]'s documented
/// order.
pub(super) fn resolve_attempt_env(
    plan: &SpawnPlan,
    daemon_env: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    resolve_env(
        &ParsedEnvLayers {
            process_file: plan.process_file.clone(),
            process_env: plan.process_env.clone(),
            preset_file: plan.preset_file.clone(),
            preset_env: plan.preset_env.clone(),
        },
        daemon_env,
    )
}

/// THE DELIVERY GATE (134): the final env map, THE LIST. `None` at
/// both layers is NO GATE — the map stands byte-for-byte; either
/// `Some` is the gate, a name delivered only when the WHOLE of it
/// matches a pattern of EITHER list (the union, nothing compiling —
/// the sets rode the DTO and their clones). THE GATE SITS BETWEEN
/// THE FILES AND THE MAPS (ruled): the names the config's `env`
/// maps declare — process-level and the preset's own alike — stand
/// under the bypass beside the bequeathed ones (the maps' values
/// already stand over the files in the merge, so the delivered
/// winner is unchanged); every other name — the inherited env, the
/// server layer, every FILE, `PWD`, `DAEMON_PWD`, the `TERM`
/// default — is under the list. A DELIVERY GATE, NEVER AN EXPANSION
/// FACT: this runs after the plan and every field expanded against
/// the whole agg.
pub(super) fn filter_delivered_env(
    env: &mut BTreeMap<String, String>,
    layers: &crate::entity::EnvLayers,
    bequeathed: &[String],
) {
    if layers.process_env_whitelist.is_none() && layers.preset_env_whitelist.is_none() {
        return;
    }
    // THE DECLARED NAMES: the two `env` maps' keys, raw as the config
    // wrote them — the plan's expanded maps share the keys (expansion
    // touches values only).
    let declared: Vec<&String> = layers
        .process_env
        .iter()
        .map(|(key, _)| key)
        .chain(layers.preset_env.iter().map(|(key, _)| key))
        .collect();
    env.retain(|name, _| {
        bequeathed.contains(name)
            || declared.contains(&name)
            || layers
                .process_env_whitelist
                .as_ref()
                .is_some_and(|filters| filters.admits(name))
            || layers
                .preset_env_whitelist
                .as_ref()
                .is_some_and(|filters| filters.admits(name))
    });
}
