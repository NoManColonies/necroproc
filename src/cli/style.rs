//! The styled chrome: semantic roles → [`anstyle::Style`], one
//! table consulted by the status tree, the control verbs' per-name
//! lines, and the stderr error line. Roles, not surfaces — "alive
//! green" names a meaning, and the renderer asks for a role rather
//! than a color, so a re-theme is one table edit.
//!
//! Two tables ship. [`Styles::STYLED`] rides the binary: its output is
//! written through an `anstream::AutoStream`, which adapts to the
//! terminal's conventions for us (TTY detection, `NO_COLOR`, `CLICOLOR`,
//! `CLICOLOR_FORCE`, `TERM=dumb`) and strips the codes when the
//! destination would only show them as noise. [`Styles::PLAIN`] rides
//! the unit goldens: a plain [`Style`] renders — and resets — as zero
//! bytes, so the plain table's output is the plain theme's exact bytes, which is
//! also what every piped E2E greps.
//!
//! The boundary: the styled stream wraps ONLY chrome —
//! `tail`/`dump` PTY passthrough keeps writing raw bytes to
//! std stdout, because the CHILD's colors must survive `dump | cat`.
//! The daemon never styles (it speaks tracing, which colors its own
//! level badges). Explicit `--color <auto|always|never>` stays parked
//! on the backlog — the conventions above are exactly the behavior that flag
//! would override.

use std::fmt;

use anstyle::AnsiColor;
use anstyle::Color;
use anstyle::Style;

use crate::cli::glyphs::Glyphs;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;

/// The role table. Every colored byte the CLI writes resolves here
/// first:
/// - `name` — process names (tree nodes, reference targets): bold;
/// - `alive` — the `alive` state word and the healthy digest word: green;
/// - `degraded` — the `degraded` state word and the degraded digest
///   word: yellow (the warning class — running, but a human should
///   look; its own table row so a re-theme moves it separately from
///   `transit`'s yellow);
/// - `down` — the `crashed …` state word and the down digest word: red;
/// - `idle` — `idle`/`stopped` and the not-running digest word: dim;
/// - `transit` — `summoning`/`rising`/`stopping` and the in-transit
///   digest word: yellow;
/// - `fact` — the pid / up / attempt facts: dim;
/// - `preset` — preset names, chosen or would-be: italic;
/// - `tree` — the tree glyphs (`└─ ├─ │ ↩`) and the annotations
///   (`unknown process`, `unpinned`): dim;
/// - `error` — the stderr error line, glyph + message in one span:
///   red + bold;
/// - `header_count` — the header's process count: bold;
/// - `pin` — the pin marker (thumbtack, on tree roots and the
///   pin/unpin lines): blue;
/// - `warning` — the stderr warning line (the version mismatch's
///   face): yellow — the alarm class one step below `error` (red +
///   bold): running, but a human should look; the verb proceeds;
///
/// The STATE GLYPHS carry no roles of their own any more: glyph and
/// word agree (the crashed law) — a state's glyph span rides the same
/// role its word takes (`for_state`), so a colored mark always means
/// what its word says. The glyphs themselves are the static set
/// (`glyphs.rs`), themeless; styled circles also take bold.
///
/// Every glyph's styled span covers the blank that follows it: a Nerd
/// glyph can overflow its allocated cell (PUA width is 1 in the
/// OS tables; the font draws wider), and the overflow pixels inherit
/// the NEXT cell's attributes — a span that ends at the glyph leaves
/// that cell plain, and the glyph's right half renders undimmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Styles {
    /// Process names.
    pub name: Style,
    /// The alive state word / healthy digest word.
    pub alive: Style,
    /// The degraded state word / degraded digest word (yellow — the
    /// warning class), and the deps-failed word with it (the held
    /// closure is a warning, not a corpse).
    pub degraded: Style,
    /// The crashed state word / down digest word: red — the corpse's
    /// own alarm, glyph and word together.
    pub down: Style,
    /// The idle + stopped state words / not-running digest word.
    pub idle: Style,
    /// The summoning / rising / stopping state words / in-transit
    /// digest word.
    pub transit: Style,
    /// The pid / up / attempt facts.
    pub fact: Style,
    /// Preset names.
    pub preset: Style,
    /// The running preset's `· selected` marker (cyan — the live
    /// selection's own color, distinct from the dim `· default` fact).
    pub selected: Style,
    /// Tree glyphs and annotations.
    pub tree: Style,
    /// The stderr error prefix.
    pub error: Style,
    /// The header's process count.
    pub header_count: Style,
    /// The pin marker glyph.
    pub pin: Style,
    /// The stderr warning line (the version mismatch's face).
    pub warning: Style,
}

impl Styles {
    /// No codes at all: every role renders and resets as zero bytes, so
    /// a plain-table render is the glyph-less palette's output verbatim —
    /// the goldens'
    /// invariant, and what a stripped piped run equals.
    pub const PLAIN: Self = Self {
        name: Style::new(),
        alive: Style::new(),
        degraded: Style::new(),
        down: Style::new(),
        idle: Style::new(),
        transit: Style::new(),
        fact: Style::new(),
        preset: Style::new(),
        selected: Style::new(),
        tree: Style::new(),
        error: Style::new(),
        header_count: Style::new(),
        pin: Style::new(),
        warning: Style::new(),
    };

    /// The chrome theme (the role list). `From<AnsiColor>` is not
    /// const, so the colors construct [`Color::Ansi`] directly.
    pub const STYLED: Self = Self {
        name: Style::new().bold(),
        alive: Style::new().fg_color(Some(Color::Ansi(AnsiColor::Green))),
        degraded: Style::new().fg_color(Some(Color::Ansi(AnsiColor::Yellow))),
        down: Style::new().fg_color(Some(Color::Ansi(AnsiColor::Red))),
        idle: Style::new().dimmed(),
        transit: Style::new().fg_color(Some(Color::Ansi(AnsiColor::Yellow))),
        fact: Style::new().dimmed(),
        preset: Style::new().italic(),
        selected: Style::new().fg_color(Some(Color::Ansi(AnsiColor::Cyan))),
        tree: Style::new().dimmed(),
        error: Style::new()
            .bold()
            .fg_color(Some(Color::Ansi(AnsiColor::Red))),
        header_count: Style::new().bold(),
        pin: Style::new().fg_color(Some(Color::Ansi(AnsiColor::Blue))),
        warning: Style::new().fg_color(Some(Color::Ansi(AnsiColor::Yellow))),
    };

    /// A state's word and glyph share the class's base
    /// style: the same five classes the health digest tallies — green
    /// success, yellow warning (degraded AND deps-failed: the held
    /// closure is a warning, not a corpse), red failure (crashed's
    /// own alarm, glyph and word together).
    pub fn for_state(self, state: State) -> Style {
        match state {
            State::Alive => self.alive,
            State::Degraded(_) | State::DepsFailed => self.degraded,
            State::Crashed(_) => self.down,
            State::Idle | State::Done | State::Banished => self.idle,
            State::Summoning
            | State::Rising
            | State::Dying
            | State::RetryingDeps
            | State::Restarting
            | State::SwappingPreset(_) => self.transit,
        }
    }

    /// Add the name's bold to the class effects, keeping dim on quiet
    /// states. In the plain table the name has no effects.
    pub(super) fn for_glyph(self, state: State) -> Style {
        let base = self.for_state(state);
        base.effects(base.get_effects() | self.name.get_effects())
    }

    /// The styled error line for stderr: the error glyph (the static
    /// set's stopped eye — an error is a small death) — with its
    /// trailing spacing riding inside the span — and the message,
    /// in ONE span of the error role (red+bold): the color runs through
    /// the whole diagnostic, glyph to last word. One span also keeps
    /// the glyph's cell overflow inside the alarm's attributes.
    /// (Written through `anstream::eprintln!`, which strips the codes
    /// when stderr isn't a canvas.)
    pub fn error_line(self, message: impl fmt::Display) -> String {
        let mut out = String::new();
        styled(
            &mut out,
            self.error,
            &format!("{}{message}", crate::cli::glyphs::error_glyph()),
        );
        out
    }

    /// The warning line for stderr: the message in ONE span of the
    /// warning role (yellow) — the SOFT alarm's face (the version
    /// mismatch's): the verb proceeds, a human should look. Multi-line
    /// prose rides the same span, every line yellow, and the trailing
    /// newline closes it. No glyph — the alarm is a sentence, not a
    /// state. (Written through `anstream::eprint!` at the call site,
    /// which strips the codes when stderr isn't a canvas.)
    pub fn warn_line(self, message: impl fmt::Display) -> String {
        let mut out = String::new();
        styled(&mut out, self.warning, &format!("{message}\n"));
        out
    }

    /// `* api pinned [production]` — the pin verb's per-root line. The
    /// pin glyph blue (its span covering the trailing blank), the name
    /// bold, the whole bracketed preset italic — the bracket template,
    /// the old parenthetical retired with the stray tail's quotes.
    pub fn pinned_line(self, glyphs: &Glyphs, name: &ProcessName, preset: &PresetName) -> String {
        let mut out = String::new();
        styled(&mut out, self.pin, glyphs.pin);
        styled(&mut out, self.name, name.as_str());
        out.push_str(" pinned ");
        styled(&mut out, self.preset, &format!("[{preset}]"));
        out.push('\n');
        out
    }

    /// `* api unpinned` — the unpin verb's line: the pin glyph blue,
    /// the name bold.
    pub fn unpinned_line(self, glyphs: &Glyphs, name: &ProcessName) -> String {
        let mut out = String::new();
        styled(&mut out, self.pin, glyphs.pin);
        styled(&mut out, self.name, name.as_str());
        out.push_str(" unpinned\n");
        out
    }

    /// `○ doomed restarted (attempt 2)` — the restart verb's line. The
    /// rising row is the restart's glyph — a restart IS a fresh rising
    /// — in its word's class color (the transit: glyph and word agree),
    /// span covering the trailing blank; the attempt parenthetical IS
    /// a fact annotation (like `(pinned root)`), so it dims whole,
    /// parens included.
    pub fn restarted_line(self, name: &ProcessName, attempt: u32) -> String {
        let mut out = String::new();
        styled(
            &mut out,
            self.for_glyph(State::Rising),
            crate::cli::glyphs::state_glyph(&State::Rising),
        );
        styled(&mut out, self.name, name.as_str());
        out.push_str(" restarted");
        styled(&mut out, self.fact, &format!(" (attempt {attempt})"));
        out.push('\n');
        out
    }

    /// `○ doomed kicked (reviving)` — the batch rite's line: the
    /// rising row again (each kicked walk IS a fresh rising; the batch
    /// reply carries no attempt numbers — the walks speak those as
    /// they land), the fact parenthetical dim like the attempt's.
    pub fn kicked_line(self, name: &ProcessName) -> String {
        let mut out = String::new();
        styled(
            &mut out,
            self.for_glyph(State::Rising),
            crate::cli::glyphs::state_glyph(&State::Rising),
        );
        styled(&mut out, self.name, name.as_str());
        out.push_str(" kicked");
        styled(&mut out, self.fact, " (reviving)");
        out.push('\n');
        out
    }

    /// One dim sentence, no glyph prefix — the does-nothing family's
    /// note (no daemon answered; the verb raised nothing) and the
    /// apply receipt's diff-class annotations. The tree role carries
    /// annotations, and a note IS one.
    pub fn note_line(self, message: impl fmt::Display) -> String {
        let mut out = String::new();
        styled(&mut out, self.tree, &format!("{message}\n"));
        out
    }
}

/// Append one styled segment: the open codes, the text, the reset. A
/// plain style renders AND resets as zero bytes (anstyle elides both
/// for [`Style::new()`]), so the plain table's segments contribute their
/// text alone — the goldens stay byte-identical to the glyph-less output.
pub(crate) fn styled(out: &mut String, style: Style, text: &str) {
    use std::fmt::Write as _;
    // fmt::Write on a String never fails.
    let _ = write!(out, "{}{text}{}", style.render(), style.render_reset());
}

#[cfg(test)]
mod tests {
    use anstyle::Style;

    use super::Styles;
    use super::styled;

    use crate::cli::glyphs::Glyphs;
    use crate::entity::CrashReason;
    use crate::entity::DegradedReason;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;

    #[test]
    fn circles_add_bold_only_in_styled_output() {
        for (state, codes) in [
            (State::Alive, "\x1b[1m\x1b[32m"),
            (State::DepsFailed, "\x1b[1m\x1b[33m"),
            (State::Crashed(CrashReason::SpawnFailed), "\x1b[1m\x1b[31m"),
            (State::Idle, "\x1b[1m\x1b[2m"),
            (State::Banished, "\x1b[1m\x1b[2m"),
            (State::Rising, "\x1b[1m\x1b[33m"),
        ] {
            assert_eq!(
                Styles::STYLED.for_glyph(state.clone()).render().to_string(),
                codes
            );
            assert_eq!(Styles::PLAIN.for_glyph(state), Style::new());
        }
    }

    /// The styled table, role by role, in exact bytes: effects render
    /// before colors, each as its own sequence — so red+bold is two
    /// codes. These assertions pin the table against silent drift; the
    /// renderer's composition is pinned separately by status's styled
    /// goldens.
    #[test]
    fn the_styled_table_names_the_roles() {
        let styles = Styles::STYLED;
        let sgr = |style: Style| style.render().to_string();
        assert_eq!(sgr(styles.name), "\u{1b}[1m", "names bold");
        assert_eq!(sgr(styles.alive), "\u{1b}[32m", "alive green");
        assert_eq!(sgr(styles.down), "\u{1b}[31m", "down red");
        assert_eq!(sgr(styles.idle), "\u{1b}[2m", "idle/stopped dim");
        assert_eq!(sgr(styles.transit), "\u{1b}[33m", "in transit yellow");
        assert_eq!(sgr(styles.fact), "\u{1b}[2m", "facts dim");
        assert_eq!(sgr(styles.preset), "\u{1b}[3m", "presets italic");
        assert_eq!(
            sgr(styles.tree),
            "\u{1b}[2m",
            "tree glyphs + annotations dim"
        );
        // effects first, then the foreground color.
        assert_eq!(sgr(styles.error), "\u{1b}[1m\u{1b}[31m", "error red+bold");
        assert_eq!(sgr(styles.header_count), "\u{1b}[1m", "header count bold");
        assert_eq!(sgr(styles.pin), "\u{1b}[34m", "pin marker blue");
    }

    /// The plain table IS the no-op table: zero bytes per role, which is
    /// why the golden strings can stay glyph-less verbatim.
    #[test]
    fn the_plain_table_renders_nothing() {
        let styles = Styles::PLAIN;
        assert_eq!(styles.name, Style::new());
        assert_eq!(styles.alive, Style::new());
        assert_eq!(styles.degraded, Style::new());
        assert_eq!(styles.down, Style::new());
        assert_eq!(styles.idle, Style::new());
        assert_eq!(styles.transit, Style::new());
        assert_eq!(styles.fact, Style::new());
        assert_eq!(styles.preset, Style::new());
        assert_eq!(styles.tree, Style::new());
        assert_eq!(styles.error, Style::new());
        assert_eq!(styles.header_count, Style::new());
        assert_eq!(styles.pin, Style::new());
        // …and the segment wrapper proves it end to end, open and reset.
        let mut out = String::new();
        styled(&mut out, styles.alive, "alive");
        assert_eq!(out, "alive");
    }

    /// The error line is glyph + trailing blank + message in ONE role:
    /// plain bytes are today's exact diagnostic ("◉ " then the words),
    /// styled bytes wrap the whole line in red+bold — the color runs
    /// through the message, not just the glyph.
    #[test]
    fn the_error_line_carries_the_message_in_its_role() {
        assert_eq!(
            Styles::PLAIN.error_line("no such process: ghost"),
            "◉ no such process: ghost"
        );
        assert_eq!(
            Styles::STYLED.error_line("no such process: ghost"),
            "\u{1b}[1m\u{1b}[31m◉ no such process: ghost\u{1b}[0m"
        );
    }

    /// Every state resolves to its class's style — the same mapping the
    /// digest's word colors use, and now the glyph's too (the crashed
    /// law: glyph and word agree).
    #[test]
    fn every_state_takes_its_class_style() {
        let styles = Styles::STYLED;
        assert_eq!(styles.for_state(State::Alive), styles.alive);
        assert_eq!(
            styles.for_state(State::Degraded(DegradedReason::Check)),
            styles.degraded,
            "degraded speaks its own yellow warning row"
        );
        assert_eq!(
            styles.for_state(State::DepsFailed),
            styles.degraded,
            "the held closure is a warning, not a corpse"
        );
        assert_eq!(
            styles.for_state(State::Crashed(CrashReason::Exited(Some(7)))),
            styles.down,
            "the corpse speaks red — glyph and word together"
        );
        assert_eq!(styles.for_state(State::Idle), styles.idle);
        assert_eq!(styles.for_state(State::Banished), styles.idle);
        assert_eq!(styles.for_state(State::Summoning), styles.transit);
        assert_eq!(styles.for_state(State::Rising), styles.transit);
        assert_eq!(styles.for_state(State::Dying), styles.transit);
    }

    /// The control verbs' per-name lines carry the same roles the tree
    /// does: the pin glyph blue, the rising row transit yellow, names
    /// bold, the resolved preset italic, the attempt parenthetical dim
    /// as a fact annotation.
    #[test]
    fn the_control_verb_lines_carry_their_roles() {
        let glyphs = Glyphs::ASCII;
        let styles = Styles::STYLED;
        assert_eq!(
            styles.pinned_line(
                &glyphs,
                &ProcessName::new("api"),
                &PresetName::new("production")
            ),
            "\u{1b}[34m* \u{1b}[0m\u{1b}[1mapi\u{1b}[0m pinned \u{1b}[3m[production]\u{1b}[0m\n"
        );
        assert_eq!(
            styles.unpinned_line(&glyphs, &ProcessName::new("api")),
            "\u{1b}[34m* \u{1b}[0m\u{1b}[1mapi\u{1b}[0m unpinned\n"
        );
        assert_eq!(
            styles.restarted_line(&ProcessName::new("doomed"), 2),
            "\u{1b}[1m\u{1b}[33m○ \u{1b}[0m\u{1b}[1mdoomed\u{1b}[0m restarted\u{1b}[2m (attempt 2)\u{1b}[0m\n"
        );
        assert_eq!(
            styles.kicked_line(&ProcessName::new("doomed")),
            "\u{1b}[1m\u{1b}[33m○ \u{1b}[0m\u{1b}[1mdoomed\u{1b}[0m kicked\u{1b}[2m (reviving)\u{1b}[0m\n"
        );
    }

    /// The plain table reproduces the plain/glyph-less lines byte for
    /// byte —
    /// exactly what a stripped piped run (and the E2E greps) see.
    #[test]
    fn the_control_verb_lines_are_plain_when_plain() {
        let glyphs = Glyphs::ASCII;
        let styles = Styles::PLAIN;
        assert_eq!(
            styles.pinned_line(
                &glyphs,
                &ProcessName::new("api"),
                &PresetName::new("production")
            ),
            "* api pinned [production]\n"
        );
        assert_eq!(
            styles.unpinned_line(&glyphs, &ProcessName::new("api")),
            "* api unpinned\n"
        );
        assert_eq!(
            styles.restarted_line(&ProcessName::new("doomed"), 2),
            "○ doomed restarted (attempt 2)\n"
        );
        assert_eq!(
            styles.kicked_line(&ProcessName::new("doomed")),
            "○ doomed kicked (reviving)\n"
        );
    }

    /// The note line is the whole output: one sentence, no glyph, dim
    /// on a canvas and plain in a pipe — the does-nothing family's
    /// note and the apply receipt's annotations.
    #[test]
    fn the_note_line_is_a_bare_dim_sentence() {
        assert_eq!(
            Styles::PLAIN.note_line("no daemon is running — nothing to apply"),
            "no daemon is running — nothing to apply\n"
        );
        assert_eq!(
            Styles::STYLED.note_line("released: third"),
            "\u{1b}[2mreleased: third\n\u{1b}[0m"
        );
    }

    /// The warning line: one yellow span, whole prose in it, plain
    /// rendering zero bytes — the SOFT alarm's face.
    #[test]
    fn the_warn_line_is_one_yellow_span() {
        assert_eq!(
            Styles::PLAIN.warn_line("version mismatch — the daemon is stale"),
            "version mismatch — the daemon is stale\n"
        );
        assert_eq!(
            Styles::STYLED.warn_line("version mismatch — the daemon is stale"),
            "\u{1b}[33mversion mismatch — the daemon is stale\n\u{1b}[0m"
        );
    }
}
