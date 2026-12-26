//! The dashboard's rule-face tests: the composed grammar's far-cap
//! arithmetic, the table rule's title-alone face, the tree rule's
//! facts face (the filter's mark, both halves), and the hint slot
//! the table half's bottom rule carries — the model without a
//! terminal.

use super::*;

use ratatui::text::Line;

use super::super::rules::bottom_rule;
use super::super::table::table_hints;
use super::super::top_rule;

/// THE RULES REACH THE FAR CAP: the composed grammar spends six
/// cells of chrome around its information, so the `═` body runs
/// exactly to the width and the trailing `─` cap lands on the last
/// column — never clipped off the edge. The scrolled half's
/// needle hugs that same far cap.
#[test]
fn the_rules_reach_the_far_cap() {
    let world: [ProcessSummary; 20] = std::array::from_fn(|index| {
        let mut summary = summary(&format!("p{index:02}"), State::Alive);
        summary.pid = Some(index as u32 + 1);
        summary
    });
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, Vec::new());
    driver.tree_scroll = 5;
    // The table seeded scrolled too: its needle's home is the BOTTOM
    // rule — the geography the render pins below.
    driver.table_scroll = 5;
    // The stats frame joins the rows' last three columns — the rule
    // reads nothing from it (title-alone is the rule's whole law).
    let stats = StatsFrame {
        sampled_at_ms: 1,
        processes: Vec::new(),
    };

    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let backend = TestBackend::new(80, 40);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            let area = frame.area();
            render(
                frame.buffer_mut(),
                area,
                &world,
                &stats,
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");
    let screen = screen(&terminal);
    crate::tui::assert_bold_circles(terminal.backend().buffer());

    // Twenty roots and a heading in a nineteen-row body: the clamp settles the
    // offset at 2, and the top rule grows the needle — the tree's ONE
    // rule now (the bottom border retired; the body grew the freed
    // row), the needle hugging its right cap.
    assert_eq!(driver.tree_scroll, 2, "the clamp held");
    assert!(
        screen[0].ends_with(" ↑ 2 ══─"),
        "the needle rides the tree's top rule's tail: {:?}",
        screen[0]
    );
    assert!(
        screen[9].contains("p09"),
        "the body grew the freed row — the last visible root sits where the rule was: {:?}",
        screen[9]
    );
    assert_eq!(
        screen[20],
        format!("─══ processes {}─", "═".repeat(80 - 6 - 9)),
        "the table's rule reads title-alone, the body reaching the far cap: {:?}",
        screen[20]
    );
    assert!(
        screen[39].ends_with(" ↑ 3 ══─"),
        "the table's needle keeps its bottom-rule home: {:?}",
        screen[39]
    );
}

/// THE TREE'S TAIL: the top rule's needle slot — `↑ N` hugging the
/// right cap behind its own air, the `═` body shrinking to nothing
/// before the tail retires whole (the needle wins over the body,
/// rather cramps than lies), and the mid-zone law standing under
/// both. The table's rule passes `None` — the tree's one rule is the
/// only tail-bearer, the table's needle's home staying the bottom
/// rule. Pure — the exact grammar pinned.
#[test]
fn the_tree_top_rule_carries_the_scroll_needle_as_its_tail() {
    use ratatui::text::Span;

    let glyphs = |line: Line<'static>| -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    };
    let needle = |count: usize| {
        Some(Span::styled(
            format!("↑ {count}"),
            Style::new().add_modifier(Modifier::DIM),
        ))
    };

    // Wide: the body takes what remains of the ten chrome cells
    // (`tree` spends four, the needle three); the word rides bare —
    // the grammar's `══ ` before it and ` ` after it the whole air.
    let line = top_rule("tree", None, None, needle(2), false, false, 80);
    assert_eq!(
        glyphs(line),
        format!("─══ tree {} ↑ 2 ══─", "═".repeat(80 - 10 - 4 - 3)),
        "the needle hugs the right cap behind its air"
    );

    // The body's floor is nothing: exactly the slot's fit, the two
    // airs merge around the vanished body.
    let line = top_rule("tree", None, None, needle(2), false, false, 17);
    assert_eq!(glyphs(line), "─══ tree  ↑ 2 ══─");

    // Below the tail's fit: the tail retires whole — today's rule
    // runs on (six chrome cells, the body back to its own floor).
    let line = top_rule("tree", None, None, needle(2), false, false, 16);
    assert_eq!(
        glyphs(line),
        format!("─══ tree {}─", "═".repeat(16 - 6 - 4)),
        "the needle rather retires than cramps"
    );

    // And the mid-zone law stands under the tail too: below the
    // rule's minimum the title retires, the row runs bare.
    let line = top_rule("tree", None, None, needle(2), false, false, 11);
    assert_eq!(glyphs(line), format!("─{}─", "═".repeat(9)));

    // The table passes None — its rule wears today's grammar at any
    // width, the needle's home the bottom rule.
    let line = top_rule("processes", None, None, None, false, false, 80);
    assert_eq!(
        glyphs(line),
        format!("─══ processes {}─", "═".repeat(80 - 6 - 9))
    );
}

/// THE TREE'S FACTS SLOT: the seated category rides the rule's info
/// slot in the caret's yellow — the table's mark verbatim (`tree ·
/// web`), bare `tree` over `<no filter>` — beside the needle's tail
/// on stacked days (facts and tail co-existing in the grammar), the
/// narrow cascade retiring title-and-facts whole below the fit. The
/// grammar passes the facts' style through untouched. Pure — the
/// exact grammar pinned.
#[test]
fn the_tree_rule_names_the_filter_beside_the_needle() {
    use ratatui::text::Span;

    let glyphs = |line: Line<'static>| -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    };
    let facts = || {
        Some(Span::styled(
            String::from("web"),
            Style::new().fg(crate::tui::theme::caret()),
        ))
    };
    let needle = |count: usize| {
        Some(Span::styled(
            format!("↑ {count}"),
            Style::new().add_modifier(Modifier::DIM),
        ))
    };

    // Seated, no needle (the footer face): the mark after the title —
    // `tree` spends four, ` · web` seven more, the body the rest.
    let line = top_rule("tree", facts(), None, None, false, false, 80);
    assert_eq!(
        glyphs(line.clone()),
        format!("─══ tree · web {}─", "═".repeat(80 - 6 - 10)),
        "the tree names its filter in the facts slot"
    );
    assert_eq!(line.spans[4].content, "web");
    assert_eq!(
        line.spans[4].style.fg,
        Some(crate::tui::theme::caret()),
        "the mark speaks the caret's yellow through the grammar"
    );

    // Bare over `<no filter>`: the title-alone face.
    let line = top_rule("tree", None, None, None, false, false, 80);
    assert_eq!(
        glyphs(line),
        format!("─══ tree {}─", "═".repeat(80 - 6 - 4))
    );

    // Stacked days: the facts AND the needle — the ten-cell tail
    // accounting around info + tail.
    let line = top_rule("tree", facts(), None, needle(2), false, false, 80);
    assert_eq!(
        glyphs(line),
        format!("─══ tree · web {} ↑ 2 ══─", "═".repeat(80 - 10 - 10 - 3)),
        "facts and tail co-exist in the grammar"
    );

    // The fit's edge: the body floor is nothing at exactly the fit.
    let line = top_rule("tree", facts(), None, None, false, false, 18);
    assert_eq!(glyphs(line), "─══ tree · web ══─");

    // Below the fit the cascade retires title-and-facts whole — the
    // row runs bare between the caps (the table's mark obeys the
    // same law).
    let line = top_rule("tree", facts(), None, None, false, false, 17);
    assert_eq!(glyphs(line), format!("─{}─", "═".repeat(15)));
}

/// THE TABLE'S RULE READS TITLE-ALONE: the machine-wide link retired
/// with the pair — the rule's whole line is the bare title, edge to
/// edge, the tree rule's exact shape, over a resting horde and a
/// running one alike (no gate, one face; the frame still joins the
/// rows' last three columns — nothing else reads it here).
#[test]
fn the_table_rule_reads_title_alone() {
    let world: [ProcessSummary; 3] =
        std::array::from_fn(|index| summary(&format!("p{index:02}"), State::Idle));
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, Vec::new());
    let stats = StatsFrame {
        sampled_at_ms: 1,
        processes: Vec::new(),
    };

    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let backend = TestBackend::new(80, 40);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            let area = frame.area();
            render(
                frame.buffer_mut(),
                area,
                &world,
                &stats,
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");
    let resting = screen(&terminal);
    // THE TREE AT REST: the needle is the scroll's wage — a fitting
    // view owes none, the top rule runs bare of any tail.
    assert!(
        !resting[0].contains("↑"),
        "the at-rest tree carries no needle: {:?}",
        resting[0]
    );
    assert!(
        resting[0].ends_with('─'),
        "the at-rest rule still reaches the far cap: {:?}",
        resting[0]
    );
    assert_eq!(
        resting[20],
        format!("─══ processes {}─", "═".repeat(80 - 6 - 9)),
        "the resting horde's rule is the bare title, edge to edge: {:?}",
        resting[20]
    );

    // One runner — the same bare title, the same line.
    let world = vec![summary("web", State::Alive)];
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, Vec::new());
    terminal
        .draw(|frame| {
            let area = frame.area();
            render(
                frame.buffer_mut(),
                area,
                &world,
                &stats,
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");
    let running = screen(&terminal);
    assert_eq!(
        running[20],
        format!("─══ processes {}─", "═".repeat(80 - 6 - 9)),
        "the running horde's rule is the same bare title: {:?}",
        running[20]
    );
}

/// THE TREE'S RULE SPEAKS THE FILTER, the table's mark verbatim:
/// under a seated filter the tree's top rule names the category in
/// the caret's yellow beside the table's own (`tree · web`,
/// `processes · web` — one facts slot, one voice); over `<no
/// filter>` both run title-alone. The stacked face — the sidebar's
/// gate holds the seat, the tree's rule row riding above the
/// table's.
#[test]
fn the_tree_rule_names_the_filter_as_the_table_does() {
    use crate::tui::theme;

    let world: [ProcessSummary; 3] =
        std::array::from_fn(|index| summary(&format!("p{index:02}"), State::Idle));
    let catalog = vec![crate::wire::CategorySummary {
        name: crate::entity::CategoryName::new("web"),
        members: vec![ProcessName::new("p00")],
    }];
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, catalog);
    driver.move_seat(1);
    let stats = StatsFrame {
        sampled_at_ms: 1,
        processes: Vec::new(),
    };

    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let backend = TestBackend::new(130, 40);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            let area = frame.area();
            render(
                frame.buffer_mut(),
                area,
                &world,
                &stats,
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");

    // THE TREE'S MARK: the rule names the seat in the caret's yellow;
    // the table's own rides below — one facts slot, one voice.
    let buffer = terminal.backend().buffer();
    let row0: Vec<&str> = (0..130u16).map(|x| buffer[(x, 0)].symbol()).collect();
    let text: String = row0.concat();
    let at = text
        .match_indices("tree · web")
        .map(|(byte, _)| text[..byte].chars().count())
        .next()
        .expect("the tree's rule names the filter");
    let mark = &buffer[(at as u16 + 7, 0)];
    assert_eq!(mark.symbol(), "w", "the mark's own cell");
    assert_eq!(mark.style().fg, Some(theme::caret()), "the caret's yellow");
    let seated = screen(&terminal);
    assert!(
        seated[20].contains("processes · web"),
        "the table's mark beside the tree's: {:?}",
        seated[20]
    );

    // THE BARE FACE: over `<no filter>` both run title-alone.
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, Vec::new());
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    terminal
        .draw(|frame| {
            let area = frame.area();
            render(
                frame.buffer_mut(),
                area,
                &world,
                &stats,
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");
    let bare = screen(&terminal);
    assert!(
        !bare[0].contains("· web") && !bare[20].contains("processes ·"),
        "the bare titles over `<no filter>`: {:?} / {:?}",
        bare[0],
        bare[20]
    );
    assert!(
        bare[0].contains(" tree "),
        "the tree's rule still names its face: {:?}",
        bare[0]
    );
}

/// THE TABLE HALF'S OWN HINT SLOT: each leg keeps its own gate (the
/// keybind-table law — a hint only where the verb can work).
/// `↑/↓ select` rides the table half OWNING the arrows over a catalog
/// to walk; `enter menu` rides the CURSOR's existence ON THE OWNING
/// HALF — Enter is the table half's key, the tree half's unmapped.
/// A MODAL UP hides the slot whole — the keys the legs name answer
/// the modal, not the table (the footer's truth law reaching the
/// panel). The legs speak the template — the compose (the faces) is
/// [`crate::tui::hint`]'s own, pinned there.
#[test]
fn the_table_hint_gates_each_leg_on_its_own_verb() {
    let words = |legs: &[(&str, &str)]| -> String {
        legs.iter()
            .map(|(key, action)| format!("{key} {action}"))
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let alive = summary("api", State::Alive);
    let alive = Some(crate::tui::dashboard::Entry::Process(&alive));
    // Unfocused or cursorless: the slot spends nothing.
    assert!(table_hints(Half::Tree, 1, None, false, false, false).is_none());

    // THE EMPTY CATALOG keeps the search leg: the verb works over
    // nothing the same as over something (it opens the mode; the
    // empty result is a state, not a dead end) — the walk leg alone
    // hides (arrows over nothing walk nothing).
    let hints =
        table_hints(Half::Table, 0, None, false, false, false).expect("the empty catalog speaks");
    assert_eq!(words(&hints), "/ search");

    // Focused over a living catalog, no cursor yet: the walk and the
    // search's open leg (the verb always works, it opens the mode).
    let hints =
        table_hints(Half::Table, 1, None, false, false, false).expect("the focused table speaks");
    assert_eq!(words(&hints), "↑/↓ select · / search");

    // THE STANDING VALUE'S UNDO: `esc clear` rides beside the search
    // leg while a submitted query stands — the next esc's own truth
    // (the ladder's first step). The nav set keeps its gates: the
    // cursorless shape speaks the search pair alone, the empty
    // catalog the pair without the walk.
    let hints = table_hints(Half::Table, 3, None, false, true, false).expect("the standing value");
    assert_eq!(words(&hints), "↑/↓ select · / search · esc clear");
    let hints =
        table_hints(Half::Table, 0, None, false, true, false).expect("the narrowed-out pair");
    assert_eq!(words(&hints), "/ search · esc clear");
    let hints =
        table_hints(Half::Table, 3, alive, false, true, false).expect("the standing full set");
    assert_eq!(
        words(&hints),
        "↑/↓ select · / search · esc clear · enter menu · space presets · p pin · r restart",
        "esc clear rides the search leg, the row verbs behind"
    );

    // A cursor WITHOUT the focus: nothing — Enter is the table
    // half's key, so the tree half's menu hint would lie (the row
    // verbs ride the same gate — the seated row's keys, not the
    // tree's).
    assert!(table_hints(Half::Tree, 1, alive, false, false, false).is_none());

    // Both gates open: the legs in order, the row verbs behind the
    // nav set — the pin leg speaking the bit's direction (the
    // at-rest pinless shape summons), the restart leg uniform over
    // the daemon's gate.
    let hints = table_hints(Half::Table, 1, alive, false, false, false).expect("both legs speak");
    assert_eq!(
        words(&hints),
        "↑/↓ select · / search · enter menu · space presets · p pin · r restart"
    );

    // THE ROW'S STATES: the pin bit flips the toggle leg's word;
    // the gate states (Alive, Degraded, Crashed, DepsFailed) keep
    // the uniform `r restart`; the at-rest and in-motion states
    // hide it — Idle and Banished the pinless rest, a walk in
    // motion the watchdog's own work (the pane rule's set, whole).
    let mut pinned = summary("web", State::Alive);
    pinned.pinned = true;
    let hints = table_hints(
        Half::Table,
        1,
        Some(crate::tui::dashboard::Entry::Process(&pinned)),
        false,
        false,
        false,
    )
    .expect("the pinned row");
    assert_eq!(
        words(&hints),
        "↑/↓ select · / search · enter menu · space presets · p unpin · r restart"
    );
    for state in &[
        State::Degraded(crate::entity::DegradedReason::Check),
        State::Crashed(CrashReason::SpawnFailed),
    ] {
        let row = summary("corpse", state.clone());
        let hints = table_hints(
            Half::Table,
            1,
            Some(crate::tui::dashboard::Entry::Process(&row)),
            false,
            false,
            false,
        )
        .expect("the gated row");
        assert_eq!(
            words(&hints),
            "↑/↓ select · / search · enter menu · space presets · p pin · r restart",
            "{state:?} keeps the uniform restart leg"
        );
    }
    let failed = summary("held", State::DepsFailed);
    let hints = table_hints(
        Half::Table,
        1,
        Some(crate::tui::dashboard::Entry::Process(&failed)),
        false,
        false,
        false,
    )
    .expect("the held row");
    assert_eq!(
        words(&hints),
        "↑/↓ select · / search · enter menu · space presets · p pin · r restart"
    );
    for state in &[State::Idle, State::Banished, State::Summoning, State::Dying] {
        let row = summary("rest", state.clone());
        let hints = table_hints(
            Half::Table,
            1,
            Some(crate::tui::dashboard::Entry::Process(&row)),
            false,
            false,
            false,
        )
        .expect("the seated row");
        assert_eq!(
            words(&hints),
            "↑/↓ select · / search · enter menu · space presets · p pin",
            "{state:?} hides the restart leg"
        );
    }

    // THE MODE'S OWN FACE: while the search mode owns the half, the
    // standing legs hide whole — the two verbs alone, in that order
    // (the needle keeps its slot; the state gates yield to the mode).
    let hints =
        table_hints(Half::Table, 1, alive, true, false, false).expect("the mode owns the slot");
    assert_eq!(
        words(&hints),
        "esc cancel · enter submit",
        "the mode's two verbs, the standing legs hidden whole"
    );
    let hints =
        table_hints(Half::Tree, 1, None, true, false, false).expect("the mode outranks the gates");
    assert_eq!(words(&hints), "esc cancel · enter submit");

    // A MODAL UP: the slot hides whole — every leg gone whatever
    // its own gates say (the arrows and Enter answer the modal).
    assert!(table_hints(Half::Table, 1, alive, false, false, true).is_none());
    assert!(table_hints(Half::Table, 1, None, false, false, true).is_none());
    assert!(table_hints(Half::Tree, 1, None, false, false, true).is_none());
}

/// THE HINT SLOT'S GEOMETRY: both slots' chrome (cap, `══` pair,
/// four airs) rides around the hints and the needle; the hints
/// truncate FIRST (the cut never splits a glyph) and retire whole
/// when nothing fits — the needle keeps the row's job; below its own
/// floor the row runs bare, today's law.
#[test]
fn the_bottom_rule_carries_the_hints_truncating_them_first() {
    use ratatui::text::Span;

    let hints = crate::tui::hint::compose(&[("↑/↓", "select")], None);
    let glyphs = |line: Line<'static>| -> String {
        line.spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect()
    };

    // Both slots at 80: `─══ ↑/↓ select ═══════════ ↑ 3 ══─`, the
    // line landing exactly on the width.
    let line = bottom_rule(Some(&hints), Some(Span::raw("↑ 3")), 80);
    assert_eq!(
        glyphs(line),
        format!("─══ ↑/↓ select {} ↑ 3 ══─", "═".repeat(80 - 10 - 10 - 3)),
        "the hints hug the left, the needle the right"
    );

    // Narrow: the hints cut first — whole spans until one splits —
    // and the rule stays cell-exact (the body spends nothing here:
    // the slots take the row).
    let line = bottom_rule(Some(&hints), Some(Span::raw("↑ 3")), 21);
    assert_eq!(glyphs(line), "─══ ↑/↓ sele  ↑ 3 ══─");

    // Below the hints' fit: they retire whole — the needle alone.
    let line = bottom_rule(Some(&hints), Some(Span::raw("↑ 3")), 13);
    let text = glyphs(line);
    assert!(!text.contains("↑/"), "the hints retire whole: {text:?}");
    assert!(text.contains("↑ 3"), "the needle keeps the row: {text:?}");

    // Below the needle's floor: the row runs bare, today's law.
    let line = bottom_rule(Some(&hints), Some(Span::raw("↑ 3")), 10);
    assert_eq!(glyphs(line), format!("─{}─", "═".repeat(8)));
}

/// THE SPACE LEG HIDES BELOW TWO PRESETS: the count is the gate — a
/// chooser of one has nothing to choose, `default` or not, and a
/// hint never advertises what cannot work (the keybind-table law).
/// The rest of the row keeps its own shape and order; the
/// two-preset rows speak the standing matrix (the pins above).
#[test]
fn the_space_leg_hides_below_two_presets() {
    let words = |legs: &[(&str, &str)]| -> String {
        legs.iter()
            .map(|(key, action)| format!("{key} {action}"))
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let mut one = summary("api", State::Alive);
    one.presets = vec![crate::wire::PresetSummary {
        name: PresetName::new("default"),
        depends_on: Vec::new(),
        deferred: false,
    }];
    let hints = table_hints(
        Half::Table,
        1,
        Some(crate::tui::dashboard::Entry::Process(&one)),
        false,
        false,
        false,
    )
    .expect("the nav legs stand");
    assert_eq!(
        words(&hints),
        "↑/↓ select · / search · enter menu · p pin · r restart",
        "the space leg vacates, the rest keep their order"
    );
}

/// THE TITLE'S HOVER VOICE: the pointer resting on a rule row arms
/// the title CYAN — the working color, over the dim receding and the
/// focus's bold alike — and HOVER WINS where the voices coincide
/// (cyan bold). The grammar keeps its shape whole (the title span
/// alone restyles); no hover and no focus is the dim rule the
/// narrow-cascade tests pin.
#[test]
fn the_title_hover_speaks_cyan_and_wins_over_the_focus() {
    let title = |focused: bool, hovered: bool| -> ratatui::style::Style {
        top_rule("tree", None, None, None, focused, hovered, 80).spans[2].style
    };

    // THE LADDER: dim resting → bold focused → cyan hovered → cyan
    // bold when the pointer rests on the FOCUSED half's rule.
    let resting = title(false, false);
    assert!(
        !resting.add_modifier.contains(Modifier::BOLD) && resting.fg.is_none(),
        "the resting title stays dim and colorless"
    );
    let focused = title(true, false);
    assert!(
        focused.add_modifier.contains(Modifier::BOLD) && focused.fg.is_none(),
        "the focus's bold keeps its colorless voice"
    );
    let hovered = title(false, true);
    assert_eq!(
        hovered.fg,
        Some(crate::tui::theme::working()),
        "the hover speaks the working cyan"
    );
    assert!(
        !hovered.add_modifier.contains(Modifier::BOLD),
        "hover alone does not borrow the focus's bold"
    );
    let both = title(true, true);
    assert_eq!(
        both.fg,
        Some(crate::tui::theme::working()),
        "the hover wins the color"
    );
    assert!(
        both.add_modifier.contains(Modifier::BOLD),
        "and keeps the focus's bold — cyan bold"
    );
}

/// THE SEARCH SPAN'S COMPOSER: the rule's info slot voice — the
/// input invisible while idle, WARN yellow over the query's window
/// while EDITING (no painted glyph — the terminal's own caret rides
/// at [`search_caret_cell`]'s cell), CARET (the category facts'
/// family) when SUBMITTED.
#[test]
fn the_search_span_speaks_the_mode_voices() {
    use crate::tui::search::Search;
    use crate::tui::theme;

    let mut search = Search::new();
    assert!(
        super::super::rules::search_span(&search, 20).is_none(),
        "idle: the input is invisible"
    );

    // Editing: WARN, the window whole under the budget — the paint
    // carries no glyph.
    search.open();
    let span = super::super::rules::search_span(&search, 20).expect("editing: the input speaks");
    assert_eq!(
        span.content.as_ref(),
        "/",
        "the bare input — the cursor is the seat, nothing painted"
    );
    assert_eq!(span.style.fg, Some(theme::warn()), "the attention voice");
    search.push('a');
    search.push('b');
    let span = super::super::rules::search_span(&search, 20).expect("editing: the input speaks");
    assert_eq!(span.content.as_ref(), "/ab", "the query whole");

    // THE CARET'S OFFSET IN THE RULE: the chrome measured to the
    // seat — the cap and the pair and the air (4), the title (9),
    // the join (3), the slash (1), the tail caret after "ab".
    let offset = super::super::rules::search_caret_cell(&search, 80, "processes".len() as u16, 0)
        .expect("editing: the seat");
    assert_eq!(offset, 4 + 9 + 3 + 1 + 2, "the seat after the 'b'");
    assert_eq!(
        super::super::rules::search_span(
            &search,
            super::super::rules::query_budget(80, "processes".len() as u16, 0)
        )
        .expect("the paint"),
        span,
        "the claim's own budget paints the same span"
    );

    // A rule that cannot fit the windowed span retires the claim —
    // [`top_rule`]'s gate runs the rule bare, the cursor belongs to
    // no one.
    assert!(
        super::super::rules::search_caret_cell(&search, 20, "processes".len() as u16, 0).is_none(),
        "the bare rule claims none"
    );

    // Submitted: CARET, no seat — a standing filter fact.
    search.submit();
    let span =
        super::super::rules::search_span(&search, 20).expect("submitted: the filter fact speaks");
    assert_eq!(span.content.as_ref(), "/ab");
    assert_eq!(span.style.fg, Some(theme::caret()), "the facts family");
    assert!(
        super::super::rules::search_caret_cell(&search, 80, "processes".len() as u16, 0).is_none(),
        "the standing fact claims no cursor"
    );

    // The rule itself: the span rides after the facts.
    let line = top_rule("processes", None, Some(span), None, false, false, 80);
    let joined: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert!(
        joined.contains("processes · /ab"),
        "the search rides the info slot behind the title: {joined}"
    );
}

/// THE RENDER RECORDS THE CLAIM: while the table's mode edits, the
/// render writes the absolute cell the terminal's cursor parks at —
/// the rule slot's own (the view clears the field each frame and
/// claims it at the tail; a mode off leaves None behind).
#[test]
fn the_render_records_the_caret_claim_while_the_mode_edits() {
    let world: [ProcessSummary; 5] = std::array::from_fn(|index| {
        let mut summary = summary(&format!("p{index}"), State::Alive);
        summary.pid = Some(index as u32 + 1);
        summary
    });
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, Vec::new());
    let stats = StatsFrame {
        sampled_at_ms: 1,
        processes: Vec::new(),
    };

    // The mode on, nothing typed: the claim — the rule slot's seat
    // (the chrome's four, the title's nine, the join's three, the
    // slash) on the rule's own row.
    driver.table_search.open();
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let backend = TestBackend::new(80, 40);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            let area = frame.area();
            render(
                frame.buffer_mut(),
                area,
                &world,
                &stats,
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");
    let claim = driver.search_caret.expect("editing records the claim");
    assert_eq!(claim.1, driver.table_area.y, "the rule's row");
    assert_eq!(
        claim.0,
        driver.table_area.x + 4 + 9 + 3 + 1,
        "the seat after the slash"
    );

    // The mode off: the render leaves the cleared field alone (the
    // standing fact claims no cursor).
    driver.table_search.submit();
    driver.search_caret = None;
    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    terminal
        .draw(|frame| {
            let area = frame.area();
            render(
                frame.buffer_mut(),
                area,
                &world,
                &stats,
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");
    assert!(
        driver.search_caret.is_none(),
        "the standing fact claims no cursor"
    );
}

/// THE NEEDLE KEEPS ITS SLOT THROUGH THE MODE: the mode's legs
/// replace the hints in the bottom rule's left slot, the scroll
/// needle hugging the right cap beside them — it is position, not a
/// keybind.
#[test]
fn the_needle_keeps_its_slot_through_the_mode_legs() {
    let needle = |count: usize| {
        Span::styled(
            format!("↑ {count}"),
            Style::new().add_modifier(Modifier::DIM),
        )
    };
    let legs = vec![("esc", "cancel"), ("enter", "submit")];
    let line = bottom_rule(
        Some(&crate::tui::hint::compose(&legs, None)),
        Some(needle(3)),
        80,
    );
    let joined: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert!(
        joined.contains("esc cancel · enter submit"),
        "the mode's two verbs alone: {joined}"
    );
    assert!(joined.contains("↑ 3"), "the needle kept its slot: {joined}");
}
