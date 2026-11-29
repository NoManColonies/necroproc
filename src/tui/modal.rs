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
//! modal has no cursor: up/down/enter no-op while it is up.
//!
//! A modal is a SNAPSHOT taken at open: the names, the rows already
//! built from them, and the cursor. The list cannot shift under the
//! cursor — summaries re-sync behind the glass while the modal is up,
//! and the modal answers from what it opened with. Enter indexes this
//! snapshot, never the live truth; the daemon's state changes still
//! reach the operator through the strip once the modal closes. The log
//! modal is the one LIVE modal — it holds the ring itself and repaints
//! from it every frame (no cursor to protect, and a frozen diary
//! would not be a tail).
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

use super::monitor::state_style;
use super::tail_rows;
use crate::cli::glyphs::Glyphs;
use crate::entity::PresetName;
use crate::entity::ProcessName;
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
/// tail that keeps moving.
pub(super) struct Kind {
    title: String,
    payloads: Vec<Payload>,
    rows: Vec<Line<'static>>,
    cursor: usize,
    /// The log modal's live source. `None` on the chooser modals.
    ring: Option<RingTee>,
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
    /// No payloads, no cursor: up/down/enter no-op while it is up.
    pub(super) fn logs(ring: RingTee) -> Self {
        let capacity = ring.capacity();
        Self {
            title: format!(" logging (capacity {capacity}) "),
            payloads: Vec::new(),
            rows: Vec::new(),
            cursor: 0,
            ring: Some(ring),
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

    /// Paint the modal onto the frame. The choosers: a Clear wipes
    /// the centered rectangle (the overlay owns its glass, not a
    /// composite), then the bordered list with the cursor marked by a
    /// yellow `>` in the gutter (the rows' own styles untouched). The
    /// box fits whichever is wider: the rows (highlight gutter +
    /// borders) or the title (which draws inside the top border and
    /// clips otherwise). The log modal: a NEAR-FULL centered glass
    /// (21.5's ~90% ruling — the diary deserves the room a chooser
    /// never needed), the ring's tail as today's pane rendered it,
    /// newest at the bottom, live.
    pub(super) fn render(&self, frame: &mut Frame, area: Rect) {
        match &self.ring {
            Some(ring) => self.render_logs(ring, frame, area),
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
    /// same title the phase-14 pane wore, the ring's tail exactly as
    /// `tail_rows` has always wrapped it (newest at the bottom,
    /// severity styled at render). LIVE: `ring.lines()` is the
    /// frame's own read, so the diary moves under the glass the way
    /// it moved under the pane.
    fn render_logs(&self, ring: &RingTee, frame: &mut Frame, area: Rect) {
        let width = area.width * 9 / 10;
        let height = area.height * 9 / 10;
        let glass = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        };

        frame.render_widget(Clear, glass);
        let lines = ring.lines();
        let view = glass.height.saturating_sub(2) as usize;
        let width = glass.width.saturating_sub(2);
        let body = tail_rows(&lines, view, width);
        let pane = Paragraph::new(body).block(
            Block::default()
                .borders(Borders::ALL)
                .title(self.title.as_str()),
        );
        frame.render_widget(pane, glass);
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
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;
    use ratatui::style::Modifier;
    use ratatui::text::Line;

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
        let kind = Kind::presets(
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

    /// The log modal's glass (21.5's ruling): NEAR-FULL CENTERED —
    /// ~90% of the window (72×21 of 80×24 at integer math), the
    /// ` logging (capacity N) ` title the phase-14 pane wore riding
    /// the top border, and the world outside the glass untouched (the
    /// strip row still shows above it).
    #[test]
    fn the_log_modal_glass_is_nearly_the_whole_window_and_centered() {
        let kind = Kind::logs(RingTee::new(8));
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
