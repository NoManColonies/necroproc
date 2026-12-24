//! The spawner: one call = one attempt. Expands the launcher fields'
//! inline `$VAR` references by THE ENV-RESOLVING LAW (120/121): the
//! walk OPENS with the chain's own variables — `PWD` is the declaring
//! config file's directory, `DAEMON_PWD` the daemon's own — then the
//! `cwd` step runs at the head of its layer (the shorthand's against
//! the daemon env and the opening, a preset's after the process `env`
//! map; the shape flag keys the order), a declared `cwd` rewriting
//! `PWD`; then the env layers load in order, each field expanding
//! against the very env the child receives; paths anchor against the
//! `PWD` the chain holds (a RELATIVE env file under it, an absolute
//! or `~` one as written); a layer WITHOUT a `cwd` runs where that
//! `PWD` points — never the daemon's directory. The env layers
//! resolve fresh (files re-read every attempt), the `CommandBuilder`
//! (cwd, clean-room env, TERM default) builds, opens the pty
//! at the screen's geometry, speaks the daemon banners — the RAISE edge
//! before exec, and the DEATH edge for the endings the watcher
//! witnesses, through [`write_death_banner`] (the screen itself is
//! never reset) — and hands the watcher its `Adopt` payload. The
//! caller — the grimoire's summon path — owns state claims; this
//! module is mechanics only.

use portable_pty::CommandBuilder;
use portable_pty::MasterPty;
use portable_pty::PtySize;
use snafu::ResultExt;
use std::io::Write as _;
use std::os::fd::BorrowedFd;

use crate::entity::AttemptPump;
use crate::entity::DeathReason;
use crate::entity::LastDeath;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::spawn::ExecSnafu;
use crate::error::spawn::PtyOpenSnafu;
use crate::error::spawn::SecretSnafu;
use crate::error::spawn::SpawnError;
use crate::error::spawn::WorkingDirSnafu;
use crate::error::spawn::WriterSnafu;

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

mod env;

// The env vocabulary lives in the child [`env`] — the expansion
// helpers beside the anchoring law and the two delivery seats' fns.
// The supervisor tree reaches them through these re-exports (the
// hooks' build and run, the file watcher); the raise's own two stay
// a private import.
pub(in crate::supervisor) use env::anchor_env_file;
pub(in crate::supervisor) use env::expand_and_anchor;
pub(in crate::supervisor) use env::expand_env_map;
pub(in crate::supervisor) use env::expand_field;
pub(in crate::supervisor) use env::field_of_args;
use env::filter_delivered_env;
pub(in crate::supervisor) use env::load_env_layer;
use env::resolve_attempt_env;

/// Why this attempt exists — the separator's action reason. Bare summons
/// are always [`RaiseReason::Spawn`]; the rest arrive with the pin verbs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaiseReason {
    /// First raise of the process.
    Spawn,
    /// Re-raise after an intentional death (`Banished`).
    Respawn,
    /// The user's explicit restart (in-place or from `Crashed`).
    ManualRestart,
    /// A preset swap respawning the subtree root.
    PresetSwap,
    /// Restart reviving a `Crashed` process.
    Revive,
    /// A config apply's in-place restart — an execution change in the
    /// selected-and-running preset, or the running preset's name
    /// vanished (the role re-derivation). The cause is the apply,
    /// whatever diffing rule tripped.
    ConfigApply,
    /// The deps-retry cascade: the raise the retry
    /// machinery performs — the node's deps came up (its gate opened)
    /// and the attempt executes. One token for every raise the
    /// cascade performs, the triggering verb's own and the flipped
    /// deps' alike — the mechanism, not the keypress.
    DepsRetry,
    /// A watched file changed under a running attempt:
    /// the per-process file watcher's restart classification landed —
    /// an `env_files` entry (or a `watches` entry) feeding the
    /// SELECTED preset of a RUNNING process was edited. ONE token for
    /// the whole watchable family — the separator does not
    /// distinguish which file kind tripped it. Reaching the raise
    /// makes its banner the sole boundary.
    /// Screen content only: `RaiseReason` never rides the wire.
    FileChange,
}

impl RaiseReason {
    /// Closure raises repair failed dependencies and wait for readiness.
    /// Apply's preset drift is independent of its before_init comparison.
    pub(crate) fn gates_deps(self, drift: bool) -> bool {
        match self {
            Self::Spawn | Self::Respawn | Self::PresetSwap | Self::DepsRetry => true,
            Self::ConfigApply => drift,
            Self::ManualRestart | Self::Revive | Self::FileChange => false,
        }
    }

    /// The separator's reason token (`spawn | respawn |
    /// manual-restart | preset-swap | revive | config-apply |
    /// deps-retry | file-change`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Spawn => "spawn",
            Self::Respawn => "respawn",
            Self::ManualRestart => "manual-restart",
            Self::PresetSwap => "preset-swap",
            Self::Revive => "revive",
            Self::ConfigApply => "config-apply",
            Self::DepsRetry => "deps-retry",
            Self::FileChange => "file-change",
        }
    }
}

/// One completed raise: everything the summon path wires together — the
/// child the watcher adopts, the master the handle owns, the pump ticket
/// already feeding the screen, and the pid for the summary.
pub struct Raised {
    pub child: Box<dyn portable_pty::Child + Send>,
    pub master: Box<dyn MasterPty + Send>,
    pub pump: AttemptPump,
    pub pid: u32,
    pub(super) on_healthy: Option<super::hooks::HealthyHooks>,
}

/// A plain close-on-exec duplicate. Unlike portable-pty's taken writer,
/// dropping it never injects a newline and VEOF ahead of Ctrl-C.
pub(super) fn master_input(master: &dyn MasterPty) -> anyhow::Result<std::fs::File> {
    let raw = master
        .as_raw_fd()
        .ok_or_else(|| std::io::Error::other("missing PTY master fd"))?;
    // SAFETY: the master owns this descriptor throughout the clone.
    #[allow(unsafe_code)]
    let fd = unsafe { BorrowedFd::borrow_raw(raw) };
    Ok(std::fs::File::from(fd.try_clone_to_owned()?))
}

/// Raise one attempt of `instruction` into `meta`'s screen. The separator
/// lands BEFORE the pump starts (the spawner writes separators only
/// before the pump exists), so ordering on the screen is exact.
///
/// stdin is the pty slave — portable-pty wires it and offers no override
/// (the crate has no stdin knob). Hook feeds, task input and the
/// watcher's stop byte write through the master. The one exception is
/// a task whose last startup hook pipes its stdin: that child reads a
/// real pipe, closed behind the hook's bytes.
pub fn raise(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    attempt: u32,
    reason: RaiseReason,
    progress: Option<&crate::supervisor::progress::Emitter>,
) -> Result<Raised, SpawnError> {
    raise_with_input(name, meta, instruction, attempt, reason, progress, None)
}

type TaskInput = tokio::sync::mpsc::Receiver<bytes::Bytes>;

/// A task's one attempt: the same body as `raise`, walked as the
/// task's `before_init` stage, the executor's queued input handed to
/// the PTY writer behind the last hook's stdin bytes.
pub(super) fn raise_task(
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    input: TaskInput,
) -> Result<Raised, SpawnError> {
    raise_with_input(
        &instruction.process,
        meta,
        instruction,
        1,
        RaiseReason::Spawn,
        None,
        Some(input),
    )
}

fn raise_with_input(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    attempt: u32,
    reason: RaiseReason,
    progress: Option<&crate::supervisor::progress::Emitter>,
    input: Option<TaskInput>,
) -> Result<Raised, SpawnError> {
    let result = raise_inner(name, meta, instruction, attempt, reason, progress, input);
    if let Err(ref err) = result
        && !matches!(
            err,
            SpawnError::PreSpawn { .. }
                | SpawnError::BeforeInit { .. }
                | SpawnError::Abandoned { .. }
        )
        && !matches!(*meta.state.borrow(), State::Dying | State::Banished)
    {
        write_spawn_failed_banner(meta, attempt, reason, err);
    }
    result
}

fn raise_inner(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    attempt: u32,
    reason: RaiseReason,
    progress: Option<&crate::supervisor::progress::Emitter>,
    mut input: Option<TaskInput>,
) -> Result<Raised, SpawnError> {
    // Capture the daemon base env ONCE per attempt (the inherited
    // environment, verbatim, then THE SERVER LAYER folded above it —
    // 122's rung, resolved fresh at every attempt; the opening, not
    // this read, owns `PWD`) so the plan, every raise-time hook walk,
    // and the final child env all read the exact same base snapshot.
    // A server layer failure (a missing required entry, a malformed
    // one, an unset variable) refuses THE ATTEMPT — `EnvFileSnafu`,
    // the `spawn failed` voice — never the daemon. Beside it, the
    // daemon's own directory — THE `DAEMON_PWD` the chain opens with
    // (121), the real directory, never the inherited `$PWD`: a
    // shell's stale export lies. A failed read (a vanished directory)
    // injects no `DAEMON_PWD` — a field naming it refuses
    // `MissingVar`, the standing law for an absent variable — and it
    // rides the base env so the delivered child env and every hook
    // base carry it.
    let mut base_env = daemon_env()?;
    let daemon_cwd = std::env::current_dir().ok();
    if let Some(dir) = daemon_cwd.as_deref() {
        base_env.insert(
            String::from("DAEMON_PWD"),
            dir.to_string_lossy().into_owned(),
        );
    }

    // THE INLINE EXPANSION — the one
    // moment the config's vocabulary becomes exec vocabulary. Every
    // launcher field's `$VAR`/`${VAR}` references resolve against the
    // layered agg (the env layers load in the child-env merge order, so
    // a preset's own env feeds its own fields); an undefined reference
    // refuses the attempt with the variable NAMED (no empty expansions,
    // no pass-throughs). Then paths anchor against the config dir, and
    // cwd is validated HERE, at attempt time (agreed semantics: a
    // directory that appears later works; a typo surfaces as
    // SpawnFailed). portable-pty would silently fall back to $HOME for
    // a missing dir — never acceptable for a supervisor.
    let plan = spawn_plan_with(instruction, base_env.clone(), daemon_cwd.as_deref())?;

    // Validate before any birth hook. Only requested values survive
    // until injection, even if a hook rotates the vault during the walk.
    let secrets = crate::secret::snapshot(&instruction.secrets).map_err(|(name, error)| {
        snafu::IntoError::into_error(
            SecretSnafu {
                name: Box::<str>::from(name),
            },
            error,
        )
    })?;
    if let Some(dir) = plan.cwd.as_deref().filter(|dir| !dir.is_dir()) {
        return WorkingDirSnafu {
            path: dir.to_path_buf(),
        }
        .fail();
    }

    // THE BIRTH GATE: the `before_init` walk — the body's init speech,
    // BEFORE the pre-spawn stage (the birth's first words on the
    // glass). The trigger is [`before_init_speaks`]: a birth always; a
    // preset swap always (the arc's second half — its drive walked the
    // retiring body's cleanup before the raise); an apply only when
    // the incoming body's array differs from the birth capture's;
    // every other voice never. Either way
    // the capture rewrites to the incoming array — every raise is a
    // new birth, and the capture is what the NEXT gate compares
    // against. A refusal here crashes the whole birth
    // (`BeforeInitFailed`); the `Dying` abort stays `Abandoned` —
    // exactly the pre-spawn walk's two error faces, one stage earlier.
    let birth = meta.birth_before_init.lock().clone();
    let speaks = before_init_speaks(reason, &instruction.before_init, &birth);
    *meta.birth_before_init.lock() = instruction.before_init.clone();
    if speaks {
        super::hooks::run_before_init(name, meta, instruction, &plan, attempt, &base_env)?;
    }

    // THE PRE-SPAWN WALK: the process's hook
    // liturgy runs before EVERY raise — bare summon, restart, revive,
    // preset-swap root respawn — and its banners land BEFORE this
    // attempt's spawn separator. The walk returns the bequeathed
    // deltas (empty with no hooks — zero work); a hook failure crashes
    // the whole raise as `PreSpawn`, the `Dying` abort as `Abandoned`.
    // THE SEAM: the liturgy is a streamed walk's `waiting-pre-spawn`
    // stage — a stage the DEP closures never report (their raises run
    // under the merged dep stage; the emitter only rides the target's
    // own raise).
    if let Some(emitter) = progress {
        emitter.waiting_pre_spawn();
    }
    // Only a task brings an input channel, and a task's startup hooks
    // are its `before_init`: the stage follows the channel.
    let stage = if input.is_some() {
        super::hooks::Startup::TaskInit
    } else {
        super::hooks::Startup::PreSpawn
    };
    let (deltas, mut stdin_bytes) =
        super::hooks::run_startup(name, meta, instruction, &plan, attempt, &base_env, stage)?;

    // THE DELIVERED ENV: the deltas OVERLAY the
    // expanded, agg'ed env maps — the full spawn-time env ⊕
    // deltas, deltas overriding on shared keys — and THAT runs the
    // final spawn. No displacing: the config's env layers always
    // stand beneath the hooks' contributions, and empty deltas leave
    // the base rule untouched (base ⊕ {} is the base rule). The
    // launcher fields' EXPANSION above used that same agg — one
    // expansion process for every instruction, hooks included.
    let mut env = resolve_attempt_env(&plan, &base_env);
    // THE BEQUEATHED NAMES (134): the deltas' keys stand under the
    // gate whatever it says — the bequest bypasses it (ruled).
    // Collected before the overlay consumes the deltas.
    let bequeathed: Vec<String> = deltas.keys().cloned().collect();
    for (key, value) in deltas {
        env.insert(key, value);
    }
    // THE CHILD'S `PWD` IS ITS OWN: when a process declares `cwd`, the
    // child actually runs there — mirror a shell's `cd` so `$PWD` inside
    // the child matches its real working directory (and matches what
    // `$PWD` expanded to in `cmd`/`args` above), even if a pre-spawn
    // hook `cd`'d before exporting env deltas.
    if let Some(dir) = plan.cwd.as_deref() {
        env.insert(String::from("PWD"), dir.to_string_lossy().into_owned());
    }
    // THE `TERM` DEFAULT JOINS THE MAP (134): the default moved up
    // from the builder's edge so the delivery gate sees it — under a
    // list, `TERM` is a name like any other. Byte-identical with no
    // list declared (the map says nothing, the default stands).
    if !env.contains_key("TERM") {
        env.insert(String::from("TERM"), String::from("xterm-256color"));
    }
    // THE DELIVERY GATE (134): the final env map, THE LIST — the
    // whole map against the two compiled sets; the bequeathed names
    // AND the `env` maps' own names stand (the gate sits between the
    // files and the maps — ruled), every other name under the list.
    filter_delivered_env(&mut env, &instruction.env, &bequeathed);
    // THE CUT (135): right behind the gate — the ruled order is the
    // final env map, THE LIST, THE CUT, the bequest and the secrets
    // riding past. THE CUT SITS BETWEEN THE FILES AND THE MAP
    // (ruled, the gate's own seat): the STANDING set is the
    // bequeathed names AND the `env` maps' own names — the process
    // level's and the preset's own alike, the keys raw as the config
    // wrote them — and the cut never lands on a standing name (a
    // pair cut toward one is dropped, the map's and the bequest's
    // own values standing). Every other name — the inherited env,
    // the server layer, every FILE, `PWD`, `DAEMON_PWD`, the `TERM`
    // default — sheds the longest listed prefix, ONCE, the remainder
    // never re-tested; a cut leaving nothing leaves the name
    // standing; the gate read the ORIGINAL name, the cut wins a
    // born UNDECLARED name silently, and the secrets below land
    // AFTER the cut — a secret's env name stands.
    let mut standing = bequeathed;
    standing.extend(
        instruction
            .env
            .process_env
            .iter()
            .chain(instruction.env.preset_env.iter())
            .map(|(key, _)| key.clone()),
    );
    crate::config::strip_delivered_env(
        &mut env,
        &standing,
        &instruction.env.process_strip_env_prefixes,
        &instruction.env.preset_strip_env_prefixes,
    );

    // Clean-room: the layer stack IS the child env — daemon inherited env
    // as the base, layers merged over it.
    let mut cmd = CommandBuilder::new(&plan.cmd);
    cmd.args(&plan.args);
    cmd.env_clear();
    for (key, value) in &env {
        cmd.env(key, value);
    }

    // Last pairs win; secrets never enter the expansion or hook base.
    for reference in &instruction.secrets {
        cmd.env(&reference.env, secrets[&reference.key()].as_str());
    }
    drop(secrets);
    if let Some(dir) = plan.cwd.as_deref() {
        cmd.cwd(dir);
    }

    // The spawn stage: the exec window opens — the pty, the separator,
    // the child, the adoption, the check's proof beginning.
    if let Some(emitter) = progress {
        emitter.waiting_spawn();
    }
    let (rows, cols) = {
        // The summon-time inheritance: the process's OWN stored geometry
        // (the watchable the resize verb writes) — a process that has
        // never been resized inherits the layered `[server]` boot
        // default it was seeded with; mixed geometries stay per-process.
        let geometry = meta.geometry.borrow();
        (geometry.rows, geometry.cols)
    };
    let pair = crate::supervisor::pty_alloc::openpty_with_retry(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    })
    .context(PtyOpenSnafu)?;

    // Allocate input descriptors before exec: a failed clone cannot
    // strand a live child. The feed may block independently of Ctrl-C.
    let interrupt = master_input(&*pair.master).context(WriterSnafu)?;

    // THE CHILD'S STDIN, THREE SHAPES. A process reads the PTY slave,
    // a hook's piped stdout riding the master ahead of the watcher's
    // stop byte; so does a task while no hook pipes into it — the
    // executor's keystrokes arrive through the master. A task whose
    // LAST startup hook pipes its stdin gets a real PIPE instead:
    // exactly the hook's bytes, then EOF (ruled — the task's stdin is
    // closed behind the redirected value). Nothing typed joins them,
    // the line discipline echoes nothing, and no canonical line cap
    // trims them. The executor's channel is dropped undrained.
    let piped = input.is_some() && stdin_bytes.is_some();
    let pipe = if piped {
        input = None;
        stdin_bytes.take()
    } else {
        None
    };
    let feed = (stdin_bytes.is_some() || input.is_some())
        .then(|| master_input(&*pair.master))
        .transpose()
        .context(WriterSnafu)?;
    write_separator(meta, instruction, attempt, reason);

    let (mut child, pipe) = if piped {
        let (child, stdin) =
            crate::supervisor::pty_alloc::exec_with_piped_stdin(&*pair.master, &cmd).context(
                ExecSnafu {
                    cmd: plan.cmd.clone(),
                },
            )?;
        (child, pipe.map(|bytes| (stdin, bytes)))
    } else {
        (
            crate::supervisor::pty_alloc::exec_with_retry(&*pair.slave, &cmd).context(
                ExecSnafu {
                    cmd: plan.cmd.clone(),
                },
            )?,
            None,
        )
    };
    let pid = child
        .process_id()
        .expect("a spawned child always has a pid");

    // The pump owns a reader clone; the handle's master keeps resize
    // rights. THE CHILD IS ALIVE from here: a reader that finally
    // refuses must reap it, not orphan it — the abandoned law (group
    // SIGKILL, reaped, the corpse records spawn_failed with no stray
    // behind it).
    let reader = match crate::supervisor::pty_alloc::reader_with_retry(&*pair.master) {
        Ok(reader) => reader,
        Err(error) => {
            crate::util::signal::signal_group(pid, libc::SIGKILL);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while std::time::Instant::now() < deadline {
                match child.try_wait() {
                    Ok(Some(_)) => break, // reaped
                    Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
                    Err(_) => break,
                }
            }
            return Err(error).context(PtyOpenSnafu);
        }
    };

    if let Some((mut stdin, bytes)) = pipe {
        std::thread::Builder::new()
            .name(format!("stdin-feed-{name}"))
            .spawn(move || {
                // The hook's bytes, then EOF — the writer's drop. A
                // child that exits without reading ends this in EPIPE.
                let _ = stdin.write_all(&bytes);
            })
            .expect("the stdin feed thread spawns");
    } else if let Some(mut feed) = feed {
        std::thread::Builder::new()
            .name(format!("stdin-feed-{name}"))
            .spawn(move || {
                // A process's hook bytes ride the PTY first; a task's
                // queued exec input (EOF included) follows the PTY's
                // pace, however long it blocks.
                if let Some(bytes) = stdin_bytes
                    && feed.write_all(&bytes).is_err()
                {
                    return;
                }
                if let Some(mut input) = input {
                    while let Some(chunk) = input.blocking_recv() {
                        if feed.write_all(&chunk).is_err() {
                            break;
                        }
                    }
                }
            })
            .expect("the stdin feed thread spawns");
    }

    let mut pump = super::pump::start(
        name,
        reader,
        Arc::clone(meta),
        instruction.preserve_scrollback.then_some(attempt),
    );
    pump.interrupt = Some(interrupt);

    Ok(Raised {
        child,
        master: pair.master,
        pump,
        pid,
        on_healthy: super::hooks::HealthyHooks::capture(instruction, attempt, &plan, &base_env),
    })
}

/// The birth gate's predicate, pure over the reason and the two
/// arrays — the unit pins' subject and the raise's one decision. The
/// trigger is EXACTLY: `Spawn`/`Respawn` (the two births — a pin's
/// first raise and a banished node's re-summon) always speak;
/// `PresetSwap` always speaks too — the swap IS an era boundary (the
/// same-preset reject upstream means only a real change reaches this
/// raise, and the swap drive has already walked the OLD body's
/// `post_cleanup` — the arc: old ending, then new birth);
/// `ConfigApply` speaks only when the incoming body's `before_init`
/// differs from the birth capture's (an unchanged body re-rises
/// silent — the process re-runs its life without re-speaking its
/// init); every other voice — a manual restart, a revive, a
/// deps-retry, a file-change — NEVER speaks it, whatever the arrays
/// say.
pub(crate) fn before_init_speaks(
    reason: RaiseReason,
    incoming: &[crate::entity::LifecycleHook],
    birth: &[crate::entity::LifecycleHook],
) -> bool {
    match reason {
        RaiseReason::Spawn | RaiseReason::Respawn | RaiseReason::PresetSwap => true,
        RaiseReason::ConfigApply => incoming != birth,
        RaiseReason::ManualRestart
        | RaiseReason::Revive
        | RaiseReason::DepsRetry
        | RaiseReason::FileChange => false,
    }
}

/// The daemon's base env — the expansion's base layer, read the same
/// way by every consumer (the spawn plan, the hook walks, the file
/// watcher). THE INHERITED ENVIRONMENT, VERBATIM (121: the OPENING
/// owns `PWD` before any expansion, so no launcher environment turns
/// a config's `$PWD` into a lie and no inherited value survives the
/// opening's write; `DAEMON_PWD` — the real directory — is the
/// addressable twin), THEN THE SERVER LAYER (122): the cell's
/// `env_files` and `env` fold ABOVE the inherited environment and
/// BENEATH every process layer, resolved FRESH at every call — no
/// caching (a config apply or a server-file hot reload moves the
/// layer; the next walk reads the new bytes). The walk's failure is
/// the CALLER's posture: the raise refuses the attempt
/// (`EnvFileSnafu`, the attempt's `spawn failed`), an ending speaks
/// its own ending, the watcher warns and keeps its set — never the
/// daemon.
pub(super) fn daemon_env() -> Result<BTreeMap<String, String>, SpawnError> {
    let inherited: BTreeMap<String, String> = std::env::vars().collect();
    match crate::config::current_server_layer() {
        Some(layer) => crate::config::resolve_server_layer(
            &layer,
            &inherited,
            std::env::current_dir().ok().as_deref(),
        ),
        None => Ok(inherited),
    }
}

/// THE OPENING (121, rules 2 and 3) — the chain's first stroke, every
/// walk's, before any layer resolves: `PWD` is the declaring config
/// file's directory (the instruction's `config_dir`; presets and
/// hooks are inline, per-file vocabulary — the seat is one per
/// instruction), `DAEMON_PWD` the daemon's own working directory.
/// THE `PWD` IS WRITTEN BY THE WALK AND READ BY IT: this write
/// OVERWRITES any inherited value (the base handed in may carry a
/// shell's stale export — the opening owns the variable), and `cwd`
/// — the next stroke — expands against it. `DAEMON_PWD` rides beside
/// it in every walk, delivered to every child and hook; a failed read
/// of the daemon's directory injects no `DAEMON_PWD` — a field naming
/// it refuses `MissingVar`, the standing law for an absent variable.
pub(super) fn open_env_chain(
    agg: &mut BTreeMap<String, String>,
    config_dir: &Path,
    daemon_cwd: Option<&Path>,
) {
    agg.insert(
        String::from("PWD"),
        config_dir.to_string_lossy().into_owned(),
    );
    if let Some(dir) = daemon_cwd {
        agg.insert(
            String::from("DAEMON_PWD"),
            dir.to_string_lossy().into_owned(),
        );
    }
}

/// The per-attempt spawn plan: every launcher field expanded and every
/// path anchored. The instruction keeps the config's vocabulary (the
/// wire speaks it); THIS is what actually execs. The env files'
/// PARSED contents ride along — the child-env merge reuses them (one
/// read per attempt, so the expansion env and the child env can never
/// disagree about a file that changed mid-raise).
#[derive(Debug)]
pub(super) struct SpawnPlan {
    pub(super) cmd: String,
    pub(super) args: Vec<String>,
    pub(super) cwd: Option<PathBuf>,
    pub(super) process_file: BTreeMap<String, String>,
    /// The process env map, values EXPANDED (the child receives the
    /// resolved strings, not the `$VAR` forms).
    pub(super) process_env: BTreeMap<String, String>,
    pub(super) preset_file: BTreeMap<String, String>,
    /// The preset env map, values EXPANDED.
    pub(super) preset_env: BTreeMap<String, String>,
}

/// Expand the launcher fields. THE ENV-RESOLVING LAW (120/121/122) —
/// the walk, keyed on the instruction's shape flag; the BASE handed in
/// is the daemon's own (the inherited environment, then THE SERVER
/// LAYER folded — 122's rung, resolved fresh per walk above it and
/// beneath every process layer):
///
/// **Law 1 (the shorthand)** — `open the chain (PWD = the config dir,
/// DAEMON_PWD = the daemon's) --> expand process "cwd" --> expand
/// process "env_files" --> load process "env_files" (expand then
/// load, in declaration order, one at a time) --> expand process
/// "env" map --> load process "env" map --> expand "cmd" --> expand
/// "args" --> expand "watches"`.
///
/// **Law 3 (explicit presets)** — `open the chain --> expand process
/// "env_files" --> load process "env_files" --> expand process "env"
/// map --> load process "env" map --> expand preset "cwd" --> expand
/// preset "env_files" --> load preset "env_files" --> expand preset
/// "env" map --> load preset "env" map --> expand "cmd" --> expand
/// "args" --> expand "watches"`. (122, rule 4 FALLEN: the process
/// file list rides BOTH shapes again — its relative entries anchor
/// at the `PWD` the second stroke wrote, the declaring file's
/// directory.)
///
/// The `cwd` is a STEP, never an on-demand anchor (Delta 1): it
/// expands at the HEAD of its layer — the shorthand's against the
/// daemon env and the opening, a preset's against the daemon env ⊕
/// the opening ⊕ the process map — so a `cwd` naming a variable its
/// OWN layers define refuses `MissingVar { field: "cwd" }` (the
/// CUTOFF). When declared, the step rewrites `PWD` (Delta 2) — every
/// later layer and field's `$PWD` names the child's own directory;
/// `cwd: $PWD/...` itself reads the OPENING's `PWD` (the config dir —
/// the rewrite follows the expansion), and `cwd: $DAEMON_PWD/...`
/// names the daemon's (121: the chain's own variables). The layers
/// load IN ORDER, each entry's path expanding before its contents
/// join — a file cannot feed its own path; the maps' values expand
/// SEQUENTIALLY in declaration order; values are taken as-is — no
/// recursive expansion; relative results anchor against the config
/// dir after expansion (a relative env file against the `PWD` the
/// chain holds at the entry's position). THE FALLBACK (121, rule 4):
/// a layer WITHOUT a declared `cwd` runs where the `PWD` it left in
/// the agg points — the opening's (the config dir) unless an earlier
/// layer's own `PWD` write moved it; the plan's `cwd` is that
/// EFFECTIVE directory, the declared resolution ruling over any
/// later map write (the layer's truth: the directory AND the
/// delivered `PWD` are the declared one's — a later layer's `PWD`
/// feeds expansions only). [`spawn_plan_with`] over an explicit
/// daemon env — the pure core, unit-testable without touching the
/// process's own environment. `daemon_cwd` is the daemon's own
/// directory — the `DAEMON_PWD` the opening writes (`None`: a failed
/// read, no `DAEMON_PWD`, a naming field refuses).
pub(super) fn spawn_plan_with(
    instruction: &ProcessInstruction,
    mut agg: BTreeMap<String, String>,
    daemon_cwd: Option<&Path>,
) -> Result<SpawnPlan, SpawnError> {
    let anchor = |field: &'static str,
                  raw: &str,
                  env: &BTreeMap<String, String>|
     -> Result<PathBuf, SpawnError> {
        expand_and_anchor(field, raw, env, &instruction.config_dir)
    };

    // THE OPENING (121): the chain's own variables join first — `PWD`
    // is the declaring config's directory, `DAEMON_PWD` the daemon's.
    // THE SERVER LAYER IS ALREADY IN THE BASE (122: `daemon_env()`
    // folded it; the second stroke's `PWD` rewrite sits above it).
    open_env_chain(&mut agg, &instruction.config_dir, daemon_cwd);

    // The env-file anchor: the `PWD` the chain holds at the entry's
    // own position — the cwd step's RESOLUTION when declared, else the
    // opening's (or an earlier layer's own `PWD` write).
    let env_anchor = |raw: &Path, env: &BTreeMap<String, String>| -> Result<PathBuf, SpawnError> {
        anchor_env_file("env file", raw, env, &instruction.config_dir)
    };

    // Law 3's head (122, rule 4 FALLEN): under explicit presets the
    // process layers open the walk — the FILES then the map (rule 2's
    // letter, files before maps), the files' relative entries anchored
    // at the `PWD` the second stroke wrote (the declaring file's
    // directory: the process layer has no `cwd` of its own under
    // presets — one law for both shapes, no special case). The preset's
    // `cwd` expands against the map next.
    let early_process_file = if instruction.implicit_default {
        None
    } else {
        Some(load_env_layer(
            &instruction.env.process_env_files,
            &mut agg,
            &env_anchor,
        )?)
    };
    let early_process_env = if instruction.implicit_default {
        None
    } else {
        Some(expand_env_map(&instruction.env.process_env, &mut agg)?)
    };

    // THE CWD STEP (Delta 1, the law's first step of its layer): the
    // shorthand's `cwd` expands against the daemon env and the
    // opening; a preset's against the daemon env ⊕ the opening ⊕ the
    // process map. When declared it rewrites `PWD` (Delta 2) — `$PWD`
    // in every later layer and field speaks the child's directory.
    let cwd = instruction
        .cwd
        .as_deref()
        .map(|raw| anchor("cwd", &raw.to_string_lossy(), &agg))
        .transpose()?;
    if let Some(dir) = cwd.as_deref() {
        agg.insert(String::from("PWD"), dir.to_string_lossy().into_owned());
    }

    // The env layers load in merge order — the process files and map
    // the shorthand's (already loaded above under presets, files
    // before the map), then the preset layers. The MAPS' values expand
    // SEQUENTIALLY in declaration order (the shell-mimic law): each
    // value sees the agg as of its own position, so `DEF: "$ABC/456"`
    // resolves against ABC's value and a later entry referencing DEF
    // gets the EXPANDED one.
    let process_file = match early_process_file {
        Some(loaded) => loaded,
        None => load_env_layer(&instruction.env.process_env_files, &mut agg, &env_anchor)?,
    };
    let process_env = match early_process_env {
        Some(loaded) => loaded,
        None => expand_env_map(&instruction.env.process_env, &mut agg)?,
    };
    let preset_file = load_env_layer(&instruction.env.preset_env_files, &mut agg, &env_anchor)?;
    let preset_env = expand_env_map(&instruction.env.preset_env, &mut agg)?;

    // THE EFFECTIVE CWD (121, rule 4): a DECLARED `cwd` is its
    // layer's truth — the directory AND the delivered `PWD` are its
    // resolved value, whatever a later layer's own `PWD` write fed
    // the expansions. UNDECLARED: the `PWD` the chain holds once this
    // layer's files and map have loaded — the moment before `cmd` and
    // `args` expand — whoever wrote it: the opening, an earlier cwd
    // step, or the layer's own `PWD` write.
    let cwd = cwd.or_else(|| agg.get("PWD").map(PathBuf::from));

    // The launcher fields expand LAST — against the child's own env.
    Ok(SpawnPlan {
        cmd: expand_field("cmd", &instruction.cmd, &agg)?,
        args: instruction
            .args
            .iter()
            .enumerate()
            .map(|(index, arg)| expand_field(field_of_args(index), arg, &agg))
            .collect::<Result<Vec<_>, _>>()?,
        cwd,
        process_file,
        process_env,
        preset_file,
        preset_env,
    })
}

/// The spawn separator (the RAISE edge): a dimmed boundary line fed
/// through the NORMAL screen path in one message (parse + fan-out —
/// the pump's contract), so every SSE client receives it with zero
/// protocol changes and the no-gaps rule holds for banners too. The
/// screen itself is never reset. The DEATH edge is
/// [`write_death_banner`] — the daemon talks at both ends of an attempt,
/// never inside one.
fn write_separator(
    meta: &ProcessMetadata,
    instruction: &ProcessInstruction,
    attempt: u32,
    reason: RaiseReason,
) {
    let mut line = meta.banner_line_for(
        &instruction.preset,
        &format!("spawn #{attempt} ({})", reason.as_str()),
    );
    if instruction.clear_on_start {
        // Ghostty ED 22 scrolls through the last written row. Home and
        // emit the banner in the same message for live subscribers.
        line.insert_str(0, "\x1b[22J\x1b[H");
    }
    meta.screen.banner(line);
}

/// The spawn-failure banner: spoken on the eager screen for every
/// non-hook, non-abandoned failure (`MissingVar`, `EnvFile`,
/// `WorkingDir`, `PtyOpen`, `Exec`, `Writer`, `Secret`), so
/// `dump`/TUI never shows a silent blank pane beside `crashed — spawn
/// failed`. Hook failures (`BeforeInit`, `PreSpawn`) speak their own
/// banners and never reach here; `LastDeath` stays untouched
/// (witnessed deaths only).
fn write_spawn_failed_banner(
    meta: &Arc<ProcessMetadata>,
    attempt: u32,
    reason: RaiseReason,
    err: &SpawnError,
) {
    meta.write_banner(&format!(
        "spawn #{attempt} ({}) failed ({err})",
        reason.as_str()
    ));
}

/// The death banner: the daemon's closing edge for an attempt
/// it WITNESSED ending. Same dim line, same feed path, same message —
/// `attach` and the TUI see it with zero protocol change. The caller
/// owns the ordering — the pump is JOINED first, so the banner lands
/// after the last child byte. A restart or swap that reaches its raise
/// uses the raise banner alone. If its gate refuses after retirement,
/// the walk owns the ending and records `deps-failed`. The banner's twin
/// record — [`LastDeath`] on the metadata — is written by this same
/// stroke, so the summary row's `last death` fact is the banner the
/// operator saw, never a rival telling.
pub(super) fn write_death_banner(meta: &Arc<ProcessMetadata>, attempt: u32, reason: DeathReason) {
    *meta.last_death.lock() = Some(LastDeath { attempt, reason });
    meta.write_banner(&reason.body(attempt));
}

#[cfg(test)]
mod tests;
