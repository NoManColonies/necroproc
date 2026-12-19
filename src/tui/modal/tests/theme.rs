//! The theme selector's tests: the mode-scoped list, the wrap walk,
//! the preview following the caret, the painted seat, and the
//! toggle's leg — the dialog's behavior facts beside the palette's
//! own pins ([`crate::tui::theme`]'s tests).

use super::*;

/// THE MODE-SCOPED LIST: the dialog owns the CURRENT mode's roster —
/// the dark glass lists the dark seat, the light glass the light
/// cut — and the session's current name carries the dim
/// ` · active` marker (the one Enter would idempotently re-commit).
/// The cursor opens on the active row (Enter on a fresh open is an
/// idempotent re-commit, never an accidental swap).
#[test]
fn the_theme_dialog_lists_its_mode_and_marks_the_active() {
    let dark = Kind::themes(crate::tui::theme::Mode::Dark, "dracula");
    let Kind::Themes {
        names,
        rows,
        cursor,
        ..
    } = &dark
    else {
        panic!("the dark dialog raises");
    };
    assert_eq!(
        names,
        &[
            "dracula",
            "gruvbox-dark",
            "nord",
            "tokyo-night",
            "catppuccin-mocha",
            "kanagawa",
            "rose-pine",
            "everforest-dark",
            "one-dark",
        ],
        "the dark mode's own roster, the head leading"
    );
    assert_eq!(*cursor, 0, "the cursor anchors on the active row");
    assert_eq!(
        name(&rows[0]),
        "dracula · active",
        "the session's current theme is marked"
    );

    let light = Kind::themes(crate::tui::theme::Mode::Light, "dracular-light");
    let Kind::Themes {
        names,
        rows,
        cursor,
        ..
    } = &light
    else {
        panic!("the light dialog raises");
    };
    assert_eq!(
        names,
        &[
            "dracular-light",
            "gruvbox-light",
            "solarized-light",
            "catppuccin-latte",
            "rose-pine-dawn",
            "everforest-light",
            "one-light",
            "flexoki-light",
            "github-light",
        ],
        "the light mode's own roster, the head leading"
    );
    assert_eq!(*cursor, 0);
    assert_eq!(name(&rows[0]), "dracular-light · active");
}

/// THE WRAP WALK: the arrows step the cursor and wrap the roster's
/// ends — pinned on the REAL curated glass (the constructor's own
/// build, the caret anchored on the active head): down steps
/// through the nine and wraps past the last to the first, up wraps
/// past the first to the last.
#[test]
fn the_theme_dialog_walks_and_wraps() {
    let mut kind = Kind::themes(crate::tui::theme::Mode::Dark, "dracula");
    let count = match &kind {
        Kind::Themes { names, cursor, .. } => {
            assert_eq!(names.len(), 9, "the curated roster rides");
            assert_eq!(*cursor, 0, "the caret anchors on the active head");
            names.len()
        }
        _ => panic!("the dialog stands"),
    };
    for step in 1..=count {
        kind.down(&[]);
        let Kind::Themes { cursor, .. } = &kind else {
            panic!("the dialog stands");
        };
        assert_eq!(*cursor, step % count, "down steps and wraps: {step}");
    }
    kind.up(&[]);
    let Kind::Themes { cursor, .. } = &kind else {
        panic!("the dialog stands");
    };
    assert_eq!(*cursor, count - 1, "up wraps past the first to the last");
}

/// THE PREVIEW FOLLOWS THE CARET: the glass's palette is the CARET
/// row's name resolved through the glass's OWN mode's roster — the
/// frame's breath swaps it in for the page's paint — and every
/// other kind previews nothing.
#[test]
fn the_preview_follows_the_caret_and_only_the_theme_previews() {
    let dark = Kind::themes(crate::tui::theme::Mode::Dark, "dracula");
    assert_eq!(
        dark.preview_palette(),
        Some(crate::tui::theme::Palette::DRACULA),
        "the dark glass's caret previews the dark seat"
    );
    let light = Kind::themes(crate::tui::theme::Mode::Light, "dracular-light");
    assert_eq!(
        light.preview_palette(),
        Some(crate::tui::theme::Palette::DRACULAR_LIGHT),
        "the light glass's caret previews the light cut"
    );
    assert_eq!(
        Kind::hints(Tab::Dashboard).preview_palette(),
        None,
        "no other kind previews"
    );
}

/// THE FIELD RECEDES IN THE PREVIEW'S VOICES: the dim patch reads
/// the ACTIVE palette at patch time — the theme dialog's breath has
/// the caret row's palette standing, so the field's recede wears the
/// candidate's own page and dim voices (the preview is the whole
/// frame's: the page, the glass, and the dim with it), and at the
/// drop the session's voices return.
#[test]
fn the_dim_field_wears_the_breath_voices() {
    use crate::tui::modal::glass;
    use crate::tui::theme::Palette;
    use crate::tui::theme::Swap;
    crate::tui::theme::set_active(Palette::DRACULA);
    {
        let _breath = Swap::install(Palette::DRACULAR_LIGHT);
        let style = glass::dim_field_style();
        assert_eq!(
            style.bg,
            Some(Palette::DRACULAR_LIGHT.page),
            "the field's floor is the candidate's page"
        );
        assert_eq!(
            style.fg,
            Some(Palette::DRACULAR_LIGHT.dim_text),
            "the field's voice is the candidate's dim"
        );
    }
    assert_eq!(
        glass::dim_field_style().bg,
        Some(Palette::DRACULA.page),
        "the session's voices return at the drop"
    );
}

/// THE PAINTED SEAT: the glass renders centered, the rect rides
/// back in the variant (the outside-click dismiss's law), the
/// painted rows hit-test through the same index law the choosers
/// speak, the seat moves the cursor, and the toggle's leg speaks
/// `t theme`.
#[test]
fn the_theme_dialog_paints_seats_and_speaks_its_toggle() {
    let mut kind = Kind::themes(crate::tui::theme::Mode::Dark, "dracula");
    assert_eq!(
        kind.toggle_leg(),
        Some(("t", "theme")),
        "the footer's truth under the glass"
    );
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    let screen = rows_of(&mut kind, &mut terminal);
    let glass = *kind.modal_glass().expect("the paint recorded the glass");
    assert!(
        screen.iter().any(|row| row.contains("dracula")),
        "the roster paints: {screen:?}"
    );
    // The rows sit one line inside the glass: the first painted row
    // hit-tests to index 0, a row past the roster is no row.
    let first_row_y = glass.y + 1;
    assert_eq!(
        kind.chooser_row(glass.x + 3, first_row_y, &[]),
        Some(0),
        "the painted row maps to its index"
    );
    assert_eq!(
        kind.chooser_row(glass.x + 3, glass.y + glass.height + 1, &[]),
        None,
        "below the glass is no row"
    );
    kind.seat_row(0, &[]);
    let Kind::Themes { cursor, .. } = &kind else {
        panic!("the dialog stands");
    };
    assert_eq!(*cursor, 0, "the seat lands on the roster's one row");
}
