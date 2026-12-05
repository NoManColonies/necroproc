//! The modals' pure row builders: the dropdown's horde rows and the
//! picker's preset rows — words the choosers paint, unit-tested here.

use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;

use crate::cli::glyphs::Glyphs;
use crate::entity::PresetName;
use crate::tui::monitor::state_style;
use crate::wire::ProcessSummary;

/// The dropdown's rows — the horde table's own vocabulary: the state
/// icon from the glyph theme (`for_state` — the ASCII column's
/// `. ~ ^ + x # -`, the Nerd column's pictograms; no emoji anywhere in
/// the crate), colored by the STRIP's own state palette — the modal is
/// a compact chooser whose only state signal is this icon, and the
/// icon-role detachment (a red heartbeat) presumes the state word
/// beside it, which a row does not carry. The pin glyph rides when
/// pinned, blue like the status tree's pin role, its own trailing blank
/// serving as the separator (the palette's spacing law); the active preset
/// trails dim. Pure, so the words stay unit-tested.
pub(super) fn process_rows(summaries: &[ProcessSummary], glyphs: &Glyphs) -> Vec<Line<'static>> {
    summaries
        .iter()
        .map(|summary| {
            let mut spans = vec![
                Span::styled(
                    glyphs.for_state(summary.state.clone()).to_string(),
                    state_style(summary.state.clone()),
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
                // it from what follows (the palette's spacing law); the bare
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
pub(super) fn preset_rows(
    presets: &[PresetName],
    active: Option<&PresetName>,
) -> Vec<Line<'static>> {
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
