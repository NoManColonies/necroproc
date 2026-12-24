use super::*;

use ratatui::style::Style;

use crate::tui::modal::MenuVerb;
use crate::tui::modal::rows::menu_items;
use crate::tui::modal::rows::menu_rows;
use crate::tui::modal::rows::preset_rows;
use crate::tui::modal::rows::process_rows;

/// The menu's verbs for a summary, as bare labels — the tests read
/// words, not variants. The catalog rides in: the standing matrix
/// speaks a TWO-preset catalog (the gate's satisfied side); the
/// one-preset reduction has its own pin.
fn labels(state: State, pinned: bool, presets: &[crate::wire::PresetSummary]) -> Vec<&'static str> {
    menu_items(&state, pinned, presets)
        .into_iter()
        .map(|(_, label)| label)
        .collect()
}

/// Two presets — the gate's satisfied side (`default` and one more).
fn two_presets() -> Vec<crate::wire::PresetSummary> {
    vec![
        crate::wire::PresetSummary {
            name: PresetName::new("default"),
            depends_on: Vec::new(),
            deferred: false,
        },
        crate::wire::PresetSummary {
            name: PresetName::new("pool"),
            depends_on: Vec::new(),
            deferred: false,
        },
    ]
}

#[test]
fn the_menu_offers_the_states_verdict() {
    // THE WALKS: view alone — a walk in motion owns the process, and
    // the pin bit is irrelevant there. The catalog's count is
    // irrelevant there too (the walk's reduction stands alone).
    for state in [
        State::Summoning,
        State::Rising,
        State::RetryingDeps,
        State::Restarting,
        State::SwappingPreset(PresetName::new("default")),
        State::Dying,
    ] {
        assert_eq!(
            labels(state.clone(), true, &two_presets()),
            vec!["view output"],
            "{state:?} sees the view alone even pinned"
        );
    }

    // ALIVE, unpinned: view, pin (the summon), the presets row, and
    // restart — no batch rite (nothing crashed).
    assert_eq!(
        labels(State::Alive, false, &two_presets()),
        vec!["view output", "pin", "presets", "restart"]
    );
    // ALIVE, pinned: the flip — unpin rides instead of pin.
    assert_eq!(
        labels(State::Alive, true, &two_presets()),
        vec!["view output", "unpin", "presets", "restart"]
    );
    // DEGRADED behaves exactly like alive (a bounce is the verb).
    assert_eq!(
        labels(
            State::Degraded(crate::entity::DegradedReason::Check),
            false,
            &two_presets(),
        ),
        vec!["view output", "pin", "presets", "restart"]
    );

    // THE CORPSES: restart joins, and the GLOBAL batch rite with it.
    let crashed = State::Crashed(CrashReason::Exited(Some(1)));
    assert_eq!(
        labels(crashed.clone(), false, &two_presets()),
        vec!["view output", "pin", "presets", "restart", "revive"]
    );
    assert_eq!(
        labels(State::DepsFailed, true, &two_presets()),
        vec!["view output", "unpin", "presets", "restart", "revive"]
    );

    // THE PINLESS SHAPES: pin-only — no restart (the daemon would
    // 409 `NotSummoned`), and the flip always speaks `pin` (the bit
    // is false there; pinning IS the summon). The presets row keeps
    // its seat (a banished row re-summons INTO a preset).
    assert_eq!(
        labels(State::Idle, false, &two_presets()),
        vec!["view output", "pin", "presets"]
    );
    assert_eq!(
        labels(State::Banished, false, &two_presets()),
        vec!["view output", "pin", "presets"]
    );
}

/// THE ONE-PRESET REDUCTION: a catalog of one has nothing to choose,
/// `default` or not — the presets row vacates its digit slot and the
/// rows below it climb, every state's shape keeping its own face
/// (the same law the menu's re-raise no-ops behind).
#[test]
fn the_menu_hides_the_presets_row_below_two_presets() {
    let one = [crate::wire::PresetSummary {
        name: PresetName::new("default"),
        depends_on: Vec::new(),
        deferred: false,
    }];
    assert_eq!(
        labels(State::Alive, false, &one),
        vec!["view output", "pin", "restart"],
        "alive loses only the presets row — restart keeps its digit"
    );
    let crashed = State::Crashed(CrashReason::Exited(Some(1)));
    assert_eq!(
        labels(crashed.clone(), false, &one),
        vec!["view output", "pin", "restart", "revive"],
        "the corpse keeps its rite"
    );
    assert_eq!(
        labels(State::Idle, false, &one),
        vec!["view output", "pin"],
        "the pinless shape loses its only optional row"
    );
    // Even ZERO presets (normalize guarantees at least one — the
    // guard now belt-and-suspenders on the row as on the chooser)
    // answers the same: nothing to choose, nothing advertised.
    assert_eq!(
        labels(State::Alive, false, &[]),
        vec!["view output", "pin", "restart"]
    );
}

#[test]
fn the_menu_rows_number_their_labels_and_dim_the_digits() {
    let rows = menu_rows(&menu_items(&State::Alive, false, &two_presets()));
    assert_eq!(name(&rows[0]), "1 view output");
    assert_eq!(name(&rows[1]), "2 pin");
    assert_eq!(name(&rows[2]), "3 presets");
    assert_eq!(name(&rows[3]), "4 restart");
    // The digit is dim (a fact that is not the row's own word); the
    // label carries no style of its own.
    assert!(
        rows[0].spans[0].style.add_modifier.contains(Modifier::DIM),
        "the shortcut digit recedes"
    );
    assert_eq!(rows[0].spans[1].style, Style::new());
}

#[test]
fn the_menu_verbs_carry_their_dispatch() {
    // The payloads are index-aligned with the rows: each label's verb
    // is exactly what Enter fires.
    let items = menu_items(&crashed_state(), false, &two_presets());
    assert_eq!(
        items,
        vec![
            (MenuVerb::View, "view output"),
            (MenuVerb::Pin, "pin"),
            (MenuVerb::Presets, "presets"),
            (MenuVerb::Restart, "restart"),
            (MenuVerb::Revive, "revive"),
        ]
    );
}

fn crashed_state() -> State {
    State::Crashed(CrashReason::Exited(Some(1)))
}

#[test]
fn rows_speak_the_horde_letter_glyph_name_pin_preset() {
    let mut alive = summary("api", State::Alive);
    alive.pinned = true;
    alive.active_preset = Some(PresetName::new("production"));
    let idle = summary("web", State::Idle);
    let crashed = summary("corpse", State::Crashed(CrashReason::Exited(Some(1))));
    let rows = process_rows(&[&alive, &idle, &crashed], &Glyphs::ASCII, 0);

    // The static set: `● ` alive, `◌ ` idle, `◉ ` crashed — and `* `
    // pin — each glyph's own trailing blank is the separator. The
    // theme column moves nothing.
    assert_eq!(name(&rows[0]), "● api * · [production]");
    assert_eq!(name(&rows[1]), "◌ web");
    assert_eq!(name(&rows[2]), "◉ corpse");
}

#[test]
fn the_pin_rides_under_both_theme_columns_alike() {
    let mut alive = summary("api", State::Alive);
    alive.pinned = true;
    let ascii = process_rows(&[&alive.clone()], &Glyphs::ASCII, 0);
    let nerd = process_rows(&[&alive], &Glyphs::NERD, 0);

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
fn dropdown_circles_keep_their_state_style_under_the_bold() {
    let world = [
        summary("alive", State::Alive),
        summary("crash", State::Crashed(CrashReason::SpawnFailed)),
        summary("idle", State::Idle),
        summary("dying", State::Dying),
        summary("rising", State::Rising),
    ];
    for tick in [0, 1] {
        for process in &world {
            let rows = process_rows(&[process], &Glyphs::ASCII, tick);
            let glyph = &rows[0].spans[0];
            assert_eq!(
                glyph.content,
                crate::cli::glyphs::animated_glyph(&process.state, tick)
            );
            assert_eq!(
                glyph.style,
                crate::tui::monitor::state_style(process.state.clone())
                    .add_modifier(ratatui::style::Modifier::BOLD)
            );
            assert_eq!(rows[0].spans[1].style, Style::new());
        }
    }
    let mut kind = Kind::processes(&world, None).unwrap();
    kind.set_hover(Some(1));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    rows_of_in(&mut kind, &world, &mut terminal);
    crate::tui::assert_bold_circles(terminal.backend().buffer());
}

#[test]
fn the_icon_takes_the_state_style_and_the_pin_its_blue() {
    let mut alive = summary("api", State::Alive);
    alive.pinned = true;
    alive.active_preset = Some(PresetName::new("production"));
    let rows = process_rows(&[&alive], &Glyphs::ASCII, 0);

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
    let rows = process_rows(&[&rising.clone(), &alive.clone()], &Glyphs::ASCII, 1);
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
    let rows = process_rows(&[&rising, &alive], &Glyphs::ASCII, 2);
    assert!(
        name(&rows[0]).starts_with("○ worker"),
        "{:?}",
        name(&rows[0])
    );
    assert!(name(&rows[1]).starts_with("● api"), "{:?}", name(&rows[1]));
}

#[test]
fn a_preset_catalog_marks_only_the_active_row() {
    let presets = vec![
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
    let rows = preset_rows(&presets, Some(&PresetName::new("hum")));

    assert_eq!(name(&rows[0]), "chant");
    assert_eq!(name(&rows[1]), "hum · active");
}

#[test]
fn no_active_preset_marks_nothing() {
    let presets = vec![crate::wire::PresetSummary {
        name: PresetName::new("chant"),
        depends_on: Vec::new(),
        deferred: false,
    }];
    let rows = preset_rows(&presets, None);

    assert_eq!(name(&rows[0]), "chant");
}

/// THE CATEGORY DIALOG'S ROWS: `name · N` — the members' length dim
/// beside the name (the count DERIVES from the members; there is no
/// second count on the wire to disagree with). Empty pays nothing —
/// the constructor refuses (the settle arm speaks the note instead).
#[test]
fn the_category_rows_speak_name_and_member_count() {
    let categories = vec![
        crate::wire::CategorySummary {
            name: crate::entity::CategoryName::new("data"),
            members: vec![
                crate::entity::ProcessName::new("alpha"),
                crate::entity::ProcessName::new("beta"),
            ],
        },
        crate::wire::CategorySummary {
            name: crate::entity::CategoryName::new("lonely"),
            members: Vec::new(),
        },
    ];
    let rows = crate::tui::modal::rows::categories_rows(&categories);

    assert_eq!(name(&rows[0]), "data · 2");
    assert_eq!(name(&rows[1]), "lonely · 0");

    assert!(
        Kind::categories(&[]).is_none(),
        "the empty registry is no glass"
    );
    let kind = Kind::categories(&categories).expect("the registry opens");
    let Kind::Categories {
        payloads, cursor, ..
    } = &kind
    else {
        panic!("the constructor built the dialog");
    };
    assert_eq!(payloads.len(), 2, "one payload per row");
    assert_eq!(*cursor, 0, "the cursor born on the first row");
    assert_eq!(
        kind.selected_category().map(|c| c.as_str()),
        Some("data"),
        "the cursor names the first category"
    );
}

#[test]
fn process_rows_and_preset_rows_mark_deferred_in_dim() {
    use ratatui::style::Modifier;

    // Dropdown (`Tab`): pinned/unpinned, with and without active preset.
    let mut bare = summary("sidecar", State::Summoning);
    bare.deferred = true;
    let mut pinned_bare = summary("pin-sidecar", State::Alive);
    pinned_bare.pinned = true;
    pinned_bare.deferred = true;
    let mut pinned_preset = summary("worker", State::Alive);
    pinned_preset.pinned = true;
    pinned_preset.active_preset = Some(PresetName::new("bg"));
    pinned_preset.deferred = true;

    let rows = process_rows(&[&bare, &pinned_bare, &pinned_preset], &Glyphs::ASCII, 0);
    assert_eq!(name(&rows[0]), "○ sidecar · deferred");
    assert_eq!(name(&rows[1]), "● pin-sidecar * · deferred");
    assert_eq!(name(&rows[2]), "● worker * · [bg] · deferred");
    for row in &rows {
        let span = row
            .spans
            .iter()
            .find(|s| s.content.as_ref() == "deferred")
            .expect("deferred span");
        assert!(span.style.add_modifier.contains(Modifier::DIM));
    }

    // Preset picker (`space`): active + deferred and inactive + deferred.
    let presets = vec![
        crate::wire::PresetSummary {
            name: PresetName::new("bg"),
            depends_on: Vec::new(),
            deferred: true,
        },
        crate::wire::PresetSummary {
            name: PresetName::new("lazy"),
            depends_on: Vec::new(),
            deferred: true,
        },
        crate::wire::PresetSummary {
            name: PresetName::new("fg"),
            depends_on: Vec::new(),
            deferred: false,
        },
    ];
    let p_rows = preset_rows(&presets, Some(&PresetName::new("bg")));
    assert_eq!(name(&p_rows[0]), "bg · active · deferred");
    assert_eq!(name(&p_rows[1]), "lazy · deferred");
    assert_eq!(name(&p_rows[2]), "fg");
    for row in &p_rows[..2] {
        let span = row
            .spans
            .iter()
            .find(|s| s.content.as_ref() == " · deferred")
            .expect("deferred span");
        assert!(span.style.add_modifier.contains(Modifier::DIM));
    }
}
