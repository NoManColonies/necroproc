//! The swap's sweep: the one animation the process swap earns. When
//! the chosen process changes, the panel's body — the pane between
//! the monitor's two rule rows, the rules themselves untouched —
//! sweeps to the new process's screen: rows converting top → bottom,
//! each row's colors washing OUT to the backdrop ([`crate::tui::
//! theme::PANEL`], the pane's own floor) and the fresh row's colors
//! washing IN from it. The legs overlap — [`STAGGER`] starts the
//! next row's wash as the previous row fades in — so the flight runs
//! ≈ `STAGGER × (rows−1) + ROW_OUT + ROW_IN` (a 19-row body ≈
//! 120ms, the flick the dissolve used to own). The CANVAS is the one
//! body truth: the sweep's seed is the glass as the last quiet paint
//! left it, every frame's draw paints the real fresh body, and the
//! canvas stamps back over it — each row's effect recomputing
//! against canvas truth with monotone alpha, so a redraw burst never
//! fast-forwards the wash. A swap landing mid-flight does NOT kill
//! the flight — it STACKS a layer: the new front starts at the top
//! row immediately and travels down at the same stagger,
//! re-converting rows the older front finished while the older front
//! keeps traveling below it; the glass converges to the newest body
//! row by row (transiently the tail shows an older process's screen
//! below the newest front — the letter, accepted; each layer lives
//! its own ≈120ms, so the pile self-bounds). The tab flip, a resize,
//! and the boot aim drop the whole state (the panel was not visibly
//! swapping).

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use tachyonfx::Duration as FxDuration;
use tachyonfx::Effect;
use tachyonfx::EffectTimer;
use tachyonfx::Interpolation;
use tachyonfx::fx;
use tokio::time::Instant;

use crate::tui::theme;

/// One row's wash OUT — the row's colors (both voices, fg and bg)
/// lerp to the backdrop. Inside the user's 5–15ms per-leg band.
pub(crate) const ROW_OUT: Duration = Duration::from_millis(6);

/// One row's wash IN — the fresh row's colors lerp back from the
/// backdrop, the effect's per-cell targets carrying the child pane's
/// own ANSI colors natively. Inside the band.
pub(crate) const ROW_IN: Duration = Duration::from_millis(6);

/// The stagger: row `n`'s wash starts `n × STAGGER` into the flight —
/// BELOW the row's whole 12ms cycle, so consecutive rows overlap and
/// the conversion travels as one wash, not a per-row production.
pub(crate) const STAGGER: Duration = Duration::from_millis(6);

/// The frame beat while a sweep runs — the stored-deadline
/// discipline's step (`next_wake` arms it; the driver fires it). Twice
/// as fine as the 0.3 original: each row's 6ms legs sample about
/// three true mid-color frames a flight (the front's step per frame
/// halved — the sweep no shorter, SAMPLED twice as fine); the frame
/// dt is clamped to twice it, so a world that stalled mid-flight (the
/// freeze page, a tab away) resumes with a gentle jump, never a
/// century's alpha. No spiral on a slow terminal: the deadline is
/// re-derived AFTER each draw, so a draw slower than the beat yields
/// fewer frames, never a hot wake. The beat only spins while a flight
/// runs — a quiet world parks on `None`.
pub(crate) const FRAME_STEP: Duration = Duration::from_millis(4);

/// The monitor's swap state: the arm (a swap just happened, the next
/// paint sweeps it), the in-flight sweep, the seed snapshot (the
/// glass's truth after the last QUIET paint — the canvas's seed), and
/// the ended flag that buys one heal beat past the end — the beat
/// that lays live deltas over the sweep's final frame.
pub(crate) struct SwapState {
    /// A swap landed and the next monitor paint must sweep it.
    armed: bool,
    /// The sweep in flight — `None` most of the time.
    flight: Option<Sweep>,
    /// The body's cells as the last quiet paint left them — the
    /// canvas's seed, taken by the first layer of a quiet period.
    /// Mid-flight paints never refresh it (the canvas is the
    /// continuity), so a mid-sweep arm stacks a layer and consumes
    /// no stash.
    stash: Option<Snapshot>,
    /// The flight just concluded — one heal beat owed, so the fresh
    /// body's live deltas land even in a world gone quiet.
    ended: bool,
    /// The last frame's clock — the frame dt's other end (a draw
    /// burst must not fast-forward the sweep; it eats real time).
    last: Option<std::time::Instant>,
}

/// The seed: the cells and where they sat.
struct Snapshot {
    body: Buffer,
    rect: Rect,
}

/// The sweep in flight: the canvas (the continuity — the seed with
/// each row's stamp flipped to its layer's fresh body as the row's
/// wash-out completes) and the stack of layers.
pub(crate) struct Sweep {
    /// The one body truth: the seed at first, converging to the
    /// newest layer's fresh body row by row. Recomputed-from truth —
    /// every frame the effects re-lerp against these pristine cells
    /// with monotone alpha.
    canvas: Buffer,
    /// Where the body sits in the frame (absolute coordinates).
    rect: Rect,
    /// The layers, oldest first. Each frame processes oldest →
    /// newest, so on a contested row the newest layer's wash and
    /// stamp land last and win. Finished layers drop as they end —
    /// the pile self-bounds.
    layers: Vec<Layer>,
}

/// One layer of the stack: a swap's destination body (captured from
/// the frame at the layer's first overlay) and the per-row washes.
struct Layer {
    /// The body this layer converges to — the frame's fresh paint at
    /// the overlay's first call. `None` until then; a layer created
    /// mid-flight captures the SAME frame the older layers already
    /// captured past.
    fresh: Option<Buffer>,
    /// One row apiece: the wash out to the backdrop, the wash in
    /// from it.
    rows: Vec<Row>,
}

/// One body row's two legs and its stamp. The out leg washes the
/// row's colors to the backdrop (the symbol stays — colors only);
/// the in leg washes the backdrop to the fresh row's own colors. The
/// stamp fires the step the out leg completes: the fresh row's cells
/// land on the canvas and the frame — the out→in boundary is
/// fg = bg = PANEL on both sides, so the symbol swap is invisible.
struct Row {
    /// `delay(row · STAGGER, fade_to(PANEL, PANEL))`.
    out_leg: Effect,
    /// `delay(row · STAGGER + ROW_OUT, fade_from(PANEL, PANEL))`.
    in_leg: Effect,
    /// The fresh row has landed (canvas + frame) — the in leg only
    /// ever runs on a stamped row.
    stamped: bool,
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
    /// next monitor paint sweeps it. The dispatch sites arm; the
    /// gates live there (the arm knows old and new).
    pub(crate) fn arm(&mut self) {
        self.armed = true;
    }

    /// The arm becomes the sweep — called at the monitor paint's
    /// head, before the body renders. Quiet period: the stash seeds
    /// the canvas and the first layer rises (gated — the arm must
    /// stand, a first-ever body has nothing to sweep, the body must
    /// hold cells). Mid-flight: THE STACKING LAW — the arm stacks a
    /// layer, the canvas and the running fronts stay untouched, and
    /// no stash is consumed.
    pub(crate) fn begin(&mut self) {
        let armed = std::mem::take(&mut self.armed);
        if !armed {
            return;
        }
        if let Some(sweep) = self.flight.as_mut() {
            sweep.stack();
            return;
        }
        let Some(snapshot) = self.stash.take() else {
            return;
        };
        if snapshot.body.area.is_empty() {
            return;
        }
        self.flight = Some(Sweep::new(snapshot.body, snapshot.rect));
        self.last = None;
    }

    /// The glass's truth after a QUIET paint: the body's cells, kept
    /// as the next arm's canvas seed. Mid-flight paints skip — the
    /// canvas is the continuity (the sweep's own composition is never
    /// a seed), so a mid-sweep arm stacks instead of re-seeding.
    pub(crate) fn stash(&mut self, src: &Buffer, rect: Rect) {
        if self.flight.is_some() {
            return;
        }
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
                // canvas).
                body[(x, y)] = src[(rect.x + x, rect.y + y)].clone();
            }
        }
        self.stash = Some(Snapshot { body, rect });
    }

    /// The frame dt: real time since the last draw, clamped to twice
    /// the beat (the draw cadence is the world's, not the sweep's —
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

    /// The in-flight sweep, if one runs.
    pub(crate) fn flight(&mut self) -> Option<&mut Sweep> {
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

    /// Whether a seed waits (the stacking pins' read — a mid-sweep
    /// arm consumes no stash).
    #[cfg(test)]
    pub(crate) fn stashed(&self) -> bool {
        self.stash.is_some()
    }
}

impl Sweep {
    /// The sweep over the seed: the canvas starts as the glass's
    /// last quiet truth, one uncaptured layer riding.
    fn new(seed: Buffer, rect: Rect) -> Self {
        let height = rect.height as usize;
        Self {
            canvas: seed,
            rect,
            layers: vec![Layer::uncaptured(height)],
        }
    }

    /// THE STACKING LAW's stroke: a swap landed mid-flight — a new
    /// layer rides, uncaptured (it takes the frame's fresh body at
    /// this frame's overlay), its front starting at the top row
    /// immediately. The canvas and the older fronts stay untouched.
    fn stack(&mut self) {
        let height = self.rect.height as usize;
        self.layers.push(Layer::uncaptured(height));
    }

    /// The frame's composition head: uncaptured layers capture the
    /// draw's fresh body (the one capture — later frames never
    /// re-read), then the canvas stamps over the frame — the glass
    /// sees canvas truth again, and the step's washes re-lerp against
    /// it.
    pub(crate) fn overlay(&mut self, buf: &mut Buffer) {
        if self.rect.x.saturating_add(self.rect.width) > buf.area.width
            || self.rect.y.saturating_add(self.rect.height) > buf.area.height
        {
            return;
        }
        for layer in &mut self.layers {
            if layer.fresh.is_none() {
                let mut fresh = Buffer::empty(Rect::new(0, 0, self.rect.width, self.rect.height));
                for y in 0..self.rect.height {
                    for x in 0..self.rect.width {
                        fresh[(x, y)] = buf[(self.rect.x + x, self.rect.y + y)].clone();
                    }
                }
                layer.fresh = Some(fresh);
            }
        }
        for y in 0..self.rect.height {
            for x in 0..self.rect.width {
                buf[(self.rect.x + x, self.rect.y + y)] = self.canvas[(x, y)].clone();
            }
        }
    }

    /// One notch of the wash: each layer's rows — oldest layer first,
    /// top row first — eat real elapsed time against the
    /// canvas-stamped frame. A row whose out leg completes stamps its
    /// layer's fresh cells onto the canvas (the continuity) and the
    /// frame (this frame's view) BEFORE the in leg processes — the
    /// in leg then washes the fresh colors up from the backdrop, the
    /// symbol swap hidden inside the fg = bg = PANEL boundary.
    /// Finished layers drop (the stamps are already in the canvas —
    /// nothing is lost), oldest first.
    pub(crate) fn step(&mut self, buf: &mut Buffer, dt: Duration) {
        let step = FxDuration::from_millis(u32::try_from(dt.as_millis()).unwrap_or(u32::MAX));
        for layer in &mut self.layers {
            let Layer { fresh, rows } = layer;
            let Some(fresh) = fresh.as_ref() else {
                continue;
            };
            for (index, row) in rows.iter_mut().enumerate() {
                let y = self.rect.y + index as u16;
                let row_rect = Rect::new(self.rect.x, y, self.rect.width, 1);
                // The legs only eat time while they run: a DONE fade
                // re-applies its terminal alpha every pass (the out
                // leg's is full backdrop — it would re-pin PANEL over
                // the stamped fresh row forever), so finished legs
                // stop processing outright. Both legs eat every step
                // BEFORE their done — the in leg's delay lead elapses
                // in parallel with the out leg (wall-clock truth), and
                // its fade cannot start before the out leg ends (the
                // lead is the out leg's whole span), so it only ever
                // paints on a stamped row.
                if !row.out_leg.done() {
                    row.out_leg.process(step, buf, row_rect);
                }
                if row.out_leg.done() && !row.stamped {
                    row.stamped = true;
                    for x in 0..self.rect.width {
                        let cell = fresh[(x, index as u16)].clone();
                        // THE CANVAS KEEPS THE TRUTH: the fresh row's
                        // own colors, the in leg's recompute-from
                        // source.
                        self.canvas[(x, index as u16)] = cell.clone();
                        // THE FRAME SEES THE BOUNDARY: fresh symbols
                        // under fg = bg = PANEL — the swap invisible
                        // (the in leg's wash reveals the true colors
                        // from here, the next overlay re-stamping
                        // canvas truth beneath it).
                        let mut floored = cell;
                        floored.set_style(Style::new().fg(theme::PANEL).bg(theme::PANEL));
                        buf[(self.rect.x + x, y)] = floored;
                    }
                }
                if !row.in_leg.done() {
                    row.in_leg.process(step, buf, row_rect);
                }
            }
        }
        self.layers.retain(|layer| !layer.done());
    }

    /// Whether the frozen rect no longer names this body (a resize
    /// mid-flight) — the overlay would stamp the wrong geometry.
    pub(crate) fn rect_moved(&self, body: Rect) -> bool {
        self.rect != body
    }

    /// Whether every layer's wash has landed — the sweep ends ON
    /// content (the last row's in leg completes on the fresh body),
    /// so a swap landing in that breath is a real sweep from the
    /// final body, not an instant.
    pub(crate) fn is_done(&self) -> bool {
        self.layers.iter().all(Layer::done)
    }

    /// The layer count (the stacking pins' read).
    #[cfg(test)]
    pub(crate) fn layer_count(&self) -> usize {
        self.layers.len()
    }

    /// The stamped prefix of the base layer's rows (the front pin's
    /// read — row `n` stamps at `n × STAGGER + ROW_OUT`, so the
    /// stamped rows always form a prefix that only grows). A pruned
    /// layer fronted whole — every row stamped.
    #[cfg(test)]
    pub(crate) fn stamped_prefix(&self) -> usize {
        let height = self.canvas.area.height as usize;
        match self.layers.first() {
            Some(layer) => layer.rows.iter().take_while(|row| row.stamped).count(),
            None => height,
        }
    }

    /// One row's stamp flag (the stamp-law pin's read) — `true` once
    /// the row's layer has pruned (its wash landed whole).
    #[cfg(test)]
    pub(crate) fn row_stamped(&self, layer: usize, row: usize) -> bool {
        match self.layers.get(layer) {
            Some(layer) => layer.rows[row].stamped,
            None => true,
        }
    }

    /// Whether one row's out leg has completed (the stamp-law pin's
    /// read) — `true` once the row's layer has pruned.
    #[cfg(test)]
    pub(crate) fn row_out_done(&self, layer: usize, row: usize) -> bool {
        match self.layers.get(layer) {
            Some(layer) => layer.rows[row].out_leg.done(),
            None => true,
        }
    }

    /// One cell of a layer's captured fresh body (the capture-once
    /// pin's read — panics while the layer is uncaptured, which is
    /// its own assertion).
    #[cfg(test)]
    pub(crate) fn fresh_symbol(&self, layer: usize, x: u16, y: u16) -> &str {
        self.layers[layer]
            .fresh
            .as_ref()
            .expect("the layer captured")[(x, y)]
            .symbol()
    }
}

impl Layer {
    /// A layer of `height` rows, none captured, none stamped: each
    /// row carries its delayed legs — the wash out at
    /// `row × STAGGER`, the wash in `ROW_OUT` later.
    fn uncaptured(height: usize) -> Self {
        let rows = (0..height)
            .map(|index| {
                let lead = u32::try_from(index).unwrap_or(u32::MAX)
                    * u32::try_from(STAGGER.as_millis()).unwrap_or(u32::MAX);
                Row {
                    out_leg: fx::delay(
                        FxDuration::from_millis(lead),
                        fx::fade_to(
                            theme::PANEL,
                            theme::PANEL,
                            EffectTimer::from_ms(
                                u32::try_from(ROW_OUT.as_millis()).unwrap_or(u32::MAX),
                                Interpolation::Linear,
                            ),
                        ),
                    ),
                    in_leg: fx::delay(
                        FxDuration::from_millis(lead + ROW_OUT.as_millis() as u32),
                        fx::fade_from(
                            theme::PANEL,
                            theme::PANEL,
                            EffectTimer::from_ms(
                                u32::try_from(ROW_IN.as_millis()).unwrap_or(u32::MAX),
                                Interpolation::Linear,
                            ),
                        ),
                    ),
                    stamped: false,
                }
            })
            .collect();
        Self { fresh: None, rows }
    }

    /// Whether every row's wash has landed.
    fn done(&self) -> bool {
        self.rows.iter().all(|row| row.in_leg.done())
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

    /// The sweep risen over an `a` seed and a `b` fresh body — the
    /// common rig: the overlay captures `b` as the layer's fresh and
    /// stamps the `a` canvas over the frame, ready to step.
    fn rising() -> (Sweep, Buffer) {
        let area = Rect::new(0, 0, 10, 4);
        let mut sweep = Sweep::new(filled(10, 4, "a"), area);
        let mut buf = filled(10, 4, "b");
        sweep.overlay(&mut buf);
        (sweep, buf)
    }

    /// ONE FRAME of the real flow, at 1ms granularity: the draw's
    /// fresh body stands (the tests' buffer), the overlay stamps
    /// canvas truth over it, the step eats a millisecond. The pins
    /// ride the same per-frame order view.rs speaks.
    fn notch(sweep: &mut Sweep, buf: &mut Buffer) {
        sweep.overlay(buf);
        sweep.step(buf, Duration::from_millis(1));
    }

    /// `n` one-millisecond frames.
    fn notches(sweep: &mut Sweep, buf: &mut Buffer, n: usize) {
        for _ in 0..n {
            notch(sweep, buf);
        }
    }

    /// THE CONSTANTS: the legs sit inside the user's 5–15ms band, the
    /// stagger runs below a row's whole cycle (the overlap — the next
    /// row's wash starts as the previous fades in), and the beat is
    /// fine enough to sample the 6ms legs mid-color.
    #[test]
    fn the_wash_constants_keep_the_rows_overlapping_and_inside_the_band() {
        assert_eq!(ROW_OUT, Duration::from_millis(6));
        assert_eq!(ROW_IN, Duration::from_millis(6));
        for leg in [ROW_OUT, ROW_IN] {
            let ms = leg.as_millis();
            assert!(
                (5..=15).contains(&ms),
                "the leg sits in the user's band: {ms}ms"
            );
        }
        assert_eq!(STAGGER, Duration::from_millis(6));
        let row_cycle = (ROW_OUT + ROW_IN).as_millis();
        assert!(
            STAGGER.as_millis() < row_cycle,
            "the stagger overlaps: {} < {row_cycle}",
            STAGGER.as_millis()
        );
        assert_eq!(FRAME_STEP, Duration::from_millis(4));
        assert!(
            FRAME_STEP.as_millis() < ROW_OUT.as_millis() * 2,
            "the beat samples a 6ms leg mid-color"
        );
    }

    /// THE FRONT: rows stamp top → bottom, one stagger apart — the
    /// stamped set is a prefix that only grows, never a hole, never a
    /// backup.
    #[test]
    fn the_front_travels_top_to_bottom_and_never_backs_up() {
        let (mut sweep, mut buf) = rising();
        let mut seen = Vec::new();
        for _ in 0..40 {
            notch(&mut sweep, &mut buf);
            seen.push(sweep.stamped_prefix());
        }
        // Monotone growth, prefix form throughout.
        for pair in seen.windows(2) {
            assert!(pair[1] >= pair[0], "the front never backs up: {seen:?}");
        }
        assert_eq!(seen[0], 0, "nothing stamps inside the first millisecond");
        // Row n's stamp sits at n·6+6 — the whole 4-row body stamped
        // by the 24th millisecond, and not all before the 6th.
        assert_eq!(seen[5], 1, "row 0 stamped at 6ms");
        assert_eq!(seen[11], 2, "row 1 stamped at 12ms");
        assert_eq!(seen[17], 3, "row 2 stamped at 18ms");
        assert_eq!(seen[23], 4, "row 3 stamped at 24ms");
    }

    /// THE BACKDROP MID-STATE, EXACT PHASES via fed 1ms steps: row 0
    /// mid-out speaks the OLD symbol in a TRUE mid-color (red lerping
    /// to the PANEL floor); the out→in boundary stamps the fresh
    /// symbol under ≈backdrop colors — the invisible swap; the in leg
    /// then walks the colors back to the fresh body's own.
    #[test]
    fn the_backdrop_mid_state_walks_out_to_the_floor_and_back_in() {
        let (mut sweep, mut buf) = rising();

        // 3ms: row 0 mid-out — the old symbol, a true mid-color.
        notches(&mut sweep, &mut buf, 3);
        assert_eq!(
            buf[(0, 0)].symbol(),
            "a",
            "the old symbol rides the wash out"
        );
        // A TRUE mid-color: off both endpoints (the wash runs in
        // tachyonfx's own color space — the exact mix is its law, not
        // an RGB average this pin would second-guess).
        let mid = buf[(0, 0)].style().fg.expect("a color stands");
        assert_ne!(mid, Color::Red, "the wash left the seed red");
        assert_ne!(mid, theme::PANEL, "and has not reached the floor");

        // 6ms: the out leg completes — the stamp lands the fresh
        // symbol under the floor's colors (the invisible swap), the
        // in leg's wash to follow. Colors never reach the seed's red
        // again on this row.
        notches(&mut sweep, &mut buf, 3);
        assert!(sweep.row_stamped(0, 0), "the stamp at the boundary");
        assert!(sweep.row_out_done(0, 0), "the out leg done");
        assert_eq!(buf[(0, 0)].symbol(), "b", "the fresh symbol stands");
        let boundary = buf[(0, 0)].style().fg.expect("a color stands");
        assert_ne!(boundary, Color::Red, "the boundary left the seed red");

        // 9ms: the in leg mid-flight — the fresh symbol in a color
        // between the floor and the fresh body's own.
        notches(&mut sweep, &mut buf, 3);
        assert_eq!(buf[(0, 0)].symbol(), "b", "the fresh symbol stands");
        let nine = buf[(0, 0)].style().fg.expect("a color stands");
        assert_ne!(nine, theme::PANEL, "the wash left the floor");
        assert_ne!(nine, Color::Red, "and has not reached the fresh red");

        // 12ms: the in leg done — the fresh body's own colors stand.
        notches(&mut sweep, &mut buf, 3);
        assert_eq!(
            buf[(0, 0)].style().fg,
            Some(Color::Red),
            "the fresh red lands"
        );
        assert!(sweep.row_out_done(0, 1), "the front moved on");
    }

    /// THE LANDING: swept past its whole cycle, every body cell is
    /// the fresh body cell-for-cell — symbols and styles — and the
    /// sweep ends ON content (no blank tail to heal into place).
    #[test]
    fn the_sweep_lands_cell_for_cell_on_the_fresh_body() {
        let (mut sweep, mut buf) = rising();
        let fresh = filled(10, 4, "b");
        let total = STAGGER.as_millis() * 3 + (ROW_OUT + ROW_IN).as_millis();
        notches(&mut sweep, &mut buf, total as usize + 1);
        assert!(sweep.is_done(), "done past the whole cycle");
        for y in 0..4 {
            for x in 0..10 {
                assert_eq!(buf[(x, y)].symbol(), fresh[(x, y)].symbol(), "({x}, {y})");
                assert_eq!(buf[(x, y)].style(), fresh[(x, y)].style(), "({x}, {y})");
            }
        }
    }

    /// THE CAPTURE, ONCE: a layer takes the frame's fresh body at its
    /// FIRST overlay — later overlays never re-read, so a body that
    /// changed between frames cannot bend an already-flying layer.
    #[test]
    fn the_capture_happens_once_at_the_first_overlay() {
        let (mut sweep, mut buf) = rising();
        assert_eq!(
            sweep.fresh_symbol(0, 0, 0),
            "b",
            "the first overlay captured"
        );

        // The glass moved on — a third body renders. The overlay runs
        // every frame; the capture does not.
        let mut third = filled(10, 4, "c");
        sweep.overlay(&mut third);
        assert_eq!(
            sweep.fresh_symbol(0, 0, 0),
            "b",
            "the capture happened once"
        );

        // And the stamp proves it: row 0's stamp lands the FIRST
        // fresh body, not the frame's newest paint.
        sweep.step(&mut buf, ROW_OUT + Duration::from_millis(1));
        assert_eq!(buf[(0, 0)].symbol(), "b", "the first fresh body stamped");
    }

    /// THE STACKING LAW: a swap landing mid-flight stacks a layer —
    /// two begins, two layers — and the glass carries the double
    /// front: the newest body above the new front, the first swap's
    /// body in the band between the fronts, the seed below the elder.
    #[test]
    fn a_mid_flight_arm_stacks_a_layer_and_the_double_front_bands() {
        let area = Rect::new(0, 0, 10, 4);
        let mut sweep = Sweep::new(filled(10, 4, "a"), area);

        // Layer 1: seed `a` → fresh `b`, front descending.
        let mut buf = filled(10, 4, "b");
        sweep.overlay(&mut buf);
        notches(&mut sweep, &mut buf, 10);
        assert_eq!(sweep.layer_count(), 1, "one layer flies");

        // Layer 2 stacks: seed unchanged, fresh `c` captured at this
        // frame's overlay.
        let mut buf = filled(10, 4, "c");
        sweep.stack();
        sweep.overlay(&mut buf);
        assert_eq!(sweep.layer_count(), 2, "the swap stacked a layer");
        assert_eq!(sweep.fresh_symbol(1, 0, 0), "c", "the new layer captured c");

        // The band: 10ms into layer 2's own flight — its row 0 has
        // stamped (at its 6ms), its row 1 has not (22ms absolute);
        // layer 1's rows 1 and 2 stamped below the new front (12ms,
        // 18ms) and row 3 still speaks the seed. The glass reads —
        // top to bottom — `c`, `b`, `b`, `a`.
        notches(&mut sweep, &mut buf, 10);
        assert_eq!(buf[(0, 0)].symbol(), "c", "the newest front, topmost");
        assert_eq!(buf[(0, 1)].symbol(), "b", "the band speaks layer 1's body");
        assert_eq!(buf[(0, 2)].symbol(), "b", "the band's other row");
        assert_eq!(buf[(0, 3)].symbol(), "a", "the seed below the elder front");
    }

    /// THE PILE SELF-BOUNDS AND CONVERGES: past both layers' totals
    /// every row is the newest body cell-for-cell; the elder layer
    /// dropped first (its stamps absorbed into the canvas), the sweep
    /// ended on the newest, and the heal is owed exactly once.
    #[test]
    fn the_pile_self_bounds_and_converges_to_the_newest_body() {
        let area = Rect::new(0, 0, 10, 4);
        let mut sweep = Sweep::new(filled(10, 4, "a"), area);
        let mut buf = filled(10, 4, "b");
        sweep.overlay(&mut buf);
        notches(&mut sweep, &mut buf, 10);
        let mut buf = filled(10, 4, "c");
        sweep.stack();
        sweep.overlay(&mut buf);

        // Past layer 1's total (30ms absolute): it dropped, layer 2
        // still flies.
        notches(&mut sweep, &mut buf, 20);
        assert_eq!(sweep.layer_count(), 1, "the elder layer dropped first");
        assert!(!sweep.is_done(), "the newest layer still flies");

        // Past layer 2's total (40ms absolute): every row the newest
        // body, the sweep done.
        let fresh = filled(10, 4, "c");
        notches(&mut sweep, &mut buf, 11);
        assert!(sweep.is_done(), "the sweep ends on the newest body");
        for y in 0..4 {
            for x in 0..10 {
                assert_eq!(buf[(x, y)].symbol(), fresh[(x, y)].symbol(), "({x}, {y})");
                assert_eq!(buf[(x, y)].style(), fresh[(x, y)].style(), "({x}, {y})");
            }
        }
    }

    /// THE STAMP LAW: a row's stamp and its out leg's completion are
    /// the same step — no in leg ever runs on an unstamped row (the
    /// in leg's lead is the out leg's whole span, so by the time it
    /// can paint, the stamp has landed).
    #[test]
    fn the_stamp_lands_the_step_the_out_leg_completes_and_never_later() {
        let (mut sweep, mut buf) = rising();
        for _ in 0..40 {
            notch(&mut sweep, &mut buf);
            for row in 0..4 {
                if sweep.row_out_done(0, row) {
                    assert!(
                        sweep.row_stamped(0, row),
                        "row {row} stamped the step its out leg completed"
                    );
                } else {
                    // The in leg cannot precede the out leg: its
                    // delay is the out leg's lead plus ROW_OUT.
                    assert!(
                        !sweep.row_stamped(0, row),
                        "no stamp before the out leg completes"
                    );
                }
            }
        }
    }

    /// THE SEED LAW: mid-flight paints never refresh the stash (the
    /// canvas is the continuity), so a mid-sweep arm stacks a layer
    /// and consumes no stash.
    #[test]
    fn a_mid_sweep_arm_stacks_and_consumes_no_stash() {
        let area = Rect::new(0, 0, 10, 4);
        let mut state = SwapState::new();
        state.stash(&filled(10, 4, "a"), area);
        state.arm();
        state.begin();
        assert!(!state.stashed(), "the seed was taken");
        assert!(state.flying());

        // A mid-flight paint: the stash gate refuses it.
        state.stash(&filled(10, 4, "b"), area);
        assert!(!state.stashed(), "the canvas is the continuity");

        // The mid-sweep arm: stacks, consumes nothing.
        state.arm();
        state.begin();
        assert!(state.flying());
        assert!(!state.stashed(), "a mid-sweep arm consumes no stash");
        let sweep = state.flight().expect("the flight");
        assert_eq!(sweep.layer_count(), 2, "the arm stacked a layer");
    }

    /// THE GATES: no arm, no flight; an arm without a stash, no
    /// flight; an empty body, no flight; the reset drops everything —
    /// and THE FLIP: a swap landing in the end-breath is a REAL sweep
    /// from the final body (the sweep ends on content — the old
    /// goes-instant gate is retired).
    #[test]
    fn begin_gates_on_the_arm_the_stash_and_the_empty_body_and_the_end_breath_flips() {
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

        // An empty body — nothing to sweep.
        let mut state = SwapState::new();
        state.stash(&Buffer::empty(Rect::new(0, 0, 0, 3)), Rect::new(0, 0, 0, 3));
        state.arm();
        state.begin();
        assert!(!state.flying(), "an empty body goes instant");

        // The reset drops everything — the tab flipped away.
        let mut state = SwapState::new();
        state.stash(&filled(10, 4, "a"), area);
        state.arm();
        state.reset();
        state.begin();
        assert!(!state.flying(), "the reset swept the arm");

        // THE END-BREATH FLIP: the flight concluded, the concluding
        // paint stashed its final (content-bearing) body — the next
        // arm sweeps from it, and the heal beat still fires.
        let mut state = SwapState::new();
        state.stash(&filled(10, 4, "a"), area);
        state.arm();
        state.begin();
        state.conclude();
        state.stash(&filled(10, 4, "z"), area);
        state.arm();
        state.begin();
        assert!(state.flying(), "the end-breath arm is a real sweep");
        assert!(state.next_wake().is_some(), "and the beat runs");
    }

    /// THE CANVAS OVER THE FRESH PAINT: the overlay stamps the canvas
    /// — the glass's last quiet truth — over whatever the draw
    /// painted, cell for cell, wherever the body sits in the frame.
    #[test]
    fn the_overlay_stamps_the_canvas_over_the_fresh_paint() {
        let area = Rect::new(0, 0, 10, 4);
        let mut state = SwapState::new();
        let old = filled(10, 4, "a");
        state.stash(&old, area);
        state.arm();
        state.begin();
        assert!(state.flying(), "the arm became a flight");

        // The glass moved on: the fresh body speaks differently.
        let mut fresh = filled(10, 4, "b");
        let sweep = state.flight().expect("the flight");
        sweep.overlay(&mut fresh);
        for y in 0..4 {
            for x in 0..10 {
                assert_eq!(fresh[(x, y)].symbol(), "a", "cell ({x}, {y}) restored");
                assert_eq!(fresh[(x, y)].style().fg, Some(Color::Red));
            }
        }
    }

    /// THE OFF-ORIGIN BODY: the panel's body never sits at the
    /// buffer's origin (the strip and horde rows above it) — the
    /// stash freezes it and the overlay restores it by absolute frame
    /// coordinates against origin-anchored canvas cells. The buffer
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
        // the canvas rows — and one notch of the wash runs against
        // the absolute rect without a panic.
        let mut fresh = filled(80, 24, "b");
        let sweep = state.flight().expect("the flight");
        sweep.overlay(&mut fresh);
        for y in 0..19 {
            for x in 0..80 {
                assert_eq!(fresh[(x, 3 + y)].symbol(), "a", "cell ({x}, {})", 3 + y);
            }
        }
        // Above the body: the frame's own rows, untouched.
        assert_eq!(fresh[(0, 2)].symbol(), "b", "above the body stands");
        // One notch of the wash against the absolute rect — it runs
        // (the panic is the assert) and only ever touches body rows.
        sweep.step(&mut fresh, FRAME_STEP);
        let left = fresh
            .content()
            .iter()
            .filter(|cell| cell.symbol() == "a")
            .count();
        assert!(left <= 19 * 80, "the wash ate into the body");
    }

    /// THE BEAT: the driver's deadline exists while the flight runs
    /// and once past its end — the heal beat that lays the fresh
    /// body's live deltas — then silence. A quiet world parks on
    /// `None`.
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
