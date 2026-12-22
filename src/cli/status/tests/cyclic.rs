use super::*;

/// CYCLIC BACK-EDGE RENDERING: `a ↔ b`, pinned at `a`. The first
/// occurrence of `b` renders full (children and all); the return edge
/// `b → a` marks the reference and stops.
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
         \x20  └─ ● a ↩ · alive\n"
    );

    // Styled check: ` ↩` rides the dim tree role (same
    // family as ` · unknown process`).
    let styled_out = render(&snapshot(vec![a, b]), &Glyphs::ASCII, &Styles::STYLED);
    assert!(
        styled_out.contains("\u{1b}[2m ↩\u{1b}[0m"),
        "dim tail expected: {styled_out:?}"
    );
}

/// References above and below a pinned root carry the same mark.
#[test]
fn pinned_roots_mark_both_directions() {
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
         └─ ● b ↩ · alive\n\
         * ● b · alive\n\
         └─ ● a ↩ · alive\n"
    );
}

#[test]
fn a_stray_and_a_pin_both_reference_the_pinned_leaf() {
    let mut web = summary("web", State::Alive);
    web.pinned = true;
    web.depends_on = vec![ProcessName::new("cache")];
    let mut api = summary("api", State::Alive);
    api.depends_on = vec![ProcessName::new("cache")];
    let mut cache = summary("cache", State::Alive);
    cache.pinned = true;

    let tree = render(
        &snapshot(vec![web, api, cache]),
        &Glyphs::ASCII,
        &Styles::PLAIN,
    );
    assert_eq!(tree.matches("└─ ● cache ↩ · alive").count(), 2, "{tree}");
    assert!(tree.contains("* ● cache · alive"), "{tree}");
}

/// FOCUSED VIEW + SELF-DEP: `render_focused` terminates cleanly and
/// marks both a 2-cycle return edge and a self-dep.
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
         \x20  └─ ● a ↩ · alive\n"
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
         └─ ● solo ↩ · alive\n"
    );
}
