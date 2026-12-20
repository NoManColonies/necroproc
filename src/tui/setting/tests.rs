//! The setting page's tests: the draft's birth (the file's values,
//! the resolved winners), the walk and the per-field interact, the
//! capacity's edit and its validity gate, the save's serialization
//! (the draft whole, the mode's leaf carried), the reset's target,
//! the breath's palette (the cursor's and the pane's walked option),
//! the selector pane (the seated open, the pick's stamp, the panes'
//! focus, the escape's close), the mode pick's live move and its ink
//! stamp, the flip's direct write (the file's truth restated, the
//! winners' materialization, the unparsable refusal), the hover's
//! cyan pair, and the page's glasses — the crate pattern's own tests
//! directory.

use crossterm::event::KeyCode;
use std::sync::Arc;

use super::Draft;
use super::SettingPage;
use crate::config::DefaultMode;
use crate::config::GlyphTheme;
use crate::config::Ui;
use crate::tui::modal::ConfirmAction;
use crate::tui::modal::Kind;
use crate::tui::session::Session;
use crate::tui::theme;

mod render;

/// A session at the bare-test world's defaults — the draft birth's
/// resolved side reads it (the boot's snapshot carries no config in
/// the tests' world, the modes' defaults serve).
fn session() -> Session {
    let seat: crate::tui::SeatToken = Arc::new(parking_lot::Mutex::new(None));
    Session::new(seat, crate::tui::driver::Tab::Dashboard)
}

/// The page at the built-in draft, the paths pointed at a scratch
/// name that never exists (the resolved birth's branch).
fn page() -> SettingPage {
    SettingPage::new(
        std::path::PathBuf::from("/nonexistent/necroproc-setting.toml"),
        None,
    )
}

/// The bare key's law — the page's own answer at the boot's dark
/// (the tests' world's state), no lands applied.
fn tap(
    page: &mut SettingPage,
    code: KeyCode,
) -> (Option<Kind>, Option<String>, Option<super::ModeMove>) {
    page.key(code, theme::ModeState::Dark)
}

/// The key arm's whole law in one helper — the page's key, then the
/// three lands (the glass, the note's prose, the pick's move and its
/// ink stamp) exactly as the loop's arm speaks them. The tests read
/// the same shape the production arm runs.
fn press(page: &mut SettingPage, state: &mut Session, code: KeyCode) -> Option<String> {
    let (glass, prose, r#move) = page.key(code, state.theme_mode);
    state.modal = glass;
    if let Some(moved) = r#move {
        let leaf = moved.leaf();
        match moved {
            super::ModeMove::Pin(mode) => state.pin_mode(mode),
            super::ModeMove::System => state.follow_system(),
        }
        page.stamp_default(leaf);
    }
    prose
}

/// THE DRAFT'S BIRTH FROM THE FILE: the file's values own the draft
/// whole — the set fields over the built-in floor, the unknown
/// palette name the mode's default (the reader's own leniency).
#[test]
fn the_draft_born_from_the_files_values() {
    let dir = std::env::temp_dir().join(format!("necroproc-setting-draft-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the scratch dir");
    let path = dir.join("necroproc-setting.toml");
    std::fs::write(
        &path,
        "glyphs = \"nerd-font\"\nring_capacity = 500\nskip_intro = true\n\n[theme]\ndefault = \"dark\"\nlight = \"nonsense\"\ndark = \"nord\"\n",
    )
    .expect("write the file");
    let mut page = SettingPage::new(path.clone(), None);
    let state = session();
    let leaf = page.source_leaf();
    let birth = super::DraftBirth::gather(&state, &crate::cli::glyphs::Glyphs::ASCII, 1234, leaf);
    page.reborn(&birth);

    let draft = page.draft();
    assert_eq!(draft.glyphs, GlyphTheme::NerdFont, "the file's glyph face");
    assert_eq!(draft.ring_capacity, 500, "the file's ceiling");
    assert!(draft.skip_intro, "the file's switch");
    assert_eq!(
        draft.default,
        Some(DefaultMode::Dark),
        "the file's mode leaf"
    );
    assert_eq!(
        draft.light,
        theme::default_name(theme::Mode::Light),
        "the unknown name the mode's default (the roster's floor)"
    );
    assert_eq!(draft.dark, "nord", "the known name kept");
    std::fs::remove_file(&path).ok();
}

/// THE DRAFT'S BIRTH FROM THE RESOLVED WINNERS: the file absent —
/// the session's per-mode resolutions, the chrome's glyph face, the
/// ring's live ceiling, the intro's false, and the source leaf the
/// caller gathered (None here — the yaml's silence).
#[test]
fn the_draft_born_from_the_resolved_winners_when_the_file_is_absent() {
    let mut page = page();
    let mut state = session();
    state.theme_pick[theme::Mode::Dark.index()] = Some("tokyo-night");
    let leaf = page.source_leaf();
    let birth = super::DraftBirth::gather(&state, &crate::cli::glyphs::Glyphs::NERD, 4321, leaf);
    page.reborn(&birth);

    let draft = page.draft();
    assert_eq!(
        draft.glyphs,
        GlyphTheme::NerdFont,
        "the chrome's face spoken back into the draft"
    );
    assert_eq!(draft.ring_capacity, 4321, "the ring's live ceiling");
    assert_eq!(
        draft.dark, "tokyo-night",
        "the session's own pick for the dark mode"
    );
    assert_eq!(
        draft.light,
        theme::default_name(theme::Mode::Light),
        "the unpicked mode's default"
    );
    assert!(!draft.skip_intro, "the intro's built-in false");
}

/// THE SAVE'S SERIALIZATION: the draft document whole — every field
/// set, the unrowed leaf carried, the round-trip through the reader
/// byte-honest (the header leading, the set fields only).
#[test]
fn the_save_serializes_the_draft_whole() {
    let page = page();
    let document = page.draft().to_document();
    let text = crate::config::setting::render(&document);
    assert!(text.starts_with('#'), "the header leads: {text:?}");
    let round: Ui = toml::from_str(&text).expect("the document reads back");
    assert_eq!(round.glyphs, Some(GlyphTheme::Ascii), "the glyph face set");
    assert_eq!(
        round.ring_capacity,
        Some(crate::util::logging::DEFAULT_RING_CAPACITY),
        "the ceiling set"
    );
    assert_eq!(round.skip_intro, Some(false), "the switch set");
    let theme = round.theme.expect("the theme section set");
    assert_eq!(theme.light, Some("dracula-light".to_owned()));
    assert_eq!(theme.dark, Some("dracula".to_owned()));
    assert_eq!(
        theme.default, None,
        "the leaf unset — the chain's fallback serving"
    );
}

/// THE SAVE'S GLASS CARRIES THE BYTES: the confirm's payload the
/// draft's whole document at the resolved path — the dispatch's
/// write the page's only landing.
#[test]
fn the_save_glass_carries_the_whole_document() {
    let page = page();
    let Kind::Confirm { action, .. } = page.save_glass() else {
        panic!("the save raises the confirm glass");
    };
    let ConfirmAction::SaveSetting { path, body } = action else {
        panic!("the confirm carries the save");
    };
    assert_eq!(
        path,
        std::path::PathBuf::from("/nonexistent/necroproc-setting.toml")
    );
    let document: Ui = toml::from_str(body.trim_start_matches(|c| c != '\n'))
        .expect("the carried bytes read back");
    assert_eq!(
        document.ring_capacity,
        Some(crate::util::logging::DEFAULT_RING_CAPACITY)
    );
}

/// THE RESET'S TARGET: the draft swaps to the vocabulary's own
/// defaults — every field, the unrowed leaf unset, the edit closed.
#[test]
fn the_reset_restores_the_builtin_defaults() {
    let mut page = page();
    let state = session();
    // The draft walked away from the defaults first.
    page.reborn(&super::DraftBirth::gather(
        &state,
        &crate::cli::glyphs::Glyphs::NERD,
        4321,
        None,
    ));
    let (_, _, r#move) = tap(&mut page, KeyCode::Char(' ')); // the glyph pane opens
    assert!(r#move.is_none(), "the open never moves");
    let (_, _, r#move) = tap(&mut page, KeyCode::Down); // nerd-font walked
    assert!(r#move.is_none());
    let (_, _, r#move) = tap(&mut page, KeyCode::Char(' ')); // the pick lands
    assert!(r#move.is_none(), "the draft fields pick in place");
    let (glass, _, _) = tap(&mut page, KeyCode::Char('r'));
    assert!(
        matches!(
            glass,
            Some(Kind::Confirm {
                action: ConfirmAction::ResetSetting,
                ..
            })
        ),
        "r raises the reset's glass"
    );
    page.reset();

    let draft = page.draft();
    assert_eq!(*draft, Draft::builtin(), "the defaults whole");
}

/// THE WALK: the rows wrap both ends, and space answers the row the
/// cursor stands on — the radio fields open their pane seated, the
/// pane's walk steps the options, the pick lands (the glyph face
/// stamped), the mode's pick moves the session LIVE (light, then
/// system), the intro toggles.
#[test]
fn the_walk_wraps_and_space_answers_each_row() {
    let mut page = page();
    let mut state = session();

    // The wrap: one up from the first row lands on the last.
    tap(&mut page, KeyCode::Up);
    assert_eq!(page.cursor(), super::INTRO_ROW, "the wrap's top end");
    tap(&mut page, KeyCode::Down);
    assert_eq!(page.cursor(), super::GLYPH_ROW, "the wrap's bottom end");

    // The glyph pane: space opens seated on the draft's face (ascii),
    // the walk steps nerd-font, the pick stamps the draft.
    press(&mut page, &mut state, KeyCode::Char(' '));
    assert_eq!(
        page.selector_seat(),
        Some((super::GLYPH_ROW, 0)),
        "the pane seated on the current face"
    );
    assert!(page.focus_right(), "the focus moved right");
    press(&mut page, &mut state, KeyCode::Down);
    press(&mut page, &mut state, KeyCode::Char(' '));
    assert_eq!(page.draft().glyphs, GlyphTheme::NerdFont, "the pick's ink");
    assert_eq!(page.selector_seat(), None, "the pick closed the pane");

    // The mode pane: four rows down — the pane opens seated on the
    // boot's dark, the walk lands system, the pick moves the session
    // LIVE (the carried mode the machine's answer — the bare-test
    // world's detect, whatever it reads).
    for _ in 0..4 {
        tap(&mut page, KeyCode::Down); // ring, light, dark, mode
    }
    assert_eq!(page.cursor(), super::MODE_ROW, "the mode row walked");
    press(&mut page, &mut state, KeyCode::Char(' '));
    assert_eq!(
        page.selector_seat(),
        Some((super::MODE_ROW, 1)),
        "the pane seated on the boot's dark"
    );
    press(&mut page, &mut state, KeyCode::Down);
    press(&mut page, &mut state, KeyCode::Char(' '));
    assert!(
        matches!(state.theme_mode, theme::ModeState::System(_)),
        "the following state entered"
    );
    assert_eq!(
        page.default_leaf(),
        Some(DefaultMode::System),
        "the pick's leaf stamped"
    );

    // The intro toggles the draft (the wrap: one down from the mode
    // row lands on the last row).
    tap(&mut page, KeyCode::Down); // wrap: intro
    press(&mut page, &mut state, KeyCode::Char(' '));
    assert!(page.draft().skip_intro, "the toggle landed");
    press(&mut page, &mut state, KeyCode::Char(' '));
    assert!(!page.draft().skip_intro, "the toggle back");
}

/// THE CAPACITY'S EDIT: space opens the field's edit, digits land,
/// backspace trims, space closes — a good parse lands in the draft,
/// a bad one keeps the last-good and speaks the note.
#[test]
fn the_capacity_edit_opens_types_and_closes_validated() {
    let mut page = page();
    let mut state = session();

    // The edit opens with the draft's value restated — the caret in
    // the seat, the buffer the field's own text.
    tap(&mut page, KeyCode::Down); // the ring row
    tap(&mut page, KeyCode::Char(' ')); // the edit opens
    for _ in 0..4 {
        tap(&mut page, KeyCode::Backspace); // the restated 1000 trimmed away
    }
    tap(&mut page, KeyCode::Char('7'));
    tap(&mut page, KeyCode::Char('7'));
    tap(&mut page, KeyCode::Char('8'));
    let prose = press(&mut page, &mut state, KeyCode::Char(' '));
    assert!(prose.is_none(), "a good parse speaks nothing");
    assert_eq!(page.draft().ring_capacity, 778, "the value landed");

    // THE BAD CLOSE: out of range — the ceiling's own law — keeps
    // the last-good and speaks the note.
    tap(&mut page, KeyCode::Char(' '));
    for _ in 0..3 {
        tap(&mut page, KeyCode::Backspace);
    }
    for _ in 0..10 {
        tap(&mut page, KeyCode::Char('9')); // 9999999999 — past the ceiling
    }
    let prose = press(&mut page, &mut state, KeyCode::Char(' '));
    assert!(prose.is_some(), "the out-of-range value speaks the note");
    assert_eq!(page.draft().ring_capacity, 778, "the last-good kept");

    // THE DIGIT GUARD: letters land nowhere — the buffer untouched,
    // the close valid, the value kept.
    tap(&mut page, KeyCode::Char(' '));
    tap(&mut page, KeyCode::Char('a'));
    let prose = press(&mut page, &mut state, KeyCode::Char(' '));
    assert!(prose.is_none(), "the letter never entered the buffer");
    assert_eq!(page.draft().ring_capacity, 778, "the value stood");

    // Backspace trims the buffer before the close.
    tap(&mut page, KeyCode::Char(' '));
    tap(&mut page, KeyCode::Backspace);
    tap(&mut page, KeyCode::Backspace);
    tap(&mut page, KeyCode::Backspace);
    tap(&mut page, KeyCode::Char('1'));
    let prose = press(&mut page, &mut state, KeyCode::Char(' '));
    assert!(prose.is_none(), "the trimmed parse good");
    assert_eq!(page.draft().ring_capacity, 1, "the trimmed value landed");
}

/// THE WALK-AWAY CLOSES THE EDIT: a departure from the capacity's
/// seat validates the buffer — the same law the arrows speak.
#[test]
fn the_walk_validates_a_standing_edit() {
    let mut page = page();
    let mut state = session();
    tap(&mut page, KeyCode::Down);
    tap(&mut page, KeyCode::Char(' '));
    tap(&mut page, KeyCode::Backspace);
    tap(&mut page, KeyCode::Backspace);
    tap(&mut page, KeyCode::Backspace);
    tap(&mut page, KeyCode::Backspace);
    tap(&mut page, KeyCode::Char('2'));
    // The walk leaves the field — the buffer closes with it.
    let prose = press(&mut page, &mut state, KeyCode::Down);
    assert!(prose.is_none());
    assert_eq!(page.draft().ring_capacity, 2, "the departure's landing");
    assert_eq!(page.cursor(), super::LIGHT_ROW);
}

/// ENTER ALWAYS MEANS SAVE: the field's edit closes first, the save
/// glass rises — never a field's commit.
#[test]
fn enter_always_opens_the_save_glass() {
    let mut page = page();
    tap(&mut page, KeyCode::Down);
    tap(&mut page, KeyCode::Char(' '));
    for _ in 0..4 {
        tap(&mut page, KeyCode::Backspace);
    }
    tap(&mut page, KeyCode::Char('3'));
    let (glass, _, _) = tap(&mut page, KeyCode::Enter);
    assert!(
        matches!(
            glass,
            Some(Kind::Confirm {
                action: ConfirmAction::SaveSetting { .. },
                ..
            })
        ),
        "the save's glass rose"
    );
    assert_eq!(page.draft().ring_capacity, 3, "the edit closed validated");
}

/// THE BREATH: the palette under the cursor stands while it walks a
/// theme row — the light row the draft's light palette, the dark row
/// the dark's, every other row no breath at all.
#[test]
fn the_breath_stands_on_the_theme_rows_alone() {
    let mut page = page();
    assert!(
        page.preview_palette().is_none(),
        "the glyphs row breathes not"
    );
    tap(&mut page, KeyCode::Down);
    tap(&mut page, KeyCode::Down);
    assert_eq!(
        page.preview_palette(),
        Some(theme::palette_of(theme::Mode::Light, page.draft().light)),
        "the light row breathes the draft's light palette"
    );
    tap(&mut page, KeyCode::Down);
    assert_eq!(
        page.preview_palette(),
        Some(theme::palette_of(theme::Mode::Dark, page.draft().dark)),
        "the dark row breathes the draft's dark palette"
    );
    tap(&mut page, KeyCode::Down);
    assert!(
        page.preview_palette().is_none(),
        "the radio row breathes not"
    );
}

/// THE CLICK'S LAW: a row click seats the cursor and plays the
/// interact — a standing edit validating first (the departure's
/// law), a radio field's click its pane opening.
#[test]
fn the_click_seats_and_interacts() {
    let mut page = page();
    // The intro row, from the first row: a click on it toggles.
    let note = page.click_row(super::INTRO_ROW, theme::ModeState::Dark);
    assert!(note.is_none());
    assert_eq!(page.cursor(), super::INTRO_ROW);
    assert!(page.draft().skip_intro, "the click played the toggle");

    // A standing edit validates before the click's own act — the
    // click is a departure, the buffer's parse the field's own close.
    page.click_row(super::RING_ROW, theme::ModeState::Dark);
    tap(&mut page, KeyCode::Backspace);
    tap(&mut page, KeyCode::Backspace);
    tap(&mut page, KeyCode::Backspace);
    tap(&mut page, KeyCode::Backspace);
    tap(&mut page, KeyCode::Char('5'));
    let note = page.click_row(super::INTRO_ROW, theme::ModeState::Dark);
    assert!(note.is_none(), "the validated buffer spoke nothing");
    assert_eq!(page.draft().ring_capacity, 5, "the departure landed");

    // A radio field's click opens its pane — seated on the field's
    // current choice, the focus right.
    let note = page.click_row(super::GLYPH_ROW, theme::ModeState::Dark);
    assert!(note.is_none());
    assert_eq!(
        page.selector_seat(),
        Some((super::GLYPH_ROW, 0)),
        "the click opened the pane"
    );
    assert!(page.focus_right(), "the focus followed the pane");
}

/// THE PAIR: `←`/`h` close the standing pane unlanded (`esc`'s own
/// law) and swallow while none stands; `→`/`l` open the walked radio
/// field's pane — the other rows swallow (the edit and the intro
/// keep their space arms).
#[test]
fn the_left_keys_close_the_pane_and_the_right_keys_open_it() {
    let mut p = page();
    // No pane stands: the close swallows; on the capacity's row the
    // open swallows too — no pane, no edit, the focus left.
    tap(&mut p, KeyCode::Left);
    tap(&mut p, KeyCode::Char('h'));
    tap(&mut p, KeyCode::Down); // the ring row
    tap(&mut p, KeyCode::Right);
    tap(&mut p, KeyCode::Char('l'));
    assert!(p.selector_seat().is_none(), "no pane borns off a radio row");
    assert!(
        p.edit_text().is_none(),
        "the right key never borns the edit"
    );
    assert!(!p.focus_right(), "the focus stayed left");

    // The intro's row likewise — the right key never plays the
    // toggle.
    for _ in 0..4 {
        tap(&mut p, KeyCode::Down);
    }
    tap(&mut p, KeyCode::Right);
    tap(&mut p, KeyCode::Char('l'));
    assert!(!p.draft().skip_intro, "the intro keeps its space arm");

    // On a radio field's row: `→` opens — the pane seated on the
    // field's current choice, the focus right; `l` the same twin.
    for _ in 0..3 {
        tap(&mut p, KeyCode::Up);
    }
    tap(&mut p, KeyCode::Right);
    assert_eq!(
        p.selector_seat().map(|(field, _)| field),
        Some(super::LIGHT_ROW),
        "the right key opened the pane"
    );
    assert!(p.focus_right(), "the open seated the focus right");

    // While the pane stands: `→`/`l` swallow — the seat and the
    // focus keep.
    tap(&mut p, KeyCode::Right);
    tap(&mut p, KeyCode::Char('l'));
    assert_eq!(
        p.selector_seat().map(|(field, _)| field),
        Some(super::LIGHT_ROW),
        "the standing pane kept its seat"
    );
    assert!(p.focus_right(), "the focus stayed right");

    // `←`/`h` close unlanded — the draft's word keeps, the focus
    // left.
    let before = p.draft().light;
    tap(&mut p, KeyCode::Down); // the walked option — never a land
    tap(&mut p, KeyCode::Left);
    assert_eq!(p.selector_seat(), None, "left closed the pane");
    assert!(!p.focus_right(), "left returned the focus");
    assert_eq!(p.draft().light, before, "the close never lands");

    tap(&mut p, KeyCode::Char('l')); // the twin opens again
    assert!(p.selector_seat().is_some(), "l opened the pane");
    tap(&mut p, KeyCode::Char('h'));
    assert_eq!(p.selector_seat(), None, "h closed the pane");
    assert!(!p.focus_right(), "h returned the focus");

    // The older opens and closes keep their laws: space the open,
    // `esc` the close.
    tap(&mut p, KeyCode::Char(' '));
    assert!(p.selector_seat().is_some(), "space opened the pane");
    tap(&mut p, KeyCode::Esc);
    assert_eq!(p.selector_seat(), None, "esc closed the pane");
    assert!(!p.focus_right(), "esc returned the focus");
}

/// THE RETIREMENT'S LAW, pinned here where the dialog died: no `t`
/// arm anywhere, the theme name still the session's resolution —
/// the page its only successor.
#[test]
fn the_theme_dialog_left_no_arm_behind() {
    // The session's theme name reads the resolution (the draft
    // birth's anchor), and the mode state's flip walks pinned.
    let mut state = session();
    assert_eq!(
        state.resolved_name(theme::Mode::Dark),
        theme::default_name(theme::Mode::Dark)
    );
    state.flip_mode();
    assert_eq!(state.theme_mode, theme::ModeState::Light, "the flip pinned");
    state.flip_mode();
    assert_eq!(state.theme_mode, theme::ModeState::Dark, "the flip back");
    // The system state's flip lands on the displayed mode's
    // opposite, manual.
    state.theme_mode = theme::ModeState::System(theme::Mode::Dark);
    state.flip_mode();
    assert_eq!(
        state.theme_mode,
        theme::ModeState::Light,
        "the following state's exit to the displayed opposite"
    );
}

/// THE ICON'S FACES: the sun, the moon, and the following state's
/// own mark — the trio the corner speaks (text column).
#[test]
fn the_mode_icon_wears_the_states_face() {
    let glyphs = &crate::cli::glyphs::Glyphs::ASCII;
    assert_eq!(
        theme::mode_icon(theme::ModeState::Light, glyphs).content,
        "☀"
    );
    assert_eq!(
        theme::mode_icon(theme::ModeState::Dark, glyphs).content,
        "☾"
    );
    assert_eq!(
        theme::mode_icon(theme::ModeState::System(theme::Mode::Dark), glyphs).content,
        "𝐀",
        "the following state's own mark"
    );

    // THE NERD FACES MOVE TOO: f204 light, f205 dark, f050e system.
    let nerd = &crate::cli::glyphs::Glyphs::NERD;
    assert_eq!(
        theme::mode_icon(theme::ModeState::Light, nerd).content,
        "\u{f204}"
    );
    assert_eq!(
        theme::mode_icon(theme::ModeState::Dark, nerd).content,
        "\u{f205}"
    );
    assert_eq!(
        theme::mode_icon(theme::ModeState::System(theme::Mode::Light), nerd).content,
        "\u{f050e}"
    );
}

/// THE PICK'S INK: the mode pick's live move and the draft's stamp —
/// the save, when it comes, carries the choice into the file (the
/// user's word: the mode persists). The snapshot and the picks never
/// move at the pick itself.
#[test]
fn the_radios_move_the_session_and_stamp_the_leaf() {
    let mut page = page();
    let mut state = session();
    let snapshot_before = state.theme_snapshot;
    let picks_before = state.theme_pick;

    // The row's click opens the pane; the option's click picks —
    // light first, the live pin landing through the caller's doors.
    assert!(
        page.click_row(super::MODE_ROW, theme::ModeState::Dark)
            .is_none()
    );
    if let Some(super::ModeMove::Pin(mode)) = page.click_option(0) {
        let leaf = super::ModeMove::Pin(mode).leaf();
        state.pin_mode(mode);
        page.stamp_default(leaf);
    }
    assert_eq!(state.theme_mode, theme::ModeState::Light, "the pin live");

    // The pane re-opens seated on the new current (the pane folded
    // at the pick — the click re-seats), system picked.
    assert!(
        page.click_row(super::MODE_ROW, theme::ModeState::Light)
            .is_none()
    );
    assert_eq!(
        page.selector_seat(),
        Some((super::MODE_ROW, 0)),
        "the pane re-seated on the picked face"
    );
    if page.click_option(2) == Some(super::ModeMove::System) {
        state.follow_system();
        page.stamp_default(DefaultMode::System);
    }

    assert_eq!(state.theme_snapshot, snapshot_before, "the snapshot still");
    assert_eq!(state.theme_pick, picks_before, "the picks still");
    assert_eq!(
        page.draft().default,
        Some(DefaultMode::System),
        "the walked pick's leaf stamped"
    );

    // The save carries the stamp: the leaf in the document's bytes.
    let text = crate::config::setting::render(&page.draft().to_document());
    assert!(
        text.contains("default = \"system\""),
        "the save's bytes carry the choice: {text:?}"
    );
}

/// THE MOVE'S PERSISTENCE WORD: each radio's move maps to its own
/// `theme.default` leaf — the file's truth speaking the choice.
#[test]
fn the_moves_speak_their_leaves() {
    assert_eq!(
        super::ModeMove::Pin(theme::Mode::Light).leaf(),
        DefaultMode::Light
    );
    assert_eq!(
        super::ModeMove::Pin(theme::Mode::Dark).leaf(),
        DefaultMode::Dark
    );
    assert_eq!(super::ModeMove::System.leaf(), DefaultMode::System);
    assert_eq!(theme::ModeState::Light.leaf(), DefaultMode::Light);
    assert_eq!(theme::ModeState::Dark.leaf(), DefaultMode::Dark);
    assert_eq!(
        theme::ModeState::System(theme::Mode::Dark).leaf(),
        DefaultMode::System
    );
}

/// THE FLIP'S DIRECT WRITE — THE FILE-BORN SIDE: the file's own
/// truth restated whole with the leaf stamped — every other field
/// the file's word, the standing draft's leaf carried too (a later
/// save never unwinds the flip).
#[test]
fn the_flips_write_restates_the_files_truth() {
    let dir = std::env::temp_dir().join(format!("necroproc-flip-file-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the scratch dir");
    let path = dir.join("necroproc-setting.toml");
    std::fs::write(
        &path,
        "glyphs = \"nerd-font\"\nring_capacity = 500\nskip_intro = true\n\n[theme]\nlight = \"gruvbox-light\"\ndark = \"gruvbox-dark\"\n",
    )
    .expect("write the file");
    let mut page = SettingPage::new(path.clone(), None);
    let state = session();
    let birth = super::DraftBirth::gather(&state, &crate::cli::glyphs::Glyphs::ASCII, 1234, None);
    let body = page
        .persist_flip(DefaultMode::Light, &birth)
        .expect("the write's bytes");

    let round: Ui = toml::from_str(&body).expect("the bytes read back");
    assert_eq!(round.glyphs, Some(GlyphTheme::NerdFont), "the file's face");
    assert_eq!(round.ring_capacity, Some(500), "the file's ceiling");
    assert_eq!(round.skip_intro, Some(true), "the file's switch");
    let theme = round.theme.expect("the theme section");
    assert_eq!(
        theme.light,
        Some("gruvbox-light".to_owned()),
        "the file's palette"
    );
    assert_eq!(
        theme.dark,
        Some("gruvbox-dark".to_owned()),
        "the file's dark palette"
    );
    assert_eq!(
        theme.default,
        Some(DefaultMode::Light),
        "the flip's leaf stamped"
    );
    assert_eq!(
        page.draft().default,
        Some(DefaultMode::Light),
        "the standing draft's leaf stamped — the save carries the flip"
    );
}

/// THE FLIP'S DIRECT WRITE — THE MATERIALIZATION SIDE: no file
/// stands, the winners' document borns one — the birth's winners
/// whole, the leaf stamped, and the intro's truth the boot's own
/// chain (the yaml's word riding beneath — the materialization
/// never rewrites the intro the operator boots with).
#[test]
fn the_flips_write_materializes_the_winners() {
    let dir = std::env::temp_dir().join(format!("necroproc-flip-born-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the scratch dir");
    let setting = dir.join("necroproc-setting.toml");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        "server:\n  socket: /tmp/necroproc-flip-born.sock\nui:\n  skip_intro: true\n  ring_capacity: 777\n",
    )
    .expect("write the yaml");
    let mut page = SettingPage::new(setting.clone(), Some(config));
    let state = session();
    let birth = super::DraftBirth::gather(&state, &crate::cli::glyphs::Glyphs::ASCII, 1234, None);
    let body = page
        .persist_flip(DefaultMode::Dark, &birth)
        .expect("the write's bytes");

    let round: Ui = toml::from_str(&body).expect("the bytes read back");
    assert_eq!(
        round.ring_capacity,
        Some(1234),
        "the birth's ceiling — the caller's gather (the tee's live
         truth carries the yaml's own at a real boot)"
    );
    assert_eq!(
        round.skip_intro,
        Some(true),
        "the yaml's intro truth — the materialization keeps the boot's word"
    );
    let theme = round.theme.expect("the theme section");
    assert_eq!(
        theme.default,
        Some(DefaultMode::Dark),
        "the flip's leaf stamped"
    );
    assert_eq!(
        theme.light,
        Some(theme::default_name(theme::Mode::Light).to_owned()),
        "the resolution's winner"
    );
    assert!(!setting.exists(), "the page writes nothing itself");
}

/// THE FLIP'S REFUSAL: a present-but-unparsable file declines the
/// write — the bytes would bury the operator's mid-edit. `None`
/// speaks, nothing lands.
#[test]
fn the_flips_write_declines_an_unparsable_file() {
    let dir = std::env::temp_dir().join(format!("necroproc-flip-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the scratch dir");
    let path = dir.join("necroproc-setting.toml");
    std::fs::write(&path, "glyphs = [broken\n").expect("write the garbage");
    let mut page = SettingPage::new(path, None);
    let state = session();
    let birth = super::DraftBirth::gather(&state, &crate::cli::glyphs::Glyphs::ASCII, 1234, None);
    assert!(
        page.persist_flip(DefaultMode::Light, &birth).is_none(),
        "the unparsable file declines"
    );
}
