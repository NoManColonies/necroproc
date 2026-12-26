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
    let line = footer_line(crashed, None, width, 0, 0, &mut sink);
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

#[test]
fn search_footer_registers_only_freeze_and_nothing_while_editing() {
    for editing in [true, false] {
        let mut hits = Vec::new();
        let mut sink = crate::tui::hint::HintSink::new(
            crate::tui::hint::HintSurface::MonitorFooter,
            None,
            false,
            &mut hits,
        );
        let line = footer_line(3, Some(editing), 100, 0, 0, &mut sink);
        assert_eq!(
            line.to_string().trim(),
            if editing { "" } else { "z freeze" }
        );
        assert_eq!(hits.len(), usize::from(!editing));
    }
}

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
        Some(theme::key()),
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
        " q quit · tab procs · z freeze · ? hint · s shutdown · c rescan · g category ",
    );
}

/// THE FOOTER'S TARGETS: the row's legs land in the session as
/// clickable rects — the whole-leg targets following the padded
/// row's own arithmetic (the leading air, the three-cell ` · `
/// between), each carrying its keybind. The vocabulary, pinned
/// per key-string.
#[test]
fn the_footer_offers_the_batch_rite_where_crashes_exist_and_the_row_holds_it() {
    let text = |line: Line<'static>| -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    };
    // The census speaks — but the budget still governs: the hint
    // leg claims first, then the goodbye, the stroke, and the
    // category dialog the row's tail (the theme dialog retired, its
    // cells freed — the dialog rides at 80 now). THE HINT'S OWN
    // YIELD LAW, pinned: its claim runs FIRST, so the scarcest cells
    // go to the hint.
    assert_eq!(
        text(footer(0, 80).0),
        " q quit · tab procs · z freeze · ? hint · s shutdown · c rescan · g category ",
        "the widest claim row holds the hint, the goodbye, the stroke, and the dialog"
    );
    // No census, no batch leg — the hint leg rides the claims.
    assert_eq!(
        text(footer(0, 80).0),
        " q quit · tab procs · z freeze · ? hint · s shutdown · c rescan · g category ",
    );
    // THE BUDGET LAW, ALL FOUR CLAIMS: the base row is 31 cells,
    // with the hint 40 — a 39-col row yields the hint whole, the
    // 40-col one holds it. The goodbye is the next claim (53
    // cells) — at 52 the hint stands alone, at 53 the goodbye
    // joins. The stroke claims 64, the theme 74, the dialog 87; the
    // batch line with everything aboard is 98.
    assert_eq!(
        text(footer(0, 39).0),
        " q quit · tab procs · z freeze ",
        "the hint yields at 39 — the base is the floor"
    );
    assert_eq!(
        text(footer(0, 40).0),
        " q quit · tab procs · z freeze · ? hint ",
        "the hint leg holds from 40 — its claim runs first"
    );
    assert_eq!(
        text(footer(0, 52).0),
        " q quit · tab procs · z freeze · ? hint · c rescan ",
        "the hint stands, the goodbye yields, the cheaper stroke holds"
    );
    assert_eq!(
        text(footer(0, 53).0),
        " q quit · tab procs · z freeze · ? hint · s shutdown ",
        "the wider row holds the hint and the goodbye"
    );
    assert_eq!(
        text(footer(0, 64).0),
        " q quit · tab procs · z freeze · ? hint · s shutdown · c rescan ",
        "the stroke holds from 64"
    );
    assert_eq!(
        text(footer(1, 84).0),
        " q quit · tab procs · z freeze · ? hint · s shutdown · c rescan · g category ",
        "the batch leg yields before the permanent claims"
    );
    assert_eq!(
        text(footer(1, 89).0),
        " q quit · tab procs · R revive · z freeze · ? hint · s shutdown · c rescan · g category ",
        "the batch rides the row that honestly holds it"
    );
    assert_eq!(
        text(footer(0, 86).0),
        " q quit · tab procs · z freeze · ? hint · s shutdown · c rescan · g category ",
        "the dialog holds from 77 on (the theme leg retired, its cells freed)"
    );
    assert_eq!(
        text(footer(0, 87).0),
        " q quit · tab procs · z freeze · ? hint · s shutdown · c rescan · g category ",
        "the dialog holds at 87"
    );
    assert_eq!(
        text(footer(1, 98).0),
        " q quit · tab procs · R revive · z freeze · ? hint · s shutdown · c rescan · g category ",
        "the widest row holds everything"
    );
    // The narrow surprise, pinned: below the goodbye's own
    // boundary the batch check runs against the SHORTER row — the
    // goodbye yields, the hint holds (its claim ran first), and the
    // batch leg (51 cells against that) yields after it.
    assert_eq!(
        text(footer(1, 45).0),
        " q quit · tab procs · z freeze · ? hint ",
        "at 45 the hint holds, the goodbye yields, the batch yields"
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
        " q quit · tab/←/→ focus · ? hint · s shutdown · c rescan "
    );
    // The census speaks — the batch rides the row that honestly
    // holds it.
    assert_eq!(
        text(dash_footer(1, 80).0),
        " q quit · tab/←/→ focus · R revive · ? hint · s shutdown · c rescan "
    );
    // THE BUDGET LAW, ALL THREE CLAIMS: the base row is 24 cells,
    // with the hint 33 — a 32-col row yields the hint whole, the
    // 33-col one holds it (the hint's claim runs FIRST: the
    // scarcest cells go to the hint leg). The goodbye is the next
    // claim (46 cells) — at 45 the hint stands with the cheaper
    // stroke, at 46 the goodbye joins. The stroke claims 57; the
    // theme 67; the batch line with everything aboard is 78.
    assert_eq!(
        text(dash_footer(0, 32).0),
        " q quit · tab/←/→ focus ",
        "the hint yields at 32 — the base is the floor"
    );
    assert_eq!(
        text(dash_footer(0, 33).0),
        " q quit · tab/←/→ focus · ? hint ",
        "the hint leg holds from 33 — its claim runs first"
    );
    assert_eq!(
        text(dash_footer(0, 45).0),
        " q quit · tab/←/→ focus · ? hint · c rescan ",
        "the hint stands, the goodbye yields, the cheaper stroke holds"
    );
    assert_eq!(
        text(dash_footer(0, 46).0),
        " q quit · tab/←/→ focus · ? hint · s shutdown ",
        "the wider row holds the hint and the goodbye"
    );
    assert_eq!(
        text(dash_footer(1, 56).0),
        " q quit · tab/←/→ focus · ? hint · s shutdown ",
        "the goodbye holds, the stroke yields"
    );
    assert_eq!(
        text(dash_footer(1, 57).0),
        " q quit · tab/←/→ focus · ? hint · s shutdown · c rescan ",
        "the stroke holds at 57, the batch yields"
    );
    assert_eq!(
        text(dash_footer(1, 67).0),
        " q quit · tab/←/→ focus · ? hint · s shutdown · c rescan ",
        "the batch still yields at 67"
    );
    assert_eq!(
        text(dash_footer(1, 68).0),
        " q quit · tab/←/→ focus · R revive · ? hint · s shutdown · c rescan ",
        "the batch rides the row that honestly holds it"
    );
    // The narrow surprise, pinned: below the goodbye's own
    // boundary the batch check runs against the SHORTER row — the
    // goodbye yields, the hint holds (its claim ran first), and the
    // batch leg (44 cells against that) yields after it.
    assert_eq!(
        text(dash_footer(1, 38).0),
        " q quit · tab/←/→ focus · ? hint ",
        "at 38 the hint holds, the goodbye yields, the batch yields"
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
