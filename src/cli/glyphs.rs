//! The glyph palette: the THEMED chrome — one table, two columns —
//! ASCII (the default) and Nerd Font (the `--nerd-font` opt-in). Every
//! themed glyph the CLI prints comes from here; no emoji anywhere in
//! the crate. The table covers exactly the concepts that carry a
//! THEME: the pin marker and the throbbers' spinner set. Two per-name
//! verb lines borrow a row: `unpin` uses the pin glyph (the word
//! carries the direction) and `restart` uses the rising row (a
//! restart IS a fresh rising).
//!
//! The LIFECYCLE state glyphs are not here — they left the theme
//! entirely: static, themeless, one face every surface and theme
//! speaks ([`state_glyph`]). The set: alive `●`, degraded `●`,
//! crashed `◉`, deps-failed `◉`, banished `○`, idle `◌` — and the six
//! in-flight (`*-ing`) states speak the throbber's resting frame `○`
//! ([`throb_glyph`] alternates the two frames where a surface
//! animates). The error prefix follows crashed to `◉`
//! ([`error_glyph`] — an error is a small death, unchanged law).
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
//! single-width in a Nerd Font terminal.
//!
//! EVERY glyph string carries its own trailing spacing, judged per
//! glyph: the themed columns keep it inside the string (ASCII's pin:
//! one blank; the Nerd pin: two — the cell overflow eats the first
//! and the breathing room is the second), and the static set keeps
//! one blank per glyph (its characters are tight and need the
//! separator). The blanks ride inside the icon's styled span
//! (`style.rs`), so overflow pixels can never inherit a foreign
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

/// The lifecycle glyphs — STATIC, THEMELESS: one face every surface
/// and theme speaks, so a column choice never moves a state's mark.
/// Each string carries its own trailing blank (the separator — the
/// palette's spacing law), and every character is single-width (the
/// palette law): `●` U+25CF, `◉` U+25C9, `○` U+25CB, `◌` U+25CC.
/// The set: alive and degraded share the solid disk (running either
/// way — the word and color tell them apart); crashed and deps-failed
/// share the fisheye (held or dead, a stoppage either way); banished
/// speaks the hollow circle (laid to rest, revivable); idle the
/// dotted circle (configured, never summoned — the faintest mark);
/// the six in-flight states speak [`THROB_REST`], the throbber's
/// resting frame, where a surface does not animate.
pub const ALIVE: &str = "● "; // U+25CF — the beating disk
pub const DEGRADED: &str = "● "; // U+25CF — the same disk, unwell
pub const CRASHED: &str = "◉ "; // U+25C9 — the stopped eye
pub const DEPS_FAILED: &str = "◉ "; // U+25C9 — the same stoppage, held
pub const BANISHED: &str = "○ "; // U+25CB — the hollow rest
pub const IDLE: &str = "◌ "; // U+25CC — the dotted never-was

/// The in-flight throbber's two frames — the resting hollow and the
/// beating fisheye, alternating on the beat ([`throb_glyph`]). The
/// static surfaces speak [`THROB_REST`]; an animated surface walks
/// the pair, its color riding the state's own style throughout.
pub const THROB_REST: &str = "○ "; // U+25CB
pub const THROB_BEAT: &str = "◉ "; // U+25C9

/// The glyph for a lifecycle state — the resting face everywhere:
/// the CLI status tree, the procs modal, and the verb dialog rows
/// speak this; the dashboard's tree rows pass an in-flight state
/// through [`throb_glyph`] with the beat counter instead (the frames
/// agree at even ticks).
pub fn state_glyph(state: &State) -> &'static str {
    match state {
        State::Alive => ALIVE,
        State::Degraded(_) => DEGRADED,
        State::Crashed(_) => CRASHED,
        State::DepsFailed => DEPS_FAILED,
        State::Idle => IDLE,
        State::Banished => BANISHED,
        State::Summoning
        | State::Rising
        | State::RetryingDeps
        | State::Restarting
        | State::SwappingPreset(_)
        | State::Dying => THROB_REST,
    }
}

/// The in-flight throbber's frame for a beat tick — `○`↔`◉` by
/// parity. The color is never ours to choose: the glyph span rides
/// the state's own style (the five commanded states cyan, dying dim —
/// the `state_style` family), and glyph and word agree (the crashed
/// law).
pub fn throb_glyph(tick: usize) -> &'static str {
    if tick.is_multiple_of(2) {
        THROB_REST
    } else {
        THROB_BEAT
    }
}

/// The glyph for a state on an ANIMATED surface: the settled states
/// keep their fixed faces whatever the beat, the six in-flight states
/// walk the throbber's two frames by the tick's parity. The
/// non-animated surfaces speak the resting law ([`state_glyph`]);
/// this selection is every pulsing surface's shared face — the
/// dashboard's tree rows, the verb dialog's rows, the procs
/// dropdown's rows.
pub fn animated_glyph(state: &State, tick: usize) -> &'static str {
    if state.is_in_flight() {
        throb_glyph(tick)
    } else {
        state_glyph(state)
    }
}

/// The error-line prefix — the same glyph as [`CRASHED`]: to a user,
/// an error is a small death (unchanged law).
pub fn error_glyph() -> &'static str {
    CRASHED
}

/// One theme's glyph column. Each string is the glyph plus its own
/// trailing spacing — per glyph, not per column (see the module doc) —
/// so writers emit the string as-is and the icon's separator travels
/// with it. The lifecycle states are NOT themed: they speak the
/// static set ([`state_glyph`]) whatever this column says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyphs {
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
    /// Nerd Font glyphs — the `--nerd-font` opt-in (FA + MD sets,
    /// v3.5.1 codepoints). The pin keeps TWO trailing blanks: it
    /// renders wide on a real Nerd Font, the first absorbing the cell
    /// overflow, the second the breathing room.
    pub const NERD: Glyphs = Glyphs {
        pin: "\u{f08d} ", // fa-thumbtack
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
    /// trailing blank, the icon separator.
    pub const ASCII: Glyphs = Glyphs {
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
        "\u{f2cb}", "\u{f2ca}", "\u{f2c9}", "\u{f2c8}", "\u{f2c7}", "\u{f2c7}", "\u{f2c7}",
        "\u{f2c8}", "\u{f2c9}", "\u{f2ca}", "\u{f2cb}", "\u{f2cb}",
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
    use crate::entity::DegradedReason;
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
    fn the_error_prefix_is_the_stopped_eye() {
        assert_eq!(super::error_glyph(), super::CRASHED);
    }

    /// The palette law over the static set: every glyph single-width,
    /// no emoji, and the exact codepoints pinned — a cosmetic swap
    /// deserves its exactness.
    #[test]
    fn the_static_set_is_single_width_and_exact() {
        assert_eq!(super::ALIVE, "\u{25cf} ");
        assert_eq!(super::DEGRADED, "\u{25cf} ");
        assert_eq!(super::CRASHED, "\u{25c9} ");
        assert_eq!(super::DEPS_FAILED, "\u{25c9} ");
        assert_eq!(super::BANISHED, "\u{25cb} ");
        assert_eq!(super::IDLE, "\u{25cc} ");
        assert_eq!(super::THROB_REST, "\u{25cb} ");
        assert_eq!(super::THROB_BEAT, "\u{25c9} ");
        for glyph in [
            super::ALIVE,
            super::DEGRADED,
            super::CRASHED,
            super::DEPS_FAILED,
            super::BANISHED,
            super::IDLE,
            super::THROB_REST,
            super::THROB_BEAT,
        ] {
            // The glyph proper is single-width (the palette law); the
            // trailing separator blank is the string's own, not width.
            assert_eq!(
                unicode_width::UnicodeWidthStr::width(glyph.trim_end()),
                1,
                "the static set honors the palette law: {glyph:?}"
            );
            assert_eq!(
                unicode_width::UnicodeWidthStr::width(glyph),
                2,
                "glyph + one trailing blank: {glyph:?}"
            );
        }
    }

    /// Every state speaks its resting face; the six in-flight states
    /// speak the throbber's resting frame, and only they ride
    /// `is_in_flight`.
    #[test]
    fn every_state_speaks_its_resting_face() {
        assert_eq!(super::state_glyph(&State::Alive), super::ALIVE);
        assert_eq!(
            super::state_glyph(&State::Degraded(DegradedReason::Check)),
            super::DEGRADED
        );
        assert_eq!(
            super::state_glyph(&State::Crashed(CrashReason::Exited(Some(7)))),
            super::CRASHED
        );
        assert_eq!(super::state_glyph(&State::DepsFailed), super::DEPS_FAILED);
        assert_eq!(super::state_glyph(&State::Idle), super::IDLE);
        assert_eq!(super::state_glyph(&State::Banished), super::BANISHED);

        let in_flight = [
            State::Summoning,
            State::Rising,
            State::RetryingDeps,
            State::Restarting,
            State::SwappingPreset(crate::entity::PresetName::new("default")),
            State::Dying,
        ];
        for state in &in_flight {
            assert!(state.is_in_flight(), "{state:?} is an in-flight state");
            assert_eq!(
                super::state_glyph(state),
                super::THROB_REST,
                "{state:?} rests on the throbber's resting frame"
            );
        }

        let settled = [
            State::Alive,
            State::Degraded(DegradedReason::Check),
            State::Crashed(CrashReason::Exited(Some(7))),
            State::DepsFailed,
            State::Idle,
            State::Banished,
        ];
        for state in &settled {
            assert!(!state.is_in_flight(), "{state:?} is settled");
        }
    }

    /// The throbber's two frames alternate strictly by parity — the
    /// deterministic beat the animated surfaces walk.
    #[test]
    fn the_throbber_alternates_by_parity() {
        assert_eq!(super::throb_glyph(0), super::THROB_REST);
        assert_eq!(super::throb_glyph(1), super::THROB_BEAT);
        assert_eq!(super::throb_glyph(2), super::THROB_REST);
        assert_eq!(super::throb_glyph(3), super::THROB_BEAT);
        assert_eq!(super::throb_glyph(41), super::THROB_BEAT);
        assert_eq!(super::throb_glyph(42), super::THROB_REST);
    }

    /// The animated selection: the settled states ignore the beat
    /// entirely; the in-flight states walk the frames with it.
    #[test]
    fn the_animated_selection_throbs_only_the_in_flight() {
        assert_eq!(super::animated_glyph(&State::Alive, 1), super::ALIVE);
        assert_eq!(
            super::animated_glyph(&State::Crashed(CrashReason::Exited(Some(1))), 7),
            super::CRASHED,
            "the settled faces never move"
        );
        let rising = State::Rising;
        assert_eq!(super::animated_glyph(&rising, 0), super::THROB_REST);
        assert_eq!(super::animated_glyph(&rising, 1), super::THROB_BEAT);
        assert_eq!(super::animated_glyph(&rising, 2), super::THROB_REST);
    }

    /// The arcs are authored drawings — the goldens pin every
    /// codepoint in order, so a cosmetic table still deserves its
    /// exactness (the doubled glyphs at the turns are the holds).
    #[test]
    fn the_nerd_column_spins_the_six_authored_arcs() {
        let arcs = Glyphs::NERD.spinners;
        assert_eq!(arcs.len(), 6, "six templates on offer");
        let lengths = [9, 7, 24, 12, 12, 12];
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
                "\u{f2cb}", "\u{f2ca}", "\u{f2c9}", "\u{f2c8}", "\u{f2c7}", "\u{f2c7}", "\u{f2c7}",
                "\u{f2c8}", "\u{f2c9}", "\u{f2ca}", "\u{f2cb}", "\u{f2cb}",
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
