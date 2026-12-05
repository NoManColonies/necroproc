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
//! `tail`/`dump`/`attach` PTY passthrough keeps writing raw bytes to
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
/// - `tree` — the tree glyphs (`└─ ├─ │ ↪`) and the annotations
///   (`(pinned root)`, `(already drawn)`, `(unknown process)`, a
///   stray's hypothetical tail): dim;
/// - `error` — the stderr error line, glyph + message in one span:
///   red + bold;
/// - `header_count` — the header's process count: bold;
/// - `pin` — the pin marker (thumbtack, on tree roots and the
///   pin/unpin lines): blue;
/// - `icon_alive` / `icon_down` / `icon_idle` / `icon_stopped` — the
///   state icons' OWN roles, deliberately detached from their state
///   words (amended twice on review): heart_pulse red (a heartbeat is
///   red, a green one looks wrong), skull dim (the red crash words
///   carry the alarm), the hidden file dim like its word (the
///   detachment is the GLYPH: configured, nothing to see yet — not a
///   night sky), sleep blue (laid to rest, can wake again — a calm
///   primary no class owns). The WORDS keep the message semantics —
///   green success, yellow warning, red failure — so a colored word
///   always means what it says; the icon is a pictogram, not a
///   signal. The transit glyphs stay with their words (yellow).
///
/// Every icon's styled span covers the blank cell that follows it: a
/// Nerd glyph can overflow its allocated cell (PUA width is 1 in the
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
    /// warning class).
    pub degraded: Style,
    /// The crashed state word / down digest word.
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
    /// Tree glyphs and annotations.
    pub tree: Style,
    /// The stderr error prefix.
    pub error: Style,
    /// The header's process count.
    pub header_count: Style,
    /// The pin marker glyph.
    pub pin: Style,
    /// The alive icon's own color (heart_pulse red), detached from the
    /// green health words.
    pub icon_alive: Style,
    /// The crashed icon's own color (skull dim), detached from the red
    /// crash words — the words carry the alarm.
    pub icon_down: Style,
    /// The idle icon's role: the hidden file, dim like its word — the
    /// detachment is the glyph choice, not the color.
    pub icon_idle: Style,
    /// The stopped icon's own color (sleep blue), detached from the
    /// dim stopped words.
    pub icon_stopped: Style,
    /// The degraded icon's own color (heart_crack yellow — the crack
    /// stays WITH its word, the warning is the point).
    pub icon_degraded: Style,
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
        tree: Style::new(),
        error: Style::new(),
        header_count: Style::new(),
        pin: Style::new(),
        icon_alive: Style::new(),
        icon_down: Style::new(),
        icon_idle: Style::new(),
        icon_stopped: Style::new(),
        icon_degraded: Style::new(),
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
        tree: Style::new().dimmed(),
        error: Style::new()
            .bold()
            .fg_color(Some(Color::Ansi(AnsiColor::Red))),
        header_count: Style::new().bold(),
        pin: Style::new().fg_color(Some(Color::Ansi(AnsiColor::Blue))),
        icon_alive: Style::new().fg_color(Some(Color::Ansi(AnsiColor::Red))),
        icon_down: Style::new().dimmed(),
        icon_idle: Style::new().dimmed(),
        icon_stopped: Style::new().fg_color(Some(Color::Ansi(AnsiColor::Blue))),
        icon_degraded: Style::new().fg_color(Some(Color::Ansi(AnsiColor::Yellow))),
    };

    /// A state's WORD takes its class's style — the same five classes
    /// the health digest tallies: green success, yellow warning
    /// (degraded's own row), red failure.
    pub fn for_state(self, state: State) -> Style {
        match state {
            State::Alive => self.alive,
            State::Degraded => self.degraded,
            State::Crashed(_) | State::DepsFailed => self.down,
            State::Idle | State::Banished => self.idle,
            State::Summoning
            | State::Rising
            | State::Dying
            | State::RetryingDeps
            | State::Restarting
            | State::SwappingPreset(_) => self.transit,
        }
    }

    /// A state's ICON takes its own pictogram role, deliberately
    /// independent of the word's class style: heart_pulse red, skull
    /// dim, the hidden file dim (its detachment is the glyph), sleep
    /// blue. The transit glyphs keep their words' yellow — as does
    /// the cracked heart (the warning IS the pictogram's point). The
    /// verb lines ride this too (restart's rising bolt), so a future
    /// re-theme moves icon and word separately in one table.
    pub fn for_icon(self, state: State) -> Style {
        match state {
            State::Alive => self.icon_alive,
            State::Degraded => self.icon_degraded,
            State::Crashed(_) | State::DepsFailed => self.icon_down,
            State::Idle => self.icon_idle,
            State::Banished => self.icon_stopped,
            State::Summoning
            | State::Rising
            | State::Dying
            | State::RetryingDeps
            | State::Restarting
            | State::SwappingPreset(_) => self.transit,
        }
    }

    /// The styled error line for stderr: the theme's error glyph — with
    /// its trailing spacing riding inside the span — and the message,
    /// in ONE span of the error role (red+bold): the color runs through
    /// the whole diagnostic, icon to last word (amended on review
    /// — a plain message after a red icon read as two severities). One
    /// span also keeps the glyph's cell overflow inside the alarm's
    /// attributes. (Written through `anstream::eprintln!`, which
    /// strips the codes when stderr isn't a canvas.)
    pub fn error_line(self, glyphs: &Glyphs, message: impl fmt::Display) -> String {
        let mut out = String::new();
        styled(
            &mut out,
            self.error,
            &format!("{}{message}", glyphs.error()),
        );
        out
    }

    /// `* api pinned (production)` — the pin verb's per-root line. The
    /// pin glyph blue (its span covering the trailing blank), the name
    /// bold, the resolved preset italic; the parenthetical wraps a
    /// NAME, so like the stray tail's quotes the structure stays plain
    /// and the name keeps its own role.
    pub fn pinned_line(self, glyphs: &Glyphs, name: &ProcessName, preset: &PresetName) -> String {
        let mut out = String::new();
        styled(&mut out, self.pin, glyphs.pin);
        styled(&mut out, self.name, name.as_str());
        out.push_str(" pinned (");
        styled(&mut out, self.preset, preset.as_str());
        out.push_str(")\n");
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

    /// `^ doomed restarted (attempt 2)` — the restart verb's line. The
    /// rising bolt takes its icon role (`for_icon`: transit yellow
    /// today), span covering the trailing blank; the attempt
    /// parenthetical IS a fact annotation (like `(pinned root)`), so it
    /// dims whole, parens included.
    pub fn restarted_line(self, glyphs: &Glyphs, name: &ProcessName, attempt: u32) -> String {
        let mut out = String::new();
        styled(&mut out, self.for_icon(State::Rising), glyphs.rising);
        styled(&mut out, self.name, name.as_str());
        out.push_str(" restarted");
        styled(&mut out, self.fact, &format!(" (attempt {attempt})"));
        out.push('\n');
        out
    }

    /// `^ doomed kicked (reviving)` — the batch rite's line: the
    /// rising bolt again (each kicked walk IS a fresh rising; the batch
    /// reply carries no attempt numbers — the walks speak those as
    /// they land), the fact parenthetical dim like the attempt's.
    pub fn kicked_line(self, glyphs: &Glyphs, name: &ProcessName) -> String {
        let mut out = String::new();
        styled(&mut out, self.for_icon(State::Rising), glyphs.rising);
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
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;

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
        // The detached pictogram roles (amended twice on review).
        assert_eq!(sgr(styles.icon_alive), "\u{1b}[31m", "heart red");
        assert_eq!(sgr(styles.icon_down), "\u{1b}[2m", "skull dim");
        assert_eq!(sgr(styles.icon_idle), "\u{1b}[2m", "hidden file dim");
        assert_eq!(sgr(styles.icon_stopped), "\u{1b}[34m", "sleep blue");
    }

    /// The plain table IS the no-op table: zero bytes per role, which is
    /// why the golden strings can stay glyph-less verbatim.
    #[test]
    fn the_plain_table_renders_nothing() {
        let styles = Styles::PLAIN;
        assert_eq!(styles.name, Style::new());
        assert_eq!(styles.alive, Style::new());
        assert_eq!(styles.down, Style::new());
        assert_eq!(styles.idle, Style::new());
        assert_eq!(styles.transit, Style::new());
        assert_eq!(styles.fact, Style::new());
        assert_eq!(styles.preset, Style::new());
        assert_eq!(styles.tree, Style::new());
        assert_eq!(styles.error, Style::new());
        assert_eq!(styles.header_count, Style::new());
        assert_eq!(styles.pin, Style::new());
        assert_eq!(styles.icon_alive, Style::new());
        assert_eq!(styles.icon_down, Style::new());
        assert_eq!(styles.icon_idle, Style::new());
        assert_eq!(styles.icon_stopped, Style::new());
        // …and the segment wrapper proves it end to end, open and reset.
        let mut out = String::new();
        styled(&mut out, styles.alive, "alive");
        assert_eq!(out, "alive");
    }

    /// The error line is glyph + trailing blank + message in ONE role:
    /// plain bytes are today's exact diagnostic ("x " then the words),
    /// styled bytes wrap the whole line in red+bold — the color runs
    /// through the message, not just the icon.
    #[test]
    fn the_error_line_carries_the_message_in_its_role() {
        assert_eq!(
            Styles::PLAIN.error_line(&Glyphs::ASCII, "no such process: ghost"),
            "x no such process: ghost"
        );
        assert_eq!(
            Styles::STYLED.error_line(&Glyphs::ASCII, "no such process: ghost"),
            "\u{1b}[1m\u{1b}[31mx no such process: ghost\u{1b}[0m"
        );
    }

    /// Every state resolves to its class's style — the same mapping the
    /// digest's word colors use.
    #[test]
    fn every_state_takes_its_class_style() {
        let styles = Styles::STYLED;
        assert_eq!(styles.for_state(State::Alive), styles.alive);
        assert_eq!(
            styles.for_state(State::Degraded),
            styles.degraded,
            "degraded speaks its own yellow warning row"
        );
        assert_eq!(
            styles.for_state(State::Crashed(CrashReason::Exited(Some(7)))),
            styles.down
        );
        assert_eq!(styles.for_state(State::Idle), styles.idle);
        assert_eq!(styles.for_state(State::Banished), styles.idle);
        assert_eq!(styles.for_state(State::Summoning), styles.transit);
        assert_eq!(styles.for_state(State::Rising), styles.transit);
        assert_eq!(styles.for_state(State::Dying), styles.transit);
    }

    /// The detachment is the point (amended twice on review): the named
    /// icons' styles differ from their words' class styles, while the
    /// ones that keep their word still agree — and the specific
    /// pictogram picks hold.
    #[test]
    fn the_icons_detach_from_their_state_words() {
        let styles = Styles::STYLED;
        assert_ne!(
            styles.for_icon(State::Alive),
            styles.for_state(State::Alive),
            "heart red ≠ health green"
        );
        assert_ne!(
            styles.for_icon(State::Crashed(CrashReason::Exited(Some(7)))),
            styles.for_state(State::Crashed(CrashReason::Exited(Some(7)))),
            "skull dim ≠ crash red"
        );
        assert_ne!(
            styles.for_icon(State::Banished),
            styles.for_state(State::Banished),
            "sleep blue ≠ stopped dim"
        );
        // The hidden file keeps its word's dim — its detachment is the
        // GLYPH (a configured-but-empty slot, not a night sky).
        assert_eq!(
            styles.for_icon(State::Idle),
            styles.for_state(State::Idle),
            "the idle file keeps its word's dim"
        );
        // …and the transit glyphs keep their word's yellow.
        assert_eq!(
            styles.for_icon(State::Rising),
            styles.for_state(State::Rising)
        );
        assert_eq!(styles.for_icon(State::Alive), styles.icon_alive);
        assert_eq!(
            styles.for_icon(State::Degraded),
            styles.icon_degraded,
            "the cracked heart rides its own row"
        );
        assert_eq!(
            styles.for_icon(State::Crashed(CrashReason::LostDependency)),
            styles.icon_down
        );
        assert_eq!(styles.for_icon(State::Idle), styles.icon_idle);
        assert_eq!(styles.for_icon(State::Banished), styles.icon_stopped);
    }

    /// The control verbs' per-name lines carry the same roles the tree
    /// does: the pin glyph blue, the rising bolt transit yellow, names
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
            "\u{1b}[34m* \u{1b}[0m\u{1b}[1mapi\u{1b}[0m pinned (\u{1b}[3mproduction\u{1b}[0m)\n"
        );
        assert_eq!(
            styles.unpinned_line(&glyphs, &ProcessName::new("api")),
            "\u{1b}[34m* \u{1b}[0m\u{1b}[1mapi\u{1b}[0m unpinned\n"
        );
        assert_eq!(
            styles.restarted_line(&glyphs, &ProcessName::new("doomed"), 2),
            "\u{1b}[33m^ \u{1b}[0m\u{1b}[1mdoomed\u{1b}[0m restarted\u{1b}[2m (attempt 2)\u{1b}[0m\n"
        );
        assert_eq!(
            styles.kicked_line(&glyphs, &ProcessName::new("doomed")),
            "\u{1b}[33m^ \u{1b}[0m\u{1b}[1mdoomed\u{1b}[0m kicked\u{1b}[2m (reviving)\u{1b}[0m\n"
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
            "* api pinned (production)\n"
        );
        assert_eq!(
            styles.unpinned_line(&glyphs, &ProcessName::new("api")),
            "* api unpinned\n"
        );
        assert_eq!(
            styles.restarted_line(&glyphs, &ProcessName::new("doomed"), 2),
            "^ doomed restarted (attempt 2)\n"
        );
        assert_eq!(
            styles.kicked_line(&glyphs, &ProcessName::new("doomed")),
            "^ doomed kicked (reviving)\n"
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
}
