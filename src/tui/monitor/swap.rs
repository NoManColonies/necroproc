//! The swap's sweep: the one animation the process swap earns. When
//! the chosen process changes, the panel's body — the pane between
//! the monitor's two rule rows, the rules themselves untouched —
//! sweeps to the new process's screen: rows converting top → bottom,
//! each row's colors washing OUT to the backdrop ([`crate::tui::
//! theme::panel()`], the pane's own floor) and the fresh row's colors
//! washing IN from it. The legs overlap — [`STAGGER`] starts the
//! next row's wash as the previous row fades in — so the flight runs
//! ≈ `STAGGER × (rows−1) + ROW_OUT + ROW_IN` (a 19-row body ≈
//! 120ms, the flick the dissolve used to own). The CANVAS is the one
//! body truth: the sweep's seed is the glass as the last quiet paint
//! left it, every frame's draw paints the real fresh body, and the
//! canvas stamps back over it — each row's effect recomputing
//! against canvas truth with monotone alpha, so a redraw burst never
//! fast-forwards the wash. BEHIND THE NEWEST FRONT the truth is the
//! glass's own: a row whose wash-in is complete is RELEASED — the
//! draw's live paint stands and the canvas follows it, so a delta
//! the child printed mid-flight shows the frame it landed — while
//! rows still washing keep their captured snapshot (the in leg
//! lerps toward canvas truth; a symbol changing mid-wash would
//! break the invisible swap). A swap landing mid-flight does NOT kill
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
    /// newest layer's fresh body row by row — and to the glass
    /// itself on released rows (the live paint's cells, one beat
    /// old at most). Recomputed-from truth — every frame the
    /// effects re-lerp against these pristine cells with monotone
    /// alpha.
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
    /// re-read), then the split — rows the newest front RELEASED
    /// keep the draw's live paint, the canvas taking the live cells
    /// in their place (the canvas follows the glass there), rows
    /// still washing take the canvas stamp — the glass sees canvas
    /// truth on the washing band, and the step's washes re-lerp
    /// against it.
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
            if self.released(y) {
                // THE LIVE ROWS: the draw's paint stands — and the
                // canvas follows the glass, taking the live cells
                // (one beat old at most the next time the row is
                // needed).
                for x in 0..self.rect.width {
                    self.canvas[(x, y)] = buf[(self.rect.x + x, self.rect.y + y)].clone();
                }
            } else {
                for x in 0..self.rect.width {
                    buf[(self.rect.x + x, self.rect.y + y)] = self.canvas[(x, y)].clone();
                }
            }
        }
    }

    /// Whether the newest layer's verdict frees a body row: the
    /// row's wash-in complete — the row the draw may keep LIVE. The
    /// NEWEST front's verdict alone — every elder layer eats the
    /// same dt each step, so its row is at least as far along. A
    /// stacked layer reclaims the rows it has not reached (its
    /// verdict is the only one); a pruned stack (the flight's last
    /// beat, before the conclude) frees nothing — the canvas's
    /// stamped truths are the body.
    fn released(&self, y: u16) -> bool {
        self.layers
            .last()
            .is_some_and(|layer| layer.rows[usize::from(y)].in_leg.done())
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
                        floored.set_style(Style::new().fg(theme::panel()).bg(theme::panel()));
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

    /// One cell of the canvas (the live-row pins' read — the canvas
    /// follows the glass on released rows).
    #[cfg(test)]
    pub(crate) fn canvas_symbol(&self, x: u16, y: u16) -> &str {
        self.canvas[(x, y)].symbol()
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
                            theme::panel(),
                            theme::panel(),
                            EffectTimer::from_ms(
                                u32::try_from(ROW_OUT.as_millis()).unwrap_or(u32::MAX),
                                Interpolation::Linear,
                            ),
                        ),
                    ),
                    in_leg: fx::delay(
                        FxDuration::from_millis(lead + ROW_OUT.as_millis() as u32),
                        fx::fade_from(
                            theme::panel(),
                            theme::panel(),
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
mod tests;
