//! The category filter's law tests: the sidebar's seat riding the
//! tree — the re-rooting, the unselected pins' unpinning, the
//! row-count invariant, the selected conjunct on both clauses, and
//! the guard worlds (the re-reached dep's row speaking in the
//! promoted block) — split beside the tree's base law (the house
//! tests-file law).

use std::collections::BTreeSet;

use super::*;

use super::super::tree::member_roots;

// THE CATEGORY FILTER'S LAW: the sidebar's seat rides the tree —
// the scenarios' worlds, the filtered law's every face, and the
// row-count invariant (the filter never renders more than the
// unfiltered tree did).

/// The seated filter's set — the inverted member list the sidebar
/// derives from the wire.
fn seated(names: &[&str]) -> BTreeSet<ProcessName> {
    names.iter().map(|name| ProcessName::new(*name)).collect()
}

/// The rendered rows' text.
fn rows(world: &[ProcessSummary], filter: &BTreeSet<ProcessName>) -> Vec<String> {
    tree_rows(
        world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        Some(filter),
        Membership::Living,
    )
    .iter()
    .map(|line| line.to_string())
    .collect()
}

#[test]
fn sorted_blocks_keep_the_expanded_owner_but_choose_the_first_visible_leaf() {
    // y and z promote a in the next round. Its block sorts before z,
    // but z already expanded x. The filter drops a's testimony.
    let node = |name, deps: &[&str]| {
        let mut node = summary(name, State::Alive);
        node.depends_on = deps.iter().map(|dep| ProcessName::new(*dep)).collect();
        node
    };
    let world = [
        node("p", &["y", "z"]),
        node("q", &["y", "z"]),
        node("y", &["a"]),
        node("z", &["a", "leaf", "x"]),
        node("a", &["leaf", "x"]),
        node("x", &["child"]),
        node("leaf", &[]),
        node("child", &[]),
    ];
    let text = rows(&world, &seated(&["p", "q", "y", "z"])).join("\n");
    assert!(
        text.contains("● a · alive\n  ● leaf · alive\n  ● x ↩ · alive"),
        "{text}"
    );
    assert!(
        text.contains("  ● leaf ↩ · alive\n  ● x · alive\n    ● child · alive"),
        "{text}"
    );
}

/// A pinned dependent over a shared dep: `a`→`b`←`c`, all alive —
/// scenario 1's world (a holds cat 1, b cat 2, c cats 2 and 3 — the
/// categories live on the wire; here the SET is the truth).
fn scenario1() -> Vec<ProcessSummary> {
    let mut a = summary("a", State::Alive);
    a.pinned = true;
    a.depends_on = vec![ProcessName::new("b")];
    let b = summary("b", State::Alive);
    let mut c = summary("c", State::Alive);
    c.pinned = true;
    c.depends_on = vec![ProcessName::new("b")];
    vec![a, b, c]
}

/// Scenario 3's world: `a`→`b`←`c`, `b`→`d` — the shared owner
/// holding a dependency of its own.
fn scenario3() -> Vec<ProcessSummary> {
    let mut a = summary("a", State::Alive);
    a.pinned = true;
    a.depends_on = vec![ProcessName::new("b")];
    let mut b = summary("b", State::Alive);
    b.depends_on = vec![ProcessName::new("d")];
    let mut c = summary("c", State::Alive);
    c.pinned = true;
    c.depends_on = vec![ProcessName::new("b")];
    let d = summary("d", State::Alive);
    vec![a, b, c, d]
}

/// 1.1 / 1.2 / 1.3: the filter re-roots the tree. The kept pin roots
/// with its inner deps whole (the filter never prunes inside a kept
/// tree); the unselected pins vanish from the roots; and an
/// in-filter orphan nothing holds roots alone, above the separator.
#[test]
fn the_filter_re_roots_the_tree_over_the_selected_pins() {
    let world = scenario1();

    // 1.1 — cat 1 seated: `a` keeps its root, `b` nests under it
    // (unselected, but the walk's children answer to the membership
    // alone); `c`'s pin is unselected — no root, no testimony.
    let text = rows(&world, &seated(&["a"]));
    assert_eq!(
        text,
        vec!["── processes ──", "● a * · alive", "  ● b · alive"],
        "the kept pin roots, the inner dep renders whole"
    );

    // 1.2 — cat 4 seated (b's own): the pins are gone, and `b` —
    // unpinned, held by nobody whose testimony counts — roots alone.
    let text = rows(&world, &seated(&["b"]));
    assert_eq!(text, vec!["── processes ──", "● b · alive"]);

    // 1.3 — cats 2 and 3 seated: `c` keeps its root and `b` nests
    // (held once — `a`'s dropped hold no longer shares it); `a`
    // renders nowhere.
    let text = rows(&world, &seated(&["b", "c"]));
    assert_eq!(
        text,
        vec!["── processes ──", "● c * · alive", "  ● b · alive"]
    );
}

/// 2.1 + 3.1: a filter that keeps several pins renders exactly the
/// unfiltered tree — the shared shallow rows under each referent,
/// the promotion behind the separator, nothing moved.
#[test]
fn a_filter_that_keeps_every_pin_renders_the_unfiltered_tree() {
    // 2.1 — both pins selected over the shared leaf: shallow rows
    // under each referent, no promotion (a shared leaf stays where
    // it is referenced).
    let world = scenario1();
    let text = rows(&world, &seated(&["a", "c"]));
    assert_eq!(
        text,
        vec![
            String::from("── processes ──"),
            String::from("● a * · alive"),
            String::from("  ● b · alive"),
            String::from("● c * · alive"),
            String::from("  ● b ↩ · alive"),
        ],
        "the shared leaf rides shallow under both pins, no separator"
    );

    // 3.1 — both pins selected over the shared owner: the shallow
    // pair, then `b`'s block behind the separator — the unfiltered
    // tree's own rows, bit for bit (`None` and the both-seated set
    // speak identically here).
    let world = scenario3();
    let unfiltered = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    );
    let filtered = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        Some(&seated(&["a", "c"])),
        Membership::Living,
    );
    let unfiltered: Vec<String> = unfiltered.iter().map(|line| line.to_string()).collect();
    let filtered: Vec<String> = filtered.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        filtered, unfiltered,
        "both pins survive: the render is the no-filter tree untouched"
    );
    assert_eq!(
        unfiltered,
        vec![
            String::from("── processes ──"),
            String::from("● a * · alive"),
            String::from("  ● b ↩ · alive"),
            String::from("● c * · alive"),
            String::from("  ● b ↩ · alive"),
            String::from("── shared ─────"),
            String::from("● b · alive"),
            String::from("  ● d · alive"),
        ],
        "the anchor: shared owner shallow twice, promoted whole"
    );
}

/// 3.2 / 3.3: an unselected pin behaves UNPINNED. Single-held it
/// nests whole — its closure riding under the kept referent — and
/// the unselected bystander (held by nobody, holding nobody's root)
/// renders nowhere; the unselected holder's testimony counts
/// nothing, so the shared dep stops being shared.
#[test]
fn an_unselected_pin_nests_whole_and_an_unselected_orphan_vanishes() {
    // 3.2 — cat 1 seated: `a` roots; `c` is gone (its hold on `b`
    // counts nothing), so `b` nests WHOLE and `d` rides at depth two.
    let world = scenario3();
    let text = rows(&world, &seated(&["a"]));
    assert_eq!(
        text,
        vec![
            String::from("── processes ──"),
            String::from("● a * · alive"),
            String::from("  ● b · alive"),
            String::from("    ● d · alive"),
        ],
        "the unselected holder's testimony dropped: full depth, no \
         separator"
    );

    // 3.3 — `b` pinned too, cat 1 seated: the pin is unselected — no
    // root row (the filter takes it), the closure nests whole under
    // `a`; `c` (unpinned, unselected, unheld) vanishes.
    let mut b = summary("b", State::Alive);
    b.pinned = true;
    b.depends_on = vec![ProcessName::new("d")];
    let mut world = scenario3();
    world[1] = b;
    let text = rows(&world, &seated(&["a"]));
    assert_eq!(
        text,
        vec![
            String::from("── processes ──"),
            String::from("● a * · alive"),
            String::from("  ● b * · alive"),
            String::from("    ● d · alive"),
        ],
        "the pinned-but-unselected child nests whole, wearing its pin"
    );
}

/// THE ROW-COUNT INVARIANT (the amended law): a filter renders no
/// more lines than the unfiltered tree — testimony only loses edges,
/// rule-3 roots replace rows the unfiltered render already spent,
/// and the selected pin's ban keeps its closure at its root — with
/// THE ONE LAWFUL EXCEPTION: an unselected pinned owner relocating
/// its closure to the promoted block. The selected pin never
/// promotes (the gate's law — the unfiltered render spends no block
/// for it), so the block the filter builds for the UNSELECTED pin
/// costs exactly its separator: the block's head trades against the
/// root row one-for-one, the closure rows ride both sides, the
/// `─` is the block's own chrome. THE TIE pins it: an unselected
/// pin, shared, holding a member closure — filtered = unfiltered +
/// 1, the separator and nothing else.
#[test]
fn the_filter_never_renders_more_than_the_no_filter_tree() {
    // THE SWEEP: a world whose pins hold LEAVES — no unselected
    // pinned closure-holder, no relocation, the absolute ≤ holds
    // under every seat.
    let world = scenario3();
    let unfiltered = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    )
    .len();
    for seat in [
        vec!["a"],
        vec!["b"],
        vec!["c"],
        vec!["d"],
        vec!["a", "c"],
        vec!["a", "b"],
        vec!["b", "d"],
        vec!["a", "b", "c", "d"],
    ] {
        let len = tree_rows(
            &world,
            &crate::cli::glyphs::Glyphs::ASCII,
            0,
            Some(&seated(&seat)),
            Membership::Living,
        )
        .len();
        assert!(
            len <= unfiltered,
            "the {seat:?} seat outgrew the unfiltered tree: {len} > \
             {unfiltered}"
        );
    }

    // THE TIE: `b` pinned, unselected, shared, holding `d` — the
    // one relocation. THE UNFILTERED (the selected pin's ban): the
    // shallow pair, the root pair — `b` roots, `d` nests beneath,
    // NO separator (a selected pin never promotes, the block never
    // builds). THE FILTERED: the shallow pair, the separator, the
    // block — the closure relocated, the head traded for the root
    // row, the separator the one new line.
    let mut b = summary("b", State::Alive);
    b.pinned = true;
    b.depends_on = vec![ProcessName::new("d")];
    let mut world = scenario3();
    world[1] = b;
    let unfiltered = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    )
    .len();
    let filtered = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        Some(&seated(&["a", "c"])),
        Membership::Living,
    )
    .len();
    assert_eq!(
        unfiltered, 7,
        "the shallow pair, the root pair — the ban keeps the \
         unfiltered tree separator-free"
    );
    assert_eq!(
        filtered, 8,
        "the shallow pair, the separator, the block with its closure"
    );
    assert_eq!(
        filtered,
        unfiltered + 1,
        "the relocation's whole cost is the separator — the head \
         trades against the root row, the closure rides both sides"
    );
}

/// THE ROOTS' SELECTED CONJUNCTS: a pin the category does not select
/// roots nothing even unreferenced, and an unselected orphan is no
/// root either — the roots' rule carries the seat's conjunct on both
/// clauses.
#[test]
fn the_roots_carry_the_selected_conjunct_on_both_clauses() {
    let unselected = seated(&[]);
    let mut pinned = summary("pinned", State::Alive);
    pinned.pinned = true;
    let orphan = summary("orphan", State::Alive);
    let world = [orphan, pinned];

    assert!(
        member_roots(&world, &[], Some(&unselected), Membership::Living)
            .0
            .is_empty(),
        "nothing selected: nothing roots"
    );
    let selected = seated(&["pinned", "orphan"]);
    let roots: Vec<String> = member_roots(&world, &[], Some(&selected), Membership::Living)
        .0
        .into_iter()
        .map(|root| root.name.to_string())
        .collect();
    assert_eq!(
        roots,
        vec![String::from("orphan"), String::from("pinned")],
        "both selected: the unreferenced orphan first, the pin after"
    );
}

/// THE GUARD'S LAW (the filter's re-reach): testimony-dropped edges
/// re-shape the graph — under the `data`-less seat below, `a`'s hold
/// on `b` counts nothing, so `b` un-shares and NESTS WHOLE under its
/// one counting holder; the promoted block's walk of `a` then
/// re-reaches `b` through `a`'s own edge — and the row MUST speak
/// there. The walked set blocks the further TRAVERSAL (the guard),
/// never the row: a level the walk reaches renders every dep at that
/// level.
fn guard_world() -> Vec<ProcessSummary> {
    let mut a = summary("a", State::Alive);
    a.depends_on = vec![ProcessName::new("b"), ProcessName::new("c")];
    let b = summary("b", State::Alive);
    let c = summary("c", State::Alive);
    let mut d = summary("d", State::Alive);
    d.pinned = true;
    d.depends_on = vec![ProcessName::new("a")];
    let mut e = summary("e", State::Alive);
    e.pinned = true;
    e.depends_on = vec![ProcessName::new("a"), ProcessName::new("b")];
    let mut f = summary("f", State::Alive);
    f.pinned = true;
    f.depends_on = vec![ProcessName::new("g")];
    let g = summary("g", State::Alive);
    vec![a, b, c, d, e, f, g]
}

#[test]
fn a_re_reached_dep_still_renders_its_row_in_the_promoted_block() {
    let world = guard_world();

    // THE FILTER (cat 3's seat — `d` and `e` selected): `f`'s
    // unselected pin drops its root and its testimony; `b` un-shares
    // (one counting holder) and nests whole under `e`; the promoted
    // block's walk of `a` re-reaches `b` — the row speaks, the
    // traversal stops.
    let text = rows(&world, &seated(&["d", "e"]));
    assert_eq!(
        text,
        vec![
            String::from("── processes ──"),
            String::from("● d * · alive"),
            String::from("  ● a ↩ · alive"),
            String::from("● e * · alive"),
            String::from("  ● a ↩ · alive"),
            String::from("  ● b · alive"),
            String::from("── shared ─────"),
            String::from("● a · alive"),
            String::from("  ● b ↩ · alive"),
            String::from("  ● c · alive"),
        ],
        "the re-reached dep renders in the block: the guard blocked \
         only the traversal"
    );

    // THE UNFILTERED REFERENCE: the same world, whole — `b` is
    // shared (two counting holders) and rides shallow in the block;
    // `f`'s tree stands.
    let unfiltered = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    );
    let text: Vec<String> = unfiltered.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ──"),
            String::from("● d * · alive"),
            String::from("  ● a ↩ · alive"),
            String::from("● e * · alive"),
            String::from("  ● a ↩ · alive"),
            String::from("  ● b · alive"),
            String::from("● f * · alive"),
            String::from("  ● g · alive"),
            String::from("── shared ─────"),
            String::from("● a · alive"),
            String::from("  ● b ↩ · alive"),
            String::from("  ● c · alive"),
        ],
        "the reference face: nothing filtered, nothing moved"
    );
}
