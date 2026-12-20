//! The hooks' construction: one hook's exec vocabulary through the
//! SAME env-resolving law as any other instruction — the layered agg
//! (the spawn-time base ⊕ the deltas ⊕ THE CONTEXT VARS ⊕ the cwd
//! step ⊕ the hook's own file and map, the context vars topmost
//! again), the bequest parser, and the deltas against what was
//! actually sent. THE HOOK LAYER (120, Law 2's move + Delta 4): the
//! hook's declared `cwd` resolves FIRST — against the base ⊕ the
//! deltas ⊕ the context vars (a RELATIVE result anchoring at the
//! inherited `PWD`, never the config dir) — and when declared
//! rewrites `PWD`, so
//! the hook's own file values and fields read the HOOK's directory
//! (`$PWD` there is the hook's, not the process's); an undeclared
//! `cwd` rewrites nothing (the process's inherited `PWD` stands —
//! 121: where the chain points, the process's effective cwd). The
//! hook's env file anchors against the `PWD` the chain holds at the
//! entry's position — the hook's resolved cwd, else the base's. The
//! hook RUNS in its effective cwd — the resolved declared one, else
//! the process's — always set (121: the daemon's directory never
//! reaches a hook by absence), and the delivered `PWD` names it.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use crate::config::EnvMap;
use crate::entity::HookScript;
use crate::entity::LifecycleHook;
use crate::error::spawn::SpawnError;

use super::BuiltHook;
use super::HookFacts;

use crate::supervisor::spawn::anchor_env_file;
use crate::supervisor::spawn::expand_env_map;
use crate::supervisor::spawn::expand_field;
use crate::supervisor::spawn::field_of_args;
use crate::supervisor::spawn::load_env_layer;

/// The launcher fields every hook struct shares — the build law's one
/// input set (`cmd`, `args`, `cwd`, `env_files`, `env`, `timeout`,
/// `env_whitelist`, `strip_env_prefixes`).
/// [`HookScript`] speaks it with the stdout voices on top;
/// [`LifecycleHook`] speaks it bare (the book-end walks — plain
/// scripts only). The build reads exactly these, so one generic body
/// serves both liturgies and the book-end walks verbatim.
pub(super) trait HookFields {
    fn cmd(&self) -> &str;
    fn args(&self) -> &[String];
    fn cwd(&self) -> Option<&Path>;
    fn env_files(&self) -> &[crate::config::EnvFile];
    fn env(&self) -> &EnvMap;
    fn timeout(&self) -> Option<Duration>;
    /// The hook's own secret references — AS WRITTEN (names and env
    /// names, never a value). The run reads them at the hook's own
    /// spawn; the build carries them untouched.
    fn secrets(&self) -> &[crate::entity::SecretRef];
    /// The hook's own delivery gate (134) — compiled as the config
    /// read; the build retains against it at its end, the process's
    /// never reaching here, the hook's own `env` map riding past it
    /// (the gate sits between the files and the map).
    fn env_whitelist(&self) -> Option<&crate::config::EnvFilters>;
    /// The hook's own cut (135) — the literal prefixes, ITS OWN
    /// LIST; the build cuts at its end right behind the gate, the
    /// deltas so far AND the hook's own `env` map's names standing
    /// (the cut sits between the files and the map — the hook's own
    /// map riding past its own cut, the bequest never cut).
    fn strip_env_prefixes(&self) -> &[String];
}

impl HookFields for HookScript {
    fn cmd(&self) -> &str {
        &self.cmd
    }
    fn args(&self) -> &[String] {
        &self.args
    }
    fn cwd(&self) -> Option<&Path> {
        self.cwd.as_deref()
    }
    fn env_files(&self) -> &[crate::config::EnvFile] {
        &self.env_files
    }
    fn env(&self) -> &EnvMap {
        &self.env
    }
    fn timeout(&self) -> Option<Duration> {
        self.timeout
    }
    fn secrets(&self) -> &[crate::entity::SecretRef] {
        &self.secrets
    }
    fn env_whitelist(&self) -> Option<&crate::config::EnvFilters> {
        self.env_whitelist.as_ref()
    }
    fn strip_env_prefixes(&self) -> &[String] {
        &self.strip_env_prefixes
    }
}

impl HookFields for LifecycleHook {
    fn cmd(&self) -> &str {
        &self.cmd
    }
    fn args(&self) -> &[String] {
        &self.args
    }
    fn cwd(&self) -> Option<&Path> {
        self.cwd.as_deref()
    }
    fn env_files(&self) -> &[crate::config::EnvFile] {
        &self.env_files
    }
    fn env(&self) -> &EnvMap {
        &self.env
    }
    fn timeout(&self) -> Option<Duration> {
        self.timeout
    }
    fn secrets(&self) -> &[crate::entity::SecretRef] {
        &self.secrets
    }
    fn env_whitelist(&self) -> Option<&crate::config::EnvFilters> {
        self.env_whitelist.as_ref()
    }
    fn strip_env_prefixes(&self) -> &[String] {
        &self.strip_env_prefixes
    }
}

/// Build one hook's exec vocabulary — the mini-instruction through the
/// SAME env-resolving law as any other. THE WALK (120's hook layer +
/// 121): the agg starts at the full spawn-time base (daemon ⊕ the
/// plan's four expanded env maps — the same agg the main command's
/// launcher fields expanded against, its `PWD` already the process's
/// EFFECTIVE directory and its `DAEMON_PWD` the daemon's), the deltas
/// so far join (hook N sees hook N−1's deltas), THE CONTEXT VARS join
/// (a hook's `cwd: $NECROPROC_PROCESS/…` keeps resolving), and the
/// hook's declared `cwd` resolves FIRST — expanding against the base
/// ⊕ the deltas ⊕ the context vars, never against the hook's own
/// layers (a `cwd: $ONLY_IN_OWN_FILE` refuses, the variable named —
/// the cutoff), a RELATIVE result anchoring at the `PWD` the hook
/// INHERITS (the base's — the process's effective directory — never
/// the config dir), and the resolution rewriting `PWD` when declared,
/// so the hook's own file
/// values and fields read the HOOK's directory (an undeclared `cwd`
/// rewrites nothing: the base's `PWD` — the process's effective —
/// stands, and the hook's RELATIVE `cwd` anchors against it, 121's
/// Strike 10). THEN the hook's own file (path first — a file cannot
/// feed its own path) and map (values sequential) load BY THE MAIN
/// COMMAND'S OWN LAW — each entry anchored against the `PWD` the
/// chain holds at its position (the hook's resolved cwd, else the
/// base's); the context vars join AGAIN after the map (nothing a hook
/// layer writes renames the process); the launcher fields expand last
/// against the fully-loaded agg. The hook RUNS in its effective cwd —
/// the resolved declared one, else `default_cwd` (the process's, the
/// base's `PWD`) — and the delivered env's `PWD` names it ALWAYS
/// (121's last-word law, every walk's). The context vars ride the
/// delivered env topmost — the daemon's facts outrank every layer.
pub(super) fn build_hook<H: HookFields>(
    facts: &HookFacts,
    hook: &H,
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
    // The daemon's facts join BEFORE the cwd step (Delta 4) — a hook
    // field, its `cwd` included, may reference them like any
    // daemon-env var.
    agg.insert(String::from("NECROPROC_PROCESS"), name.to_string());
    agg.insert(String::from("NECROPROC_ATTEMPT"), attempt.to_string());
    if let Some(reason) = death_reason {
        agg.insert(String::from("NECROPROC_DEATH_REASON"), reason.to_string());
    }

    // THE CWD STEP — the hook layer's first step: the declared `cwd`
    // expands against the base ⊕ the deltas ⊕ the context vars and,
    // when declared, rewrites `PWD` (the hook's own `$PWD` is its own
    // directory, in its files as in its fields). A RELATIVE result
    // anchors at the `PWD` the hook INHERITS — the base's (the
    // process's effective directory, 121's Strike 10), never the
    // config dir; undeclared: no rewrite — the base's `PWD` stands,
    // and the next stroke's relative path anchors there too.
    let inherited_pwd = agg
        .get("PWD")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| config_dir.to_path_buf());
    let resolved = hook
        .cwd()
        .map(|raw| {
            let expanded = expand_field("cwd", &raw.to_string_lossy(), &agg)?;
            Ok(crate::config::anchor_path(
                Path::new(&expanded),
                &inherited_pwd,
                &crate::util::paths::home_dir(),
            ))
        })
        .transpose()?;
    if let Some(dir) = resolved.as_deref() {
        agg.insert(String::from("PWD"), dir.to_string_lossy().into_owned());
    }

    // The hook's own layers load against the `PWD` the chain holds at
    // their position — the resolved cwd, else the base's (rule 7's
    // inherited stand, 121).
    let hook_file = load_env_layer(hook.env_files(), &mut agg, &|raw, env| {
        anchor_env_file("env file", raw, env, config_dir)
    })?;
    let hook_env = expand_env_map(hook.env(), &mut agg)?;

    // The context vars join AGAIN after the map — nothing a hook layer
    // writes renames the process or rewrites the death.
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
    // THE EFFECTIVE CWD (121, rule 4): the resolved declared one,
    // else the base's `PWD` — the process's effective directory. The
    // walks hand `default_cwd` in always-Some, so the hook's
    // `current_dir` is ALWAYS set — the daemon's directory never
    // reaches a hook by absence — and the delivered `PWD` names it
    // (the last-word law, every walk's). A hook's BEQUEST is not a
    // layer: the main command's `PWD` is its own effective cwd,
    // whatever this hook exported.
    let cwd = resolved.or_else(|| default_cwd.map(Path::to_path_buf));
    if let Some(dir) = cwd.as_deref() {
        env.insert(String::from("PWD"), dir.to_string_lossy().into_owned());
    }

    // THE DELIVERY GATE (134), THE HOOK'S OWN: the assembled map —
    // the base, the deltas so far, the hook's own layers, the
    // context vars, the `PWD` last word — against THIS hook's
    // compiled set alone (the process's never reaches a hook;
    // absent is everything, exactly yesterday's map). THE GATE SITS
    // BETWEEN THE FILES AND THE MAP (ruled): the hook's OWN `env`
    // map's names ride past its list — the process's maps (riding
    // the base) stay under the list, as do the deltas so far, the
    // context vars and `PWD`. A hook under a list still loses
    // `NECROPROC_*` unless it names them — its `args` still expanded
    // against the whole agg above (the gate is a delivery fact,
    // never an expansion one). The retain lands BEFORE `BuiltHook`,
    // so the hook is diffed against the env it was SENT: only names
    // this list allowed — or its map declared — can be bequeathed.
    if let Some(filters) = hook.env_whitelist() {
        let declared: Vec<&String> = hook.env().iter().map(|(key, _)| key).collect();
        env.retain(|name, _| filters.admits(name) || declared.contains(&name));
    }

    // THE CUT (135), THE HOOK'S OWN: right behind the gate — the
    // STANDING set is the deltas so far AND the hook's OWN `env`
    // map's names (THE CUT SITS BETWEEN THE FILES AND THE MAP,
    // ruled — the hook's own map riding past its own cut while the
    // process's maps, riding the base, stay under it), and the cut
    // never lands on a standing name. Every other name sheds the
    // longest listed prefix from THIS hook's own list, once; the
    // gate read the ORIGINAL name. The cut lands BEFORE `BuiltHook`,
    // so the bequest diff reads the env SENT under the cut names —
    // a hook echoing its own cut env bequeaths nothing, while what
    // a hook bequeaths is never cut (the walk's deltas stand). The
    // hook's secrets land after (never cut).
    let mut standing: Vec<String> = deltas.keys().cloned().collect();
    standing.extend(hook.env().iter().map(|(key, _)| key.clone()));
    crate::config::strip_delivered_env(&mut env, &standing, hook.strip_env_prefixes(), &[]);

    Ok(BuiltHook {
        cmd: expand_field("cmd", hook.cmd(), &agg)?,
        args: hook
            .args()
            .iter()
            .enumerate()
            .map(|(index, arg)| expand_field(field_of_args(index), arg, &agg))
            .collect::<Result<Vec<_>, _>>()?,
        cwd,
        env,
        // The hook's own references, AS WRITTEN — the run reads each
        // at the spawn, the value never passing through here.
        secrets: hook.secrets().to_vec(),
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
