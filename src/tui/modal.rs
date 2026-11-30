//! The modals (§13, phase 18, as ruled): the process dropdown (Tab —
//! the `o` alias retired) and the preset picker (`space`, 21.3's
//! remap) as centered list overlays, each TOGGLING — the opening
//! key's second press closes its own modal; Esc closes either. The
//! dropdown is the horde table as a modal —
//! the state icon from the glyph theme (13.3; no emoji anywhere in the
//! crate), colored by the strip's own state palette, the pin glyph
//! (blue, the status tree's pin role) when pinned, the active preset —
//! and Enter switches the monitored process,
//! which is instant by §13's fan-out law (every parser is already warm,
//! so the pane re-renders with no connection and no snapshot wait). The
//! picker lists the monitored process's presets from the `/processes`
//! snapshot; choosing one issues `POST /pin` — the pin API IS the
//! preset-selection API (§11), so the choice pins as a root (or swaps,
//! phase 20's craft) by plain pin semantics. 21.5 joins the logging
//! dialog (`d` — the letter's `L` retired unshipped): the ring's tail
//! as a NEAR-FULL centered overlay, LIVE — the phase-14 fixed pane
//! retired and this modal is the ring's only render site now.
//!
//! The arrows are a carousel: Up past the first row wraps to the last,
//! Down past the last to the first — a direction, not a wall. The log
//! modal has no cursor — Enter no-ops while it is up — but its arrows
//! scroll (22.1): the diary's seat walks the ring's wrapped grid a row
//! at a time, end-anchored, so the window's content stands still while
//! the tail moves beneath it; `G`/End release the seat and PgUp/PgDn
//! ride a glassful per press. The wheel is the diary's while its glass
//! is up, the pane's otherwise.
//!
//! A modal is a SNAPSHOT taken at open: the names, the rows already
//! built from them, and the cursor. The list cannot shift under the
//! cursor — summaries re-sync behind the glass while the modal is up,
//! and the modal answers from what it opened with. Enter indexes this
//! snapshot, never the live truth; the daemon's state changes still
//! reach the operator through the strip once the modal closes. The log
//! modal is the one LIVE modal — it holds the ring itself and repaints
//! from it every frame (no cursor to protect, and a frozen diary
//! would not be a tail) — though a DETACHED seat (22.1) holds its
//! content still: the pin, not a snapshot.
//!
//! The key mechanics live in the window loop ([`super`]): a modal owns
//! every keypress but ctrl-c — arrows move, Enter acts, Esc closes —
//! and while one is up the world keeps spinning underneath (the
//! deferred-render law paints it around the overlay).

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Block;
use ratatui::widgets::Borders;
use ratatui::widgets::Clear;
use ratatui::widgets::List;
use ratatui::widgets::ListState;
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use ratatui::style::Color;

use super::diary_rows;
use super::monitor::state_style;
use super::tail_rows;
use super::wrap_chunks;
use crate::cli::glyphs::Glyphs;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::util::logging::LogLine;
use crate::util::logging::RingTee;
use crate::wire::ProcessSummary;

/// What Enter acts on, index-aligned with the modal's rows: switch the
/// monitored process, or pin the monitored process with this preset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Payload {
    Process(ProcessName),
    Preset(PresetName),
}

/// A modal on the glass: its title (built at open), the actions its
/// rows carry, the rows themselves, and the cursor — except the log
/// modal (21.5), which is LIVE: it holds the ring itself and renders
/// from it every frame, no cursor, no snapshot. The chooser modals
/// are snapshots (§13's law: the list cannot shift under the cursor);
/// the log modal has no cursor to protect and its whole point is the
/// tail that keeps moving. Since 22.1 it also carries the scroll
/// SEAT ([`Diary`]): detached, the window's content is pinned while
/// the tail moves beneath it — the pin, not a snapshot.
pub(super) struct Kind {
    title: String,
    payloads: Vec<Payload>,
    rows: Vec<Line<'static>>,
    cursor: usize,
    /// The log modal's live source and scroll seat. `None` on the
    /// chooser modals.
    ring: Option<Diary>,
}

/// The log modal's live source and its scrollback seat (22.1): the
/// ring itself, plus the END-ANCHORED scroll offset — wrapped rows
/// measured BACK from the live edge, so 0 is the live tail and every
/// older row is one step further from home. The anchor is what makes
/// the pin: lines landing at the tail add rows BELOW the detached
/// window, so the offset grows by exactly those rows (reconciled
/// against [`Diary::seen`] at each render) and the window's content
/// stands still. `view` remembers the last settled glass height —
/// the PgUp/PgDn step.
struct Diary {
    tee: RingTee,
    offset: usize,
    seen: usize,
    view: usize,
}

impl Kind {
    /// The §13 dropdown: every configured process in the server's own
    /// order (§11 sorts by name), cursor opening on the monitored
    /// process. `None` with an empty catalog — the key is unmapped when
    /// there is nothing to choose, like `z` with nothing to freeze.
    pub(super) fn processes(
        summaries: &[ProcessSummary],
        chosen: Option<&ProcessName>,
        glyphs: &Glyphs,
    ) -> Option<Self> {
        if summaries.is_empty() {
            return None;
        }
        let cursor = chosen
            .and_then(|chosen| summaries.iter().position(|summary| &summary.name == chosen))
            .unwrap_or(0);
        Some(Self {
            title: format!(
                " processes · {} ",
                chosen
                    .map(|name| name.to_string())
                    .unwrap_or_else(|| "none".into()),
            ),
            payloads: summaries
                .iter()
                .map(|summary| Payload::Process(summary.name.clone()))
                .collect(),
            rows: process_rows(summaries, glyphs),
            cursor,
            ring: None,
        })
    }

    /// The §13 picker: the monitored process's presets (from the
    /// `/processes` snapshot), cursor opening on the currently active
    /// preset — Enter on a fresh open is an idempotent re-pin, never an
    /// accidental swap. `None` with no chosen process or an empty
    /// catalog (normalize guarantees at least one preset, so the empty
    /// catalog is belt-and-suspenders).
    pub(super) fn presets(
        presets: &[PresetName],
        active: Option<&PresetName>,
        chosen: Option<&ProcessName>,
    ) -> Option<Self> {
        if presets.is_empty() {
            return None;
        }
        let cursor = active
            .and_then(|active| presets.iter().position(|preset| preset == active))
            .unwrap_or(0);
        Some(Self {
            title: format!(
                " presets · {} ",
                chosen
                    .map(|name| name.to_string())
                    .unwrap_or_else(|| "none".into()),
            ),
            payloads: presets
                .iter()
                .map(|preset| Payload::Preset(preset.clone()))
                .collect(),
            rows: preset_rows(presets, active),
            cursor,
            ring: None,
        })
    }

    /// The §13 logging dialog (21.5 — the letter's `L` under its
    /// operator's key `d`): the ring's tail as a NEAR-FULL centered
    /// overlay, LIVE — the ring has recorded from TUI start and the
    /// modal repaints from it every frame (the redraw trigger rides
    /// unchanged), so lines that land while it is up appear without
    /// a reopen; only the phase-14 pane's render site moved here.
    /// No payloads, no cursor: Enter no-ops while it is up; the
    /// arrows and the wheel are its scroll seat (22.1), opening at
    /// the live tail.
    pub(super) fn logs(ring: RingTee) -> Self {
        let capacity = ring.capacity();
        Self {
            title: format!(" logging (capacity {capacity}) "),
            payloads: Vec::new(),
            rows: Vec::new(),
            cursor: 0,
            ring: Some(Diary {
                tee: ring,
                offset: 0,
                seen: 0,
                view: 0,
            }),
        }
    }

    /// What Enter would act on at the cursor: `None` only past the end
    /// of an empty modal, which cannot open.
    pub(super) fn selected(&self) -> Option<&Payload> {
        self.payloads.get(self.cursor)
    }

    /// Which modal this is — the toggle keys consult it: Tab toggles
    /// the dropdown, `space` the picker, `d` the log modal (each key's
    /// second press closes its own modal; the OTHER toggle keys are
    /// swallowed while one is up).
    pub(super) fn is_processes(&self) -> bool {
        matches!(self.payloads.first(), Some(Payload::Process(_)))
    }

    /// The picker's own toggle test — `space` closes only the picker.
    pub(super) fn is_presets(&self) -> bool {
        matches!(self.payloads.first(), Some(Payload::Preset(_)))
    }

    /// The log modal's own toggle test — `d` closes only the log
    /// modal, and the chooser keys (arrows, Enter, `space`, `Tab`)
    /// no-op while it is up: the diary is not a chooser.
    pub(super) fn is_logs(&self) -> bool {
        self.ring.is_some()
    }

    /// One row toward the top, wrapping past the first to the last.
    /// Empty modals never open, so the modulo is safe; the guard keeps
    /// it honest anyway.
    pub(super) fn up(&mut self) {
        let len = self.payloads.len();
        if len == 0 {
            return;
        }
        self.cursor = (self.cursor + len - 1) % len;
    }

    /// One row toward the bottom, wrapping past the last to the first.
    pub(super) fn down(&mut self) {
        let len = self.payloads.len();
        if len == 0 {
            return;
        }
        self.cursor = (self.cursor + 1) % len;
    }

    /// The diary's scroll seat (22.1): `rows` wrapped rows toward
    /// OLDER lines. The seat is END-ANCHORED — [`Diary::settle`] pins
    /// the window against the moving tail at every render — and the
    /// oldest-row clamp lands at that same settle, so over-scrolling
    /// past the retained depth costs nothing: the frame this key
    /// triggers seats the window on the first rows.
    pub(super) fn scroll_up(&mut self, rows: usize) {
        if let Some(diary) = self.ring.as_mut() {
            diary.offset += rows;
        }
    }

    /// Toward NEWER lines. The live edge clamps at 0 — the seat
    /// releases and the tail follows again.
    pub(super) fn scroll_down(&mut self, rows: usize) {
        if let Some(diary) = self.ring.as_mut() {
            diary.offset = diary.offset.saturating_sub(rows);
        }
    }

    /// One page toward the older lines: a glassful of rows — the last
    /// settled view height. The open frame settles before any key can
    /// arrive (the opening `d` draws at the loop's foot), so the
    /// remembered view is always the glass the operator is looking
    /// at; the `max` only keeps a degenerate zero-row glass from
    /// paging in no-ops.
    pub(super) fn page_up(&mut self) {
        let page = match self.ring.as_ref() {
            Some(diary) => diary.view.max(1),
            None => return,
        };
        self.scroll_up(page);
    }

    /// One page toward the newer lines — toward the live edge.
    pub(super) fn page_down(&mut self) {
        let page = match self.ring.as_ref() {
            Some(diary) => diary.view.max(1),
            None => return,
        };
        self.scroll_down(page);
    }

    /// `G`/End: release the seat. The offset returns to 0 and the
    /// tail follows again — the detach's undo, whatever the distance.
    pub(super) fn diary_live(&mut self) {
        if let Some(diary) = self.ring.as_mut() {
            diary.offset = 0;
        }
    }

    /// Paint the modal onto the frame. The choosers: a Clear wipes
    /// the centered rectangle (the overlay owns its glass, not a
    /// composite), then the bordered list with the cursor marked by a
    /// yellow `>` in the gutter (the rows' own styles untouched). The
    /// box fits whichever is wider: the rows (highlight gutter +
    /// borders) or the title (which draws inside the top border and
    /// clips otherwise). The log modal: a NEAR-FULL centered glass
    /// (21.5's ~90% ruling — the diary deserves the room a chooser
    /// never needed), rendered through its scroll seat — which is why
    /// the seat is mutable: the settle (the pin's reconciliation and
    /// both clamps) runs inside the render, the one site that always
    /// runs, so every frame seats the window on the ring's current
    /// truth.
    pub(super) fn render(&mut self, frame: &mut Frame, area: Rect) {
        match self.ring.as_mut() {
            Some(diary) => Self::render_diary(diary, &self.title, frame, area),
            None => self.render_list(frame, area),
        }
    }

    /// The choosers' glass: content-fit, centered, the yellow `>`
    /// cursor riding the gutter.
    fn render_list(&self, frame: &mut Frame, area: Rect) {
        let rows_width = self.rows.iter().map(|row| row.width()).max().unwrap_or(0) as u16;
        let width = (rows_width + 4) // highlight gutter + borders
            .max(self.title.width() as u16 + 2)
            .min(area.width);
        let height = (self.rows.len() as u16 + 2).min(area.height);
        let glass = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        };

        frame.render_widget(Clear, glass);
        let mut state = ListState::default().with_selected(Some(self.cursor));
        let list = List::new(self.rows.iter().cloned())
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(self.title.as_str()),
            )
            // The cursor's mark (the operator's ruling): a yellow `>`
            // in the gutter — the rows' own styles stand untouched, no
            // inverted bar. The symbol is a styled Line, so the color
            // rides the prefix alone; the space beside it stays bare
            // alignment.
            .highlight_symbol(Line::from(vec![
                Span::styled(">", Style::new().fg(Color::Yellow)),
                Span::raw(" "),
            ]));
        frame.render_stateful_widget(list, glass, &mut state);
    }

    /// The log modal's glass: ~90% of the window, centered (21.5's
    /// ruling) — the same Clear-then-block overlay discipline, the
    /// same title the phase-14 pane wore. Two seats: offset 0 renders
    /// the live tail exactly as `tail_rows` always has (newest at the
    /// bottom, whole lines, the watched event's tail concession); a
    /// DETACHED offset (22.1) reads a straight window out of the
    /// wrapped grid ([`diary_rows`]) — rows cut at the glass edges
    /// the way a pager cuts a page — and the title names the
    /// distance from home (`· ↑N`). The settle runs first: the pin's
    /// reconciliation and both clamps ride the render.
    fn render_diary(diary: &mut Diary, title: &str, frame: &mut Frame, area: Rect) {
        let width = area.width * 9 / 10;
        let height = area.height * 9 / 10;
        let glass = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        };

        frame.render_widget(Clear, glass);
        let view = glass.height.saturating_sub(2) as usize;
        let body_width = glass.width.saturating_sub(2);
        let lines = diary.settle(body_width, view);
        let body = if diary.offset == 0 {
            tail_rows(&lines, view, body_width)
        } else {
            let rows = diary_rows(&lines, body_width);
            let end = rows.len() - diary.offset;
            rows[end - view..end].to_vec()
        };
        // The detached seat names its distance from the live edge —
        // the operator's answer to "how far from home am I".
        let title = if diary.offset == 0 {
            title.to_owned()
        } else {
            format!("{} · ↑{} ", title.trim_end(), diary.offset)
        };
        let pane = Paragraph::new(body)
            .block(Block::default().borders(Borders::ALL).title(title.as_str()));
        frame.render_widget(pane, glass);
    }
}

impl Diary {
    /// Reconcile the scroll seat against the ring's CURRENT truth at
    /// the render width — THE END-ANCHOR PIN. The lines that landed
    /// since the last render add rows BELOW the detached window, so
    /// the offset grows by exactly those rows and the window's
    /// content stands still while the tail moves beneath it; at the
    /// live edge the bump is skipped (the tail follows anyway, and
    /// the ledger still advances so the NEXT detach pins from the
    /// fresh truth). The offset then clamps at both ends: 0, and the
    /// oldest retained row — fallen lines are gone, the window never
    /// climbs into the void, and a ring smaller than the glass has no
    /// scrollback at all. Returns the ring's snapshot for the render
    /// to wrap.
    fn settle(&mut self, width: u16, view: usize) -> Vec<LogLine> {
        let lines = self.tee.lines();
        let start = self.seen.min(lines.len());
        let landed: usize = lines[start..]
            .iter()
            .map(|line| wrap_chunks(&line.text, width).len())
            .sum();
        if self.offset > 0 {
            self.offset += landed;
        }
        self.seen = lines.len();
        self.view = view;
        let total: usize = lines
            .iter()
            .map(|line| wrap_chunks(&line.text, width).len())
            .sum();
        self.offset = self.offset.min(total.saturating_sub(view));
        lines
    }
}

/// The dropdown's rows — the horde table's own vocabulary: the state
/// icon from the glyph theme (13.3's `for_state` — the ASCII column's
/// `. ~ ^ + x # -`, the Nerd column's pictograms; no emoji anywhere in
/// the crate), colored by the STRIP's own state palette — the modal is
/// a compact chooser whose only state signal is this icon, and the
/// 13.4 icon-role detachment (a red heartbeat) presumes the state word
/// beside it, which a row does not carry. The pin glyph rides when
/// pinned, blue like the status tree's pin role, its own trailing blank
/// serving as the separator (13.3's spacing law); the active preset
/// trails dim. Pure, so the words stay unit-tested.
fn process_rows(summaries: &[ProcessSummary], glyphs: &Glyphs) -> Vec<Line<'static>> {
    summaries
        .iter()
        .map(|summary| {
            let mut spans = vec![
                Span::styled(
                    glyphs.for_state(summary.state).to_string(),
                    state_style(summary.state),
                ),
                Span::raw(summary.name.to_string()),
            ];
            if summary.pinned {
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    glyphs.pin.to_string(),
                    Style::new().fg(Color::Blue),
                ));
            }
            if let Some(preset) = &summary.active_preset {
                // The pin glyph's own trailing blank already separates
                // it from what follows (13.3's spacing law); the bare
                // name needs the full " · ".
                let separator = if summary.pinned { "· " } else { " · " };
                spans.push(Span::raw(separator));
                spans.push(Span::styled(
                    format!("preset {preset}"),
                    Style::new().add_modifier(Modifier::DIM),
                ));
            }
            Line::from(spans)
        })
        .collect()
}

/// The picker's rows: the preset names, the currently active one
/// carrying a dim `· active` marker — the one Enter would idempotently
/// re-pin, and the one a different choice would swap away from. Pure.
fn preset_rows(presets: &[PresetName], active: Option<&PresetName>) -> Vec<Line<'static>> {
    presets
        .iter()
        .map(|preset| {
            if Some(preset) == active {
                Line::from(vec![
                    Span::raw(preset.to_string()),
                    Span::styled(" · active", Style::new().add_modifier(Modifier::DIM)),
                ])
            } else {
                Line::raw(preset.to_string())
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;
    use ratatui::style::Modifier;
    use ratatui::text::Line;
    use tracing_subscriber::fmt::MakeWriter as _;

    use super::Kind;
    use super::Payload;
    use super::preset_rows;
    use super::process_rows;
    use crate::cli::glyphs::Glyphs;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::util::logging::RingTee;
    use crate::wire::ProcessSummary;

    /// The cursor's mark (the operator's ruling): a yellow `>` in the
    /// gutter, the rows' own styles untouched — and no cell of the
    /// modal inverts foreground/background.
    #[test]
    fn the_cursor_is_a_yellow_arrow_and_nothing_inverts() {
        let mut kind = Kind::presets(
            &[PresetName::new("chant"), PresetName::new("hum")],
            None,
            Some(&ProcessName::new("choir")),
        )
        .expect("the catalog opens");
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("the test terminal");
        let frame = terminal
            .draw(|frame| kind.render(frame, frame.area()))
            .expect("the modal renders");
        let screen = frame.buffer;

        // Exactly one cursor arrow, and it speaks yellow, bare of any
        // modifier.
        let arrows: Vec<(u16, u16)> = (0..screen.area.height)
            .flat_map(|y| (0..screen.area.width).map(move |x| (x, y)))
            .filter(|&(x, y)| screen[(x, y)].symbol() == ">")
            .collect();
        assert_eq!(arrows.len(), 1, "one cursor arrow: {arrows:?}");
        let (x, y) = arrows[0];
        let arrow = screen[(x, y)].style();
        assert_eq!(arrow.fg, Some(Color::Yellow));
        assert_eq!(arrow.add_modifier, Modifier::empty());

        // The rows keep their own styles: the cursor row's name wears
        // exactly what the sibling row's name wears (the gutter is two
        // cells, so the names open two cells past the arrow).
        let name_at = |row: u16| screen[(x + 2, row)].style();
        assert_eq!(name_at(y), name_at(y + 1));

        // Nothing anywhere inverts.
        for row in 0..screen.area.height {
            for col in 0..screen.area.width {
                assert!(
                    !screen[(col, row)]
                        .style()
                        .add_modifier
                        .contains(Modifier::REVERSED),
                    "no cell inverts at ({col}, {row})"
                );
            }
        }
    }

    fn summary(name: &str, state: State) -> ProcessSummary {
        ProcessSummary {
            name: ProcessName::new(name),
            state,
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

    fn name(line: &Line<'_>) -> String {
        line.spans
            .iter()
            .map(|span| span.content.to_string())
            .collect()
    }

    #[test]
    fn rows_speak_the_horde_letter_icon_name_pin_preset() {
        let mut alive = summary("api", State::Alive);
        alive.pinned = true;
        alive.active_preset = Some(PresetName::new("production"));
        let idle = summary("web", State::Idle);
        let rows = process_rows(&[alive, idle], &Glyphs::ASCII);

        // The ASCII column: `+ ` alive, `* ` pin — each glyph's own
        // trailing blank is the separator (13.3).
        assert_eq!(name(&rows[0]), "+ api * · preset production");
        assert_eq!(name(&rows[1]), ". web");
    }

    #[test]
    fn the_nerd_column_spells_the_same_rows_in_pictograms() {
        let mut alive = summary("api", State::Alive);
        alive.pinned = true;
        let rows = process_rows(&[alive], &Glyphs::NERD);

        let text = name(&rows[0]);
        assert!(
            text.contains(Glyphs::NERD.alive.trim_end()),
            "the alive heart_pulse rides: {text:?}"
        );
        assert!(
            text.contains(Glyphs::NERD.pin.trim_end()),
            "the thumbtack rides: {text:?}"
        );
        assert!(!text.contains('\u{1f4cc}'), "no emoji: {text:?}");
    }

    #[test]
    fn the_icon_takes_the_state_style_and_the_pin_its_blue() {
        let mut alive = summary("api", State::Alive);
        alive.pinned = true;
        alive.active_preset = Some(PresetName::new("production"));
        let rows = process_rows(&[alive], &Glyphs::ASCII);

        // The icon is colored by the strip's state palette (alive
        // speaks green — the modal agrees with the pane above it); the
        // pin glyph is blue (the status tree's pin role); the preset
        // fact is dim. The name carries no style — the modal is a
        // list, not a strip.
        assert_eq!(
            rows[0].spans[0].style.fg,
            Some(ratatui::style::Color::Green)
        );
        assert_eq!(rows[0].spans[3].style.fg, Some(ratatui::style::Color::Blue));
        assert_eq!(
            rows[0].spans[5].style.add_modifier,
            ratatui::style::Modifier::DIM
        );
        assert_eq!(rows[0].spans[1].style, ratatui::style::Style::new());
    }

    #[test]
    fn a_preset_catalog_marks_only_the_active_row() {
        let presets = vec![PresetName::new("chant"), PresetName::new("hum")];
        let rows = preset_rows(&presets, Some(&PresetName::new("hum")));

        assert_eq!(name(&rows[0]), "chant");
        assert_eq!(name(&rows[1]), "hum · active");
    }

    #[test]
    fn no_active_preset_marks_nothing() {
        let presets = vec![PresetName::new("chant")];
        let rows = preset_rows(&presets, None);

        assert_eq!(name(&rows[0]), "chant");
    }

    #[test]
    fn an_empty_catalog_never_opens() {
        let summaries: Vec<ProcessSummary> = Vec::new();
        assert!(Kind::processes(&summaries, None, &Glyphs::ASCII).is_none());
        assert!(Kind::presets(&[], None, None).is_none());
    }

    #[test]
    fn the_dropdown_opens_on_the_chosen_process() {
        let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
        let chosen = Some(ProcessName::new("web"));
        let kind = Kind::processes(&summaries, chosen.as_ref(), &Glyphs::ASCII).expect("opens");

        assert_eq!(kind.cursor, 1);
        assert_eq!(
            kind.selected(),
            Some(&Payload::Process(ProcessName::new("web")))
        );
        assert_eq!(kind.title, " processes · web ");
    }

    #[test]
    fn the_picker_opens_on_the_active_preset() {
        let presets = vec![PresetName::new("chant"), PresetName::new("hum")];
        let active = Some(PresetName::new("hum"));
        let kind = Kind::presets(&presets, active.as_ref(), Some(&ProcessName::new("choir")))
            .expect("opens");

        assert_eq!(kind.cursor, 1);
        assert_eq!(
            kind.selected(),
            Some(&Payload::Preset(PresetName::new("hum")))
        );
    }

    #[test]
    fn the_cursor_walks_and_clamps_at_both_ends() {
        let summaries = vec![
            summary("api", State::Idle),
            summary("web", State::Idle),
            summary("job", State::Idle),
        ];
        let mut kind = Kind::processes(&summaries, None, &Glyphs::ASCII).expect("opens");

        // The arrows are a carousel: past either end wraps around.
        kind.up(); // wraps: top → last
        assert_eq!(kind.cursor, 2);
        kind.down();
        kind.down();
        assert_eq!(kind.cursor, 1);
        kind.down(); // wraps: last → first
        assert_eq!(kind.cursor, 2);
        kind.down();
        kind.down();
        kind.down();
        assert_eq!(kind.cursor, 2);
        kind.up();
        kind.up();
        kind.up();
        assert_eq!(kind.cursor, 2);
    }

    #[test]
    fn a_one_row_modal_wraps_in_place() {
        let summaries = vec![summary("api", State::Idle)];
        let mut kind = Kind::processes(&summaries, None, &Glyphs::ASCII).expect("opens");

        kind.up();
        kind.down();
        kind.up();
        assert_eq!(kind.cursor, 0);
    }

    /// The log modal's kind facts (21.5): it is ITS OWN toggle target
    /// (`d`), and no chooser — no cursor for Enter to act on, no
    /// dropdown/picker identity for the other toggle keys to close.
    /// The loop's arrow arms route to the scroll seat (22.1), but the
    /// cursor methods themselves stay defensive no-ops on a
    /// cursorless kind.
    #[test]
    fn the_log_modal_is_a_kind_without_a_cursor() {
        let kind = Kind::logs(RingTee::new(8));
        assert!(kind.is_logs());
        assert!(!kind.is_processes());
        assert!(!kind.is_presets());
        assert!(kind.selected().is_none());
        // The carousel arms must no-op, not panic, on a cursorless kind.
        let mut kind = kind;
        kind.up();
        kind.down();
    }

    /// A whole-screen read of a TestBackend frame: one string per row,
    /// the loop the diary units compare their frames with. The title
    /// row (1) and the glass interior (2..21 of the 72×21 glass at
    /// (4,1)) are asserted separately — the title MOVES with the seat
    /// by design, the interior is where the pin law holds.
    fn rows_of(kind: &mut Kind, terminal: &mut Terminal<TestBackend>) -> Vec<String> {
        let frame = terminal
            .draw(|frame| kind.render(frame, frame.area()))
            .expect("the modal renders");
        let screen = &frame.buffer;
        (0..screen.area.height)
            .map(|y| {
                (0..screen.area.width)
                    .map(|x| screen[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect()
    }

    /// THE END-ANCHOR PIN (22.1): a detached window's content stands
    /// still while lines land beneath it — the offset grows by
    /// exactly the rows the new lines added, the glass body is
    /// unchanged, the newest line stays below the window, and `G`
    /// releases the seat back to the tail. Render-path proof via
    /// TestBackend: the frames are compared, never predicted.
    #[test]
    fn the_detached_diary_holds_its_content_while_lines_land() {
        let tee = RingTee::new(100);
        let mut kind = Kind::logs(tee.clone());
        {
            let mut writer = tee.make_writer();
            for i in 0..25 {
                writeln!(writer, "line {i:02}").expect("the ring accepts the line");
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

        // The open frame: the ledger advances to the ring's present
        // (25 lines seen) — from here the pin has something to hold.
        rows_of(&mut kind, &mut terminal);

        // Three rows up from the live edge — mid-ring, where the CLAMP
        // holds nothing: the pin alone must hold the window.
        kind.scroll_up(3);
        let pinned = rows_of(&mut kind, &mut terminal);
        assert!(
            pinned[1].contains("· ↑3 "),
            "the seat names its distance: {:?}",
            pinned[1]
        );

        // Five lines land while detached: the body holds, the seat's
        // distance grows by the rows they added (five one-row lines),
        // and the newest line stays below the window.
        {
            let mut writer = tee.make_writer();
            for i in 25..30 {
                writeln!(writer, "line {i:02}").expect("the ring accepts the line");
            }
        }
        let still = rows_of(&mut kind, &mut terminal);
        assert!(
            pinned[1].contains("· ↑3 ") && still[1].contains("· ↑8 "),
            "the seat grew by exactly the landed rows: {:?} → {:?}",
            pinned[1],
            still[1]
        );
        assert_eq!(
            &pinned[2..21] as &[String],
            &still[2..21],
            "the window's content stood still"
        );
        assert!(
            still[2..21].iter().all(|row| !row.contains("line 29")),
            "the newest line stayed below the window"
        );

        // `G` releases the seat: the tail returns and the newest line
        // surfaces without a reopen.
        kind.diary_live();
        let live = rows_of(&mut kind, &mut terminal);
        assert!(
            !live[1].contains("· ↑"),
            "the released seat wears no marker: {:?}",
            live[1]
        );
        assert!(
            live[2..21].iter().any(|row| row.contains("line 29")),
            "the live tail follows again"
        );
    }

    /// The seat clamps at BOTH ends: over-scrolling up seats the
    /// window on the first rows (the oldest line surfaces, the title
    /// names the whole retained depth), over-scrolling down releases
    /// to the live tail, and a down-scroll at the live edge stays
    /// there (saturating — no underflow, no wrap).
    #[test]
    fn the_diary_scroll_clamps_at_the_oldest_row_and_the_live_edge() {
        let tee = RingTee::new(100);
        let mut kind = Kind::logs(tee.clone());
        {
            let mut writer = tee.make_writer();
            for i in 0..30 {
                writeln!(writer, "row {i:02}").expect("the ring accepts the line");
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

        kind.scroll_up(1000);
        let top = rows_of(&mut kind, &mut terminal);
        assert!(
            top[2..21].iter().any(|row| row.contains("row 00")),
            "the oldest retained row is the window's top"
        );
        assert!(
            top[1].contains("· ↑11 "),
            "the clamp IS the retained depth: 30 rows − 19: {:?}",
            top[1]
        );

        kind.scroll_down(1000);
        let live = rows_of(&mut kind, &mut terminal);
        assert!(
            live[2..21].iter().any(|row| row.contains("row 29")),
            "the live edge seats on the newest line"
        );
        assert!(
            !live[1].contains("· ↑"),
            "the live edge wears no marker: {:?}",
            live[1]
        );

        kind.scroll_down(4);
        let steady = rows_of(&mut kind, &mut terminal);
        assert_eq!(&live[2..21] as &[String], &steady[2..21]);
        assert_eq!(live[1], steady[1]);
    }

    /// The page step is a glassful (the settled view), and the pin
    /// cooperates with the clamp: a page past the retained depth
    /// lands ON the clamp, scrolled distance holds across new lines,
    /// and a page down past the live edge saturates there.
    #[test]
    fn the_diary_pages_by_the_glass_and_titles_the_distance() {
        let tee = RingTee::new(100);
        let mut kind = Kind::logs(tee.clone());
        {
            let mut writer = tee.make_writer();
            for i in 0..30 {
                writeln!(writer, "row {i:02}").expect("the ring accepts the line");
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
        rows_of(&mut kind, &mut terminal); // the open frame: settles view = 19

        // One page: 19 rows demanded, but the retained depth is 11 —
        // the clamp seats the window on the first rows.
        kind.page_up();
        let paged = rows_of(&mut kind, &mut terminal);
        assert!(
            paged[1].contains("· ↑11 "),
            "a page past the depth lands on the clamp: {:?}",
            paged[1]
        );

        // Three rows down, then two lines land: the body holds and
        // the seat grows by exactly those rows (8 → 10).
        kind.scroll_down(3);
        let held = rows_of(&mut kind, &mut terminal);
        assert!(held[1].contains("· ↑8 "), "{:?}", held[1]);
        {
            let mut writer = tee.make_writer();
            writeln!(writer, "row 30").expect("the ring accepts the line");
            writeln!(writer, "row 31").expect("the ring accepts the line");
        }
        let still = rows_of(&mut kind, &mut terminal);
        assert_eq!(
            &held[2..21] as &[String],
            &still[2..21],
            "the pin holds a scrolled window too"
        );
        assert!(
            still[1].contains("· ↑10 "),
            "the seat grew by the landed rows: {:?}",
            still[1]
        );

        // A page down past the live edge saturates there.
        kind.page_down();
        let live = rows_of(&mut kind, &mut terminal);
        assert!(
            !live[1].contains("· ↑"),
            "the page down released the seat: {:?}",
            live[1]
        );
        assert!(
            live[2..21].iter().any(|row| row.contains("row 31")),
            "the live tail shows the newest line"
        );
    }

    /// The log modal's glass (21.5's ruling): NEAR-FULL CENTERED —
    /// ~90% of the window (72×21 of 80×24 at integer math), the
    /// ` logging (capacity N) ` title the phase-14 pane wore riding
    /// the top border, and the world outside the glass untouched (the
    /// strip row still shows above it).
    #[test]
    fn the_log_modal_glass_is_nearly_the_whole_window_and_centered() {
        let mut kind = Kind::logs(RingTee::new(8));
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
        let frame = terminal
            .draw(|frame| kind.render(frame, frame.area()))
            .expect("the modal renders");
        let screen = frame.buffer;

        // The title rides the top border row — the glass top is
        // (24 − 21) / 2 = 1 row down, the glass left (80 − 72) / 2 =
        // 4 columns in.
        assert_eq!(screen[(4, 1)].symbol(), "┌");
        assert_eq!(screen[(75, 1)].symbol(), "┐");
        let title: String = (5..75)
            .map(|x| screen[(x, 1)].symbol())
            .collect::<Vec<_>>()
            .join("");
        assert!(
            title.contains(" logging (capacity 8) "),
            "the pane's old title rides the modal: {title:?}"
        );
        // The world above the glass survives: the strip row is clear
        // of the overlay (nothing rendered there in this bare test).
        assert_eq!(screen[(40, 0)].symbol(), " ");
    }
}
