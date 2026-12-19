//! The dialog's dimmed field: the glass's complement pins — outside
//! dimmed to the one voice, the glass's inside untouched, the text
//! decorations riding through, the page's symbols standing, and the
//! close brightening the field again. Render-path proof via
//! TestBackend over a painted page: the frames are read, never
//! predicted.

use super::*;

use crate::tui::progress::Dialog;
use crate::tui::progress::ProgressSeed;
use ratatui::layout::Rect;
use ratatui::style::Style;

/// The page under the modal: a loud field the pins can read — one
/// red-on-blue word on the first row, one carrying the whole
/// decoration family (bold, italic, underline) on the second. Both
/// park at the frame's far left, outside every glass the kinds
/// paint (the chooser and the confirm center, the diary's ~90%
/// starts at x 3, the progress dialog content-fits small).
fn paint_page(frame: &mut ratatui::Frame) {
    let loud = Style::new()
        .fg(Color::Red)
        .bg(Color::Blue)
        .add_modifier(Modifier::empty());
    let rich = Style::new()
        .fg(Color::Red)
        .bg(Color::Blue)
        .add_modifier(Modifier::BOLD | Modifier::ITALIC | Modifier::UNDERLINED);
    let page = ratatui::text::Text::from(vec![
        Line::from(ratatui::text::Span::styled("page", loud)),
        Line::from(ratatui::text::Span::styled("bold", rich)),
    ]);
    frame.render_widget(page, frame.area());
}

/// The page alone — the closed state's frame.
fn page_frame(terminal: &mut Terminal<TestBackend>) -> ratatui::buffer::Buffer {
    terminal
        .draw(paint_page)
        .expect("the page paints")
        .buffer
        .clone()
}

/// The field's frame: the page paints first, the modal floats last
/// — the production order.
/// The field's frame: the page paints first, the modal floats last
/// — the production order. Shared by the sibling test files (the
/// catalog's width pin rides the same shape).
pub(super) fn field_frame(
    kind: &mut Kind,
    terminal: &mut Terminal<TestBackend>,
) -> ratatui::buffer::Buffer {
    terminal
        .draw(|frame| {
            paint_page(frame);
            kind.render(
                frame,
                frame.area(),
                &[],
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
                None,
                &mut Vec::new(),
            );
        })
        .expect("the modal renders over the page")
        .buffer
        .clone()
}

/// THE FIELD DIMS, THE GLASS DOESN'T: a cell outside the glass
/// speaks the dim face — fg/bg overridden to the one voice over the
/// page's wash, `DIM` riding — while a cell inside keeps the
/// chooser's own floor (the walk never entered the rect).
#[test]
fn the_field_dims_beside_the_glass_and_the_inside_is_untouched() {
    let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");
    let before = page_frame(&mut terminal);
    let mut kind = Kind::presets(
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
    )
    .expect("the catalog opens");
    let up = field_frame(&mut kind, &mut terminal);
    let glass: Rect = *kind.modal_glass().expect("the glass painted");

    // OUTSIDE: the page's loud face gives way — every color the page
    // spoke replaced, the field one voice.
    let out = &up[(0, 0)];
    assert_eq!(
        out.fg,
        crate::tui::theme::dim_text(),
        "the fg overrides: {up:?}"
    );
    assert_eq!(
        out.bg,
        crate::tui::theme::page(),
        "the bg overrides: {up:?}"
    );
    assert!(out.modifier.contains(Modifier::DIM), "DIM rides: {up:?}");
    assert_ne!(
        (before[(0, 0)].fg, before[(0, 0)].bg),
        (out.fg, out.bg),
        "the page's own colors gave way"
    );

    // INSIDE: the chooser's floor stands — no DIM entered the rect.
    let inside = &up[(glass.x + glass.width / 2, glass.y + glass.height / 2)];
    assert_eq!(
        inside.bg,
        crate::tui::theme::panel(),
        "the glass's own floor: {up:?}"
    );
    assert!(
        !inside.modifier.contains(Modifier::DIM),
        "the walk never entered the glass: {up:?}"
    );
}

/// THE DECORATIONS RIDE: an outside cell wearing bold, italic, and
/// underline keeps all three under the new colors — the patch
/// replaces fg/bg and ORs `DIM` in, never removing what stood.
#[test]
fn the_decorations_ride_through_the_dim() {
    let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");
    let mut kind = Kind::presets(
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
    )
    .expect("the catalog opens");
    let up = field_frame(&mut kind, &mut terminal);

    let rich = &up[(0, 1)];
    for m in [
        Modifier::BOLD,
        Modifier::ITALIC,
        Modifier::UNDERLINED,
        Modifier::DIM,
    ] {
        assert!(rich.modifier.contains(m), "{m:?} rides the dim: {up:?}");
    }
    assert_eq!(
        rich.fg,
        crate::tui::theme::dim_text(),
        "the colors still override: {up:?}"
    );
}

/// THE SYMBOLS STAND: the page's glyphs are exactly what they were —
/// the patch touches faces, never words (and no clear-and-repaint
/// wrote anything: the unpainted field stays blank).
#[test]
fn the_symbols_stand_beneath_the_dim() {
    let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");
    let before = page_frame(&mut terminal);
    let mut kind = Kind::presets(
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
    )
    .expect("the catalog opens");
    let up = field_frame(&mut kind, &mut terminal);

    assert_eq!(
        up[(0, 0)].symbol(),
        before[(0, 0)].symbol(),
        "the word stands"
    );
    assert_eq!(
        up[(0, 1)].symbol(),
        before[(0, 1)].symbol(),
        "the word stands"
    );
    assert_eq!(
        up[(1, 5)].symbol(),
        " ",
        "the unpainted field stays blank — no repaint wrote there"
    );
}

/// THE SEATED GLASS DIMS TOO: the menu seats ON its row (item 28's
/// anchor), and its field — the complement of the SEATED rect —
/// dims around it the same way.
#[test]
fn the_seated_menu_dims_its_field() {
    let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");
    let mut kind = Kind::menu(
        &summary("choir", State::Alive),
        crate::tui::modal::Anchor {
            row: 5,
            band: ratatui::layout::Rect::new(0, 0, 60, 12),
        },
    );
    let up = field_frame(&mut kind, &mut terminal);
    let glass: Rect = *kind.modal_glass().expect("the glass painted");
    assert_eq!(glass.y, 5, "the glass seats at the row");

    let out = &up[(0, 0)];
    assert_eq!(
        out.fg,
        crate::tui::theme::dim_text(),
        "the fg overrides: {up:?}"
    );
    assert!(out.modifier.contains(Modifier::DIM), "DIM rides: {up:?}");
    let inside = &up[(glass.x + glass.width / 2, glass.y + glass.height / 2)];
    assert!(
        !inside.modifier.contains(Modifier::DIM),
        "the walk never entered the glass: {up:?}"
    );
}

/// THE CLOSE BRIGHTENS: the chooser, the confirm, the diary's
/// sliver, and the progress dialog each dim their field while up —
/// and with the modal gone, the same cell speaks the page's own
/// bright face again (nothing of the dim survives the close).
#[test]
fn the_close_brightens_the_field_again() {
    let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");
    let seed = ProgressSeed {
        verb: String::from("restart"),
        roots: vec![ProcessName::new("choir")],
        concluded: tokio::sync::watch::channel(None).1,
    };
    let cases: Vec<Kind> = vec![
        Kind::presets(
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
        )
        .expect("the catalog opens"),
        Kind::confirm("quit the horde?", ConfirmAction::Shutdown),
        Kind::logs(RingTee::new(100)),
        Kind::Progress(Dialog::new(seed, &Glyphs::ASCII)),
    ];

    for mut kind in cases {
        let up = field_frame(&mut kind, &mut terminal);
        let out = &up[(0, 0)];
        assert!(
            out.modifier.contains(Modifier::DIM) && out.fg == crate::tui::theme::dim_text(),
            "up, the field dims: {up:?}"
        );

        let closed = page_frame(&mut terminal);
        let back = &closed[(0, 0)];
        assert_eq!(
            (back.fg, back.bg),
            (Color::Red, Color::Blue),
            "closed, the page speaks bright again"
        );
        assert!(
            !back.modifier.contains(Modifier::DIM),
            "no dim survives the close"
        );
    }
}
