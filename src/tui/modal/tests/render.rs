//! The composed title's pins — the dropdown's search input riding
//! the glass's title (the diary's own composition shape; the house
//! tests-file pattern).

use crate::cli::glyphs::Glyphs;
use crate::tui::modal::render::composed_title;
use crate::tui::search::Search;
use crate::tui::theme;

/// THE COMPOSED TITLE: idle is the base as it always was; editing
/// speaks WARN with the caret riding (`· /w|`); submitted speaks
/// CARET, no caret — a standing filter fact. The glass grows with
/// the input (`list_size`'s title floor reads the line's own width).
#[test]
fn the_composed_title_speaks_the_mode_voices() {
    let base = " processes · api ";
    let mut search = Search::new();

    // Idle: the base untouched.
    let title = composed_title(base, &search, &Glyphs::ASCII);
    assert_eq!(title.spans.len(), 1, "the base alone");
    assert_eq!(title.spans[0].content.as_ref(), base);

    // Editing: the base trimmed, the input joined, the caret riding.
    search.open();
    search.push('w');
    let title = composed_title(base, &search, &Glyphs::ASCII);
    let joined: String = title
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(joined, " processes · api · /w|");
    let warn = title
        .spans
        .iter()
        .find(|span| span.content.as_ref() == "/w")
        .expect("the input span");
    assert_eq!(warn.style.fg, Some(theme::WARN), "the attention voice");

    // Submitted: the caret goes, the fact stays — CARET.
    search.submit();
    let title = composed_title(base, &search, &Glyphs::ASCII);
    let joined: String = title
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(joined, " processes · api · /w");
    let fact = title
        .spans
        .iter()
        .find(|span| span.content.as_ref() == "/w")
        .expect("the fact span");
    assert_eq!(fact.style.fg, Some(theme::CARET), "the facts family");

    // The nerd caret rides the editing face too.
    search.open();
    let title = composed_title(base, &search, &Glyphs::NERD);
    let joined: String = title
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(joined, " processes · api · /w▏");
}
