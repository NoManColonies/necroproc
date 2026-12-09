//! The tree's law tests: the ownership rules — membership, the
//! ledger, the roots' carve-out, the walk's shallow/whole decision,
//! the promoted block behind its separator — the model without a
//! terminal.

use super::*;

use super::super::tree::is_member;
use super::super::tree::member_roots;

use ratatui::style::Modifier;

/// The membership predicate: the never-summoned and the
/// laid-to-rest are out; the corpses show (they are revivable);
/// every live and transit state is in.
#[test]
fn the_tree_is_the_living_story() {
    assert!(!is_member(&State::Idle), "Idle is out");
    assert!(!is_member(&State::Banished), "Banished is out");
    assert!(is_member(&State::Alive));
    assert!(is_member(&State::Degraded(
        crate::entity::DegradedReason::Check
    )));
    assert!(
        is_member(&State::Crashed(CrashReason::Exited(Some(1)))),
        "the corpse shows — it is revivable"
    );
    assert!(is_member(&State::DepsFailed), "the held deps show");
    assert!(is_member(&State::RetryingDeps));
    assert!(is_member(&State::Summoning));
    assert!(is_member(&State::Restarting));
}

/// The root rule: a member nested under another MEMBER is not
/// repeated as a root — unless it is PINNED (the pin roots
/// regardless of nesting, its closure living in its own row); a
/// member whose only parent is EXCLUDED stands as a root of its
/// own (an excluded parent's hold claims nothing).
#[test]
fn the_roots_are_the_pinned_beside_the_unreferenced() {
    let mut api = summary("api", State::Alive);
    api.depends_on = vec![ProcessName::new("postgres")];
    let postgres = summary("postgres", State::Alive);
    let mut orphan = summary("orphan", State::Alive);
    orphan.depends_on = vec![ProcessName::new("idler")];
    let idler = summary("idler", State::Idle);
    let mut shared = summary("shared", State::Alive);
    shared.pinned = true;
    let mut holder = summary("holder", State::Alive);
    holder.depends_on = vec![ProcessName::new("shared")];
    let world = [api, holder, idler, orphan, postgres, shared];

    let roots: Vec<String> = member_roots(&world, None)
        .into_iter()
        .map(|root| root.name.to_string())
        .collect();
    assert_eq!(
        roots,
        vec![
            String::from("api"),
            String::from("holder"),
            String::from("orphan"),
            String::from("shared"),
        ],
        "postgres nests under api; idler is excluded so orphan's dep \
         claims nothing; the pinned shared roots anyway; holder \
         answers to no one"
    );
}

/// THE LEDGER counts members only: an excluded parent's hold is no
/// hold — `idler` also holding postgres leaves postgres with ONE
/// member referent, so it nests whole beneath api and nothing
/// promotes.
#[test]
fn an_excluded_referent_counts_nothing() {
    let mut api = summary("api", State::Alive);
    api.pinned = true;
    api.depends_on = vec![ProcessName::new("postgres")];
    let postgres = summary("postgres", State::Alive);
    let mut idler = summary("idler", State::Idle);
    idler.depends_on = vec![ProcessName::new("postgres")];
    let world = [api, idler, postgres];

    let lines = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None);
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("● api * · alive"),
            String::from("  ● postgres · alive"),
        ],
        "one member referent nests whole — the Idle's hold counts \
         nothing"
    );
}

/// The tree with no pins and no sharing: exactly the old face — the
/// closure nests beneath each root, children sorted by name, the
/// excluded never — and the rows are the dialog's own, pid-less
/// where the truth has no pid. No separator: nothing promoted.
#[test]
fn the_unpinned_unshared_world_nests_as_it_always_did() {
    let mut api = summary("api", State::Alive);
    api.pid = Some(4211);
    api.active_preset = Some(PresetName::new("default"));
    api.depends_on = vec![ProcessName::new("postgres"), ProcessName::new("queue")];
    let mut postgres = summary("postgres", State::Alive);
    postgres.pid = Some(77);
    let mut queue = summary("queue", State::Alive);
    queue.pid = Some(9);
    let corpse = summary("corpse", State::Crashed(CrashReason::Exited(Some(1))));
    let idler = summary("idler", State::Idle);
    let rested = summary("rested", State::Banished);
    // The daemon's own order: name-sorted.
    let world = [api, corpse, idler, postgres, queue, rested];

    let lines = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None);
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("● api · preset default · alive · pid 4211"),
            String::from("  ● postgres · alive · pid 77"),
            String::from("  ● queue · alive · pid 9"),
            String::from("◉ corpse · crashed — exited (code 1)"),
        ],
        "roots in name order, the closure nested, each member once"
    );
}

/// THE ONE VOCABULARY (item 56): the tree row's state slot speaks the
/// table's terse words — `degraded health` / `degraded deps`, the
/// same phrases the CLI status tree and the monitor's live strip
/// speak. No em-dash cause form on any row.
#[test]
fn the_tree_rows_speak_the_tables_terse_degraded_words() {
    let mut unwell = summary(
        "unwell",
        State::Degraded(crate::entity::DegradedReason::Check),
    );
    unwell.pid = Some(4211);
    unwell.active_preset = Some(PresetName::new("default"));
    let mut starved = summary(
        "starved",
        State::Degraded(crate::entity::DegradedReason::Dependency),
    );
    starved.pid = Some(77);
    let world = [starved, unwell];

    let lines = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None);
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("● starved · degraded deps · pid 77"),
            String::from("● unwell · preset default · degraded health · pid 4211"),
        ],
        "both degraded faces in the table's words"
    );
}

/// THE SHARED OWNER PROMOTES: `a`→`z`, `b`→`z`, `z`→`c` with a and
/// b pinned — z answers to two members and holds a member closure,
/// so it rides shallow under each referent and rises to the top
/// level behind the separator: `a / z / b / z / ─ / z / c`
/// row-for-row, the separator a dim full-width run of `─` as wide
/// as the block's widest row.
#[test]
fn a_shared_owner_promotes_behind_the_separator() {
    let mut a = summary("a", State::Alive);
    a.pinned = true;
    a.depends_on = vec![ProcessName::new("z")];
    let mut b = summary("b", State::Alive);
    b.pinned = true;
    b.depends_on = vec![ProcessName::new("z")];
    let mut z = summary("z", State::Alive);
    z.depends_on = vec![ProcessName::new("c")];
    let c = summary("c", State::Alive);
    let world = [a, b, c, z];

    let lines = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None);
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("● a * · alive"),
            String::from("  ● z · alive"),
            String::from("● b * · alive"),
            String::from("  ● z · alive"),
            String::from("─────────────"),
            String::from("● z · alive"),
            String::from("  ● c · alive"),
        ],
        "the shared owner shallow under each referent, then its own \
         block behind the separator"
    );
    // THE FACE: the separator is one span, dim, no color — the
    // interface's receding voice, no tint of its own.
    let separator = &lines[4];
    let span = separator.spans.first().expect("the separator's span");
    assert!(
        span.style.add_modifier.contains(Modifier::DIM),
        "the separator recedes: {span:?}"
    );
    assert_eq!(span.style.fg, None, "the separator carries no tint");
}

/// THE PINNED CHILD STOPS SHALLOW: `a`→`z`→`c` with a and z pinned
/// — z's subtree lives in its own root row, so under a only the
/// row rides: `a / z / z / c` row-for-row.
#[test]
fn a_pinned_child_stops_shallow_and_roots() {
    let mut a = summary("a", State::Alive);
    a.pinned = true;
    a.depends_on = vec![ProcessName::new("z")];
    let mut z = summary("z", State::Alive);
    z.pinned = true;
    z.depends_on = vec![ProcessName::new("c")];
    let c = summary("c", State::Alive);
    let world = [a, c, z];

    let lines = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None);
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("● a * · alive"),
            String::from("  ● z * · alive"),
            String::from("● z * · alive"),
            String::from("  ● c · alive"),
        ],
        "the pinned child's row under its parent, its closure in \
         its own root row"
    );
}

/// THE SINGLE REFERENT NESTS WHOLE: only `a` pinned in
/// `a`→`z`→`c` — every child answers to one owner, so the chain
/// keeps its full depth: `a / z / c`.
#[test]
fn a_single_referent_chain_nests_whole() {
    let mut a = summary("a", State::Alive);
    a.pinned = true;
    a.depends_on = vec![ProcessName::new("z")];
    let mut z = summary("z", State::Alive);
    z.depends_on = vec![ProcessName::new("c")];
    let c = summary("c", State::Alive);
    let world = [a, c, z];

    let lines = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None);
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("● a * · alive"),
            String::from("  ● z · alive"),
            String::from("    ● c · alive"),
        ],
        "the one-owner chain nests to its full depth"
    );
}

/// THE PINNED LEAF: `a`→`z`→`c` with `a` excluded (Idle — it
/// renders nowhere and its hold counts nothing) and z and c pinned
/// — c rides shallow under z and roots beside it: `z / c / c`.
#[test]
fn a_pinned_leaf_shallow_under_its_parent_and_rooted() {
    let mut a = summary("a", State::Idle);
    a.depends_on = vec![ProcessName::new("z")];
    let mut z = summary("z", State::Alive);
    z.pinned = true;
    z.depends_on = vec![ProcessName::new("c")];
    let mut c = summary("c", State::Alive);
    c.pinned = true;
    let world = [a, c, z];

    let lines = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None);
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("● z * · alive"),
            String::from("  ● c * · alive"),
            String::from("● c * · alive"),
        ],
        "the pinned leaf shallow under its parent, its own root row \
         beside"
    );
}

/// THE SHARED LEAF STAYS PUT: `a`→`z`, `b`→`z` with z a leaf — the
/// gate's closure half refuses the promotion: shallow rows under
/// each referent, no separator, no top-level block.
#[test]
fn a_shared_leaf_stays_where_it_is_referenced() {
    let mut a = summary("a", State::Alive);
    a.pinned = true;
    a.depends_on = vec![ProcessName::new("z")];
    let mut b = summary("b", State::Alive);
    b.pinned = true;
    b.depends_on = vec![ProcessName::new("z")];
    let z = summary("z", State::Alive);
    let world = [a, b, z];

    let lines = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None);
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("● a * · alive"),
            String::from("  ● z · alive"),
            String::from("● b * · alive"),
            String::from("  ● z · alive"),
        ],
        "the leaf referenced shallow under each parent — nothing \
         promoted, no separator"
    );
}

/// THE PIN CHANGES NOTHING THE WORLD NEVER SUMMONED: a pinned
/// `Idle` stays invisible — the membership predicate speaks before
/// the carve-out.
#[test]
fn a_pinned_idle_stays_invisible() {
    let mut zed = summary("zed", State::Idle);
    zed.pinned = true;
    let api = summary("api", State::Alive);
    let world = [api, zed];

    let lines = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None);
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![String::from("● api · alive")],
        "the pin roots nothing the world never summoned"
    );
}

/// The tree's in-flight rows throb on the driver's counter — the
/// resting hollow at even ticks, the beating fisheye at odd — while
/// the settled rows never move (their faces are fixed glyphs).
#[test]
fn the_tree_throbs_only_the_in_flight_rows() {
    let mut rising = summary("worker", State::Rising);
    rising.pid = Some(5);
    let mut alive = summary("api", State::Alive);
    alive.pid = Some(1);
    // The daemon's own order: name-sorted.
    let world = [alive, rising];
    let glyphs = &crate::cli::glyphs::Glyphs::ASCII;

    let at_rest = tree_rows(&world, glyphs, 0, None);
    let at_beat = tree_rows(&world, glyphs, 1, None);
    let text = |lines: &[ratatui::text::Line<'static>]| -> Vec<String> {
        lines.iter().map(|line| line.to_string()).collect()
    };
    assert_eq!(
        text(&at_rest),
        vec![
            String::from("● api · alive · pid 1"),
            String::from("○ worker · rising · pid 5"),
        ],
        "the resting frame opens the beat"
    );
    assert_eq!(
        text(&at_beat),
        vec![
            String::from("● api · alive · pid 1"),
            String::from("◉ worker · rising · pid 5"),
        ],
        "one pulse flips the in-flight row alone"
    );
}

/// THE CENTERING: the tree block centers in its half — every row
/// carrying the same left pad, measured against the widest row of
/// ALL rows (the nesting's left edge stays a left edge) — while
/// the table keeps its own left edge.
#[test]
fn the_tree_centers_its_block_in_the_half() {
    let mut api = summary("api", State::Alive);
    api.pid = Some(1);
    let mut widescreen = summary("a-long-named-process", State::Alive);
    widescreen.pid = Some(2);
    let world = [api, widescreen];
    let mut driver = DashboardDriver::new(Box::pin(tokio_stream::pending()), &world, 0, Vec::new());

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
                &StatsFrame::unsampled(),
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");

    // The expected pad: the block's width is the widest row's.
    let rows = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None);
    let block = rows.iter().map(|row| row.width()).max().unwrap_or(0) as u16;
    let pad = ((80 - block) / 2) as usize;
    assert!(pad > 0, "the world is narrow enough to need centering");

    // The halves split 10/10: the tree's top rule is row 0, its
    // body rows 1..9 (eight rows). Two tree rows fit — THE
    // VERTICAL AIR opens three blank rows under the rule, and the
    // block floats mid-panel. Every body row carries the SAME pad.
    let screen = screen(&terminal);
    let lead = |line: &str| line.len() - line.trim_start().len();
    assert!(
        screen[1].trim().is_empty() && screen[2].trim().is_empty() && screen[3].trim().is_empty(),
        "the fitting tree floats: the body opens with the vertical air: {:?}",
        screen[1]
    );
    assert_eq!(
        lead(&screen[4]),
        pad,
        "the short row carries the block's pad"
    );
    assert_eq!(
        lead(&screen[5]),
        pad,
        "the widest row carries the same pad — one block, one left edge"
    );
    // And the table keeps its own left edge: its header (row 11,
    // under its top rule at row 10) starts at column 0 — the two
    // leading cells the headerless mark columns spend (gutter, pin).
    assert_eq!(
        lead(&screen[11]),
        2,
        "the table is not centered — the lead is the blank mark cells alone"
    );
}

// THE CATEGORY FILTER'S LAW: the sidebar's seat rides the tree —
// the scenarios' worlds, the filtered law's every face, and the
// row-count invariant (the filter never renders more than the
// unfiltered tree did).

use std::collections::BTreeSet;

/// The seated filter's set — the inverted member list the sidebar
/// derives from the wire.
fn seated(names: &[&str]) -> BTreeSet<ProcessName> {
    names.iter().map(|name| ProcessName::new(*name)).collect()
}

/// The rendered rows' text.
fn rows(world: &[ProcessSummary], filter: &BTreeSet<ProcessName>) -> Vec<String> {
    tree_rows(world, &crate::cli::glyphs::Glyphs::ASCII, 0, Some(filter))
        .iter()
        .map(|line| line.to_string())
        .collect()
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
        vec![String::from("● a * · alive"), String::from("  ● b · alive")],
        "the kept pin roots, the inner dep renders whole"
    );

    // 1.2 — cat 4 seated (b's own): the pins are gone, and `b` —
    // unpinned, held by nobody whose testimony counts — roots alone.
    let text = rows(&world, &seated(&["b"]));
    assert_eq!(text, vec![String::from("● b · alive")]);

    // 1.3 — cats 2 and 3 seated: `c` keeps its root and `b` nests
    // (held once — `a`'s dropped hold no longer shares it); `a`
    // renders nowhere.
    let text = rows(&world, &seated(&["b", "c"]));
    assert_eq!(
        text,
        vec![String::from("● c * · alive"), String::from("  ● b · alive")]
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
            String::from("● a * · alive"),
            String::from("  ● b · alive"),
            String::from("● c * · alive"),
            String::from("  ● b · alive"),
        ],
        "the shared leaf rides shallow under both pins, no separator"
    );

    // 3.1 — both pins selected over the shared owner: the shallow
    // pair, then `b`'s block behind the separator — the unfiltered
    // tree's own rows, bit for bit (`None` and the both-seated set
    // speak identically here).
    let world = scenario3();
    let unfiltered = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None);
    let filtered = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        Some(&seated(&["a", "c"])),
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
            String::from("● a * · alive"),
            String::from("  ● b · alive"),
            String::from("● c * · alive"),
            String::from("  ● b · alive"),
            String::from("─────────────"),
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
    let unfiltered = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None).len();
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
    let unfiltered = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None).len();
    let filtered = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        Some(&seated(&["a", "c"])),
    )
    .len();
    assert_eq!(
        unfiltered, 6,
        "the shallow pair, the root pair — the ban keeps the \
         unfiltered tree separator-free"
    );
    assert_eq!(
        filtered, 7,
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
        member_roots(&world, Some(&unselected)).is_empty(),
        "nothing selected: nothing roots"
    );
    let selected = seated(&["pinned", "orphan"]);
    let roots: Vec<String> = member_roots(&world, Some(&selected))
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
            String::from("● d * · alive"),
            String::from("  ● a · alive"),
            String::from("● e * · alive"),
            String::from("  ● a · alive"),
            String::from("  ● b · alive"),
            String::from("─────────────"),
            String::from("● a · alive"),
            String::from("  ● b · alive"),
            String::from("  ● c · alive"),
        ],
        "the re-reached dep renders in the block: the guard blocked \
         only the traversal"
    );

    // THE UNFILTERED REFERENCE: the same world, whole — `b` is
    // shared (two counting holders) and rides shallow in the block;
    // `f`'s tree stands.
    let unfiltered = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None);
    let text: Vec<String> = unfiltered.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("● d * · alive"),
            String::from("  ● a · alive"),
            String::from("● e * · alive"),
            String::from("  ● a · alive"),
            String::from("  ● b · alive"),
            String::from("● f * · alive"),
            String::from("  ● g · alive"),
            String::from("─────────────"),
            String::from("● a · alive"),
            String::from("  ● b · alive"),
            String::from("  ● c · alive"),
        ],
        "the reference face: nothing filtered, nothing moved"
    );
}

/// THE PINNED PROMOTION BAN (the no-filter regression's own law): a
/// pinned shared owner NEVER rises behind the separator — it is
/// already a tree-root (the roots' second pass), its closure living
/// in its own root row; a block copy would speak it twice. The
/// pinned child's shallow rows under its referents stay (the walk's
/// law), the closure rides the root alone. The reference face is the
/// seven-process world whole: `d`/`e`/`f` root unreferenced-first,
/// `a` roots last (the referenced pin's pass), nothing promoted —
/// no separator at all.
#[test]
fn a_pinned_shared_owner_never_promotes_in_the_unfiltered_tree() {
    let mut a = summary("a", State::Alive);
    a.pinned = true;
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
    let world = vec![a, b, c, d, e, f, g];

    let text: Vec<String> = tree_rows(&world, &crate::cli::glyphs::Glyphs::ASCII, 0, None)
        .iter()
        .map(|line| line.to_string())
        .collect();
    assert_eq!(
        text,
        vec![
            String::from("● d * · alive"),
            String::from("  ● a * · alive"),
            String::from("● e * · alive"),
            String::from("  ● a * · alive"),
            String::from("  ● b · alive"),
            String::from("● f * · alive"),
            String::from("  ● g · alive"),
            String::from("● a * · alive"),
            String::from("  ● b · alive"),
            String::from("  ● c · alive"),
        ],
        "the pinned shared owner roots once, closure and all — the \
         promoted block never speaks a selected pin"
    );
    assert!(
        !text.iter().any(|row| row.starts_with('─')),
        "no promotion, no separator: {text:?}"
    );
}
