//! The view's tests: the footers' lines and targets — the pure
//! builder pins (the draw-based chrome lives beside the module in
//! `tests/draw.rs`) — the whole chrome without a terminal.

/// The pins' footers: the real builders with a throwaway sink at
/// the origin — the text pins stand unchanged; the targets get
/// their own pins below.
#[allow(clippy::type_complexity)]
fn footer(
    crashed: usize,
    width: u16,
) -> (
    Line<'static>,
    Vec<(ratatui::layout::Rect, crate::tui::hint::HintHit)>,
) {
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::MonitorFooter,
        None,
        false,
        &mut hits,
    );
    let line = footer_line(crashed, width, 0, 0, &mut sink);
    (line, hits)
}

#[allow(clippy::type_complexity)]
fn dash_footer(
    crashed: usize,
    width: u16,
) -> (
    Line<'static>,
    Vec<(ratatui::layout::Rect, crate::tui::hint::HintHit)>,
) {
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::DashboardFooter,
        None,
        false,
        &mut hits,
    );
    let line = dashboard_footer_line(crashed, width, 0, 0, &mut sink);
    (line, hits)
}

use ratatui::style::Modifier;

mod draw;

use super::dashboard_footer_line;
use super::footer_line;
use super::theme;
use ratatui::text::Line;

/// The footers speak the hint template: the key spans WHITE, the
/// action spans dim — the split the TestBackend pins see (the
/// text is the E2E needles' law and carries no split).
#[test]
fn the_footers_wear_the_template_on_their_spans() {
    let footer = footer(0, 80).0;
    let key = footer
        .spans
        .iter()
        .find(|span| span.content == "q")
        .expect("the quit key speaks");
    assert_eq!(
        key.style.fg,
        Some(theme::KEY),
        "the key speaks the key white"
    );
    let action = footer
        .spans
        .iter()
        .find(|span| span.content.contains("quit"))
        .expect("the quit action speaks");
    assert!(
        action.style.fg.is_none() && action.style.add_modifier.contains(Modifier::DIM),
        "the action recedes dim"
    );
    let separator = footer
        .spans
        .iter()
        .find(|span| span.content == " · ")
        .expect("the separator speaks");
    assert!(separator.style.add_modifier.contains(Modifier::DIM));
}

/// The monitor page's footer: the GLOBAL chrome only — the
/// chosen process's own verbs live at the panel rule's left slot
/// now ([`process_hints`]' tests own their gates), `space
/// presets` with them (the dedup law: the footer does not repeat
/// the panel's words). `s shutdown` sits in the base (the goodbye
/// is global chrome) and `c rescan` the manual stroke beside it;
/// `R revive` joins only where corpses
/// exist, the budget yielding it (the row must hold the line it
/// makes).
#[test]
fn the_footer_without_a_chosen_process_speaks_only_the_always_set() {
    assert_eq!(
        footer(0, 80)
            .0
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect::<String>(),
        " q quit · tab procs · z freeze · L logs · s shutdown · c rescan · g category ",
    );
}

/// THE FOOTER'S TARGETS: the row's legs land in the session as
/// clickable rects — the whole-leg targets following the padded
/// row's own arithmetic (the leading air, the three-cell ` · `
/// between), each carrying its keybind. The vocabulary, pinned
/// per key-string.
#[test]
fn the_monitor_footer_records_each_legs_target() {
    let (_, hits) = footer(0, 80);
    let summary: Vec<(u16, u16, String)> = hits
        .iter()
        .map(|(rect, hit)| {
            (
                rect.x,
                rect.width,
                match hit.key {
                    crossterm::event::KeyCode::Char(ch) => format!("'{ch}'"),
                    crossterm::event::KeyCode::Tab => "tab".to_owned(),
                    other => format!("{other:?}"),
                },
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (1, 6, "'q'".to_owned()),
            (10, 9, "tab".to_owned()),
            (22, 8, "'z'".to_owned()),
            (33, 6, "'L'".to_owned()),
            (42, 10, "'s'".to_owned()),
            (55, 8, "'c'".to_owned()),
            (66, 10, "'g'".to_owned()),
        ],
        "air, leg, separator — the row's own map, every leg a \
         target whole"
    );
    // The heights are one row and the rects start at the origin
    // the draw passed (here the pins').
    assert!(
        hits.iter().all(|(rect, _)| rect.y == 0 && rect.height == 1),
        "the footer's targets are one row tall at the footer row"
    );
}

/// THE DASHBOARD FOOTER'S TARGETS: the row's legs land — the
/// focus leg THE FIRST GROUP (the `tab/←/→` word and arrows their
/// own cells, the slashes inert — the granularity law's three-key
/// group), the rest whole, each carrying its keybind through the
/// real dispatch.
#[test]
fn the_dashboard_footer_records_each_legs_target() {
    let (_, hits) = dash_footer(0, 80);
    let summary: Vec<(u16, u16, String)> = hits
        .iter()
        .map(|(rect, hit)| {
            (
                rect.x,
                rect.width,
                match hit.key {
                    crossterm::event::KeyCode::Char(ch) => format!("'{ch}'"),
                    crossterm::event::KeyCode::Tab => "tab".to_owned(),
                    other => format!("{other:?}"),
                },
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (1, 6, "'q'".to_owned()),
            (10, 3, "tab".to_owned()),
            (14, 1, "Left".to_owned()),
            (16, 1, "Right".to_owned()),
            (26, 6, "'L'".to_owned()),
            (35, 10, "'s'".to_owned()),
            (48, 8, "'c'".to_owned()),
        ],
        "the group splits per key, the rest a target whole"
    );
    // The heights are one row and the rects start at the origin
    // the draw passed (here the pins').
    assert!(
        hits.iter().all(|(rect, _)| rect.y == 0 && rect.height == 1),
        "the footer's targets are one row tall at the footer row"
    );
}

#[test]
fn the_footer_offers_the_batch_rite_where_crashes_exist_and_the_row_holds_it() {
    let text = |line: Line<'static>| -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    };
    // The census speaks — but the budget still governs: the full
    // line (base + the goodbye + the stroke + the dialog + the batch
    // leg) is 88 cells, so a 80-col row yields the batch leg whole
    // and the 88-col one holds it. An unadvertised-but-mapped verb
    // still works — `R` answers its keybind-table law even where the
    // row cannot carry its words.
    assert_eq!(
        text(footer(1, 88).0),
        " q quit · tab procs · R revive · z freeze · L logs · s shutdown · c rescan · g category ",
        "the widest row holds the batch leg"
    );
    // No census, no batch leg — the dialog's leg rides the base.
    assert_eq!(
        text(footer(0, 80).0),
        " q quit · tab procs · z freeze · L logs · s shutdown · c rescan · g category ",
    );
    // THE BUDGET LAW, ALL FOUR CLAIMS: the base row is 40 cells,
    // with `s shutdown` 53 — a 52-col row yields the goodbye whole,
    // the 53-col one holds it. The manual stroke is the cheaper
    // claim (51 cells) — at 52 it HOLDS where the goodbye yielded.
    // The dialog's claim rides third (64 cells) — at 64 it holds
    // where the stroke held, at 77 the full base. The batch line
    // with everything aboard is 88 cells — a 87-col row yields R
    // (the permanent claims are the scarcer seats), the 88-col row
    // holds all of it.
    assert_eq!(
        text(footer(0, 52).0),
        " q quit · tab procs · z freeze · L logs · c rescan ",
        "the goodbye yields; the cheaper stroke holds"
    );
    assert_eq!(
        text(footer(0, 53).0),
        " q quit · tab procs · z freeze · L logs · s shutdown ",
        "the wider row holds the goodbye"
    );
    assert_eq!(
        text(footer(1, 63).0),
        " q quit · tab procs · z freeze · L logs · s shutdown ",
        "the batch leg yields before the permanent claims"
    );
    assert_eq!(
        text(footer(1, 64).0),
        " q quit · tab procs · z freeze · L logs · s shutdown · c rescan ",
        "the wider row holds the goodbye and the stroke"
    );
    assert_eq!(
        text(footer(1, 75).0),
        " q quit · tab procs · R revive · z freeze · L logs · s shutdown · c rescan ",
        "the batch leg takes the row the dialog cannot"
    );
    assert_eq!(
        text(footer(0, 77).0),
        " q quit · tab procs · z freeze · L logs · s shutdown · c rescan · g category ",
        "the widest base holds the goodbye, the stroke, and the dialog"
    );
    assert_eq!(
        text(footer(1, 76).0),
        " q quit · tab procs · R revive · z freeze · L logs · s shutdown · c rescan ",
        "the dialog yields at 76; the batch leg takes its seat"
    );
    // The narrow surprise, pinned: below the goodbye's own
    // boundary the batch check runs against the SHORTER row — the
    // goodbye yields, the stroke (51 cells) holds the row, and the
    // batch leg (62 cells against that) yields after it.
    assert_eq!(
        text(footer(1, 52).0),
        " q quit · tab procs · z freeze · L logs · c rescan ",
        "at 52 the goodbye yields, the stroke holds, the batch yields"
    );
}

/// The dashboard's footer: its navigation and the global chrome —
/// ONE line on both halves (the table's rule carries the halves'
/// differences under their own gates; the footer doesn't repeat
/// the rule's words — the dedup law). `R revive` rides the census
/// with the budget's law (the batch rite is daemon-wide, no
/// selection needed). The freeze is NOT here: the dashboard has
/// nothing to freeze (`z` holds still on the monitor only), and
/// the monitor's chosen verbs stay unadvertised (the keybind-table
/// law — the dashboard shows no pane to act on).
#[test]
fn the_dashboard_footer_speaks_its_set() {
    let text = |line: Line<'static>| -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    };
    // One line on both halves — the focus split lives at the
    // table's rule now.
    assert_eq!(
        text(dash_footer(0, 80).0),
        " q quit · tab/←/→ focus · L logs · s shutdown · c rescan "
    );
    // The census speaks; the row holds the leg at any working
    // width — the full batch line is 68 cells.
    assert_eq!(
        text(dash_footer(1, 80).0),
        " q quit · tab/←/→ focus · R revive · L logs · s shutdown · c rescan "
    );
    // THE BUDGET LAW, ALL THREE CLAIMS: the base row is 33 cells,
    // with `s shutdown` 46 — a 45-col row yields the goodbye whole,
    // the 46-col one holds it. The manual stroke is the cheaper
    // claim (44 cells) — at 45 it HOLDS where the goodbye yielded.
    // The batch line with everything aboard is 68 cells — a 67-col
    // row yields R (the permanent claims are the scarcer seats),
    // the 68-col row holds all of it.
    assert_eq!(
        text(dash_footer(0, 45).0),
        " q quit · tab/←/→ focus · L logs · c rescan ",
        "the goodbye yields; the cheaper stroke holds"
    );
    assert_eq!(
        text(dash_footer(0, 46).0),
        " q quit · tab/←/→ focus · L logs · s shutdown ",
        "the wider row holds the goodbye"
    );
    assert_eq!(
        text(dash_footer(1, 56).0),
        " q quit · tab/←/→ focus · L logs · s shutdown ",
        "the batch leg yields before the permanent claims"
    );
    assert_eq!(
        text(dash_footer(1, 57).0),
        " q quit · tab/←/→ focus · L logs · s shutdown · c rescan ",
        "the wider row holds the goodbye and the stroke"
    );
    assert_eq!(
        text(dash_footer(1, 68).0),
        " q quit · tab/←/→ focus · R revive · L logs · s shutdown · c rescan ",
        "the widest row holds all of it"
    );
    // The narrow surprise, pinned: below the goodbye's own
    // boundary the batch check runs against the SHORTER row — the
    // goodbye yields, the stroke (44 cells) holds the row, and the
    // batch leg (55 cells against that) yields after it.
    assert_eq!(
        text(dash_footer(1, 45).0),
        " q quit · tab/←/→ focus · L logs · c rescan ",
        "at 45 the goodbye yields, the stroke holds, the batch yields"
    );
}
