use super::*;

use crate::tui::modal::rows::preset_rows;
use crate::tui::modal::rows::process_rows;

#[test]
fn rows_speak_the_horde_letter_icon_name_pin_preset() {
    let mut alive = summary("api", State::Alive);
    alive.pinned = true;
    alive.active_preset = Some(PresetName::new("production"));
    let idle = summary("web", State::Idle);
    let rows = process_rows(&[alive, idle], &Glyphs::ASCII);

    // The ASCII column: `+ ` alive, `* ` pin — each glyph's own
    // trailing blank is the separator.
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
