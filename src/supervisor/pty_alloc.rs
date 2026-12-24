//! The spawn-time transient retries. The platform's pressure points
//! flinch under load — the pty table answers `ENXIO` on a storm of
//! concurrent allocations, fork pressure answers `EAGAIN`/`ENOMEM` on
//! the exec, fd pressure answers `EMFILE` on the reader clone (a
//! battery's hundreds of live ptys eat the fd table) — and a raise
//! that dies at any of them mostly never began. So each ask retries a
//! bounded few times before the attempt is pronounced `spawn_failed`;
//! anything not transient (the real refusals) surfaces at once. The
//! retries sit entirely BEFORE the child's first output can paint
//! (the exec's sit after the separator but before any child byte), so
//! a flinched ask never shows.

use portable_pty::CommandBuilder;
use portable_pty::PtySize;
use portable_pty::native_pty_system;

use std::io::Error as IoError;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

/// The asks each pressure point gets before the raise gives up. FIVE,
/// not three: a co-tenant's own battery stretches the refusal window
/// past a quarter-second (battery 62's census — `spawn_failed` legs
/// under a concurrent test run), and the whole window sits before the
/// child's first byte, so the deeper patience never paints.
const ATTEMPTS: usize = 5;

/// The backoff between asks: 25ms doubling per retry — 25, 50, 100,
/// 200. The refusal window is usually brief (the concurrent pressure
/// drains fast); the ladder covers the stretched one without holding
/// a raise hostage (each point's whole wait caps under half a second).
const BACKOFF: Duration = Duration::from_millis(25);

/// The errnos an ask may flinch with under load — worth one more ask.
/// The allocation/exec/reader family is one bucket: the pty table's
/// `ENXIO`, fork's `EAGAIN`/`ENOMEM`, the fd table's `EMFILE`/`ENFILE`
/// (a dup under pressure), `EINTR` anywhere. Everything else is a
/// real refusal and dies at once.
fn is_transient_io(error: &IoError) -> bool {
    error
        .raw_os_error()
        .map(is_transient_errno)
        .unwrap_or(false)
}

/// Walk an `anyhow` chain to the `io::Error` at its bottom and judge
/// it; if the chain holds no `io::Error`, read the errno back out of
/// the message text. `portable_pty` FORMATS the platform error into
/// its message (`failed to openpty: Os { code: -6, … }`) — no source
/// hop survives — so the Display text is the only trace the errno
/// leaves.
fn is_transient(error: &anyhow::Error) -> bool {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error.as_ref());
    while let Some(err) = source {
        if let Some(io) = err.downcast_ref::<IoError>() {
            return is_transient_io(io);
        }
        source = err.source();
    }
    is_transient_message(&error.to_string())
}

/// The message-text reading: std's io Debug shape carries the errno
/// literally — `Os { code: -6, kind: … }` — so the number survives as
/// text even when the chain does not. The sign reads either way: the
/// batteries' real sightings carried `-6` (the syscall's negated
/// errno), std's own errors carry the positive.
fn is_transient_message(text: &str) -> bool {
    let Some(at) = text.find("code: ") else {
        return false;
    };
    let digits: String = text[at + "code: ".len()..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    digits
        .parse::<i32>()
        .map(|errno| is_transient_errno(errno.abs()))
        .unwrap_or(false)
}

/// The errno set the retry owes an ask.
fn is_transient_errno(errno: i32) -> bool {
    matches!(
        errno,
        libc::EINTR | libc::EAGAIN | libc::ENOMEM | libc::ENXIO | libc::EMFILE | libc::ENFILE
    )
}

/// The shared ladder: `ask` runs once per attempt; a transient flinch
/// logs and backs off, a real refusal surfaces at once, and the last
/// error surfaces when the asks run out.
fn with_retry<T>(
    what: &'static str,
    mut ask: impl FnMut() -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let mut backoff = BACKOFF;
    let mut last = None;
    for _ in 0..ATTEMPTS {
        match ask() {
            Ok(value) => return Ok(value),
            Err(error) if is_transient(&error) => {
                tracing::warn!(error = %error, "{what} flinched — asking again");
                last = Some(error);
                std::thread::sleep(backoff);
                backoff *= 2;
            }
            Err(error) => return Err(error),
        }
    }
    Err(last.expect("exited the loop only after a failure"))
}

/// [`native_pty_system().openpty`] behind the transient retry: up to
/// [`ATTEMPTS`] asks, [`BACKOFF`]-doubling apart, each flinch logged.
/// The last error surfaces when the asks run out — the caller's
/// `PtyOpen` context tells the story as before.
pub(crate) fn openpty_with_retry(size: PtySize) -> anyhow::Result<portable_pty::PtyPair> {
    with_retry("the pty allocation", || native_pty_system().openpty(size))
}

/// [`SlavePty::spawn_command`] behind the same retry — fork pressure's
/// `EAGAIN`/`ENOMEM` land here, and a flinched fork never started a
/// child, so the ask may repeat freely (the command clones per ask;
/// a real refusal — a missing command — dies at once, having never
/// forked either).
pub(crate) fn exec_with_retry(
    slave: &dyn portable_pty::SlavePty,
    cmd: &CommandBuilder,
) -> anyhow::Result<Box<dyn portable_pty::Child + Send + Sync>> {
    with_retry("the exec", || slave.spawn_command(cmd.clone()))
}

/// [`SlavePty::spawn_command`] for the one child whose stdin is a
/// PIPE — a process or a task whose last startup hook pipes its stdin.
/// The crate
/// wires the slave to all three descriptors and keeps its `Command`
/// conversion private, so this rebuilds that command from the
/// builder's public parts and repeats the crate's pre-exec ritual step
/// for step: the same signal resets, the unblocked mask, `setsid`, the
/// PTY as the controlling terminal (asked through stdout — stdin is
/// the pipe), the swept descriptors. stdout and stderr stay the slave;
/// the env, the cwd and the argv keep the crate's laws — the declared
/// directory while it exists else `HOME`, `SHELL` beside the builder's
/// entries, the first argument as `argv[0]`, a cwd-relative program
/// resolved against that directory. The ONE divergence is the voice of
/// a program nothing can run: the exec's own refusal, not the crate's
/// PATH census — the same `spawn failed` either way. The
/// caller owns the returned writer; its drop is the child's EOF.
pub(crate) fn exec_with_piped_stdin(
    master: &dyn portable_pty::MasterPty,
    cmd: &CommandBuilder,
) -> anyhow::Result<(
    Box<dyn portable_pty::Child + Send + Sync>,
    std::process::ChildStdin,
)> {
    use std::os::unix::fs::OpenOptionsExt;
    let tty = master
        .tty_name()
        .ok_or_else(|| anyhow::anyhow!("the pty slave has no name"))?;
    let slave = || {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            // The parent's copies close at its own execs; the child's
            // are dup2'd onto the descriptors and then swept.
            .custom_flags(libc::O_CLOEXEC)
            .open(&tty)
    };
    with_retry("the exec", || {
        let mut command = command_like_the_crate(cmd);
        command
            .stdin(std::process::Stdio::piped())
            .stdout(slave()?)
            .stderr(slave()?);
        // SAFETY: the ritual is the crate's own — async-signal-safe
        // calls between the fork and the exec.
        #[allow(unsafe_code)]
        unsafe {
            command.pre_exec(the_crate_ritual);
        }
        let mut child = command.spawn()?;
        let stdin = child.stdin.take().expect("stdin was piped");
        let child: Box<dyn portable_pty::Child + Send + Sync> = Box::new(child);
        Ok((child, stdin))
    })
}

/// The crate's `Command`, built from what the builder publishes.
fn command_like_the_crate(cmd: &CommandBuilder) -> std::process::Command {
    let argv = cmd.get_argv();
    // The crate's cwd law: the declared directory while it exists,
    // else `HOME`.
    let dir = cmd
        .get_cwd()
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
        .or_else(|| cmd.get_env("HOME").map(PathBuf::from));
    // The crate resolves a cwd-relative program (`./x`, `../x`) against
    // that directory before the exec — a shebang script's `$0` is
    // absolute there. A bare name's PATH walk and an absolute path read
    // the same through `execvp`.
    let program = Path::new(&argv[0]);
    let cwd_relative = matches!(
        program.components().next(),
        Some(std::path::Component::CurDir | std::path::Component::ParentDir)
    );
    let program = match (cwd_relative, dir.as_deref()) {
        (true, Some(dir)) => dir.join(program),
        _ => program.to_path_buf(),
    };
    let mut command = std::process::Command::new(program);
    command.arg0(&argv[0]);
    command.args(&argv[1..]);
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    command.env_clear();
    command.env("SHELL", cmd.get_shell());
    command.envs(cmd.iter_full_env_as_str());
    command
}

/// The crate's pre-exec ritual, in its order.
fn the_crate_ritual() -> std::io::Result<()> {
    // SAFETY: between the fork and the exec this closure may call only
    // what is async-signal-safe — these are: `signal`, `sigprocmask`,
    // `setsid`, `ioctl`, and the crate's own fd sweep. Each borrows
    // only its arguments; nothing allocates.
    #[allow(unsafe_code)]
    unsafe {
        // The inherited dispositions the child must not keep.
        for signo in [
            libc::SIGCHLD,
            libc::SIGHUP,
            libc::SIGINT,
            libc::SIGQUIT,
            libc::SIGTERM,
            libc::SIGALRM,
        ] {
            libc::signal(signo, libc::SIG_DFL);
        }
        // The empty set: no signal stays blocked.
        let empty: libc::sigset_t = std::mem::zeroed();
        libc::sigprocmask(libc::SIG_SETMASK, &empty, std::ptr::null_mut());
        // The session's leader; a fresh fork never leads one, so the
        // call cannot fail — and must refuse rather than run ungrouped.
        if libc::setsid() == -1 {
            return Err(std::io::Error::last_os_error());
        }
        // The PTY as the controlling terminal. std wired the
        // descriptors before this ran, and stdout is the slave.
        #[allow(clippy::cast_lossless)]
        if libc::ioctl(libc::STDOUT_FILENO, libc::TIOCSCTTY as _, 0) == -1 {
            return Err(std::io::Error::last_os_error());
        }
        portable_pty::unix::close_random_fds();
        Ok(())
    }
}

/// [`MasterPty::try_clone_reader`] behind the same retry — fd
/// pressure's `EMFILE` lands here. The child is ALREADY RUNNING when
/// this ask fires: a final failure is the caller's signal to reap it,
/// never a reason to orphan one.
pub(crate) fn reader_with_retry(
    master: &dyn portable_pty::MasterPty,
) -> anyhow::Result<Box<dyn std::io::Read + Send>> {
    with_retry("the reader clone", || master.try_clone_reader())
}

#[cfg(test)]
mod tests;
