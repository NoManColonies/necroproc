//! The command channel's vocabulary and the on-demand handle:
//! [`WatchEvent`] travels into the watchdog task, [`ProcessHandle`]
//! is the `Arc`'d runtime whose drop IS death.

pub use tokio::sync::watch::Sender;
pub use tokio::sync::watch::channel;

use tokio::sync::watch;

use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;

use parking_lot::Mutex;
use portable_pty::Child;
use portable_pty::MasterPty;

use crate::entity::instruction::ProcessName;
use crate::entity::instruction::State;

use super::output::AttemptPump;

/// What travels a process's command channel into its watchdog task.
/// The channel is the fire-and-forget PTY-work line: commands that
/// never touch the lifecycle state as a CLAIM ride here, serialized
/// behind whatever state-mark drive the task is currently executing
/// (the task is sequential). The commands whose conclusion changes the
/// state (`dying`, `retrying-deps`, `summoning` — and the restart
/// family's marks) travel the STATE watch instead; the state is their
/// reply. Definition lives here, beside [`ProcessHandle::kill_tx`]
/// (the bottom layer must never import `supervisor` upward); the
/// consuming task is `supervisor/watcher.rs`.
pub enum WatchEvent {
    /// Per attempt, from the raise arm (the spawn runs off-thread on
    /// `spawn_blocking`): the watchdog takes ownership of the new
    /// child + the pump thread (joined at teardown). Death itself is
    /// NOT an event: the watchdog polls `try_wait` on a tick between
    /// commands, owning the child outright and never signaling a
    /// reaped pid.
    Adopt {
        child: Box<dyn Child + Send>,
        pump: AttemptPump,
    },
    /// From the health evaluator: the attempt's readiness check never
    /// passed within the check's own timeout. The signal ladder ends
    /// the attempt, the death banner speaks the daemon's verdict —
    /// `crashed #N (healthcheck-failed)` — and the state lands
    /// `Crashed(HealthcheckFailed)`: a corpse like any self-exit,
    /// revivable, its deps still held, its dependents degraded by the
    /// dep-watchdog. NO
    /// banish, NO selection clear. The arm only owns a LIVE attempt —
    /// if the poll already reaped a self-exit (or a kill claimed
    /// `Dying`), the ending is spoken and this verdict retires
    /// silently (exactly one banner per death).
    Healthcheck,
    /// The resize fact landed on the geometry watch (the verb writes
    /// the fact, then sends this): apply it — the screen truth (parser
    /// resize + the boundary banner), the live PTY re-winsize +
    /// SIGWINCH when an attempt is live, the `Resized` broadcast.
    /// The comparison against the parser's live grid lives in the
    /// drive: an unchanged write fires nothing at all. Fire-and-forget,
    /// NO state change.
    Resize,
    /// From the dep-watchdog companion (the dependency watch): a
    /// DIRECT dependency of the ACTIVE selection just landed
    /// `Crashed(_)` or `DepsFailed` — the exact trigger set the old
    /// relay herald carried — and this node is its dependent. The
    /// watchdog's arm owns the write: a live self (`Alive` or either
    /// degraded cause) lands `Degraded(Dependency)` (the
    /// check-degraded cause OVERWRITES to Dependency, exactly the old
    /// crash did); command states are untouched (the gate owns
    /// those); a replay of an already-Dependency mark bumps nothing
    /// (the ghost-notify law). The decision (membership, trigger) is
    /// the companion's; the WRITE is this frame's — the task is the
    /// mutex.
    DependencyLost {
        /// The dep that died — the log line names it.
        lost: ProcessName,
    },
    /// From the dep-watchdog companion: every direct dep of the
    /// ACTIVE selection reads `Alive` again and this node sits
    /// `Degraded(Dependency)` — flip the mark back per the attempt's
    /// CURRENT health fact (`Alive` when healthy or check-less,
    /// `Degraded(Check)` when the continuous check is still failed —
    /// no flicker). NO walk runs: the child never died, the mark just
    /// follows reality. A replay against any other shape bumps
    /// nothing.
    DependencyRecovered,
}

/// The runtime handle — the `Arc`'d entity whose drop = death. Created
/// ON DEMAND at the claim (the `pin` verb's walk or the cascading deps
/// gate — [`Grimoire::ensure_handle`]'s construct-or-upgrade) and held
/// by exactly one of {the pins entry, a dependent's deps vec} plus the
/// walking verb's transient grip; the watchdog holds none (`Banished`
/// is metadata-only: no handle, no threads). Lives across restarts
/// until the last holder lets go. The last strong `Arc` dropped fires
/// [`Drop`].
pub struct ProcessHandle {
    /// For logging & watchdog wiring.
    pub name: ProcessName,
    /// CLONE of the metadata channel — one shared state broadcast, many
    /// writers, atomic claims.
    pub state: watch::Sender<State>,
    /// Child pid of the CURRENT attempt; `0` = no live attempt. Set
    /// by the spawner right after the exec succeeds; overwritten by the
    /// next attempt. Never cleared on death — readers gate on `Alive`.
    pub pid: AtomicU32,
    /// Epoch millis of the current attempt's spawn instant (the summary's
    /// `uptime_ms`); `0` = none. Same lifecycle as [`ProcessHandle::pid`].
    pub spawned_at_ms: AtomicU64,
    /// Resize (API) + master close at teardown; restart swaps in a fresh
    /// PTY per attempt via `std::mem::replace`. The writer is taken only
    /// when a pre-spawn hook bequeathed stdin bytes (see [`Self::writer`])
    /// — otherwise never: portable-pty's `UnixMasterWriter::drop` injects
    /// `\n` + VEOF into the tty, so an unconditional take would hand every
    /// child a synthetic blank line + EOF on stdin. `None` for an
    /// attempt that failed before the pty was allocated (`SpawnFailed`
    /// corpse — there is nothing to resize). NOT `RefCell` — `!Sync` in a
    /// multithreaded daemon. Never held across `.await`.
    pub master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    /// The current attempt's TAKEN master writer — `Some` only when its
    /// pre-spawn walk ended piping (`stdout_piped_to: stdin` past the
    /// last hook; the feed thread rides a duplicated fd, never this
    /// handle). Held for the attempt's whole life: the drop — at
    /// teardown, or when the next raise replaces the slot — injects the
    /// synthetic `\n` + VEOF into the (by then dying or dead) child:
    /// accepted, recorded. Same replace-per-attempt lifecycle as
    /// [`Self::master`].
    pub writer: Mutex<Option<Box<dyn std::io::Write + Send>>>,
    /// Commands → the watchdog task (tokio unbounded — `send` is sync,
    /// so even a Drop path could use it; today's Drop speaks the state
    /// mark instead).
    pub kill_tx: tokio::sync::mpsc::UnboundedSender<WatchEvent>,
    /// Serializes action claims — sync section ONLY, never across `.await`.
    pub state_lock: Mutex<()>,
    /// The live attempt's CONTINUOUS evaluator (a probe with a
    /// `frequency` — http/port/uds): its task handle, so a config
    /// apply's continuous turnover can ABORT it and start the new watch's
    /// watch without touching the attempt (pid, screen, followers).
    /// `None`: no continuous watch (a latch-only evaluator retires
    /// itself; a stale finished handle aborts as a no-op). Stored by
    /// the raise arm at raise; swapped by the turnover.
    pub probe: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // THE KILL IS THE MARK: the last strong ref's drop flips `Dying`
        // on the shared watch — one atomic step under the watch's
        // internal lock — and the process's own watchdog consumes it:
        // teardown (the ladder when a live child sits in its frame, the
        // quiet pass over a corpse), the ending's banner, the
        // postmortem walk, `Banished`, then the deps release (the prune
        // cascade — the deps live on the metadata, so this drop cannot
        // race the teardown with them). Idempotent by predicate: a kill
        // already claimed (`Dying`) or a state already at rest
        // (`Banished`) bumps nothing — the ghost-notify law.
        self.state.send_if_modified(|state| {
            if matches!(*state, State::Dying | State::Banished) {
                false
            } else {
                *state = State::Dying;
                true
            }
        });
    }
}
