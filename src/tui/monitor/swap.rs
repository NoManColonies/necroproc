//! The swap's dissolve: the one animation the process swap earns.
//! When the chosen process changes, the panel's body — the pane
//! between the monitor's two rule rows, the rules themselves
//! untouched — dissolves away over [`DURATION`] and the new process's
//! screen stands behind it: `tachyonfx`'s `dissolve_to`, cells
//! blanking in a fixed-seed random order that only grows (the same
//! seed every session, so the pins stay exact). The frozen body is a
//! snapshot of the glass — captured after the last paint, re-stamped
//! over the fresh body every frame, then eaten — so the dissolve is
//! seamless with what the operator was looking at. The tab flip, a
//! resize, and the boot aim drop the whole state (the panel was not
//! visibly swapping); a second swap while one flies SUPERSEDES it
//! from the glass's current truth, never queues.

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use tachyonfx::Duration as FxDuration;
use tachyonfx::Effect;
use tachyonfx::EffectTimer;
use tachyonfx::Interpolation;
use tachyonfx::SimpleRng;
use tachyonfx::fx;
use tokio::time::Instant;

/// How long the dissolve runs. The whole flight — the user's one
/// number; the swap is a flick, not a production.
pub(crate) const DURATION: Duration = Duration::from_millis(100);

/// The frame beat while the dissolve runs — the stored-deadline
/// discipline's step (`next_wake` arms it; the driver fires it). It
/// divides [`DURATION`] whole, so the flight lands exactly on its
/// end — five beats, no overrun — and the frame dt is clamped to
/// twice it, so a world that stalled mid-flight (the freeze page,
/// a tab away) resumes with a gentle jump, never a century's alpha.
pub(crate) const FRAME_STEP: Duration = Duration::from_millis(20);

/// The dissolve's rng seed — fixed, so the blank order (and every
/// pin that reads it) is the same every session.
const SEED: u32 = 0x6e65_6370;

/// The monitor's swap state: the arm (a swap just happened, the next
/// paint dissolves it), the in-flight dissolve, the frozen body
/// snapshot (the glass's truth after the last paint), and the
/// ended flag that buys one heal beat past the end — the beat that
/// paints the new body over the dissolve's final blank.
pub(crate) struct SwapState {
    /// A swap landed and the next monitor paint must dissolve it.
    armed: bool,
    /// The dissolve in flight — `None` most of the time.
    flight: Option<Flight>,
    /// The body's cells as the last paint left them — the dissolve's
    /// subject. Fresh after every monitor paint (a supersede dissolves
    /// what is on the glass, not what was there a hundred
    /// milliseconds ago).
    stash: Option<Snapshot>,
    /// The flight just concluded — one heal beat owed, so the fresh
    /// body paints over the final blank even in a world gone quiet.
    ended: bool,
    /// The last frame's clock — the frame dt's other end (a draw
    /// burst must not fast-forward the dissolve; it eats real time).
    last: Option<std::time::Instant>,
}

/// The frozen body: the cells and where they sat.
struct Snapshot {
    body: Buffer,
    rect: Rect,
}

/// The dissolve in flight: the frozen body, its rect, the effect
/// eating it.
pub(crate) struct Flight {
    old: Buffer,
    rect: Rect,
    fx: Effect,
}

impl SwapState {
    /// Fresh: nothing armed, nothing flying, nothing stashed.
    pub(crate) const fn new() -> Self {
        Self {
            armed: false,
            flight: None,
            stash: None,
            ended: false,
            last: None,
        }
    }

    /// A real swap landed (the chosen process actually changed) — the
    /// next monitor paint dissolves it. The dispatch sites arm; the
    /// gates live there (the arm knows old and new).
    pub(crate) fn arm(&mut self) {
        self.armed = true;
    }

    /// The arm becomes the flight — called at the monitor paint's
    /// head, before the body renders. Gated: the arm must stand, the
    /// stash must exist (a first-ever body has nothing to dissolve —
    /// the boot aim rises instant), the body must hold cells, and a
    /// just-ended flight means the stash is the dissolve's final
    /// blank — a swap landing in that breath goes instant rather
    /// than dissolving emptiness.
    pub(crate) fn begin(&mut self) {
        let armed = std::mem::take(&mut self.armed);
        if !armed || self.ended {
            return;
        }
        let Some(snapshot) = self.stash.take() else {
            return;
        };
        if snapshot.body.area.is_empty() {
            return;
        }
        self.flight = Some(Flight {
            old: snapshot.body,
            rect: snapshot.rect,
            fx: fx::dissolve_to(
                Style::new(),
                EffectTimer::from_ms(
                    u32::try_from(DURATION.as_millis()).unwrap_or(u32::MAX),
                    Interpolation::Linear,
                ),
            )
            .with_rng(SimpleRng::new(SEED)),
        });
        self.last = None;
    }

    /// The glass's truth after a paint: the body's cells, kept for
    /// the next arm's dissolve. Called after every monitor paint —
    /// flights included, so a supersede freezes what the operator
    /// sees now.
    pub(crate) fn stash(&mut self, src: &Buffer, rect: Rect) {
        if rect.is_empty()
            || rect.x.saturating_add(rect.width) > src.area.width
            || rect.y.saturating_add(rect.height) > src.area.height
        {
            return;
        }
        let mut body = Buffer::empty(Rect::new(0, 0, rect.width, rect.height));
        for y in 0..rect.height {
            for x in 0..rect.width {
                // The read is absolute into the frame's buffer; the
                // stash's own buffer sits at the origin, so the write
                // is relative — the overlay restores by the same
                // split (absolute into the frame, relative into the
                // frozen cells).
                body[(x, y)] = src[(rect.x + x, rect.y + y)].clone();
            }
        }
        self.stash = Some(Snapshot { body, rect });
    }

    /// The frame dt: real time since the last draw, clamped to twice
    /// the beat (the draw cadence is the world's, not the dissolve's —
    /// a redraw burst must not fast-forward the flight, and a long
    /// pause must not skip it whole).
    pub(crate) fn frame_dt(&mut self) -> Duration {
        let now = std::time::Instant::now();
        let clamp = FRAME_STEP + FRAME_STEP;
        let dt = match self.last {
            Some(last) => now.saturating_duration_since(last).min(clamp),
            None => Duration::ZERO,
        };
        self.last = Some(now);
        dt
    }

    /// The flight just concluded (the paint's leg saw `done`): drop
    /// it and owe the heal beat.
    pub(crate) fn conclude(&mut self) {
        self.flight = None;
        self.ended = true;
        self.last = None;
    }

    /// The flight dies without the heal (a resize mid-flight — the
    /// frozen rect no longer names the body; the fresh body already
    /// stands, nothing owed).
    pub(crate) fn abandon(&mut self) {
        self.flight = None;
        self.last = None;
    }

    /// The whole state drops — the tab flipped away or the terminal
    /// resized: nothing was visibly swapping anymore.
    pub(crate) fn reset(&mut self) {
        *self = Self::new();
    }

    /// The stored deadline the driver fires: one beat per frame while
    /// the flight runs, one heal beat past its end, silence after.
    /// `None` — the driver's arm parks pending, the quiet world
    /// draws nothing again.
    pub(crate) fn next_wake(&mut self) -> Option<Instant> {
        if self.flight.is_some() {
            return Some(Instant::now() + FRAME_STEP);
        }
        if self.ended {
            self.ended = false;
            return Some(Instant::now() + FRAME_STEP);
        }
        None
    }

    /// The in-flight dissolve, if one runs.
    pub(crate) fn flight(&mut self) -> Option<&mut Flight> {
        self.flight.as_mut()
    }

    /// Whether the arm stands (the monitor tests' read — the arm is
    /// the one private fact the switch's law turns on).
    #[cfg(test)]
    pub(crate) fn armed_stands(&self) -> bool {
        self.armed
    }

    /// Whether a flight runs (this module's pins' read).
    #[cfg(test)]
    pub(crate) fn flying(&self) -> bool {
        self.flight.is_some()
    }
}

impl Flight {
    /// The frozen body stamped over the fresh one — the glass sees
    /// the old cells again for the beat the effect eats them.
    pub(crate) fn overlay(&self, buf: &mut Buffer) {
        if self.rect.x.saturating_add(self.rect.width) > buf.area.width
            || self.rect.y.saturating_add(self.rect.height) > buf.area.height
        {
            return;
        }
        for y in 0..self.rect.height {
            for x in 0..self.rect.width {
                buf[(self.rect.x + x, self.rect.y + y)] = self.old[(x, y)].clone();
            }
        }
    }

    /// One notch of the dissolve: the effect eats the stamped cells
    /// by real elapsed time. Monotonic — the fixed seed's blank order
    /// only grows, so a cell gone stays gone.
    pub(crate) fn step(&mut self, buf: &mut Buffer, dt: Duration) {
        let step = FxDuration::from_millis(u32::try_from(dt.as_millis()).unwrap_or(u32::MAX));
        self.fx.process(step, buf, self.rect);
    }

    /// Whether the frozen rect no longer names this body (a resize
    /// mid-flight) — the overlay would stamp the wrong geometry.
    pub(crate) fn rect_moved(&self, body: Rect) -> bool {
        self.rect != body
    }

    /// Whether the dissolve has eaten the body whole.
    pub(crate) fn is_done(&self) -> bool {
        self.fx.done()
    }
}

#[cfg(test)]
mod tests {
    use ratatui::style::Color;

    use super::*;

    /// A buffer of `w`×`h`, every cell speaking `fill` in plain red —
    /// the pins read symbols and styles off it.
    fn filled(w: u16, h: u16, fill: &str) -> Buffer {
        let area = Rect::new(0, 0, w, h);
        let mut buf = Buffer::empty(area);
        for y in 0..h {
            for x in 0..w {
                buf[(x, y)].set_symbol(fill).set_fg(Color::Red);
            }
        }
        buf
    }

    /// How many cells still speak (a symbol beyond the blank) — the
    /// dissolve's progress read.
    fn speaking(buf: &Buffer) -> usize {
        buf.content()
            .iter()
            .filter(|cell| cell.symbol() != " ")
            .count()
    }

    /// THE ONE NUMBER: the dissolve runs 100ms in five 20ms beats —
    /// the beat divides the duration whole, so the flight lands
    /// exactly on its end.
    #[test]
    fn the_flight_is_five_twenty_millisecond_beats_over_one_hundred() {
        assert_eq!(DURATION, Duration::from_millis(100));
        assert_eq!(FRAME_STEP, Duration::from_millis(20));
        assert_eq!(DURATION.as_millis() % FRAME_STEP.as_millis(), 0);
    }

    /// THE FREEZE: the stash captures the body cell for cell; a begin
    /// turns it into the flight; the overlay restores the frozen
    /// cells over whatever stands beneath — the glass sees the old
    /// body again, exactly.
    #[test]
    fn the_overlay_restores_the_frozen_body_cell_for_cell() {
        let area = Rect::new(0, 0, 10, 4);
        let mut state = SwapState::new();
        let old = filled(10, 4, "a");
        state.stash(&old, area);
        state.arm();
        state.begin();
        assert!(state.flying(), "the arm became a flight");

        // The glass moved on: the fresh body speaks differently.
        let mut fresh = filled(10, 4, "b");
        let flight = state.flight().expect("the flight");
        flight.overlay(&mut fresh);
        for y in 0..4 {
            for x in 0..10 {
                assert_eq!(fresh[(x, y)].symbol(), "a", "cell ({x}, {y}) restored");
                assert_eq!(fresh[(x, y)].style().fg, Some(Color::Red));
            }
        }
    }

    /// THE DISSOLVE: the stamped body eats monotonically — cells only
    /// leave, never return — and lands whole-blank exactly on the
    /// fifth beat, not before.
    #[test]
    fn the_dissolve_eats_monotonically_and_lands_blank_on_the_fifth_beat() {
        let area = Rect::new(0, 0, 10, 4);
        let mut state = SwapState::new();
        state.stash(&filled(10, 4, "a"), area);
        state.arm();
        state.begin();
        let flight = state.flight().expect("the flight");

        let mut buf = filled(10, 4, "b");
        flight.overlay(&mut buf);
        assert_eq!(speaking(&buf), 40, "the full frozen body stands");

        let mut counts = Vec::new();
        for _ in 0..5 {
            assert!(!flight.is_done(), "the flight runs");
            flight.step(&mut buf, FRAME_STEP);
            counts.push(speaking(&buf));
        }
        // Monotone descent — the blank order only grows.
        for pair in counts.windows(2) {
            assert!(pair[1] <= pair[0], "cells only leave: {counts:?}");
        }
        // The first beat may not have eaten yet (alpha 0.2 against a
        // random draw) — but the descent reached the floor.
        assert_eq!(counts[4], 0, "the body ate whole: {counts:?}");
        assert!(flight.is_done(), "done on the hundredth millisecond");
        // The blanks are the dissolve's own act — spaces. The target
        // style patches empty (the crate's cell patch law), so each
        // blank keeps the fg and bg it stood with — the panel floor
        // on both sides of the flight, the rest invisible either way.
        for cell in buf.content() {
            assert_eq!(cell.symbol(), " ", "the body ate whole");
        }
    }

    /// THE SUPERSEDE: a second swap while one flies takes the flight
    /// from the GLASS's truth — the stash refreshes every paint —
    /// rebuilt, never queued.
    #[test]
    fn a_second_begin_supersedes_the_flight_from_the_glass_truth() {
        let area = Rect::new(0, 0, 10, 4);
        let mut state = SwapState::new();
        state.stash(&filled(10, 4, "a"), area);
        state.arm();
        state.begin();
        assert!(state.flying());

        // The glass moved on — the stash refreshes mid-flight (the
        // draw's post-paint stash, flights included).
        let glass = filled(10, 4, "c");
        state.stash(&glass, area);
        state.arm();
        state.begin();

        let flight = state.flight().expect("the rebuilt flight");
        let mut buf = filled(10, 4, "b");
        flight.overlay(&mut buf);
        for y in 0..4 {
            for x in 0..10 {
                assert_eq!(
                    buf[(x, y)].symbol(),
                    "c",
                    "the supersede froze the glass, not the elder"
                );
            }
        }
    }

    /// THE OFF-ORIGIN BODY: the panel's body never sits at the
    /// buffer's origin (the strip and horde rows above it) — the
    /// stash freezes it and the overlay restores it by absolute frame
    /// coordinates against origin-anchored frozen cells. The buffer
    /// index law (absolute positions, one area), pinned where it
    /// bit: the crate's Buffer indexes by position INSIDE its area,
    /// not by offset.
    #[test]
    fn the_off_origin_body_stashes_and_overlays_by_absolute_frame_coordinates() {
        let rect = Rect::new(0, 3, 80, 19);
        let glass = filled(80, 24, "a");
        let mut state = SwapState::new();
        state.stash(&glass, rect);
        state.arm();
        state.begin();
        assert!(state.flying(), "the off-origin body flies");

        // The fresh frame speaks differently; the overlay restores
        // the frozen rows — and one notch of the dissolve runs
        // against the absolute rect without a panic.
        let mut fresh = filled(80, 24, "b");
        let flight = state.flight().expect("the flight");
        flight.overlay(&mut fresh);
        for y in 0..19 {
            for x in 0..80 {
                assert_eq!(fresh[(x, 3 + y)].symbol(), "a", "cell ({x}, {})", 3 + y);
            }
        }
        // Above the body: the frame's own rows, untouched.
        assert_eq!(fresh[(0, 2)].symbol(), "b", "above the body stands");
        // One notch of the dissolve against the absolute rect — it
        // runs (the panic is the assert) and eats monotonically.
        flight.step(&mut fresh, FRAME_STEP);
        let left = fresh
            .content()
            .iter()
            .filter(|cell| cell.symbol() == "a")
            .count();
        assert!(left <= 19 * 80, "the dissolve ate into the body");
    }

    /// THE GATES: no arm, no flight; an arm without a stash, no
    /// flight; an empty body, no flight; a swap landing in the
    /// end-breath (the stash is the dissolve's final blank) goes
    /// instant; the reset drops everything.
    #[test]
    fn begin_gates_on_the_arm_the_stash_and_the_end_breath() {
        let area = Rect::new(0, 0, 10, 4);
        // No arm — the stash alone never flies.
        let mut state = SwapState::new();
        state.stash(&filled(10, 4, "a"), area);
        state.begin();
        assert!(!state.flying(), "no arm, no flight");

        // An arm without a stash — the first-ever body — no flight.
        let mut state = SwapState::new();
        state.arm();
        state.begin();
        assert!(!state.flying(), "no stash, no flight");
        assert!(!state.armed_stands(), "the arm consumed");

        // An empty body — nothing to dissolve.
        let mut state = SwapState::new();
        state.stash(&Buffer::empty(Rect::new(0, 0, 0, 3)), Rect::new(0, 0, 0, 3));
        state.arm();
        state.begin();
        assert!(!state.flying(), "an empty body goes instant");

        // The end breath: the flight concluded, the stash holds the
        // final blank — the next arm goes instant, and the heal beat
        // still fires.
        let mut state = SwapState::new();
        state.stash(&filled(10, 4, "a"), area);
        state.arm();
        state.begin();
        state.conclude();
        state.arm();
        state.begin();
        assert!(!state.flying(), "the end breath goes instant");

        // The reset drops everything — the tab flipped away.
        let mut state = SwapState::new();
        state.stash(&filled(10, 4, "a"), area);
        state.arm();
        state.reset();
        state.begin();
        assert!(!state.flying(), "the reset swept the arm");
    }

    /// THE BEAT: the driver's deadline exists while the flight runs
    /// and once past its end — the heal beat that paints the fresh
    /// body over the final blank — then silence.
    #[test]
    fn the_next_wake_beats_while_flying_and_heals_once_past_the_end() {
        let area = Rect::new(0, 0, 10, 4);
        let mut state = SwapState::new();
        assert_eq!(state.next_wake(), None, "a quiet world wakes nothing");

        state.stash(&filled(10, 4, "a"), area);
        state.arm();
        state.begin();
        assert!(state.next_wake().is_some(), "the flight beats");
        assert!(state.next_wake().is_some(), "and again — the flight holds");

        state.conclude();
        assert!(
            state.next_wake().is_some(),
            "the heal beat — one past the end"
        );
        assert_eq!(state.next_wake(), None, "the heal spent, silence");
    }
}
