//! The hooks' construction: one hook's exec vocabulary through the
//! SAME expansion process as any other instruction — the layered agg
//! (the spawn-time base ⊕ the deltas so far ⊕ the hook's own file and
//! map, the daemon's context vars topmost), the bequest parser, and
//! the deltas against what was actually sent.

use std::collections::BTreeMap;
use std::path::Path;

use crate::entity::HookScript;
use crate::error::spawn::SpawnError;

use super::BuiltHook;
use super::HookFacts;

use crate::supervisor::spawn::expand_and_anchor;
use crate::supervisor::spawn::expand_env_map;
use crate::supervisor::spawn::expand_field;
use crate::supervisor::spawn::field_of_args;
use crate::supervisor::spawn::load_env_layer;

/// Build one hook's exec vocabulary — the mini-instruction through the
/// SAME expansion process as any other. The agg starts at the full
/// spawn-time base (daemon ⊕ the plan's four expanded env maps — the same
/// agg the main command's launcher fields expanded against), the
/// deltas so far join (hook N sees hook N−1's deltas), then the
/// hook's own file (path first — a file cannot feed its own path) and
/// map (values sequential) load BY THE MAIN COMMAND'S OWN LAW; the
/// launcher fields expand last against the fully-loaded agg. The
/// context vars join topmost — in the agg (so a hook field may
/// reference them like any daemon-env var) and in the delivered env —
/// the daemon's facts outrank every layer.
pub(super) fn build_hook(
    facts: &HookFacts,
    hook: &HookScript,
    process_base: &BTreeMap<String, String>,
    deltas: &BTreeMap<String, String>,
    config_dir: &Path,
    default_cwd: Option<&Path>,
) -> Result<BuiltHook, SpawnError> {
    let HookFacts {
        name,
        attempt,
        death_reason,
    } = facts;
    let attempt = *attempt;
    let mut agg = process_base.clone();
    for (key, value) in deltas {
        agg.insert(key.clone(), value.clone());
    }
    let hook_file = load_env_layer(hook.env_file.as_deref(), &mut agg, &|field, raw, env| {
        expand_and_anchor(field, raw, env, config_dir)
    })?;
    let hook_env = expand_env_map(&hook.env, &mut agg)?;

    // The daemon's facts join the EXPANSION vocabulary too, topmost —
    // over the base, the deltas, and the hook's own layers (nothing a
    // config layer says can rename the process or rewrite the death).
    // A hook field may reference them like any daemon-env var.
    agg.insert(String::from("NECROPROC_PROCESS"), name.to_string());
    agg.insert(String::from("NECROPROC_ATTEMPT"), attempt.to_string());
    if let Some(reason) = death_reason {
        agg.insert(String::from("NECROPROC_DEATH_REASON"), reason.to_string());
    }

    let mut env = process_base.clone();
    env.extend(deltas.iter().map(|(k, v)| (k.clone(), v.clone())));
    env.extend(hook_file);
    env.extend(hook_env);
    env.insert(String::from("NECROPROC_PROCESS"), name.to_string());
    env.insert(String::from("NECROPROC_ATTEMPT"), attempt.to_string());
    // The death fact joins the context vars for a postmortem walk —
    // the same words the death banner names in its parentheses.
    if let Some(reason) = death_reason {
        env.insert(String::from("NECROPROC_DEATH_REASON"), reason.to_string());
    }

    Ok(BuiltHook {
        cmd: expand_field("cmd", &hook.cmd, &agg)?,
        args: hook
            .args
            .iter()
            .enumerate()
            .map(|(index, arg)| expand_field(field_of_args(index), arg, &agg))
            .collect::<Result<Vec<_>, _>>()?,
        cwd: match hook.cwd.as_deref() {
            Some(raw) => Some(expand_and_anchor(
                "cwd",
                &raw.to_string_lossy(),
                &agg,
                config_dir,
            )?),
            None => default_cwd.map(Path::to_path_buf),
        },
        env,
    })
}

/// Parse captured stdout as env lines, tolerantly: plain `KEY=VALUE`
/// and `export KEY=VALUE` forms both accepted (the value grammar is
/// the env files' — quotes decoded, inline comments stripped); blank
/// lines skipped; anything else comes back as junk for the caller to
/// warn about. No expansion here — the hook computed its own values;
/// they are taken literally.
pub(super) fn parse_bequest(stdout: &str) -> (Vec<(String, String)>, Vec<String>) {
    let mut pairs = Vec::new();
    let mut junk = Vec::new();
    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let line = line
            .strip_prefix("export ")
            .map(str::trim_start)
            .unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            junk.push(raw_line.to_string());
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            junk.push(raw_line.to_string());
            continue;
        }
        pairs.push((key.to_string(), crate::config::decode_value(value.trim())));
    }
    (pairs, junk)
}

/// The bequest's deltas: a parsed line that matches what the hook was
/// SENT is not news — only new keys and changed values bequeath.
pub(super) fn bequest_deltas(
    pairs: Vec<(String, String)>,
    sent: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    pairs
        .into_iter()
        .filter(|(key, value)| sent.get(key) != Some(value))
        .collect()
}
