//! The hooks' execution mechanics: the ok-arm bookkeeping both walks
//! share, the postmortem walk's env prep, and one hook's run — its
//! own process group (`setsid`), the poll loop (the child's exit, the
//! `timeout` deadline, the state watch), the channel drains, and the
//! group-kill ladder.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitStatus;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use super::BuiltHook;
use super::HookEnding;
use super::HookFacts;
use super::HookRun;
use super::Watch;
use super::build::bequest_deltas;
use super::build::parse_bequest;

use crate::entity::HookScript;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::State;
use crate::entity::StdoutPipe;
use crate::error::spawn::SpawnError;
use crate::util::signal::signal_group;

use crate::supervisor::spawn::expand_and_anchor;
use crate::supervisor::spawn::expand_env_map;
use crate::supervisor::spawn::load_env_layer;

/// How often the wait loop polls the child, the deadline, and the
/// state watch. Fine enough that a timeout lands within a poll of its
/// mark, coarse enough to cost nothing.
const POLL: Duration = Duration::from_millis(25);

/// The SIGTERM→SIGKILL grace inside a hook group-kill (a deadline or
/// the `Dying` abort): a hung hook gets a moment to die politely,
/// then the group goes. Far below any human-visible latency, far above
/// a `sleep`'s TERM handling.
const KILL_GRACE: Duration = Duration::from_secs(1);

/// A SURVIVING hook's bookkeeping — the one ok-arm both walks share
/// (the voice changes only what happens to the captured stdout): an
/// `env_bequest` voice consumes stdout as protocol (parsed, diffed
/// against what was sent, the deltas accumulated into the walk); a
/// `stdin` voice CONSUMES stdout (the next process eats it) while
/// stderr still echoes — the debugging channel; a `screen` voice
/// echoes BOTH channels; the ok separator speaks the walk's voice,
/// the hook's number, the exit, and the voice's tail.
pub(super) fn settle_ok_hook(
    facts: &HookFacts,
    meta: &Arc<ProcessMetadata>,
    label: &str,
    hook: &HookScript,
    run: &HookRun,
    built: &BuiltHook,
    deltas: &mut BTreeMap<String, String>,
) {
    // The ok arm only: the caller matched a successful exit.
    let HookEnding::Exited(status) = run.ending else {
        unreachable!("settle_ok_hook runs only on a successful exit");
    };
    let name = facts.name;
    let tail = match hook.stdout_piped_to {
        StdoutPipe::EnvBequest => {
            let text = String::from_utf8_lossy(&run.stdout);
            let (pairs, junk) = parse_bequest(&text);
            for line in &junk {
                tracing::warn!(
                    %name,
                    hook = label,
                    "{label} stdout line is not KEY=VALUE — skipped: {line}"
                );
            }
            let fresh = bequest_deltas(pairs, &built.env);
            for (key, value) in &fresh {
                deltas.insert(key.clone(), value.clone());
            }
            let count = fresh.len();
            format!(", +{count} env deltas")
        }
        StdoutPipe::Stdin => {
            // The stdout is the next process's stdin — consumed, never
            // echoed; stderr keeps its debugging echo.
            meta.write_output(&run.stderr);
            String::from(", piped to stdin")
        }
        StdoutPipe::Screen => {
            meta.write_output(&run.stdout);
            meta.write_output(&run.stderr);
            String::new()
        }
    };
    let code = status
        .code()
        .map(|code| code.to_string())
        .unwrap_or_else(|| String::from("signal"));
    meta.write_banner(&format!("{label} ok (exit {code}{tail})"));
}

/// The postmortem walk's env prep: daemon ⊕ the dead attempt's four
/// layers — the SAME merge law as any raise (file path, file contents,
/// map; process before preset), re-loaded fresh from the selection's
/// raw layers — plus the process's resolved cwd for hook cwd defaults.
/// A failure here (an unreadable env_file, a bad cwd) is the walk's
/// own ending: there is nothing left to continue into.
pub(super) fn postmortem_prep(
    instruction: &ProcessInstruction,
    daemon_env: BTreeMap<String, String>,
) -> Result<(BTreeMap<String, String>, Option<PathBuf>), SpawnError> {
    let mut agg = daemon_env;
    let anchor = |field: &'static str,
                  raw: &str,
                  env: &BTreeMap<String, String>|
     -> Result<PathBuf, SpawnError> {
        expand_and_anchor(field, raw, env, &instruction.config_dir)
    };
    load_env_layer(
        instruction.env.process_env_file.as_deref(),
        &mut agg,
        &anchor,
    )?;
    expand_env_map(&instruction.env.process_env, &mut agg)?;
    load_env_layer(
        instruction.env.preset_env_file.as_deref(),
        &mut agg,
        &anchor,
    )?;
    expand_env_map(&instruction.env.preset_env, &mut agg)?;
    let cwd = instruction
        .cwd
        .as_deref()
        .map(|raw| expand_and_anchor("cwd", &raw.to_string_lossy(), &agg, &instruction.config_dir))
        .transpose()?;
    Ok((agg, cwd))
}

/// Execute one hook: own process group (setsid — pgid == pid, the
/// house discipline), stdin dead UNLESS a feed arrives (the previous
/// hook piped — then stdin is a pipe, filled by its own thread), both
/// channels piped; the wait loop polls the child's exit, the
/// `timeout` deadline, and the state watch (`Rising` or the walk is
/// being torn down). The captured channels drain on their own threads
/// — a chatty hook must never fill a pipe and deadlock the wait. The
/// feed is a third detached thread for the same reason: the drains
/// never block on the feed, and a hook that exits without reading it
/// kills the pipe (EPIPE) with itself — the feed thread eats the
/// error and dies quietly. After a group-kill the group is gone, so
/// EOF lands and the joins are bounded.
pub(super) fn run_one_hook(
    meta: &Arc<ProcessMetadata>,
    built: &BuiltHook,
    timeout: Option<Duration>,
    watch: Watch,
    feed: Option<Vec<u8>>,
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
    // THE CHAIN: the previous hook's stdout feeds this hook's
    // stdin through a pipe — EOF when the feed's bytes end.
    if feed.is_some() {
        command.stdin(Stdio::piped());
    } else {
        command.stdin(Stdio::null());
    }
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
    // THE FEED: the carried bytes into the hook's stdin, written by a
    // detached thread at the pipe's own backpressure; the handle's
    // drop at thread end is the hook's EOF. A hook that never reads
    // leaves the pipe full — the group-kill closes the pipe, the
    // feed's write errors, the thread ends.
    if let Some(pipe) = child.stdin.take() {
        let bytes = feed.expect("a piped stdin implies a feed");
        std::thread::spawn(move || {
            let mut pipe = pipe;
            let _ = pipe.write_all(&bytes);
        });
    }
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
        // The abort: only a raise's walk watches for it — the state
        // left `Rising`, a kill landed mid-walk. Group-kill (the
        // grandchild dies too) and end the walk; the killer owns the
        // ending. A death's walk never watches (`Detached`).
        if matches!(watch, Watch::Rising) && !matches!(*meta.state.borrow(), State::Rising) {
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
