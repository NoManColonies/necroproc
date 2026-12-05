//! The throbber's shared machinery: the tick → glyph pure function.
//! One fixed plain cycle, no palette entries — the themed glyph faces
//! (the nerd-font column behind the flag, the palette law's single
//! width, no emoji) are the decorative phase's first resident, and
//! they grow a face onto exactly this function. Single-width ASCII
//! holds already: the cycle is the classic four-stroke spinner.

use std::time::Duration;

/// The cycle — each glyph single-width, the palette law's own
/// constraint, honored before the palette exists.
const CYCLE: [&str; 4] = ["-", "\\", "|", "/"];

/// The beat — one pulse per step, the cadence the TUI dialog's title
/// and the CLI tree's bars share.
pub const STEP: Duration = Duration::from_millis(120);

/// The glyph for a tick: every count lands — the modulo wraps the
/// cycle, so a caller need only count its own pulses.
pub fn throb_glyph(tick: usize) -> &'static str {
    CYCLE[tick % CYCLE.len()]
}

/// The cycle for renderers that tick themselves — indicatif's
/// `tick_strings` speak the same four strokes as [`throb_glyph`], so
/// every throbber in the crate walks one dialect.
pub fn cycle() -> &'static [&'static str] {
    &CYCLE
}

#[cfg(test)]
mod tests {
    use super::throb_glyph;

    #[test]
    fn the_cycle_walks_and_wraps() {
        assert_eq!(throb_glyph(0), "-");
        assert_eq!(throb_glyph(1), "\\");
        assert_eq!(throb_glyph(2), "|");
        assert_eq!(throb_glyph(3), "/");
        // The wrap: the fifth pulse is the first glyph again — a caller
        // counting its own ticks never falls off the cycle.
        assert_eq!(throb_glyph(4), "-");
        assert_eq!(throb_glyph(7), "/");
        assert_eq!(throb_glyph(40), "-");
    }

    #[test]
    fn every_glyph_is_single_width() {
        for tick in 0..64 {
            let glyph = throb_glyph(tick);
            assert_eq!(
                unicode_width::UnicodeWidthStr::width(glyph),
                1,
                "the palette law holds before the palette: {glyph:?}"
            );
        }
    }
}
