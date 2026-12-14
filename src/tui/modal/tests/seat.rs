//! The choosers' seat tests: the glass's placement facts — the
//! anchor row, the band's centered x, the floor's slide-up clamp,
//! the pane's centered face — rendered through the test backend,
//! the rect read back from the variant.

use super::*;

/// THE MENU'S SEAT: the glass's top lands ON the anchor's row, the
/// x centers within the anchor's BAND, a floor-bound anchor slides
/// the glass up just enough to fit, and the rect rides back in the
/// variant — the outside-click dismiss's "outside".
#[test]
fn the_menu_seats_at_its_anchor_and_slides_at_the_floor() {
    let corpse = summary("api", State::Crashed(CrashReason::Exited(Some(1))));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    // The stacked face's band: the whole screen — the x centers as
    // the narrow world always spoke.
    let screen_band = |row| crate::tui::modal::Anchor {
        row,
        band: ratatui::layout::Rect::new(0, 0, 80, 24),
    };

    // MID-SCREEN: the top on the anchor; the x centered in the band.
    let mut kind = Kind::menu(&corpse, screen_band(5));
    let rows = rows_of(&mut kind, &mut terminal);
    let Kind::Menu {
        glass: Some(glass),
        anchor,
        ..
    } = &kind
    else {
        panic!("the render rides the glass back in the variant");
    };
    assert_eq!(anchor.row, 5);
    assert_eq!(glass.y, 5, "the top on the anchor row");
    assert_eq!(
        glass.x,
        (80 - glass.width) / 2,
        "the x centered in the band"
    );
    assert!(
        rows[5].contains("╓ api "),
        "the title on the anchor: {:?}",
        rows[5]
    );
    assert!(
        !rows[4].contains("╓"),
        "nothing of the glass above the seat"
    );

    // THE FLOOR: an anchor near the bottom slides the glass up just
    // enough to fit (the quintet's glass is seven rows tall — 5+2
    // borders — so the top parks at 17 of 24).
    let mut kind = Kind::menu(&corpse, screen_band(22));
    let rows = rows_of(&mut kind, &mut terminal);
    let Kind::Menu {
        glass: Some(glass), ..
    } = &kind
    else {
        panic!("the render rides the glass back in the variant");
    };
    assert_eq!(glass.y, 24 - glass.height, "the slide-up clamp");
    assert!(
        rows[17].contains("╓ api "),
        "the title inside the screen: {:?}",
        rows[17]
    );
    assert!(
        !rows[22].contains("╓ api "),
        "the glass never runs off the floor"
    );
}

/// THE BAND'S LAW: the seated glass centers its x within the raising
/// panel's band, not the screen — a menu raised from the wide face's
/// right band hugs its own pane (the stacked faces' band IS the
/// screen, so those faces never moved).
#[test]
fn the_seated_glass_centers_in_the_anchors_band() {
    let corpse = summary("api", State::Crashed(CrashReason::Exited(Some(1))));
    // The wide face's geometry: 200 columns, the table the right
    // band 110..200.
    let mut terminal = Terminal::new(TestBackend::new(200, 14)).expect("the test terminal");
    let mut kind = Kind::menu(
        &corpse,
        crate::tui::modal::Anchor {
            row: 5,
            band: ratatui::layout::Rect::new(110, 3, 90, 11),
        },
    );
    let rows = rows_of(&mut kind, &mut terminal);
    let Kind::Menu {
        glass: Some(glass), ..
    } = &kind
    else {
        panic!("the render rides the glass back in the variant");
    };
    assert_eq!(glass.x, 110 + (90 - glass.width) / 2, "the x in the band");
    assert!(
        glass.x >= 110 && glass.x + glass.width <= 200,
        "the glass rides inside the table's band, not the screen"
    );
    let title = &rows[glass.y as usize];
    let at = title.find('╓').expect("the glass's cap on the title row") as u16;
    assert!(
        at >= 110,
        "the cap sits in the band, never the screen's middle: {title:?}"
    );
}

/// THE PICKER'S OWN SEAT: a row-raised chooser SEATS on its row (the
/// menu's shared helper), the pane-raised one CENTERS (the
/// monitor's face, unchanged). Same glass, two seats.
#[test]
fn the_presets_chooser_seats_on_its_row_or_centers_for_the_pane() {
    let choir = vec![
        crate::wire::PresetSummary {
            name: PresetName::new("chant"),
            depends_on: Vec::new(),
            deferred: false,
        },
        crate::wire::PresetSummary {
            name: PresetName::new("hum"),
            depends_on: Vec::new(),
            deferred: false,
        },
    ];
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    // SEATED: the top on the anchor; the x centered in the band (the
    // whole-screen band here — the stacked face's arithmetic).
    let mut kind = Kind::presets(
        &choir,
        None,
        &ProcessName::new("choir"),
        Some(crate::tui::modal::Anchor {
            row: 5,
            band: ratatui::layout::Rect::new(0, 0, 80, 24),
        }),
    )
    .expect("opens");
    let rows = rows_of(&mut kind, &mut terminal);
    let Kind::Presets {
        glass: Some(glass), ..
    } = &kind
    else {
        panic!("the render rides the glass back in the variant");
    };
    assert_eq!(glass.y, 5, "the top on the anchor row");
    assert_eq!(glass.x, (80 - glass.width) / 2, "the x centered");
    assert!(
        rows[5].contains("╓ presets · choir "),
        "the title on the anchor: {:?}",
        rows[5]
    );

    // THE FLOOR: the clamp slides the glass up, never off (the
    // duo's glass is four rows tall — 2+2 borders — so the top
    // parks at 20 of 24).
    let mut kind = Kind::presets(
        &choir,
        None,
        &ProcessName::new("choir"),
        Some(crate::tui::modal::Anchor {
            row: 22,
            band: ratatui::layout::Rect::new(0, 0, 80, 24),
        }),
    )
    .expect("opens");
    let rows = rows_of(&mut kind, &mut terminal);
    let Kind::Presets {
        glass: Some(glass), ..
    } = &kind
    else {
        panic!("the render rides the glass back in the variant");
    };
    assert_eq!(glass.y, 24 - glass.height, "the slide-up clamp");
    assert!(
        rows[20].contains("╓ presets · choir "),
        "the title inside the screen: {:?}",
        rows[20]
    );

    // CENTERED: the pane-raised face — no anchor, the old law.
    let mut kind = Kind::presets(&choir, None, &ProcessName::new("choir"), None).expect("opens");
    rows_of(&mut kind, &mut terminal);
    let Kind::Presets {
        glass: Some(glass), ..
    } = &kind
    else {
        panic!("the render rides the glass back in the variant");
    };
    assert_eq!(
        glass.y,
        (24 - glass.height) / 2,
        "the centered chooser stands"
    );
}

/// THE CONFIRM GLASS: the question as title, the two rows
/// `confirm` / `cancel` — and the cursor BORN ON CANCEL, the safe
/// default: one Enter closes, firing the act takes the walk plus the
/// Enter. The glass is the chooser's own face (the yellow arrow, the
/// hint) — nothing on it inverts.
#[test]
fn the_confirm_opens_with_the_cursor_on_cancel() {
    let mut kind = Kind::confirm("shut down the daemon?", ConfirmAction::Shutdown);
    // The birth, structurally: the walk's landing row is 1.
    let Kind::Confirm { cursor, title, .. } = &kind else {
        panic!("the constructor builds a confirm");
    };
    assert_eq!(*cursor, 1, "the cursor is born on cancel");
    assert_eq!(
        title, " shut down the daemon? ",
        "the question is the title"
    );

    // The glass: the two rows plain, the one arrow on the cancel
    // row, the title whole.
    let mut terminal = Terminal::new(TestBackend::new(60, 10)).expect("the test terminal");
    let screen = rows_of(&mut kind, &mut terminal);
    assert!(
        screen
            .iter()
            .any(|row| row.contains(" shut down the daemon? ")),
        "the question rides the top border: {screen:?}"
    );
    let rows: Vec<&String> = screen
        .iter()
        .filter(|row| row.contains("confirm") || row.contains("cancel"))
        .collect();
    assert_eq!(rows.len(), 2, "the two rows and nothing else: {rows:?}");
    let confirm_row = rows.iter().find(|row| row.contains("confirm")).expect("it");
    let cancel_row = rows.iter().find(|row| row.contains("cancel")).expect("it");
    assert!(
        !confirm_row.contains('>'),
        "the confirm row is bare at birth: {confirm_row:?}"
    );
    assert!(
        cancel_row.contains('>'),
        "the arrow sits on cancel at birth: {cancel_row:?}"
    );
}

/// THE CONFIRM'S WALK: two rows, the wrap both ways — the arrows
/// cross between confirm and cancel, never off the glass.
#[test]
fn the_confirm_walks_its_two_rows() {
    let mut kind = Kind::confirm("shut down the daemon?", ConfirmAction::Shutdown);
    let summaries: Vec<ProcessSummary> = Vec::new();
    kind.up(&summaries);
    let Kind::Confirm { cursor, .. } = &kind else {
        panic!("the confirm holds");
    };
    assert_eq!(*cursor, 0, "up wraps to confirm");
    kind.down(&summaries);
    let Kind::Confirm { cursor, .. } = &kind else {
        panic!("the confirm holds");
    };
    assert_eq!(*cursor, 1, "down wraps back to cancel");
}

/// THE VERSION DIALOG'S GLASS: the fact as title (both versions
/// named), the first row speaking the REMEDY (`restart` — not the
/// generic confirm), the second `cancel`, the arrow born on cancel.
#[test]
fn the_version_dialog_renders_its_named_choices() {
    let verdict = crate::rpc::version_verdict(env!("CARGO_PKG_VERSION"), Some("0.9.0"));
    let mut kind = Kind::version_mismatch(&verdict);
    let mut terminal = Terminal::new(TestBackend::new(70, 10)).expect("the test terminal");
    let screen = rows_of(&mut kind, &mut terminal);
    assert!(
        screen.iter().any(|row| row.contains("version mismatch")),
        "the fact rides the top border: {screen:?}"
    );
    let rows: Vec<&String> = screen
        .iter()
        .filter(|row| row.contains("restart") || row.contains("cancel"))
        .collect();
    assert_eq!(rows.len(), 2, "the two named choices: {rows:?}");
    let restart_row = rows.iter().find(|row| row.contains("restart")).expect("it");
    let cancel_row = rows.iter().find(|row| row.contains("cancel")).expect("it");
    assert!(
        !restart_row.contains('>'),
        "the arrow sits on cancel at birth: {restart_row:?}"
    );
    assert!(
        cancel_row.contains('>'),
        "the ignore is the safe default: {cancel_row:?}"
    );
}

/// THE CHOOSERS' GLASS RIDE-BACK: the dropdown and the picker write
/// their rendered rect into the variant, centered — the mouse's two
/// gestures (the outside dismiss, the row choice) judge against it.
#[test]
fn the_choosers_ride_their_glass_back() {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    // THE PICKER.
    let Some(mut kind) = Kind::presets(
        &[
            crate::wire::PresetSummary {
                name: PresetName::new("chant"),
                depends_on: Vec::new(),
                deferred: false,
            },
            crate::wire::PresetSummary {
                name: PresetName::new("hum"),
                depends_on: Vec::new(),
                deferred: false,
            },
        ],
        None,
        &ProcessName::new("choir"),
        None,
    ) else {
        panic!("the picker opens");
    };
    let _ = rows_of(&mut kind, &mut terminal);
    let Kind::Presets {
        glass: Some(glass), ..
    } = &kind
    else {
        panic!("the render rides the picker's glass back");
    };
    assert_eq!(glass.y, (24 - glass.height) / 2, "the picker's y centered");
    assert_eq!(glass.x, (80 - glass.width) / 2, "the picker's x centered");

    // THE DROPDOWN (its rows render LIVE — the summaries ride in).
    let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
    let Some(mut kind) = Kind::processes(&summaries, Some(&ProcessName::new("api"))) else {
        panic!("the dropdown opens");
    };
    let _ = rows_of_in(&mut kind, &summaries, &mut terminal);
    let Kind::Processes {
        glass: Some(glass), ..
    } = &kind
    else {
        panic!("the render rides the dropdown's glass back");
    };
    assert_eq!(
        glass.y,
        (24 - glass.height) / 2,
        "the dropdown's y centered"
    );
    assert_eq!(glass.x, (80 - glass.width) / 2, "the dropdown's x centered");
}

/// THE MENU'S NUMBER SHORTCUTS: a 1-based digit JUMPS the cursor —
/// navigation, never a trigger (selected() still reports what Enter
/// WOULD fire). Past the last row: a no-op, never a clamp — a pressed
/// 9 landing on row 4 would lie about the dispatch.
#[test]
fn the_menu_digits_jump_and_overrange_ignores() {
    let corpse = summary("api", State::Crashed(CrashReason::Exited(Some(1))));
    let mut kind = Kind::menu(
        &corpse,
        crate::tui::modal::Anchor {
            row: 0,
            band: ratatui::layout::Rect::default(),
        },
    );

    kind.jump(4);
    assert_eq!(
        kind.selected(&[]),
        Some(Payload::Menu(crate::tui::modal::MenuVerb::Restart)),
        "4 jumps past the presets row"
    );

    kind.jump(9);
    assert_eq!(
        kind.selected(&[]),
        Some(Payload::Menu(crate::tui::modal::MenuVerb::Restart)),
        "past the last row is a no-op"
    );

    // The arrows walk from the jump — and wrap (the snapshot's own
    // law, shared with the picker).
    kind.down(&[]);
    assert_eq!(
        kind.selected(&[]),
        Some(Payload::Menu(crate::tui::modal::MenuVerb::Revive)),
    );
    kind.down(&[]);
    assert_eq!(
        kind.selected(&[]),
        Some(Payload::Menu(crate::tui::modal::MenuVerb::View)),
        "the wrap returns to the top",
    );

    // The digits are the menu's alone: the dropdown ignores them.
    let alive = vec![summary("api", State::Alive), summary("web", State::Idle)];
    let mut dropdown = Kind::processes(&alive, Some(&ProcessName::new("api"))).expect("opens");
    dropdown.jump(2);
    assert_eq!(
        dropdown.selected(&alive),
        Some(Payload::Process(ProcessName::new("api"))),
        "the dropdown's cursor never moved"
    );
}

/// THE CAPPED HEIGHT LAW AND ITS EXEMPTIONS: centered choosers
/// (`Processes`, monitor-centered `Presets`, `Categories`) cap at
/// `min(20, area.height)` while shrinking to fit shorter lists;
/// row-seated dashboard `Presets` (`anchor: Some(_)`) and the debug
/// log diary (`Logs`, ~90%) stay EXEMPT from the 20-cell cap.
#[test]
fn centered_dialogs_cap_at_twenty_while_seated_presets_and_logs_stay_exempt() {
    let tall = &mut Terminal::new(TestBackend::new(80, 40)).expect("tall terminal");
    let short = &mut Terminal::new(TestBackend::new(80, 12)).expect("short terminal");

    // 25 processes: centered Processes caps at 20 on 40-row screen,
    // clamps to 12 on 12-row screen.
    let procs: Vec<ProcessSummary> = (0..25)
        .map(|i| summary(&format!("svc-{i:02}"), State::Idle))
        .collect();
    let mut dropdown = Kind::processes(&procs, Some(&procs[0].name)).expect("opens");
    let _ = rows_of_in(&mut dropdown, &procs, tall);
    assert_eq!(
        dropdown.modal_glass().expect("glass").height,
        crate::tui::modal::DIALOG_MAX_HEIGHT,
        "25-row dropdown caps at 20 on 40-row terminal"
    );
    let _ = rows_of_in(&mut dropdown, &procs, short);
    assert_eq!(
        dropdown.modal_glass().expect("glass").height,
        12,
        "25-row dropdown clamps to area.height (12) on short terminal"
    );

    // 25 presets: centered Presets (monitor) caps at 20; anchored
    // Presets (dashboard row-seated) stays EXEMPT (25 + 2 = 27).
    let presets: Vec<crate::wire::PresetSummary> = (0..25)
        .map(|i| crate::wire::PresetSummary {
            name: PresetName::new(format!("p-{i:02}")),
            depends_on: Vec::new(),
            deferred: false,
        })
        .collect();
    let mut centered_presets =
        Kind::presets(&presets, None, &ProcessName::new("choir"), None).expect("opens");
    let _ = rows_of(&mut centered_presets, tall);
    assert_eq!(
        centered_presets.modal_glass().expect("glass").height,
        crate::tui::modal::DIALOG_MAX_HEIGHT,
        "monitor-centered presets caps at 20"
    );

    let mut seated_presets = Kind::presets(
        &presets,
        None,
        &ProcessName::new("choir"),
        Some(crate::tui::modal::Anchor {
            row: 2,
            band: ratatui::layout::Rect::new(0, 0, 80, 40),
        }),
    )
    .expect("opens");
    let _ = rows_of(&mut seated_presets, tall);
    assert_eq!(
        seated_presets.modal_glass().expect("glass").height,
        27,
        "dashboard row-seated presets stays exempt from 20-cell cap"
    );

    // 25 categories: caps at 20 on 40-row terminal.
    let cats: Vec<crate::wire::CategorySummary> = (0..25)
        .map(|i| crate::wire::CategorySummary {
            name: crate::entity::CategoryName::new(format!("cat-{i:02}")),
            members: vec![ProcessName::new("api")],
        })
        .collect();
    let mut categories = Kind::categories(&cats).expect("opens");
    let _ = rows_of(&mut categories, tall);
    assert_eq!(
        categories.modal_glass().expect("glass").height,
        crate::tui::modal::DIALOG_MAX_HEIGHT,
        "25-row categories caps at 20"
    );

    // Seated menu stays exempt (hugs content via render_seated_list).
    let corpse = summary("api", State::Crashed(CrashReason::Exited(Some(1))));
    let mut menu = Kind::menu(
        &corpse,
        crate::tui::modal::Anchor {
            row: 5,
            band: ratatui::layout::Rect::new(0, 0, 80, 40),
        },
    );
    let _ = rows_of(&mut menu, tall);
    assert_eq!(
        menu.modal_glass().expect("glass").height,
        7,
        "seated menu hugs its 5 rows + 2 borders"
    );

    // Logs diary: ~90% of terminal height (40 * 9 / 10 = 36), EXEMPT.
    let mut logs = Kind::logs(crate::util::logging::RingTee::new(64));
    let _ = rows_of(&mut logs, tall);
    assert_eq!(
        logs.modal_glass().expect("glass").height,
        36,
        "logs diary stays exempt at ~90% height"
    );
}
