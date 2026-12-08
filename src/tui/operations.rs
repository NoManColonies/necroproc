//! The operations registry's client mirror: the `/sse/operations`
//! subscription as one loop-level arm — the horde summary's
//! background throbber's voice. NOT a landing screen's arm: the
//! summary line rides ABOVE both pages, so a per-tab arm would stall
//! whenever the other page is up; the feed is polled whichever tab
//! is active (the lifecycle stream's own seat). It speaks only the
//! COUNT of in-flight operations — the summary line's background
//! bucket's whole vocabulary; the dialog-grade view stays the
//! server's snapshot, read fresh by whatever surface needs it.

use std::pin::Pin;

use futures_core::Stream;
use tokio_stream::StreamExt;

use crate::error::client::ClientError;
use crate::rpc::sse::SseEvent;

use super::LOG_TARGET;

/// What the operations feed woke for — the loop-level arm's whole
/// vocabulary. The count is the feed's OWN running total (the seed
/// sets it, a registration raises it, a conclusion lowers it), so
/// the wake carries the fresh number whole — beside the SESSION
/// boundary the arm reads: whether the count rose from empty, the
/// horde's walk-throbber re-rolling its face exactly there (one
/// roll per appearance — a new session, a new face).
#[derive(Debug, PartialEq, Eq)]
pub(super) enum FeedWake {
    /// The in-flight count moved — the fresh total rides (the
    /// horde summary's background bucket re-renders from it, and
    /// the pulse re-arms from the new truth), beside whether it
    /// rose from EMPTY: a session's opening. Overlapping
    /// operations share the session's face; a retirement leaves it
    /// at rest.
    Count {
        /// The fresh in-flight total.
        total: usize,
        /// Whether the count rose from empty — a NEW session.
        opened: bool,
    },
    /// The feed ended — a dark daemon. The arm retires into pending
    /// and quiets without ending the window (the lifecycle and
    /// stats streams' own discipline); the count reads zero — no
    /// registry, no pending tasks.
    Ended,
}

/// The operations registry's client mirror: the `/sse/operations`
/// subscription, speaking the horde summary's background throbber's
/// whole vocabulary — the COUNT. The subscription opens with the
/// SNAPSHOT (the in-flight list at connect — an operation already
/// running when the window boots pulses from frame one, the
/// seed-on-connect law), then per-change events: a `registered`
/// raises the count, a `concluded` lowers it, a `progress` frame
/// moves NOTHING (the label counts tasks, not stages — a stage
/// frame wakes no arm and repaints nothing). A lying frame is
/// warned and skipped INSIDE the wake; a transport death or a
/// stream end comes back as [`FeedWake::Ended`].
pub(super) struct OperationsFeed {
    stream: Pin<Box<dyn Stream<Item = Result<SseEvent, ClientError>> + Send>>,
    count: usize,
}

impl OperationsFeed {
    /// The feed over a fresh subscription.
    pub(super) fn new(
        stream: Pin<Box<dyn Stream<Item = Result<SseEvent, ClientError>> + Send>>,
    ) -> Self {
        Self { stream, count: 0 }
    }

    /// The retirement: a dark daemon's stream becomes a future that
    /// never completes — the arm quiets (the stats stream's own
    /// discipline). The loop zeroes its mirror of the count at the
    /// wake.
    pub(super) fn retire(&mut self) {
        self.stream = Box::pin(tokio_stream::pending());
    }

    /// One pass's arm: the next decodable fact. The snapshot frame
    /// (`operations-snapshot`) seeds the count whole; the change
    /// frames (`operations`) walk it — registered up, concluded
    /// down (saturating — a conclusion for an already-forgotten id
    /// never strands the label above the truth), progress ignored.
    /// Undecodable frames are warned and skipped INSIDE the wake (a
    /// lying frame never wakes the loop). Each count-bearing wake
    /// carries the session boundary: whether the count rose from
    /// empty (the seed when the registry already held work, a
    /// registration onto an empty registry) — the walk-face's
    /// re-roll moment.
    pub(super) async fn wait(&mut self) -> FeedWake {
        loop {
            match self.stream.next().await {
                Some(Ok(event)) => {
                    if event.name == "operations-snapshot" {
                        match serde_json::from_str::<Vec<crate::wire::OperationView>>(&event.data) {
                            Ok(views) => {
                                let opened = self.count == 0 && !views.is_empty();
                                self.count = views.len();
                                return FeedWake::Count {
                                    total: self.count,
                                    opened,
                                };
                            }
                            Err(err) => tracing::warn!(
                                target: LOG_TARGET,
                                "the operations snapshot lied about the wire: {err}"
                            ),
                        }
                    } else {
                        match serde_json::from_str::<crate::wire::OperationEvent>(&event.data) {
                            Ok(crate::wire::OperationEvent::Registered { .. }) => {
                                let opened = self.count == 0;
                                self.count += 1;
                                return FeedWake::Count {
                                    total: self.count,
                                    opened,
                                };
                            }
                            Ok(crate::wire::OperationEvent::Concluded { .. }) => {
                                self.count = self.count.saturating_sub(1);
                                // A conclusion can only lower — a
                                // session's opening never rides it.
                                return FeedWake::Count {
                                    total: self.count,
                                    opened: false,
                                };
                            }
                            // A stage frame: the count did not move.
                            Ok(crate::wire::OperationEvent::Progress { .. }) => {}
                            Err(err) => tracing::warn!(
                                target: LOG_TARGET,
                                "an operations frame lied about the wire: {err}"
                            ),
                        }
                    }
                }
                Some(Err(err)) => {
                    tracing::warn!(target: LOG_TARGET, "the operations feed failed: {err}");
                    return FeedWake::Ended;
                }
                None => {
                    tracing::warn!(
                        target: LOG_TARGET,
                        "stream to /sse/operations ended — the daemon shut down"
                    );
                    return FeedWake::Ended;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FeedWake;
    use super::OperationsFeed;
    use crate::error::client::ClientError;
    use crate::rpc::sse::SseEvent;

    /// The registry entry's JSON, exactly as the daemon writes it —
    /// a restart over `api`, the stage-less registered instant.
    fn operation_json(id: u64) -> String {
        format!(
            r#"{{"id":{id},"kind":"restart","targets":["api"],"stage":null,"registered_at":"2026-01-01T00:00:00Z"}}"#
        )
    }

    fn sse(name: &str, data: &str) -> Result<SseEvent, ClientError> {
        Ok(SseEvent {
            name: String::from(name),
            data: String::from(data),
        })
    }

    fn feed(frames: Vec<Result<SseEvent, ClientError>>) -> OperationsFeed {
        OperationsFeed::new(Box::pin(tokio_stream::iter(frames)))
    }

    /// THE SEED-ON-CONNECT AND THE COUNT'S WALK: the snapshot frame
    /// seeds the count whole (an operation already running when the
    /// window boots counts from frame one), a registration raises,
    /// a conclusion lowers, and the stream's end retires the arm —
    /// the wake the loop zeroes on.
    #[tokio::test]
    async fn the_snapshot_seeds_the_count_and_the_changes_walk_it() {
        let mut operations = feed(vec![
            sse(
                "operations-snapshot",
                &format!("[{},{}]", operation_json(1), operation_json(2)),
            ),
            sse(
                "operations",
                &format!(
                    r#"{{"type":"registered","operation":{}}}"#,
                    operation_json(3)
                ),
            ),
            sse(
                "operations",
                r#"{"type":"concluded","id":1,"terminal":{"success":{"restart":{"name":"api","attempt":2}}}}"#,
            ),
        ]);

        assert_eq!(
            operations.wait().await,
            FeedWake::Count {
                total: 2,
                opened: true
            },
            "the seed is the snapshot's whole list — the session's opening"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Count {
                total: 3,
                opened: false
            },
            "a registration raises the count — the same session's face"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Count {
                total: 2,
                opened: false
            },
            "a conclusion lowers it, the session holding"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Ended,
            "the stream's end retires the arm"
        );
    }

    /// A STAGE FRAME MOVES NOTHING AND A LYING FRAME STRANDS
    /// NOTHING: two progress frames and an undecodable frame between
    /// the seed and the next true change produce NO wake of their
    /// own — the next count the loop hears is the registration's.
    /// And a conclusion for an already-forgotten id saturates at
    /// zero — the label never rises above the truth.
    #[tokio::test]
    async fn a_progress_frame_moves_nothing_and_a_lying_frame_strands_nothing() {
        let mut operations = feed(vec![
            sse("operations-snapshot", &format!("[{}]", operation_json(1))),
            sse(
                "operations",
                r#"{"type":"progress","id":1,"stage":"waiting-kill"}"#,
            ),
            sse(
                "operations",
                r#"{"type":"progress","id":1,"stage":"waiting-spawn"}"#,
            ),
            sse("operations", "{not json"),
            sse(
                "operations",
                &format!(
                    r#"{{"type":"registered","operation":{}}}"#,
                    operation_json(2)
                ),
            ),
            sse(
                "operations",
                r#"{"type":"concluded","id":99,"terminal":{"failure":{"node":"api","reason":"the check lied"}}}"#,
            ),
            sse(
                "operations",
                r#"{"type":"concluded","id":99,"terminal":{"failure":{"node":"api","reason":"again"}}}"#,
            ),
            // The NEXT registration — the registry risen from empty
            // again: the second session's opening, the walk-face's
            // second roll.
            sse(
                "operations",
                &format!(
                    r#"{{"type":"registered","operation":{}}}"#,
                    operation_json(3)
                ),
            ),
        ]);

        assert_eq!(
            operations.wait().await,
            FeedWake::Count {
                total: 1,
                opened: true
            },
            "the seed"
        );
        // The two stage frames and the lie are consumed INSIDE this
        // wait: the next wake is the registration's count, not a
        // stage echo.
        assert_eq!(
            operations.wait().await,
            FeedWake::Count {
                total: 2,
                opened: false
            },
            "progress wakes nothing; a lying frame is warned and skipped"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Count {
                total: 1,
                opened: false
            },
            "the unknown id's conclusion lowers honestly"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Count {
                total: 0,
                opened: false
            },
            "the count saturates at zero — the session retires"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Count {
                total: 1,
                opened: true
            },
            "the registry risen from empty again — a NEW session opens"
        );
    }

    /// AN EMPTY SEED OPENS NOTHING: the snapshot's empty list plants
    /// the count at zero with no session behind it — the boundary
    /// stays shut, the walk-face unrolled. The FIRST registration
    /// onto that empty registry is the opening the arm re-rolls on.
    #[tokio::test]
    async fn an_empty_seed_opens_nothing_and_the_first_registration_opens() {
        let mut operations = feed(vec![
            sse("operations-snapshot", "[]"),
            sse(
                "operations",
                &format!(
                    r#"{{"type":"registered","operation":{}}}"#,
                    operation_json(1)
                ),
            ),
        ]);

        assert_eq!(
            operations.wait().await,
            FeedWake::Count {
                total: 0,
                opened: false
            },
            "the empty registry seeds no session"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Count {
                total: 1,
                opened: true
            },
            "the first registration opens the session"
        );
    }
}
