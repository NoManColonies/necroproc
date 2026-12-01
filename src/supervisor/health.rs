//! The health evaluator: one task per checked attempt, reading the
//! attempt's readiness out of the feed the pump already fans out —
//! no new taps. The subscription is taken SYNCHRONOUSLY by the raise
//! path BEFORE the pump starts (the tokio-broadcast race lesson: a
//! receiver only sees sends from its creation, and the magic line can
//! land within the first milliseconds), then handed to this task,
//! which scans the PTY-merged stream for the check's pattern.
//!
//! Two evaluators, one law — the check GATES the `rising → alive`
//! transition (alive means READY, not merely executing), the latch is
//! attempt-scoped, and a death before the pass retires the watch (the
//! watcher owns the fact's reset):
//!
//! - [`watch_log`] scans the feed for the pattern; the pass is the
//!   first matching line.
//! - [`watch_survival`] watches the clock; the pass is the deadline
//!   itself (the attempt survived — the cheap proxy for "didn't
//!   crash on boot"). No feed, no verdict window beyond it: the
//!   survival seconds ARE the window, so the `healthcheck-failed`
//!   verdict can never draw first.
//!
//! Both share the guarded flip (only a `Rising` attempt moves — a
//! `Dying` claim is never overwritten) and the death watch that
//! retires a corpse's evaluator instead of parking it forever. A
//! `watch_log` whose window burns out hands [`WatchEvent::Healthcheck`]
//! to the attempt's kill channel and the watcher ends the attempt
//! (`crashed #N (healthcheck-failed)`).

use std::sync::mpsc;
use std::time::Duration;

use tokio::sync::broadcast;
use tokio::sync::watch;

use crate::entity::Check;
use crate::entity::Health;
use crate::entity::OutputChunk;
use crate::entity::State;
use crate::entity::WatchEvent;

/// Watch one attempt's feed for its check's pattern. The state
/// RECEIVER is the pre-subscribed death watch (subscribed at the
/// raise, so no transition is missed); the state SENDER carries the
/// guarded flip. Exits when the pattern lands (the flip latched), when the
/// attempt's state moves on (death — the watcher owns the fact's
/// reset), when the feed's sender goes away (never, in practice), or
/// when the verdict window burns out (the kill channel carries the
/// ending).
pub async fn watch_log(
    mut feed: broadcast::Receiver<OutputChunk>,
    mut state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    kill_tx: mpsc::Sender<WatchEvent>,
    check: Check,
) {
    let timeout = check.timeout();
    let pattern = match check {
        Check::Log { pattern, .. } => pattern,
        // The raise path dispatches on the variant: the survival
        // proxy has no line to watch and never reaches the scanner.
        Check::Timeout(_) => return,
    };
    // The line fragments: a chunk boundary can split the pattern (or
    // any line) mid-way, so the scan carries the tail after the last
    // newline into the next chunk. Lossy UTF-8 per chunk — a pattern
    // straddling a split multi-byte char is v1's known blind spot
    // (the regex amendment revisits the decoding).
    let mut carry = String::new();
    // The verdict window: an ABSOLUTE deadline armed once, at the
    // attempt's Alive (this task's birth) — the beat_deadline
    // discipline, so unrelated wakeups never restart the countdown.
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let chunk = tokio::select! {
            received = feed.recv() => match received {
                Ok(chunk) => chunk,
                // Fell behind the ring: resync and keep scanning (the
                // missed window could hold the match — a 1024-chunk
                // backlog means the child out-wrote the evaluator,
                // which a boot banner does not do).
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            },
            // Any state transition after this task's start is the
            // attempt ending (the task is spawned at the Alive flip):
            // the watcher resets the fact — this watch just retires.
            changed = state.changed() => match changed {
                Ok(()) => return,
                Err(_) => return,
            },
            // The window burned out without a match: the daemon's
            // verdict. The watcher owns the ending — the ladder, the
            // `healthcheck-failed` banner, the corpse — this task
            // only names it and retires.
            _ = tokio::time::sleep_until(deadline) => {
                let _ = kill_tx.send(WatchEvent::Healthcheck);
                return;
            }
        };
        carry.push_str(&String::from_utf8_lossy(chunk.as_slice()));
        if carry.contains(&pattern) {
            // LATCHED — and the flip: the check GATES the rising →
            // alive transition, so the pass IS the transition. The
            // write is GUARDED (only a `Rising` attempt moves): a kill
            // may have claimed `Dying` in the instant between the
            // match and the flip, and a `Dying` claim must never be
            // overwritten (the counterpart of Drop's atomic claim).
            // Losing the race retires the watch silently — the
            // attempt's ending owns the fact.
            let mut ready = false;
            state_tx.send_modify(|attempt_state| {
                if matches!(attempt_state, State::Rising) {
                    *attempt_state = State::Alive;
                    ready = true;
                }
            });
            if ready {
                health.send_replace(Health::Healthy);
            }
            return;
        }
        // Whole lines never re-scan: drop everything through the last
        // newline, keep the partial tail. A bounded carry keeps a
        // mute child's stream from growing it without a match — a
        // pattern longer than the cap can never land whole anyway
        // (it would need to fit between two newlines it does not
        // have), so trimming at 64 KiB is honest.
        if let Some(boundary) = carry.rfind('\n') {
            carry.drain(..=boundary);
        } else if carry.len() > 64 * 1024 {
            let keep = carry.len() - pattern.len().min(carry.len());
            carry.drain(..keep);
        }
    }
}

/// Watch one attempt survive its deadline — the survival proxy's
/// whole law: the attempt that is still alive to meet the deadline
/// has proved itself ("didn't crash on boot"), and the pass IS the
/// `rising → alive` transition. No feed (there is no line to watch)
/// and no kill channel (there is no verdict to name): a death before
/// the deadline is the crash path's ending — the watcher resets the
/// fact and this watch retires. The deadline is absolute, armed once
/// at the attempt's birth — the beat_deadline discipline.
pub async fn watch_survival(
    mut state: watch::Receiver<State>,
    state_tx: watch::Sender<State>,
    health: watch::Sender<Health>,
    check: Check,
) {
    let seconds = match check {
        // The raise path dispatches on the variant: the log watch
        // owns the feed and never reaches the clock.
        Check::Timeout(seconds) => seconds,
        Check::Log { .. } => return,
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(seconds);
    tokio::select! {
        // Survived to the deadline: the same guarded flip as the log
        // watch — only a `Rising` attempt moves, and a `Dying` claim
        // (a stop landing in the deadline's instant) latches nothing.
        _ = tokio::time::sleep_until(deadline) => {
            let mut ready = false;
            state_tx.send_modify(|attempt_state| {
                if matches!(attempt_state, State::Rising) {
                    *attempt_state = State::Alive;
                    ready = true;
                }
            });
            if ready {
                health.send_replace(Health::Healthy);
            }
        }
        // A death before the deadline: the attempt survived nothing —
        // the crash path owns the ending and the fact's reset; this
        // watch retires silently (the gate never opens on a corpse).
        // Both arms retire: the sender's drop (Err) is the same
        // silence as a transition (Ok).
        _ = state.changed() => {}
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::Duration;
    use std::time::Instant;

    use crate::entity::Check;
    use crate::entity::Health;
    use crate::entity::PresetName;
    use crate::entity::ProcessInstruction;
    use crate::entity::ProcessMetadata;
    use crate::entity::ProcessName;

    /// Metadata with an open fanout — the evaluator's stage.
    fn metadata() -> Arc<ProcessMetadata> {
        let mut presets = HashMap::new();
        presets.insert(
            PresetName::new("default"),
            ProcessInstruction {
                process: ProcessName::new("postgres"),
                preset: PresetName::new("default"),
                cmd: "/bin/sh".to_string(),
                args: Vec::new(),
                cwd: None,
                env: crate::entity::EnvLayers {
                    process_env_file: None,
                    process_env: Default::default(),
                    preset_env_file: None,
                    preset_env: Default::default(),
                },
                depends_on: Vec::new(),
                stop_timeout: crate::entity::DEFAULT_STOP_TIMEOUT,
                check: None,
            },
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

    fn log_check(pattern: &str) -> Check {
        Check::Log {
            pattern: pattern.to_string(),
            timeout: None,
        }
    }

    fn log_check_with_timeout(pattern: &str, secs: u64) -> Check {
        Check::Log {
            pattern: pattern.to_string(),
            timeout: Some(secs),
        }
    }

    /// A kill channel with its receiving end — the timeout verdict's
    /// destination (the same std unbounded channel the handle uses,
    /// sync-send Drop-safe).
    fn kill_channel() -> (
        std::sync::mpsc::Sender<crate::entity::WatchEvent>,
        std::sync::mpsc::Receiver<crate::entity::WatchEvent>,
    ) {
        std::sync::mpsc::channel()
    }

    /// Wait until the predicate holds or the deadline passes — the
    /// evaluator is a spawned task on the same runtime; the test YIELDS
    /// between polls (a blocking sleep would starve it).
    async fn wait_for(mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if predicate() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("predicate never held within 3s");
    }

    /// THE GATE'S LAW: the check passes and the attempt moves
    /// `Rising → Alive` — alive means READY, not merely executing —
    /// with the health fact latching healthy in the same stroke. The
    /// raise path arms `Rising` + pending; the evaluator's latch is
    /// the transition.
    #[tokio::test]
    async fn the_latch_flips_a_rising_attempt_alive() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let feed = meta.output_tx.subscribe();
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = log_check("database system is ready");
        let (kill_tx, _kill_rx) = kill_channel();
        tokio::spawn(super::watch_log(
            feed,
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
        ));

        assert_eq!(*meta.health.borrow(), Health::Pending);
        assert_eq!(*meta.state.borrow(), crate::entity::State::Rising);
        meta.output_tx
            .send(crate::entity::OutputChunk::from(
                b"2026-01-01 LOG:  database system is ready to accept connections\r\n".to_vec(),
            ))
            .expect("the subscriber is live");
        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the transition and the latch are one stroke"
        );
    }

    /// The flip is GUARDED: only a `Rising` attempt moves. A kill may
    /// have claimed `Dying` in the instant between the match and the
    /// flip — a `Dying` claim must never be overwritten (the
    /// counterpart of Drop's atomic claim), and a dying attempt
    /// latches nothing: its ending owns the fact.
    #[tokio::test]
    async fn the_latch_never_overwrites_a_dying_claim() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Dying);
        meta.health.send_replace(Health::Pending);
        let feed = meta.output_tx.subscribe();
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = log_check("database system is ready");
        let (kill_tx, _kill_rx) = kill_channel();
        let task = tokio::spawn(super::watch_log(
            feed,
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
        ));

        meta.output_tx
            .send(crate::entity::OutputChunk::from(
                b"database system is ready\r\n".to_vec(),
            ))
            .expect("the subscriber is live");
        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Dying,
            "the claim stands"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the task latched nothing — the ending owns the fact"
        );
    }

    #[tokio::test]
    async fn a_pattern_split_across_chunks_still_latches() {
        // The pump's chunk boundaries are read-timing dependent — the
        // evaluator must carry the partial line across chunks.
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let feed = meta.output_tx.subscribe();
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = log_check("ready to accept");
        let (kill_tx, _kill_rx) = kill_channel();
        tokio::spawn(super::watch_log(
            feed,
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
        ));

        meta.output_tx
            .send(crate::entity::OutputChunk::from(
                b"LOG:  database system is ready to".to_vec(),
            ))
            .expect("the subscriber is live");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(*meta.health.borrow(), Health::Pending, "no premature latch");
        assert_eq!(*meta.state.borrow(), crate::entity::State::Rising);
        meta.output_tx
            .send(crate::entity::OutputChunk::from(
                b" accept connections\r\n".to_vec(),
            ))
            .expect("the subscriber is live");
        wait_for(|| *meta.health.borrow() == Health::Healthy).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Alive,
            "the split match still gates the transition"
        );
    }

    #[tokio::test]
    async fn an_unspoken_pattern_stays_pending_and_the_task_retires_on_death() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let feed = meta.output_tx.subscribe();
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = log_check("never spoken");
        let (kill_tx, kill_rx) = kill_channel();
        let task = tokio::spawn(super::watch_log(
            feed,
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
        ));

        // Noise that does not match: nothing moves — the task
        // itself never writes facts (the raise path armed pending;
        // this watch only ever latches, and only on a match).
        meta.output_tx
            .send(crate::entity::OutputChunk::from(
                b"starting up\r\n".to_vec(),
            ))
            .expect("the subscriber is live");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(*meta.health.borrow(), Health::Pending);
        assert_eq!(*meta.state.borrow(), crate::entity::State::Rising);

        // The attempt ends: the state moves, the watch retires (the
        // watcher — not this task — owns the fact's reset in prod).
        meta.state.send_replace(crate::entity::State::Crashed(
            crate::entity::CrashReason::Exited(Some(1)),
        ));
        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the task never touched the fact on death — the watcher owns the reset"
        );
        assert!(
            matches!(
                *meta.state.borrow(),
                crate::entity::State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
            ),
            "the task flipped nothing — the ending stands"
        );
        assert!(
            kill_rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "a death retirement names no verdict — the ending was not ours"
        );
    }

    #[tokio::test]
    async fn the_burned_window_names_the_verdict_through_the_kill_channel() {
        // The method's timeout is the verdict window: a check that
        // never passes within it hands `WatchEvent::Healthcheck` to
        // the attempt's kill channel — the watcher's ending, not this
        // task's (the task only names it and retires). An absolute
        // deadline armed at birth bounds the wait.
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let feed = meta.output_tx.subscribe();
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let (kill_tx, kill_rx) = kill_channel();
        let check = log_check_with_timeout("never spoken", 0);
        let task = tokio::spawn(super::watch_log(
            feed,
            state,
            meta.state.clone(),
            health.clone(),
            kill_tx,
            check,
        ));

        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Rising,
            "the task names the verdict; the WATCHER ends the attempt"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the task does not touch the fact"
        );
        assert!(
            matches!(
                kill_rx.try_recv(),
                Ok(crate::entity::WatchEvent::Healthcheck)
            ),
            "the burned window names the verdict"
        );
    }

    /// THE SURVIVAL LAW: the attempt that is alive to meet the
    /// deadline has proved itself — the pass IS the transition, and
    /// the health fact latches healthy in the same stroke. No feed,
    /// no verdict: the clock alone decides.
    #[tokio::test]
    async fn the_survival_deadline_flips_a_survivor_alive() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = Check::Timeout(0);
        tokio::spawn(super::watch_survival(
            state,
            meta.state.clone(),
            health.clone(),
            check,
        ));

        wait_for(|| *meta.state.borrow() == crate::entity::State::Alive).await;
        assert_eq!(
            *meta.health.borrow(),
            Health::Healthy,
            "the transition and the latch are one stroke"
        );
    }

    /// A death before the deadline is the crash path's ending: the
    /// watch retires silently, the flip never lands, and the fact
    /// stays as the raise armed it — the gate never opens on a
    /// corpse.
    #[tokio::test]
    async fn a_death_before_the_deadline_retires_the_survival_watch_silently() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Rising);
        meta.health.send_replace(Health::Pending);
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = Check::Timeout(60);
        let task = tokio::spawn(super::watch_survival(
            state,
            meta.state.clone(),
            health.clone(),
            check,
        ));

        meta.state.send_replace(crate::entity::State::Crashed(
            crate::entity::CrashReason::Exited(Some(0)),
        ));
        wait_for(|| task.is_finished()).await;
        assert!(
            matches!(
                *meta.state.borrow(),
                crate::entity::State::Crashed(crate::entity::CrashReason::Exited(Some(0))),
            ),
            "the crash path's ending stands"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the watch latched nothing — the ending owns the fact"
        );
    }

    /// The flip is guarded here too: a stop claiming `Dying` in the
    /// deadline's instant is never overwritten, and a dying attempt
    /// latches nothing — the same counterpart of Drop's atomic claim
    /// the log watch honors.
    #[tokio::test]
    async fn the_survival_flip_never_overwrites_a_dying_claim() {
        let meta = metadata();
        meta.state.send_replace(crate::entity::State::Dying);
        meta.health.send_replace(Health::Pending);
        let state = meta.state.subscribe();
        let health = meta.health.clone();
        let check = Check::Timeout(0);
        let task = tokio::spawn(super::watch_survival(
            state,
            meta.state.clone(),
            health.clone(),
            check,
        ));

        wait_for(|| task.is_finished()).await;
        assert_eq!(
            *meta.state.borrow(),
            crate::entity::State::Dying,
            "the claim stands"
        );
        assert_eq!(
            *meta.health.borrow(),
            Health::Pending,
            "the deadline latched nothing — the ending owns the fact"
        );
    }
}
