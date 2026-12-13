//! The searchable dropdown's render pins: the corner's THREE faces
//! (idle, the standing value's clear, the mode's two verbs) and the
//! width floor — the glass never shrinking below its regular
//! corner's measure, whatever the mode does to the legs and the
//! title (the layout holds while the mode opens and ends).

use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::Kind;
use super::ProcessName;
use super::State;
use super::summary;
use crate::cli::glyphs::Glyphs;

/// The renders the kind and reads the bottom border's row — the
/// corner's one truth, trimmed of the row's tail air.
fn corner_row(
    kind: &mut Kind,
    summaries: &[crate::wire::ProcessSummary],
    terminal: &mut Terminal<TestBackend>,
) -> String {
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                summaries,
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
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
    row.trim_end().to_owned()
}

/// THE STANDING SEARCH'S CORNER: over a submitted value the esc leg
/// speaks its next truth — `esc clear` (the close rides the SECOND
/// esc, so `esc close` while a value stands would advertise a lie);
/// the mode's own face hides the corner whole; once the value is
/// gone the idle corner returns. The ladder's re-entry shape rides
/// the same walk — exit-only, then the clear.
#[test]
fn the_standing_search_corner_speaks_the_clear() {
    let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
    let mut kind = Kind::processes(&summaries, Some(&ProcessName::new("api"))).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    // Idle, no value: the regular corner.
    let row = corner_row(&mut kind, &summaries, &mut terminal);
    assert!(
        row.ends_with("select · esc close ╜"),
        "the idle corner closes: {row:?}"
    );

    // A SUBMITTED value: open, type, submit — the esc leg speaks
    // the clear.
    if let Kind::Processes { search, .. } = &mut kind {
        search.open();
        search.push('a');
        search.submit();
    }
    let row = corner_row(&mut kind, &summaries, &mut terminal);
    assert!(
        row.ends_with("select · esc clear ╜"),
        "the standing corner speaks the clear: {row:?}"
    );

    // THE MODE'S OWN FACE: editing hides the keybinds whole — the
    // two verbs alone.
    if let Kind::Processes { search, .. } = &mut kind {
        search.open();
    }
    let row = corner_row(&mut kind, &summaries, &mut terminal);
    assert!(
        row.contains("esc cancel · enter submit"),
        "the mode's two verbs own the corner: {row:?}"
    );

    // The ladder's clear: the value gone, the idle corner back. The
    // mode was RE-ENTERED over the standing value, so the ladder
    // rides its three steps — exit-only, then the clear.
    if let Kind::Processes { search, .. } = &mut kind {
        let exit = matches!(search.esc(), crate::tui::search::Esc::Exit);
        assert!(exit, "the re-entry's first esc exits only");
        let cleared = matches!(search.esc(), crate::tui::search::Esc::Cleared);
        assert!(cleared, "the outside esc clears the standing value");
    }
    let row = corner_row(&mut kind, &summaries, &mut terminal);
    assert!(
        row.ends_with("select · esc close ╜"),
        "the idle corner returns whole: {row:?}"
    );
}

/// THE DROPDOWN'S WIDTH FLOOR: the glass never shrinks below its
/// regular corner's measure — the search mode's two verbs measure
/// shorter, and without the floor opening the mode would collapse
/// the glass and jump the layout. Idle, open, typing, submitted,
/// cleared: one width throughout.
#[test]
fn the_search_mode_never_collapses_the_dropdown() {
    // A one-letter catalog: every other measure (the rows, the idle
    // title) sits far below the corner's own width, so the floor is
    // the width's one live term.
    let summaries = vec![summary("a", State::Idle)];
    let mut kind = Kind::processes(&summaries, None).expect("opens");
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    let width = |kind: &mut Kind,
                 summaries: &[crate::wire::ProcessSummary],
                 terminal: &mut Terminal<TestBackend>|
     -> u16 {
        let _frame = terminal
            .draw(|frame| {
                kind.render(
                    frame,
                    frame.area(),
                    summaries,
                    &crate::tui::progress::Face {
                        glyphs: &Glyphs::ASCII,
                        throb: 0,
                    },
                    None,
                    &mut Vec::new(),
                )
            })
            .expect("the modal renders");
        match kind {
            Kind::Processes { glass, .. } => glass.expect("the render records the glass").width,
            _ => panic!("the dropdown is the Processes kind"),
        }
    };

    let idle = width(&mut kind, &summaries, &mut terminal);
    let floor = crate::tui::modal::glass::chooser_floor_width() + 2;
    assert_eq!(
        idle, floor,
        "the idle glass rides its corner's width: {idle}"
    );

    // The mode OPENS: the shorter legs never collapse the glass.
    if let Kind::Processes { search, .. } = &mut kind {
        search.open();
    }
    assert_eq!(
        width(&mut kind, &summaries, &mut terminal),
        idle,
        "the open mode holds the standing width"
    );

    // A short query: the title grows, never past the floor's truth.
    if let Kind::Processes { search, .. } = &mut kind {
        search.push('a');
    }
    assert_eq!(
        width(&mut kind, &summaries, &mut terminal),
        idle,
        "the typed query holds the standing width"
    );

    // Submitted: the caret goes, the filter stands — same width.
    if let Kind::Processes { search, .. } = &mut kind {
        search.submit();
    }
    assert_eq!(
        width(&mut kind, &summaries, &mut terminal),
        idle,
        "the submitted value holds the standing width"
    );

    // Cleared: the value gone — the width was never lost.
    if let Kind::Processes { search, .. } = &mut kind {
        search.esc();
    }
    assert_eq!(
        width(&mut kind, &summaries, &mut terminal),
        idle,
        "the clear returns to the same glass"
    );
}
