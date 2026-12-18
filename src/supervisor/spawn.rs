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
use std::os::fd::FromRawFd as _;

use crate::config::ParsedEnvLayers;
use crate::config::read_env_file;
use crate::config::resolve_env;
use crate::entity::AttemptPump;
use crate::entity::DeathReason;
use crate::entity::LastDeath;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::spawn::EnvFileSnafu;
use crate::error::spawn::ExecSnafu;
use crate::error::spawn::MissingVarSnafu;
use crate::error::spawn::PtyOpenSnafu;
use crate::error::spawn::SecretSnafu;
use crate::error::spawn::SpawnError;
use crate::error::spawn::WorkingDirSnafu;
use crate::error::spawn::WriterSnafu;

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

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
    /// an `env_files` entry (or a `watchs` entry) feeding the
    /// SELECTED preset of a RUNNING process was edited. ONE token for
    /// the whole watchable family — the separator does not
    /// distinguish which file kind tripped it. The retire ruling
    /// holds: the retiring attempt writes no death banner and records
    /// nothing in `LastDeath` — this raise banner IS the boundary.
    /// Screen content only: `RaiseReason` never rides the wire.
    FileChange,
}

impl RaiseReason {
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
/// child the watcher adopts, the master the handle owns, the master
/// WRITER when the pre-spawn walk bequeathed stdin bytes (held for the
/// attempt's whole life — its drop, at teardown, is the synthetic
/// `\n` + VEOF into the dying child: accepted), the pump ticket
/// already feeding the screen, and the pid for the summary.
pub struct Raised {
    pub child: Box<dyn portable_pty::Child + Send>,
    pub master: Box<dyn MasterPty + Send>,
    /// The taken master writer — `Some` only when the attempt's
    /// pre-spawn walk ended piping (`stdout_piped_to: stdin` past the
    /// last hook). Held, never written from here on (the feed thread
    /// rides its own duplicated fd); dropped when the handle's slot is
    /// replaced or the handle dies.
    pub writer: Option<Box<dyn std::io::Write + Send>>,
    pub pump: AttemptPump,
    pub pid: u32,
}

/// Raise one attempt of `instruction` into `meta`'s screen. The separator
/// lands BEFORE the pump starts (the spawner writes separators only
/// before the pump exists), so ordering on the screen is exact.
///
/// stdin is the pty slave — portable-pty wires it and offers no override
/// (the crate has no stdin knob). The daemon takes the master writer
/// only when a pre-spawn hook bequeathed stdin bytes (the injection,
/// below); otherwise no input can ever reach a child — a child that
/// reads stdin blocks forever instead of seeing EOF.
pub fn raise(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    attempt: u32,
    reason: RaiseReason,
    progress: Option<&crate::supervisor::progress::Emitter>,
) -> Result<Raised, SpawnError> {
    let result = raise_inner(name, meta, instruction, attempt, reason, progress);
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

    // THE VALIDATION READ (132): every declared secret is asked for
    // PRESENCE alone, before the birth gate — a name the keychain
    // does not hold refuses the attempt here, the secret named, and
    // NO hook speaks over it (no hook banner, no bequest: the raise
    // never happened). THE READ HOLDS NOTHING: `present` asks the
    // credential's wrapper — the value is not fetched where the
    // store can answer without it — and whatever the store fetched
    // to answer drops at the call's return, never reaching the raise.
    for reference in &instruction.secrets {
        crate::secret::present(&reference.name).context(SecretSnafu {
            name: reference.name.clone().into_boxed_str(),
        })?;
    }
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
    let (deltas, stdin_bytes) =
        super::hooks::run_pre_spawn(name, meta, instruction, &plan, attempt, &base_env)?;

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

    // Clean-room: the layer stack IS the child env — daemon inherited env
    // as the base, layers merged over it.
    let mut cmd = CommandBuilder::new(&plan.cmd);
    cmd.args(&plan.args);
    cmd.env_clear();
    for (key, value) in &env {
        cmd.env(key, value);
    }

    // THE SECRETS' STROKE (132): the LAST env pairs — read fresh from
    // the keychain and handed STRAIGHT to the builder, the value's
    // buffer living exactly this statement. The value enters no map
    // of ours — not the delivered env above, never the plan, the agg
    // or a hook's base — so it is never an expansion base (a field
    // naming the env var refused `MissingVar` long ago, the variable
    // named) and it WINS a duplicate silently (an `env_bequest` line,
    // a file value, a literal of the same name: the delta landed
    // above, the secret lands over it). NOTHING IS CACHED (ruled):
    // the keychain is asked afresh at every raise — a rotated value
    // is picked up with nothing to invalidate. The builder's own
    // copy — the one the exec hands the child — dies with the
    // builder at the raise's end; the heap the two buffers freed is
    // not scrubbed (the allocator's and the platform's, the accepted
    // caveat).
    for reference in &instruction.secrets {
        cmd.env(
            &reference.env,
            crate::secret::get(&reference.name).context(SecretSnafu {
                name: reference.name.clone().into_boxed_str(),
            })?,
        );
    }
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

    write_separator(meta, attempt, reason);

    let mut child =
        crate::supervisor::pty_alloc::exec_with_retry(&*pair.slave, &cmd).context(ExecSnafu {
            cmd: plan.cmd.clone(),
        })?;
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

    // THE INPUT LAW: no input path, ever — EXCEPT the bequest's own
    // injection. When and only when the pre-spawn walk ended piping,
    // the master writer is taken FOR THE FIRST TIME and held in
    // `Raised` for the attempt's whole life; a detached feed thread
    // writes the bytes through a DUPLICATE of the master fd, at the
    // tty's own backpressure (a child that never reads leaves the
    // bytes queued; the child's death — the slave side closing — is
    // what unblocks the feed, with an error the thread eats). Without
    // bytes the writer is never taken, and that stays load-bearing:
    // portable-pty's `UnixMasterWriter::drop` injects `\n` + VEOF
    // (Ctrl-D) into the tty, so a taken-and-dropped writer hands the
    // child a synthetic blank line + EOF. With bytes, that same drop
    // is the DESIGN: it fires at teardown, into a dying child —
    // accepted, recorded.
    let writer = match stdin_bytes {
        None => None,
        Some(bytes) => {
            let writer = pair.master.take_writer().context(WriterSnafu)?;
            // The feed's own handle: a duplicate of the master fd —
            // the real writer above keeps the injection duty (its
            // drop speaks `\n` + VEOF at teardown), the duplicate's
            // own close (the feed thread's end) speaks nothing.
            // SAFETY: `dup` on the live master fd (the trait names
            // it); failure is EMFILE-scale exhaustion and refuses the
            // attempt. The duplicated descriptor is owned by the
            // `File`, closed on drop — no leaks, no double-close.
            #[allow(unsafe_code)]
            let raw = pair
                .master
                .as_raw_fd()
                .expect("a pty master always names its fd");
            #[allow(unsafe_code)]
            let duped = unsafe { libc::dup(raw) };
            if duped < 0 {
                return Err(anyhow::Error::new(std::io::Error::last_os_error()))
                    .context(WriterSnafu);
            }
            #[allow(unsafe_code)]
            let feed = unsafe { std::fs::File::from(std::os::fd::OwnedFd::from_raw_fd(duped)) };
            std::thread::Builder::new()
                .name(format!("stdin-feed-{name}"))
                .spawn(move || {
                    let mut feed = feed;
                    let _ = feed.write_all(&bytes);
                })
                .expect("the stdin feed thread spawns");
            Some(writer)
        }
    };

    let pump = super::pump::start(name, reader, Arc::clone(meta));

    Ok(Raised {
        child,
        master: pair.master,
        writer,
        pump,
        pid,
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
fn before_init_speaks(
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

/// The path-expansion step the env layers share: expand a field
/// against the given agg, then anchor vs the config dir.
/// Expand one path-bearing field, then anchor the result against the
/// config dir — the shared path rule (launcher fields and hook layers
/// alike: a `$VAR` may hold a relative path; the config-dir rule spans
/// it).
pub(super) fn expand_and_anchor(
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
pub(super) fn anchor_env_file(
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

pub(super) type EnvFileAnchor<'a> =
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
pub(super) fn load_env_layer(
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
pub(super) fn expand_env_map(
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
pub(super) fn field_of_args(index: usize) -> &'static str {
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
pub(super) fn expand_field(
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
fn resolve_attempt_env(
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
fn filter_delivered_env(
    env: &mut BTreeMap<String, String>,
    layers: &crate::entity::EnvLayers,
    bequeathed: &[String],
) {
    if layers.process_env_filters.is_none() && layers.preset_env_filters.is_none() {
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
                .process_env_filters
                .as_ref()
                .is_some_and(|filters| filters.admits(name))
            || layers
                .preset_env_filters
                .as_ref()
                .is_some_and(|filters| filters.admits(name))
    });
}

/// The spawn separator (the RAISE edge): a dimmed boundary line fed
/// through the NORMAL screen path in one message (parse + fan-out —
/// the pump's contract), so every SSE client receives it with zero
/// protocol changes and the no-gaps rule holds for banners too. The
/// screen itself is never reset. The DEATH edge is
/// [`write_death_banner`] — the daemon talks at both ends of an attempt,
/// never inside one. The voice itself is [`ProcessMetadata::write_banner`]
/// (the screen is the metadata's, and so is the speech
/// onto it — the resize edge speaks through the same mouth).
fn write_separator(meta: &Arc<ProcessMetadata>, attempt: u32, reason: RaiseReason) {
    meta.write_banner(&format!("spawn #{attempt} ({})", reason.as_str()));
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
/// after the last child byte — and the two sites partition every death
/// ([`crate::supervisor::watcher`]'s `detect_death` speaks the
/// self-exits, its `Kill` arm the kill-owned endings), so exactly ONE
/// banner lands per death. A restart or a preset swap — a transition,
/// not a death — writes NOTHING here: the fresh attempt's raise banner
/// is the boundary, and two daemon lines back-to-back is noise. The
/// banner's twin
/// record — [`LastDeath`] on the metadata — is written by this same
/// stroke, so the summary row's `last death` fact is the banner the
/// operator saw, never a rival telling.
pub(super) fn write_death_banner(meta: &Arc<ProcessMetadata>, attempt: u32, reason: DeathReason) {
    *meta.last_death.lock() = Some(LastDeath { attempt, reason });
    meta.write_banner(&reason.body(attempt));
}

#[cfg(test)]
mod tests;
