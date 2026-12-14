use super::*;

/// CYCLIC BACK-EDGE RENDERING: `a ↔ b`, pinned at `a`. The first
/// occurrence of `b` renders full (children and all); the return edge
/// `b → a` hits a target ALREADY rendered above AND in `b.cyclic`, so
/// it speaks the dim `· (deduped)` tail and stops.
#[test]
fn a_cyclic_back_edge_already_rendered_above_speaks_deduped() {
    let mut a = summary("a", State::Alive);
    a.pinned = true;
    a.depends_on = vec![ProcessName::new("b")];
    a.cyclic = vec![ProcessName::new("b")];
    let mut b = summary("b", State::Alive);
    b.depends_on = vec![ProcessName::new("a")];
    b.cyclic = vec![ProcessName::new("a")];

    let plain = render(
        &snapshot(vec![a.clone(), b.clone()]),
        &Glyphs::ASCII,
        &Styles::PLAIN,
    );
    assert_eq!(
        plain,
        "2 processes — 2 healthy\n\
         \n\
         * ● a · alive\n\
         └─ ● b · alive\n\
         \x20  └─ ● a · alive · (deduped)\n"
    );

    // Styled check: ` · (deduped)` rides the dim tree role (same
    // family as ` · unknown process`).
    let styled_out = render(&snapshot(vec![a, b]), &Glyphs::ASCII, &Styles::STYLED);
    assert!(
        styled_out.contains("\u{1b}[2m · (deduped)\u{1b}[0m"),
        "dim tail expected: {styled_out:?}"
    );
}

/// DRAWN-ABOVE DISCIPLINE: when BOTH `a` and `b` are pinned roots in
/// `a ↔ b`, `a`'s child `b` has NOT been rendered above yet (it roots
/// below `a`) → bare one-liner without `(deduped)`. Then `b`'s child
/// `a` HAS been rendered above → speaks `· (deduped)`.
#[test]
fn a_cyclic_edge_not_yet_rendered_above_stays_a_bare_one_liner() {
    let mut a = summary("a", State::Alive);
    a.pinned = true;
    a.depends_on = vec![ProcessName::new("b")];
    a.cyclic = vec![ProcessName::new("b")];
    let mut b = summary("b", State::Alive);
    b.pinned = true;
    b.depends_on = vec![ProcessName::new("a")];
    b.cyclic = vec![ProcessName::new("a")];

    let tree = render(&snapshot(vec![a, b]), &Glyphs::ASCII, &Styles::PLAIN);
    assert_eq!(
        tree,
        "2 processes — 2 healthy\n\
         \n\
         * ● a · alive\n\
         └─ ● b · alive\n\
         * ● b · alive\n\
         └─ ● a · alive · (deduped)\n"
    );
}

/// NON-CYCLIC REPEATS stay bare one-liners (no `(deduped)` tail).
#[test]
fn a_non_cyclic_repeat_never_speaks_deduped() {
    let mut web = summary("web", State::Alive);
    web.pinned = true;
    web.depends_on = vec![ProcessName::new("cache")];
    let mut api = summary("api", State::Alive);
    api.pinned = true;
    api.depends_on = vec![ProcessName::new("cache")];
    let cache = summary("cache", State::Alive);

    let tree = render(
        &snapshot(vec![web, api, cache]),
        &Glyphs::ASCII,
        &Styles::PLAIN,
    );
    assert!(!tree.contains("(deduped)"), "DAG repeat stays bare: {tree}");
}

/// FOCUSED VIEW + SELF-DEP: `render_focused` terminates cleanly and
/// speaks `· (deduped)` on both a 2-cycle return edge and a self-dep.
#[test]
fn focused_view_and_self_dep_speak_deduped() {
    let mut a = summary("a", State::Alive);
    a.depends_on = vec![ProcessName::new("b")];
    a.cyclic = vec![ProcessName::new("b")];
    let mut b = summary("b", State::Alive);
    b.depends_on = vec![ProcessName::new("a")];
    b.cyclic = vec![ProcessName::new("a")];
    let mut solo = summary("solo", State::Alive);
    solo.depends_on = vec![ProcessName::new("solo")];
    solo.cyclic = vec![ProcessName::new("solo")];

    let focused = render_focused(
        &snapshot(vec![a, b, solo.clone()]),
        "a",
        &Glyphs::ASCII,
        &Styles::PLAIN,
    )
    .expect("focused renders");
    assert_eq!(
        focused,
        "3 processes — 3 healthy\n\
         \n\
         ● a · alive\n\
         └─ ● b · alive\n\
         \x20  └─ ● a · alive · (deduped)\n"
    );

    let self_tree = render_focused(
        &snapshot(vec![solo]),
        "solo",
        &Glyphs::ASCII,
        &Styles::PLAIN,
    )
    .expect("self-dep renders");
    assert_eq!(
        self_tree,
        "1 process — 1 healthy\n\
         \n\
         ● solo · alive\n\
         └─ ● solo · alive · (deduped)\n"
    );
}
