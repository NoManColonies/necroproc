//! The tree's law tests: the ownership rules — membership, the
//! ledger, the roots' carve-out, the walk's shallow/whole decision,
//! the promoted block behind its separator — the model without a
//! terminal.

use super::*;

use super::super::tree::is_member;
use super::super::tree::member_roots;

use ratatui::style::Modifier;

/// The membership switch: `Living` — the dashboard's face — puts
/// the never-summoned and the laid-to-rest out (the corpses show:
/// they are revivable); every live and transit state is in. `All` —
/// the dialogs' face — admits the whole world, `Idle` and `Banished`
/// rendering wherever the walk touches them.
#[test]
fn the_tree_is_the_living_story() {
    assert!(!is_member(&State::Idle, Membership::Living), "Idle is out");
    assert!(
        !is_member(&State::Banished, Membership::Living),
        "Banished is out"
    );
    assert!(is_member(&State::Alive, Membership::Living));
    assert!(is_member(
        &State::Degraded(crate::entity::DegradedReason::Check),
        Membership::Living
    ));
    assert!(
        is_member(
            &State::Crashed(CrashReason::Exited(Some(1))),
            Membership::Living
        ),
        "the corpse shows — it is revivable"
    );
    assert!(
        is_member(&State::DepsFailed, Membership::Living),
        "the held deps show"
    );
    assert!(is_member(&State::RetryingDeps, Membership::Living));
    assert!(is_member(&State::Summoning, Membership::Living));
    assert!(is_member(&State::Restarting, Membership::Living));

    // ALL: the whole world — the excluded two ride in beside it.
    assert!(is_member(&State::Idle, Membership::All), "Idle renders");
    assert!(
        is_member(&State::Banished, Membership::All),
        "the corpse renders"
    );
    assert!(is_member(&State::Alive, Membership::All));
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

    let roots: Vec<String> = member_roots(&world, &[], None, Membership::Living)
        .0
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

    let lines = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    );
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ───────"),
            String::from("● api * · alive"),
            String::from("  ● postgres · alive"),
        ],
        "one member referent nests whole — the Idle's hold counts \
         nothing"
    );
}

/// THE ALL TWIN — the Idle's hold COUNTS: the same world under the
/// dialogs' membership — postgres answers to TWO referents, so it
/// shallow-stops under both and nothing nests; `idler` itself roots
/// (under `All` the world renders) ahead of the pinned root, the
/// roots' own order. Nothing promotes: a dep leaf is no closure in
/// either membership.
#[test]
fn an_idle_referent_counts_testimony_under_all() {
    let mut api = summary("api", State::Alive);
    api.pinned = true;
    api.depends_on = vec![ProcessName::new("postgres")];
    let postgres = summary("postgres", State::Alive);
    let mut idler = summary("idler", State::Idle);
    idler.depends_on = vec![ProcessName::new("postgres")];
    let world = [api, idler, postgres];

    let lines = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::All,
    );
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ─────────"),
            String::from("● api * · alive"),
            String::from("  ● postgres · alive"),
            String::from("◌ idler · idle"),
            String::from("  ● postgres ↩ · alive"),
        ],
        "two referents shallow-stop the dep under both — the Idle's \
         hold testifies under All (the roots' order: the \
         unreferenced first, name-sorted)"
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

    let lines = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    );
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ───────────────────────"),
            String::from("● api · [default] · alive · pid 4211"),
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

    let lines = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    );
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ────────────────────────────────────"),
            String::from("● starved · degraded deps · pid 77"),
            String::from("● unwell · [default] · degraded health · pid 4211"),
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

    let lines = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    );
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ──"),
            String::from("● a * · alive"),
            String::from("  ● z ↩ · alive"),
            String::from("● b * · alive"),
            String::from("  ● z ↩ · alive"),
            String::from("── shared ─────"),
            String::from("● z · alive"),
            String::from("  ● c · alive"),
        ],
        "the shared owner shallow under each referent, then its own \
         block behind the separator"
    );
    // THE FACE: the separator is one span, dim, no color — the
    // interface's receding voice, no tint of its own.
    let separator = &lines[5];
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

    let lines = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    );
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ────"),
            String::from("● a * · alive"),
            String::from("  ● z ↩ * · alive"),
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

    let lines = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    );
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ──"),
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

    let lines = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    );
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ────"),
            String::from("● z * · alive"),
            String::from("  ● c ↩ * · alive"),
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

    let lines = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    );
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ──"),
            String::from("● a * · alive"),
            String::from("  ● z · alive"),
            String::from("● b * · alive"),
            String::from("  ● z ↩ · alive"),
        ],
        "the leaf referenced shallow under each parent — nothing \
         promoted, no separator"
    );
}

/// THE ALL TWIN — the `Idle` owner RISES: the same shared shape
/// with an `Idle` owner holding a live dep. Under `All` its closure
/// IS a closure — the gate holds and the owner promotes behind the
/// separator (under `Living` the walk never reaches it: an
/// `Idle`-only closure is no closure there).
#[test]
fn an_idle_owner_promotes_under_all() {
    let mut a = summary("a", State::Alive);
    a.depends_on = vec![ProcessName::new("z")];
    let mut b = summary("b", State::Alive);
    b.depends_on = vec![ProcessName::new("z")];
    let mut z = summary("z", State::Idle);
    z.depends_on = vec![ProcessName::new("c")];
    let c = summary("c", State::Alive);
    let world = [a, b, c, z];

    let lines = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::All,
    );
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ──"),
            String::from("● a · alive"),
            String::from("  ◌ z ↩ · idle"),
            String::from("● b · alive"),
            String::from("  ◌ z ↩ · idle"),
            String::from("── shared ─────"),
            String::from("◌ z · idle"),
            String::from("  ● c · alive"),
        ],
        "the shared Idle owner shallow under each referent, its \
         closure risen behind the separator"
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

    let lines = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    );
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ──"),
            String::from("● api · alive")
        ],
        "the pin roots nothing the world never summoned"
    );
}

/// THE ALL TWIN — the un-summoned RENDER: the pinned `Idle` roots
/// and speaks its row (the dialogs' glass shows the whole story),
/// and an `Idle` dep nests wherever the walk touches it — an
/// un-summoned dependency shows its Idle row from the first beat
/// and flips live as the walk raises it.
#[test]
fn an_idle_renders_and_nests_under_all() {
    let glyphs = &crate::cli::glyphs::Glyphs::ASCII;

    // The pinned Idle roots and renders under All.
    let mut zed = summary("zed", State::Idle);
    zed.pinned = true;
    let api = summary("api", State::Alive);
    let world = [api, zed];
    let lines = tree_rows(&world, glyphs, 0, None, Membership::All);
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ──"),
            String::from("● api · alive"),
            String::from("◌ zed * · idle"),
        ],
        "the pinned Idle roots and renders under All (the \
         unreferenced root first): {text:?}"
    );

    // And an Idle dep nests beneath its living holder.
    let mut holder = summary("holder", State::Alive);
    holder.depends_on = vec![ProcessName::new("ghost")];
    let ghost = summary("ghost", State::Idle);
    let world = [ghost, holder];
    let lines = tree_rows(&world, glyphs, 0, None, Membership::All);
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ───"),
            String::from("● holder · alive"),
            String::from("  ◌ ghost · idle"),
        ],
        "the un-summoned dep renders nested from the first beat: {text:?}"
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

    let at_rest = tree_rows(&world, glyphs, 0, None, Membership::Living);
    let at_beat = tree_rows(&world, glyphs, 1, None, Membership::Living);
    let text = |lines: &[ratatui::text::Line<'static>]| -> Vec<String> {
        lines.iter().map(|line| line.to_string()).collect()
    };
    assert_eq!(
        text(&at_rest),
        vec![
            String::from("── processes ────────────"),
            String::from("● api · alive · pid 1"),
            String::from("○ worker · rising · pid 5"),
        ],
        "the resting frame opens the beat"
    );
    assert_eq!(
        text(&at_beat),
        vec![
            String::from("── processes ────────────"),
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
    let backend = TestBackend::new(80, 40);
    let mut terminal = Terminal::new(backend).expect("the test terminal");
    terminal
        .draw(|frame| {
            let area = frame.area();
            render(
                frame.buffer_mut(),
                area,
                &world,
                &StatsFrame::unsampled(),
                &crate::cli::glyphs::Glyphs::ASCII,
                &mut driver,
                &mut sink,
            )
        })
        .expect("the draw");

    // The expected pad: the block's width is the widest row's.
    let rows = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    );
    let block = rows.iter().map(|row| row.width()).max().unwrap_or(0) as u16;
    let pad = ((80 - block) / 2) as usize;
    assert!(pad > 0, "the world is narrow enough to need centering");

    // The halves split 20/20: the tree's top rule is row 0, its
    // body rows 1..19 (nineteen rows). Two tree rows fit — THE
    // VERTICAL AIR opens eight blank rows under the rule, and the
    // block floats mid-panel. Every body row carries the SAME pad.
    let screen = screen(&terminal);
    let lead = |line: &str| line.len() - line.trim_start().len();
    assert!(
        (1..9).all(|row| screen[row].trim().is_empty()),
        "the fitting tree floats: the body opens with the vertical air: {:?}",
        screen[1]
    );
    assert_eq!(
        lead(&screen[9]),
        pad,
        "the short row carries the block's pad"
    );
    assert_eq!(
        lead(&screen[10]),
        pad,
        "the widest row carries the same pad — one block, one left edge"
    );
    // And the table keeps its own left edge: its header (row 21,
    // under its top rule at row 20) starts at column 0 — the two
    // leading cells the headerless mark columns spend (gutter, pin).
    assert_eq!(
        lead(&screen[21]),
        2,
        "the table is not centered — the lead is the blank mark cells alone"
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

    let text: Vec<String> = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    )
    .iter()
    .map(|line| line.to_string())
    .collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ────"),
            String::from("● d * · alive"),
            String::from("  ● a ↩ * · alive"),
            String::from("● e * · alive"),
            String::from("  ● a ↩ * · alive"),
            String::from("  ● b · alive"),
            String::from("● f * · alive"),
            String::from("  ● g · alive"),
            String::from("● a * · alive"),
            String::from("  ● b ↩ · alive"),
            String::from("  ● c · alive"),
        ],
        "the pinned shared owner roots once, closure and all — the \
         promoted block never speaks a selected pin"
    );
    assert!(
        !text.iter().any(|row| row.starts_with("── shared ")),
        "no promotion, no separator: {text:?}"
    );
}

/// CYCLIC BACK-EDGE IN THE DASHBOARD TREE: `a ↔ b` pinned at `a` —
/// `a` roots, `b` nests full beneath it, and `b`'s cyclic return edge
/// into already-walked `a` wears the dim suffix before the pin.
#[test]
fn a_cyclic_back_edge_speaks_deduped_in_the_dashboard_tree() {
    let mut a = summary("a", State::Alive);
    a.pinned = true;
    a.depends_on = vec![ProcessName::new("b")];
    a.cyclic = vec![ProcessName::new("b")];
    let mut b = summary("b", State::Alive);
    b.depends_on = vec![ProcessName::new("a")];
    b.cyclic = vec![ProcessName::new("a")];
    let world = [a, b];

    let lines = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::Living,
    );
    let text: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ──────"),
            String::from("● a * · alive"),
            String::from("  ● b · alive"),
            String::from("    ● a ↩ * · alive"),
        ],
        "cyclic back-edge marks the name and stops: {text:?}"
    );
    let mark = &lines[3].spans[3];
    assert_eq!(mark.content.as_ref(), " ↩");
    assert!(
        mark.style.add_modifier.contains(Modifier::DIM),
        "reference mark is dim"
    );
}

/// UNPINNED PURE CYCLE (e.g. dialogs under `Membership::All`):
/// `member_roots` seeds the name-first node so the cycle still renders
/// cleanly with `↩` on its return edge.
#[test]
fn an_unpinned_pure_cycle_renders_with_deduped() {
    let mut a = summary("a", State::Idle);
    a.depends_on = vec![ProcessName::new("b")];
    a.cyclic = vec![ProcessName::new("b")];
    let mut b = summary("b", State::Idle);
    b.depends_on = vec![ProcessName::new("a")];
    b.cyclic = vec![ProcessName::new("a")];
    let world = [a, b];

    let text: Vec<String> = tree_rows(
        &world,
        &crate::cli::glyphs::Glyphs::ASCII,
        0,
        None,
        Membership::All,
    )
    .iter()
    .map(|line| line.to_string())
    .collect();
    assert_eq!(
        text,
        vec![
            String::from("── processes ───"),
            String::from("◌ a · idle"),
            String::from("  ◌ b · idle"),
            String::from("    ◌ a ↩ · idle"),
        ],
        "unpinned cycle seeds deterministically and dedupes back-edge: {text:?}"
    );
}
