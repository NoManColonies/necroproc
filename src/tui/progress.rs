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
//! spinner set at the dialog's rise (the themed columns offer their
//! arcs; ASCII keeps the plain cycle), [`throb`]'s tick → glyph pure
//! function walking it in the face's CYAN — and at the conclusion the
//! pump fires its watch with the verdict and the face's TERMINAL
//! glyph swaps in (green success, red failure, in place, never
//! leaving), the pulse disarmed, the glass staying live. Esc closes at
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

use crate::tui::modal::DIALOG_BORDER;
use crate::tui::modal::dim_border;
use tokio::sync::watch;

use super::monitor::state_style;
use super::theme;
use crate::cli::glyphs::Glyphs;
use crate::cli::glyphs::Spinner;
use crate::cli::status;
use crate::cli::throb;
pub(crate) use crate::cli::throb::Outcome;
use crate::entity::ProcessName;
use crate::wire::ProcessSummary;

/// The throbber's cadence — one pulse per [`crate::cli::throb::STEP`]
/// while the walk runs (the stored-deadline discipline arms at the
/// rise, re-arms at every pulse, and the conclusion disarms). One
/// cadence for every throbber in the crate — the tree rows' pulse
/// rides the same constant.
pub(super) const THROB_STEP: Duration = crate::cli::throb::STEP;

/// The close hint riding the bottom border's right corner — the
/// dialog's one key, spoken where the hand rests, in the hint
/// template's own spans (the key white, the action dim). Constant:
/// Esc closes and aborts nothing, live walk or concluded one.
pub(super) fn esc_hint() -> Line<'static> {
    Line::from(crate::tui::hint::padded(&[("esc", "close")], None)).right_aligned()
}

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
pub(super) fn shape_for(verb: &str, summaries: &[ProcessSummary], roots: &[ProcessName]) -> Shape {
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
/// roots), and the conclusion watch — the pump fires it with the
/// walk's verdict at the terminal (a broken stream speaks failure —
/// the fate is unknowable from here), and the dialog's throbber
/// swaps to its terminal face on it. The rows never read it: they
/// stay live throughout.
pub(crate) struct ProgressSeed {
    pub(crate) verb: String,
    pub(crate) roots: Vec<ProcessName>,
    pub(crate) concluded: watch::Receiver<Option<Outcome>>,
}

/// The progress dialog's state: the seed's facts, the last-built
/// rows, and the throbber's tick. Nothing else — the rows are a pure
/// function of the synced summaries, live from the rise to the close;
/// the conclusion watch answers one question only (has the walk
/// landed, and how?) and nothing is ever captured from it.
pub(super) struct Dialog {
    verb: String,
    roots: Vec<ProcessName>,
    concluded: watch::Receiver<Option<Outcome>>,
    rows: Vec<Line<'static>>,
    /// The dialog's face — rolled once at the rise from the resolved
    /// palette's spinner set (a themed column rolls among its arcs,
    /// each in its own color; ASCII's single template makes the roll
    /// the identity, uncolored).
    face: &'static Spinner,
    tick: usize,
    /// The painted glass, ridden back at the render — the outside-
    /// click dismiss's "outside" (the global law: every modal
    /// answers a press off its glass with Esc's mouse twin).
    pub(super) glass: Option<Rect>,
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
            glass: None,
        }
    }

    /// The walk's verdict, once it has landed. The watch is read by
    /// VALUE — it is monotonic (`None → Some(outcome)`, exactly once,
    /// at the walk's terminal), and the value survives the pump's
    /// sender retiring, where tokio's `has_changed` would answer
    /// `Err(dropped)` over the unseen verdict (`has_changed` serves
    /// here only as the closed-sentinel — a pump that died without
    /// its verdict answers failure, the honest face for a story that
    /// ended without its ending; it is never the truth). No latch, no
    /// capture: a send that lands mid-draw costs this render one beat
    /// of throbber and nothing else — the next draw repaints, live.
    fn outcome(&self) -> Option<Outcome> {
        if let Some(outcome) = *self.concluded.borrow() {
            return Some(outcome);
        }
        self.concluded
            .has_changed()
            .is_err()
            .then_some(Outcome::Failed)
    }

    /// One throbber pulse. `true` while the dialog is live (the walk
    /// still runs) — the loop re-arms on it; `false` once the walk
    /// landed (the loop disarms).
    pub(super) fn advance(&mut self) -> bool {
        if self.outcome().is_some() {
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
            // The rows throb in step with the title — the walk's own
            // tick walking the in-flight rows' two frames — and rest
            // at the conclusion, where the title wears the terminal.
            &Face {
                glyphs,
                throb: if self.outcome().is_some() {
                    0
                } else {
                    self.tick
                },
            },
        );
        let title = self.title();
        let hint = esc_hint();
        let rows_width = self.rows.iter().map(|row| row.width()).max().unwrap_or(0) as u16;
        let width = rows_width
            .saturating_add(2) // borders — no highlight gutter, no cursor
            .max(title.width() as u16 + 2)
            .max(hint.width() as u16 + 2)
            .min(area.width);
        let height = (self.rows.len() as u16 + 2).min(area.height);
        let glass = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        };
        self.glass = Some(glass);
        frame.render_widget(Clear, glass);
        // The dialog's floor: the glass recesses onto the panel's
        // shade over the page's wash — the Clear wipes what the pages
        // painted, the patch lays the dialog's own floor in.
        frame
            .buffer_mut()
            .set_style(glass, Style::new().bg(theme::PANEL));
        let pane = Paragraph::new(self.rows.to_vec()).block(
            Block::default()
                .borders(Borders::ALL)
                .border_set(DIALOG_BORDER)
                .title(title)
                // The close hint: the bottom border's right corner,
                // the template's own face — the glass's one constant
                // affordance.
                .title_bottom(hint),
        );
        frame.render_widget(pane, glass);
        // The frame's recede: the glass's own post-render dim — the
        // border glyphs quiet, the title's prose and the close hint's
        // faces untouched.
        dim_border(frame.buffer_mut(), glass);
    }

    /// The border title: the verb and the operation's targets, the
    /// throbber glyph riding first — the rolled face's CYAN stroke
    /// for the tick while the walk runs, the face's TERMINAL glyph in
    /// its semantic color (success GREEN, failure RED) once the walk
    /// has landed — the verdict swapped in place, never leaving.
    fn title(&self) -> Line<'static> {
        let names = self
            .roots
            .iter()
            .map(|name| name.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let mut spans = Vec::with_capacity(2);
        match self.outcome() {
            Some(outcome) => {
                let (glyph, color) = self.face.terminal(outcome);
                spans.push(Span::styled(
                    glyph.to_string(),
                    Style::new().fg(glass_color(color)),
                ));
            }
            None => {
                let glyph = throb::glyph(self.face.glyphs, self.tick);
                match self.face.color(self.tick) {
                    Some(color) => spans.push(Span::styled(
                        glyph.to_string(),
                        Style::new().fg(glass_color(color)),
                    )),
                    None => spans.push(Span::raw(glyph.to_string())),
                }
            }
        }
        spans.push(Span::raw(format!(" {} · {} ", self.verb, names)));
        Line::from(spans)
    }
}

/// The palette's color vocabulary crossing to the glass's: the faces
/// speak `anstyle` (the crate's one color language — named ANSI where
/// a name exists, the 256 palette where it doesn't), ratatui draws.
pub(super) fn glass_color(color: anstyle::Color) -> Color {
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
pub(super) fn rows(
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
        Style::new().fg(theme::PIN),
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
    let glyph = crate::cli::glyphs::animated_glyph(&summary.state, throb);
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
mod tests;
