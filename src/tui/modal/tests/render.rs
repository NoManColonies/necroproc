//! The composed title's pins — the dropdown's search input riding
//! the glass's title, the window law and the caret's cell beside it
//! (the diary's own composition shape; the house tests-file
//! pattern).

use crate::tui::modal::render::composed_caret_cell;
use crate::tui::modal::render::composed_title;
use crate::tui::modal::render::window_budget;
use crate::tui::search::Search;
use crate::tui::theme;

/// THE COMPOSED TITLE: idle is the base as it always was; editing
/// speaks WARN over the query's visible window — no painted glyph,
/// the terminal's own cursor riding at [`composed_caret_cell`]'s
/// cell; submitted speaks CARET, a standing filter fact. The glass
/// grows with the input (`list_size`'s title floor reads the line's
/// own width).
#[test]
fn the_composed_title_speaks_the_mode_voices() {
    let base = " processes · api ";
    let mut search = Search::new();

    // Idle: the base untouched.
    let title = composed_title(base, &search, 20);
    assert_eq!(title.spans.len(), 1, "the base alone");
    assert_eq!(title.spans[0].content.as_ref(), base);

    // Editing: the base trimmed, the input joined — ONE span, the
    // window whole under the budget, nothing painted inside it.
    search.open();
    search.push('w');
    let title = composed_title(base, &search, 20);
    let joined: String = title
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(joined, " processes · api · /w");
    let warn = title
        .spans
        .iter()
        .find(|span| span.content.as_ref() == "/w")
        .expect("the input span");
    assert_eq!(warn.style.fg, Some(theme::warn()), "the attention voice");

    // THE CARET'S CELL: the composed prefix measured to the seat —
    // and it always matches the paint (the cell in cell terms, the
    // `·` glyphs two bytes each).
    let chars: Vec<char> = joined.chars().collect();
    let cell = composed_caret_cell(base, &search, 20).expect("editing: the seat");
    assert_eq!(cell as usize, chars.len(), "the seat after the 'w'");

    // Walked to the head: the PAINT unchanged (no glyph moves), the
    // cell walks — the real cursor's own economy.
    search.left();
    let title = composed_title(base, &search, 20);
    let joined: String = title
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(joined, " processes · api · /w");
    let cell = composed_caret_cell(base, &search, 20).expect("the seat");
    let chars: Vec<char> = joined.chars().collect();
    assert_eq!(chars[cell as usize], 'w', "the seat before the 'w'");

    // Submitted: no seat, the fact stays — CARET.
    search.submit();
    let title = composed_title(base, &search, 20);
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
    assert_eq!(fact.style.fg, Some(theme::caret()), "the facts family");
    assert!(
        composed_caret_cell(base, &search, 20).is_none(),
        "the standing fact claims no cursor"
    );

    // THE BUDGET'S WINDOW: a query past the budget trims its head —
    // the `…` in the paint, the cell measured to the window's end.
    search.open();
    search.set_query("abcdefghij");
    let title = composed_title(base, &search, 8);
    let joined: String = title
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(joined, " processes · api · /\u{2026}defghij");
    let cell = composed_caret_cell(base, &search, 8).expect("the seat");
    assert_eq!(
        cell as usize,
        joined.char_indices().count(),
        "the seat at the window's tail"
    );
}

/// THE WINDOW'S BUDGET: the screen minus the composed prefix (the
/// trimmed base, the join, the slash) and the glass's two borders —
/// the paint's and the claim's shared basis.
#[test]
fn the_window_budget_counts_the_chrome() {
    assert_eq!(window_budget(80, " processes · api"), 58);
    // The trim: a trailing blank changes nothing.
    assert_eq!(window_budget(80, " processes · api  "), 58);
}
