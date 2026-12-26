//! The leaver: a tree row that leaves is backspaced away — one cell
//! every 5ms, its line held to the last. The sight rides the tree
//! body's own paint ([`Leavers::sight`], inside the body render — the
//! one site every tree paint runs through, the stacked render, the
//! collapse face and the bare draw alike): the fresh named rows diff
//! against `seen`, the last paint's named lines, and a line that left
//! its owner's count births a GHOST — the row's LAST PAINTED line
//! frozen (the `stopping` face as painted, never a face the tree
//! never showed), its slot held while the backspace erases its text
//! from the right. THE FIRST PAINT SEEDS SILENTLY; a line off the
//! glass leaves silently; the promoted block's separator is
//! furniture and drops at once, never ghosted.
//!
//! THE SWITCH IS SILENT (the user's ruling): a change of the seated
//! category re-roots the tree at once — the sight under a filter
//! differing from the last sight's births nothing, drops every
//! flying ghost, and lets the fresh rows stand. A REAL departure
//! under a seated filter is still a leave — only the filter's CHANGE
//! is exempt.
//!
//! THE CLOCK IS THE CLOCK'S (the ripple's own law): the cells a
//! paint erases are `min(cells, elapsed / BACKSPACE_STEP)` from the
//! ghost's birth — a redraw burst cannot fast-forward it (eleven
//! 1ms paints erase one cell), a stalled terminal drops the steps it
//! missed (one 55ms paint erases eleven), and the paint that finds
//! the ghost spent shuts the line: the row is never shown empty. THE
//! LENGTH IS THE CLOCK: a 21-cell row takes 105ms, a 40-cell row
//! 200ms — `w · 5ms` whole.
//!
//! THE STRIP is the ripple's own: the row's TEXT from its first
//! glyph, the nesting indent left out (layout, not text), the pad
//! and the air past the words' end never touched. THE ENGINE is
//! tachyonfx's custom-shader door (`fx::effect_fn_buf` — the crate
//! ships no backspace): one `Effect` a ghost, its closure blanking
//! the strip's last erased cells into the page-washed air, a row
//! wider than the glass clipping honestly (the off-glass cells count
//! first). THE HOLD walks the old slots — a ghost's slot holds its
//! ghost, every other slot takes the next fresh line in order, the
//! fresh lines not taken append. Each ghost follows its line as gaps
//! above it close.

use std::collections::BTreeSet;
use std::collections::HashMap;
use std::time::Duration;
use std::time::Instant;

use ratatui::buffer::Buffer;
use ratatui::buffer::Cell;
use ratatui::layout::Rect;
use ratatui::text::Line;
use tachyonfx::Effect;
use tachyonfx::EffectTimer;
use tachyonfx::Interpolation;
use tachyonfx::fx;

use crate::entity::ProcessName;

use super::theme;
use super::tree::NamedRow;
use super::tree::leading_blanks;

/// THE BACKSPACE'S STEP — one cell every 5ms, the user's interval
/// and the item's one clock constant. The flight is the row's text
/// cells times this, whole.
pub(crate) const BACKSPACE_STEP: u64 = 5;

/// One leaving row: its LAST PAINTED line frozen, the slot it holds
/// (a content index updated each paint as the hold places the
/// line), the nesting indent's width (never
/// erased), the backspace's own `Effect`, and the two clocks —
/// `born`, the frame the ghost rose at, and `last`, the paint that
/// last fed it (the feed eats the real time since, unclamped).
pub(crate) struct Leaver {
    /// The frozen text — the row as the last paint spoke it.
    pub(crate) line: Line<'static>,
    /// The content slot the ghost holds while it flies.
    pub(crate) slot: usize,
    /// The nesting indent's cells — the strip starts past them.
    pub(crate) lead: u16,
    /// The backspace: tachyonfx's shader door, blanking the strip's
    /// tail into the air.
    pub(crate) effect: Effect,
    /// The ghost's birth — frame 0 of its own clock.
    pub(crate) born: Instant,
    /// The last feed — the next eats `now − last` whole.
    pub(crate) last: Instant,
}

impl Leaver {
    /// The strip's cells — the row's text past its indent, the
    /// flight's whole length.
    fn cells(&self) -> usize {
        self.line.width().saturating_sub(self.lead as usize)
    }

    /// THE LENGTH IS THE CLOCK: the flight is the strip's cells
    /// times [`BACKSPACE_STEP`] — 21 cells, 105ms; 40 cells, 200ms.
    fn flight(&self) -> Duration {
        Duration::from_millis(self.cells() as u64 * BACKSPACE_STEP)
    }

    /// The cells the clock has erased by `now` — `min(cells,
    /// elapsed / BACKSPACE_STEP)`, integer division, never a float:
    /// the frame is the CLOCK's, never a counter's.
    fn erased(&self, now: Instant) -> usize {
        let elapsed = now.saturating_duration_since(self.born).as_millis() as usize;
        (elapsed / BACKSPACE_STEP as usize).min(self.cells())
    }
}

/// The tree's leavers: the flying ghosts, the last paint's named
/// lines (the sight's diff basis), and the seated filter the last
/// sight saw (`None` inside the `Some` is `<no filter>`; the outer
/// `None` is the never-seen seed). Lives on the
/// [`super::DashboardDriver`], so the round-trip keeps it.
pub(crate) struct Leavers {
    /// The flying ghosts — every leaving line's own backspace, all
    /// at once, pruned of the spent at every sight and derive.
    flying: Vec<Leaver>,
    /// The last paint's HELD list — the screen's own rows, the
    /// ghosts riding ownerless inside — the sight's diff basis and
    /// the hold's walk.
    seen: Vec<NamedRow>,
    /// The filter the last sight saw — the switch's basis.
    filter: Option<Option<BTreeSet<ProcessName>>>,
    category: Option<crate::entity::CategoryName>,
}

impl Leavers {
    /// The empty set: the first sight seeds silently, whatever the
    /// tree holds (a departure before the tree was ever shown is no
    /// departure).
    pub(crate) fn new() -> Self {
        Self {
            flying: Vec::new(),
            seen: Vec::new(),
            filter: None,
            category: None,
        }
    }

    /// Two categories can have identical process members but different tasks.
    pub(super) fn select(&mut self, category: Option<crate::entity::CategoryName>) {
        if self.category != category {
            *self = Self::new();
            self.category = category;
        }
    }

    /// THE SIGHT — the paint's own diff, run inside the body render
    /// after its early-return gate: the spent pruned, then the fresh
    /// named rows against `seen` (the last paint's held list — its
    /// ghosts ownerless, never ghosting again) — by owner, the first
    /// `min(old, new)` of an owner's lines survive and the rest
    /// LEAVE, each visible leaver birthing a ghost at the sight's
    /// `now` (`visible` names the scroll's window — a line off the
    /// glass leaves silently). THE FIRST PAINT SEEDS SILENTLY. THE
    /// SWITCH: a filter differing from the last sight's births
    /// nothing and drops every flying ghost — the seated category's
    /// change re-roots at once; a real departure under a seated
    /// filter is still a leave. THE SEPARATOR (nobody's line) never
    /// leaves — it drops. ONE `now`, captured at the render's head,
    /// serves the sight, the hold and the beat alike.
    pub(crate) fn sight(
        &mut self,
        rows: &[Line<'static>],
        owners: &[Option<ProcessName>],
        filter: Option<&BTreeSet<ProcessName>>,
        now: Instant,
        visible: &dyn Fn(usize) -> bool,
    ) {
        // THE PILE'S SELF-BOUND: the spent ghosts leave at the sight
        // (every body paint sights, so a spent ghost never renders —
        // the paint that finds it spent is the CLOSE: the line shuts,
        // the rows below close up, and the row is never shown empty).
        self.flying
            .retain(|leaver| now.saturating_duration_since(leaver.born) < leaver.flight());
        // THE VERDICT: the seed (never seen), the switch (the seated
        // filter changed) or the diff (the ordinary paint).
        enum Verdict {
            Seed,
            Switch,
            Diff,
        }
        let verdict = match &self.filter {
            None => Verdict::Seed,
            Some(seated) if seated.as_ref() != filter => Verdict::Switch,
            Some(_) => Verdict::Diff,
        };
        match verdict {
            // THE FIRST PAINT SEEDS SILENTLY: record and ghost
            // nothing.
            Verdict::Seed => {
                self.seen = rows.iter().cloned().zip(owners.iter().cloned()).collect();
                self.filter = Some(filter.cloned());
            }
            // THE SWITCH IS SILENT: the seated category's change —
            // nothing born, every flying ghost dropped; the fresh
            // rows become the truth at the hold.
            Verdict::Switch => self.flying.clear(),
            // THE DIFF: by owner, the first min(old, new) lines
            // survive, the rest leave — the visible ones as ghosts.
            Verdict::Diff => {
                let mut counts: HashMap<&ProcessName, usize> = HashMap::new();
                for owner in owners.iter().flatten() {
                    *counts.entry(owner).or_default() += 1;
                }
                let mut ordinals: HashMap<&ProcessName, usize> = HashMap::new();
                for (slot, (line, owner)) in self.seen.iter().enumerate() {
                    let Some(owner) = owner else {
                        continue; // THE SEPARATOR: furniture, it drops.
                    };
                    let k = {
                        let ordinal = ordinals.entry(owner).or_default();
                        let k = *ordinal;
                        *ordinal += 1;
                        k
                    };
                    let count = counts.get(owner).copied().unwrap_or(0);
                    if k < count || !visible(slot) {
                        continue;
                    }
                    let lead = leading_blanks(line);
                    let cells = line.width().saturating_sub(lead as usize);
                    self.flying.push(Leaver {
                        line: line.clone(),
                        slot,
                        lead,
                        effect: backspace(cells),
                        born: now,
                        last: now,
                    });
                }
            }
        }
    }

    /// THE HOLD — the line holds to the last cell: the fresh rows
    /// become the HELD LIST — walk the old slots: a ghost's slot
    /// holds its ghost, every other slot takes the next fresh line
    /// in order, the fresh lines not taken append. The tree is
    /// therefore the NEW tree with each ghost counted. Empty slots
    /// above a ghost close up, so record its new index as it lands.
    /// The standing law — the clamp, the pad, the air,
    /// the scroll window — runs over the held list unchanged. The
    /// ghost's line rides ownerless: the ripple never reaches it, and
    /// a ripple its owner had in flight finds no row. `seen` becomes
    /// THE HELD LIST — the ghosts riding inside, ownerless — so the
    /// next sight's diff and the next hold's walk speak the screen's
    /// own slots.
    pub(crate) fn hold(
        &mut self,
        rows: &[Line<'static>],
        owners: &[Option<ProcessName>],
    ) -> Vec<NamedRow> {
        let old_len = self.seen.len();
        let mut held: Vec<NamedRow> = Vec::with_capacity(old_len + rows.len());
        let mut next = 0usize;
        for slot in 0..old_len {
            if let Some(ghost) = self.flying.iter_mut().find(|ghost| ghost.slot == slot) {
                // held.len() <= slot: the walk cannot visit this ghost twice.
                ghost.slot = held.len();
                held.push((ghost.line.clone(), None));
            } else if next < rows.len() {
                let owner = owners.get(next).cloned().flatten();
                held.push((rows[next].clone(), owner));
                next += 1;
            }
        }
        for (offset, line) in rows[next..].iter().enumerate() {
            let owner = owners.get(next + offset).cloned().flatten();
            held.push((line.clone(), owner));
        }
        self.seen = held.clone();
        held
    }

    /// THE STRIPS — each ghost ON THE GLASS gets its strip: the
    /// screen row the render's own arithmetic names
    /// (`area.y + air + (slot − scroll)`), the extent the ripple's
    /// own (from `pad + lead` past the text, clipped to the glass),
    /// and the effect eating the real time since its last feed
    /// (`now − last`, unclamped — the CLOCK's own law: one 55ms feed
    /// erases five, eleven 1ms feeds erase one). Slots are content
    /// indices in this paint's held list, so a scroll, a resize
    /// or a re-root mid-flight re-lays the held list safely; a ghost
    /// scrolled out simply waits, its clock running from `born`.
    pub(crate) fn feed(
        &mut self,
        buf: &mut Buffer,
        area: Rect,
        pad: u16,
        air: u16,
        scroll: usize,
        now: Instant,
    ) {
        let budget = area.height as usize;
        for leaver in &mut self.flying {
            if leaver.slot < scroll || leaver.slot >= scroll + budget {
                continue;
            }
            let left = pad.saturating_add(leaver.lead);
            let width = (leaver.cells() as u16).min(area.width.saturating_sub(left));
            if width == 0 {
                continue;
            }
            let strip = Rect {
                x: area.x + left,
                y: area.y + air + (leaver.slot - scroll) as u16,
                width,
                height: 1,
            };
            let dt = now.saturating_duration_since(leaver.last);
            leaver.last = now;
            let step =
                tachyonfx::Duration::from_millis(u32::try_from(dt.as_millis()).unwrap_or(u32::MAX));
            leaver.effect.process(step, buf, strip);
        }
    }

    /// THE BEAT — the earliest boundary among the flying, `None` once
    /// none fly: `born + (erased + 1) · BACKSPACE_STEP`, the next
    /// cell's own fall. The derive prunes the spent (the paint after
    /// the last cell's erasure silences the arm). Derived at the
    /// render's tail, ONE `now` serving sight, hold and beat.
    pub(crate) fn next_wake(&mut self, now: Instant) -> Option<Instant> {
        self.flying
            .retain(|leaver| now.saturating_duration_since(leaver.born) < leaver.flight());
        self.flying
            .iter()
            .map(|leaver| {
                leaver.born
                    + Duration::from_millis((leaver.erased(now) as u64 + 1) * BACKSPACE_STEP)
            })
            .min()
    }

    /// The flying ghosts (the pins' read).
    #[cfg(test)]
    pub(crate) fn flying(&self) -> &[Leaver] {
        &self.flying
    }
}

/// THE BACKSPACE — one `Effect` a ghost, tachyonfx's custom-shader
/// door (`fx::effect_fn_buf` — the crate ships no backspace): the
/// timer runs the flight whole (`cells · BACKSPACE_STEP`), the
/// closure reads the crate's own clock (`elapsed = duration −
/// remaining` — the timer advances before the closure runs) and
/// blanks the strip's last `erased` cells into the air (the page's
/// wash: a blank cell on the washed glass). A row wider than the
/// glass clips honestly — the off-glass cells count FIRST
/// (`hidden = cells − rect.width`), so the erasure reaches the glass
/// exactly when the clock says the visible tail starts falling.
/// A strip outside the frame skips any missing cells.
pub(crate) fn backspace(cells: usize) -> Effect {
    let mut air = Cell::default();
    air.set_bg(theme::page());
    fx::effect_fn_buf(
        (cells, air),
        EffectTimer::from_ms(
            u32::try_from(cells as u64 * BACKSPACE_STEP).unwrap_or(u32::MAX),
            Interpolation::Linear,
        ),
        |(cells, air), ctx, buf| {
            let elapsed = ctx
                .timer
                .duration()
                .as_millis()
                .saturating_sub(ctx.timer.remaining().as_millis());
            let erased = ((elapsed / BACKSPACE_STEP as u32) as usize).min(*cells);
            let hidden = (*cells).saturating_sub(ctx.area.width as usize);
            let on_glass = erased.saturating_sub(hidden).min(ctx.area.width as usize);
            for index in 0..on_glass {
                let x = ctx.area.x + ctx.area.width - index as u16 - 1;
                if let Some(cell) = buf.cell_mut((x, ctx.area.y)) {
                    *cell = air.clone();
                }
            }
        },
    )
}
