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
use super::modal::dim_border;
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
/// removes it (a conclusion for an already-forgotten id is a no-op —
/// the mirror never strands), a `progress` frame moves NOTHING (the
/// mirror's stages stay as registration spelled them — nothing in
/// the window reads a stage: the rows' truth is the hub's synced
/// summaries). A lying frame is warned and skipped INSIDE the wake;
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
    /// mirror never strands), progress ignored. Undecodable frames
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
                            // A stage frame: the membership did not move.
                            Ok(OperationEvent::Progress { .. }) => {}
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
        OperationKind::RestartCrashed => "batch revive",
        OperationKind::Pin => "pin",
    }
}

/// One section — the dialog's rendering of one registry entry. The
/// facts are the entry's own (the id, the verb word, the affected
/// set); the face is the section's OWN throbber, rolled at the
/// section's birth (the dialog's one roll per operation), and `still`
/// is the freeze: `None` while the walk runs, `Some(tick)` latching
/// the world tick the conclusion landed on — the frozen section keeps
/// its still glyph from that beat on.
struct Section {
    id: u64,
    verb: String,
    targets: Vec<ProcessName>,
    face: &'static Spinner,
    still: Option<usize>,
}

impl Section {
    /// The section from the entry: live, the face freshly rolled.
    fn from_entry(entry: &OperationView, glyphs: &'static Glyphs) -> Self {
        Self {
            id: entry.id,
            verb: verb_word(entry.kind).to_string(),
            targets: entry.targets.clone(),
            face: throb::roll(glyphs.spinners),
            still: None,
        }
    }

    /// Whether the walk still runs — the section animates while it
    /// does, and the pulse law arms while the registry holds anything.
    fn is_live(&self) -> bool {
        self.still.is_none()
    }

    /// The heading line: the section's glyph riding first — a live
    /// section turns by the world's shared tick, a frozen one keeps
    /// its latched still — in the face's own color for the beat (a
    /// themed face colors its glyph; the plain cycle rides bare, the
    /// dialog title's exact law), the verb and the affected set bare
    /// beside it.
    fn heading(&self, tick: usize) -> Line<'static> {
        let beat = self.still.unwrap_or(tick);
        let glyph = throb::glyph(self.face.glyphs, beat);
        let mut spans = Vec::with_capacity(2);
        match self.face.color(beat) {
            Some(color) => spans.push(Span::styled(
                glyph.to_string(),
                Style::new().fg(progress::glass_color(color)),
            )),
            None => spans.push(Span::raw(glyph.to_string())),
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
/// walk runs, stilling when it concludes — the frozen section keeps
/// its still glyph); the progress dialog's own tree rows sit beneath:
/// roots = the operation's affected set, the closure nested from the
/// snapshot's dep edges, the rows' states tracking the hub frame by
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
/// freezes at its terminal face and STAYS — the server removes the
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
    rows: Vec<Line<'static>>,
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
            glass: None,
        }
    }

    /// A registration's section: appended live, its own face rolled
    /// at the birth.
    pub(super) fn append(&mut self, entry: &OperationView, glyphs: &'static Glyphs) {
        self.sections.push(Section::from_entry(entry, glyphs));
    }

    /// The conclusion: the section freezes at the tick the stroke
    /// landed on — the still glyph latched from that beat on. An id
    /// the dialog never met (a stale seed's race) is a no-op.
    pub(super) fn freeze(&mut self, id: u64, tick: usize) {
        if let Some(section) = self
            .sections
            .iter_mut()
            .find(|section| section.id == id && section.is_live())
        {
            section.still = Some(tick);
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
    ) {
        // The sections' bodies: heading + tree rows per operation —
        // the progress dialog's own composer per section (the
        // machinery law), the rows throb-bounding with the section's
        // life (a frozen section rests its rows at 0, its glyph
        // speaking the still).
        let groups: Vec<Vec<Line<'static>>> = self
            .sections
            .iter()
            .map(|section| {
                let mut lines = vec![section.heading(tick)];
                lines.extend(progress::rows(
                    summaries,
                    &section.targets,
                    progress::shape_for(&section.verb, summaries, &section.targets),
                    // The rows throb in step with the headings — the
                    // world tick walking the in-flight rows' two
                    // frames — and rest where the section froze.
                    &progress::Face {
                        glyphs,
                        throb: if section.is_live() { tick } else { 0 },
                    },
                ));
                lines
            })
            .collect();
        let lines_width = groups
            .iter()
            .flat_map(|group| group.iter())
            .map(|line| line.width())
            .max()
            .unwrap_or(0) as u16;
        let title = Line::from(" operations ");
        let hint = progress::esc_hint();
        let width = lines_width
            .saturating_add(2) // borders — no highlight gutter, no cursor
            .max(title.width() as u16 + 2)
            .max(hint.width() as u16 + 2)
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
        // border glyphs quiet, the headings' prose and the close
        // hint's faces untouched.
        dim_border(frame.buffer_mut(), glass);
    }
}

#[cfg(test)]
mod tests {
    use super::FeedWake;
    use super::OperationView;
    use super::OperationsFeed;
    use crate::error::client::ClientError;
    use crate::rpc::sse::SseEvent;

    /// The registry entry's JSON, exactly as the daemon writes it —
    /// a restart over `api`, the stage-less registered instant.
    fn operation_json(id: u64) -> String {
        format!(
            r#"{{"id":{id},"kind":"restart","targets":["api"],"stage":null,"registered_at":"2026-01-01T00:00:00Z"}}"#
        )
    }

    fn sse(name: &str, data: &str) -> Result<SseEvent, ClientError> {
        Ok(SseEvent {
            name: String::from(name),
            data: String::from(data),
        })
    }

    fn feed(frames: Vec<Result<SseEvent, ClientError>>) -> OperationsFeed {
        OperationsFeed::new(Box::pin(tokio_stream::iter(frames)))
    }

    /// The entry behind the JSON — the parsed [`OperationView`] the
    /// wakes carry, so the pins compare facts not strings.
    fn view(id: u64) -> OperationView {
        serde_json::from_str(&operation_json(id)).expect("the fixture decodes")
    }

    /// THE SUMMARY DIALOG'S fixture: a registry entry over `api` —
    /// the section pins' stand-in (the feed's own JSON shape).
    fn entry(id: u64, kind: &str, targets: &[&str]) -> OperationView {
        let targets = targets
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(",");
        serde_json::from_str(&format!(
            r#"{{"id":{id},"kind":"{kind}","targets":[{targets}],"stage":null,"registered_at":"2026-01-01T00:00:00Z"}}"#
        ))
        .expect("the fixture decodes")
    }

    /// THE SEED-ON-CONNECT AND THE MEMBERSHIP'S WALK: the snapshot
    /// frame seeds the entries whole (an operation already running
    /// when the window boots seeds from frame one), a registration
    /// pushes, a conclusion removes, and the stream's end retires the
    /// arm — the wake the loop empties its mirror on.
    #[tokio::test]
    async fn the_snapshot_seeds_the_entries_and_the_changes_walk_them() {
        let mut operations = feed(vec![
            sse(
                "operations-snapshot",
                &format!("[{},{}]", operation_json(1), operation_json(2)),
            ),
            sse(
                "operations",
                &format!(
                    r#"{{"type":"registered","operation":{}}}"#,
                    operation_json(3)
                ),
            ),
            sse(
                "operations",
                r#"{"type":"concluded","id":1,"terminal":{"success":{"restart":{"name":"api","attempt":2}}}}"#,
            ),
        ]);

        assert_eq!(
            operations.wait().await,
            FeedWake::Seeded {
                entries: vec![view(1), view(2)],
                opened: true,
            },
            "the seed is the snapshot's whole list — the session's opening"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Registered {
                entry: view(3),
                opened: false,
            },
            "a registration pushes — the same session's face"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Concluded {
                id: 1,
                terminal: crate::wire::WalkProgress::Success(crate::wire::WalkReceipt::Restart(
                    crate::wire::RestartResponse {
                        name: crate::entity::ProcessName::new("api"),
                        attempt: 2,
                    }
                )),
            },
            "a conclusion removes the entry, the terminal riding whole"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Ended,
            "the stream's end retires the arm"
        );
    }

    /// A STAGE FRAME MOVES NOTHING AND A LYING FRAME STRANDS
    /// NOTHING: two progress frames and an undecodable frame between
    /// the seed and the next true change produce NO wake of their
    /// own — the next fact the loop hears is the registration's.
    /// A conclusion for an already-forgotten id removes nothing —
    /// the mirror never strands. And the registry risen from empty
    /// AGAIN opens a NEW session — the walk-face's second roll.
    #[tokio::test]
    async fn a_progress_frame_moves_nothing_and_a_lying_frame_strands_nothing() {
        let mut operations = feed(vec![
            sse("operations-snapshot", &format!("[{}]", operation_json(1))),
            sse(
                "operations",
                r#"{"type":"progress","id":1,"stage":"waiting-kill"}"#,
            ),
            sse(
                "operations",
                r#"{"type":"progress","id":1,"stage":"waiting-spawn"}"#,
            ),
            sse("operations", "{not json"),
            sse(
                "operations",
                &format!(
                    r#"{{"type":"registered","operation":{}}}"#,
                    operation_json(2)
                ),
            ),
            sse(
                "operations",
                r#"{"type":"concluded","id":99,"terminal":{"failure":{"node":"api","reason":"the check lied"}}}"#,
            ),
            // The registry EMPTIES for real — both entries conclude —
            // so the next registration rises from empty: the second
            // session's opening, the walk-face's second roll.
            sse(
                "operations",
                r#"{"type":"concluded","id":1,"terminal":{"success":{"restart":{"name":"api","attempt":1}}}}"#,
            ),
            sse(
                "operations",
                r#"{"type":"concluded","id":2,"terminal":{"success":{"restart":{"name":"api","attempt":2}}}}"#,
            ),
            sse(
                "operations",
                &format!(
                    r#"{{"type":"registered","operation":{}}}"#,
                    operation_json(3)
                ),
            ),
        ]);

        assert_eq!(
            operations.wait().await,
            FeedWake::Seeded {
                entries: vec![view(1)],
                opened: true,
            },
            "the seed"
        );
        // The two stage frames and the lie are consumed INSIDE this
        // wait: the next wake is the registration's fact, not a
        // stage echo.
        assert_eq!(
            operations.wait().await,
            FeedWake::Registered {
                entry: view(2),
                opened: false,
            },
            "progress wakes nothing; a lying frame is warned and skipped"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Concluded {
                id: 99,
                terminal: crate::wire::WalkProgress::Failure {
                    node: crate::entity::ProcessName::new("api"),
                    reason: String::from("the check lied"),
                },
            },
            "the forgotten id's conclusion removes nothing, the verdict riding"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Concluded {
                id: 1,
                terminal: crate::wire::WalkProgress::Success(crate::wire::WalkReceipt::Restart(
                    crate::wire::RestartResponse {
                        name: crate::entity::ProcessName::new("api"),
                        attempt: 1,
                    }
                )),
            },
            "a real conclusion removes its entry"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Concluded {
                id: 2,
                terminal: crate::wire::WalkProgress::Success(crate::wire::WalkReceipt::Restart(
                    crate::wire::RestartResponse {
                        name: crate::entity::ProcessName::new("api"),
                        attempt: 2,
                    }
                )),
            },
            "the registry empties — the session retires"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Registered {
                entry: view(3),
                opened: true,
            },
            "the registry risen from empty again — a NEW session opens"
        );
    }

    /// AN EMPTY SEED OPENS NOTHING: the snapshot's empty list plants
    /// the mirror at empty with no session behind it — the boundary
    /// stays shut, the walk-face unrolled. The FIRST registration
    /// onto that empty registry is the opening the arm re-rolls on.
    #[tokio::test]
    async fn an_empty_seed_opens_nothing_and_the_first_registration_opens() {
        let mut operations = feed(vec![
            sse("operations-snapshot", "[]"),
            sse(
                "operations",
                &format!(
                    r#"{{"type":"registered","operation":{}}}"#,
                    operation_json(1)
                ),
            ),
        ]);

        assert_eq!(
            operations.wait().await,
            FeedWake::Seeded {
                entries: Vec::new(),
                opened: false,
            },
            "the empty registry seeds no session"
        );
        assert_eq!(
            operations.wait().await,
            FeedWake::Registered {
                entry: view(1),
                opened: true,
            },
            "the first registration opens the session"
        );
    }

    // ==== THE OPERATION SUMMARY DIALOG'S PINS ====

    use super::Summary;
    use crate::cli::glyphs::Glyphs;
    use crate::entity::State;
    use crate::tui::progress;
    use crate::wire::ProcessSummary;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    /// A summary fixture: one process, its state, its dep edges —
    /// the rows' world.
    fn proc(name: &str, state: State, deps: &[&str]) -> ProcessSummary {
        ProcessSummary {
            name: crate::entity::ProcessName::new(name),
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
            default_pin_preset: crate::entity::PresetName::new("default"),
            default_dep_preset: crate::entity::PresetName::new("default"),
            presets: vec![crate::entity::PresetName::new("default")],
            depends_on: deps
                .iter()
                .map(|dep| crate::entity::ProcessName::new(*dep))
                .collect(),
            cwd: None,
        }
    }

    /// The summary painted whole onto a test glass — the screen text
    /// row by row, the pins' reading.
    fn paint(summary: &mut Summary, summaries: &[ProcessSummary], tick: usize) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
        let frame = terminal
            .draw(|frame| summary.render(frame, frame.area(), summaries, &Glyphs::ASCII, tick))
            .expect("the summary paints");
        let screen = frame.buffer;
        (0..24usize)
            .map(|y| {
                (0..80usize)
                    .map(|x| screen[(x as u16, y as u16)].symbol())
                    .collect::<String>()
            })
            .collect()
    }

    /// THE SEED: one live section per entry — the id, the verb word
    /// (the local dialog's own words), the affected set — and the
    /// EMPTY seed builds none (the refusal never reaches the glass).
    #[test]
    fn the_seed_builds_one_live_section_per_entry() {
        let summary = Summary::seed(
            &[entry(1, "restart", &["api"]), entry(2, "pin", &["api"])],
            &Glyphs::ASCII,
        );
        assert_eq!(summary.sections.len(), 2, "one section per operation");
        assert_eq!(summary.sections[0].id, 1);
        assert_eq!(summary.sections[0].verb, "restart");
        assert_eq!(summary.sections[0].targets.len(), 1);
        assert_eq!(summary.sections[1].verb, "pin", "the local dialog's word");
        assert!(
            summary.sections.iter().all(|section| section.is_live()),
            "a seeded section is live"
        );
        assert!(
            Summary::seed(&[], &Glyphs::ASCII).sections.is_empty(),
            "the empty registry seeds no sections"
        );
    }

    /// THE HEADING LAW: the section's glyph rides first — the plain
    /// cycle's stroke for the world tick, bare (the plain face wears
    /// no color), the verb and the affected set bare beside it — and
    /// the glyph TURNS with the tick (the same cadence).
    #[test]
    fn the_heading_speaks_the_glyph_and_the_verb() {
        let summary = Summary::seed(&[entry(1, "restart", &["api", "web"])], &Glyphs::ASCII);
        let section = &summary.sections[0];

        let heading = section.heading(0);
        assert_eq!(
            heading.spans[0].content,
            crate::cli::throb::glyph(crate::cli::throb::CYCLE, 0),
            "the face's first stroke at tick 0"
        );
        assert_eq!(
            heading.spans[0].style.fg, None,
            "the plain cycle rides bare"
        );
        assert_eq!(
            heading.spans[1].content, " restart · api, web ",
            "the verb and the affected set, the local dialog's own words"
        );

        let turned = section.heading(1);
        assert_eq!(
            turned.spans[0].content,
            crate::cli::throb::glyph(crate::cli::throb::CYCLE, 1),
            "the glyph turns by the world's shared tick"
        );
    }

    /// THE FREEZE LATCHES THE STILL GLYPH: the section keeps the
    /// tick the stroke landed on — a later world tick moves nothing —
    /// and a conclusion for an id the dialog never met is a no-op.
    #[test]
    fn the_conclusion_latches_the_still_glyph() {
        let mut summary = Summary::seed(&[entry(1, "restart", &["api"])], &Glyphs::ASCII);
        summary.freeze(1, 7);

        let still = summary.sections[0].heading(9);
        assert_eq!(
            still.spans[0].content,
            crate::cli::throb::glyph(crate::cli::throb::CYCLE, 7),
            "the still glyph is tick 7's, latched"
        );
        assert!(
            !summary.sections[0].is_live(),
            "the frozen section no longer animates"
        );

        summary.freeze(99, 3);
        assert_eq!(
            summary.sections[0].heading(9).spans[0].content,
            crate::cli::throb::glyph(crate::cli::throb::CYCLE, 7),
            "an unmet id's conclusion freezes nothing"
        );
    }

    /// THE SEPARATOR: exactly one rule-fill line between two
    /// adjacent sections — never before the first, never after the
    /// last — and none over a single section. Each operation reads
    /// as one distinct block; two adjacent operations never blur.
    #[test]
    fn the_separator_splits_adjacent_sections_and_nothing_else() {
        let world = [
            proc("api", State::Alive, &[]),
            proc("web", State::Alive, &[]),
        ];
        let mut summary = Summary::seed(
            &[entry(1, "restart", &["api"]), entry(2, "restart", &["web"])],
            &Glyphs::ASCII,
        );
        let screen = paint(&mut summary, &world, 0);

        let filled: Vec<usize> = screen
            .iter()
            .enumerate()
            .filter(|(_, row)| row.contains("════"))
            .map(|(y, _)| y)
            .collect();
        assert_eq!(filled.len(), 1, "exactly one separator line: {screen:?}");

        // The separator sits BETWEEN the headings — the api heading
        // above it, the web heading below.
        let api_row = screen
            .iter()
            .position(|row| row.contains(" restart · api "))
            .expect("the api section's heading");
        let web_row = screen
            .iter()
            .position(|row| row.contains(" restart · web "))
            .expect("the web section's heading");
        assert!(
            api_row < filled[0] && filled[0] < web_row,
            "the separator splits the blocks: api at {api_row}, rule at {}, web at {web_row}",
            filled[0]
        );

        // A single section carries no separator at all.
        let mut alone = Summary::seed(&[entry(1, "restart", &["api"])], &Glyphs::ASCII);
        let screen = paint(&mut alone, &world, 0);
        assert!(
            screen.iter().all(|row| !row.contains("════")),
            "one section, no rule between"
        );
    }

    /// THE ROWS ARE THE PROGRESS DIALOG'S OWN TREE: a section's body
    /// is the dialog's own composer — roots = the affected set, the
    /// closure nested from the snapshot's dep edges (dep edges among
    /// the affected set render the hierarchy; a cast that is only
    /// roots stays flat, the familiar shape law) — so a foreign
    /// operation renders exactly as the local one.
    #[test]
    fn the_rows_are_the_progress_dialogs_own_tree() {
        let world = [
            proc("api", State::Alive, &["db"]),
            proc("db", State::Idle, &[]),
        ];
        // The affected set carries BOTH names — the dep edge among
        // them renders the hierarchy (the tree shape).
        let mut summary = Summary::seed(&[entry(1, "restart", &["api", "db"])], &Glyphs::ASCII);
        let screen = paint(&mut summary, &world, 0);

        // The root row speaks the summary_row vocabulary; the dep
        // nests INDENTED beneath it.
        let api_row = screen
            .iter()
            .find(|row| row.contains("api · alive"))
            .expect("the root row");
        assert!(api_row.contains("api"), "the root speaks: {api_row:?}");
        let db_row = screen
            .iter()
            .find(|row| row.contains("◌ db · idle"))
            .expect("the nested dep row");
        assert!(
            db_row.contains("  ◌ db · idle"),
            "the closure nests: {db_row:?}"
        );

        // And the body IS the dialog's composer, line for line.
        let roots = &[
            crate::entity::ProcessName::new("api"),
            crate::entity::ProcessName::new("db"),
        ];
        let expected = progress::rows(
            &world,
            roots,
            progress::shape_for("restart", &world, roots),
            &progress::Face {
                glyphs: &Glyphs::ASCII,
                throb: 0,
            },
        );
        let expected_words: Vec<String> = expected
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect();
        for word in &expected_words {
            assert!(
                screen.iter().any(|row| row.contains(word.as_str())),
                "the dialog's own row rides the glass: {word:?}"
            );
        }

        // A cast that is only roots stays FLAT — the familiar shape
        // law: the restarted rite's single name renders no deps.
        let mut flat = Summary::seed(&[entry(2, "restart", &["web"])], &Glyphs::ASCII);
        let wide = [
            proc("api", State::Alive, &["db"]),
            proc("db", State::Idle, &[]),
            proc("web", State::Alive, &[]),
        ];
        let screen = paint(&mut flat, &wide, 0);
        assert!(
            screen.iter().all(|row| !row.contains("db")),
            "the bystander dep is never cast"
        );
    }

    /// A REGISTRATION GROWS THE GLASS: the appended section arrives
    /// live, its own face rolled — sections appear as operations
    /// register.
    #[test]
    fn append_grows_the_glass_with_a_fresh_live_section() {
        let mut summary = Summary::seed(&[entry(1, "restart", &["api"])], &Glyphs::ASCII);
        summary.append(&entry(2, "restart", &["web"]), &Glyphs::ASCII);
        assert_eq!(summary.sections.len(), 2);
        assert_eq!(summary.sections[1].id, 2);
        assert!(summary.sections[1].is_live(), "the arrival is live");
    }
}
