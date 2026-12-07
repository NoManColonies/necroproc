//! The dashboard's rule-face tests: the composed grammar's far-cap
//! arithmetic, the net facts' render gate, and the hint slot the
//! table half's bottom rule carries — the model without a
//! terminal.

use super::*;

use ratatui::text::Line;

/// THE RULES REACH THE FAR CAP: the composed grammar spends six
/// cells of chrome around its information, so the `═` body runs
/// exactly to the width and the trailing `─` cap lands on the last
/// column — never clipped off the edge. The scrolled half's
/// needle hugs that same far cap.
#[test]
fn the_rules_reach_the_far_cap() {
    let world: [ProcessSummary; 10] = std::array::from_fn(|index| {
        let mut summary = summary(&format!("p{index:02}"), State::Alive);
        summary.pid = Some(index as u32 + 1);
        summary
    });
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world);
    driver.tree_scroll = 5;
    // The table seeded scrolled too: its needle's home is the BOTTOM
    // rule — the geography the render pins below.
    driver.table_scroll = 5;
    // THE LINK IN THE RULE: a frame carrying real rates — the rule's
    // facts are the humanized rate face's law too.
    let stats = StatsFrame {
        sampled_at_ms: 1,
        processes: Vec::new(),
        net_up_bps: 340,
        net_down_bps: 1200,
    };

    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let backend = TestBackend::new(80, 20);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
                &world,
                &stats,
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");
    let screen = screen(&terminal);

    // Ten roots in a nine-row body: the clamp settles the offset at
    // 1, and the top rule grows the needle — the tree's ONE rule now
    // (the bottom border retired; the body grew the freed row), the
    // needle hugging its right cap.
    assert_eq!(driver.tree_scroll, 1, "the clamp held");
    assert!(
        screen[0].ends_with(" ↑ 1 ══─"),
        "the needle rides the tree's top rule's tail: {:?}",
        screen[0]
    );
    assert!(
        screen[9].contains("p09"),
        "the body grew the freed row — the last visible root sits where the rule was: {:?}",
        screen[9]
    );
    assert!(
        screen[10].contains("net ↓ 1.2 KiB/s ↑ 340 B/s"),
        "the table's rule carries the daemon-wide link: {:?}",
        screen[10]
    );
    assert!(
        screen[10].ends_with('─'),
        "the table's top rule still reaches the far cap: {:?}",
        screen[10]
    );
    assert!(
        screen[19].ends_with(" ↑ 3 ══─"),
        "the table's needle keeps its bottom-rule home: {:?}",
        screen[19]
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
    let line = top_rule("tree", None, needle(2), false, 80);
    assert_eq!(
        glyphs(line),
        format!("─══ tree {} ↑ 2 ══─", "═".repeat(80 - 10 - 4 - 3)),
        "the needle hugs the right cap behind its air"
    );

    // The body's floor is nothing: exactly the slot's fit, the two
    // airs merge around the vanished body.
    let line = top_rule("tree", None, needle(2), false, 17);
    assert_eq!(glyphs(line), "─══ tree  ↑ 2 ══─");

    // Below the tail's fit: the tail retires whole — today's rule
    // runs on (six chrome cells, the body back to its own floor).
    let line = top_rule("tree", None, needle(2), false, 16);
    assert_eq!(
        glyphs(line),
        format!("─══ tree {}─", "═".repeat(16 - 6 - 4)),
        "the needle rather retires than cramps"
    );

    // And the mid-zone law stands under the tail too: below the
    // rule's minimum the title retires, the row runs bare.
    let line = top_rule("tree", None, needle(2), false, 11);
    assert_eq!(glyphs(line), format!("─{}─", "═".repeat(9)));

    // The table passes None — its rule wears today's grammar at any
    // width, the needle's home the bottom rule.
    let line = top_rule("processes", None, None, false, 80);
    assert_eq!(
        glyphs(line),
        format!("─══ processes {}─", "═".repeat(80 - 6 - 9))
    );
}

/// THE GATE'S RENDER FACE: an all-at-rest world renders the table's
/// rule TITLE-ONLY — no net facts, the line still reaching the far
/// cap — and the same frame with one runner restores today's face
/// (the shown face's own pin is the far-cap test above; the E2E
/// fixtures run alive, so their net needles stand untouched).
#[test]
fn the_table_rule_hides_the_net_facts_while_the_horde_rests() {
    let world: [ProcessSummary; 3] =
        std::array::from_fn(|index| summary(&format!("p{index:02}"), State::Idle));
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world);
    // Real rates in the frame — the gate hides the DISPLAY, the
    // sampling never stops.
    let stats = StatsFrame {
        sampled_at_ms: 1,
        processes: Vec::new(),
        net_up_bps: 340,
        net_down_bps: 1200,
    };

    let mut hits = Vec::new();
    let mut sink = crate::tui::hint::HintSink::new(
        crate::tui::hint::HintSurface::TableRule,
        None,
        false,
        &mut hits,
    );
    let backend = TestBackend::new(80, 20);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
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
    assert!(
        !resting[10].contains("net ↓"),
        "the resting horde hides the link: {:?}",
        resting[10]
    );
    assert!(
        resting[10].contains("══ processes ══"),
        "the rule is title-only, the word in exactly one space of air each side: {:?}",
        resting[10]
    );
    assert!(
        resting[10].ends_with('─'),
        "the title-only rule still reaches the far cap: {:?}",
        resting[10]
    );

    // One runner — the same frame, the rates unchanged — and the
    // facts return.
    let world = vec![summary("web", State::Alive)];
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world);
    terminal
        .draw(|frame| {
            render(
                frame,
                frame.area(),
                &world,
                &stats,
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");
    let running = screen(&terminal);
    assert!(
        running[10].contains("net ↓ 1.2 KiB/s ↑ 340 B/s"),
        "one runner restores the facts — the frame's rates unchanged: {:?}",
        running[10]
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
    let alive = Some(&alive);
    // Unfocused, cursorless, or an empty catalog: the slot spends
    // nothing.
    assert!(table_hints(Half::Tree, 1, None, false).is_none());
    assert!(table_hints(Half::Table, 0, None, false).is_none());

    // Focused over a living catalog, no cursor yet: the walk alone.
    let hints = table_hints(Half::Table, 1, None, false).expect("the focused table speaks");
    assert_eq!(words(&hints), "↑/↓ select");

    // A cursor WITHOUT the focus: nothing — Enter is the table
    // half's key, so the tree half's menu hint would lie (the row
    // verbs ride the same gate — the seated row's keys, not the
    // tree's).
    assert!(table_hints(Half::Tree, 1, alive, false).is_none());

    // Both gates open: the legs in order, the row verbs behind the
    // nav set — the pin leg speaking the bit's direction (the
    // at-rest pinless shape summons), the restart leg uniform over
    // the daemon's gate.
    let hints = table_hints(Half::Table, 1, alive, false).expect("both legs speak");
    assert_eq!(
        words(&hints),
        "↑/↓ select · enter menu · space presets · p pin · r restart"
    );

    // THE ROW'S STATES: the pin bit flips the toggle leg's word;
    // the gate states (Alive, Degraded, Crashed, DepsFailed) keep
    // the uniform `r restart`; the at-rest and in-motion states
    // hide it — Idle and Banished the pinless rest, a walk in
    // motion the watchdog's own work (the pane rule's set, whole).
    let mut pinned = summary("web", State::Alive);
    pinned.pinned = true;
    let hints = table_hints(Half::Table, 1, Some(&pinned), false).expect("the pinned row");
    assert_eq!(
        words(&hints),
        "↑/↓ select · enter menu · space presets · p unpin · r restart"
    );
    for state in &[State::Degraded, State::Crashed(CrashReason::SpawnFailed)] {
        let row = summary("corpse", state.clone());
        let hints = table_hints(Half::Table, 1, Some(&row), false).expect("the gated row");
        assert_eq!(
            words(&hints),
            "↑/↓ select · enter menu · space presets · p pin · r restart",
            "{state:?} keeps the uniform restart leg"
        );
    }
    let failed = summary("held", State::DepsFailed);
    let hints = table_hints(Half::Table, 1, Some(&failed), false).expect("the held row");
    assert_eq!(
        words(&hints),
        "↑/↓ select · enter menu · space presets · p pin · r restart"
    );
    for state in &[State::Idle, State::Banished, State::Summoning, State::Dying] {
        let row = summary("rest", state.clone());
        let hints = table_hints(Half::Table, 1, Some(&row), false).expect("the seated row");
        assert_eq!(
            words(&hints),
            "↑/↓ select · enter menu · space presets · p pin",
            "{state:?} hides the restart leg"
        );
    }

    // A MODAL UP: the slot hides whole — every leg gone whatever
    // its own gates say (the arrows and Enter answer the modal).
    assert!(table_hints(Half::Table, 1, alive, true).is_none());
    assert!(table_hints(Half::Table, 1, None, true).is_none());
    assert!(table_hints(Half::Tree, 1, None, true).is_none());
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
    one.presets = vec![PresetName::new("default")];
    let hints = table_hints(Half::Table, 1, Some(&one), false).expect("the nav legs stand");
    assert_eq!(
        words(&hints),
        "↑/↓ select · enter menu · p pin · r restart",
        "the space leg vacates, the rest keep their order"
    );
}
