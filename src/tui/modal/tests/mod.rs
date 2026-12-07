use std::io::Write as _;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::text::Line;
use tracing_subscriber::fmt::MakeWriter as _;

use super::ConfirmAction;
use super::Kind;
use super::Payload;
use crate::cli::glyphs::Glyphs;
use crate::entity::CrashReason;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::util::logging::RingTee;
use crate::wire::ProcessSummary;

mod diary;
mod rows;

fn summary(name: &str, state: State) -> ProcessSummary {
    ProcessSummary {
        name: ProcessName::new(name),
        state,
        health: crate::entity::Health::None,
        geometry: crate::wire::ScreenGeometry {
            rows: 24,
            cols: 80,
            scrollback: 1000,
        },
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

/// A whole-screen read of a TestBackend frame: one string per row,
/// the loop the diary units compare their frames with. The title
/// row (1) and the glass interior (2..21 of the 72×21 glass at
/// (4,1)) are asserted separately — the title MOVES with the seat
/// by design, the interior is where the pin law holds.
fn rows_of(kind: &mut Kind, terminal: &mut Terminal<TestBackend>) -> Vec<String> {
    rows_of_in(kind, &[], terminal)
}

/// The same read with the LIVE summaries the dropdown renders
/// from.
fn rows_of_in(
    kind: &mut Kind,
    summaries: &[ProcessSummary],
    terminal: &mut Terminal<TestBackend>,
) -> Vec<String> {
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                summaries,
                &Glyphs::ASCII,
                None,
                &mut Vec::new(),
            )
        })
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

/// The cursor's mark (the operator's ruling): a yellow `>` in the
/// gutter, the rows' own styles untouched — and no cell of the
/// modal inverts foreground/background.
#[test]
fn the_cursor_is_a_yellow_arrow_and_nothing_inverts() {
    let mut kind = Kind::presets(
        &[PresetName::new("chant"), PresetName::new("hum")],
        None,
        &ProcessName::new("choir"),
        None,
    )
    .expect("the catalog opens");
    let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &Glyphs::ASCII,
                None,
                &mut Vec::new(),
            )
        })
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

/// THE HOVER WRAP: the `Moved` pick's row wraps `> row <` in the
/// wrap's cyan — the `<` hugging the row's line, the `>` patched
/// into its gutter — nothing else changes face.
#[test]
fn the_hovered_row_wraps_in_cyan_and_its_siblings_do_not() {
    let mut kind = Kind::presets(
        &[
            PresetName::new("chant"),
            PresetName::new("hum"),
            PresetName::new("drone"),
        ],
        None,
        &ProcessName::new("choir"),
        None,
    )
    .expect("the catalog opens");
    kind.set_hover(Some(1));
    let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &Glyphs::ASCII,
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = frame.buffer;

    // Two gutter arrows: the cursor's yellow and the hover's cyan,
    // the hover one row under the cursor (the picker opens its
    // cursor at 0; the hover sits at 1).
    let arrows: Vec<(u16, u16)> = (0..screen.area.height)
        .flat_map(|y| (0..screen.area.width).map(move |x| (x, y)))
        .filter(|&(x, y)| screen[(x, y)].symbol() == ">")
        .collect();
    assert_eq!(arrows.len(), 2, "one arrow per role: {arrows:?}");
    let yellow = arrows
        .iter()
        .copied()
        .find(|&(x, y)| screen[(x, y)].style().fg == Some(Color::Yellow))
        .expect("the cursor's yellow stands");
    let cyan = arrows
        .iter()
        .copied()
        .find(|&(x, y)| screen[(x, y)].style().fg == Some(Color::Cyan))
        .expect("the hover's cyan stands");
    assert_eq!(
        cyan.1,
        yellow.1 + 1,
        "the hover marks the row under the cursor's own"
    );

    // The hovered row's line carries the cyan tail: `hum <` — the
    // space of air, the marker, both speaking the wrap's face
    // (located by SYMBOL — byte indexes lie where the title's `·`
    // lives).
    let tail = (0..screen.area.width)
        .find(|&x| screen[(x, cyan.1)].symbol() == "<")
        .expect("the wrap hugs the row's tail");
    assert_eq!(
        screen[(tail, cyan.1)].style().fg,
        Some(Color::Cyan),
        "the `<` speaks the wrap's cyan"
    );
    assert_eq!(screen[(tail - 1, cyan.1)].symbol(), " ", "one air cell");
    assert_eq!(
        screen[(tail - 1, cyan.1)].style().fg,
        Some(Color::Cyan),
        "the air rides the wrap's span"
    );

    // The siblings stay bare — no marker anywhere but the hovered
    // row (the hint's words carry none, the title neither).
    for y in 0..screen.area.height {
        if y == cyan.1 {
            continue;
        }
        let row: String = (0..screen.area.width)
            .map(|x| screen[(x, y)].symbol())
            .collect();
        assert!(!row.contains('<'), "row {y} stays bare: {row:?}");
    }
}

/// THE YIELD AND THE RETURN: hover the cursor's own row and the
/// gutter goes cyan — the cursor's yellow yields while the mouse
/// holds it — and when the mouse leaves, the same single arrow is
/// back in its own yellow.
#[test]
fn the_hover_takes_the_gutter_on_coincide_and_the_yellow_returns() {
    let mut kind = Kind::presets(
        &[PresetName::new("chant"), PresetName::new("hum")],
        None,
        &ProcessName::new("choir"),
        None,
    )
    .expect("the catalog opens");
    kind.set_hover(Some(0)); // the cursor's own row
    let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");

    // On coincide: one arrow, and it speaks the wrap's cyan — the
    // yellow nowhere on the glass.
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &Glyphs::ASCII,
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = &frame.buffer;
    let arrows: Vec<(u16, u16)> = (0..screen.area.height)
        .flat_map(|y| (0..screen.area.width).map(move |x| (x, y)))
        .filter(|&(x, y)| screen[(x, y)].symbol() == ">")
        .collect();
    assert_eq!(arrows.len(), 1, "one role on one row: {arrows:?}");
    let (x, y) = arrows[0];
    assert_eq!(
        screen[(x, y)].style().fg,
        Some(Color::Cyan),
        "the hover wins the gutter on coincide"
    );
    let no_yellow = !(0..screen.area.height).any(|row| {
        (0..screen.area.width).any(|col| screen[(col, row)].style().fg == Some(Color::Yellow))
    });
    assert!(no_yellow, "the yellow yields wholly");

    // The mouse leaves: the same arrow back in its own yellow.
    kind.set_hover(None);
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &Glyphs::ASCII,
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = &frame.buffer;
    assert_eq!(screen[(x, y)].style().fg, Some(Color::Yellow), "it returns");
}

/// THE WRAP FITS: hovering the widest row — the row the glass's
/// width was cut to — grows the glass the wrap's own two cells, so
/// the `<` lands whole. A wrap clipped is a wrap half-true: the
/// hint floor's own law.
#[test]
fn the_wrap_never_clips_the_widest_row() {
    let wide = "a-preset-name-long-enough-to-bind-the-glasss-width";
    let mut kind = Kind::presets(
        &[PresetName::new(wide), PresetName::new("hum")],
        None,
        &ProcessName::new("choir"),
        None,
    )
    .expect("the catalog opens");
    kind.set_hover(Some(0)); // the binding row itself
    let mut terminal = Terminal::new(TestBackend::new(80, 10)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &Glyphs::ASCII,
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = &frame.buffer;
    let row_y = (0..screen.area.height)
        .find(|&y| {
            let line: String = (0..screen.area.width)
                .map(|x| screen[(x, y)].symbol())
                .collect();
            line.contains("a-preset-name")
        })
        .expect("the wide row renders");
    let row: String = (0..screen.area.width)
        .map(|x| screen[(x, row_y)].symbol())
        .collect();
    assert!(
        row.contains(&format!("{wide} <")),
        "the tail lands whole on the row that binds the width: {row:?}"
    );
}

/// THE CHOOSER KEYS' HINT: every selector glass names its map at the
/// bottom border's right corner — the walk, the dispatch, the close
/// — in the template's own face (key white, action dim), and the
/// glass grows to hold it (a hint clipped is a hint half-true).
#[test]
fn the_choosers_hint_their_keys_at_the_bottom_right() {
    let mut kind = Kind::presets(
        &[PresetName::new("chant"), PresetName::new("hum")],
        None,
        &ProcessName::new("choir"),
        None,
    )
    .expect("the catalog opens");
    let mut terminal = Terminal::new(TestBackend::new(60, 10)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &Glyphs::ASCII,
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = &frame.buffer;
    let y = (0..screen.area.height)
        .find(|&y| (0..screen.area.width).any(|x| screen[(x, y)].symbol() == "╙"))
        .expect("the bottom border row");
    let row: String = (0..screen.area.width)
        .map(|x| screen[(x, y)].symbol())
        .collect();
    assert!(
        row.trim_end().ends_with("select · esc close ╜"),
        "the hint rides the right corner: {row:?}"
    );

    // The template's own face on the cells: the walk's key white,
    // its action dim.
    let at = row.find("↑/↓ select").expect("the walk leg");
    let x = row[..at].chars().count() as u16;
    assert_eq!(
        screen[(x, y)].style().fg,
        Some(Color::White),
        "the key speaks white"
    );
    let action = x + "↑/↓ ".chars().count() as u16;
    assert!(
        screen[(action, y)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the action recedes dim"
    );
}

/// THE GLASS'S FRAME RECEDES: the border glyphs speak DIM — the
/// patch walks the perimeter after the render and dims the face's
/// own glyphs alone — while the speech riding the frame keeps the
/// faces it spoke: the title's prose bright, the hint's keys white
/// (the template's own law), its actions dim as ever.
#[test]
fn the_glass_border_dim_while_the_speech_keeps_its_face() {
    let mut kind = Kind::presets(
        &[PresetName::new("chant"), PresetName::new("hum")],
        None,
        &ProcessName::new("choir"),
        None,
    )
    .expect("the catalog opens");
    let mut terminal = Terminal::new(TestBackend::new(60, 10)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &Glyphs::ASCII,
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = &frame.buffer;

    // The frame's rows, named by their corners.
    let row_of = |needle: &str| -> (u16, String) {
        for y in 0..screen.area.height {
            let row: String = (0..screen.area.width)
                .map(|x| screen[(x, y)].symbol())
                .collect();
            if row.contains(needle) {
                return (y, row);
            }
        }
        panic!("the {needle:?} row never surfaced");
    };
    let (top_y, top_row) = row_of("╓");
    let (bottom_y, bottom_row) = row_of("╙");
    // The column of a glyph: the row string's byte find mapped
    // through chars (the multibyte corners shift the count).
    let col = |row: &str, needle: &str, name: &str| -> u16 {
        let at = row
            .find(needle)
            .unwrap_or_else(|| panic!("the {name} never surfaced"));
        row[..at].chars().count() as u16
    };

    // THE FRAME: a corner, a rail, a side — all dim.
    let corner_x = col(&top_row, "╓", "top-left corner");
    assert!(
        screen[(corner_x, top_y)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the corner recedes dim"
    );
    let rail_x = col(&top_row, "─", "top rail");
    assert!(
        screen[(rail_x, top_y)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the rail recedes dim"
    );
    let side_y = (top_y + 1).min(bottom_y - 1);
    assert!(
        screen[(corner_x, side_y)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the side recedes dim"
    );

    // THE SPEECH: the title's word bright, the hint's key white
    // WITHOUT the dim — the border's face never leaks under it — and
    // the action dim as ever.
    let title_x = col(&top_row, "presets", "title's word");
    assert_eq!(
        screen[(title_x, top_y)].style().add_modifier,
        Modifier::empty(),
        "the title keeps its own bright face"
    );
    let key_x = col(&bottom_row, "↑", "walk's key");
    assert_eq!(
        screen[(key_x, bottom_y)].style().fg,
        Some(Color::White),
        "the key speaks white"
    );
    assert_eq!(
        screen[(key_x, bottom_y)].style().add_modifier,
        Modifier::empty(),
        "the key stays bright — the frame's dim never leaks under the speech"
    );
    let action_x = col(&bottom_row, "select", "walk's action");
    assert!(
        screen[(action_x, bottom_y)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the action recedes dim as ever"
    );
}

#[test]
fn an_empty_catalog_never_opens() {
    let summaries: Vec<ProcessSummary> = Vec::new();
    assert!(Kind::processes(&summaries, None).is_none());
    assert!(Kind::presets(&[], None, &ProcessName::new("choir"), None).is_none());
}

#[test]
fn the_dropdown_opens_on_the_chosen_process() {
    let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
    let chosen = Some(ProcessName::new("web"));
    let kind = Kind::processes(&summaries, chosen.as_ref()).expect("opens");

    let Kind::Processes { title, cursor, .. } = &kind else {
        panic!("the dropdown is the Processes kind");
    };
    assert_eq!(cursor.as_str(), "web");
    assert_eq!(
        kind.selected(),
        Some(Payload::Process(ProcessName::new("web")))
    );
    assert_eq!(title, " processes · web ");
}

#[test]
fn the_picker_opens_on_the_active_preset() {
    let presets = vec![PresetName::new("chant"), PresetName::new("hum")];
    let active = Some(PresetName::new("hum"));
    let kind =
        Kind::presets(&presets, active.as_ref(), &ProcessName::new("choir"), None).expect("opens");

    let Kind::Presets { cursor, .. } = &kind else {
        panic!("the picker is the Presets kind");
    };
    assert_eq!(*cursor, 1);
    assert_eq!(
        kind.selected(),
        Some(Payload::Preset(PresetName::new("hum")))
    );
}

#[test]
fn the_cursor_walks_and_clamps_at_both_ends() {
    let summaries = vec![
        summary("api", State::Idle),
        summary("web", State::Idle),
        summary("job", State::Idle),
    ];
    let mut kind = Kind::processes(&summaries, None).expect("opens");
    let name = |kind: &Kind| match kind {
        Kind::Processes { cursor, .. } => cursor.as_str().to_string(),
        _ => panic!("the dropdown is the Processes kind"),
    };

    // The arrows are a carousel: past either end wraps around.
    kind.up(&summaries); // wraps: top → last
    assert_eq!(name(&kind), "job");
    kind.down(&summaries);
    kind.down(&summaries);
    assert_eq!(name(&kind), "web");
    kind.down(&summaries); // job
    kind.down(&summaries); // wraps: last → first
    assert_eq!(name(&kind), "api");
    kind.down(&summaries);
    kind.down(&summaries);
    kind.down(&summaries); // web, job, one wrap back to api
    assert_eq!(name(&kind), "api");
    kind.up(&summaries); // wraps: top → last
    kind.up(&summaries);
    kind.up(&summaries); // web, api, one wrap back to api
    assert_eq!(name(&kind), "api");
}

#[test]
fn a_one_row_modal_wraps_in_place() {
    let summaries = vec![summary("api", State::Idle)];
    let mut kind = Kind::processes(&summaries, None).expect("opens");

    kind.up(&summaries);
    kind.down(&summaries);
    kind.up(&summaries);
    let Kind::Processes { cursor, .. } = &kind else {
        panic!("the dropdown is the Processes kind");
    };
    assert_eq!(cursor.as_str(), "api");
}

/// The log modal's kind facts: its OWN toggle target (`d`), and
/// no chooser — no cursor for Enter, no dropdown/picker identity
/// for the other toggle keys; the cursor methods stay defensive
/// no-ops on a cursorless kind.
#[test]
fn the_log_modal_is_a_kind_without_a_cursor() {
    let kind = Kind::logs(RingTee::new(8));
    assert!(kind.is_logs());
    assert!(!kind.is_processes());
    assert!(!kind.is_presets());
    assert!(kind.selected().is_none());
    // The carousel arms must no-op, not panic, on a cursorless kind.
    let mut kind = kind;
    kind.up(&[]);
    kind.down(&[]);
}

/// THE DROPDOWN'S LIVE LAW, part one: the same summaries render
/// the same rows — the render is a pure function of the synced
/// truth, frame over frame.
#[test]
fn the_dropdown_renders_the_same_rows_from_the_same_summaries() {
    let summaries = vec![summary("api", State::Alive), summary("web", State::Idle)];
    let mut kind = Kind::processes(&summaries, Some(&ProcessName::new("api"))).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    let first = rows_of_in(&mut kind, &summaries, &mut terminal);
    let again = rows_of_in(&mut kind, &summaries, &mut terminal);
    assert_eq!(
        &first[10..14] as &[String],
        &again[10..14],
        "identical truth, identical glass"
    );
    assert!(
        first.iter().any(|row| row.contains("> ● api")),
        "the cursor rides api's row at open: {first:?}"
    );
}

/// THE DROPDOWN'S LIVE LAW, part two — the plan's pin: two
/// DIFFERENT summary sets with the SAME names render different
/// state glyphs while the cursor stays anchored on the same NAME.
/// The state flip moves the icon, never the selection.
#[test]
fn a_state_flip_moves_the_icon_and_never_the_cursor() {
    let alive = vec![summary("api", State::Alive), summary("web", State::Idle)];
    let mut kind = Kind::processes(&alive, Some(&ProcessName::new("api"))).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    let before = rows_of_in(&mut kind, &alive, &mut terminal);
    assert!(
        before.iter().any(|row| row.contains("> ● api")),
        "api alive under the cursor: {before:?}"
    );

    // The daemon's truth moves OUTSIDE the modal: api crashes.
    // Same names, flipped state — the next frame repaints the
    // truth with no close and no reopen.
    let crashed = vec![summary("api", State::Crashed(CrashReason::Exited(None)))];
    let after = rows_of_in(&mut kind, &crashed, &mut terminal);
    assert!(
        after.iter().any(|row| row.contains("> ◉ api")),
        "the glyph flipped under a STILL-ANCHORED cursor: {after:?}"
    );
    assert!(
        !after.iter().any(|row| row.contains("> ● api")),
        "no stale alive glyph survives the resync: {after:?}"
    );
    assert_eq!(
        kind.selected(),
        Some(Payload::Process(ProcessName::new("api"))),
        "the cursor is the NAME — the selection never moved"
    );
}

/// THE VERB MENU'S OPEN: the title is the process's own name, the
/// rows are the state's verdict (a crashed corpse reads the full
/// quartet), cursor at the first row, and the payloads are
/// index-aligned with the rows — Enter's dispatch is exactly what the
/// row's number names.
#[test]
fn the_menu_opens_on_the_rows_verdict() {
    let mut corpse = summary("api", State::Crashed(CrashReason::Exited(Some(1))));
    let kind = Kind::menu(&corpse, 0);
    let Kind::Menu {
        title,
        name,
        payloads,
        rows,
        cursor,
        ..
    } = &kind
    else {
        panic!("the menu is the Menu kind");
    };
    assert_eq!(title.as_str(), " api ");
    assert_eq!(name.as_str(), "api");
    assert_eq!(*cursor, 0);
    assert_eq!(rows.len(), 5, "view, pin, presets, restart, revive");
    assert_eq!(
        payloads.clone(),
        vec![
            Payload::Menu(crate::tui::modal::MenuVerb::View),
            Payload::Menu(crate::tui::modal::MenuVerb::Pin),
            Payload::Menu(crate::tui::modal::MenuVerb::Presets),
            Payload::Menu(crate::tui::modal::MenuVerb::Restart),
            Payload::Menu(crate::tui::modal::MenuVerb::Revive),
        ],
        "the payloads are index-aligned with the rows"
    );
    assert_eq!(
        kind.selected(),
        Some(Payload::Menu(crate::tui::modal::MenuVerb::View)),
        "Enter at open would fire the first row"
    );

    // A walk in motion opens a one-row menu — view alone.
    corpse.state = State::Rising;
    let kind = Kind::menu(&corpse, 0);
    let Kind::Menu { rows, .. } = &kind else {
        panic!("the menu is the Menu kind");
    };
    assert_eq!(rows.len(), 1, "a walk sees the view alone");
}

/// THE MENU'S SEAT: the glass's top lands ON the anchor row, the x
/// keeps the choosers' centering, a floor-bound anchor slides the
/// glass up just enough to fit, and the rect rides back in the
/// variant — the outside-click dismiss's "outside".
#[test]
fn the_menu_seats_at_its_anchor_and_slides_at_the_floor() {
    let corpse = summary("api", State::Crashed(CrashReason::Exited(Some(1))));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    // MID-SCREEN: the top on the anchor; the x centered on the
    // glass's own width.
    let mut kind = Kind::menu(&corpse, 5);
    let rows = rows_of(&mut kind, &mut terminal);
    let Kind::Menu {
        glass: Some(glass),
        anchor,
        ..
    } = &kind
    else {
        panic!("the render rides the glass back in the variant");
    };
    assert_eq!(*anchor, 5);
    assert_eq!(glass.y, 5, "the top on the anchor row");
    assert_eq!(glass.x, (80 - glass.width) / 2, "the x centered");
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
    let mut kind = Kind::menu(&corpse, 22);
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

/// THE PICKER'S OWN SEAT: a row-raised chooser SEATS on its row (the
/// menu's shared helper), the pane-raised one CENTERS (the
/// monitor's face, unchanged). Same glass, two seats.
#[test]
fn the_presets_chooser_seats_on_its_row_or_centers_for_the_pane() {
    let choir = vec![PresetName::new("chant"), PresetName::new("hum")];
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    // SEATED: the top on the anchor; the x centered on the width.
    let mut kind = Kind::presets(&choir, None, &ProcessName::new("choir"), Some(5)).expect("opens");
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
    let mut kind =
        Kind::presets(&choir, None, &ProcessName::new("choir"), Some(22)).expect("opens");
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

/// THE CHOOSERS' GLASS RIDE-BACK: the dropdown and the picker write
/// their rendered rect into the variant, centered — the mouse's two
/// gestures (the outside dismiss, the row choice) judge against it.
#[test]
fn the_choosers_ride_their_glass_back() {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    // THE PICKER.
    let Some(mut kind) = Kind::presets(
        &[PresetName::new("chant"), PresetName::new("hum")],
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
    let mut kind = Kind::menu(&corpse, 0);

    kind.jump(4);
    assert_eq!(
        kind.selected(),
        Some(Payload::Menu(crate::tui::modal::MenuVerb::Restart)),
        "4 jumps past the presets row"
    );

    kind.jump(9);
    assert_eq!(
        kind.selected(),
        Some(Payload::Menu(crate::tui::modal::MenuVerb::Restart)),
        "past the last row is a no-op"
    );

    // The arrows walk from the jump — and wrap (the snapshot's own
    // law, shared with the picker).
    kind.down(&[]);
    assert_eq!(
        kind.selected(),
        Some(Payload::Menu(crate::tui::modal::MenuVerb::Revive)),
    );
    kind.down(&[]);
    assert_eq!(
        kind.selected(),
        Some(Payload::Menu(crate::tui::modal::MenuVerb::View)),
        "the wrap returns to the top",
    );

    // The digits are the menu's alone: the dropdown ignores them.
    let alive = vec![summary("api", State::Alive), summary("web", State::Idle)];
    let mut dropdown = Kind::processes(&alive, Some(&ProcessName::new("api"))).expect("opens");
    dropdown.jump(2);
    assert_eq!(
        dropdown.selected(),
        Some(Payload::Process(ProcessName::new("api"))),
        "the dropdown's cursor never moved"
    );
}
