//! The glyph palette: one table, two columns — ASCII (the
//! default) and Nerd Font (the `--nerd-font` opt-in). Every glyph the
//! CLI prints comes from here; no emoji anywhere in the crate. Headers
//! and tallies stay glyph-less plain text, so the table
//! covers exactly the concepts that carry one: the seven state icons,
//! the pin marker, and the error prefix. Two per-name verb lines borrow
//! rows: `unpin` uses the pin glyph (the word carries the direction) and
//! `restart` uses the rising bolt (a restart IS a fresh rising).
//!
//! The table also carries the throbbers' spinner set — one roll, per
//! walk, picks the face. The ASCII column keeps the single plain
//! cycle (the classic four-stroke spinner, owned by [`crate::cli::throb`]
//! and referenced here); the Nerd column holds six themed templates —
//! a circle, a hexagon, a battery, two clocks, a thermometer — each an
//! authored fill-and-drain arc (the doubled glyphs at the turns are
//! the animation's holds, part of the drawing). Under the flag the
//! walk's bars and the TUI dialog's title roll among the six, each
//! in its own color (named ANSI where a name exists — blue circle,
//! yellow hexagon, red thermometer; the 256 palette where it doesn't —
//! orange clock, pink outlined clock, and the battery's red-through-
//! yellow-to-green fill ladder, one color per glyph); the plain cycle
//! stays the default's whole story, uncolored.
//!
//! ASCII is the default: in a terminal without a Nerd Font the PUA
//! codepoints render as tofu, and terminals do not advertise Nerd Font
//! capability — guesswork would be worse than a flag, so `--nerd-font`
//! opts in. The Nerd codepoints are from the FA and MD sets of v3.5.1's
//! `glyphnames.json`, verified at implementation; they render
//! single-width in a Nerd Font terminal. (Review amended the two
//! not-running icons: idle is the hidden file — configured, nothing to
//! see yet — and stopped is sleep: laid to rest, can wake again.)
//!
//! EVERY glyph string carries its own trailing spacing, judged per
//! glyph on a real Nerd Font: the ASCII column keeps ONE blank (its
//! characters are tight and need the separator); the Nerd column keeps
//! TWO on the double-width glyphs — heart_pulse, skull_crossbones and
//! sleep, whose cell overflow eats the first blank and whose breathing
//! room is the second — and ONE on the others, without which the
//! message renders right against the icon. The blanks ride inside the
//! icon's styled span (`style.rs`), so overflow pixels can never
//! inherit a foreign
//! attribute.
//!
//! The theme layers over three sources, per the crate's own chain (the
//! same law that layers the socket): the `--nerd-font` flag, then the
//! `NECROPROC_GLYPHS` env var, then the config's `ui.glyphs` field,
//! then ASCII. The env var accepts `ascii` / `nerd-font` (`nerd` as an
//! alias); an invalid value is ignored — a cosmetic preference never
//! fails a verb. The reverse override rides the env layer inline
//! (`NECROPROC_GLYPHS=ascii necroproc status`), so every direction is
//! reachable without a second flag. Resolution happens ONCE per
//! invocation in `main` — verbs and the error prefix share the result.

use std::path::Path;

use anstyle::Ansi256Color;
use anstyle::AnsiColor;
use anstyle::Color;

use crate::cli::throb;
use crate::config::GlyphTheme;
use crate::config::read_ui_glyphs;
use crate::config::resolve_path;
use crate::entity::State;

/// One spinner template: the glyph arc and the colors it spins in.
/// The arc rides [`Spinner::glyphs`]; the colors are the face's
/// palette entry — a uniform face holds ONE color (the modulo
/// repeats it over every tick), a gradient face holds one per glyph
/// so a glyph's color is its own forever (the battery's fill
/// levels), and the plain cycle holds none. Each face's color comes
/// from the crate's own vocabulary (`anstyle`): named ANSI where a
/// name exists, the 256 palette where it doesn't — the CLI renders
/// the codes directly, the TUI crosses them to ratatui.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spinner {
    /// The arc, in tick order — each glyph single-width.
    pub glyphs: &'static [&'static str],
    /// The color per tick — see the struct doc for the three shapes.
    pub colors: &'static [Color],
}

impl Spinner {
    /// The color for a tick, if the face carries one — the modulo
    /// walks the face's own color set the way [`crate::cli::throb`]'s
    /// glyph walks its arcs.
    pub fn color(&self, tick: usize) -> Option<Color> {
        if self.colors.is_empty() {
            None
        } else {
            Some(self.colors[tick % self.colors.len()])
        }
    }
}

/// One theme's glyph column. Each string is the glyph plus its own
/// trailing spacing — per glyph, not per column (ASCII: one blank
/// everywhere; Nerd: two on the double-width heart_pulse / skull /
/// sleep, one on the rest — see [`Glyphs::NERD`]) — so writers emit
/// the string as-is and the icon's separator travels with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyphs {
    /// `Idle` — registered, nothing has happened yet.
    pub idle: &'static str,
    /// `Summoning` — a spawn attempt gated on its deps.
    pub summoning: &'static str,
    /// `Rising` — a spawn attempt executing.
    pub rising: &'static str,
    /// `Alive` — the child is running.
    pub alive: &'static str,
    /// `Degraded` — running but unwell (a continuous check's probe
    /// failed; the next passing probe recovers).
    pub degraded: &'static str,
    /// `Crashed` — unexpected death; also the error prefix (death and
    /// failure share a glyph).
    pub crashed: &'static str,
    /// `Banished` — stopped on purpose.
    pub stopped: &'static str,
    /// `Dying` — a kill is in flight.
    pub stopping: &'static str,
    /// The pin marker — the status tree's pinned roots and the per-name
    /// prefix of `pin`/`unpin` (the word carries the direction).
    pub pin: &'static str,
    /// The throbber faces — the spinner templates this column offers
    /// the roll, each with its own color (see [`Spinner`]). The ASCII
    /// column offers the single plain cycle, uncolored; the Nerd
    /// column offers the six themed arcs in theirs.
    pub spinners: &'static [&'static Spinner],
}

impl Glyphs {
    /// The glyph for a lifecycle state.
    pub fn for_state(&self, state: State) -> &'static str {
        match state {
            State::Idle => self.idle,
            State::Summoning => self.summoning,
            State::Rising => self.rising,
            State::Alive => self.alive,
            State::Degraded => self.degraded,
            State::Crashed(_) => self.crashed,
            State::DepsFailed => self.crashed,
            State::RetryingDeps | State::Restarting | State::SwappingPreset(_) => self.summoning,
            State::Banished => self.stopped,
            State::Dying => self.stopping,
        }
    }

    /// The error-line prefix — the same glyph as [`Glyphs::crashed`]:
    /// to a user, an error is a small death.
    pub fn error(&self) -> &'static str {
        self.crashed
    }

    /// Nerd Font glyphs — the `--nerd-font` opt-in (FA + MD sets,
    /// v3.5.1 codepoints). Trailing spacing is PER GLYPH, judged on a
    /// real Nerd Font: heart_pulse, skull_crossbones and sleep render
    /// double-width and keep TWO blanks (the first absorbs the cell
    /// overflow, the second is breathing room); every other glyph
    /// carries ONE — without it the message renders right against the
    /// icon.
    pub const NERD: Glyphs = Glyphs {
        idle: "\u{f0613} ",     // md-file_hidden
        summoning: "\u{f0d0} ", // fa-wand_magic
        rising: "\u{f0e7} ",    // fa-bolt
        alive: "\u{f21e}  ",    // fa-heart_pulse — wide
        degraded: "\u{f7a9}  ", // fa-heart_crack — wide (the heart still beats, cracked)
        crashed: "\u{ef0e}  ",  // fa-skull_crossbones — wide
        stopped: "\u{f04b2}  ", // md-sleep — wide
        stopping: "\u{f252} ",  // fa-hourglass_half
        pin: "\u{f08d} ",       // fa-thumbtack
        spinners: &[
            &CIRCLE,
            &HEXAGON,
            &BATTERY,
            &CLOCK,
            &CLOCK_OUTLINE,
            &THERMOMETER,
        ],
    };

    /// ASCII glyphs — the default: stable width in any terminal. One
    /// trailing blank each, the icon separator.
    pub const ASCII: Glyphs = Glyphs {
        idle: ". ",
        summoning: "~ ",
        rising: "^ ",
        alive: "+ ",
        degraded: "! ",
        crashed: "x ",
        stopped: "# ",
        stopping: "- ",
        pin: "* ",
        spinners: &[&Spinner {
            glyphs: throb::CYCLE,
            colors: &[],
        }],
    };
}

/// The circle's ring fills and drains — the dot travels the arc, holds
/// at each end, and comes back around.
const CIRCLE: Spinner = Spinner {
    glyphs: &[
        "\u{f0766}",
        "\u{f0a9e}",
        "\u{f0a9f}",
        "\u{f0aa0}",
        "\u{f0aa1}",
        "\u{f0aa2}",
        "\u{f0aa3}",
        "\u{f0aa4}",
        "\u{f0aa5}",
        "\u{f0aa5}",
        "\u{f0aa4}",
        "\u{f0aa3}",
        "\u{f0aa2}",
        "\u{f0aa1}",
        "\u{f0aa0}",
        "\u{f0a9f}",
        "\u{f0a9e}",
        "\u{f0766}",
        "\u{f0766}",
    ],
    colors: &[Color::Ansi(AnsiColor::Blue)],
};

/// The hexagon's faces light and dim — the same hold-and-turn arc in
/// six sides.
const HEXAGON: Spinner = Spinner {
    glyphs: &[
        "\u{f02d9}",
        "\u{f0ac3}",
        "\u{f0ac4}",
        "\u{f0ac5}",
        "\u{f0ac6}",
        "\u{f0ac7}",
        "\u{f0ac8}",
        "\u{f0ac8}",
        "\u{f0ac7}",
        "\u{f0ac6}",
        "\u{f0ac5}",
        "\u{f0ac4}",
        "\u{f0ac3}",
        "\u{f02d9}",
        "\u{f02d9}",
    ],
    colors: &[Color::Ansi(AnsiColor::Yellow)],
};

/// The battery charges and discharges — the cell fills to full, holds
/// empty a beat, and pours back out.
/// The battery charges and discharges — the cell fills to full, holds
/// empty a beat, and pours back out. The arc's glyphs are its fill
/// ladder: the outline battery the low end, the plain battery the
/// full, the ten-percent steps between — and each glyph keeps its
/// LEVEL's color (the 256 palette walking red at empty through yellow
/// at half to green at full), so the color reads the charge while the
/// cell climbs.
const BATTERY: Spinner = Spinner {
    glyphs: &[
        "\u{f008e}",
        "\u{f007a}",
        "\u{f007b}",
        "\u{f007c}",
        "\u{f007d}",
        "\u{f007e}",
        "\u{f007f}",
        "\u{f0080}",
        "\u{f0081}",
        "\u{f0082}",
        "\u{f0079}",
        "\u{f0079}",
        "\u{f0082}",
        "\u{f0081}",
        "\u{f0080}",
        "\u{f007f}",
        "\u{f007e}",
        "\u{f007d}",
        "\u{f007c}",
        "\u{f007b}",
        "\u{f007a}",
        "\u{f008e}",
    ],
    colors: &[
        Color::Ansi256(Ansi256Color(196)), //   0% — red
        Color::Ansi256(Ansi256Color(203)), //  10%
        Color::Ansi256(Ansi256Color(209)), //  20%
        Color::Ansi256(Ansi256Color(214)), //  30%
        Color::Ansi256(Ansi256Color(220)), //  40%
        Color::Ansi256(Ansi256Color(226)), //  50% — yellow
        Color::Ansi256(Ansi256Color(190)), //  60%
        Color::Ansi256(Ansi256Color(154)), //  70%
        Color::Ansi256(Ansi256Color(118)), //  80%
        Color::Ansi256(Ansi256Color(82)),  //  90%
        Color::Ansi256(Ansi256Color(46)),  // 100% — green
        Color::Ansi256(Ansi256Color(46)),
        Color::Ansi256(Ansi256Color(82)),
        Color::Ansi256(Ansi256Color(118)),
        Color::Ansi256(Ansi256Color(154)),
        Color::Ansi256(Ansi256Color(190)),
        Color::Ansi256(Ansi256Color(226)),
        Color::Ansi256(Ansi256Color(220)),
        Color::Ansi256(Ansi256Color(214)),
        Color::Ansi256(Ansi256Color(209)),
        Color::Ansi256(Ansi256Color(203)),
        Color::Ansi256(Ansi256Color(196)),
    ],
};

/// The clock's hand sweeps the dial and back — solid face.
const CLOCK: Spinner = Spinner {
    glyphs: &[
        "\u{f144a}",
        "\u{f143f}",
        "\u{f1440}",
        "\u{f1441}",
        "\u{f1442}",
        "\u{f1443}",
        "\u{f1444}",
        "\u{f1445}",
        "\u{f1446}",
        "\u{f1447}",
        "\u{f1448}",
        "\u{f1449}",
    ],
    colors: &[Color::Ansi256(Ansi256Color(208))],
};

/// The clock's hand again, outlined — the same sweep, a lighter
/// stroke.
const CLOCK_OUTLINE: Spinner = Spinner {
    glyphs: &[
        "\u{f1456}",
        "\u{f144b}",
        "\u{f144c}",
        "\u{f144d}",
        "\u{f144e}",
        "\u{f144f}",
        "\u{f1450}",
        "\u{f1451}",
        "\u{f1452}",
        "\u{f1453}",
        "\u{f1454}",
        "\u{f1455}",
    ],
    colors: &[Color::Ansi256(Ansi256Color(218))],
};

/// The thermometer's mercury climbs to the top, holds cold a beat,
/// and sinks back down.
const THERMOMETER: Spinner = Spinner {
    glyphs: &[
        "\u{f2cb}", "\u{f2ca}", "\u{f2c9}", "\u{f2c8}", "\u{f2c7}", "\u{f2c7}", "\u{f2c8}",
        "\u{f2c9}", "\u{f2ca}", "\u{f2cb}",
    ],
    colors: &[Color::Ansi(AnsiColor::Red)],
};

/// The env var's value → a theme. Accepts `ascii`, `nerd-font`, and the
/// `nerd` alias, case-insensitively with surrounding whitespace trimmed;
/// anything else is `None` (the layer is ignored — a typo'd rc line
/// never fails a verb).
pub fn parse_env_value(value: &str) -> Option<GlyphTheme> {
    match value.trim().to_ascii_lowercase().as_str() {
        "ascii" => Some(GlyphTheme::Ascii),
        "nerd-font" | "nerd" => Some(GlyphTheme::NerdFont),
        _ => None,
    }
}

/// A config-layer theme → its column. The mapping lives here, at the
/// presentation layer, so `config` never depends on `cli`.
fn theme_glyphs(theme: GlyphTheme) -> &'static Glyphs {
    match theme {
        GlyphTheme::Ascii => &Glyphs::ASCII,
        GlyphTheme::NerdFont => &Glyphs::NERD,
    }
}

/// The pure precedence core (unit-testable without the process env or
/// the fs): flag > env > config > ASCII — the same law that layers the
/// socket.
fn pick(flag: bool, env: Option<&str>, config: Option<GlyphTheme>) -> &'static Glyphs {
    if flag {
        return &Glyphs::NERD;
    }
    if let Some(theme) = env.and_then(parse_env_value) {
        return theme_glyphs(theme);
    }
    if let Some(theme) = config {
        return theme_glyphs(theme);
    }
    &Glyphs::ASCII
}

/// The verb-facing resolution: [`pick`] with the env var and the config
/// peek filled in. The config layer is LENIENT — a missing file, an
/// unparsable one, or an invalid `ui.glyphs` value skips the layer
/// (discovery's strict socket peek still guards the verb's actual
/// connection; a cosmetic preference never fails a verb). This is the
/// one resolution point: `main` calls it once per invocation and hands
/// the result to the verb AND the error path, so a run's chrome always
/// agrees with itself.
pub fn resolve_theme(flag: bool, explicit_config: Option<&Path>) -> &'static Glyphs {
    let env =
        std::env::var_os("NECROPROC_GLYPHS").map(|value| value.to_string_lossy().into_owned());
    let config = read_config_theme(explicit_config);
    pick(flag, env.as_deref(), config)
}

/// The config layer of [`resolve_theme`]: the same config search the boot
/// uses, read for `ui.glyphs` only; any failure means the layer is
/// absent.
fn read_config_theme(explicit_config: Option<&Path>) -> Option<GlyphTheme> {
    let path = resolve_path(explicit_config);
    if !path.exists() {
        return None;
    }
    read_ui_glyphs(&path).unwrap_or(None)
}

#[cfg(test)]
mod tests {
    use anstyle::Ansi256Color;
    use anstyle::AnsiColor;
    use anstyle::Color;

    use super::parse_env_value;
    use super::pick;

    use crate::cli::glyphs::Glyphs;
    use crate::config::GlyphTheme;
    use crate::entity::CrashReason;
    use crate::entity::State;

    #[test]
    fn the_layers_stack_flag_over_env_over_config() {
        // The law is the socket's: flag > env > config > default.
        let nerd = GlyphTheme::NerdFont;
        let ascii = GlyphTheme::Ascii;

        // The flag wins over everything, even a config+env saying ascii.
        assert_eq!(pick(true, Some("ascii"), Some(ascii)), &Glyphs::NERD);
        // The env var beats the config, in both directions.
        assert_eq!(pick(false, Some("nerd-font"), Some(ascii)), &Glyphs::NERD);
        assert_eq!(pick(false, Some("ascii"), Some(nerd)), &Glyphs::ASCII);
        // The config layer beats the default, in both directions.
        assert_eq!(pick(false, None, Some(nerd)), &Glyphs::NERD);
        assert_eq!(pick(false, None, Some(ascii)), &Glyphs::ASCII);
        // No layers: ASCII.
        assert_eq!(pick(false, None, None), &Glyphs::ASCII);
    }

    #[test]
    fn an_invalid_env_value_ignores_the_layer() {
        // A typo'd rc line never fails a verb — the layer is skipped, so
        // the config beneath (or the default) applies.
        assert_eq!(
            pick(false, Some("nerdfont"), Some(GlyphTheme::NerdFont)),
            &Glyphs::NERD
        );
        assert_eq!(pick(false, Some(""), None), &Glyphs::ASCII);
        assert_eq!(
            pick(false, Some("Nerd-Font"), Some(GlyphTheme::Ascii)),
            &Glyphs::NERD
        );
    }

    #[test]
    fn the_env_parser_accepts_the_documented_vocabulary() {
        assert_eq!(parse_env_value("ascii"), Some(GlyphTheme::Ascii));
        assert_eq!(parse_env_value("nerd-font"), Some(GlyphTheme::NerdFont));
        assert_eq!(parse_env_value("nerd"), Some(GlyphTheme::NerdFont));
        assert_eq!(
            parse_env_value("  NERD-FONT \n"),
            Some(GlyphTheme::NerdFont)
        );
        assert_eq!(parse_env_value("nerdfont"), None);
        assert_eq!(parse_env_value("emoji"), None);
        assert_eq!(parse_env_value(""), None);
    }

    #[test]
    fn both_columns_cover_every_state() {
        let states = [
            State::Idle,
            State::Summoning,
            State::Rising,
            State::Alive,
            State::Crashed(CrashReason::Exited(Some(7))),
            State::Banished,
            State::Dying,
        ];
        for theme in [&Glyphs::NERD, &Glyphs::ASCII] {
            let glyphs: Vec<_> = states.iter().map(|s| theme.for_state(s.clone())).collect();
            for glyph in &glyphs {
                assert!(!glyph.is_empty(), "{theme:?} has an empty glyph");
            }
            // One instantiation per state — no two states share a glyph.
            let mut seen = glyphs.clone();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), states.len(), "{theme:?} repeats a glyph");
        }
    }

    #[test]
    fn the_error_prefix_is_the_crash_skull() {
        assert_eq!(Glyphs::NERD.error(), Glyphs::NERD.crashed);
        assert_eq!(Glyphs::ASCII.error(), Glyphs::ASCII.crashed);
    }
    /// The arcs are authored drawings — the goldens pin every
    /// codepoint in order, so a cosmetic table still deserves its
    /// exactness (the doubled glyphs at the turns are the holds).
    #[test]
    fn the_nerd_column_spins_the_six_authored_arcs() {
        let arcs = Glyphs::NERD.spinners;
        assert_eq!(arcs.len(), 6, "six templates on offer");
        let lengths = [19, 15, 22, 12, 12, 10];
        for (face, len) in arcs.iter().zip(lengths) {
            assert_eq!(face.glyphs.len(), len, "each arc's authored length");
        }
        assert_eq!(
            arcs[0].glyphs,
            &[
                "\u{f0766}",
                "\u{f0a9e}",
                "\u{f0a9f}",
                "\u{f0aa0}",
                "\u{f0aa1}",
                "\u{f0aa2}",
                "\u{f0aa3}",
                "\u{f0aa4}",
                "\u{f0aa5}",
                "\u{f0aa5}",
                "\u{f0aa4}",
                "\u{f0aa3}",
                "\u{f0aa2}",
                "\u{f0aa1}",
                "\u{f0aa0}",
                "\u{f0a9f}",
                "\u{f0a9e}",
                "\u{f0766}",
                "\u{f0766}",
            ][..],
            "the circle arc, verbatim"
        );
        assert_eq!(
            arcs[1].glyphs,
            &[
                "\u{f02d9}",
                "\u{f0ac3}",
                "\u{f0ac4}",
                "\u{f0ac5}",
                "\u{f0ac6}",
                "\u{f0ac7}",
                "\u{f0ac8}",
                "\u{f0ac8}",
                "\u{f0ac7}",
                "\u{f0ac6}",
                "\u{f0ac5}",
                "\u{f0ac4}",
                "\u{f0ac3}",
                "\u{f02d9}",
                "\u{f02d9}",
            ][..],
            "the hexagon arc, verbatim"
        );
        assert_eq!(
            arcs[2].glyphs,
            &[
                "\u{f008e}",
                "\u{f007a}",
                "\u{f007b}",
                "\u{f007c}",
                "\u{f007d}",
                "\u{f007e}",
                "\u{f007f}",
                "\u{f0080}",
                "\u{f0081}",
                "\u{f0082}",
                "\u{f0079}",
                "\u{f0079}",
                "\u{f0082}",
                "\u{f0081}",
                "\u{f0080}",
                "\u{f007f}",
                "\u{f007e}",
                "\u{f007d}",
                "\u{f007c}",
                "\u{f007b}",
                "\u{f007a}",
                "\u{f008e}",
            ][..],
            "the battery arc, verbatim"
        );
        assert_eq!(
            arcs[3].glyphs,
            &[
                "\u{f144a}",
                "\u{f143f}",
                "\u{f1440}",
                "\u{f1441}",
                "\u{f1442}",
                "\u{f1443}",
                "\u{f1444}",
                "\u{f1445}",
                "\u{f1446}",
                "\u{f1447}",
                "\u{f1448}",
                "\u{f1449}",
            ][..],
            "the clock arc, verbatim"
        );
        assert_eq!(
            arcs[4].glyphs,
            &[
                "\u{f1456}",
                "\u{f144b}",
                "\u{f144c}",
                "\u{f144d}",
                "\u{f144e}",
                "\u{f144f}",
                "\u{f1450}",
                "\u{f1451}",
                "\u{f1452}",
                "\u{f1453}",
                "\u{f1454}",
                "\u{f1455}",
            ][..],
            "the outlined clock arc, verbatim"
        );
        assert_eq!(
            arcs[5].glyphs,
            &[
                "\u{f2cb}", "\u{f2ca}", "\u{f2c9}", "\u{f2c8}", "\u{f2c7}", "\u{f2c7}", "\u{f2c8}",
                "\u{f2c9}", "\u{f2ca}", "\u{f2cb}",
            ][..],
            "the thermometer arc, verbatim"
        );
    }

    /// The default's whole story is the one plain cycle, uncolored —
    /// the ASCII column offers nothing themed.
    #[test]
    fn the_ascii_column_spins_the_plain_cycle() {
        let face = &Glyphs::ASCII.spinners[0];
        assert_eq!(face.glyphs, crate::cli::throb::CYCLE);
        assert_eq!(face.colors, &[], "the plain face carries no color");
        assert_eq!(face.color(0), None);
        assert_eq!(face.color(7), None);
    }

    /// Each face spins in its color: the five uniform faces hold one
    /// color each — circle blue, hexagon yellow, clock orange, the
    /// outlined clock pink, thermometer red — and the battery walks
    /// its fill ladder, every glyph in its LEVEL's color (red at the
    /// outline, green at the full battery, the ramp between), so a
    /// glyph's color never changes however the arc runs.
    #[test]
    fn every_face_spins_in_its_own_color() {
        let arcs = Glyphs::NERD.spinners;
        let uniform = [
            (0, Color::Ansi(AnsiColor::Blue), "circle"),
            (1, Color::Ansi(AnsiColor::Yellow), "hexagon"),
            (3, Color::Ansi256(Ansi256Color(208)), "clock"),
            (4, Color::Ansi256(Ansi256Color(218)), "outlined clock"),
            (5, Color::Ansi(AnsiColor::Red), "thermometer"),
        ];
        for (index, color, name) in uniform {
            let face = &arcs[index];
            assert_eq!(face.colors, &[color], "{name}'s color");
            assert_eq!(face.color(0), Some(color), "{name} at tick 0");
            assert_eq!(
                face.color(face.glyphs.len() + 3),
                Some(color),
                "{name} wraps onto the same color"
            );
        }

        // The battery: one color per glyph, level for level — so
        // identical glyphs agree, the ladder's ends are red and
        // green, and the arc mirrors.
        let battery = &arcs[2];
        assert_eq!(battery.colors.len(), battery.glyphs.len());
        for i in 0..battery.glyphs.len() {
            for j in 0..battery.glyphs.len() {
                if battery.glyphs[i] == battery.glyphs[j] {
                    assert_eq!(
                        battery.colors[i], battery.colors[j],
                        "glyph {} keeps its level's color",
                        battery.glyphs[i]
                    );
                }
            }
        }
        assert_eq!(
            battery.colors[0],
            Color::Ansi256(Ansi256Color(196)),
            "the outline battery, empty: red"
        );
        assert_eq!(
            battery.colors[battery.colors.len() - 1],
            Color::Ansi256(Ansi256Color(196)),
            "the arc lands back on empty"
        );
        assert_eq!(
            battery.color(10),
            Some(Color::Ansi256(Ansi256Color(46))),
            "the full battery: green"
        );
        // The full ramp: red through yellow to green, level by level.
        let ramp = [196, 203, 209, 214, 220, 226, 190, 154, 118, 82, 46];
        for (level, index) in ramp.iter().enumerate() {
            assert_eq!(
                battery.colors[level],
                Color::Ansi256(Ansi256Color(*index)),
                "level {level}0% rides 256:{}",
                index
            );
        }

        // The shape law: a face's colors are none, one, or one per
        // glyph — nothing else.
        for face in Glyphs::NERD
            .spinners
            .iter()
            .chain(Glyphs::ASCII.spinners.iter())
        {
            assert!(
                face.colors.len() <= 1 || face.colors.len() == face.glyphs.len(),
                "a face carries none, one, or a color per glyph"
            );
        }
    }

    /// The palette law reaches the spinners: every glyph in every
    /// face of either column is single-width.
    #[test]
    fn every_spinner_glyph_is_single_width() {
        for face in Glyphs::NERD
            .spinners
            .iter()
            .chain(Glyphs::ASCII.spinners.iter())
        {
            for glyph in face.glyphs.iter() {
                assert_eq!(
                    unicode_width::UnicodeWidthStr::width(*glyph),
                    1,
                    "the spinner set honors the palette law: {glyph:?}"
                );
            }
        }
    }
}
