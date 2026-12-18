//! The hooks' execution mechanics: the ok-arm bookkeeping both walks
//! share, the postmortem walk's env prep, and one hook's run — its
//! own process group (`setsid`), the poll loop (the child's exit, the
//! `timeout` deadline, the state watch), the channel drains (the
//! screen voice's drains TEE — the capture continues beside a live
//! line-by-line stream), and the group-kill ladder.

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
/// already SPOKE — both channels streamed line-by-line as they
/// arrived, so the settle adds nothing (re-dumping would double
/// them); the ok separator speaks the walk's voice, the hook's
/// number, the exit, and the voice's tail.
pub(super) fn settle_ok_hook(
    facts: &HookFacts,
    meta: &Arc<ProcessMetadata>,
    label: &str,
    voice: StdoutPipe,
    run: &HookRun,
    built: &BuiltHook,
    deltas: &mut BTreeMap<String, String>,
) {
    // The ok arm only: the caller matched a successful exit.
    let HookEnding::Exited(status) = run.ending else {
        unreachable!("settle_ok_hook runs only on a successful exit");
    };
    let name = facts.name;
    let tail = match voice {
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
            // THE STREAMING WORLD: both channels spoke AS THEY
            // ARRIVED (the drain's tee) — the bytes are already on
            // the glass and riding the fanout; re-dumping the
            // capture would double them.
            String::new()
        }
    };
    let code = status
        .code()
        .map(|code| code.to_string())
        .unwrap_or_else(|| String::from("signal"));
    meta.write_banner(&format!("{label} ok (exit {code}{tail})"));
}

/// The postmortem walk's env prep — the spawn walk's second copy, THE
/// ENV-RESOLVING LAW verbatim (120/121/122): the OPENING first (`PWD` =
/// the declaring config's directory, `DAEMON_PWD` = the daemon's; the
/// SERVER LAYER is already in the base — `daemon_env()` folded it,
/// resolved fresh per walk); under explicit presets the process
/// `env_files` load first, then the process `env` map (122, rule 4
/// fallen — files before maps); the
/// `cwd` step next (the shorthand's against the daemon env and the
/// opening, a preset's after the process map; declared, it rewrites
/// `PWD` so the layers' `$PWD` reads the child's directory); then the
/// env files and maps in merge order (process before preset), each
/// relative file anchored against the `PWD` the chain holds at its
/// position. The yield's cwd is the EFFECTIVE one (121, rule 4): the
/// declared resolution, else where `PWD` points — the moment before
/// `cmd`/`args` expand. A failure here (an unreadable env file, a
/// cutoff cwd) is the walk's own ending: there is nothing left to
/// continue into.
pub(super) fn postmortem_prep(
    instruction: &ProcessInstruction,
    daemon_env: BTreeMap<String, String>,
    daemon_cwd: Option<&std::path::Path>,
) -> Result<(BTreeMap<String, String>, Option<PathBuf>), SpawnError> {
    let mut agg = daemon_env;
    // THE OPENING (121): the chain's own variables join first — the
    // SERVER LAYER is already in the base (122: `daemon_env()` folded
    // it; this stroke's `PWD` rewrite sits above it).
    crate::supervisor::spawn::open_env_chain(&mut agg, &instruction.config_dir, daemon_cwd);
    // The env-file anchor: the `PWD` the chain holds at the entry's
    // own position — the cwd step's RESOLUTION when declared, else the
    // opening's (or an earlier layer's own `PWD` write).
    let env_anchor =
        |raw: &std::path::Path, env: &BTreeMap<String, String>| -> Result<PathBuf, SpawnError> {
            crate::supervisor::spawn::anchor_env_file("env file", raw, env, &instruction.config_dir)
        };
    // Law 3's head (122, rule 4 FALLEN): the preset shape's process
    // layers open the walk — the FILES then the map (rule 2's letter),
    // the files anchored at the `PWD` the second stroke wrote.
    if !instruction.implicit_default {
        load_env_layer(&instruction.env.process_env_files, &mut agg, &env_anchor)?;
        expand_env_map(&instruction.env.process_env, &mut agg)?;
    }
    // THE CWD STEP (Delta 1 + Delta 2).
    let cwd = instruction
        .cwd
        .as_deref()
        .map(|raw| expand_and_anchor("cwd", &raw.to_string_lossy(), &agg, &instruction.config_dir))
        .transpose()?;
    if let Some(dir) = cwd.as_deref() {
        agg.insert(String::from("PWD"), dir.to_string_lossy().into_owned());
    }
    load_env_layer(&instruction.env.process_env_files, &mut agg, &env_anchor)?;
    if instruction.implicit_default {
        expand_env_map(&instruction.env.process_env, &mut agg)?;
    }
    load_env_layer(&instruction.env.preset_env_files, &mut agg, &env_anchor)?;
    expand_env_map(&instruction.env.preset_env, &mut agg)?;
    // THE EFFECTIVE CWD (121, rule 4): the declared layer's truth,
    // else the `PWD` the chain holds — whoever wrote it.
    let cwd = cwd.or_else(|| agg.get("PWD").map(PathBuf::from));
    Ok((agg, cwd))
}

/// Execute one hook: own process group (setsid — pgid == pid, the
/// house discipline), stdin dead UNLESS a feed arrives (the previous
/// hook piped — then stdin is a pipe, filled by its own thread), both
/// channels piped; the wait loop polls the child's exit, the
/// `timeout` deadline, and the state watch (`Rising` or the walk is
/// being torn down). The captured channels drain on their own threads
/// — a chatty hook must never fill a pipe and deadlock the wait.
/// THE SCREEN VOICE's drains TEE: the capture continues unchanged
/// beside a live stream — each read chunk is line-assembled (emit on
/// `\n`, hold the tail) and every complete line speaks through
/// `write_output` AS IT ARRIVES, straight from the drain thread (the
/// screen's owning thread takes the drains in queue order — chunk-arrival
/// order between the channels, per-channel order preserved, exactly
/// what a terminal's merged stream is); the flush at EOF feeds the
/// held tail (the trailing-ensure lands the partial last line). The
/// consumed voices (`env_bequest`, `stdin`) never stream — their
/// stdout is protocol (or the next process's stdin), settled after
/// the run. The feed is a third detached thread for the same reason:
/// the drains never block on the feed, and a hook that exits without
/// reading it kills the pipe (EPIPE) with itself — the feed thread
/// eats the error and dies quietly. After a group-kill the group is
/// gone, so EOF lands and the joins are bounded — every streamed byte
/// is on the glass BEFORE the walk's ending separator speaks.
pub(super) fn run_one_hook(
    meta: &Arc<ProcessMetadata>,
    built: &BuiltHook,
    timeout: Option<Duration>,
    watch: Watch,
    feed: Option<Vec<u8>>,
    voice: StdoutPipe,
) -> HookRun {
    let mut command = Command::new(&built.cmd);
    command.args(&built.args);
    command.env_clear();
    for (key, value) in &built.env {
        command.env(key, value);
    }
    // THE HOOK'S OWN SECRETS (132): read at the hook's own spawn,
    // each value handed STRAIGHT to the command — the buffer living
    // exactly its statement, no map of ours holding it, nothing
    // cached. ISOLATED AT ITS SITE: the hook gets exactly what IT
    // declared — the process's secrets are not here, and a
    // bequeathed name of the same shape loses (these are the last
    // pairs the hook is given). A read failure is the hook's
    // spawn-failure path — the 127-shaped ending, the error's words
    // on the stderr channel, the secret named and never a value —
    // which the walk already speaks as `PreSpawn` / `BeforeInit`.
    for reference in &built.secrets {
        let value = match crate::secret::get(&reference.name) {
            Ok(value) => value,
            Err(error) => {
                let message = format!("secret {}: {error}", reference.name);
                if matches!(voice, StdoutPipe::Screen) {
                    meta.write_output(message.as_bytes());
                }
                return HookRun {
                    ending: HookEnding::Exited(spawn_failure_status()),
                    stdout: Vec::new(),
                    stderr: message.into_bytes(),
                };
            }
        };
        command.env(&reference.env, value);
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
            // THE SCREEN VOICE's channels stream — no drains ever
            // ran, so the error text speaks itself here (between the
            // separators, before the walk's failure banner); the
            // consumed voices keep the failure echo after the
            // ending, exactly as always.
            if matches!(voice, StdoutPipe::Screen) {
                meta.write_output(err.to_string().as_bytes());
            }
            return HookRun {
                ending: HookEnding::Exited(spawn_failure_status()),
                stdout: Vec::new(),
                stderr: err.to_string().into_bytes(),
            };
        }
    };
    let pgid = child.id();

    // The drains: one thread per channel, each into its own buffer,
    // each flagging done. Reading starts immediately — no pipe can
    // fill while the wait loop polls. THE SCREEN VOICE hands each
    // drain the metadata: the tee speaks complete lines as they
    // arrive; the consumed voices drain into their buffers alone.
    struct Drain {
        buffer: Arc<std::sync::Mutex<Vec<u8>>>,
        done: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }
    fn drain_channel(
        reader: impl std::io::Read + Send + 'static,
        meta: Option<Arc<ProcessMetadata>>,
    ) -> Drain {
        let buffer = Arc::new(std::sync::Mutex::new(Vec::new()));
        let done = Arc::new(AtomicBool::new(false));
        let (buf, flag) = (Arc::clone(&buffer), Arc::clone(&done));
        let handle = std::thread::spawn(move || {
            let mut reader = reader;
            let mut slot = buf
                .lock()
                .expect("the drain buffer is never poisoned mid-write");
            match meta {
                // THE TEE: every chunk lands in the capture AND its
                // complete lines speak as they arrive — emit on
                // `\n`, hold the tail; the flush at EOF feeds the
                // held tail (the trailing-ensure covers the partial
                // last line). Per-call emissions are line-complete,
                // so `write_output`'s ONLCR translation is exact.
                Some(meta) => {
                    let mut chunk = [0u8; 8192];
                    let mut tail: Vec<u8> = Vec::new();
                    loop {
                        match reader.read(&mut chunk) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                slot.extend_from_slice(&chunk[..n]);
                                tail.extend_from_slice(&chunk[..n]);
                                while let Some(pos) = tail.iter().position(|&b| b == b'\n') {
                                    let line: Vec<u8> = tail.drain(..=pos).collect();
                                    meta.write_output(&line);
                                }
                            }
                        }
                    }
                    if !tail.is_empty() {
                        meta.write_output(&tail);
                    }
                }
                None => {
                    let _ = std::io::copy(&mut reader, &mut *slot);
                }
            }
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
    let tee = matches!(voice, StdoutPipe::Screen).then(|| Arc::clone(meta));
    let out = drain_channel(stdout_reader, tee.clone());
    let err = drain_channel(stderr_reader, tee);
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
/// stderr channel (echoed between the separators); the caller puts
/// them there.
fn spawn_failure_status() -> ExitStatus {
    use std::os::unix::process::ExitStatusExt;
    // 127 is the shell's conventional "command not found" — the
    // closest honest exit-shaped encoding of a spawn that never was.
    ExitStatus::from_raw(127 << 8)
}
