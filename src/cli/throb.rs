//! The throbber's shared machinery: the beat, the face, the verdict,
//! and the tick → glyph pure function. A face is one template — an
//! ordered cycle of glyphs with its own terminal pair — and every
//! throbber in the crate walks a rolled face: the glyph palette's
//! ASCII column keeps the one plain cycle (this module's [`CYCLE`]),
//! its Nerd column rolls among three themed templates behind the
//! `--nerd-font` opt-in (single-width glyphs, no emoji — the palette
//! law holds there as everywhere). One roll per walk: a verb
//! invocation rolls once and its connect throbber and every bar share
//! the face, so a walk breathes as one organism. At the conclusion the
//! face swaps its glyph for the verdict's terminal — success or
//! failure, in place, never leaving — so a throbber that landed keeps
//! speaking.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::hash::Hasher;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::cli::glyphs::Spinner;

/// The plain cycle — the ASCII column's one spinner template. Each
/// glyph single-width in any terminal, the palette law's own
/// constraint, honored before the palette exists: the classic
/// four-stroke spinner.
pub const CYCLE: &[&str] = &["-", "\\", "|", "/"];

/// The beat — one pulse per step, the cadence the TUI dialog's title
/// and the CLI tree's bars share.
pub const STEP: Duration = Duration::from_millis(120);

/// The glyph for a tick on a face: every count lands — the modulo
/// wraps the face's own length, so a caller need only count its own
/// pulses and the cycle turns however long the template is.
pub fn glyph<'a>(face: &'a [&'a str], tick: usize) -> &'a str {
    face[tick % face.len()]
}

/// Roll a face from the palette's spinner set. The randomness is
/// std's own — each call seeds a fresh [`RandomState`] and folds in a
/// process-lifetime counter, so two rolls never agree. A cosmetic
/// pick: no dependency, no seeding story, and the set always answers
/// (the ASCII column's single template makes the roll the identity).
pub fn roll(spinners: &'static [&'static Spinner]) -> &'static Spinner {
    static ROLLS: AtomicUsize = AtomicUsize::new(0);
    let nth = ROLLS.fetch_add(1, Ordering::Relaxed);
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_usize(nth);
    let pick = (hasher.finish() % spinners.len() as u64) as usize;
    spinners[pick]
}

/// The walk's verdict — the throbber's terminal state. At the
/// conclusion every face swaps its glyph for the verdict's own
/// terminal (in place, never leaving), and the color is semantic:
/// success GREEN, failure RED, whatever the face. The one exception
/// is the summary line's background throbber — it disappears with the
/// operations registry as always and never wears a verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The walk concluded in success — the face's success glyph,
    /// green.
    Succeeded,
    /// The walk concluded in failure (or its story ended without a
    /// verdict — a stream that broke mid-walk) — the face's failure
    /// glyph, red.
    Failed,
}

#[cfg(test)]
mod tests {
    use super::CYCLE;
    use super::glyph;
    use super::roll;
    use crate::cli::glyphs::Spinner;

    #[test]
    fn the_plain_cycle_walks_and_wraps() {
        assert_eq!(glyph(CYCLE, 0), "-");
        assert_eq!(glyph(CYCLE, 1), "\\");
        assert_eq!(glyph(CYCLE, 2), "|");
        assert_eq!(glyph(CYCLE, 3), "/");
        // The wrap: the fifth pulse is the first glyph again — a caller
        // counting its own ticks never falls off the cycle.
        assert_eq!(glyph(CYCLE, 4), "-");
        assert_eq!(glyph(CYCLE, 7), "/");
        assert_eq!(glyph(CYCLE, 40), "-");
    }

    #[test]
    fn every_glyph_is_single_width() {
        for tick in 0..64 {
            let glyph = glyph(CYCLE, tick);
            assert_eq!(
                unicode_width::UnicodeWidthStr::width(glyph),
                1,
                "the palette law holds before the palette: {glyph:?}"
            );
        }
    }

    #[test]
    fn the_roll_picks_a_member_of_the_set() {
        static PLAIN: Spinner = Spinner {
            glyphs: CYCLE,
            colors: &[],
            success: "y",
            failure: "n",
        };
        static OTHER: Spinner = Spinner {
            glyphs: &["a", "b"],
            colors: &[],
            success: "y",
            failure: "n",
        };
        static SOLO: [&Spinner; 1] = [&PLAIN];
        static SET: [&Spinner; 2] = [&PLAIN, &OTHER];
        // A one-template set always answers with itself — the ASCII
        // column's roll is the identity.
        assert_eq!(roll(&SOLO).glyphs, CYCLE);
        // Any set answers with one of its own — the themed three or
        // anything else.
        assert!(SET.contains(&roll(&SET)), "the roll never leaves the set");
    }

    #[test]
    fn the_outcome_pair_is_the_verdicts() {
        use super::Outcome;
        // The verdict is a plain two: success and failure, nothing
        // between — the terminal pair is the whole story.
        assert_ne!(Outcome::Succeeded, Outcome::Failed);
    }
}
