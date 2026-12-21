//! The verb progress stream's emitter: one `tokio::sync::broadcast`
//! channel per operation, written by the walk as it passes each seam,
//! read by every subscriber the operation's SSE body holds. The channel
//! law: `send` never blocks (the frame lands in the ring whether or not
//! anyone listens), so the supervisor can never wedge on a slow or dead
//! client; N subscribers hold their own receivers and every frame
//! reaches each of them — a walk's stages are the stream's content, and
//! a client dying drops only its receiver (the walk never notices); the
//! stream ends when the terminal variant lands.
//!
//! Frames are broadcast, not slotted, on purpose: a walk's fast tail
//! (the pre-spawn liturgy, the exec, the conclusion) runs in one sync
//! stretch, and a latest-value slot would let those frames overwrite
//! each other before any body task polls — the stream would lie by
//! omission about the very transitions it exists to report. The ring
//! keeps the sequence honest; an extremely lagging reader is told
//! exactly what it skipped (`Lagged`) and resumes at the next frame.
//!
//! The emitter rides the walk as `Option<&Emitter>`: `None` is the plain
//! POST face (today's behavior, byte for byte — no channel, no writes),
//! `Some` streams. The walks without verbs (the apply diff, the
//! file-change restarts, the cascade's own dep flips) always pass `None`.

use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;
use tokio::sync::broadcast;

use crate::entity::ProcessName;
use crate::wire::ValidatedTarget;
use crate::wire::WalkProgress;
use crate::wire::WalkReceipt;

/// The ring's frame capacity. One walk emits a handful of frames (a
/// stage per seam); even a many-root pin stays far below this — and a
/// subscriber that falls this far behind is told so, never stranded.
const FRAME_CAPACITY: usize = 128;

/// The write half of one operation's progress channel. `Clone` hands
/// the same channel to extra writers (the batch rite's per-walk
/// emitters); every clone appends the one sequence, so the frames
/// interleave in walk order — and identical consecutive stages
/// collapse into one frame (the dep stage reports once, no matter how
/// many nodes raised beneath it).
pub struct Emitter {
    tx: broadcast::Sender<WalkProgress>,
    last: std::sync::Mutex<Option<WalkProgress>>,
    restart_refusals: Arc<Mutex<BTreeMap<ProcessName, String>>>,
}

impl Clone for Emitter {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone(),
            last: std::sync::Mutex::new(self.last.lock().expect("the last-frame lock").clone()),
            restart_refusals: self.restart_refusals.clone(),
        }
    }
}

impl Emitter {
    /// Open the operation's channel.
    pub fn channel() -> (Self, broadcast::Receiver<WalkProgress>) {
        let (tx, rx) = broadcast::channel(FRAME_CAPACITY);
        (
            Self {
                tx,
                last: std::sync::Mutex::new(None),
                restart_refusals: Arc::default(),
            },
            rx,
        )
    }

    /// Whether two emitters speak the same channel — the slot's
    /// reclaim identity: a walk's clone of its emitter matches the
    /// seat it installed (clones share the channel), a stranger's
    /// never does.
    pub(crate) fn same_channel(&self, other: &Self) -> bool {
        self.tx.same_channel(&other.tx)
    }

    /// A second receiver on the operation's channel — the registry's
    /// tap: every frame the issuer's stream hears, the registry hears
    /// too. The subscription is immediate; the verb's walk task is
    /// spawned after it registers, so no frame predates the tap.
    pub(crate) fn tap(&self) -> broadcast::Receiver<WalkProgress> {
        self.tx.subscribe()
    }

    /// Append one frame — unless it is byte-identical to the previous
    /// one. The collapse is what makes the merged dep stage honest:
    /// every closure node's gate re-emits the same stage and the
    /// subscribers hear it once.
    fn emit(&self, event: WalkProgress) {
        {
            let mut last = self.last.lock().expect("the last-frame lock");
            if last.as_ref() == Some(&event) {
                return;
            }
            *last = Some(event.clone());
        }
        // Closed (no receivers left) is the client's goodbye, not the
        // walk's problem — the frame is simply dropped.
        let _ = self.tx.send(event);
    }

    /// The walk validated: the operation's directly-affected set is on
    /// the record, each target with the preset its walk arms (the pin
    /// swarm's resolution; `None` on the preset-less verbs).
    pub fn validated(&self, targets: Vec<ValidatedTarget>) {
        self.emit(WalkProgress::Validated(targets));
    }

    /// The merged dep stage — `pin`'s closure proving itself.
    pub fn waiting_healthy_deps(&self) {
        self.emit(WalkProgress::WaitingHealthyDeps);
    }

    /// The new closure, including a wait for named retiring peers even
    /// when the destination has no dependencies to raise.
    pub fn waiting_new_deps(&self) {
        self.emit(WalkProgress::WaitingNewDeps);
    }

    /// The kill ladder is walking a live attempt.
    pub fn waiting_kill(&self) {
        self.emit(WalkProgress::WaitingKill);
    }

    /// The death settled — the walk stands between death and rebirth.
    pub fn waiting_postmortem(&self) {
        self.emit(WalkProgress::WaitingPostmortem);
    }

    /// The pre-spawn hook liturgy is walking.
    pub fn waiting_pre_spawn(&self) {
        self.emit(WalkProgress::WaitingPreSpawn);
    }

    /// The attempt window is opening.
    pub fn waiting_spawn(&self) {
        self.emit(WalkProgress::WaitingSpawn);
    }

    /// A restart hook can refuse while restoring a healthy state. Keep
    /// the operation verdict separate from the running attempt's state.
    pub(crate) fn refuse_restart(&self, node: &ProcessName, reason: String) {
        self.restart_refusals.lock().insert(node.clone(), reason);
    }

    pub(crate) fn restart_refusal(&self, node: &ProcessName) -> Option<String> {
        self.restart_refusals.lock().get(node).cloned()
    }

    /// The terminal success — the payload IS the verb's reply DTO.
    pub fn success(&self, receipt: WalkReceipt) {
        self.emit(WalkProgress::Success(receipt));
    }

    /// The terminal failure — the node that actually failed, dep or
    /// not, and the verdict verbatim.
    pub fn failure(&self, node: ProcessName, reason: String) {
        self.emit(WalkProgress::Failure { node, reason });
    }
}

#[cfg(test)]
mod tests {
    use super::Emitter;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::wire::PinOutcome;
    use crate::wire::PinResponse;
    use crate::wire::ValidatedTarget;
    use crate::wire::WalkProgress;
    use crate::wire::WalkReceipt;

    /// The golden walk, abbreviated: a pin of one root over two deps.
    fn emit_pin_story(emitter: &Emitter) {
        emitter.validated(vec![ValidatedTarget {
            name: ProcessName::new("api"),
            preset: Some(PresetName::new("default")),
        }]);
        emitter.waiting_healthy_deps();
        emitter.waiting_healthy_deps();
        emitter.waiting_healthy_deps();
        emitter.waiting_pre_spawn();
        emitter.waiting_spawn();
        emitter.success(WalkReceipt::Pin(PinResponse {
            pinned: vec![PinOutcome {
                name: ProcessName::new("api"),
                preset: PresetName::new("production"),
            }],
        }));
    }

    #[test]
    fn the_merged_dep_stage_reports_once_and_the_sequence_stays_whole() {
        let (emitter, mut rx) = Emitter::channel();
        emit_pin_story(&emitter);
        let mut words = Vec::new();
        while let Ok(frame) = rx.try_recv() {
            words.push(match frame {
                WalkProgress::Validated(targets) => {
                    format!(
                        "validated:{}",
                        targets
                            .iter()
                            .map(|target| target.name.as_str())
                            .collect::<String>()
                    )
                }
                WalkProgress::WaitingHealthyDeps => "healthy-deps".to_owned(),
                WalkProgress::WaitingPreSpawn => "pre-spawn".to_owned(),
                WalkProgress::WaitingSpawn => "spawn".to_owned(),
                WalkProgress::Success(_) => "success".to_owned(),
                _ => "other".to_owned(),
            });
        }
        // Three dep-gate emits, one frame: the merged stage collapsed.
        // Everything else landed in walk order, terminal included.
        assert_eq!(
            words,
            vec![
                "validated:api",
                "healthy-deps",
                "pre-spawn",
                "spawn",
                "success",
            ]
        );
    }

    #[test]
    fn two_clients_watch_one_operation_and_each_hears_every_frame() {
        let (emitter, mut first) = Emitter::channel();
        let mut second = emitter.tx.subscribe();
        emit_pin_story(&emitter);
        // Both receivers walk the identical sequence — the second
        // subscribed before the first frame, so nothing predates it.
        for rx in [&mut first, &mut second] {
            let frames: Vec<WalkProgress> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
            assert_eq!(frames.len(), 5, "every frame reached every subscriber");
            assert!(matches!(frames[0], WalkProgress::Validated(_)));
            assert!(matches!(frames[4], WalkProgress::Success(_)));
        }
    }

    #[test]
    fn a_client_that_never_listens_never_wedges_the_walk() {
        let (emitter, _nobody) = Emitter::channel();
        // No subscriber at all: every send is a quiet drop.
        emit_pin_story(&emitter);
        let mut fresh = emitter.tx.subscribe();
        // A subscriber arriving after the story hears only what comes
        // next — the terminal it waits for is the walk's, not the
        // backlog's.
        emitter.failure(ProcessName::new("api"), "the gate refused".to_owned());
        let frame = fresh
            .try_recv()
            .expect("the fresh subscriber hears the terminal");
        assert!(matches!(frame, WalkProgress::Failure { .. }));
    }
}
