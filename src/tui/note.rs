//! The footer note's carousel: both the state machine (the walks, the
//! holds, the acknowledge law) and the widget-side read (`visible`) in
//! one file — the note is both state and widget.

use std::time::Duration;

use unicode_truncate::UnicodeTruncateStr;
use unicode_width::UnicodeWidthStr;

/// The footer carousel's cadence: one char per step while a
/// WIDE note walks its window — brisk enough to read as walking,
/// slow enough to read the prose.
const CAROUSEL_STEP: Duration = Duration::from_millis(150);
/// The breath at each end (the user's addendum): the head seat
/// before the walk begins, the tail seat before the walk restarts —
/// the prose sits still long enough to be read at both ends.
const CAROUSEL_HOLD: Duration = Duration::from_millis(3000);

/// The footer note's carousel state: the last refusal's prose,
/// LATEST-WINS — a fresh note resets the walk. A note WIDER than the
/// printable space (width−2) breathes at the head ([`CAROUSEL_HOLD`],
/// so the opening can be read), walks one char per [`CAROUSEL_STEP`]
/// through that window, breathes at the tail once it is fully up,
/// then restarts from the head — where it breathes again — forever
/// (no TTL: the note persists until the next keypress acknowledges
/// it, exactly as the old flag did). A shorter note renders static
/// and owes no wake at all — the ADVANCE GATE: the loop's next-wake
/// computation falls back to the ordinary idle tick, and the carousel
/// neither mutates its state nor forces a redraw (the ordinary tick
/// is NOT lowered for the carousel's sake; a note's ARRIVAL needs no
/// gate either — it rides the refusal event that already wakes and
/// redraws the loop). The wake itself is an ABSOLUTE instant,
/// re-derived only at the mutation moments — arrival, acknowledgement,
/// an advance step, a resize — the `beat_deadline` discipline:
/// wakeups from other arms never restart the countdown, so the walk
/// keeps its cadence under event traffic.
pub(super) struct Note {
    text: String,
    scroll: usize,
    phase: Phase,
}

/// Which end a hold is parked at — the two breaths behave differently
/// when their wake fires: the head's starts the walk, the tail's
/// restarts it (back at the head, which breathes first).
enum Seat {
    Head,
    Tail,
}

enum Phase {
    /// Walking: the next [`CAROUSEL_STEP`] advances one char.
    Scrolling,
    /// Parked at one end until `until` — the head seat lets the
    /// opening be read before the walk starts, the tail seat lets the
    /// close be read before the walk restarts.
    Holding {
        seat: Seat,
        until: tokio::time::Instant,
    },
}

/// The ADVANCE GATE's predicate: only a note WIDER than the window
/// walks — measured in cells (what the operator sees), not chars.
fn walks(text: &str, window: usize) -> bool {
    text.width() > window
}

impl Note {
    pub(super) fn new(text: String, now: tokio::time::Instant) -> Self {
        Self {
            text,
            scroll: 0,
            // The cycle opens on the head breath: the prose sits
            // still long enough to be read before the walk begins.
            phase: Phase::Holding {
                seat: Seat::Head,
                until: now + CAROUSEL_HOLD,
            },
        }
    }

    /// One step at a fired wake. The gate holds defensively here too —
    /// the loop never arms the wake for a static note, but a resize
    /// between arming and firing can shrink the world under the walk.
    pub(super) fn advance(&mut self, window: usize, now: tokio::time::Instant) {
        if !walks(&self.text, window) {
            return;
        }
        match self.phase {
            Phase::Scrolling => {
                self.scroll += 1;
                // The end: the tail from here fits the window — hold
                // it a breath, then the next wake restarts the walk.
                if self.tail_width() <= window {
                    self.phase = Phase::Holding {
                        seat: Seat::Tail,
                        until: now + CAROUSEL_HOLD,
                    };
                }
            }
            Phase::Holding {
                seat: Seat::Head, ..
            } => {
                // The opening has had its breath: the walk begins.
                self.phase = Phase::Scrolling;
            }
            Phase::Holding {
                seat: Seat::Tail, ..
            } => {
                // The close has had its breath: back to the head —
                // which breathes again before the walk resumes.
                self.scroll = 0;
                self.phase = Phase::Holding {
                    seat: Seat::Head,
                    until: now + CAROUSEL_HOLD,
                };
            }
        }
    }

    /// The next wake the carousel owes — `None` when it owes nothing
    /// (note-free or a static-width note): the ADVANCE GATE hands the
    /// loop back to the ordinary idle tick.
    pub(super) fn next_wake(&self, window: usize) -> Option<tokio::time::Instant> {
        if !walks(&self.text, window) {
            return None;
        }
        match self.phase {
            // The absolute boundary — evaluated at the derivation
            // moment (arrival, an advance step, a resize), stored by
            // the loop so unrelated firings never restart it.
            Phase::Scrolling => Some(tokio::time::Instant::now() + CAROUSEL_STEP),
            Phase::Holding { until, .. } => Some(until),
        }
    }

    /// The window's cells: chars from `scroll` on, clamped to the
    /// printable space — one char of walk per [`CAROUSEL_STEP`].
    pub(super) fn visible(&self, window: usize) -> String {
        let rest = self.tail();
        let (chunk, _) = rest.unicode_truncate(window);
        chunk.to_owned()
    }

    /// The chars from `scroll` on.
    fn tail(&self) -> String {
        self.text.chars().skip(self.scroll).collect()
    }

    /// The tail's width in cells.
    fn tail_width(&self) -> usize {
        self.tail().width()
    }
}

/// THE TENANTS' WAKE: the loop arms the EARLIER of the three stored
/// deadlines — the footer note's, the strip note's, and the goodbye
/// page's (one machine, three tenants) — and the advance arm fires
/// for whichever is due. All `None`: nothing owes a wake — the
/// ADVANCE GATE hands the loop back to the ordinary idle tick (the
/// footer's law, now shared).
pub(super) fn next_carousel_wake(
    footer: Option<tokio::time::Instant>,
    strip: Option<tokio::time::Instant>,
    page: Option<tokio::time::Instant>,
) -> Option<tokio::time::Instant> {
    footer.into_iter().chain(strip).chain(page).min()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use unicode_truncate::UnicodeTruncateStr;
    use unicode_width::UnicodeWidthStr;

    use super::CAROUSEL_HOLD;
    use super::CAROUSEL_STEP;
    use super::Note;
    use super::Phase;
    use super::Seat;
    use super::walks;

    /// A refusal prose of `chars` one-cell letters — the carousel's
    /// fixture.
    fn prose(chars: usize) -> String {
        "x".repeat(chars)
    }

    #[test]
    fn a_wide_note_breathes_at_both_ends_walks_and_restarts() {
        // 100 cells of prose against a 78-cell window: it walks. The
        // cycle OPENS on the head breath — the seat sits still until
        // the breath's wake, the walk then runs one char per step
        // until the tail fits, the tail breathes, and the restart
        // re-seats the head for its own breath before walking again.
        let now = tokio::time::Instant::now();
        let mut note = Note::new(prose(100), now);
        assert!(walks(&note.text, 78), "100 > 78: the note walks");
        let Phase::Holding {
            seat: Seat::Head,
            until: head_breath,
        } = note.phase
        else {
            panic!("the cycle opens on the head breath");
        };
        assert_eq!(head_breath, now + CAROUSEL_HOLD, "the breath is the HOLD");
        assert_eq!(
            note.next_wake(78),
            Some(head_breath),
            "the wake is the breath's end"
        );

        // The head's wake fires the walk's start (the seat unchanged).
        note.advance(78, head_breath);
        assert!(matches!(note.phase, Phase::Scrolling));
        assert_eq!(note.scroll, 0);
        assert!(
            note.visible(78).width() == 78,
            "the window is always full while walking"
        );

        // The walk: 100 − 78 = 22 chars until the tail fits. Step 21
        // still walks; step 22 reaches the end and holds the tail.
        for _ in 0..21 {
            note.advance(78, head_breath);
            assert!(matches!(note.phase, Phase::Scrolling));
        }
        assert_eq!(note.scroll, 21, "one char per step, nothing else");
        let tail = prose(100);
        let (expect, _) = tail.unicode_truncate(78);
        assert_eq!(note.visible(78), expect, "the seat reads the tail");
        note.advance(78, head_breath);
        let Phase::Holding {
            seat: Seat::Tail,
            until: tail_breath,
        } = note.phase
        else {
            panic!("the tail now fits: hold");
        };
        assert!(
            tail_breath >= head_breath + CAROUSEL_HOLD,
            "the tail breathes the whole HOLD"
        );
        assert_eq!(
            note.next_wake(78),
            Some(tail_breath),
            "the wake is the breath's end"
        );

        // The tail's wake fires the restart — back at the head seat,
        // which breathes again before the walk resumes.
        note.advance(78, tail_breath);
        assert_eq!(note.scroll, 0, "the walk restarts from the head");
        let Phase::Holding {
            seat: Seat::Head,
            until: second_breath,
        } = note.phase
        else {
            panic!("the restart re-seats the head breath");
        };
        assert!(second_breath >= tail_breath + CAROUSEL_HOLD);
        assert_eq!(note.next_wake(78), Some(second_breath));
        note.advance(78, second_breath);
        assert!(matches!(note.phase, Phase::Scrolling), "the walk resumes");
    }

    #[test]
    fn a_static_note_owes_no_wake_and_never_moves() {
        // The ADVANCE GATE's law: a note that fits the printable
        // space is static — no wake owed (the loop keeps the ordinary
        // idle tick), and an advance step (defensively fired, or a
        // resize shrinking the world under it — the gate re-checks)
        // neither moves the seat nor flips the phase. Exactly
        // window-wide fits: only WIDER walks.
        let now = tokio::time::Instant::now();
        let mut note = Note::new(prose(78), now);
        assert!(
            !walks(&note.text, 78),
            "exactly the window's width fits — static"
        );
        assert_eq!(note.next_wake(78), None, "static: no wake owed");
        let seat = note.visible(78);
        note.advance(78, now);
        assert_eq!(note.visible(78), seat, "the seat never moves");
        assert!(
            matches!(
                note.phase,
                Phase::Holding {
                    seat: Seat::Head,
                    ..
                }
            ),
            "the gate holds the phase wherever it stands"
        );

        // The same prose in a narrower window walks — the gate is the
        // geometry's, not the text's. Its first wake is the head
        // breath's end, set at the arrival.
        assert!(walks(&note.text, 77));
        assert_eq!(
            note.next_wake(77),
            Some(now + CAROUSEL_HOLD),
            "a walker's first wake is its opening breath"
        );
    }

    #[test]
    fn the_freshest_refusal_resets_the_walk() {
        // LATEST-WINS: the arrival arm REPLACES a standing note
        // whole — the exact assignment `note = Some(Note::new(..))` —
        // so the freshest refusal speaks from the head (on a fresh
        // breath); the old walk's position never bleeds into the new
        // prose (a constructor that carried a seat across arrivals
        // starves here).
        let now = tokio::time::Instant::now();
        let mut note = Note::new(prose(100), now);
        note.advance(78, now); // the head breath spent
        note.advance(78, now);
        note.advance(78, now);
        assert_eq!(note.scroll, 2);

        // The arrival: the assignment the loop performs on a fresh
        // refusal.
        note = Note::new(prose(90), now);
        assert_eq!(note.scroll, 0, "the walk starts from the head");
        assert!(
            matches!(
                note.phase,
                Phase::Holding {
                    seat: Seat::Head,
                    ..
                }
            ),
            "the fresh prose breathes before walking"
        );
        assert_eq!(note.visible(78).width(), 78, "the new prose fills the row");
        assert_eq!(
            note.next_wake(78),
            Some(now + CAROUSEL_HOLD),
            "the fresh walk's first wake is its breath"
        );
    }

    /// THE CADENCE, PINNED: the breath (the head and tail seats) is
    /// 3 seconds — long enough to read the prose at rest — and the
    /// walk is 150ms per char — brisk enough to read as walking. The
    /// ruling, pinned against drift: the rest of the suite reads the
    /// SYMBOLS (breath == HOLD, steps counted, not timed), so these
    /// two values move only here. Both tenants share the consts — the
    /// footer's refusal note and the strip's resize-lock warning are
    /// one machine.
    #[test]
    fn the_carousels_cadence_is_breath_3s_walk_150ms() {
        assert_eq!(CAROUSEL_HOLD, Duration::from_secs(3), "the breath");
        assert_eq!(CAROUSEL_STEP, Duration::from_millis(150), "the walk");
    }

    /// THE TENANTS' WAKE, PINNED: the loop arms the EARLIER of the
    /// three stored deadlines — any one tenant alone arms its own,
    /// several arm the sooner, and all `None` arm nothing (the
    /// ADVANCE GATE's shared face).
    #[test]
    fn the_tenants_wake_is_the_earlier_of_the_three() {
        let early = tokio::time::Instant::now();
        let late = early + Duration::from_secs(5);
        assert_eq!(
            super::next_carousel_wake(Some(late), None, None),
            Some(late),
            "one tenant alone: its own deadline arms"
        );
        assert_eq!(
            super::next_carousel_wake(None, Some(late), None),
            Some(late),
            "the strip alone: its own deadline arms"
        );
        assert_eq!(
            super::next_carousel_wake(None, None, Some(late)),
            Some(late),
            "the page alone: its own deadline arms"
        );
        assert_eq!(
            super::next_carousel_wake(Some(late), Some(early), None),
            Some(early),
            "both standing: the EARLIER arms"
        );
        assert_eq!(
            super::next_carousel_wake(None, Some(late), Some(early)),
            Some(early),
            "three tenants: the EARLIER arms"
        );
        assert_eq!(
            super::next_carousel_wake(None, None, None),
            None,
            "neither owing: the loop keeps the idle tick"
        );
    }
}
