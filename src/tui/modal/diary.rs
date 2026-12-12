//! The log modal's scrollback seat: the ring, the END-ANCHORED
//! offset, and the seen/view ledger — [`Diary::settle`] is the pin's
//! reconciliation, run inside the render.

use ratatui::layout::Rect;

use crate::tui::text::wrap_chunks;
use crate::util::logging::LogLine;
use crate::util::logging::RingTee;

/// The log modal's live source and its scrollback seat: the
/// ring itself, plus the END-ANCHORED scroll offset — wrapped rows
/// measured BACK from the live edge, so 0 is the live tail and every
/// older row is one step further from home. The anchor is what makes
/// the pin: lines landing at the tail add rows BELOW the detached
/// window, so the offset grows by exactly those rows (reconciled
/// against [`Diary::seen`] at each render) and the window's content
/// stands still. `view` remembers the last settled glass height —
/// the PgUp/PgDn step. The title rides here too — the enum arm's
/// mutable borrow covers both seat and name, and the detached glass
/// derives its distance-marked form from it.
pub(in crate::tui) struct Diary {
    pub(super) title: String,
    pub(super) tee: RingTee,
    pub(super) offset: usize,
    pub(super) seen: usize,
    pub(super) view: usize,
    /// The painted glass, ridden back at the render — the outside-
    /// click dismiss's "outside" (the global law: every modal
    /// answers a press off its glass with Esc's mouse twin).
    pub(super) glass: Option<Rect>,
}

impl Diary {
    /// The seat's rows above the live edge — the dispatch tests'
    /// read (the fields stay modal-internal).
    #[cfg(test)]
    pub(in crate::tui) fn offset(&self) -> usize {
        self.offset
    }

    /// Reconcile the scroll seat against the ring's CURRENT truth at
    /// the render width — THE END-ANCHOR PIN. The lines that landed
    /// since the last render add rows BELOW the detached window, so
    /// the offset grows by exactly those rows and the window's
    /// content stands still while the tail moves beneath it; at the
    /// live edge the bump is skipped (the tail follows anyway, and
    /// the ledger still advances so the NEXT detach pins from the
    /// fresh truth). The offset then clamps at both ends: 0, and the
    /// oldest retained row — fallen lines are gone, the window never
    /// climbs into the void, and a ring smaller than the glass has no
    /// scrollback at all. Returns the ring's snapshot for the render
    /// to wrap.
    pub(super) fn settle(&mut self, width: u16, view: usize) -> Vec<LogLine> {
        let lines = self.tee.lines();
        let start = self.seen.min(lines.len());
        let landed: usize = lines[start..]
            .iter()
            .map(|line| wrap_chunks(&line.text, width).len())
            .sum();
        if self.offset > 0 {
            self.offset += landed;
        }
        self.seen = lines.len();
        self.view = view;
        let total: usize = lines
            .iter()
            .map(|line| wrap_chunks(&line.text, width).len())
            .sum();
        self.offset = self.offset.min(total.saturating_sub(view));
        lines
    }
}
