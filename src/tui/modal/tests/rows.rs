use super::*;

use crate::tui::modal::rows::preset_rows;
use crate::tui::modal::rows::process_rows;

#[test]
fn rows_speak_the_horde_letter_glyph_name_pin_preset() {
    let mut alive = summary("api", State::Alive);
    alive.pinned = true;
    alive.active_preset = Some(PresetName::new("production"));
    let idle = summary("web", State::Idle);
    let crashed = summary("corpse", State::Crashed(CrashReason::Exited(Some(1))));
    let rows = process_rows(&[alive, idle, crashed], &Glyphs::ASCII, 0);

    // The static set: `● ` alive, `◌ ` idle, `◉ ` crashed — and `* `
    // pin — each glyph's own trailing blank is the separator. The
    // theme column moves nothing.
    assert_eq!(name(&rows[0]), "● api * · preset production");
    assert_eq!(name(&rows[1]), "◌ web");
    assert_eq!(name(&rows[2]), "◉ corpse");
}

#[test]
fn the_pin_rides_under_both_theme_columns_alike() {
    let mut alive = summary("api", State::Alive);
    alive.pinned = true;
    let ascii = process_rows(&[alive.clone()], &Glyphs::ASCII, 0);
    let nerd = process_rows(&[alive], &Glyphs::NERD, 0);

    // The theme moves the PIN alone: the state glyph is the static
    // set's, whatever the column.
    assert!(
        name(&ascii[0]).starts_with("● api *"),
        "{:?}",
        name(&ascii[0])
    );
    assert!(
        name(&nerd[0]).contains(Glyphs::NERD.pin.trim_end()),
        "the thumbtack rides: {:?}",
        name(&nerd[0])
    );
    assert!(name(&nerd[0]).starts_with("● api"), "{:?}", name(&nerd[0]));
    assert!(
        !name(&nerd[0]).contains('\u{1f4cc}'),
        "no emoji: {:?}",
        name(&nerd[0])
    );
}

#[test]
fn the_icon_takes_the_state_style_and_the_pin_its_blue() {
    let mut alive = summary("api", State::Alive);
    alive.pinned = true;
    alive.active_preset = Some(PresetName::new("production"));
    let rows = process_rows(&[alive], &Glyphs::ASCII, 0);

    // The glyph is colored by the strip's state palette (alive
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
fn the_in_flight_rows_throb_and_the_settled_do_not() {
    let mut rising = summary("worker", State::Rising);
    rising.pid = Some(5);
    let alive = summary("api", State::Alive);

    // One pulse in: the in-flight row shows the beat frame while the
    // settled row keeps its disk.
    let rows = process_rows(&[rising.clone(), alive.clone()], &Glyphs::ASCII, 1);
    assert!(
        name(&rows[0]).starts_with("◉ worker"),
        "the beat frame rides the in-flight row: {:?}",
        name(&rows[0])
    );
    assert!(
        name(&rows[1]).starts_with("● api"),
        "the settled row never moves: {:?}",
        name(&rows[1])
    );

    // The next pulse flips the frame back; the settled row still has
    // not moved.
    let rows = process_rows(&[rising, alive], &Glyphs::ASCII, 2);
    assert!(
        name(&rows[0]).starts_with("○ worker"),
        "{:?}",
        name(&rows[0])
    );
    assert!(name(&rows[1]).starts_with("● api"), "{:?}", name(&rows[1]));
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
