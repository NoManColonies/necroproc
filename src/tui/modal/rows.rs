//! The modals' pure row builders: the dropdown's horde rows, the
//! picker's preset rows, and the verb menu's state-aware items —
//! words the modals paint, unit-tested here.

use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;

use crate::cli::glyphs::Glyphs;
use crate::entity::PresetName;
use crate::entity::State;
use crate::tui::modal::MenuVerb;
use crate::tui::monitor::state_style;
use crate::tui::theme;
use crate::wire::PresetSummary;
use crate::wire::ProcessSummary;

/// The dropdown's rows — the horde table's own vocabulary: the state
/// glyph from the static set (`animated_glyph` — `● ◉ ○ ◌`, themeless;
/// no emoji anywhere in the crate), colored by the state's own style
/// (`state_style` — glyph and word agree, the crashed law), the
/// in-flight rows throbbing on `throb`. The modal
/// is a compact chooser whose only state signal is this glyph. The
/// pin glyph rides when pinned, blue like the status tree's pin role,
/// its own trailing blank serving as the separator (the palette's
/// spacing law); the active preset trails dim. Takes the SEARCHED
/// set by reference — the query's rows ([`crate::tui::search`]'s own
/// narrowing; the catalog's order kept). Pure, so the words
/// stay unit-tested.
pub(super) fn process_rows(
    summaries: &[&ProcessSummary],
    glyphs: &Glyphs,
    throb: usize,
) -> Vec<Line<'static>> {
    summaries
        .iter()
        .map(|summary| {
            let summary: &ProcessSummary = summary;
            let mut spans = vec![
                Span::styled(
                    crate::cli::glyphs::animated_glyph(&summary.state, throb).to_string(),
                    state_style(summary.state.clone()),
                ),
                Span::raw(summary.name.to_string()),
            ];
            if summary.pinned {
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    glyphs.pin.to_string(),
                    Style::new().fg(theme::pin()),
                ));
            }
            let mut has_tail = false;
            if let Some(preset) = &summary.active_preset {
                // The pin glyph's own trailing blank already separates
                // it from what follows (the palette's spacing law); the bare
                // name needs the full " · ".
                let separator = if summary.pinned { "· " } else { " · " };
                spans.push(Span::raw(separator));
                spans.push(Span::styled(
                    format!("[{preset}]"),
                    Style::new().add_modifier(Modifier::DIM),
                ));
                has_tail = true;
            }
            if summary.deferred {
                let separator = if summary.pinned && !has_tail {
                    "· "
                } else {
                    " · "
                };
                spans.push(Span::raw(separator));
                spans.push(Span::styled(
                    "deferred",
                    Style::new().add_modifier(Modifier::DIM),
                ));
            }
            Line::from(spans)
        })
        .collect()
}

/// The picker's rows: the preset names, the currently active one
/// carrying a dim `· active` marker — the one Enter would idempotently
/// re-pin, and the one a different choice would swap away from — and a
/// dim `· deferred` marker when the preset is deferred. Pure.
pub(super) fn preset_rows(
    presets: &[PresetSummary],
    active: Option<&PresetName>,
) -> Vec<Line<'static>> {
    presets
        .iter()
        .map(|preset| {
            let mut spans = vec![Span::raw(preset.name.to_string())];
            if Some(&preset.name) == active {
                spans.push(Span::styled(
                    " · active",
                    Style::new().add_modifier(Modifier::DIM),
                ));
            }
            if preset.deferred {
                spans.push(Span::styled(
                    " · deferred",
                    Style::new().add_modifier(Modifier::DIM),
                ));
            }
            Line::from(spans)
        })
        .collect()
}

/// The category selector's rows: `name · N` — the category's name,
/// then the member count dim beside it (the `· active` marker's own
/// face: the fact recedes, the name speaks). The count is the wire's
/// own truth (the members' length), read off the same summary the
/// payloads came from. Pure, so the words stay unit-tested.
pub(super) fn categories_rows(categories: &[crate::wire::CategorySummary]) -> Vec<Line<'static>> {
    categories
        .iter()
        .map(|summary| {
            Line::from(vec![
                Span::raw(summary.name.to_string()),
                Span::styled(
                    format!(" · {}", summary.members.len()),
                    Style::new().add_modifier(Modifier::DIM),
                ),
            ])
        })
        .collect()
}

/// The verb menu's rows, decided by the row's state and pin — the
/// pure verdict the menu opens with. The law: `view output` is ALWAYS
/// offered (read-only, works in every state); pin/unpin flips on the
/// pin bit (the at-rest pinless shapes — `Idle`, `Banished` — are
/// pin-only: the bit is false there, so the flip speaks `pin`, the
/// summon); `restart` where the daemon's gate would take the call
/// (a bounce when `Alive`/`Degraded`, a revive on the corpses);
/// `revive` — the GLOBAL batch rite — only on the corpses
/// (`Crashed`/`DepsFailed`). The six `*-ing` walk states see the view
/// ALONE: a walk in motion owns the process, and the menu never
/// offers what the state forbids. THE PRESETS ROW NEEDS A CHOICE: the
/// catalog rides in from the summary, the row pushed only at TWO OR
/// MORE presets — a chooser of one has nothing to choose, and the
/// menu never advertises what cannot work (the re-raise no-ops
/// behind the same law). Pure, so the verdict is unit-tested per
/// state.
pub(super) fn menu_items(
    state: &State,
    pinned: bool,
    presets: &[PresetSummary],
) -> Vec<(MenuVerb, &'static str)> {
    if state.is_in_flight() {
        // A walk in motion owns the process — the menu's per-state
        // verdict keeps its view-alone reduction (the rule's `space
        // presets` leg and the bare key stay always-on; the menu's
        // rows keep their own faces, item 27's precedent).
        return vec![(MenuVerb::View, "view output")];
    }
    let mut items = vec![(MenuVerb::View, "view output")];
    items.push(if pinned {
        (MenuVerb::Unpin, "unpin")
    } else {
        (MenuVerb::Pin, "pin")
    });
    // The presets row: every state's reachability — even a banished
    // row re-summons INTO a preset (the pin API IS the
    // preset-selection API), the daemon's own gate answering the
    // wire — but only where the catalog holds a choice (two or
    // more; the count is the gate).
    if presets.len() >= 2 {
        items.push((MenuVerb::Presets, "presets"));
    }
    if matches!(
        state,
        State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed
    ) {
        items.push((MenuVerb::Restart, "restart"));
        if matches!(state, State::Crashed(_) | State::DepsFailed) {
            items.push((MenuVerb::Revive, "revive"));
        }
    }
    items
}

/// The theme selector's rows: the roster names, the session's
/// current one carrying a dim ` · active` marker — the one Enter
/// would idempotently re-commit, and the one a different choice
/// would move away from (the preset picker's own marker law). Pure.
pub(super) fn theme_rows(names: &[&'static str], active: Option<&str>) -> Vec<Line<'static>> {
    names
        .iter()
        .map(|spoken| {
            let mut spans = vec![Span::raw(*spoken)];
            if Some(*spoken) == active {
                spans.push(Span::styled(
                    " · active",
                    Style::new().add_modifier(Modifier::DIM),
                ));
            }
            Line::from(spans)
        })
        .collect()
}

/// The menu's painted rows: the 1-based number shortcut riding each
/// label (the digit JUMPS the cursor — Enter dispatches), the digit
/// dim like every fact that is not the row's own word. Pure.
pub(super) fn menu_rows(items: &[(MenuVerb, &'static str)]) -> Vec<Line<'static>> {
    items
        .iter()
        .enumerate()
        .map(|(index, (_, label))| {
            Line::from(vec![
                Span::styled(
                    format!("{} ", index + 1),
                    Style::new().add_modifier(Modifier::DIM),
                ),
                Span::raw(*label),
            ])
        })
        .collect()
}
