//! The spawner (§4): one call = one attempt. Resolves the env layers fresh
//! (§10 — files re-read every attempt), builds the `CommandBuilder` (cwd,
//! clean-room env, TERM default), opens the pty at the screen's geometry,
//! speaks the §4 daemon banners — the RAISE edge before exec, and (21.1)
//! the DEATH edge for the endings the watcher witnesses, through
//! [`write_death_banner`] (the screen itself is never reset) — and hands
//! the watcher its `Adopt` payload. The caller — the grimoire's summon
//! path — owns state claims; this module is mechanics only.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use portable_pty::CommandBuilder;
use portable_pty::MasterPty;
use portable_pty::PtySize;
use portable_pty::native_pty_system;
use snafu::ResultExt;

use crate::config::ParsedEnvLayers;
use crate::config::read_env_file;
use crate::config::resolve_env;
use crate::entity::AttemptPump;
use crate::entity::CrashReason;
use crate::entity::ProcessInstruction;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;
use crate::error::spawn::EnvFileSnafu;
use crate::error::spawn::ExecSnafu;
use crate::error::spawn::PtyOpenSnafu;
use crate::error::spawn::SpawnError;
use crate::error::spawn::WorkingDirSnafu;
use crate::util::time::iso8601_utc;
use jiff::Timestamp;

/// Why this attempt exists — the §4 separator's action reason. v1 summons
/// are always [`RaiseReason::Spawn`]; the rest arrive with the pin verbs
/// (phase 10).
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
}

impl RaiseReason {
    /// The separator's reason token (§4 example: `spawn | respawn |
    /// manual-restart | preset-swap | revive`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Spawn => "spawn",
            Self::Respawn => "respawn",
            Self::ManualRestart => "manual-restart",
            Self::PresetSwap => "preset-swap",
            Self::Revive => "revive",
        }
    }
}

/// Why this attempt ENDED — the §4 death banner's closing edge (21.1).
/// The daemon witnesses every ending and speaks the FAMILY, not the
/// syscall: a self-exit carries its crash verdict in the shared
/// [`CrashReason`] vocabulary (the same words the status tree and the
/// monitor strip speak); a kill-owned ending is the §8 unpin family —
/// the last holder's drop AND the prune cascade's released deps arrive
/// at the watcher as the same `Kill` event, so one token speaks for
/// both (an unpin is what took the closure down either way).
pub(super) enum DeathReason {
    /// The watcher's death poll reaped a self-exit.
    Crashed(CrashReason),
    /// The kill ladder owned the ending (unpin drop / pruned dep).
    Unpin,
}

impl DeathReason {
    /// The banner body — `crashed #N (exited (code 7))` /
    /// `stopped #N (unpin)`. Pure, so the vocabulary stays unit-tested
    /// beside [`RaiseReason::as_str`]'s.
    fn body(&self, attempt: u32) -> String {
        match self {
            Self::Crashed(reason) => format!("crashed #{attempt} ({})", reason.as_text()),
            Self::Unpin => format!("stopped #{attempt} (unpin)"),
        }
    }
}

/// One completed raise: everything the summon path wires together — the
/// child the watcher adopts, the master the handle owns (its writer is
/// never taken — dropping a taken one injects EOT into the tty, §16),
/// the pump ticket already feeding the screen, and the pid for §11
/// reporting.
pub struct Raised {
    pub child: Box<dyn portable_pty::Child + Send>,
    pub master: Box<dyn MasterPty + Send>,
    pub pump: AttemptPump,
    pub pid: u32,
}

/// Raise one attempt of `instruction` into `meta`'s screen. The separator
/// lands BEFORE the pump starts (§16: the spawner writes separators only
/// before the pump exists), so ordering on the screen is exact.
///
/// stdin is the pty slave — portable-pty wires it and offers no override
/// (amended §4: the crate has no stdin knob, and the daemon never takes the
/// master writer, so no input can ever reach a child; a child that reads
/// stdin blocks forever instead of seeing EOF).
pub fn raise(
    name: &ProcessName,
    meta: &Arc<ProcessMetadata>,
    instruction: &ProcessInstruction,
    attempt: u32,
    reason: RaiseReason,
) -> Result<Raised, SpawnError> {
    // cwd is validated HERE, at attempt time (agreed semantics: a
    // directory that appears later works; a typo surfaces as SpawnFailed).
    // portable-pty would silently fall back to $HOME for a missing dir —
    // never acceptable for a supervisor.
    if let Some(dir) = instruction.cwd.as_deref().filter(|dir| !dir.is_dir()) {
        return WorkingDirSnafu {
            path: dir.to_path_buf(),
        }
        .fail();
    }

    let env = resolve_attempt_env(instruction)?;

    // Clean-room: §1's layer stack IS the child env — daemon inherited env
    // as the base, layers merged over it. TERM defaults only when the
    // merged env says nothing (§4); children think they're interactive.
    let mut cmd = CommandBuilder::new(&instruction.cmd);
    cmd.args(&instruction.args);
    cmd.env_clear();
    for (key, value) in &env {
        cmd.env(key, value);
    }
    if !env.contains_key("TERM") {
        cmd.env("TERM", "xterm-256color");
    }
    if let Some(dir) = instruction.cwd.as_deref() {
        cmd.cwd(dir);
    }

    let (rows, cols) = {
        let screen = meta.screen.lock();
        let (rows, cols) = screen.screen().size();
        (rows.get(), cols.get())
    };
    let pair = native_pty_system()
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .context(PtyOpenSnafu)?;

    write_separator(meta, attempt, reason);

    let child = pair.slave.spawn_command(cmd).context(ExecSnafu {
        cmd: instruction.cmd.clone(),
    })?;
    let pid = child
        .process_id()
        .expect("a spawned child always has a pid");

    // The pump owns a reader clone; the handle's master keeps resize rights.
    let reader = pair.master.try_clone_reader().context(PtyOpenSnafu)?;

    // §1: no input path, ever. The master writer is NEVER taken — and
    // this is load-bearing, not an omission: portable-pty's
    // `UnixMasterWriter::drop` injects `\n` + VEOF (Ctrl-D) into the tty,
    // so taking-and-dropping a writer would hand every child a synthetic
    // blank line + EOF on stdin (a shell would exit on it). Never taking
    // one means no write handle exists at all; the master keeps its own
    // fd for resize rights + the teardown SIGHUP (§4/§16).

    let pump = super::pump::start(name, reader, Arc::clone(meta));

    Ok(Raised {
        child,
        master: pair.master,
        pump,
        pid,
    })
}

/// §10: the four raw layers resolved fresh — env_files re-read from disk
/// NOW, merged over the daemon's current inherited env.
fn resolve_attempt_env(
    instruction: &ProcessInstruction,
) -> Result<BTreeMap<String, String>, SpawnError> {
    let layers = &instruction.env;
    let process_file = read_env_file_opt(layers.process_env_file.as_deref())?;
    let preset_file = read_env_file_opt(layers.preset_env_file.as_deref())?;
    let daemon_env: BTreeMap<String, String> = std::env::vars().collect();
    Ok(resolve_env(
        &ParsedEnvLayers {
            process_file,
            process_env: layers.process_env.clone(),
            preset_file,
            preset_env: layers.preset_env.clone(),
        },
        &daemon_env,
    ))
}

fn read_env_file_opt(path: Option<&Path>) -> Result<BTreeMap<String, String>, SpawnError> {
    let Some(path) = path else {
        return Ok(BTreeMap::new());
    };
    read_env_file(path).context(EnvFileSnafu {
        path: path.to_path_buf(),
    })
}

/// The §4 spawn separator (the RAISE edge): a dimmed boundary line fed
/// through the NORMAL parser path under one lock hold (feed + broadcast
/// — the pump's contract), so every SSE client receives it with zero
/// protocol changes and the no-gaps rule holds for banners too. The
/// screen itself is never reset. The DEATH edge (21.1) is
/// [`write_death_banner`] — the daemon talks at both ends of an attempt,
/// never inside one.
fn write_separator(meta: &Arc<ProcessMetadata>, attempt: u32, reason: RaiseReason) {
    write_banner(meta, &format!("spawn #{attempt} ({})", reason.as_str()));
}

/// The §4 death banner (21.1): the daemon's closing edge for an attempt
/// it WITNESSED ending. Same dim line, same feed path, same lock hold —
/// `attach` and the TUI see it with zero protocol change. The caller
/// owns the ordering — the pump is JOINED first, so the banner lands
/// after the last child byte — and the two sites partition every death
/// ([`crate::supervisor::watcher`]'s `detect_death` speaks the
/// self-exits, its `Kill` arm the kill-owned endings), so exactly ONE
/// banner lands per death. A `Retire` (restart/preset-swap) writes
/// NOTHING here: the fresh attempt's raise banner is the boundary, and
/// two daemon lines back-to-back is noise.
pub(super) fn write_death_banner(meta: &Arc<ProcessMetadata>, attempt: u32, reason: DeathReason) {
    write_banner(meta, &reason.body(attempt));
}

/// The daemon's banner voice: the dim boundary line at the edges of an
/// attempt, spoken through the screen + fanout under one lock hold.
fn write_banner(meta: &Arc<ProcessMetadata>, body: &str) {
    let line = format!(
        "\x1b[2m─── {} · necroproc · {body} ───\x1b[0m\r\n",
        iso8601_utc(Timestamp::now()),
    );
    let mut screen = meta.screen.lock();
    screen.process(line.as_bytes());
    let _ = meta
        .output_tx
        .send(crate::entity::OutputChunk::from(line.into_bytes()));
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;
    use std::time::Instant;

    use super::DeathReason;
    use super::RaiseReason;
    use super::raise;
    use crate::entity::CrashReason;
    use crate::entity::EnvLayers;
    use crate::entity::PresetName;
    use crate::entity::ProcessInstruction;
    use crate::entity::ProcessMetadata;
    use crate::entity::ProcessName;

    const NAME: &str = "testling";

    fn instruction(cmd: &str, args: &[&str]) -> ProcessInstruction {
        ProcessInstruction {
            process: ProcessName::new(NAME),
            preset: PresetName::new("default"),
            cmd: cmd.to_string(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            cwd: None,
            env: EnvLayers {
                process_env_file: None,
                process_env: Default::default(),
                preset_env_file: None,
                preset_env: Default::default(),
            },
            depends_on: Vec::new(),
            stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
        }
    }

    fn metadata() -> Arc<ProcessMetadata> {
        let mut presets = HashMap::new();
        presets.insert(
            PresetName::new("default"),
            instruction("/usr/bin/true", &[]),
        );
        Arc::new(ProcessMetadata::new(
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            1000,
        ))
    }

    /// Wait until the predicate holds or the deadline passes.
    fn wait_for(mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if predicate() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("predicate never held within 3s");
    }

    #[test]
    fn a_raised_attempt_feeds_the_separator_then_the_child_output() {
        let meta = metadata();
        let instruction = instruction("/bin/sh", &["-c", "echo born; sleep 0.3"]);
        let raised = raise(
            &ProcessName::new(NAME),
            &meta,
            &instruction,
            1,
            RaiseReason::Spawn,
        )
        .expect("the attempt rises");

        assert_eq!(
            raised.pid,
            raised.child.process_id().expect("pid"),
            "pid travels"
        );
        wait_for(|| {
            let text = meta.screen.lock().screen().contents();
            text.contains("spawn #1") && text.contains("born")
        });

        // The separator precedes the child's output on the screen.
        let text = meta.screen.lock().screen().contents();
        let separator = text.find("spawn #1").expect("separator on screen");
        let output = text.find("born").expect("child output on screen");
        assert!(separator < output, "separator marks the attempt's start");

        drop(raised);
    }

    #[test]
    fn a_missing_cwd_is_a_working_dir_error_not_a_silent_home_spawn() {
        let meta = metadata();
        let mut instruction = instruction("/usr/bin/true", &[]);
        instruction.cwd = Some(PathBuf::from("/definitely/not/a/place"));
        let err = match raise(
            &ProcessName::new(NAME),
            &meta,
            &instruction,
            1,
            RaiseReason::Spawn,
        ) {
            Err(err) => err,
            Ok(_) => panic!("missing cwd must fail the attempt"),
        };
        assert!(
            matches!(err, crate::error::spawn::SpawnError::WorkingDir { .. }),
            "{err:?}"
        );
        assert!(err.to_string().contains("/definitely/not/a/place"), "{err}");
    }

    #[test]
    fn an_existing_cwd_is_honored_by_the_child() {
        let meta = metadata();
        // Physical path: /bin/pwd prints through symlinks, and on macOS
        // `std::env::temp_dir` sits under the /var → /private/var one.
        let tmp = std::env::temp_dir()
            .canonicalize()
            .expect("temp dir exists");
        let mut instruction = instruction("/bin/pwd", &[]);
        instruction.cwd = Some(tmp.clone());
        let raised = raise(
            &ProcessName::new(NAME),
            &meta,
            &instruction,
            1,
            RaiseReason::Spawn,
        )
        .expect("the attempt rises");
        wait_for(|| {
            meta.screen
                .lock()
                .screen()
                .contents()
                .contains(tmp.to_string_lossy().as_ref())
        });
        drop(raised);
    }

    #[test]
    fn an_unreadable_env_file_fails_the_attempt() {
        let meta = metadata();
        let mut instruction = instruction("/usr/bin/true", &[]);
        instruction.env.process_env_file = Some(PathBuf::from("/definitely/not/an/env/file"));
        let err = match raise(
            &ProcessName::new(NAME),
            &meta,
            &instruction,
            1,
            RaiseReason::Spawn,
        ) {
            Err(err) => err,
            Ok(_) => panic!("missing env_file must fail the attempt"),
        };
        assert!(
            matches!(err, crate::error::spawn::SpawnError::EnvFile { .. }),
            "{err:?}"
        );
    }

    #[test]
    fn reasons_render_as_the_separator_tokens() {
        assert_eq!(RaiseReason::Spawn.as_str(), "spawn");
        assert_eq!(RaiseReason::Respawn.as_str(), "respawn");
        assert_eq!(RaiseReason::ManualRestart.as_str(), "manual-restart");
        assert_eq!(RaiseReason::PresetSwap.as_str(), "preset-swap");
        assert_eq!(RaiseReason::Revive.as_str(), "revive");
    }

    #[test]
    fn death_banners_speak_the_ending_in_the_shared_vocabulary() {
        // The self-exit's verdict is the SAME words the status tree and
        // the strip speak (`CrashReason::as_text`) — one vocabulary,
        // three surfaces now.
        assert_eq!(
            DeathReason::Crashed(CrashReason::Exited(Some(7))).body(3),
            "crashed #3 (exited (code 7))"
        );
        assert_eq!(
            DeathReason::Crashed(CrashReason::Exited(None)).body(2),
            "crashed #2 (killed by signal)"
        );
        // The kill-owned ending is one token for the whole §8 unpin
        // family — the last holder's drop and the prune cascade's
        // released deps arrive as the same `Kill` event.
        assert_eq!(DeathReason::Unpin.body(1), "stopped #1 (unpin)");
    }

    #[test]
    fn attempt_numbers_appear_in_the_separator() {
        let meta = metadata();
        let instruction = instruction("/usr/bin/true", &[]);
        let raised = raise(
            &ProcessName::new(NAME),
            &meta,
            &instruction,
            3,
            RaiseReason::Respawn,
        )
        .expect("the attempt rises");
        wait_for(|| meta.screen.lock().screen().contents().contains("spawn #3"));
        drop(raised);
    }
}
