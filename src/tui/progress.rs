//! The verb progress dialog: the streamed control verbs' story as a
//! centered modal. It rises when the walk names its targets
//! (`validated` — the seed the control future carries out on the
//! detach beat), shows the operation's cast as rows — name · preset ·
//! state · pid, the selection dialog's prefix icon colored by the
//! strip's own state palette — and nests the rows as a tree of the
//! snapshot's dep edges rooted at the validated set. The rows' shape
//! is the cast's (decided per frame, `shape_for`): `pin` and the
//! preset swap ride the closure walk — their tree unconditional, the
//! rows free to vanish as the old preset drops them; every other
//! dialog reads dep edges among its own validated names — a
//! `deps-failed` hold's restart nests the deps its cascade flips and
//! the batch nests its holds' failed deps, while a crashed rite's
//! single name and a batch of unrelated corpses stay flat. The live
//! state/pid read the same synced
//! summaries the strip and the dropdown read — one fact, every
//! surface, zero drift — so the rows track the hub frame by frame,
//! live ALL the way: the conclusion changes nothing about the rows
//! (no frame is ever captured, so there is no race to lose — a
//! summary that lands a beat late simply repaints on the next draw).
//!
//! A throbber rides the dialog's border title while the walk runs —
//! the spinner's realization: one face rolled from the glyph palette's
//! spinner set at the dialog's rise (the themed columns offer the
//! themed arcs; ASCII keeps the plain cycle), [`throb`]'s tick → glyph
//! pure function walking it — and stills at the conclusion: the pump
//! fires its watch, the glyph and the pulse leave, and the glass stays
//! live. Esc closes at
//! any time and aborts nothing (the bottom border hints it, `esc
//! close`) — the pump owns the walk to its
//! terminal regardless, and dropping the dialog (its conclusion
//! receiver with it) is the whole gesture.
//!
//! The pulse is a stored-deadline trigger, not a constant tick: the
//! window loop arms [`THROB_STEP`] only while a live dialog is up,
//! and `advance` answers whether the walk still runs — the loop
//! disarms the moment the conclusion lands or a close retires the
//! glass. A quiet world still draws nothing.

use std::collections::HashSet;
use std::time::Duration;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Block;
use ratatui::widgets::Borders;
use ratatui::widgets::Clear;
use ratatui::widgets::Paragraph;
use tokio::sync::watch;
use unicode_width::UnicodeWidthStr;

use super::monitor::state_style;
use crate::cli::glyphs::Glyphs;
use crate::cli::glyphs::Spinner;
use crate::cli::status;
use crate::cli::throb;
use crate::entity::ProcessName;
use crate::wire::ProcessSummary;

/// The throbber's cadence — one pulse per [`crate::cli::throb::STEP`]
/// while the walk runs (the stored-deadline discipline arms at the
/// rise, re-arms at every pulse, and the conclusion disarms). One
/// cadence for every throbber in the crate — the tree rows' pulse
/// rides the same constant.
pub(super) const THROB_STEP: Duration = crate::cli::throb::STEP;

/// The close hint riding the bottom border's right corner — the
/// dialog's one key, spoken where the hand rests. Constant: Esc
/// closes and aborts nothing, live walk or concluded one.
const ESC_HINT: &str = " esc close ";

/// The rows' nesting shape, decided per frame from the cast — see
/// [`shape_for`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    Tree,
    Flat,
}

/// The cast decides the shape. `pin` (the preset swap riding it) is
/// unconditional: its walk IS a dependency closure — the tree is its
/// story. Every other dialog reads its own cast: dep edges among the
/// validated names render the hierarchy (a hold's restart nests the
/// deps its cascade flips, the batch nests its holds' failed deps),
/// while a cast that is only roots — the restarted rite's single
/// name, a batch of unrelated corpses — stays flat (the rite touches
/// no deps; nesting a bystander would cast it in a walk it has no
/// part in). The verb strings are the control futures' own names.
/// Pure, so the law stays unit-tested.
fn shape_for(verb: &str, summaries: &[ProcessSummary], roots: &[ProcessName]) -> Shape {
    if verb == "pin" {
        return Shape::Tree;
    }
    let cast: HashSet<&ProcessName> = roots.iter().collect();
    let nested = roots.iter().any(|root| {
        summaries
            .iter()
            .find(|summary| &summary.name == root)
            .is_some_and(|summary| summary.depends_on.iter().any(|dep| cast.contains(dep)))
    });
    if nested { Shape::Tree } else { Shape::Flat }
}

/// The streamed walk's dialog seed, carried out of the control future
/// on the detach beat: the verb (the title's word), the
/// operation's directly-affected set (`validated` — the tree's
/// roots), and the conclusion watch — the pump fires it at the walk's
/// terminal (or a broken stream), and the dialog's throbber stills on
/// it. The rows never read it: they stay live throughout.
pub(crate) struct ProgressSeed {
    pub(crate) verb: String,
    pub(crate) roots: Vec<ProcessName>,
    pub(crate) concluded: watch::Receiver<bool>,
}

/// The progress dialog's state: the seed's facts, the last-built
/// rows, and the throbber's tick. Nothing else — the rows are a pure
/// function of the synced summaries, live from the rise to the close;
/// the conclusion watch answers one question only (does the walk
/// still run?) and nothing is ever captured from it.
pub(super) struct Dialog {
    verb: String,
    roots: Vec<ProcessName>,
    concluded: watch::Receiver<bool>,
    rows: Vec<Line<'static>>,
    /// The dialog's face — rolled once at the rise from the resolved
    /// palette's spinner set (a themed column rolls among its arcs,
    /// each in its own color; ASCII's single template makes the roll
    /// the identity, uncolored).
    face: &'static Spinner,
    tick: usize,
}

impl Dialog {
    /// The dialog from the detach beat's seed: live, empty until the
    /// first render builds the rows from the synced summaries. The
    /// face rolls here — one per dialog-open. The shape is nobody's
    /// at construction time — the cast decides it per frame, from the
    /// same summaries the rows read.
    pub(super) fn new(seed: ProgressSeed, glyphs: &'static Glyphs) -> Self {
        Self {
            verb: seed.verb,
            roots: seed.roots,
            concluded: seed.concluded,
            rows: Vec::new(),
            face: throb::roll(glyphs.spinners),
            tick: 0,
        }
    }

    /// Whether the walk is over. The watch is read by VALUE — it is
    /// monotonic (`false → true`, exactly once, at the walk's
    /// terminal), and the value survives the pump's sender retiring,
    /// where tokio's `has_changed` would answer `Err(dropped)` over
    /// the unseen `true` (`has_changed` serves here only as the
    /// closed-sentinel — a pump that died without its terminal stills
    /// the glass; it is never the truth). No latch, no capture: a
    /// send that lands mid-draw costs this render one beat of
    /// throbber and nothing else — the next draw repaints, live.
    fn concluded_yet(&self) -> bool {
        *self.concluded.borrow() || self.concluded.has_changed().is_err()
    }

    /// One throbber pulse. `true` while the dialog is live (the walk
    /// still runs) — the loop re-arms on it; `false` once the walk
    /// concluded (the loop disarms).
    pub(super) fn advance(&mut self) -> bool {
        if self.concluded_yet() {
            return false;
        }
        self.tick += 1;
        true
    }

    /// Paint the glass. The rows rebuild from the synced summaries
    /// every frame — the live law, before and after the conclusion
    /// (the same truth the strip and the dropdown read; the dialog
    /// keeps tracking the hub until Esc retires it, and a summary
    /// that lands a beat late repaints on the next draw — nothing is
    /// ever captured). The glass is content-fit and centered — the
    /// choosers' arithmetic, minus the highlight gutter (the dialog
    /// has no cursor).
    pub(super) fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        summaries: &[ProcessSummary],
        glyphs: &Glyphs,
    ) {
        self.rows = rows(
            summaries,
            &self.roots,
            shape_for(&self.verb, summaries, &self.roots),
            // The dialog speaks the resting frame — the beat counter
            // 0 — for now; adopting its own live tick later is a
            // one-field change.
            &Face { glyphs, throb: 0 },
        );
        let title = self.title();
        let rows_width = self.rows.iter().map(|row| row.width()).max().unwrap_or(0) as u16;
        let width = rows_width
            .saturating_add(2) // borders — no highlight gutter, no cursor
            .max(title.width() as u16 + 2)
            .max(ESC_HINT.width() as u16 + 2)
            .min(area.width);
        let height = (self.rows.len() as u16 + 2).min(area.height);
        let glass = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        };
        frame.render_widget(Clear, glass);
        let pane = Paragraph::new(self.rows.to_vec()).block(
            Block::default()
                .borders(Borders::ALL)
                .title(title)
                // The close hint: the bottom border's right corner,
                // dim like the rows' facts — the glass's one constant
                // affordance.
                .title_bottom(
                    Line::from(ESC_HINT)
                        .style(Style::new().add_modifier(Modifier::DIM))
                        .right_aligned(),
                ),
        );
        frame.render_widget(pane, glass);
    }

    /// The border title: the verb and the operation's targets, the
    /// throbber glyph riding first — in the rolled face's color for
    /// the tick (a themed face colors its glyph; the plain cycle
    /// rides bare) — while the walk runs, stilled at the conclusion.
    fn title(&self) -> Line<'static> {
        let names = self
            .roots
            .iter()
            .map(|name| name.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        if self.concluded_yet() {
            Line::from(format!(" {} · {} ", self.verb, names))
        } else {
            let mut spans = Vec::with_capacity(2);
            let glyph = throb::glyph(self.face.glyphs, self.tick);
            match self.face.color(self.tick) {
                Some(color) => spans.push(Span::styled(
                    glyph.to_string(),
                    Style::new().fg(glass_color(color)),
                )),
                None => spans.push(Span::raw(glyph.to_string())),
            }
            spans.push(Span::raw(format!(" {} · {} ", self.verb, names)));
            Line::from(spans)
        }
    }
}

/// The palette's color vocabulary crossing to the glass's: the faces
/// speak `anstyle` (the crate's one color language — named ANSI where
/// a name exists, the 256 palette where it doesn't), ratatui draws.
fn glass_color(color: anstyle::Color) -> Color {
    match color {
        anstyle::Color::Ansi(ansi) => match ansi {
            anstyle::AnsiColor::Black => Color::Black,
            anstyle::AnsiColor::Red => Color::Red,
            anstyle::AnsiColor::Green => Color::Green,
            anstyle::AnsiColor::Yellow => Color::Yellow,
            anstyle::AnsiColor::Blue => Color::Blue,
            anstyle::AnsiColor::Magenta => Color::Magenta,
            anstyle::AnsiColor::Cyan => Color::Cyan,
            anstyle::AnsiColor::White => Color::Gray,
            anstyle::AnsiColor::BrightBlack => Color::DarkGray,
            anstyle::AnsiColor::BrightRed => Color::LightRed,
            anstyle::AnsiColor::BrightGreen => Color::LightGreen,
            anstyle::AnsiColor::BrightYellow => Color::LightYellow,
            anstyle::AnsiColor::BrightBlue => Color::LightBlue,
            anstyle::AnsiColor::BrightMagenta => Color::LightMagenta,
            anstyle::AnsiColor::BrightCyan => Color::LightCyan,
            anstyle::AnsiColor::BrightWhite => Color::White,
        },
        anstyle::Color::Ansi256(index) => Color::Indexed(index.0),
        anstyle::Color::Rgb(rgb) => Color::Rgb(rgb.r(), rgb.g(), rgb.b()),
    }
}

/// The row face one walk renders with — the theme (the pin's column)
/// and the beat counter the in-flight rows throb on, bundled so the
/// row walk carries its presentation in one argument.
pub(super) struct Face<'a> {
    /// The resolved glyph theme (the pin's column).
    pub(super) glyphs: &'a Glyphs,
    /// An in-flight row's glyph alternates `○`↔`◉` by this parity;
    /// 0 is the resting frame.
    pub(super) throb: usize,
}

/// The dialog's rows: the validated set as roots, each nested per the
/// snapshot's dep edges in the tree shape (flat rows in the flat
/// shape — no children walked). Render-once: a root renders at its
/// own top level, and a dep already rendered — as a root or under an
/// earlier root — is never repeated; each process appears exactly
/// once. Children sort by name; the roots keep the daemon's own
/// order. Pure, so the words stay unit-tested.
fn rows(
    summaries: &[ProcessSummary],
    roots: &[ProcessName],
    shape: Shape,
    face: &Face<'_>,
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut seen = HashSet::new();
    for root in roots {
        push_row(&mut lines, &mut seen, summaries, root, 0, shape, face);
    }
    lines
}

/// One depth-first visit: the row (if new), then the children in the
/// tree shape.
fn push_row(
    lines: &mut Vec<Line<'static>>,
    seen: &mut HashSet<ProcessName>,
    summaries: &[ProcessSummary],
    name: &ProcessName,
    depth: usize,
    shape: Shape,
    face: &Face<'_>,
) {
    if !seen.insert(name.clone()) {
        return;
    }
    let Some(summary) = summaries.iter().find(|summary| &summary.name == name) else {
        return;
    };
    lines.push(summary_row(summary, depth, face.glyphs, face.throb));
    if shape == Shape::Tree {
        let mut children = summary.depends_on.clone();
        children.sort();
        for child in children {
            push_row(lines, seen, summaries, &child, depth + 1, shape, face);
        }
    }
}

/// The pin's suffix face: the palette's thumbtack after one space of
/// air, in the CLI pin vocabulary's blue — the same glyph the status
/// tree's pinned roots and the pin/unpin lines speak. A SUFFIX, not a
/// prefix: the name stays first where the eye lands. The row face
/// ([`summary_row`]) suffixes the tree's names with it; the
/// dashboard's table name cell composes the same.
pub(super) fn pin_suffix(glyphs: &Glyphs) -> Span<'static> {
    Span::styled(
        format!(" {}", glyphs.pin.trim_end()),
        Style::new().fg(Color::Blue),
    )
}

/// One row — the horde table's own vocabulary grown a fact chain: the
/// state glyph colored by the state's own style (glyph and word agree
/// — the crashed law), the name, then the facts the summary carries
/// (`preset`, the state word, `pid`), the absent ones simply spent no
/// cells — and a pinned process's name wearing the pin suffix
/// ([`pin_suffix`]) before the chain joins. The tree's nesting is a
/// two-space indent before the glyph. Shared with the dashboard's top
/// half ([`super::dashboard`]) — the dialog's craft grown into a
/// screen region is the SAME rows, one vocabulary.
///
/// `throb` is the beat counter an animated surface walks (the dialog
/// speaks the resting 0 — it could adopt its own live tick later);
/// the dashboard's tree rows pass the driver's counter.
pub(super) fn summary_row(
    summary: &ProcessSummary,
    depth: usize,
    glyphs: &Glyphs,
    throb: usize,
) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let glyph = if summary.state.is_in_flight() {
        crate::cli::glyphs::throb_glyph(throb)
    } else {
        crate::cli::glyphs::state_glyph(&summary.state)
    };
    let mut spans = vec![
        Span::raw("  ".repeat(depth)),
        Span::styled(glyph.to_string(), state_style(summary.state.clone())),
        Span::raw(summary.name.to_string()),
    ];
    // THE PIN hugs the name — a suffix, before the fact chain joins
    // in (a pinned process reads `api * · alive · pid 1`, never the
    // glyph stranded after the tail).
    if summary.pinned {
        spans.push(pin_suffix(glyphs));
    }
    if let Some(preset) = &summary.active_preset {
        spans.push(Span::raw(" · "));
        spans.push(Span::styled(format!("preset {preset}"), dim));
    }
    spans.push(Span::raw(" · "));
    spans.push(Span::styled(status::state_text(summary.state.clone()), dim));
    if let Some(pid) = summary.pid {
        spans.push(Span::raw(" · "));
        spans.push(Span::styled(format!("pid {pid}"), dim));
    }
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;
    use ratatui::style::Modifier;

    use super::Dialog;
    use super::Face;
    use super::ProgressSeed;
    use super::Shape;
    use super::THROB_STEP;
    use super::glass_color;
    use super::rows;
    use super::shape_for;
    use crate::cli::glyphs::Glyphs;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::wire::ProcessSummary;

    fn summary(name: &str, state: State) -> ProcessSummary {
        ProcessSummary {
            name: ProcessName::new(name),
            state,
            health: crate::entity::Health::None,
            geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            pid: None,
            uptime_ms: None,
            restarts: 0,
            last_death: None,
            pinned: false,
            active_preset: None,
            default_pin_preset: PresetName::new("default"),
            default_dep_preset: PresetName::new("default"),
            presets: vec![PresetName::new("default")],
            depends_on: Vec::new(),
            cwd: None,
        }
    }

    fn name(line: &ratatui::text::Line<'_>) -> String {
        line.spans
            .iter()
            .map(|span| span.content.to_string())
            .collect()
    }

    /// The whole screen as rows of symbols — the drawn truth.
    fn screen(terminal: &Terminal<TestBackend>) -> Vec<String> {
        let area = terminal.backend().buffer().area;
        (0..area.height)
            .map(|y| {
                (0..area.width)
                    .map(|x| terminal.backend().buffer()[(x, y)].symbol())
                    .collect()
            })
            .collect()
    }

    fn seed(verb: &str, roots: &[&str]) -> (ProgressSeed, tokio::sync::watch::Sender<bool>) {
        let (sender, concluded) = tokio::sync::watch::channel(false);
        (
            ProgressSeed {
                verb: verb.to_owned(),
                roots: roots.iter().map(|name| ProcessName::new(*name)).collect(),
                concluded,
            },
            sender,
        )
    }

    /// The cast law: dep edges among the validated names render the
    /// tree — the hold's restart (target + the dep its cascade flips)
    /// and the batch (holds + their failed deps) nest; the crashed
    /// rite's single name and a batch of unrelated corpses stay flat,
    /// whatever deps the members carry into the snapshot; `pin`'s
    /// closure walk is the tree unconditionally; a vanished root is
    /// flat, never a panic.
    #[test]
    fn the_cast_decides_the_shape() {
        let mut api = summary("api", State::DepsFailed);
        api.depends_on = vec![ProcessName::new("postgres")];
        let postgres = summary("postgres", State::Alive);
        let redis = summary("redis", State::Alive);
        let summaries = vec![api, postgres, redis];

        assert_eq!(
            shape_for(
                "restart",
                &summaries,
                &[ProcessName::new("api"), ProcessName::new("postgres")]
            ),
            Shape::Tree,
            "the hold's cast carries the edge its cascade will walk"
        );
        assert_eq!(
            shape_for("restart", &summaries, &[ProcessName::new("api")]),
            Shape::Flat,
            "the crashed rite's cast is one — the rite touches no deps"
        );
        assert_eq!(
            shape_for(
                "batch restart",
                &summaries,
                &[ProcessName::new("postgres"), ProcessName::new("redis")]
            ),
            Shape::Flat,
            "unrelated corpses stay beside each other"
        );
        assert_eq!(
            shape_for("restart", &summaries, &[ProcessName::new("ghost")]),
            Shape::Flat,
            "a root the snapshot lost is flat, never a panic"
        );
        assert_eq!(
            shape_for("pin", &summaries, &[ProcessName::new("api")]),
            Shape::Tree,
            "the closure walk's tree is unconditional"
        );
    }

    /// The tree shape: the root's row, then its dependency nested one
    /// indent deep — the prefix icon colored by the strip's state
    /// palette, the facts dim, the absent facts spending no cells.
    #[test]
    fn the_tree_nests_the_closure_and_the_facts_dim() {
        let mut api = summary("api", State::Alive);
        api.active_preset = Some(PresetName::new("production"));
        api.pid = Some(52);
        api.depends_on = vec![ProcessName::new("postgres")];
        let mut postgres = summary("postgres", State::Alive);
        postgres.active_preset = Some(PresetName::new("default"));
        postgres.pid = Some(7);
        let summaries = vec![api, postgres];

        let lines = rows(
            &summaries,
            &[ProcessName::new("api")],
            Shape::Tree,
            &Face {
                glyphs: &Glyphs::ASCII,
                throb: 0,
            },
        );

        assert_eq!(lines.len(), 2, "root and dep: {lines:?}");
        assert_eq!(
            name(&lines[0]),
            "● api · preset production · alive · pid 52"
        );
        assert_eq!(
            name(&lines[1]),
            "  ● postgres · preset default · alive · pid 7",
            "one indent per depth: {:?}",
            name(&lines[1])
        );
        // The icon speaks the strip's palette (alive green); the name
        // carries no style; the facts are dim (spans: indent, icon,
        // name, separator, fact).
        assert_eq!(lines[0].spans[1].style.fg, Some(Color::Green));
        assert_eq!(lines[0].spans[2].style, ratatui::style::Style::new());
        assert_eq!(
            lines[0].spans[4].style.add_modifier,
            Modifier::DIM,
            "every fact after the name is dim"
        );
    }

    /// An idle cast member: no preset, no pid — the row is the icon,
    /// the name, the state word, nothing else.
    #[test]
    fn an_idle_row_spends_no_cells_on_absent_facts() {
        let api = summary("api", State::Idle);
        let lines = rows(
            &[api],
            &[ProcessName::new("api")],
            Shape::Flat,
            &Face {
                glyphs: &Glyphs::ASCII,
                throb: 0,
            },
        );
        assert_eq!(name(&lines[0]), "◌ api · idle");
    }

    /// An in-flight row throbs on the beat: the resting hollow at even
    /// ticks, the beating fisheye at odd — the state word unmoved, the
    /// glyph riding the state's own style throughout.
    #[test]
    fn an_in_flight_row_throbs_on_the_beat() {
        let api = summary("api", State::Rising);
        let at_rest = rows(
            std::slice::from_ref(&api),
            &[ProcessName::new("api")],
            Shape::Flat,
            &Face {
                glyphs: &Glyphs::ASCII,
                throb: 0,
            },
        );
        let at_beat = rows(
            &[api],
            &[ProcessName::new("api")],
            Shape::Flat,
            &Face {
                glyphs: &Glyphs::ASCII,
                throb: 1,
            },
        );
        assert_eq!(name(&at_rest[0]), "○ api · rising");
        assert_eq!(name(&at_beat[0]), "◉ api · rising", "one pulse, one flip");
        // The frame changes; the color does not — the state's own
        // style (rising speaks the transit family) rides both frames.
        assert_eq!(at_rest[0].spans[0].style, at_beat[0].spans[0].style);
    }

    /// Render-once: a dep shared by two roots renders under the first
    /// root only, and a validated root that is also another root's
    /// dep renders at its own top level — each process exactly once.
    #[test]
    fn a_process_appears_exactly_once() {
        let mut api = summary("api", State::Idle);
        api.depends_on = vec![ProcessName::new("postgres")];
        let mut web = summary("web", State::Idle);
        web.depends_on = vec![ProcessName::new("postgres")];
        let mut postgres = summary("postgres", State::Idle);
        postgres.depends_on = vec![ProcessName::new("api")];
        let summaries = vec![api, postgres, web];

        let lines = rows(
            &summaries,
            &[ProcessName::new("api"), ProcessName::new("web")],
            Shape::Tree,
            &Face {
                glyphs: &Glyphs::ASCII,
                throb: 0,
            },
        );

        let text = lines.iter().map(|line| name(line)).collect::<Vec<_>>();
        assert_eq!(
            text,
            vec![
                "◌ api · idle",
                "  ◌ postgres · idle", // api's dep — the shared closure
                "◌ web · idle",        // second root; postgres not repeated
            ],
            "postgres renders once, as the first root's child; the root beats the nested mention: {text:?}"
        );
    }

    /// The swap's vanish law, pinned at the pure layer: the same
    /// roots over CHANGED dep edges rebuild different rows — the old
    /// preset's dropped dep simply leaves (the live render follows
    /// without a close or a reopen).
    #[test]
    fn changed_edges_rebuild_the_rows() {
        let mut api = summary("api", State::Alive);
        api.depends_on = vec![ProcessName::new("postgres")];
        let postgres = summary("postgres", State::Alive);
        let mut swapped = summary("api", State::Alive);
        swapped.depends_on = vec![ProcessName::new("redis")];
        let redis = summary("redis", State::Alive);
        let roots = [ProcessName::new("api")];

        let before = rows(
            &[api, postgres],
            &roots,
            Shape::Tree,
            &Face {
                glyphs: &Glyphs::ASCII,
                throb: 0,
            },
        );
        let after = rows(
            &[swapped, redis],
            &roots,
            Shape::Tree,
            &Face {
                glyphs: &Glyphs::ASCII,
                throb: 1,
            },
        );

        assert!(name(&before[1]).contains("postgres"));
        assert!(
            name(&after[1]).contains("redis"),
            "the old dep's row vanished: {:?}",
            name(&after[1])
        );
        assert!(!name(&after[1]).contains("postgres"));
    }

    /// The flat shape: `restart` and the batch rite walk no closure —
    /// the roots' own rows, nothing nested.
    #[test]
    fn the_flat_shape_walks_no_closure() {
        let mut api = summary(
            "api",
            State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
        );
        api.depends_on = vec![ProcessName::new("postgres")];
        let postgres = summary("postgres", State::DepsFailed);
        let lines = rows(
            &[api, postgres],
            &[ProcessName::new("api")],
            Shape::Flat,
            &Face {
                glyphs: &Glyphs::ASCII,
                throb: 0,
            },
        );
        assert_eq!(lines.len(), 1, "flat rows: no children: {lines:?}");
        let text = name(&lines[0]);
        assert!(
            text.contains("api") && text.contains("crashed"),
            "the corpse's row speaks its state word: {text:?}"
        );
    }

    /// The title: the verb and the targets while the walk runs (the
    /// throbber glyph riding first and MOVING with each pulse), the
    /// glyph gone at the conclusion.
    #[test]
    fn the_title_names_the_operation_and_the_throbber_disappears_at_the_end() {
        let (dialog_seed, sender) = seed("pin", &["api", "web"]);
        let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);

        let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");
        let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
        // Two body rows + borders = 4 rows, centered in 12 → glass
        // rows 4..8, the title riding row 4.
        let title_row = |dialog: &mut Dialog, terminal: &mut Terminal<TestBackend>| {
            let frame = terminal
                .draw(|frame| dialog.render(frame, frame.area(), &summaries, &Glyphs::ASCII))
                .expect("the dialog renders");
            (0..frame.buffer.area.width)
                .map(|x| frame.buffer[(x, 4)].symbol())
                .collect::<String>()
        };

        let still = title_row(&mut dialog, &mut terminal);
        assert!(
            still.contains("- pin · api, web"),
            "the glyph rides first: {still:?}"
        );
        // One pulse: the glyph moves — the title is the walk's pulse.
        dialog.advance();
        let pulsed = title_row(&mut dialog, &mut terminal);
        assert!(
            pulsed.contains("\\ pin · api, web") && !pulsed.contains("- pin"),
            "the pulse moves the glyph: {pulsed:?}"
        );

        // The conclusion: the glyph is gone, the verb and targets
        // stay — and the glass stays live (the next test pins that).
        sender.send(true).expect("the pump fires the watch");
        let stilled = title_row(&mut dialog, &mut terminal);
        assert!(
            stilled.contains(" pin · api, web "),
            "the stilled title: {stilled:?}"
        );
        assert!(
            !stilled.contains("- pin")
                && !stilled.contains("\\ pin")
                && !stilled.contains("| pin")
                && !stilled.contains("/ pin"),
            "the throbber disappeared at the conclusion: {stilled:?}"
        );
    }

    /// The themed face colors its glyph: a rolled NERD face's first
    /// tick rides the title IN its color — the glass crossing's one
    /// span owns the glyph, the words stay plain.
    #[test]
    fn the_themed_title_colors_the_glyph() {
        let (dialog_seed, _sender) = seed("pin", &["api"]);
        let mut dialog = Dialog::new(dialog_seed, &Glyphs::NERD);
        let face = dialog.face;
        let want = glass_color(face.color(0).expect("the themed face carries a color"));
        let glyph = face.glyphs[0].to_string();

        let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");
        let summaries = vec![summary("api", State::Idle)];
        let frame = terminal
            .draw(|frame| dialog.render(frame, frame.area(), &summaries, &Glyphs::NERD))
            .expect("the dialog renders");
        // The title rides row 4 (two body rows + borders, centered in
        // 12) — find the glyph's cell among it.
        let cells: Vec<_> = (0..frame.buffer.area.width)
            .map(|x| {
                let cell = &frame.buffer[(x, 4)];
                (cell.symbol().to_string(), cell.style())
            })
            .collect();
        let (_, style) = cells
            .iter()
            .find(|(symbol, _)| symbol == &glyph)
            .expect("the face's first glyph rides the title");
        assert_eq!(
            style.fg,
            Some(want),
            "the glyph rides in the face's color: {style:?}"
        );
        // The words after the glyph stay plain — the color is the
        // throbber's, not the sentence's. The cell two past the glyph
        // is the verb's first letter (one blank separates them).
        let hit_index = cells
            .iter()
            .position(|(symbol, _)| symbol == &glyph)
            .expect("the face's first glyph rides the title");
        let verb_cell = cells
            .get(hit_index + 2)
            .expect("the verb follows the glyph");
        assert_ne!(
            verb_cell.1.fg,
            Some(want),
            "the verb stays out of the face's color: {:?}",
            verb_cell.1
        );
    }

    /// THE LIVE LAW: the rows track the hub — before AND after the
    /// conclusion. No frame is captured at the walk's terminal; the
    /// world's further motion repaints the glass like any other beat.
    #[test]
    fn the_rows_track_the_hub_before_and_after_the_conclusion() {
        let (dialog_seed, sender) = seed("pin", &["api"]);
        let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);
        let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");

        // Live: api idle, the row says so.
        let idle = vec![summary("api", State::Idle)];
        terminal
            .draw(|frame| dialog.render(frame, frame.area(), &idle, &Glyphs::ASCII))
            .expect("the live dialog renders");
        let live = screen(&terminal);
        assert!(
            live.iter().any(|row| row.contains("◌ api · idle")),
            "the live row tracks the hub: {live:?}"
        );

        // The conclusion lands, then the hub moves (api rises): the
        // risen row repaints the glass — the conclusion captured
        // nothing.
        let mut alive = summary("api", State::Alive);
        alive.pid = Some(99);
        alive.active_preset = Some(PresetName::new("default"));
        sender.send(true).expect("the pump fires the watch");
        let risen = vec![alive];
        terminal
            .draw(|frame| dialog.render(frame, frame.area(), &risen, &Glyphs::ASCII))
            .expect("the risen dialog renders");
        let risen_screen = screen(&terminal);
        assert!(
            risen_screen
                .iter()
                .any(|row| row.contains("● api · preset default · alive · pid 99")),
            "the rows kept tracking past the conclusion: {risen_screen:?}"
        );

        // And the world keeps moving: a death repaints too.
        let corpse = vec![summary(
            "api",
            State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
        )];
        terminal
            .draw(|frame| dialog.render(frame, frame.area(), &corpse, &Glyphs::ASCII))
            .expect("the corpse dialog renders");
        let corpse_row = screen(&terminal);
        assert!(
            corpse_row.iter().any(|row| row.contains("api · crashed")),
            "the rows speak the world's further motion: {corpse_row:?}"
        );
    }

    /// The pulse: `advance` counts while the walk runs and reports
    /// done the moment the conclusion lands — the loop disarms and
    /// the quiet world draws nothing.
    #[test]
    fn the_pulse_counts_while_live_and_stills_at_the_conclusion() {
        assert_eq!(
            THROB_STEP.as_millis(),
            120,
            "the cadence is the dialog's own"
        );
        let (dialog_seed, sender) = seed("restart", &["api"]);
        let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);
        assert!(dialog.advance(), "live");
        assert!(dialog.advance(), "live");

        sender.send(true).expect("the pump fires the watch");
        assert!(!dialog.advance(), "the conclusion disarms the pulse");
    }

    /// The glass: content-fit and centered — the choosers'
    /// arithmetic, no highlight gutter — and the world outside it
    /// untouched.
    #[test]
    fn the_glass_is_content_fit_and_centered() {
        let (dialog_seed, _sender) = seed("pin", &["api"]);
        let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("the test terminal");
        let summaries = vec![summary("api", State::Idle)];
        let frame = terminal
            .draw(|frame| dialog.render(frame, frame.area(), &summaries, &Glyphs::ASCII))
            .expect("the dialog renders");
        let screen = frame.buffer;

        // One row of body + borders = 3 rows, centered in 8 → glass
        // rows 2..5: the title rides row 2, the topmost and
        // bottommost rows stay bare.
        assert_eq!(screen[(0, 0)].symbol(), " ");
        assert_eq!(screen[(0, 7)].symbol(), " ");
        let title: String = (0..screen.area.width)
            .map(|x| screen[(x, 2)].symbol())
            .collect();
        assert!(
            title.contains("┌") && title.contains("┐") && title.contains("- pin · api"),
            "the glass fits its content, the throbber in the border: {title:?}"
        );
    }

    /// The close hint: `esc close` rides the bottom border's right
    /// corner, dim like the rows' facts — and stays through the
    /// conclusion (Esc is the close, live walk or not).
    #[test]
    fn the_bottom_border_hints_esc_close() {
        let (dialog_seed, sender) = seed("pin", &["api"]);
        let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("the test terminal");
        let summaries = vec![summary("api", State::Idle)];

        let hint_row = |dialog: &mut Dialog, terminal: &mut Terminal<TestBackend>| {
            terminal
                .draw(|frame| dialog.render(frame, frame.area(), &summaries, &Glyphs::ASCII))
                .expect("the dialog renders");
            let screen = screen(terminal);
            let y = screen
                .iter()
                .position(|row| row.contains('└'))
                .expect("the bottom border row");
            (screen[y].clone(), y)
        };

        let (row, y) = hint_row(&mut dialog, &mut terminal);
        assert!(
            row.trim_end().ends_with("esc close ┘"),
            "the hint rides the bottom border's right corner: {row:?}"
        );
        // Dim, like the facts — the hint guides, it does not shout.
        let x = row.find("esc close").expect("the hint's first cell");
        assert!(
            terminal.backend().buffer()[(x as u16, y as u16)]
                .style()
                .add_modifier
                .contains(Modifier::DIM),
            "the hint is dim: {:?}",
            terminal.backend().buffer()[(x as u16, y as u16)].style()
        );

        // The conclusion stills the throbber, not the hint.
        sender.send(true).expect("the pump fires the watch");
        let (row, _) = hint_row(&mut dialog, &mut terminal);
        assert!(
            row.trim_end().ends_with("esc close ┘"),
            "the hint outlives the conclusion: {row:?}"
        );
    }

    /// A dropped conclusion sender (a pump that died without its
    /// terminal) is a story that will never continue: the throbber
    /// stills rather than spinning over a dead walk. (`has_changed`
    /// serves as the closed-sentinel only — the value read beside it
    /// is the truth.)
    #[tokio::test]
    async fn a_dropped_pump_stills_the_throbber() {
        let (dialog_seed, sender) = seed("pin", &["api"]);
        let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);
        drop(sender);
        assert!(!dialog.advance(), "the dropped pump stilled the pulse");
    }
}
