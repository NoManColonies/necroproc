//! The ripple: a state change ripples its row, tinted toward the
//! new state — the tree's rows and the table's, the bare windows'
//! too (they draw the same widgets). The sight rides the dashboard's
//! own paint ([`Ripples::sight`] at the render's head): every
//! summary diffs against the last-seen state, by name, and a changed
//! state births that row's ripple toward the NEW state's tint — the
//! first paint seeding silently (a state that changed before the
//! dashboard was ever shown is no change), an arrival rippling on, a
//! released name forgotten.
//!
//! THE SKETCH IS THE LAW (the user's, read by model; the peak the
//! user's 0.6 ruling, the tree's origin the user's amendment): the
//! tip stands at the row's ORIGIN and rises 120‰ a frame for five
//! frames (120 → 600); then the front leaves the origin one sketch
//! cell a frame, its tip falling 25‰ a cell, a TENT of 200‰ a cell —
//! so a column's strength is `tip − 200·|d − k|`‰, `d` its distance
//! from the origin, and the table's ring travels outward BOTH ways
//! from the middle ([`Origin::Centre`]) while the tree's ONE front
//! travels rightward from the row's left edge, the intensity falling
//! as it goes ([`Origin::Left`]), the origin dimming behind the
//! passing front (empty from the ninth frame). THE STRETCH (the
//! user's ruling): the mapped span IS twenty sketch cells — the
//! table's half-width, the tree's text extent measured from its left
//! edge — so the ripple spans the row's own extent — the TABLE's
//! whole stripe, the TREE's text only (the centered words, their
//! nesting indent left on the wash) — and lasts the same on every
//! terminal. THE ARITHMETIC is integer throughout (the ramps' own
//! law): permille strengths, [`theme::mix`]'s lerp, the frame the
//! CLOCK's (`n` = elapsed over [`FRAME_STEP`], floored — a redraw
//! burst cannot fast-forward it, a slow terminal drops frames).
//! Twenty-four painted frames (≈385ms), spent at the twenty-fifth;
//! the tip carries 125‰ into the last, the heal frame clearing it.
//!
//! THE RIPPLES STACK (the monitor swap's own law, a layer a swap):
//! every change births its own ripple and all fly at once, the pile
//! self-bounding (each paint prunes the spent) — and where their
//! tents share a column the NEWEST ripple's tint and strength show,
//! never a blend, never the stronger's: a newborn's small foot
//! punches through an elder's bright tent at the origin, so
//! `idle → summoning → alive` reads as cyan rings travelling out
//! under a green bloom.

use std::collections::HashMap;
use std::collections::HashSet;
use std::time::Duration;
use std::time::Instant;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;

use crate::entity::ProcessName;
use crate::entity::State;
use crate::wire::ProcessSummary;

use super::theme;

/// The peak strength — 600‰, the user's 0.6: the swell's summit and
/// the tent's cap. The mix never reaches the pure tint.
const PEAK: i32 = 600;

/// The ripple's frame beat — ≈60Hz, between the sweep's 4ms and the
/// throb's 120ms. The sketch carries no clock; this is the flagged
/// default. Twenty-four frames ≈ 385ms.
const FRAME_STEP: Duration = Duration::from_millis(16);

/// The frames a ripple paints (`n = 0..=23`); spent at the
/// twenty-fifth — the flight ends with the tip still carrying 125‰
/// on the nineteenth cell, the heal frame clearing it.
const FRAMES: u32 = 24;

/// The swell's length: the tip holds the origin five frames, rising
/// [`SWELL_RISE`] a frame (120 → 600), before the travel starts.
const SWELL_FRAMES: u32 = 5;

/// The swell's rise — the [`PEAK`] spent evenly over the swell's
/// five frames, 120‰ a frame.
const SWELL_RISE: i32 = 120;

/// The tent's slope — 200‰ per sketch cell, each front's shoulders.
const SLOPE: i32 = 200;

/// The tip's fall — 25‰ per sketch cell of travel; the peak no
/// longer spends itself before the edge: 125‰ still in the tip at
/// the nineteenth cell, the last painted, and the heal frame clears
/// it.
const FALL: i32 = 25;

/// The ripple's origin — the table's rows ripple from the MIDDLE
/// out, the ring travelling both ways ([`Origin::Centre`]); the
/// tree's rows ripple from the row's LEFT edge, one front travelling
/// rightward with the intensity falling as it goes ([`Origin::Left`],
/// the user's amendment). The bare windows' tree renders through the
/// same body, so the origin rides one seat.
pub(crate) enum Origin {
    /// The strip's middle: `d100` measures over the half-width, the
    /// tent riding both ways.
    Centre,
    /// The strip's left edge: `d100` measures over the whole width,
    /// the one front travelling rightward.
    Left,
}

/// One row's flying ripple: the row's owner, the tint the NEW state
/// speaks, and the birth instant (frame 0 of the sight's own `now`).
struct Ripple {
    name: ProcessName,
    tint: Color,
    born: Instant,
}

/// The dashboard's ripples: the flying pile and the last-seen states.
/// Lives on the [`super::DashboardDriver`], so the round-trip keeps
/// it (a hidden dashboard's sight recedes whole; on return the first
/// sight diffs against the last-seen truth).
pub(crate) struct Ripples {
    /// The flying pile — every change's own ripple, all at once,
    /// pruned of the spent at every sight.
    flying: Vec<Ripple>,
    /// The last-seen state, by name — the sight's diff basis. A name
    /// absent from a sight is forgotten (its return ripples again).
    seen: HashMap<ProcessName, State>,
}

impl Ripples {
    /// The empty pile: the first sight seeds silently, whatever the
    /// world holds (a state that changed before the dashboard was
    /// ever shown is no change).
    pub(crate) fn new() -> Self {
        Self {
            flying: Vec::new(),
            seen: HashMap::new(),
        }
    }

    /// THE SIGHT — the paint's own diff, run at the render's head:
    /// the spent pruned, then every summary's state against the
    /// last-seen, a change (or an arrival) birthing that row's ripple
    /// toward the new state's tint, born at the sight's `now`. THE
    /// FIRST SIGHT RECORDS SILENTLY. A comparison is `State`'s own
    /// equality — a payload change (the degraded cause, the crash
    /// reason) is a change, the row's word changing with it. ONE
    /// `now`, captured at the render's head, serves the sight and the
    /// wash alike.
    pub(crate) fn sight(&mut self, summaries: &[ProcessSummary], now: Instant) {
        // THE PILE'S SELF-BOUND: the spent leave at the sight (every
        // paint sights, so a spent ripple never outlives a frame).
        self.flying.retain(|ripple| frame_of(ripple, now) < FRAMES);
        // THE FIRST PAINT SEEDS SILENTLY: record and ripple nothing.
        if self.seen.is_empty() {
            for summary in summaries {
                self.seen
                    .insert(summary.name.clone(), summary.state.clone());
            }
            return;
        }
        // A RELEASED NAME IS FORGOTTEN (its return ripples again).
        let present: HashSet<&ProcessName> = summaries.iter().map(|s| &s.name).collect();
        self.seen.retain(|name, _| present.contains(name));
        for summary in summaries {
            let changed = self
                .seen
                .get(&summary.name)
                .is_none_or(|seen| *seen != summary.state);
            self.seen
                .insert(summary.name.clone(), summary.state.clone());
            if changed {
                self.flying.push(Ripple {
                    name: summary.name.clone(),
                    tint: tint(&summary.state),
                    born: now,
                });
            }
        }
    }

    /// One row's wash — the strip's columns tinted toward the row's
    /// flying ripples, NEWEST first: a column takes the first ripple
    /// that covers it (never a blend, never the stronger's), mixed
    /// from the cell's own backdrop. The base is the render's own
    /// truth — the wash sits at the body render's tail, after the
    /// stripes and the words have landed — and a non-RGB backdrop
    /// reads as the page's wash. ONLY the bg moves: the fg, the
    /// marks, the stripes' order untouched. THE ORIGIN picks the
    /// mapping: [`Origin::Centre`] measures `d100` from the strip's
    /// middle over its half-width — the table's whole stripe, the
    /// ring both ways; [`Origin::Left`] measures from the strip's
    /// left edge over its whole width — the tree's text, the one
    /// front travelling rightward.
    pub(crate) fn wash(
        &self,
        buf: &mut Buffer,
        strip: Rect,
        owner: &ProcessName,
        now: Instant,
        origin: Origin,
    ) {
        // The row's own ripples, newest to oldest, each with its
        // frame's (front, tip).
        let flying: Vec<(i32, i32, Color)> = self
            .flying
            .iter()
            .rev()
            .filter(|ripple| ripple.name == *owner)
            .filter_map(|ripple| {
                let n = frame_of(ripple, now);
                phase(n).map(|(k, tip)| (k, tip, ripple.tint))
            })
            .collect();
        if flying.is_empty() || strip.width == 0 {
            return;
        }
        // THE STRETCH: the mapped span is twenty sketch cells —
        // `d100` is the column's distance in hundredths of a cell,
        // floored, and the tent rides it. A 41-column strip maps one
        // column a cell — the sketch itself. The centre maps the
        // half-width (the tent both ways); the left edge maps the
        // whole width (the one front's rightward travel).
        let (from, span) = match origin {
            Origin::Centre => (
                i32::from(strip.x) + i32::from(strip.width / 2),
                i32::from(strip.width / 2).max(1),
            ),
            Origin::Left => (i32::from(strip.x), i32::from(strip.width)),
        };
        for x in strip.x..strip.x + strip.width {
            let d100 = (i32::from(x) - from).abs() * 2000 / span;
            for (k, tip, tint) in &flying {
                let permille = strength(*tip, *k, d100);
                if permille > 0 {
                    let cell = &mut buf[(x, strip.y)];
                    let base = match cell.bg {
                        Color::Rgb(..) => cell.bg,
                        _ => theme::page(),
                    };
                    cell.set_bg(theme::mix(base, *tint, permille));
                    break;
                }
            }
        }
    }

    /// The earliest boundary among the flying — `born + (n+1)·
    /// FRAME_STEP` while a ripple lives (`None` once none fly; the
    /// wake past the twenty-fourth frame is the heal: the frame after
    /// it repaints the base). Derived at the render's tail, ONE `now`
    /// serving sight, wash and beat.
    pub(crate) fn next_wake(&self, now: Instant) -> Option<Instant> {
        self.flying
            .iter()
            .filter_map(|ripple| {
                let n = frame_of(ripple, now);
                (n < FRAMES).then_some(ripple.born + FRAME_STEP * (n + 1))
            })
            .min()
    }

    /// The flying pile's size (the pins' read).
    #[cfg(test)]
    pub(crate) fn flying_count(&self) -> usize {
        self.flying.len()
    }

    /// The youngest ripple's owner, tint and birth (the pins' read —
    /// panics while none fly, which is its own assertion).
    #[cfg(test)]
    pub(crate) fn newest(&self) -> (&ProcessName, Color, Instant) {
        let ripple = self.flying.last().expect("a ripple flies");
        (&ripple.name, ripple.tint, ripple.born)
    }
}

/// The frames since a ripple's birth — the elapsed over the step,
/// integer division: the frame is the CLOCK's, never a counter's (a
/// redraw burst cannot fast-forward it; a slow terminal drops
/// frames).
fn frame_of(ripple: &Ripple, now: Instant) -> u32 {
    (now.saturating_duration_since(ripple.born).as_millis() / FRAME_STEP.as_millis()) as u32
}

/// The state's ripple tint — the palette's families as backdrops:
/// alive green; the five `*-ing` states the working cyan (the list
/// named two, the palette speaks five); the degraded run and the
/// deps-failed hold the warning yellow, beside each other, as their
/// own glyph and word do; the corpse the crashed red; the quiet and
/// dying the comment grey ([`theme::dim_text()`] — the list's "dim":
/// the palette's dim is a modifier, and a backdrop needs a colour).
pub(crate) fn tint(state: &State) -> Color {
    match state {
        State::Alive => theme::alive_backdrop(),
        State::Summoning
        | State::Rising
        | State::RetryingDeps
        | State::Restarting
        | State::SwappingPreset(_) => theme::working_backdrop(),
        State::Degraded(_) | State::DepsFailed => theme::degraded_backdrop(),
        State::Crashed(_) => theme::crashed_backdrop(),
        State::Idle | State::Done | State::Banished | State::Dying => theme::dim_text(),
    }
}

/// THE SKETCH'S LAW, one frame: `n` the frames since birth answers
/// `(k, tip)` — the front's sketch cells from the origin and the
/// tip's strength in permille. THE SWELL (frames 0–4): the front at
/// the origin, the tip rising 120‰ a frame (120 → 600). THE TRAVEL
/// (frame 5 on): `k = n − 4`, the tip falling 25‰ a cell — 125‰ at
/// the nineteenth, and `None` from the twenty-fifth frame: spent,
/// the heal frame clearing what the tip still carries.
pub(crate) fn phase(n: u32) -> Option<(i32, i32)> {
    if n >= FRAMES {
        return None;
    }
    let n = i32::try_from(n).ok()?;
    Some(if n < i32::try_from(SWELL_FRAMES).unwrap_or(5) {
        (0, SWELL_RISE * (n + 1))
    } else {
        let k = n - (i32::try_from(SWELL_FRAMES).unwrap_or(5) - 1);
        (k, PEAK - FALL * k)
    })
}

/// One column's strength in permille — the tent: `tip − SLOPE·
/// |d − k|` with `d100` the column's distance from the origin in
/// hundredths of a cell and `100·k` the front's — 2‰ a hundredth,
/// the 200‰-a-cell slope — floored at zero and capped at the peak.
/// The tent stands around the front — both sides of the middle for
/// the table's rows, the one side for the tree's left-born travel —
/// the origin dimming behind the passing ring.
pub(crate) fn strength(tip: i32, k: i32, d100: i32) -> u16 {
    tip.saturating_sub(SLOPE * (d100 - 100 * k).abs() / 100)
        .clamp(0, PEAK) as u16
}
