//! The pager: the landing pages' slide — the one animation the
//! screen switch earns. The pages' order on the axis (dashboard,
//! monitor, log) speaks the flight's direction alone; the flight's
//! band is the two pages ADJACENT — the transition is ONE offset
//! easing toward its target, the camera panning exactly one width
//! from the outgoing page to the incoming
//! one while both render live beneath it (the drivers persist — the
//! rows keep tracking the hub through the flight). tachyonfx drives
//! the offset (its easing on the elapsed fraction — a pager the
//! render loop steps per tick), never a fire-and-forget effect: the
//! RE-SWITCH law needs the engine. Switching again mid-flight FLIPS
//! THE TARGET and mirrors the clock — the symmetric easing landing
//! the new offset exactly on the rendered position, the composition
//! reversing smoothly from wherever it is (no reset, no snap, no
//! queue). The completion lands the ARRIVAL: the incoming driver
//! re-syncs from the current summaries (the activation rule) and the
//! pager retires. The camera composes the CONTENT band alone — the
//! strip, the horde line, and the footer stay anchored; modals float
//! as ever. Pure — the tests own the math (the golden renders live
//! beside the view).

use std::time::Duration;

use ratatui::buffer::Buffer;
use tachyonfx::Interpolation;
use tokio::time::Instant;

use super::driver::Tab;

/// The slide's frame cadence: the loop wakes this fast while a
/// flight runs (navigation never stalls), silent the moment it ends.
/// It divides [`PAGER_DURATION`] whole, so the flight lands exactly
/// on its end — thirty beats, no overrun (the swap's own
/// discipline).
pub(crate) const PAGER_TICK: Duration = Duration::from_millis(8);

/// How long the whole slide runs. The whole flight — the user's one
/// number: visible but bounded at the tick's cadence (a 5–10ms total
/// would be sub-frame, the slide never painting; seconds would hold
/// navigation hostage). A flick, not a production.
pub(crate) const PAGER_DURATION: Duration = Duration::from_millis(240);

/// The flight's easing: the hermite smooth step — smooth
/// acceleration and deceleration, and SYMMETRIC (`f(1 − t) = 1 −
/// f(t)`), which is the re-switch law's engine: the mirrored clock
/// lands the flipped flight exactly on the rendered position.
const EASE: Interpolation = Interpolation::SmoothStep;

/// THE OUTCOME BAND: the easing's tail decelerates — the camera's
/// last ticks park a cell or three short of the landing, each parked
/// frame showing the outgoing page's border cells lingering at the
/// glass's edge until the arrival pops them (the artifact). So
/// within this band of the incoming seat the flight composes THE
/// OUTCOME: the last frames of the flight are the landing itself,
/// the arrival lands on pixels identical to the frame before it,
/// and no outgoing cell ever paints inside the band. The declared
/// cost: a flip landing the camera inside the band jumps those
/// cells at the gesture's own instant.
const OUTCOME_BAND: i32 = 4;

/// One screen switch's flight: the page leaving, the page arriving,
/// and the real-time clock the easing reads (the stored-deadline
/// discipline — the loop's tick reads the elapsed, the draw never
/// steps a private counter).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pager {
    /// The page the camera is leaving.
    from: Tab,
    /// The page the camera is arriving at — the session's truth from
    /// the arm's instant (the keys, the strip's labels, the footer
    /// all answer the destination while the glass still travels).
    to: Tab,
    /// The flight's start instant. A flip mirrors it (`now −
    /// remaining`), so the eased offset continues from its current
    /// value.
    started_at: Instant,
}

/// A page's seat on the axis: the dashboard home, the monitor one
/// step right, the log two, the setting three — the seats' ORDER
/// names the flight's direction alone; the pan itself is one band
/// (see [`Pager::offsets`]).
fn pos(tab: Tab) -> f32 {
    match tab {
        Tab::Dashboard => 0.0,
        Tab::Monitor => 1.0,
        Tab::Logs => 2.0,
        Tab::Setting => 3.0,
    }
}

impl Pager {
    /// Arm a flight: `from` is the page up (the session's old
    /// active), `to` the gesture's target, `started_at` the arm's
    /// instant — the flight's first frame composes at offset 0 (the
    /// outgoing page whole, the incoming one a step offscreen).
    pub(crate) fn arm(from: Tab, to: Tab, started_at: Instant) -> Self {
        Self {
            from,
            to,
            started_at,
        }
    }

    /// The page leaving the glass.
    pub(crate) fn from(&self) -> Tab {
        self.from
    }

    /// The page arriving.
    pub(crate) fn to(&self) -> Tab {
        self.to
    }

    /// THE RE-SWITCH: the target flips, the clock mirrors — the new
    /// elapsed is the old one's complement, and the symmetric easing
    /// lands the new offset exactly on the rendered position (the
    /// camera never jumps). The one-band flights make this general:
    /// ANY target's flight composes at the flip instant exactly the
    /// rendered glass swapped whole — the incoming page departing
    /// from its painted columns — not just the pair's own reversal.
    /// A flip to the flight's own target is a no-op (the gesture
    /// that opened the slide pressed again).
    pub(crate) fn flip(&mut self, to: Tab, now: Instant) {
        if to == self.to {
            return;
        }
        let elapsed = now.saturating_duration_since(self.started_at);
        let remaining = PAGER_DURATION.saturating_sub(elapsed);
        self.from = self.to;
        self.to = to;
        self.started_at = now - remaining;
    }

    /// Whether the flight has run its duration — the ARRIVAL: the
    /// pager retires, the incoming driver re-syncs, the glass is one
    /// page whole again.
    pub(crate) fn done(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started_at) >= PAGER_DURATION
    }

    /// The eased offset `p ∈ [0, 1]` — the camera's progress from the
    /// outgoing page to the incoming one, the easing applied, clamped
    /// to the flight's ends (a stalled world — the freeze page —
    /// lands the landing whole, never a century's alpha).
    pub(crate) fn progress(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.started_at);
        let t = (elapsed.as_secs_f32() / PAGER_DURATION.as_secs_f32()).clamp(0.0, 1.0);
        EASE.alpha(t)
    }

    /// The two pages' x offsets at progress `p`, on a content band
    /// `width` wide. THE FLIGHT'S BAND IS THE TWO PAGES ADJACENT:
    /// the camera pans exactly ONE width, the axis' seat order
    /// naming the direction (the dashboard exits LEFT and the page
    /// ahead slides in from the right on a trip out, the mirror on
    /// a trip home) — a two-stop jump never walks the middle page's
    /// seat, the blank band the absolute seats would open mid-flight
    /// being the artifact this shape kills. The camera rounds ONCE,
    /// both offsets deriving from the one integer — the two slices
    /// always tile the band, no gap (the offsets exactly one width
    /// apart, every frame) — and SITS AT THE INCOMING SEAT within
    /// [`OUTCOME_BAND`] of it: the flight's last frames compose the
    /// outcome whole (both blits then paint the incoming page alone
    /// — the outgoing offset is a full width offscreen, every cell
    /// clipped).
    pub(crate) fn offsets(&self, p: f32, width: u16) -> (i32, i32) {
        let w = width as i32;
        let step = if pos(self.from) < pos(self.to) { w } else { -w };
        let to_seat = step;
        let raw = (step as f32 * p).round() as i32;
        let camera = if (raw - to_seat).abs() <= OUTCOME_BAND {
            to_seat
        } else {
            raw
        };
        (-camera, to_seat - camera)
    }
}

/// THE CAMERA'S BLIT: one page's glass re-drawn onto the frame at
/// the offset — the source's cells land `offset` cells right of
/// their own columns, the cells leaving the band dropped. The
/// bounds-checked copy is the pager's whole rendering story: the
/// page fns never paint shifted rects (their internal laws — the
/// dashboard's width gates, the pane's body budget — always see
/// their true width).
pub(crate) fn blit(dst: &mut Buffer, page: &Buffer, offset: i32) {
    let band = dst.area;
    for y in page.area().top()..page.area().bottom() {
        for x in page.area().left()..page.area().right() {
            let screen_x = x as i32 + offset;
            if screen_x < band.left() as i32 || screen_x >= band.right() as i32 {
                continue;
            }
            dst[(screen_x as u16, y)] = page[(x, y)].clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::Instant as TokInstant;

    use super::*;

    /// `T0` — the tests' arm instant, a fixed point in the session's
    /// past; every tick reads a real instant offset from it.
    fn t0() -> TokInstant {
        TokInstant::now()
    }
    /// The eased reads carry f32's hair — a tolerance, not an eq.
    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    /// THE DIRECTION LAW, trip out: the camera pans left — the
    /// dashboard exits LEFT (its offset zero, then negative), the
    /// monitor slides in from the right (a step offscreen, then
    /// closing). The entry edges pinned at the arm's own instant.
    #[test]
    fn the_trip_out_exits_left_and_enters_from_the_right() {
        let pager = Pager::arm(Tab::Dashboard, Tab::Monitor, t0());
        let now = t0();

        // THE ENTRY EDGE: offset 0 — the outgoing page whole, the
        // incoming one exactly one band offscreen.
        assert!(near(pager.progress(now), 0.0), "the flight starts at rest");
        assert_eq!(pager.offsets(0.0, 40), (0, 40), "the entry edges");

        // HALFWAY: the dashboard's tail on the left half, the
        // monitor's head on the right half.
        let (from_x, to_x) = pager.offsets(0.5, 40);
        assert_eq!(from_x, -20, "the dashboard exits left");
        assert_eq!(to_x, 20, "the monitor enters from the right");

        // THE LANDING EDGE: the monitor whole, the dashboard gone.
        assert_eq!(pager.offsets(1.0, 40), (-40, 0));
    }

    /// THE DIRECTION LAW, trip home: the mirror — the monitor exits
    /// RIGHT, the dashboard slides in from the left. The commute
    /// symmetric, bit for bit.
    #[test]
    fn the_trip_home_mirrors_the_trip_out() {
        let pager = Pager::arm(Tab::Monitor, Tab::Dashboard, t0());

        assert_eq!(pager.offsets(0.0, 40), (0, -40), "the entry edges");
        let (from_x, to_x) = pager.offsets(0.5, 40);
        assert_eq!(from_x, 20, "the monitor exits right");
        assert_eq!(to_x, -20, "the dashboard enters from the left");
        assert_eq!(pager.offsets(1.0, 40), (40, 0), "the landing edges");
    }

    /// THE LONG JUMP: dashboard -> log skips the monitor's seat, and
    /// the flight never walks it — the two pages fly ADJACENT, their
    /// offsets exactly one width apart on every frame (the slices
    /// tile the band; the blank middle band the absolute seats
    /// opened mid-flight is the artifact this kills). The direction
    /// still the ring's: forward exits left, the mirror home.
    #[test]
    fn the_long_jump_flies_the_two_pages_adjacent() {
        let away = Pager::arm(Tab::Dashboard, Tab::Logs, t0());
        assert_eq!(away.offsets(0.0, 40), (0, 40), "the birth");
        let (from_x, to_x) = away.offsets(0.5, 40);
        assert_eq!(from_x, -20, "the dashboard exits left");
        assert_eq!(to_x, 20, "the log enters from the right");
        assert_eq!(to_x - from_x, 40, "adjacent every frame — no middle seat");
        assert_eq!(away.offsets(1.0, 40), (-40, 0), "the landing");

        // The mirror home: the log exits right, the dashboard
        // slides in from the left — one band, never two.
        let home = Pager::arm(Tab::Logs, Tab::Dashboard, t0());
        assert_eq!(home.offsets(0.0, 40), (0, -40), "the birth");
        let (from_x, to_x) = home.offsets(0.5, 40);
        assert_eq!(from_x, 20, "the log exits right");
        assert_eq!(to_x, -20, "the dashboard enters from the left");
        assert_eq!(from_x - to_x, 40, "adjacent every frame — no middle seat");
        assert_eq!(home.offsets(1.0, 40), (40, 0), "the landing");
    }

    /// THE FLIP'S GENERALITY: a flip to the flight's THIRD page —
    /// dashboard -> log midway, the monitor named — mirrors the
    /// clock into a flight whose composition is the rendered glass
    /// swapped whole: the log departing from its exact painted
    /// columns, the monitor arriving where the dashboard showed.
    /// The one-band flights are what make ANY target continuous,
    /// not just the pair's own reversal.
    #[test]
    fn the_flip_to_a_third_page_continues_from_the_rendered_glass() {
        let start = t0();
        let mut pager = Pager::arm(Tab::Dashboard, Tab::Logs, start);
        let half = start + Duration::from_millis(120);
        let (from_x, to_x) = pager.offsets(0.5, 40);
        assert_eq!((from_x, to_x), (-20, 20), "the flight is halfway");

        pager.flip(Tab::Monitor, half);
        assert_eq!(pager.from(), Tab::Logs, "the log now departs");
        assert_eq!(pager.to(), Tab::Monitor, "the monitor now arrives");
        let (from_x, to_x) = pager.offsets(pager.progress(half), 40);
        assert_eq!(from_x, 20, "the log departs from its painted columns");
        assert_eq!(to_x, -20, "the monitor arrives where the dashboard showed");
    }

    /// THE CLOCK: the eased progress rides the real elapsed — rest at
    /// the arm, half at the half-duration, clamped at and past the
    /// end (a stalled world lands whole) — and `done` speaks the
    /// arrival exactly at the duration's boundary.
    #[test]
    fn the_flight_eases_clamps_and_lands() {
        // ONE clock basis: the arm and every read share the same
        // instant — a separate now() per read carries its own gap,
        // and the half's pin crosses the tolerance on a stall.
        let start = t0();
        let pager = Pager::arm(Tab::Dashboard, Tab::Monitor, start);
        assert!(
            !pager.done(start + Duration::from_millis(1)),
            "a fresh flight owes its duration"
        );
        assert!(
            pager.done(start + PAGER_DURATION),
            "the arrival lands exactly at the boundary"
        );
        assert!(
            pager.done(start + PAGER_DURATION * 2),
            "a stalled world arrives whole"
        );
        assert!(
            near(pager.progress(start + Duration::from_millis(120)), 0.5),
            "the smooth step reads a half at the half"
        );
        assert_eq!(
            pager.progress(start + PAGER_DURATION * 5),
            1.0,
            "the progress clamps at the landing"
        );
    }

    /// THE RE-SWITCH: flipping mid-flight swaps the pages and mirrors
    /// the clock — the camera's position the INSTANT of the flip is
    /// the flight's own (no snap), and the mirrored flight lands
    /// home exactly one half-duration later. A flip to the flight's
    /// own target is a no-op.
    #[test]
    fn the_re_switch_flips_the_target_and_continues_from_where_it_is() {
        // ONE clock basis: the arm, the half, and the landing all
        // read from it — the boundary asserts stay exact.
        let start = t0();
        let mut pager = Pager::arm(Tab::Dashboard, Tab::Monitor, start);
        let half = start + Duration::from_millis(120);
        assert!(near(pager.progress(half), 0.5), "the flight is halfway");
        let (from_x, _) = pager.offsets(0.5, 40);
        let camera_before = -from_x; // the camera's own column

        pager.flip(Tab::Dashboard, half);
        assert_eq!(pager.from(), Tab::Monitor, "the monitor now departs");
        assert_eq!(pager.to(), Tab::Dashboard, "the dashboard now arrives");
        let (from_x, to_x) = pager.offsets(pager.progress(half), 40);
        assert_eq!(40 - from_x, camera_before, "the camera never jumps");
        assert_eq!(from_x, 20, "the monitor exits right from the flip");
        assert_eq!(to_x, -20, "the dashboard slides home from the flip");

        // The mirrored flight lands one half-duration after the flip.
        let arrival = half + Duration::from_millis(120);
        assert!(pager.done(arrival), "the mirrored clock lands home");
        assert_eq!(pager.offsets(pager.progress(arrival), 40), (40, 0));

        // THE NO-OP: a flip to the standing target keeps everything.
        let mut pager = Pager::arm(Tab::Dashboard, Tab::Monitor, t0());
        pager.flip(Tab::Monitor, t0());
        assert_eq!(pager.from(), Tab::Dashboard);
        assert_eq!(pager.to(), Tab::Monitor);
    }

    /// THE OUTCOME BAND: within four cells of the incoming seat the
    /// flight composes the outcome — the incoming page whole, the
    /// outgoing page's border cells never painting at the glass's
    /// edge (the easing's tail parks the camera there, and a parked
    /// sliver that lingers until the arrival pops it is the
    /// artifact). The motion above the band is real: nine cells out,
    /// the page still travels, and the birth sits on the outgoing
    /// seat untouched. The mirror, bit for bit, both directions.
    #[test]
    fn the_landing_band_composes_the_outcome() {
        // THE TRIP HOME: the monitor leaves right — the artifact's
        // direction. The parked frames (the camera one and three
        // cells short) both compose the dashboard whole.
        let home = Pager::arm(Tab::Monitor, Tab::Dashboard, t0());
        assert_eq!(home.offsets(0.9875, 80), (80, 0), "the parked landing");
        assert_eq!(home.offsets(0.9625, 80), (80, 0), "the crawl frame");
        assert_eq!(home.offsets(0.8875, 80), (71, -9), "the motion is real");
        assert_eq!(home.offsets(0.0, 80), (0, -80), "the birth is untouched");

        // THE TRIP OUT: the monitor enters from the right — the same
        // band seats the camera on the monitor's side of the story.
        let away = Pager::arm(Tab::Dashboard, Tab::Monitor, t0());
        assert_eq!(away.offsets(0.9625, 80), (-80, 0), "the mirrored crawl");
        assert_eq!(away.offsets(0.8875, 80), (-71, 9), "the mirrored motion");
    }

    /// THE BLIT: a page's glass re-drawn at the offset — the cells
    /// land where the camera puts them, the cells leaving the band
    /// dropped, and a negative offset (the exit) clips the page's
    /// head. The copy is exact, bounds checked both sides.
    #[test]
    fn the_blit_slices_the_glass_at_its_offset() {
        let band = Buffer::empty(ratatui::layout::Rect::new(0, 0, 4, 1));
        let mut page = Buffer::empty(ratatui::layout::Rect::new(0, 0, 4, 1));
        for (index, glyph) in ["a", "b", "c", "d"].iter().enumerate() {
            page[(index as u16, 0)]
                .set_symbol(glyph)
                .set_style(ratatui::style::Style::new());
        }

        // Offset 0: the page whole.
        let mut dst = band.clone();
        blit(&mut dst, &page, 0);
        let glyphs: String = (0..4).map(|x| dst[(x, 0)].symbol()).collect();
        assert_eq!(glyphs, "abcd");

        // The exit: shifted one left, the page's head clipped.
        let mut dst = band.clone();
        blit(&mut dst, &page, -1);
        let glyphs: String = (0..4).map(|x| dst[(x, 0)].symbol()).collect();
        assert_eq!(glyphs, "bcd ", "the head leaves, the tail drops");

        // The entry: shifted one right, the page's tail clipped.
        let mut dst = band.clone();
        blit(&mut dst, &page, 1);
        let glyphs: String = (0..4).map(|x| dst[(x, 0)].symbol()).collect();
        assert_eq!(glyphs, " abc");
    }
}
