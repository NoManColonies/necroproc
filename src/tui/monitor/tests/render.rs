use super::*;

use crate::cli::glyphs::Glyphs;
use crate::cli::glyphs::Spinner;

/// The plain cycle — the ASCII column's own face, the roll's
/// identity: the test stands in for a rolled face deterministically.
static PLAIN: Spinner = Spinner {
    glyphs: crate::cli::throb::CYCLE,
    colors: &[],
    success: "\u{2714}",
    failure: "\u{10102}",
};

/// The same arc with a color — the themed columns' law, one color in
/// the test.
static COLORED: Spinner = Spinner {
    glyphs: crate::cli::throb::CYCLE,
    colors: &[anstyle::Color::Ansi(anstyle::AnsiColor::Red)],
    success: "\u{2714}",
    failure: "\u{10102}",
};

#[test]
fn an_idle_strip_is_just_the_name_and_the_state() {
    let text = words(&strip(&summary("api", State::Idle), &Glyphs::ASCII));
    assert_eq!(text, "api · idle");
}

/// THE PIN'S SUFFIX ON THE TITLE: the chosen's pinned bit rides the
/// name — the same face every pinned surface wears (the palette's
/// glyph in the CLI pin vocabulary's blue), between the name and the
/// fact chain, never stranded at the tail; the unpinned carries
/// nothing. The suffix is the pinned fact's home on the monitor pane.
#[test]
fn the_pinned_title_suffixes_the_name_on_both_palettes() {
    let mut pinned = summary("api", State::Idle);
    pinned.pinned = true;

    let ascii = strip(&pinned, &Glyphs::ASCII);
    assert_eq!(
        words(&ascii),
        "api * · idle",
        "the ASCII pin suffixes the name, the chain after it"
    );
    let suffix = ascii.get(1).expect("the suffix span");
    assert_eq!(
        suffix.style.fg,
        Some(ratatui::style::Color::Blue),
        "the pin rides the CLI pin vocabulary's blue"
    );

    let nerd = strip(&pinned, &Glyphs::NERD);
    assert_eq!(
        words(&nerd),
        "api \u{f08d} · idle",
        "the Nerd thumbtack suffixes the same seat"
    );

    // The chain keeps its grammar: with live facts the suffix still
    // hugs the name — pid after the state, the chain's own order.
    let mut live = summary("api", State::Alive);
    live.pinned = true;
    live.pid = Some(4211);
    assert_eq!(
        words(&strip(&live, &Glyphs::ASCII)),
        "api * · alive · pid 4211"
    );
}

/// The health fact's strip law: a checked attempt's pending rides
/// the row's end in the dim fact style — the news the lifecycle
/// state cannot speak (an `alive` process still checking); none and
/// healthy stay quiet, and a FAILED check is the state's own word
/// now (`degraded health`, the one dialect) — the strip adds
/// nothing.
#[test]
fn the_strip_suffixes_the_health_fact_only_when_it_is_news() {
    let mut alive = summary("api", State::Alive);
    alive.pid = Some(4211);
    alive.health = crate::entity::Health::Pending;
    assert_eq!(
        words(&strip(&alive, &Glyphs::ASCII)),
        "api · alive · pid 4211 · pending",
        "the pending attempt carries its fact"
    );
    alive.health = crate::entity::Health::Failed;
    assert_eq!(
        words(&strip(&alive, &Glyphs::ASCII)),
        "api · alive · pid 4211",
        "a failed check is the state's own word — the strip adds nothing"
    );
    alive.health = crate::entity::Health::Healthy;
    assert_eq!(
        words(&strip(&alive, &Glyphs::ASCII)),
        "api · alive · pid 4211",
        "the latch is the quiet default"
    );
    alive.health = crate::entity::Health::None;
    assert_eq!(
        words(&strip(&alive, &Glyphs::ASCII)),
        "api · alive · pid 4211"
    );
}

/// The horde summary: the whole world at a glance, in
/// five buckets, only the non-empty ones spending cells — each
/// wearing its glyph beside its count: alive `●` green, in-flight
/// the throbber's two frames cyan, degraded `●` warning-yellow
/// (BEFORE crashed — the state's own unwell news), crashed `◉` RED
/// (the operator's palette for the glance), idle `○` dim with the
/// stopped resting there. The crashed report lives HERE (the horde
/// row's move); the strip above stays bare.
#[test]
fn the_horde_summary_speaks_the_world_in_five_glyphed_buckets() {
    use super::horde_spans;

    // An empty catalog: silence — the rule below names it.
    assert!(horde_spans(&[], 0, 0, &PLAIN).is_empty());

    // Elision: only the living, no empty buckets — the glyph rides
    // the count.
    assert_eq!(
        words(&horde_spans(&[summary("api", State::Alive)], 0, 0, &PLAIN)),
        "● 1 alive"
    );

    // The mixed world, in the fixed bucket order: `●` alive green,
    // then the work-in-flight transits (`Summoning`, `Rising`,
    // `Dying` — something is happening) walking the throbber's two
    // frames in cyan, `●` degraded warning-yellow (its own bucket,
    // before crashed — unwell is news alive cannot carry), `◉`
    // crashed red, and the WIDE `○` idle bucket dim (the stopped
    // `Banished` rests there). The deps-failed hold stays
    // corpse-classified.
    let mut stopped = summary("choir", State::Banished);
    stopped.restarts = 1;
    let world = [
        summary("api", State::Alive),
        summary("web", State::Alive),
        summary(
            "unwell",
            State::Degraded(crate::entity::DegradedReason::Check),
        ),
        summary("seed", State::Summoning),
        summary("sprout", State::Rising),
        summary("ghost", State::Dying),
        summary("db", State::Crashed(CrashReason::Exited(None))),
        summary("monk", State::Idle),
        summary("hut", State::Idle),
        stopped,
    ];
    // The resting frame (tick 0): the throbber at `○`.
    assert_eq!(
        words(&horde_spans(&world, 0, 0, &PLAIN)),
        "● 2 alive · ○ 3 in-progress · ● 1 degraded · ◉ 1 crashed · ○ 3 idle",
        "degraded speaks its own bucket, before crashed"
    );
    // The beat frame (tick 1): the in-flight bucket alone flips to
    // `◉` — the parity is the beat counter's, every other bucket
    // stills.
    assert_eq!(
        words(&horde_spans(&world, 1, 0, &PLAIN)),
        "● 2 alive · ◉ 3 in-progress · ● 1 degraded · ◉ 1 crashed · ○ 3 idle",
        "the throbber's beat frame flips only the in-flight glyph"
    );

    // The buckets wear their colors: alive green, in-flight cyan,
    // degraded warning-yellow, crashed red, idle dim — each glyph
    // riding its bucket's own color (one span per bucket).
    let spans = horde_spans(&world, 3, 0, &PLAIN);
    let bucket = |needle: &str| {
        spans
            .iter()
            .find(|span| span.content.contains(needle))
            .expect("the bucket speaks")
    };
    let find = |needle: &str| bucket(needle).style;
    assert_eq!(find("alive").fg, Some(ratatui::style::Color::Green));
    assert_eq!(
        find("in-progress").fg,
        Some(ratatui::style::Color::Cyan),
        "the transits speak cyan — the throbber's own hue"
    );
    assert_eq!(
        find("degraded").fg,
        Some(ratatui::style::Color::Yellow),
        "the unwell bucket wears the warning yellow"
    );
    assert_eq!(
        find("crashed").fg,
        Some(ratatui::style::Color::Red),
        "the glance speaks red, not the strip's amber"
    );
    assert!(find("idle").fg.is_none() && find("idle").add_modifier.contains(Modifier::DIM));

    // The glyphs themselves: the fixed count-line faces (not the
    // palette's row glyphs), one per bucket — at the odd tick the
    // in-flight bucket rides the beat frame `◉`.
    assert!(bucket("2 alive").content.starts_with("● "));
    assert!(
        bucket("3 in-progress").content.starts_with("◉ "),
        "the beat frame rides the bucket"
    );
    assert!(bucket("1 degraded").content.starts_with("● "));
    assert!(bucket("1 crashed").content.starts_with("◉ "));
    assert!(bucket("3 idle").content.starts_with("○ "));
}

/// The horde's elision: the empty buckets spend nothing — a world
/// of livers only speaks one bucket, a world of corpses only
/// theirs, and the separators ride only between spoken buckets.
#[test]
fn the_horde_summary_elides_the_empty_buckets_whatever_the_beat() {
    use super::horde_spans;

    // Only the corpses: the crashed bucket alone, both frames.
    let corpses = [summary("db", State::Crashed(CrashReason::Exited(None)))];
    assert_eq!(words(&horde_spans(&corpses, 0, 0, &PLAIN)), "◉ 1 crashed");
    assert_eq!(words(&horde_spans(&corpses, 1, 0, &PLAIN)), "◉ 1 crashed");

    // Only the transits: the in-flight bucket alone — the glyph's
    // parity IS the whole row's change between frames.
    let stage = [summary("seed", State::Summoning)];
    assert_eq!(words(&horde_spans(&stage, 0, 0, &PLAIN)), "○ 1 in-progress");
    assert_eq!(words(&horde_spans(&stage, 1, 0, &PLAIN)), "◉ 1 in-progress");

    // The stopped rest in the WIDE idle bucket under their own
    // glyph.
    let quiet = [summary("hut", State::Banished)];
    assert_eq!(words(&horde_spans(&quiet, 0, 0, &PLAIN)), "○ 1 idle");

    // The unwell alone: the degraded bucket under its own yellow
    // face.
    let unwell = [summary(
        "api",
        State::Degraded(crate::entity::DegradedReason::Check),
    )];
    assert_eq!(words(&horde_spans(&unwell, 0, 0, &PLAIN)), "● 1 degraded");
}

/// THE BACKGROUND THROBBER: the registry's voice on the summary
/// line, speaking the WALK-THROBBER — the progress dialog's own
/// rolled spinner face (the crate's single throbber), not the state
/// dot. The pins: present exactly while the feed counts an in-flight
/// operation, absent the moment the list empties (glyph and label
/// alike — it never wears an outcome), the count pluralized
/// honestly, the label the plan's own words, the face's frames
/// turning by the tick (the cycle wraps — the world tick only ever
/// counts), the bucket LAST (the horde speaks first, the daemon's
/// background work after), the glyph span in the face's own color
/// and the label bare (the dialog title's exact law).
#[test]
fn the_background_throbber_counts_the_registry() {
    use super::horde_spans;

    let world = [
        summary("api", State::Alive),
        summary("db", State::Crashed(CrashReason::Exited(None))),
    ];

    // ABSENT when the registry is empty — the world's buckets alone,
    // nothing appended.
    assert_eq!(
        words(&horde_spans(&world, 0, 0, &PLAIN)),
        "● 1 alive · ◉ 1 crashed",
        "the empty registry spends no cells"
    );

    // PRESENT with one in-flight operation, LAST in the bucket
    // order, the plain cycle's first stroke, the singular label.
    assert_eq!(
        words(&horde_spans(&world, 0, 1, &PLAIN)),
        "● 1 alive · ◉ 1 crashed · - 1 Pending background task",
    );

    // THE CYCLE TURNS: each pulse advances the world tick once and
    // the face walks its own arc, wrapping — tick 1 `\`, tick 3 `/`,
    // tick 4 back to `-`.
    assert_eq!(
        words(&horde_spans(&world, 1, 1, &PLAIN))
            .split(" · ")
            .last()
            .expect("the bucket speaks"),
        "\\ 1 Pending background task",
        "the face's second stroke rides tick 1"
    );
    assert_eq!(
        words(&horde_spans(&world, 3, 2, &PLAIN))
            .split(" · ")
            .last()
            .expect("the bucket speaks"),
        "/ 2 Pending background tasks",
        "the cycle's fourth stroke, pluralized honestly"
    );
    assert_eq!(
        words(&horde_spans(&world, 4, 1, &PLAIN))
            .split(" · ")
            .last()
            .expect("the bucket speaks"),
        "- 1 Pending background task",
        "the fifth pulse is the first stroke again"
    );

    // THE COLOR LAW, the dialog title's own: the glyph span rides
    // the face's color for the tick, the label bare beside it —
    // here a colored test face standing in for a rolled one.
    let spans = horde_spans(&world, 0, 1, &COLORED);
    let glyph_span = spans
        .iter()
        .find(|span| span.content == "-")
        .expect("the throbber's glyph speaks");
    assert_eq!(
        glyph_span.style.fg,
        Some(ratatui::style::Color::Red),
        "the glyph wears the face's color"
    );
    let label = spans
        .iter()
        .find(|span| span.content.contains("Pending background task"))
        .expect("the label speaks");
    assert_eq!(
        label.style.fg, None,
        "the label rides bare — the prose's own law"
    );
}

#[test]
fn an_alive_strip_carries_the_live_facts() {
    let mut api = summary("api", State::Alive);
    api.pid = Some(4211);
    api.uptime_ms = Some(65_000);
    api.active_preset = Some(PresetName::new("production"));
    assert_eq!(
        words(&strip(&api, &Glyphs::ASCII)),
        "api · alive · pid 4211 · up 1m · [production]"
    );
}

/// A degraded strip: the word is the state's word — `degraded
/// health` is the failing check's whole voice (the one dialect; the
/// strip adds no second saying) — and the pid and uptime STILL FLOW
/// (the child runs).
#[test]
fn a_degraded_strip_keeps_the_live_facts_and_speaks_the_fact() {
    let mut api = summary("api", State::Degraded(crate::entity::DegradedReason::Check));
    api.pid = Some(4211);
    api.uptime_ms = Some(65_000);
    api.health = crate::entity::Health::Failed;
    assert_eq!(
        words(&strip(&api, &Glyphs::ASCII)),
        "api · degraded health · pid 4211 · up 1m",
        "yellow word, live facts — the state's own word, no second saying"
    );
    // The palette: degraded keeps the warning yellow; the corpse
    // speaks its OWN red now — glyph and word together (the crashed
    // law), the split the glyph swap made.
    assert_eq!(
        state_style(State::Degraded(crate::entity::DegradedReason::Check)),
        state_style(State::DepsFailed),
        "degraded and the deps-failed hold share the warning yellow"
    );
    assert_ne!(
        state_style(State::Degraded(crate::entity::DegradedReason::Check)),
        state_style(State::Crashed(CrashReason::Exited(None))),
        "the corpse is no longer the warning yellow"
    );
    assert_ne!(
        state_style(State::Degraded(crate::entity::DegradedReason::Check)),
        state_style(State::Alive),
        "degraded is not the green glance"
    );
}

#[test]
fn a_restarted_strip_counts_its_attempts() {
    let mut ghost = summary("ghost", State::Crashed(CrashReason::Exited(Some(7))));
    ghost.restarts = 1;
    assert_eq!(
        words(&strip(&ghost, &Glyphs::ASCII)),
        "ghost · crashed — exited (code 7) · attempt #2"
    );
}

#[test]
fn the_state_colors_speak_their_roles() {
    assert_eq!(state_style(State::Alive).fg, Some(Color::Green));
    assert_eq!(state_style(State::Summoning).fg, Some(Color::Cyan));
    assert_eq!(state_style(State::Rising).fg, Some(Color::Cyan));
    assert_eq!(
        state_style(State::Crashed(CrashReason::SpawnFailed)).fg,
        Some(Color::Red),
        "the corpse speaks its own red — glyph and word together"
    );
    assert_eq!(
        state_style(State::Degraded(crate::entity::DegradedReason::Check)).fg,
        Some(Color::Yellow),
        "the warning stays yellow"
    );
    assert_eq!(
        state_style(State::DepsFailed).fg,
        Some(Color::Yellow),
        "the held closure is a warning, not a corpse"
    );
    for quiet in [State::Idle, State::Banished, State::Dying] {
        let style = state_style(quiet);
        assert_eq!(style.fg, None);
        assert!(style.add_modifier.contains(Modifier::DIM));
    }
}

#[test]
fn the_name_is_bold_and_the_state_carries_its_style() {
    let spans = strip(&summary("api", State::Alive), &Glyphs::ASCII);
    assert!(spans[0].style.add_modifier.contains(Modifier::BOLD));
    assert_eq!(spans[2].style, state_style(State::Alive));
}

#[test]
fn the_top_rule_hugs_the_strip_to_the_left_edge() {
    let line = top_border(Some(&info()), 80);
    // The ruling's shape: the strip hugs the left behind `==`, one
    // space of air each side, the fill running the rest of the way
    // to the right cap — 63 `=` for 11 cells of strip.
    assert_eq!(
        glyphs(&line),
        format!("─══ api · alive {}─", "═".repeat(63))
    );
    // The chrome recedes dim; the info spans keep the strip styles.
    let spans = &line.spans;
    assert_eq!(spans.len(), 9);
    for (at, what) in [
        (0, "cap"),
        (1, "left anchor"),
        (6, "right space"),
        (7, "fill"),
        (8, "cap"),
    ] {
        assert!(
            spans[at].style.add_modifier.contains(Modifier::DIM),
            "the {what} recedes dim"
        );
    }
    assert_eq!(spans[3].content, "api");
    assert!(spans[3].style.add_modifier.contains(Modifier::BOLD));
    assert_eq!(spans[4].content, " · ");
    assert_eq!(spans[4].style, Style::new(), "raw spans ride raw");
    assert_eq!(spans[5].style, Style::new().fg(Color::Green));
}

#[test]
fn the_bottom_rule_speaks_the_scroll_state_at_the_right_edge() {
    // At the present: the live tail. Walked back N rows: the arrow
    // names the walk. Both hug the right — the fill runs from the
    // left cap, `==` closes before the right one.
    assert_eq!(
        glyphs(&bottom_border(None, 0, 80)),
        format!("─{} live tail ══─", "═".repeat(65))
    );
    assert_eq!(
        glyphs(&bottom_border(None, 6, 80)),
        format!("─{} history ↑ 6 ══─", "═".repeat(63))
    );
    // The state is chrome-speak: dim like the fill it interrupts.
    let line = bottom_border(None, 3, 80);
    let mid = line
        .spans
        .iter()
        .find(|span| span.content.contains("history"))
        .expect("the rule names the walk");
    assert!(mid.style.add_modifier.contains(Modifier::DIM));
}

/// The bottom rule's hint slot: the chosen process's own verbs hug
/// the LEFT edge behind `══`, the scroll word keeps the right; at
/// narrow widths the hints truncate FIRST (the cut never splits a
/// glyph), retiring whole when nothing fits.
#[test]
fn the_bottom_rule_carries_the_hints_at_the_left_edge() {
    let legs = process_hints(Some(&summary("api", State::Alive)), false, 0, 0).unwrap();
    let hints = crate::tui::hint::compose(&legs, None);
    // The alive chosen's set: `─══ space presets · p pin · r restart
    // ═════ live tail ══─`, cell-exact at 80.
    let line = bottom_border(Some(&hints), 0, 80);
    assert_eq!(
        glyphs(&line),
        format!(
            "─══ {} {} live tail ══─",
            "space presets · p pin · r restart",
            "═".repeat(80 - 10 - 9 - 33)
        ),
        "the hints hug the left, the scroll word the right"
    );

    // Narrow: the hints cut first — the cut never splits a glyph —
    // and the rule stays CELL-EXACT: the spans' widths sum to the
    // width whatever the cut.
    let line = bottom_border(Some(&hints), 0, 36);
    let text = glyphs(&line);
    assert!(
        text.starts_with("─══ space presets"),
        "the hints truncate first: {text:?}"
    );
    assert!(
        text.ends_with("live tail ══─"),
        "the scroll word keeps its slot: {text:?}"
    );
    {
        use unicode_width::UnicodeWidthStr;
        assert_eq!(text.width(), 36, "the rule is cell-exact through the cut");
    }
    assert!(
        !text.contains("restart"),
        "the cut spent the restart leg: {text:?}"
    );

    // Below the hints' fit: they retire whole — the scroll word
    // keeps the row (its alone-law shape, body and all).
    let line = bottom_border(Some(&hints), 0, 18);
    assert_eq!(glyphs(&line), "─═══ live tail ══─");

    // No chosen, no hints: the rule runs bare to its scroll word —
    // today's exact shape.
    assert_eq!(
        glyphs(&bottom_border(None, 0, 80)),
        glyphs(&bottom_border(None, 0, 80))
    );
    assert_eq!(
        glyphs(&bottom_border(None, 0, 80)),
        format!("─{} live tail ══─", "═".repeat(65))
    );
}

/// The panel's hint legs: the chosen process's own verbs, the
/// state-adaptive gates exactly as the old footer spoke them — the
/// presets leg riding a catalog of TWO OR MORE (the count is the
/// gate), the pin naming the
/// toggle's CURRENT action, the restart joining only where the
/// daemon would take the call, and no chosen process speaking
/// nothing.
#[test]
fn the_panel_hints_name_the_toggle_and_gate_the_restart() {
    // No chosen, no hints.
    assert!(process_hints(None, false, 0, 0).is_none());

    // The alive chosen: presets, the pin's action, the restart.
    assert_eq!(
        leg_words(&process_hints(Some(&summary("api", State::Alive)), false, 0, 0).unwrap()),
        "space presets · p pin · r restart"
    );
    // Pinned: the toggle's CURRENT action.
    let mut pinned = summary("api", State::Alive);
    pinned.pinned = true;
    assert_eq!(
        leg_words(&process_hints(Some(&pinned), false, 0, 0).unwrap()),
        "space presets · p unpin · r restart"
    );
    // DEGRADED keeps the restart (the whitelist law); the transits
    // and the quiet states hide it — the verb would 409.
    assert_eq!(
        leg_words(
            &process_hints(
                Some(&summary(
                    "api",
                    State::Degraded(crate::entity::DegradedReason::Check)
                )),
                false,
                0,
                0
            )
            .unwrap()
        ),
        "space presets · p pin · r restart",
        "the restart hint survives the degradation"
    );
    for state in [
        State::Idle,
        State::Summoning,
        State::Rising,
        State::Banished,
    ] {
        assert!(
            !leg_words(&process_hints(Some(&summary("api", state.clone())), false, 0, 0).unwrap())
                .contains("restart"),
            "no restart hint at {state:?} — the verb would 409"
        );
    }
    // The corpse's revive is the restart's own case.
    let corpse = summary("api", State::Crashed(CrashReason::Exited(Some(9))));
    assert!(leg_words(&process_hints(Some(&corpse), false, 0, 0).unwrap()).contains("r restart"));

    // A bare catalog drops the presets leg alone.
    let mut bare = summary("api", State::Alive);
    bare.presets.clear();
    assert_eq!(
        leg_words(&process_hints(Some(&bare), false, 0, 0).unwrap()),
        "p pin · r restart"
    );

    // A MODAL UP hides the slot whole — any modal, any state: the
    // keys the legs name answer the modal, not the pane (the rule
    // runs bare to its scroll word; the toggleable kinds' closing
    // legs speak from the footer alone).
    assert!(
        process_hints(Some(&summary("api", State::Alive)), true, 0, 0).is_none(),
        "the modal owns the keys — the slot hides whole"
    );
    assert!(
        process_hints(Some(&corpse), true, 0, 0).is_none()
            && process_hints(None, true, 0, 0).is_none(),
        "the modal law outranks every state's set, even no chosen"
    );
}

#[test]
fn narrow_widths_degrade_without_panic() {
    // At the rule's minimum shape the budget is spent: an 8-wide
    // pane keeps the `─══  ══─` skeleton and loses the words.
    let line = top_border(Some(&[Span::raw("api")]), 8);
    assert_eq!(glyphs(&line), "─══  ══─");
    // One col more buys one cell of words.
    assert_eq!(
        glyphs(&top_border(Some(&[Span::raw("api")]), 9)),
        "─══ a ══─"
    );
    // Below the shape the mid zone retires: bare body between the
    // caps, still honest, still dim.
    assert_eq!(glyphs(&top_border(None, 5)), "─═══─");
    assert_eq!(glyphs(&bottom_border(None, 3, 5)), "─═══─");
    assert_eq!(glyphs(&top_border(None, 2)), "──");
    assert_eq!(glyphs(&top_border(None, 1)), "─");
}

#[test]
fn the_cut_never_splits_a_glyph() {
    // The budget boundary can fall inside a multi-byte or wide
    // glyph: `unicode_truncate` keeps whole glyphs only, so the
    // rule's cells are exact and the pane never shows a broken
    // character.
    let line = top_border(Some(&[Span::raw("中中")]), 11);
    // Budget 3 fits one wide glyph (2 cells); the freed cell goes
    // back to the body — the rule stays cell-exact at 11.
    assert_eq!(glyphs(&line), "─══ 中 ═══─");
    let line = top_border(Some(&[Span::raw("history ↑ 12")]), 13);
    assert_eq!(glyphs(&line), "─══ histo ══─");
    // The mirror cuts the same way with the body on the left: the
    // scroll words are the bottom rule's narrow-pane victims.
    let line = bottom_border(None, 3, 11);
    assert_eq!(glyphs(&line), "─══ his ══─");
}

#[test]
fn the_span_truncation_keeps_whole_spans_then_cuts_one() {
    let info = info(); // "api" · " · " · "alive" — widths 3, 3, 5
    // A budget that swallows the first two spans whole and cuts
    // the third.
    let cut = truncate_spans(&info, 7);
    assert_eq!(
        cut.iter()
            .map(|s| s.content.to_string())
            .collect::<String>(),
        "api · a"
    );
    assert!(cut[0].style.add_modifier.contains(Modifier::BOLD));
    assert_eq!(cut[2].style, Style::new().fg(Color::Green));
    // An ample budget keeps everything; an empty one keeps nothing.
    assert_eq!(truncate_spans(&info, 80).len(), 3);
    assert!(truncate_spans(&info, 0).is_empty());
}

#[test]
fn the_wheel_scrolls_into_the_history_and_back_to_the_tail() {
    // 20 lines over a 6-row screen spill 14 into scrollback; the
    // live window opens on `line 15`. Three rows up, the window
    // opens on `line 12` — history that had left the screen. All
    // the way down again, the live tail is exactly where it was.
    let parser = history(20);
    assert_eq!(parser.screen().scrollback_len(), 14);
    assert_eq!(top_left(&parser), "l", "line 15 tops the live window");
    assert_eq!(
        parser.screen().cell(0, 6).expect("the cell").contents(),
        "5",
        "…which is `line 15`"
    );

    let parser = Mutex::new(parser);
    scroll_parser(&parser, 3);
    let screen = parser.lock().screen().clone();
    assert_eq!(screen.scrollback(), 3);
    assert_eq!(
        screen.cell(0, 6).expect("the cell").contents(),
        "2",
        "three rows up, the window opens on `line 12`"
    );

    scroll_parser(&parser, -50);
    let screen = parser.lock().screen().clone();
    assert_eq!(screen.scrollback(), 0, "the wheel returns to the tail");
    assert_eq!(
        screen.cell(0, 6).expect("the cell").contents(),
        "5",
        "and the live window opens on `line 15` again"
    );
}

#[test]
fn the_wheel_clamps_at_both_ends_of_the_history() {
    let parser = Mutex::new(history(20));
    scroll_parser(&parser, 1_000);
    let screen = parser.lock().screen().clone();
    assert_eq!(
        screen.scrollback(),
        screen.scrollback_len(),
        "far past the top, the window rests on the oldest row"
    );
    scroll_parser(&parser, -1_000);
    assert_eq!(
        parser.lock().screen().scrollback(),
        0,
        "far past the bottom, the live tail"
    );
    // The pure step underneath: saturating at zero, nothing fancy.
    assert_eq!(scrolled(5, -10), 0);
    assert_eq!(scrolled(5, 3), 8);
}

#[test]
fn scrolling_stays_pinned_while_the_child_prints() {
    // THE UX LAW the whole wheel rides on, straight from vt100's
    // grid: while the user sits scrolled back, new output grows the
    // scrollback OFFSET by the same count instead of dragging the
    // view down — the window stays glued to the content it shows.
    // (At offset 0 the view follows the tail, as a tail should.)
    let parser = Mutex::new(history(20));
    scroll_parser(&parser, 5);
    {
        let screen = parser.lock().screen().clone();
        assert_eq!(screen.scrollback(), 5);
        assert_eq!(
            screen.cell(0, 6).expect("the cell").contents(),
            "0",
            "the window opens on `line 10`"
        );
    }
    // Three more lines arrive while scrolled: the window must not
    // move — same content, offset grown by the same three.
    {
        let mut parser = parser.lock();
        parser.process(b"line 21\r\nline 22\r\nline 23\r\n");
    }
    let screen = parser.lock().screen().clone();
    assert_eq!(
        screen.scrollback(),
        8,
        "the offset grew with the scroll so the view stays pinned"
    );
    assert_eq!(
        screen.cell(0, 6).expect("the cell").contents(),
        "0",
        "still `line 10` at the top: nothing the child printed moved the view"
    );
}

/// THE PANE'S SPACE LEG HIDES BELOW TWO PRESETS: the count is the
/// gate — a chooser of one has nothing to choose, and the pane's
/// rule never advertises what cannot work (the keybind-table law).
/// The rest of the row keeps its shape; the two-preset rows speak
/// the standing matrix (the pin above).
#[test]
fn the_pane_space_leg_hides_below_two_presets() {
    let mut one = summary("api", State::Alive);
    one.presets = vec![crate::wire::PresetSummary {
        name: PresetName::new("default"),
        depends_on: Vec::new(),
        deferred: false,
    }];
    assert_eq!(
        leg_words(&process_hints(Some(&one), false, 0, 0).unwrap()),
        "p pin · r restart",
        "the space leg vacates, the rest keep their order"
    );
}

/// THE PANE'S SCROLL LEGS SPEAK THE HISTORY THEY NAME (the
/// keybind-table law's gates): `↑/↓ scroll` where the pane holds a
/// row scrolled off the top — the depth read rides the same
/// parser-locked draw as the rule's scroll word — and `G tail` only
/// while the seat sits away from the live edge (at the tail the key
/// would do nothing). The verbs keep their row ahead of both; the
/// modal hold and the no-chosen law ride over the whole set.
#[test]
fn the_pane_scroll_legs_speak_the_history_they_name() {
    let api = summary("api", State::Alive);

    // No history, at the tail: the verbs alone — nothing to climb.
    assert_eq!(
        leg_words(&process_hints(Some(&api), false, 0, 0).unwrap()),
        "space presets · p pin · r restart"
    );
    // History under the pane, at the tail: the arrows join, `G`
    // stays dead.
    assert_eq!(
        leg_words(&process_hints(Some(&api), false, 12, 0).unwrap()),
        "space presets · p pin · r restart · ↑/↓ scroll"
    );
    // Scrolled away: the snap joins — the seat has a tail to return
    // to.
    assert_eq!(
        leg_words(&process_hints(Some(&api), false, 12, 3).unwrap()),
        "space presets · p pin · r restart · ↑/↓ scroll · G tail"
    );
    // The seat at the history's very top: the arrows still speak
    // (Down works), the tail still beckons.
    assert_eq!(
        leg_words(&process_hints(Some(&api), false, 12, 12).unwrap()),
        "space presets · p pin · r restart · ↑/↓ scroll · G tail"
    );

    // The standing laws ride over: no chosen, no hints — whatever
    // the history — and a modal up hides the slot whole.
    assert!(process_hints(None, false, 12, 3).is_none());
    assert!(process_hints(Some(&api), true, 12, 3).is_none());
}

/// THE VIM MOTIONS STAY OFF THE PANE'S LEGS: `h`/`j`/`k`/`l` are
/// silent aliases — the rule never advertises them (no leg, no
/// corner hint, no catalog row). The scan rides the builder's whole
/// state matrix, so an accidental advertisement fails here before a
/// frame ever paints it.
#[test]
fn the_pane_legs_never_speak_the_vim_keys() {
    let mut api = summary("api", State::Alive);
    api.presets = vec![
        crate::wire::PresetSummary {
            name: PresetName::new("default"),
            depends_on: Vec::new(),
            deferred: false,
        },
        crate::wire::PresetSummary {
            name: PresetName::new("pool"),
            depends_on: Vec::new(),
            deferred: false,
        },
    ];
    api.pinned = true;
    let idle = summary("db", State::Idle);
    let corpse = summary("web", State::Crashed(CrashReason::Exited(None)));
    for subject in [&api, &idle, &corpse] {
        for scroll_len in [0usize, 7] {
            for scrollback in [0usize, 2] {
                let legs = process_hints(Some(subject), false, scroll_len, scrollback)
                    .expect("an aimed pane speaks");
                for (key, action) in legs {
                    assert!(
                        !matches!(key, "h" | "j" | "k" | "l"),
                        "the vim keys stay off the rule: {key} {action}"
                    );
                }
            }
        }
    }
}
