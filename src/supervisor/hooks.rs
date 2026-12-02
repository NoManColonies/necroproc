//! The hook runner (Phase 10.1): the `pre_spawn` liturgy — the
//! preset's own little scripts, exec'd before the command on the
//! process's screen, between the daemon's stamped separators. A preset
//! swap swaps the liturgy. The
//! execution shape is the managed command's CARE with plain pipes: no
//! PTY (the pty/session/pump machinery mirrors children's screens;
//! hooks have none until this runner feeds their captured output to
//! the separators), stdin dead (the no-input guarantee extends to
//! hooks), stdout + stderr piped.
//!
//! Every hook runs in its OWN process group (`setsid`, the house
//! discipline — pgid == pid): `.output()`-style waits block on EOF, so
//! a hook that daemonizes a pipe-holding grandchild would hang the
//! wait — the group makes the `Dying` abort a real group-kill that
//! takes the grandchild too, and the same group-kill is what a
//! `timeout` uses. `timeout` and `Dying` race harmlessly — whichever
//! lands first group-kills.
//!
//! THE ENV CONTRACT (the amendment): a hook with `stdout_as_env_bequest`
//! declares its stdout is the env bequest — consumed as protocol (env
//! lines: plain `KEY=VALUE` or `export KEY=VALUE` forms), diffed
//! against the env the hook was actually SENT, and only the DELTAS
//! bequeathed. Deltas accumulate across the walk (hook N sees hook
//! N−1's deltas in its env); the main command then runs on the FULL
//! Phase 9 env ⊕ the accumulated deltas — the deltas OVERLAY the
//! expanded, agg'ed env maps, never displacing them (the config's env
//! layers always stand beneath the hooks' contributions; empty deltas
//! leave the base rule untouched — base ⊕ {} is the base rule). Junk
//! lines warn and are skipped, the lines that parse apply. A hook
//! WITHOUT the flag is a plain script — BOTH channels echo between its
//! separators and nothing is parsed.
//!
//! The hook's own run goes through the SAME env expansion process as
//! any other instruction: the full Phase 9 agg (daemon ⊕ the plan's
//! four expanded env maps) ⊕ the deltas so far ⊕ hook `env_file` ⊕
//! hook `env` (file then map, map wins — the main command's own
//! convention), built by exactly the Phase 9 merge law
//! ([`super::spawn`]'s layer loaders); its launcher fields expand last
//! against that same agg.

use std::collections::BTreeMap;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitStatus;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use crate::entity::PreSpawnHook;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::entity::duration::humanize;
use crate::error::spawn::AbandonedSnafu;
use crate::error::spawn::PreSpawnSnafu;
use crate::error::spawn::SpawnError;
use crate::util::signal::signal_group;

use super::spawn::SpawnPlan;
use super::spawn::expand_and_anchor;
use super::spawn::expand_env_map;
use super::spawn::expand_field;
use super::spawn::field_of_args;
use super::spawn::load_env_layer;

/// How often the wait loop polls the child, the deadline, and the
/// state watch. Fine enough that a timeout lands within a poll of its
/// mark, coarse enough to cost nothing.
const POLL: Duration = Duration::from_millis(25);

/// The SIGTERM→SIGKILL grace inside a hook group-kill (a deadline or
/// the `Dying` abort): a hung hook gets a moment to die politely,
/// then the group goes. Far below any human-visible latency, far above
/// a `sleep`'s TERM handling.
const KILL_GRACE: Duration = Duration::from_secs(1);

/// One hook, fully resolved: the exec vocabulary — every field
/// expanded, every path anchored (or the process's resolved cwd
/// adopted), the execution env assembled layer by layer.
#[derive(Debug)]
pub(super) struct BuiltHook {
    cmd: String,
    args: Vec<String>,
    cwd: Option<PathBuf>,
    env: BTreeMap<String, String>,
}

/// How one hook's run ended. `Exited` is the hook's own ending; the
/// other two are the daemon's group-kills.
#[derive(Debug)]
enum HookEnding {
    /// The script ran to completion (any exit code).
    Exited(ExitStatus),
    /// Its `timeout` landed: the group was killed.
    TimedOut(Duration),
    /// The state left `Rising` underneath the walk — the killer owns
    /// the ending; the group was killed so the walk can stop.
    Abandoned,
}

/// One executed hook: its ending plus both captured channels.
struct HookRun {
    ending: HookEnding,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// Build one hook's exec vocabulary — the mini-instruction through the
/// SAME expansion process as any other. The agg starts at the full
/// Phase 9 base (daemon ⊕ the plan's four expanded env maps — the same
/// agg the main command's launcher fields expanded against), the
/// deltas so far join (hook N sees hook N−1's deltas), then the
/// hook's own file (path first — a file cannot feed its own path) and
/// map (values sequential) load BY THE MAIN COMMAND'S OWN LAW; the
/// launcher fields expand last against the fully-loaded agg. The
/// context vars join topmost — the daemon's facts outrank every
/// layer.
fn build_hook(
    name: &ProcessName,
    attempt: u32,
    hook: &PreSpawnHook,
    process_base: &BTreeMap<String, String>,
    deltas: &BTreeMap<String, String>,
    config_dir: &Path,
    default_cwd: Option<&Path>,
) -> Result<BuiltHook, SpawnError> {
    let mut agg = process_base.clone();
    for (key, value) in deltas {
        agg.insert(key.clone(), value.clone());
    }
    let hook_file = load_env_layer(hook.env_file.as_deref(), &mut agg, &|field, raw, env| {
        expand_and_anchor(field, raw, env, config_dir)
    })?;
    let hook_env = expand_env_map(&hook.env, &mut agg)?;

    let mut env = process_base.clone();
    env.extend(deltas.iter().map(|(k, v)| (k.clone(), v.clone())));
    env.extend(hook_file);
    env.extend(hook_env);
    env.insert(String::from("NECROPROC_PROCESS"), name.to_string());
    env.insert(String::from("NECROPROC_ATTEMPT"), attempt.to_string());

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
fn parse_bequest(stdout: &str) -> (Vec<(String, String)>, Vec<String>) {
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
fn bequest_deltas(
    pairs: Vec<(String, String)>,
    sent: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    pairs
        .into_iter()
        .filter(|(key, value)| sent.get(key) != Some(value))
        .collect()
}

/// THE PRE-SPAWN WALK: every hook in order, its deltas accumulating.
/// Any hook failure (non-zero exit, the script refusing to spawn, its
/// timeout) crashes the WHOLE raise — `Err(PreSpawn)`, the raise lands
/// as `Crashed(PreSpawnFailed)` and revives re-walk the liturgy. The
/// `Dying` abort (the state leaving `Rising` mid-walk) returns
/// `Err(Abandoned)` — the killer owns the ending, nothing here speaks
/// a crash over it. No hooks → an empty delta set, zero work: the
/// caller keeps yesterday's env rule byte-for-byte.
pub(super) fn run_pre_spawn(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    plan: &SpawnPlan,
    attempt: u32,
    daemon_env: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, SpawnError> {
    let hooks = &instruction.pre_spawn;
    if hooks.is_empty() {
        return Ok(BTreeMap::new());
    }

    // The hook base: THE FULL PHASE 9 AGG — daemon ⊕ the plan's four
    // expanded env maps (process file, process map, preset file,
    // preset map, in merge order). A hook is any other instruction:
    // its fields expand against the same agg the main command's
    // launcher fields expanded against, and the bequest deltas will
    // overlay this same map for the delivered env.
    let mut base = daemon_env.clone();
    for (key, value) in &plan.process_file {
        base.insert(key.clone(), value.clone());
    }
    for (key, value) in &plan.process_env {
        base.insert(key.clone(), value.clone());
    }
    for (key, value) in &plan.preset_file {
        base.insert(key.clone(), value.clone());
    }
    for (key, value) in &plan.preset_env {
        base.insert(key.clone(), value.clone());
    }

    let mut deltas: BTreeMap<String, String> = BTreeMap::new();
    for (index, hook) in hooks.iter().enumerate() {
        let number = index + 1;
        let built = match build_hook(
            name,
            attempt,
            hook,
            &base,
            &deltas,
            &instruction.config_dir,
            plan.cwd.as_deref(),
        ) {
            Ok(built) => built,
            Err(err) => {
                meta.write_banner(&format!("pre-spawn #{number} failed ({err})"));
                return Err(PreSpawnSnafu {
                    index: number,
                    cmd: hook.cmd.clone(),
                    detail: err.to_string(),
                }
                .build());
            }
        };

        // The start separator — the daemon signs the edges, the hook
        // speaks between them.
        meta.write_banner(&format!("pre-spawn #{number}: {}", argv_line(&built)));

        let run = run_one_hook(meta, &built, hook.timeout);
        match run.ending {
            HookEnding::Abandoned => {
                meta.write_banner(&format!("pre-spawn #{number} aborted"));
                return Err(AbandonedSnafu {
                    detail: format!("pre-spawn hook #{number} was aborted mid-run"),
                }
                .build());
            }
            HookEnding::TimedOut(window) => {
                let detail = format!("timeout after {}", humanize(window));
                meta.write_banner(&format!("pre-spawn #{number} failed ({detail})"));
                return Err(PreSpawnSnafu {
                    index: number,
                    cmd: hook.cmd.clone(),
                    detail,
                }
                .build());
            }
            HookEnding::Exited(status) if status.success() => {
                // The flag changes nothing about EXECUTION — only what
                // happens to the captured stdout after.
                let tail = if hook.stdout_as_env_bequest {
                    // stdout is the env bequest: consumed as protocol,
                    // never echoed; stderr stays the debugging channel.
                    let text = String::from_utf8_lossy(&run.stdout);
                    let (pairs, junk) = parse_bequest(&text);
                    for line in &junk {
                        tracing::warn!(
                            %name,
                            hook = number,
                            "pre-spawn hook stdout line is not KEY=VALUE — skipped: {line}"
                        );
                    }
                    let fresh = bequest_deltas(pairs, &built.env);
                    for (key, value) in &fresh {
                        deltas.insert(key.clone(), value.clone());
                    }
                    let count = fresh.len();
                    format!(", +{count} env deltas")
                } else {
                    // A plain script: BOTH channels echo between its
                    // separators; nothing is parsed.
                    meta.write_output(&run.stdout);
                    meta.write_output(&run.stderr);
                    String::new()
                };
                let code = status
                    .code()
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| String::from("signal"));
                meta.write_banner(&format!("pre-spawn #{number} ok (exit {code}{tail})"));
            }
            HookEnding::Exited(status) => {
                let detail = match status.code() {
                    Some(code) => format!("exit {code}"),
                    None => String::from("killed by signal"),
                };
                // A failed hook's channels echo either way — failures
                // are self-debugging.
                meta.write_output(&run.stdout);
                meta.write_output(&run.stderr);
                meta.write_banner(&format!("pre-spawn #{number} failed ({detail})"));
                return Err(PreSpawnSnafu {
                    index: number,
                    cmd: hook.cmd.clone(),
                    detail,
                }
                .build());
            }
        }
    }
    Ok(deltas)
}

/// The start separator's command words: the EXPANDED argv — the screen
/// speaks what is about to exec.
fn argv_line(built: &BuiltHook) -> String {
    if built.args.is_empty() {
        built.cmd.clone()
    } else {
        format!("{} {}", built.cmd, built.args.join(" "))
    }
}

/// Execute one hook: own process group (setsid — pgid == pid, the
/// house discipline), stdin dead, both channels piped; the wait loop
/// polls the child's exit, the `timeout` deadline, and the state
/// watch (`Rising` or the walk is being torn down). The captured
/// channels drain on their own threads — a chatty hook must never
/// fill a pipe and deadlock the wait. After a group-kill the group is
/// gone, so EOF lands and the joins are bounded.
fn run_one_hook(
    meta: &Arc<ProcessMetadata>,
    built: &BuiltHook,
    timeout: Option<Duration>,
) -> HookRun {
    let mut command = Command::new(&built.cmd);
    command.args(&built.args);
    command.env_clear();
    for (key, value) in &built.env {
        command.env(key, value);
    }
    if let Some(dir) = &built.cwd {
        command.current_dir(dir);
    }
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());
    // SAFETY: `pre_exec` runs the closure in the forked child before
    // exec; `setsid` fails only if the child already leads a session
    // (impossible for a fresh fork) — and then the exec must refuse,
    // not run ungrouped. The crate's `unsafe_code` gate wants every
    // unsafe op visibly fenced: the call here, the syscall inside.
    #[allow(unsafe_code)]
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            // The script itself failed to spawn (cmd not found, the
            // cwd vanished): the hook's failure, the raise's crash.
            return HookRun {
                ending: HookEnding::Exited(spawn_failure_status(&err)),
                stdout: Vec::new(),
                stderr: err.to_string().into_bytes(),
            };
        }
    };
    let pgid = child.id();

    // The drains: one thread per channel, each into its own buffer,
    // each flagging done. Reading starts immediately — no pipe can
    // fill while the wait loop polls.
    struct Drain {
        buffer: Arc<std::sync::Mutex<Vec<u8>>>,
        done: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }
    fn drain_channel(reader: impl std::io::Read + Send + 'static) -> Drain {
        let buffer = Arc::new(std::sync::Mutex::new(Vec::new()));
        let done = Arc::new(AtomicBool::new(false));
        let (buf, flag) = (Arc::clone(&buffer), Arc::clone(&done));
        let handle = std::thread::spawn(move || {
            let mut reader = reader;
            let mut slot = buf
                .lock()
                .expect("the drain buffer is never poisoned mid-write");
            // The guard derefs to the Vec — the Write target.
            let _ = std::io::copy(&mut reader, &mut *slot);
            drop(slot);
            flag.store(true, Ordering::Release);
        });
        Drain {
            buffer,
            done,
            handle: Some(handle),
        }
    }

    let stdout_reader = child.stdout.take().expect("stdout was piped");
    let stderr_reader = child.stderr.take().expect("stderr was piped");
    let out = drain_channel(stdout_reader);
    let err = drain_channel(stderr_reader);
    let drained = |d: &Drain| d.done.load(Ordering::Acquire);
    fn join_drain(mut drain: Drain) -> Vec<u8> {
        if let Some(handle) = drain.handle.take() {
            let _ = handle.join();
        }
        Arc::try_unwrap(drain.buffer)
            .expect("the drain thread is joined — the buffer has no other holders")
            .into_inner()
            .expect("the drain buffer is never poisoned mid-write (lock holds are scopes)")
    }

    let deadline = timeout.map(|window| Instant::now() + window);
    let mut status: Option<ExitStatus> = None;
    let ending = loop {
        if status.is_none() {
            status = child.try_wait().ok().flatten();
        }
        if let Some(status) = status
            && drained(&out)
            && drained(&err)
        {
            break HookEnding::Exited(status);
        }
        // The `Dying` abort: the state left `Rising` — a kill landed
        // while the walk ran. Group-kill (the grandchild dies too) and
        // end the walk; the killer owns the ending.
        if !matches!(*meta.state.borrow(), State::Rising) {
            kill_group(&mut child, pgid);
            break HookEnding::Abandoned;
        }
        // The deadline: the hung hook is reaped as the hook's FAILURE.
        if let Some(at) = deadline
            && Instant::now() >= at
            && status.is_none()
        {
            kill_group(&mut child, pgid);
            let window = timeout.expect("a deadline implies a timeout");
            break HookEnding::TimedOut(window);
        }
        std::thread::sleep(POLL);
    };

    // Post-ending: both endings above killed the group (or the hook
    // exited cleanly) — EOF has landed or lands now; the joins bound.
    let stdout = join_drain(out);
    let stderr = join_drain(err);
    // Reap when the loop never observed the exit (a group-kill end):
    // the child is gone by now, so the wait returns immediately.
    if status.is_none() {
        let _ = child.wait();
    }
    HookRun {
        ending,
        stdout,
        stderr,
    }
}

/// The group-kill ladder, hook-sized: SIGTERM to the group, a short
/// bounded grace, SIGKILL to the group — then the caller's `wait`
/// reaps. The group takes the hook's daemonized descendants with it.
fn kill_group(child: &mut std::process::Child, pgid: u32) {
    signal_group(pgid, libc::SIGTERM);
    let give_up = Instant::now() + KILL_GRACE;
    while Instant::now() < give_up {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        std::thread::sleep(POLL);
    }
    signal_group(pgid, libc::SIGKILL);
}

/// A spawn failure surfaces as the hook's ending with an exit-shaped
/// wrapper — the walk only asks "did the hook succeed?", and a script
/// that could not start did not. The real error's words ride the
/// stderr channel (echoed between the separators).
fn spawn_failure_status(err: &std::io::Error) -> ExitStatus {
    use std::os::unix::process::ExitStatusExt;
    // 127 is the shell's conventional "command not found" — the
    // closest honest exit-shaped encoding of a spawn that never was.
    let _ = err;
    ExitStatus::from_raw(127 << 8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    use crate::entity::PresetName;
    use crate::entity::ProcessInstruction;

    /// A bare metadata for the walk's banner voice + state watch:
    /// `Idle` by birth — the walk polls for `Rising`, so tests SET the
    /// state they need before running.
    fn bare_meta() -> Arc<ProcessMetadata> {
        let instruction = instruction();
        let mut presets = HashMap::new();
        presets.insert(PresetName::new("default"), instruction);
        Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).expect("24 rows"),
            std::num::NonZeroU16::new(80).expect("80 cols"),
            1000,
        ))
    }

    /// A minimal instruction carrying the hooks under test. The plan
    /// facts (`cmd`/`cwd`) are never exec'd by the runner — only the
    /// hooks are — so dummies suffice.
    fn instruction() -> ProcessInstruction {
        ProcessInstruction {
            process: ProcessName::new("hooked"),
            preset: PresetName::new("default"),
            cmd: String::from("/usr/bin/true"),
            args: Vec::new(),
            cwd: None,
            config_dir: std::env::temp_dir(),
            env: crate::entity::EnvLayers {
                process_env_file: None,
                process_env: crate::config::EnvMap::default(),
                preset_env_file: None,
                preset_env: crate::config::EnvMap::default(),
            },
            depends_on: Vec::new(),
            stop_timeout: Duration::from_secs(5),
            snapshot_file: None,
            pre_spawn: Vec::new(),
            check: None,
        }
    }

    fn make_hook(cmd: &str, args: &[&str]) -> PreSpawnHook {
        PreSpawnHook {
            cmd: cmd.to_string(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            ..PreSpawnHook::default()
        }
    }

    /// A spawn plan carrying only what the walk reads: the process
    /// base layers and the resolved cwd.
    fn plan_with(process_env: &[(&str, &str)], cwd: Option<&str>) -> SpawnPlan {
        SpawnPlan {
            cmd: String::from("/usr/bin/true"),
            args: Vec::new(),
            cwd: cwd.map(PathBuf::from),
            process_file: BTreeMap::new(),
            process_env: process_env
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            preset_file: BTreeMap::new(),
            preset_env: BTreeMap::new(),
        }
    }

    fn daemon(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn the_bequest_parser_speaks_both_env_line_forms() {
        let stdout = "PLAIN=1\nexport EXPORTED=2\nexport QUOTED=\"a b\"\n\
                      SINGLE='lit # eral'\nLAST=with space # a comment\n\n";
        let (pairs, junk) = parse_bequest(stdout);
        assert_eq!(
            pairs,
            vec![
                ("PLAIN".to_string(), "1".to_string()),
                ("EXPORTED".to_string(), "2".to_string()),
                ("QUOTED".to_string(), "a b".to_string()),
                ("SINGLE".to_string(), "lit # eral".to_string()),
                ("LAST".to_string(), "with space".to_string()),
            ],
            "both forms parse; the value grammar is the env files'"
        );
        assert!(junk.is_empty(), "nothing here is junk: {junk:?}");
    }

    #[test]
    fn junk_lines_come_back_named_and_nothing_else_is_lost() {
        let (pairs, junk) = parse_bequest("GOOD=1\nthis is junk\n===\nALSO=2\n");
        assert_eq!(
            pairs,
            vec![
                ("GOOD".to_string(), "1".to_string()),
                ("ALSO".to_string(), "2".to_string()),
            ],
            "the lines that parse apply"
        );
        assert_eq!(
            junk,
            vec!["this is junk".to_string(), "===".to_string()],
            "junk is named for the warn-and-skip, never a refusal"
        );
    }

    #[test]
    fn the_bequest_diffs_against_what_was_actually_sent() {
        let mut sent = BTreeMap::new();
        sent.insert("KNOWN".to_string(), "1".to_string());
        sent.insert("STALE".to_string(), "old".to_string());
        let pairs = vec![
            ("KNOWN".to_string(), "1".to_string()),   // same — no delta
            ("STALE".to_string(), "new".to_string()), // changed — delta
            ("NEW".to_string(), "x".to_string()),     // new — delta
        ];
        let deltas = bequest_deltas(pairs, &sent);
        assert_eq!(
            deltas,
            BTreeMap::from([
                ("STALE".to_string(), "new".to_string()),
                ("NEW".to_string(), "x".to_string()),
            ]),
            "only the deltas bequeath"
        );
    }

    #[test]
    fn the_hook_env_layers_under_the_base_rule_map_wins() {
        let dir = std::env::temp_dir().join(format!("necro10-hookenv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        std::fs::write(dir.join("hook.env"), "FROM_FILE=file\nSHARED=file\n")
            .expect("write the hook env file");
        let mut hook = make_hook("/bin/echo", &[]);
        hook.env_file = Some(dir.join("hook.env"));
        hook.env.set("FROM_MAP", "map");
        hook.env.set("SHARED", "map");

        let mut base = daemon(&[("NECRO10_DAEMON", "d"), ("SHARED", "process")]);
        base.insert("FROM_PROC_FILE".to_string(), "proc-file".to_string());
        let mut deltas = BTreeMap::new();
        deltas.insert("BEQUEATHED".to_string(), "yes".to_string());

        let built = build_hook(
            &ProcessName::new("hooked"),
            3,
            &hook,
            &base,
            &deltas,
            &dir,
            Some(Path::new("/proc/cwd")),
        )
        .expect("the hook builds");

        // The layer stack: daemon ⊕ process ⊕ deltas ⊕ hook file ⊕
        // hook map — MAP WINS over the file, the file over the process
        // base, the deltas ride through, and the context vars join
        // topmost.
        assert_eq!(
            built.env.get("NECRO10_DAEMON").map(String::as_str),
            Some("d")
        );
        assert_eq!(
            built.env.get("FROM_PROC_FILE").map(String::as_str),
            Some("proc-file")
        );
        assert_eq!(built.env.get("BEQUEATHED").map(String::as_str), Some("yes"));
        assert_eq!(built.env.get("FROM_FILE").map(String::as_str), Some("file"));
        assert_eq!(built.env.get("FROM_MAP").map(String::as_str), Some("map"));
        assert_eq!(
            built.env.get("SHARED").map(String::as_str),
            Some("map"),
            "the hook's own map wins over its own file"
        );
        assert_eq!(
            built.env.get("NECROPROC_PROCESS").map(String::as_str),
            Some("hooked")
        );
        assert_eq!(
            built.env.get("NECROPROC_ATTEMPT").map(String::as_str),
            Some("3")
        );
        // Absent hook cwd → the process's resolved cwd.
        assert_eq!(built.cwd.as_deref(), Some(Path::new("/proc/cwd")));

        // The hook's own cwd (expandable + anchored) wins when present.
        let mut hook = make_hook("/bin/echo", &[]);
        hook.cwd = Some(PathBuf::from("$NECRO10_DAEMON/relative"));
        let built = build_hook(
            &ProcessName::new("hooked"),
            1,
            &hook,
            &base,
            &deltas,
            &dir,
            Some(Path::new("/proc/cwd")),
        )
        .expect("the hook builds");
        assert_eq!(
            built.cwd.as_deref(),
            Some(Path::new(&dir).join("d/relative").as_path()),
            "the hook cwd expands against the hook's agg, then anchors"
        );

        std::fs::remove_dir_all(&dir).expect("clean the temp dir");
    }

    #[test]
    fn the_hook_expansion_base_is_the_full_phase_nine_agg() {
        // THE AMENDMENT: a hook is any other instruction — its fields
        // expand against the FULL layered agg (daemon ⊕ process ⊕
        // preset), exactly the map the main command's launcher fields
        // expanded against. A hook arg referencing a PRESET-env var
        // resolves; the delivered execution env carries all of it.
        let hook = make_hook("/bin/echo", &["$NECRO10_WHO-$NECRO10_PRESET"]);
        let mut plan = plan_with(&[("NECRO10_WHO", "process")], None);
        plan.preset_env
            .insert("NECRO10_PRESET".to_string(), "preset".to_string());
        plan.preset_file
            .insert("NECRO10_FROM_PRESET_FILE".to_string(), "filed".to_string());
        let base = daemon(&[]);
        let built = build_hook(
            &ProcessName::new("hooked"),
            1,
            &hook,
            &(base
                .iter()
                .chain(plan.process_env.iter())
                .chain(plan.preset_env.iter())
                .chain(plan.preset_file.iter())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()),
            &BTreeMap::new(),
            &std::env::temp_dir(),
            None,
        )
        .expect("the hook builds");
        assert_eq!(
            built.args,
            vec!["process-preset"],
            "the process AND preset layers feed the hook's fields — \
             one expansion process for every instruction"
        );
        assert_eq!(
            built
                .env
                .get("NECRO10_FROM_PRESET_FILE")
                .map(String::as_str),
            Some("filed"),
            "the preset file layer stands beneath the hook too"
        );
    }

    #[test]
    fn deltas_accumulate_across_the_walk_and_hook_n_sees_hook_n_minus_1() {
        let mut instruction = instruction();
        instruction.pre_spawn = vec![
            {
                let mut h = make_hook("/bin/sh", &["-c", "echo NECRO10_D1=one"]);
                h.stdout_as_env_bequest = true;
                h
            },
            // Hook 2 expands its arg against the agg WITH hook 1's
            // delta, then bequeaths a chain off it.
            {
                let mut h = make_hook(
                    "/bin/sh",
                    &[
                        "-c",
                        "echo NECRO10_D1=two; echo NECRO10_CHAIN=$NECRO10_D1/plus",
                    ],
                );
                h.stdout_as_env_bequest = true;
                h
            },
        ];
        let meta = bare_meta();
        meta.state.send_replace(State::Rising);
        let plan = plan_with(&[], None);
        let deltas = run_pre_spawn(
            &ProcessName::new("hooked"),
            &meta,
            &instruction,
            &plan,
            1,
            &daemon(&[]),
        )
        .expect("the walk completes");
        assert_eq!(
            deltas.get("NECRO10_D1").map(String::as_str),
            Some("two"),
            "later hooks overwrite earlier deltas on the same key"
        );
        assert_eq!(
            deltas.get("NECRO10_CHAIN").map(String::as_str),
            Some("one/plus"),
            "hook 2 ran on hook 1's bequeathed delta — its shell saw \
             NECRO10_D1=one, and so did its field expansion"
        );
    }

    #[test]
    fn a_hook_past_its_timeout_is_group_killed_and_the_walk_treats_it_as_failure() {
        let mut instruction = instruction();
        let mut sleeper = make_hook("/bin/sleep", &["30"]);
        sleeper.timeout = Some(Duration::from_millis(300));
        instruction.pre_spawn = vec![sleeper];
        let meta = bare_meta();
        meta.state.send_replace(State::Rising);
        let plan = plan_with(&[], None);
        let started = Instant::now();
        let err = run_pre_spawn(
            &ProcessName::new("hooked"),
            &meta,
            &instruction,
            &plan,
            1,
            &daemon(&[]),
        )
        .expect_err("the timed-out hook crashes the walk");
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(10),
            "the group-kill reaps promptly: {elapsed:?}"
        );
        match err {
            SpawnError::PreSpawn { detail, .. } => {
                assert!(
                    detail.contains("timeout after 300ms"),
                    "the timeout is named: {detail}"
                );
            }
            other => panic!("the timeout is a PreSpawn failure: {other:?}"),
        }
        // The screen named the timeout too.
        let screen = meta.screen.lock().screen().contents();
        assert!(
            screen.contains("pre-spawn #1 failed (timeout after 300ms)"),
            "the end separator names the timeout: {screen}"
        );
    }

    #[test]
    fn the_dying_abort_group_kills_and_yields_no_crash() {
        let mut instruction = instruction();
        // No timeout: the `Dying` abort is the manual escape hatch.
        instruction.pre_spawn = vec![make_hook("/bin/sleep", &["30"])];
        let meta = bare_meta();
        meta.state.send_replace(State::Rising);
        // The killer lands mid-walk: a thread flips the state off
        // `Rising` shortly in.
        let state = meta.state.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            state.send_replace(State::Banished);
        });
        let plan = plan_with(&[], None);
        let err = run_pre_spawn(
            &ProcessName::new("hooked"),
            &meta,
            &instruction,
            &plan,
            1,
            &daemon(&[]),
        )
        .expect_err("the abort ends the walk");
        match err {
            SpawnError::Abandoned { .. } => {}
            other => panic!("the abort is an Abandoned raise: {other:?}"),
        }
        let screen = meta.screen.lock().screen().contents();
        assert!(
            screen.contains("pre-spawn #1 aborted"),
            "the abort speaks its separator: {screen}"
        );
    }

    /// THE MANGLED-SEPARATOR BUG (user finding): the hook's pipes are
    /// plain pipes — no tty driver — so its stderr/stdout line feeds
    /// stay BARE, and a bare LF on a vt100 moves down KEEPING THE
    /// COLUMN. The echo must do the tty's ONLCR work itself: every
    /// line commits to column 0, and the daemon's next separator never
    /// starts mid-row (where it would wrap mid-word).
    #[test]
    fn the_echo_commits_its_lines_so_separators_start_at_column_zero() {
        let meta = bare_meta();
        // Exactly the repro's shape: sh's stderr line + bare LF, then
        // the daemon's failure separator.
        meta.write_output(b"sh: export ...: command not found\n");
        meta.write_banner("pre-spawn #1 failed (exit 127)");
        let screen = meta.screen.lock().screen().contents();
        let banner_row = screen
            .lines()
            .find(|line| line.contains("pre-spawn #1 failed"))
            .expect("the separator row");
        assert!(
            banner_row.starts_with("───"),
            "the separator starts at column 0, never riding the echo's row: {banner_row:?}"
        );
        // The echoed line itself is flush-left too.
        let echo_row = screen
            .lines()
            .find(|line| line.contains("command not found"))
            .expect("the echo row");
        assert!(
            echo_row.starts_with("sh:"),
            "the echo's line commits to column 0: {echo_row:?}"
        );
    }

    #[test]
    fn a_failing_hook_crashes_the_walk_with_the_exit_named() {
        let mut instruction = instruction();
        instruction.pre_spawn = vec![make_hook(
            "/bin/sh",
            &["-c", "echo on stdout; echo on stderr >&2; exit 7"],
        )];
        let meta = bare_meta();
        meta.state.send_replace(State::Rising);
        let plan = plan_with(&[], None);
        let err = run_pre_spawn(
            &ProcessName::new("hooked"),
            &meta,
            &instruction,
            &plan,
            1,
            &daemon(&[]),
        )
        .expect_err("exit 7 crashes the walk");
        match err {
            SpawnError::PreSpawn { detail, .. } => {
                assert_eq!(detail, "exit 7", "the exit code is named: {detail}");
            }
            other => panic!("a non-zero exit is a PreSpawn failure: {other:?}"),
        }
        let screen = meta.screen.lock().screen().contents();
        assert!(
            screen.contains("pre-spawn #1 failed (exit 7)"),
            "the failure separator names the exit: {screen}"
        );
        assert!(
            screen.contains("on stdout") && screen.contains("on stderr"),
            "a failed hook's channels echo either way: {screen}"
        );
    }

    #[test]
    fn no_hooks_is_zero_work_and_no_separators() {
        let instruction = instruction();
        let meta = bare_meta();
        meta.state.send_replace(State::Rising);
        let plan = plan_with(&[], None);
        let deltas = run_pre_spawn(
            &ProcessName::new("hooked"),
            &meta,
            &instruction,
            &plan,
            1,
            &daemon(&[]),
        )
        .expect("zero hooks, zero walk");
        assert!(deltas.is_empty());
        assert!(
            !meta.screen.lock().screen().contents().contains("pre-spawn"),
            "no separators without hooks"
        );
    }
}
