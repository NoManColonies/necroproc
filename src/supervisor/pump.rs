//! The pump thread: one per spawn attempt, the screen's writer for
//! that attempt. It reads the PTY master in blocking mode and, per
//! chunk, hands the bytes to the screen's owning thread
//! (`crate::screen`) — ONE message carrying the chunk, which that
//! thread parses and then broadcasts, in that order — so the SSE
//! no-gaps subscription (a request on the same queue, taken in queue
//! order) can never see a chunk that is fed but not broadcast, or the
//! reverse.
//!
//! THE STALL LAW, KEPT ACROSS THE HAND-OFF: the hand-off is bounded.
//! A screen that falls behind blocks this thread's send exactly where
//! the inline parse used to slow it, so the child still sees its PTY
//! buffer fill and blocks on writes — never an unbounded queue, never
//! a dropped byte. A closed queue ends the feed like EOF. (Blocking
//! I/O stays confined to this thread and the screen's own; nothing
//! here touches the runtime.)

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use crate::entity::AttemptPump;
use crate::entity::ProcessMetadata;
use crate::entity::ProcessName;

/// Master-read chunk size. PTY traffic is keystrokes and line noise — 16 KiB
/// absorbs a burst (a `cat` of a big file) without pinning memory.
const CHUNK: usize = 16 * 1024;

/// Start the pump on a fresh master-reader clone. The thread runs until the
/// read side ends — EOF (`Ok(0)`) or the EIO hangup a pty master reports
/// when the slave side closes (Linux always; macOS after a master close) —
/// both normalized to a plain exit. Never parks: created at attempt start,
/// joined (bounded) by the watcher at teardown.
pub fn start(
    name: &ProcessName,
    reader: Box<dyn Read + Send>,
    meta: Arc<ProcessMetadata>,
    filtered_attempt: Option<u32>,
) -> AttemptPump {
    let label = format!("pump:{}", name.as_str());
    let done = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&done);
    let handle = std::thread::Builder::new()
        .name(label)
        .spawn(move || {
            pump(reader, &meta, filtered_attempt);
            if let Some(attempt) = filtered_attempt {
                meta.screen.finish_filtered(attempt);
            }
            // The ticket's termination proof: the very last act of the
            // thread (bounded teardown depends on it).
            flag.store(true, Ordering::Release);
        })
        .expect("spawn the pump thread");
    AttemptPump::new(handle, done)
}

fn pump(mut reader: Box<dyn Read + Send>, meta: &ProcessMetadata, filtered_attempt: Option<u32>) {
    let mut buf = vec![0u8; CHUNK];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break, // EOF: the child (and every slave holder) is gone
            Ok(n) => {
                // One message per chunk: the owning thread parses it,
                // then broadcasts it — same order, one queue. A
                // `Lagged` subscriber is fine — it rides the quiet
                // window (the ring pushes through, the body ends at
                // true quiet) on either output route.
                let bytes = buf[..n].to_vec();
                let sent = match filtered_attempt {
                    Some(attempt) => meta.screen.feed_filtered(attempt, bytes),
                    None => meta.screen.feed(bytes),
                };
                if !sent {
                    // The screen is gone: the feed ends like EOF.
                    break;
                }
            }
            // EIO on the master = the pty's hangup form of EOF.
            Err(err) if err.raw_os_error() == Some(libc::EIO) => break,
            Err(err) => {
                tracing::warn!(error = %err, "pump read failed; ending the attempt feed");
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;
    use std::time::Instant;

    use portable_pty::CommandBuilder;
    use portable_pty::PtySize;
    use portable_pty::native_pty_system;

    use super::start;
    use crate::entity::EnvLayers;
    use crate::entity::PresetName;
    use crate::entity::ProcessInstruction;
    use crate::entity::ProcessMetadata;
    use crate::entity::ProcessName;

    const NAME: &str = "testling";

    fn env_layers() -> EnvLayers {
        EnvLayers {
            process_env_files: Vec::new(),
            process_env: Default::default(),
            preset_env_files: Vec::new(),
            preset_env: Default::default(),
            process_env_whitelist: None,
            preset_env_whitelist: None,
            process_strip_env_prefixes: Vec::new(),
            preset_strip_env_prefixes: Vec::new(),
        }
    }

    /// Metadata wired to a REAL pty with a REAL child on the slave — the
    /// exact daemon shape (output flows child → slave → master read), so
    /// the pump exercises the true feed and end-of-feed paths (EOF/EIO).
    /// The receiver comes back pre-subscribed (a subscription after the
    /// pump starts would drop the early chunks), the pump ticket for the
    /// bounded join. The original master box is dropped — the clones keep
    /// the pty alive, mirroring the daemon's handle/pump fd split.
    fn pump_fixture(
        script: &str,
    ) -> (
        Arc<ProcessMetadata>,
        tokio::sync::broadcast::Receiver<crate::entity::OutputChunk>,
        crate::entity::AttemptPump,
    ) {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");
        let mut presets = HashMap::new();
        presets.insert(
            PresetName::new("default"),
            ProcessInstruction {
                process: ProcessName::new(NAME),
                preset: PresetName::new("default"),
                implicit_default: true,
                summary: None,
                description: None,
                cmd: "/bin/sh".to_string(),
                args: Vec::new(),
                cwd: None,
                config_dir: PathBuf::new(),
                env: env_layers(),
                depends_on: Vec::new(),
                deferred: false,
                stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
                conflict_with: Vec::new(),
                clear_on_start: false,
                preserve_scrollback: false,
                snapshot_file: None,
                pre_spawn: Vec::new(),
                postmortem: Vec::new(),
                before_init: Vec::new(),
                post_cleanup: Vec::new(),
                on_restart: Vec::new(),
                on_healthy: Vec::new(),
                secrets: Vec::new(),
                check: None,
                seals: Vec::new(),
                watches: crate::entity::WatchLayers::default(),
            },
        );
        let meta = Arc::new(ProcessMetadata::new(
            &ProcessName::new(NAME),
            presets,
            PresetName::new("default"),
            PresetName::new("default"),
            false,
            std::num::NonZeroU16::new(24).unwrap(),
            std::num::NonZeroU16::new(80).unwrap(),
            crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        ));
        // Subscribe BEFORE the pump exists: a broadcast with zero
        // subscribers drops its sends.
        let rx = meta.output_tx.subscribe();
        let reader = pair.master.try_clone_reader().expect("clone the reader");

        // The child writes, then lingers briefly — the drain window makes
        // data arrival deterministic before the exit's EOF/EIO (the macOS
        // post-exit read quirk discards residue, so never race an instant
        // exit against the pump). The pump starts BEFORE anyone waits —
        // production order: the pty slave's close blocks on output drain
        // (BSD ttylclose), so a master reader must be consuming while the
        // child lives and exits.
        let mut cmd = CommandBuilder::new("/bin/sh");
        cmd.args(["-c", &format!("{script}; sleep 0.3")]);
        let mut child = pair.slave.spawn_command(cmd).expect("spawn the child");
        let pump = start(&ProcessName::new(NAME), reader, Arc::clone(&meta), None);
        // The daemon-side fds go NOW — exactly where production's raise()
        // ends (the slave MUST NOT be held past this point: the child is
        // the only slave holder, so its death is what EOFs the master and
        // ends the feed; the pump is already consuming per the ttylclose
        // note above).
        drop(pair);
        child.wait().expect("child exits");
        (meta, rx, pump)
    }

    /// Wait until the predicate holds or the deadline passes — the pump is
    /// asynchronous by design; tests poll observable state.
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
    fn the_feed_ends_when_the_child_dies() {
        let (meta, mut rx, pump) = pump_fixture("echo last words");

        wait_for(|| meta.screen_text().contains("last words"));
        // The child is reaped; no slave holder remains (the fixture drops
        // `pair` exactly where production's raise() ends) — the master
        // read must EOF and the feed must end ON ITS OWN.
        wait_for(|| pump.finished());
        pump.join_bounded(Duration::from_secs(1));
        let mut streamed = Vec::new();
        while let Ok(chunk) = rx.try_recv() {
            streamed.extend_from_slice(chunk.as_slice());
        }
        assert!(
            streamed.windows(5).any(|w| w == b"words"),
            "the final output arrived before the feed ended: {streamed:?}"
        );
    }

    #[test]
    fn pumped_chunks_land_on_the_screen_and_the_broadcast_in_order() {
        let (meta, mut rx, pump) = pump_fixture("echo hello; echo second");

        wait_for(|| meta.screen_text().contains("second"));
        pump.join_bounded(Duration::from_secs(3));

        // The broadcast carried the stream verbatim (raw PTY bytes —
        // the tty's ONLCR turns each \n into \r\n). Chunk BOUNDARIES are
        // read-timing dependent (the kernel may coalesce the two lines
        // into one chunk), so assert on the concatenation.
        // The pump has exited — every chunk is already queued; drain dry.
        let mut streamed = Vec::new();
        while let Ok(chunk) = rx.try_recv() {
            streamed.extend_from_slice(chunk.as_slice());
        }
        assert_eq!(streamed, b"hello\r\nsecond\r\n".as_slice());
        assert!(
            rx.try_recv().is_err(),
            "no phantom chunks after the feed ends"
        );

        // The screen processed the stream: both lines rendered.
        let text = meta.screen_text();
        assert!(text.contains("hello"), "{text}");
        assert!(text.contains("second"), "{text}");
    }

    #[test]
    fn the_screen_processes_ansi_the_broadcast_carries_it_raw() {
        let (meta, mut rx, pump) = pump_fixture("printf '\\033[31mred\\033[0m plain\\n'");

        wait_for(|| meta.screen_text().contains("plain"));
        pump.join_bounded(Duration::from_secs(3));

        // Broadcast: raw escape sequence, untouched; screen: the ANSI was
        // interpreted — plain text present, escape bytes gone.
        // The pump has exited — every chunk is already queued; drain dry.
        let mut streamed = Vec::new();
        while let Ok(chunk) = rx.try_recv() {
            streamed.extend_from_slice(chunk.as_slice());
        }
        assert!(
            streamed.starts_with(b"\x1b[31mred\x1b[0m plain"),
            "{streamed:?}"
        );
        let text = meta.screen_text();
        assert!(text.contains("red"), "{text}");
        assert!(!text.contains("\x1b["), "escapes must not render: {text}");
    }
}
