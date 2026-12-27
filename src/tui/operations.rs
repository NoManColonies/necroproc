//! The operations registry's client mirror: the `/sse/operations`
//! subscription as one loop-level arm — the horde summary's
//! background throbber's voice, and the operation summary dialog's
//! (`o`) seed. NOT a landing screen's arm: the summary line rides
//! ABOVE both pages, so a per-tab arm would stall whenever the other
//! page is up; the feed is polled whichever tab is active (the
//! lifecycle stream's own seat). It speaks the REGISTRY's membership:
//! the feed holds the in-flight entries (the seed sets them, a
//! registration raises, a conclusion removes), and its wakes carry
//! the facts whole — the dialog-grade view stays the server's
//! snapshot, read fresh by whatever surface needs it.

use std::pin::Pin;

use futures_core::Stream;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Block;
use ratatui::widgets::Borders;
use ratatui::widgets::Clear;
use ratatui::widgets::Paragraph;
use tokio_stream::StreamExt;

use crate::cli::glyphs::Glyphs;
use crate::cli::glyphs::Spinner;
use crate::cli::throb;
use crate::cli::throb::Outcome;
use crate::entity::ProcessName;
use crate::error::client::ClientError;
use crate::rpc::sse::SseEvent;
use crate::wire::OperationEvent;
use crate::wire::OperationKind;
use crate::wire::OperationView;
use crate::wire::ProcessSummary;
use crate::wire::WalkProgress;

use super::LOG_TARGET;
use super::modal::DIALOG_BORDER;
use super::modal::dialog_height;
use super::modal::dim_border;
use super::modal::scroll_legs;
use super::progress;
use super::theme;

/// What the operations feed woke for — the loop-level arm's whole
/// vocabulary. The feed is the registry's OWN running mirror (the
/// seed sets it, a registration raises it, a conclusion removes the
/// entry), and every count-bearing wake carries its FACT whole — the
/// arm applies it to the session's mirror and, with the summary
/// dialog up, to the glass. The SESSION boundary rides the
/// count-bearing wakes: whether the registry rose from empty, the
/// horde's walk-throbber re-rolling its face exactly there (one roll
/// per appearance — a new session, a new face).
#[derive(Debug, PartialEq)]
pub(super) enum FeedWake {
    /// The subscription's seed — the snapshot's in-flight list whole.
    /// The arm replaces its mirror with it (the dialog is not up at
    /// the seed — the subscription predates any open).
    Seeded {
        /// The in-flight entries, as the snapshot spelled them.
        entries: Vec<OperationView>,
        /// Whether the registry rose from empty — a NEW session.
        opened: bool,
    },
    /// An operation registered — the entry rides whole: the mirror
    /// pushes it and, with the summary dialog up, the glass grows its
    /// section (the section's own throbber face rolls at the birth).
    Registered {
        /// The entry, as it stands at registration.
        entry: OperationView,
        /// Whether the registry rose from empty — a NEW session.
        opened: bool,
    },
    /// Only the closure stage changes the footer. Membership stays put.
    Closure { id: u64, stage: WalkProgress },
    /// A walk concluded — the terminal frame rides (the receipt or
    /// the failure verdict, the verb's reply DTO). The mirror drops
    /// the entry; the summary dialog's section freezes at its still
    /// glyph and STAYS until the dialog closes.
    Concluded {
        /// The operation that concluded.
        id: u64,
        /// The terminal frame — the verb's reply DTO.
        terminal: WalkProgress,
    },
    /// The feed ended — a dark daemon. The arm retires into pending
    /// and quiets without ending the window (the lifecycle and
    /// stats streams' own discipline); the mirror reads empty — no
    /// registry, no pending tasks. The dialog's sections stay as
    /// they stood: a dark daemon stills everything, Esc closes.
    Ended,
}

/// The operations registry's client mirror: the `/sse/operations`
/// subscription, speaking the registry's membership — the in-flight
/// entries. The subscription opens with the SNAPSHOT (the in-flight
/// list at connect — an operation already running when the window
/// boots seeds from frame one, the seed-on-connect law), then
/// per-change events: a `registered` pushes the entry, a `concluded`
/// removes it. Progress wakes the footer on entering or leaving the
/// new-closure stage. A lying frame is warned and skipped INSIDE the wake;
/// a transport death or a stream end comes back as
/// [`FeedWake::Ended`].
pub(super) struct OperationsFeed {
    stream: Pin<Box<dyn Stream<Item = Result<SseEvent, ClientError>> + Send>>,
    entries: Vec<OperationView>,
}

impl OperationsFeed {
    /// The feed over a fresh subscription — the registry empty until
    /// the snapshot seeds it.
    pub(super) fn new(
        stream: Pin<Box<dyn Stream<Item = Result<SseEvent, ClientError>> + Send>>,
    ) -> Self {
        Self {
            stream,
            entries: Vec::new(),
        }
    }

    /// The retirement: a dark daemon's stream becomes a future that
    /// never completes — the arm quiets (the stats stream's own
    /// discipline). The loop empties its mirror at the wake.
    pub(super) fn retire(&mut self) {
        self.stream = Box::pin(tokio_stream::pending());
    }

    /// One pass's arm: the next decodable fact. The snapshot frame
    /// (`operations-snapshot`) seeds the entries whole; the change
    /// frames (`operations`) walk them — registered pushes, concluded
    /// removes (a forgotten id's conclusion removes nothing — the
    /// mirror never strands). Undecodable frames
    /// are warned and skipped INSIDE the wake (a lying frame never
    /// wakes the loop). Each count-bearing wake carries the session
    /// boundary: whether the registry rose from empty (the seed when
    /// the registry already held work, a registration onto an empty
    /// registry) — the walk-face's re-roll moment.
    pub(super) async fn wait(&mut self) -> FeedWake {
        loop {
            match self.stream.next().await {
                Some(Ok(event)) => {
                    if event.name == "operations-snapshot" {
                        match serde_json::from_str::<Vec<OperationView>>(&event.data) {
                            Ok(views) => {
                                let opened = self.entries.is_empty() && !views.is_empty();
                                self.entries = views;
                                return FeedWake::Seeded {
                                    entries: self.entries.clone(),
                                    opened,
                                };
                            }
                            Err(err) => tracing::warn!(
                                target: LOG_TARGET,
                                "the operations snapshot lied about the wire: {err}"
                            ),
                        }
                    } else {
                        match serde_json::from_str::<OperationEvent>(&event.data) {
                            Ok(OperationEvent::Registered { operation }) => {
                                let opened = self.entries.is_empty();
                                self.entries.push(operation.clone());
                                return FeedWake::Registered {
                                    entry: operation,
                                    opened,
                                };
                            }
                            Ok(OperationEvent::Concluded { id, terminal }) => {
                                self.entries.retain(|entry| entry.id != id);
                                return FeedWake::Concluded { id, terminal };
                            }
                            Ok(OperationEvent::Progress { id, stage }) => {
                                if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id)
                                    && (matches!(stage, WalkProgress::WaitingNewDeps)
                                        || matches!(
                                            entry.stage,
                                            Some(WalkProgress::WaitingNewDeps)
                                        ))
                                {
                                    entry.stage = Some(stage.clone());
                                    return FeedWake::Closure { id, stage };
                                }
                            }
                            Err(err) => tracing::warn!(
                                target: LOG_TARGET,
                                "an operations frame lied about the wire: {err}"
                            ),
                        }
                    }
                }
                Some(Err(err)) => {
                    tracing::warn!(target: LOG_TARGET, "the operations feed failed: {err}");
                    return FeedWake::Ended;
                }
                None => {
                    tracing::warn!(
                        target: LOG_TARGET,
                        "stream to /sse/operations ended — the daemon shut down"
                    );
                    return FeedWake::Ended;
                }
            }
        }
    }
}

/// The verb word a section's heading speaks — the local dialog's own
/// words (the control futures' names), so a foreign operation reads
/// exactly as the local one: `restart`, `batch revive`, `pin`.
fn verb_word(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Restart => "restart",
        OperationKind::Revive => "batch revive",
        OperationKind::Pin => "pin",
    }
}

/// One section — the dialog's rendering of one registry entry. The
/// facts are the entry's own (the id, the verb word, the affected
/// set); the face is the section's OWN throbber, rolled at the
/// section's birth (the dialog's one roll per operation), and
/// `terminal` is the conclusion: `None` while the walk runs,
/// `Some(outcome)` latching the verdict the stroke carried — the
/// frozen section keeps its TERMINAL glyph (success GREEN, failure
/// RED) from that beat on, never leaving.
struct Section {
    id: u64,
    verb: String,
    targets: Vec<ProcessName>,
    face: &'static Spinner,
    terminal: Option<Outcome>,
}

impl Section {
    /// The section from the entry: live, the face freshly rolled.
    fn from_entry(entry: &OperationView, glyphs: &'static Glyphs) -> Self {
        Self {
            id: entry.id,
            verb: verb_word(entry.kind).to_string(),
            targets: entry
                .targets
                .iter()
                .map(|target| target.name.clone())
                .collect(),
            face: throb::roll(glyphs.spinners),
            terminal: None,
        }
    }

    /// Whether the walk still runs — the section animates while it
    /// does, and the pulse law arms while the registry holds anything.
    fn is_live(&self) -> bool {
        self.terminal.is_none()
    }

    /// The heading line: the section's glyph riding first — a live
    /// section turns by the world's shared tick in the face's CYAN,
    /// a landed one wears the verdict's terminal glyph in its
    /// semantic color (success GREEN, failure RED) — the verb and the
    /// affected set bare beside it.
    fn heading(&self, tick: usize) -> Line<'static> {
        let mut spans = Vec::with_capacity(2);
        match self.terminal {
            Some(outcome) => {
                let (glyph, color) = self.face.terminal(outcome);
                spans.push(Span::styled(
                    glyph.to_string(),
                    Style::new().fg(progress::glass_color(color)),
                ));
            }
            None => {
                let glyph = throb::glyph(self.face.glyphs, tick);
                match self.face.color(tick) {
                    Some(color) => spans.push(Span::styled(
                        glyph.to_string(),
                        Style::new().fg(progress::glass_color(color)),
                    )),
                    None => spans.push(Span::raw(glyph.to_string())),
                }
            }
        }
        let names = self
            .targets
            .iter()
            .map(|name| name.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        spans.push(Span::raw(format!(" {} · {} ", self.verb, names)));
        Line::from(spans)
    }
}

/// The operation summary dialog — `o`: EVERY in-flight operation from
/// the registry mirror, one section per operation. The verb and its
/// targets head the section beside the section's OWN throbber (the
/// same cadence: the glyph turns by the world's shared tick while the
/// walk runs, and the verdict swaps the face's terminal in when it
/// lands — the frozen section keeps its terminal glyph); the progress
/// dialog's own tree rows sit beneath: the affected set piped into
/// the dashboard's ownership tree (the thin adapter, the wider
/// membership), the rows' states tracking the hub frame by
/// frame — live ALL the way, the same synced summaries every other
/// surface reads. A SEPARATOR line of the rule fill's own vocabulary
/// (`═`, single-width, no border boxes) runs between sections: each
/// operation reads as one distinct block, two adjacent operations
/// never blur. The local/foreign distinction vanishes — the dialog
/// renders the REGISTRY whichever client issued, a foreign operation
/// speaking the same words as a local one.
///
/// A live view with a frozen exit: sections appear as operations
/// register; a section that CONCLUDES while the dialog is open
/// freezes at its terminal glyph and STAYS — the server removes the
/// entry from its snapshot freely, the client keeps the rendered
/// section until the dialog CLOSES. The close is the flush: the next
/// open seeds the registry's in-flight set alone. Esc closes and
/// aborts nothing; the pulse rides the world's own arming law (the
/// registry holding anything keeps the tick turning), so this dialog
/// carries no private beat — a quiet world stills it like every
/// surface.
pub(super) struct Summary {
    sections: Vec<Section>,
    /// The painted body — rebuilt from the synced summaries every
    /// frame (the live law), the separators sized to the glass's
    /// inner width.
    pub(super) rows: Vec<Line<'static>>,
    pub(super) grab: Option<u16>,
    /// The scroll seat — body rows above the capped glass's window;
    /// clamped at the render, the one site that always runs.
    pub(super) scroll: usize,
    /// The painted glass, ridden back at the render — the outside-
    /// click dismiss's "outside" (the global law: every modal
    /// answers a press off its glass with Esc's mouse twin).
    pub(super) glass: Option<Rect>,
}

impl Summary {
    /// The dialog from the mirror's in-flight entries — one live
    /// section per entry, each face its own roll. The flush law's
    /// other face: the open SEEDS from the mirror alone, so the
    /// previous open's frozen sections are gone.
    pub(super) fn seed(entries: &[OperationView], glyphs: &'static Glyphs) -> Self {
        Self {
            sections: entries
                .iter()
                .map(|entry| Section::from_entry(entry, glyphs))
                .collect(),
            rows: Vec::new(),
            scroll: 0,
            grab: None,
            glass: None,
        }
    }

    /// A registration's section: appended live, its own face rolled
    /// at the birth.
    pub(super) fn append(&mut self, entry: &OperationView, glyphs: &'static Glyphs) {
        self.sections.push(Section::from_entry(entry, glyphs));
    }

    /// The conclusion: the section freezes at the verdict the stroke
    /// carried — the terminal glyph worn from that beat on. An id the
    /// dialog never met (a stale seed's race) is a no-op.
    pub(super) fn freeze(&mut self, id: u64, outcome: Outcome) {
        if let Some(section) = self
            .sections
            .iter_mut()
            .find(|section| section.id == id && section.is_live())
        {
            section.terminal = Some(outcome);
        }
    }

    /// Paint the glass. The body rebuilds from the synced summaries
    /// every frame — the live law: each section's heading rides its
    /// own glyph (turning while the walk runs, latched still at the
    /// freeze), the rows read the hub live, and the separators fill
    /// the glass's inner width with the rule fill. The glass is
    /// content-fit and centered — the progress dialog's arithmetic,
    /// the whole registry's story in one glass.
    pub(super) fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        summaries: &[ProcessSummary],
        glyphs: &Glyphs,
        tick: usize,
        hint: &mut crate::tui::hint::HintSink,
    ) {
        // The sections' bodies: heading + tree rows per operation —
        // the thin adapter per section (the machinery law: the
        // ownership law lives in exactly one place, the affected set
        // piped straight into the seat), the rows throb-bounding
        // with the section's life (a frozen section rests its rows
        // at 0, its glyph speaking the still).
        let groups: Vec<Vec<Line<'static>>> = self
            .sections
            .iter()
            .map(|section| {
                let mut lines = vec![section.heading(tick)];
                lines.extend(progress::rows(
                    summaries,
                    &section.targets,
                    glyphs,
                    // The rows throb in step with the headings — the
                    // world tick walking the in-flight rows' two
                    // frames — and rest where the section landed.
                    if section.is_live() { tick } else { 0 },
                ));
                lines
            })
            .collect();
        let total_rows =
            groups.iter().map(Vec::len).sum::<usize>() + groups.len().saturating_sub(1);
        let height = dialog_height(total_rows, area);
        let view = height.saturating_sub(2) as usize;
        let overflowing = total_rows > view;
        let legs = scroll_legs(overflowing);
        let hint_width = crate::tui::hint::width(&crate::tui::hint::padded(&legs, None)) as u16;
        let corner = Line::from(crate::tui::hint::padded(&legs, hint.hovered())).right_aligned();
        let lines_width = groups
            .iter()
            .flat_map(|group| group.iter())
            .map(|line| line.width())
            .max()
            .unwrap_or(0) as u16;
        let title = Line::from(" operations ");
        let width = lines_width
            .saturating_add(2) // borders — no highlight gutter, no cursor
            .max(title.width() as u16 + 2)
            .max(hint_width + 2)
            .min(area.width);
        // THE SEPARATOR: the rule fill's own vocabulary — `═` filling
        // the glass's inner width, the chrome dim — between every
        // pair of adjacent sections (never before the first, never
        // after the last).
        let separator = Line::from(Span::styled(
            "═".repeat(width.saturating_sub(2) as usize),
            super::monitor::rule_style(),
        ));
        self.rows = groups
            .iter()
            .enumerate()
            .flat_map(|(index, group)| {
                let mut lines = group.clone();
                if index + 1 < groups.len() {
                    lines.push(separator.clone());
                }
                lines
            })
            .collect();
        // The seat's clamp: the deepest window holds the body's tail —
        // over-scrolling past it costs nothing, the window simply rests
        // on the last rows.
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(view));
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
            .set_style(glass, Style::new().bg(theme::panel()));
        let window: Vec<Line<'static>> = self
            .rows
            .iter()
            .skip(self.scroll)
            .take(view)
            .cloned()
            .collect();
        let pane = Paragraph::new(window).block(
            Block::default()
                .borders(Borders::ALL)
                .border_set(DIALOG_BORDER)
                .title(title)
                // The keys' hint: the bottom border's right corner,
                // the template's own face — `esc close` always,
                // `↑/↓ scroll` joining while the sections overflow the
                // capped glass.
                .title_bottom(corner),
        );
        frame.render_widget(pane, glass);
        // The frame's recede: the glass's own post-render dim — the
        // border glyphs quiet, the headings' prose and the corner
        // hint's faces untouched.
        super::modal::paint_scrollbar(frame.buffer_mut(), glass, self.rows.len(), self.scroll);
        dim_border(frame.buffer_mut(), glass);
        hint.row(
            &legs,
            glass.x + glass.width.saturating_sub(1 + hint_width),
            glass.y + glass.height.saturating_sub(1),
            hint_width,
            true,
        );
    }
}

#[cfg(test)]
mod tests;
