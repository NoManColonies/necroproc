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
mod draw_pager;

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
/// the panel's words). `? hint` claims FIRST (the scarcest cells
/// go to the hint leg — a constrained row drops every other claim
/// ahead of it), `s shutdown` the goodbye and `c rescan` the
/// manual stroke behind it;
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
        " q quit · tab procs · z freeze · D debug · ? hint · s shutdown · c rescan ",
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
            (33, 7, "'D'".to_owned()),
            (43, 6, "'?'".to_owned()),
            (52, 10, "'s'".to_owned()),
            (65, 8, "'c'".to_owned()),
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
            (26, 7, "'D'".to_owned()),
            (36, 6, "'?'".to_owned()),
            (45, 10, "'s'".to_owned()),
            (58, 8, "'c'".to_owned()),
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
    // The census speaks — but the budget still governs: the hint
    // leg claims first, so the full claim line (base + hint + the
    // goodbye + the stroke + the dialog) is 87 cells — an 80-col
    // row yields the category dialog whole, the 87-col one holds
    // it. THE HINT'S OWN YIELD LAW, pinned: its claim runs FIRST,
    // so at 80 the category dialog is the leg that drops — the
    // scarcest cells go to the hint.
    assert_eq!(
        text(footer(0, 87).0),
        " q quit · tab procs · z freeze · D debug · ? hint · s shutdown · c rescan · g category ",
        "the widest claim row holds the hint, the goodbye, the stroke, and the dialog"
    );
    // The census: the batch leg rides last (the permanent claims
    // are the scarcer seats) — with everything aboard 98 cells, a
    // 97-col row yields R, the 98-col one holds it.
    assert_eq!(
        text(footer(1, 98).0),
        " q quit · tab procs · R revive · z freeze · D debug · ? hint · s shutdown · c rescan · g category ",
        "the widest row holds all of it"
    );
    // No census, no batch leg — the hint leg rides the claims.
    assert_eq!(
        text(footer(0, 80).0),
        " q quit · tab procs · z freeze · D debug · ? hint · s shutdown · c rescan ",
    );
    // THE BUDGET LAW, ALL FOUR CLAIMS: the base row is 41 cells,
    // with the hint 50 — a 49-col row yields the hint whole, the
    // 50-col one holds it. The goodbye is the next claim (63
    // cells) — at 62 the hint stands alone, at 63 the goodbye
    // joins. The stroke claims 74, the dialog 87; the batch line
    // with everything aboard is 98.
    assert_eq!(
        text(footer(0, 49).0),
        " q quit · tab procs · z freeze · D debug ",
        "the hint yields at 49 — the base is the floor"
    );
    assert_eq!(
        text(footer(0, 50).0),
        " q quit · tab procs · z freeze · D debug · ? hint ",
        "the hint leg holds from 50 — its claim runs first"
    );
    assert_eq!(
        text(footer(0, 62).0),
        " q quit · tab procs · z freeze · D debug · ? hint · c rescan ",
        "the hint stands, the goodbye yields, the cheaper stroke holds"
    );
    assert_eq!(
        text(footer(0, 63).0),
        " q quit · tab procs · z freeze · D debug · ? hint · s shutdown ",
        "the wider row holds the hint and the goodbye"
    );
    assert_eq!(
        text(footer(1, 64).0),
        " q quit · tab procs · z freeze · D debug · ? hint · s shutdown ",
        "the batch leg yields before the permanent claims"
    );
    assert_eq!(
        text(footer(1, 74).0),
        " q quit · tab procs · z freeze · D debug · ? hint · s shutdown · c rescan ",
        "the wider row holds the hint, the goodbye, and the stroke"
    );
    assert_eq!(
        text(footer(1, 85).0),
        " q quit · tab procs · R revive · z freeze · D debug · ? hint · s shutdown · c rescan ",
        "the batch leg takes the row the dialog cannot"
    );
    assert_eq!(
        text(footer(0, 85).0),
        " q quit · tab procs · z freeze · D debug · ? hint · s shutdown · c rescan ",
        "the dialog yields at 86"
    );
    assert_eq!(
        text(footer(1, 77).0),
        " q quit · tab procs · z freeze · D debug · ? hint · s shutdown · c rescan ",
        "the batch leg yields at 77 against the held claims"
    );
    // The narrow surprise, pinned: below the goodbye's own
    // boundary the batch check runs against the SHORTER row — the
    // goodbye yields, the hint holds (its claim ran first), and the
    // batch leg (61 cells against that) yields after it.
    assert_eq!(
        text(footer(1, 53).0),
        " q quit · tab procs · z freeze · D debug · ? hint ",
        "at 53 the hint holds, the goodbye yields, the batch yields"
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
        " q quit · tab/←/→ focus · D debug · ? hint · s shutdown · c rescan "
    );
    // The census speaks; the row holds the leg at any working
    // width — the full batch line is 78 cells.
    assert_eq!(
        text(dash_footer(1, 80).0),
        " q quit · tab/←/→ focus · R revive · D debug · ? hint · s shutdown · c rescan "
    );
    // THE BUDGET LAW, ALL THREE CLAIMS: the base row is 34 cells,
    // with the hint 43 — a 42-col row yields the hint whole, the
    // 43-col one holds it (the hint's claim runs FIRST: the
    // scarcest cells go to the hint leg). The goodbye is the next
    // claim (56 cells) — at 55 the hint stands alone, at 56 the
    // goodbye joins. The stroke claims 67; the batch line with
    // everything aboard is 78.
    assert_eq!(
        text(dash_footer(0, 42).0),
        " q quit · tab/←/→ focus · D debug ",
        "the hint yields at 42 — the base is the floor"
    );
    assert_eq!(
        text(dash_footer(0, 43).0),
        " q quit · tab/←/→ focus · D debug · ? hint ",
        "the hint leg holds from 43 — its claim runs first"
    );
    assert_eq!(
        text(dash_footer(0, 55).0),
        " q quit · tab/←/→ focus · D debug · ? hint · c rescan ",
        "the hint stands, the goodbye yields, the cheaper stroke holds"
    );
    assert_eq!(
        text(dash_footer(0, 56).0),
        " q quit · tab/←/→ focus · D debug · ? hint · s shutdown ",
        "the wider row holds the hint and the goodbye"
    );
    assert_eq!(
        text(dash_footer(1, 57).0),
        " q quit · tab/←/→ focus · D debug · ? hint · s shutdown ",
        "the batch leg yields before the permanent claims"
    );
    assert_eq!(
        text(dash_footer(1, 67).0),
        " q quit · tab/←/→ focus · D debug · ? hint · s shutdown · c rescan ",
        "the wider row holds the hint, the goodbye, and the stroke"
    );
    assert_eq!(
        text(dash_footer(1, 78).0),
        " q quit · tab/←/→ focus · R revive · D debug · ? hint · s shutdown · c rescan ",
        "the widest row holds all of it"
    );
    assert_eq!(
        text(dash_footer(1, 77).0),
        " q quit · tab/←/→ focus · D debug · ? hint · s shutdown · c rescan ",
        "the batch leg yields at 77 against the held claims"
    );
    // The narrow surprise, pinned: below the goodbye's own
    // boundary the batch check runs against the SHORTER row — the
    // goodbye yields, the hint holds (its claim ran first), and the
    // batch leg (53 cells against that) yields after it.
    assert_eq!(
        text(dash_footer(1, 46).0),
        " q quit · tab/←/→ focus · D debug · ? hint ",
        "at 46 the hint holds, the goodbye yields, the batch yields"
    );
}

/// THE VIM MOTIONS STAY OFF THE LEGS: `h`/`j`/`k`/`l` are silent
/// aliases — no footer leg, on either page, at any width the row
/// holds, records a target for them (an accidental advertisement
/// would hand the mouse a click that betrays the silence). The scan
/// rides both builders' hits across the working widths and the
/// census's both faces.
#[test]
fn the_vim_motions_stay_off_every_footer_leg() {
    for crashed in [0usize, 1] {
        for width in [40u16, 61, 80, 97] {
            let (_, hits) = footer(crashed, width);
            for (_, hit) in &hits {
                assert!(
                    !matches!(
                        hit.key,
                        crossterm::event::KeyCode::Char('h' | 'j' | 'k' | 'l')
                    ),
                    "the monitor footer never advertises the vim keys: \
                     {hit:?} at width {width}"
                );
            }
            let (_, hits) = dash_footer(crashed, width);
            for (_, hit) in &hits {
                assert!(
                    !matches!(
                        hit.key,
                        crossterm::event::KeyCode::Char('h' | 'j' | 'k' | 'l')
                    ),
                    "the dashboard footer never advertises the vim keys: \
                     {hit:?} at width {width}"
                );
            }
        }
    }
}
