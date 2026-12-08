//! The latch evaluators that watch the attempt's own evidence: the
//! feed scanner ([`watch_log`]) and the survival clock
//! ([`watch_survival`]).

use tokio::sync::broadcast;
use tokio::sync::watch;

use crate::entity::Check;
use crate::entity::Health;
use crate::entity::OutputChunk;
use crate::entity::ProcessMetadata;
use crate::entity::State;
use crate::entity::WatchEvent;
use crate::entity::land_alive;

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
    meta: std::sync::Arc<ProcessMetadata>,
    health: watch::Sender<Health>,
    kill_tx: tokio::sync::mpsc::UnboundedSender<WatchEvent>,
    check: Check,
) {
    let timeout = check.timeout();
    let pattern = match check {
        Check::Log { pattern, .. } => pattern,
        // The raise path dispatches on the variant: the survival
        // proxy and the probes have no line to watch and never
        // reach the scanner.
        Check::Timeout(_) | Check::Http { .. } | Check::Port { .. } | Check::Uds { .. } => return,
    };
    // The line fragments: a chunk boundary can split the pattern (or
    // any line) mid-way, so the scan carries the tail after the last
    // newline into the next chunk. Lossy UTF-8 per chunk — a pattern
    // straddling a split multi-byte char is the known blind spot
    // (a pattern dialect revisits the decoding).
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
            // attempt's ending owns the fact. send_if_modified: the
            // losing branch must bump nothing — the killer's write
            // already spoke.
            // THE LANDING RULE (land_alive): the guarded flip carries
            // the walk's one dep re-consult — a direct dep that died
            // mid-raise marks the fresh body `degraded(dependency)`
            // instead of seeding a stuck `alive`. The losing branch
            // bumps nothing.
            let ready = land_alive(&meta);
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
    meta: std::sync::Arc<ProcessMetadata>,
    health: watch::Sender<Health>,
    check: Check,
) {
    let window = match check {
        // The raise path dispatches on the variant: the log watch
        // owns the feed and never reaches the clock; the probes own
        // their endpoints.
        Check::Timeout(window) => window,
        Check::Log { .. } | Check::Http { .. } | Check::Port { .. } | Check::Uds { .. } => return,
    };
    let deadline = tokio::time::Instant::now() + window;
    tokio::select! {
        // Survived to the deadline: the same guarded flip as the log
        // watch — only a `Rising` attempt moves, and a `Dying` claim
        // (a stop landing in the deadline's instant) latches nothing.
        // send_if_modified: the losing branch bumps nothing.
        _ = tokio::time::sleep_until(deadline) => {
            // THE LANDING RULE (land_alive): the guarded flip carries
            // the walk's one dep re-consult — a direct dep that died
            // mid-raise marks the fresh body `degraded(dependency)`
            // instead of seeding a stuck `alive`. The losing branch
            // bumps nothing.
            let ready = land_alive(&meta);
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
