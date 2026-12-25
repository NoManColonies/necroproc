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
//! speaks ([`state_glyph`]). Styled circles are bold, including both
//! frames of the throbber. The set: alive `●`, degraded `●`,
//! crashed `◉`, deps-failed `◉`, banished `○`, idle `◌` — and the six
//! in-flight (`*-ing`) states speak the throbber's resting frame `○`
//! ([`throb_glyph`] alternates the two frames where a surface
//! animates). The error prefix follows crashed to `◉`
//! ([`error_glyph`] — an error is a small death, unchanged law).
//!
//! The table also carries the throbbers' spinner set — one roll, per
//! walk, picks the face. The ASCII column keeps the single plain
//! cycle (the classic four-stroke spinner, owned by [`crate::cli::throb`]
//! and referenced here); the Nerd column holds three themed templates —
//! a circle, a battery, an outlined clock — each an authored
//! fill-and-drain arc (the doubled glyphs at the turns are the
//! animation's holds, part of the drawing). Under the flag the walk's
//! bars and the TUI dialog's title roll among the three; the plain
//! cycle stays the default's whole story.
//!
//! The colors are the UNIFICATION law, one vocabulary for every face
//! in either column: pending CYAN (the semantic constant
//! [`PENDING`]), success GREEN ([`SUCCESS`]), failure RED
//! ([`FAILURE`]). The plain cycle wears them too — colorlessness is
//! no face's story; the conventions stack still rules whether the
//! codes emit. Each face carries its own TERMINAL pair besides the
//! arc: the glyphs a concluded walk swaps in place and never leaves —
//! a throbber that landed keeps speaking, its verdict colored green
//! or red whatever the column (the plain column's pair is the
//! checkmark `✔` and its Aegean twin `𐄂`). The one exception is the
//! summary line's background throbber: it disappears with the
//! operations registry and never wears a verdict.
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
use std::sync::OnceLock;

use anstyle::AnsiColor;
use anstyle::Color;

use crate::cli::throb;
use crate::config::GlyphTheme;
use crate::entity::State;

/// One spinner template: the glyph arc it spins while the walk runs
/// and the terminal pair it wears when the walk lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spinner {
    /// The arc, in tick order — each glyph single-width.
    pub glyphs: &'static [&'static str],
    /// The pending color — every face spins in CYAN (the
    /// unification law): the uniform face's shape, one entry the
    /// modulo repeats over every tick.
    pub colors: &'static [Color],
    /// The success terminal — the glyph a landed walk swaps in place,
    /// colored [`SUCCESS`], never leaving.
    pub success: &'static str,
    /// The failure terminal — the glyph a failed walk (or one whose
    /// story ended without a verdict) swaps in place, colored
    /// [`FAILURE`], never leaving.
    pub failure: &'static str,
}

/// The throbber's semantic three — the unification law's whole
/// palette. Pending CYAN for every face in either column, the
/// terminal pair green and red; the conventions stack still rules
/// whether the codes emit.
pub const PENDING: Color = Color::Ansi(AnsiColor::Cyan);
pub const SUCCESS: Color = Color::Ansi(AnsiColor::Green);
pub const FAILURE: Color = Color::Ansi(AnsiColor::Red);

impl Spinner {
    /// The color for a tick — the face's CYAN, whatever the tick (the
    /// modulo walks the one-entry set the way
    /// [`crate::cli::throb`]'s glyph walks its arcs).
    pub fn color(&self, tick: usize) -> Option<Color> {
        if self.colors.is_empty() {
            None
        } else {
            Some(self.colors[tick % self.colors.len()])
        }
    }

    /// The terminal face for a walk's verdict — the glyph and its
    /// semantic color, swapped in place at the conclusion and never
    /// leaving (the background throbber is the one surface that never
    /// asks).
    pub fn terminal(&self, outcome: throb::Outcome) -> (&'static str, Color) {
        match outcome {
            throb::Outcome::Succeeded => (self.success, SUCCESS),
            throb::Outcome::Failed => (self.failure, FAILURE),
        }
    }
}

/// The lifecycle glyphs — STATIC, THEMELESS: one face every surface
/// and theme speaks, so a column choice never moves a state's mark.
/// Renderers add bold while retaining the class color and any dim.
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

/// A tree reference suffix, including its leading space in every theme.
pub const REFERENCE: &str = " ↩";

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
        State::Done | State::Banished => BANISHED,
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
    pub lock: &'static str,
    pub unlock: &'static str,
    /// The pin marker — the status tree's pinned roots and the per-name
    /// prefix of `pin`/`unpin` (the word carries the direction).
    pub pin: &'static str,
    /// The mode icon's sun — the light mode's corner face (the theme
    /// page's and `0`'s flip). The text glyph U+2600 the default; the
    /// Nerd codepoint the opt-in.
    pub sun: &'static str,
    /// The mode icon's moon — the dark mode's corner face. The text
    /// glyph U+263E the default; the Nerd codepoint the opt-in.
    pub moon: &'static str,
    /// The mode icon's system face — the corner's mark while the
    /// session's mode FOLLOWS the operating system's appearance (the
    /// setting page's radio and a `system` source leaf speak it). The
    /// mathematical bold A U+1D400 the text default; the Nerd
    /// codepoint the opt-in.
    pub system: &'static str,
    /// The throbber faces — the spinner templates this column offers
    /// the roll (see [`Spinner`]). The ASCII column offers the single
    /// plain cycle with the plain terminal pair; the Nerd column
    /// offers the three themed arcs in theirs.
    pub spinners: &'static [&'static Spinner],
}

impl Glyphs {
    /// Nerd Font glyphs — the `--nerd-font` opt-in (FA + MD sets,
    /// v3.5.1 codepoints). The pin keeps TWO trailing blanks: it
    /// renders wide on a real Nerd Font, the first absorbing the cell
    /// overflow, the second the breathing room.
    pub const NERD: Glyphs = Glyphs {
        lock: "\u{f023}",
        unlock: "\u{f2fc}",
        pin: "\u{f08d} ",    // fa-thumbtack
        sun: "\u{f204}",     // the sun, the light mode's face
        moon: "\u{f205}",    // the moon, the dark mode's face
        system: "\u{f050e}", // the display, the following mode's face
        spinners: &[&CIRCLE, &BATTERY, &CLOCK_OUTLINE],
    };

    /// ASCII glyphs — the default: stable width in any terminal. One
    /// trailing blank, the icon separator.
    pub const ASCII: Glyphs = Glyphs {
        lock: "\u{2298}",
        unlock: "\u{25cb}",
        pin: "* ",
        sun: "\u{2600}",     // ☀ — the sun, the light mode's face
        moon: "\u{263E}",    // ☾ — the moon, the dark mode's face
        system: "\u{1D400}", // 𝐀 — the following mode's face
        spinners: &[&Spinner {
            glyphs: throb::CYCLE,
            colors: &[PENDING],
            success: "\u{2714}",  // ✔ — the plain checkmark
            failure: "\u{10102}", // 𐄂 — the Aegean check mark, the plain cross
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
    colors: &[PENDING],
    success: "\u{f058}", // check-circle
    failure: "\u{f057}", // times-circle
};

/// The battery charges and discharges — the cell fills to full, holds
/// empty a beat, and pours back out. The arc's glyphs are its fill
/// ladder: the outline battery the low end, the plain battery the
/// full, the ten-percent steps between — the charge reads in the
/// cell's climb alone (the fill colors retired; every face spins
/// CYAN, the unification law).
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
    colors: &[PENDING],
    success: "\u{f17e2}", // battery-check
    failure: "\u{f17e8}", // battery-xmark
};

/// The clock's hand again, outlined — the sweep, a lighter stroke.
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
    colors: &[PENDING],
    success: "\u{f0fa9}", // clock-check (outlined)
    failure: "\u{f1866}", // clock-xmark (outlined)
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

/// The column's own name — the setting page's draft birth (the live
/// resolved winner spoken back into the draft's vocabulary). The
/// match rides the sun's own word (the column statics are the
/// compiler's promotions — one address per site, no pointer ever
/// holds): the two faces' suns differ, the word the identity.
pub fn named_theme(glyphs: &'static Glyphs) -> GlyphTheme {
    if glyphs.sun == Glyphs::NERD.sun {
        GlyphTheme::NerdFont
    } else {
        GlyphTheme::Ascii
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
pub fn resolve_theme(
    flag: bool,
    explicit_config: Option<&Path>,
    explicit_setting: Option<&Path>,
) -> &'static Glyphs {
    // The flag's word is remembered for the live ear: the chain it
    // outranks the file in is the same chain at every re-resolve, and
    // the flag's argv is gone by then. One set wins (the resolution
    // happens once per invocation).
    let _ = FLAG.set(flag);
    let env =
        std::env::var_os("NECROPROC_GLYPHS").map(|value| value.to_string_lossy().into_owned());
    let config = read_config_theme(explicit_config, explicit_setting);
    pick(flag, env.as_deref(), config)
}

/// The boot's flag layer, remembered — the live ear's re-resolve runs
/// the same chain and the flag outranks the file there too. Unset
/// (the bare unit-test world's resolution never ran) reads `false`:
/// no flag spoke, the file's layer wins.
static FLAG: OnceLock<bool> = OnceLock::new();

/// The live re-resolve — the setting file's ear: the chain re-run
/// with the file's NEW layer beneath the remembered flag and the env's
/// current word (the env is re-read, not remembered — a process env
/// does not change under a running window, and one law beats two).
/// An absent or unknown file value skips the layer, exactly as at
/// boot.
pub fn reresolve(config: Option<GlyphTheme>) -> &'static Glyphs {
    let env =
        std::env::var_os("NECROPROC_GLYPHS").map(|value| value.to_string_lossy().into_owned());
    pick(*FLAG.get_or_init(|| false), env.as_deref(), config)
}

/// The config layer of [`resolve_theme`]: the setting file detected
/// owns the knob (the detection law), the yaml's `[ui]` the legacy
/// read beneath — one layered read, any failure a layer absent.
fn read_config_theme(
    explicit_config: Option<&Path>,
    explicit_setting: Option<&Path>,
) -> Option<GlyphTheme> {
    let setting = crate::config::setting::resolve(explicit_setting, explicit_config);
    crate::config::client::read_client_glyphs(&setting, explicit_config)
}

#[cfg(test)]
mod tests {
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

    /// THE LIVE RE-RESOLVE: the chain re-run hot — the file's layer
    /// speaks beneath the remembered flag and the env (the bare
    /// unit-test world: no flag spoke at boot, no env subscribed), an
    /// unknown value skipping the layer whole.
    #[test]
    fn the_live_reresolve_runs_the_chain_hot() {
        assert_eq!(
            super::reresolve(Some(GlyphTheme::NerdFont)),
            &Glyphs::NERD,
            "the file's layer"
        );
        assert_eq!(
            super::reresolve(None),
            &Glyphs::ASCII,
            "the absent layer falls to the default"
        );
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
        assert_eq!(super::REFERENCE, " \u{21a9}");
        assert_eq!(
            unicode_width::UnicodeWidthStr::width(super::REFERENCE.trim()),
            1
        );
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
    /// exactness (the doubled glyphs at the turns are the holds) —
    /// and each face's TERMINAL pair is pinned beside its arc: the
    /// glyphs a concluded walk swaps in place, one pair per face.
    #[test]
    fn the_nerd_column_spins_the_three_authored_arcs() {
        let arcs = Glyphs::NERD.spinners;
        assert_eq!(arcs.len(), 3, "three templates on offer");
        let lengths = [9, 24, 12];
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
            arcs[0].success, "\u{f058}",
            "the circle's success terminal, verbatim"
        );
        assert_eq!(
            arcs[0].failure, "\u{f057}",
            "the circle's failure terminal, verbatim"
        );
        assert_eq!(
            arcs[1].glyphs,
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
            arcs[1].success, "\u{f17e2}",
            "the battery's success terminal, verbatim"
        );
        assert_eq!(
            arcs[1].failure, "\u{f17e8}",
            "the battery's failure terminal, verbatim"
        );
        assert_eq!(
            arcs[2].glyphs,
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
            arcs[2].success, "\u{f0fa9}",
            "the outlined clock's success terminal, verbatim"
        );
        assert_eq!(
            arcs[2].failure, "\u{f1866}",
            "the outlined clock's failure terminal, verbatim"
        );
    }

    /// The default's whole story is the one plain cycle in the same
    /// vocabulary as every themed face: CYAN pending, and the plain
    /// terminal pair (the checkmark, its Aegean twin) — colorlessness
    /// is no face's story.
    #[test]
    fn the_ascii_column_spins_the_plain_cycle() {
        let face = &Glyphs::ASCII.spinners[0];
        assert_eq!(face.glyphs, crate::cli::throb::CYCLE);
        assert_eq!(
            face.colors,
            &[Color::Ansi(AnsiColor::Cyan)],
            "the plain face spins CYAN like every face"
        );
        assert_eq!(
            face.color(0),
            Some(Color::Ansi(AnsiColor::Cyan)),
            "pending is cyan at any tick"
        );
        assert_eq!(face.color(7), Some(Color::Ansi(AnsiColor::Cyan)));
        assert_eq!(face.success, "\u{2714}", "the plain success terminal");
        assert_eq!(face.failure, "\u{10102}", "the plain failure terminal");
    }

    /// THE UNIFICATION LAW: one color vocabulary for every face in
    /// either column — pending CYAN (success GREEN, failure RED ride
    /// the terminal pair, pinned below) — and the `terminal` chooser
    /// pairs each face's glyph with the semantic color, success and
    /// failure alike.
    #[test]
    fn every_face_spins_in_the_one_vocabulary() {
        let cyan = Color::Ansi(AnsiColor::Cyan);
        for face in Glyphs::NERD
            .spinners
            .iter()
            .chain(Glyphs::ASCII.spinners.iter())
        {
            assert_eq!(face.colors, &[cyan], "the face spins CYAN");
            assert_eq!(face.color(0), Some(cyan), "tick 0");
            assert_eq!(
                face.color(face.glyphs.len() + 3),
                Some(cyan),
                "the wrap lands on the same cyan"
            );
            let (success_glyph, success_color) =
                face.terminal(crate::cli::throb::Outcome::Succeeded);
            assert_eq!(success_glyph, face.success, "the verdict picks the glyph");
            assert_eq!(success_color, super::SUCCESS, "success is GREEN");
            let (failure_glyph, failure_color) = face.terminal(crate::cli::throb::Outcome::Failed);
            assert_eq!(failure_glyph, face.failure, "the verdict picks the glyph");
            assert_eq!(failure_color, super::FAILURE, "failure is RED");
        }
    }

    /// The palette law reaches the spinners: every glyph in every
    /// face of either column — arcs AND terminal pairs — is
    /// single-width.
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
            for terminal in [face.success, face.failure] {
                assert_eq!(
                    unicode_width::UnicodeWidthStr::width(terminal),
                    1,
                    "the terminal pair honors the palette law: {terminal:?}"
                );
            }
        }
    }
}
