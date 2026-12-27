//! The tree's law: OWNERSHIP, not once-only. The rows speak who
//! holds whom. THE MEMBERSHIP is the walk's world — a NAMED LAW with
//! two faces ([`Membership`], [`is_member`] the one switch):
//! `Living`, the dashboard's predicate, tells the LIVING story (the
//! never-summoned and the laid-to-rest render nowhere); `All`, the
//! dialogs', tells the WHOLE story (an un-summoned dep shows its
//! `Idle` row from the first beat and flips live as the walk raises
//! it; a restart-of-corpse dialog still shows the corpse). THE
//! LEDGER counts, over the member set, how many members hold each
//! name as a dependency ([`member_refs`]) — an excluded referent
//! counts nothing; THE ROOTS are every pinned member beside every
//! member no member references ([`member_roots`]); THE WALK nests a
//! child whole under its single referent but stops shallow when the
//! child answers to another owner — a pinned child's closure lives
//! in its own root row (a selected pin NEVER promotes — it already
//! roots, and the block would speak it twice), an unpinned shared
//! child's row rides under each referent and the child itself
//! PROMOTES to the top level behind a separator. A world with no
//! pins and no shared dependencies renders exactly the old tree: a
//! single-referent chain keeps its full depth.
//!
//! THE CATEGORY FILTER rides on top (the sidebar's seat): [`selected`]
//! is the seated set's predicate, and `None` — the `<no filter>` seat —
//! selects everything, the old law bit-for-bit. Under a filter the
//! UNSELECTED lose their testimony (their edges count nothing in the
//! ledger), lose the roots (a pin roots only where the category
//! selects it, and an unreferenced member roots only where it is
//! selected — an unselected orphan renders nowhere), and lose the
//! walk's pin shortcut: a pinned child shallow-stops only while
//! selected — an unselected pin behaves UNPINNED, nesting whole under
//! its single referent (its closure riding along) or shallow-stopping
//! under many, still able to PROMOTE below the separator (the gate's
//! own law). The walk's children answer to the MEMBERSHIP alone — an
//! inner dep renders wherever the walk reaches it, the filter never
//! pruning inside a kept tree — and the promotion gate's closure half
//! stays member-based, so a promoted owner rises while it holds a
//! member dependency of its own. THE ROW ACCOUNT: a filter renders no
//! more lines than the unfiltered tree, with THE ONE LAWFUL
//! EXCEPTION — the unselected pinned owner's relocation to the
//! promoted block costs exactly the separator (the head trades
//! against the root row, the closure rides both sides; a selected
//! pin never promotes, so the unfiltered render spends no block for
//! one).
//!
//! THE LEAVER ([`super::leaver`]): a row that leaves the tree — its
//! process laid to rest, an apply dropping the name, a re-wire
//! leaving an owner fewer lines — is not dropped; it HOLDS ITS LINE
//! while its text is backspaced from the right, one cell every
//! 5ms, the line shutting on the backspace that takes the last
//! cell. The body render is the sight's one seat (the diff, the
//! births, the hold) and the strips' one seat (the feeds); the
//! seated category's CHANGE is silent — the tree re-roots at once,
//! no leaver born, none still flying surviving it — while a real
//! departure under a seated filter is a leave like any other.

use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Widget;

use crate::cli::glyphs::Glyphs;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::wire::ProcessSummary;
use crate::wire::TaskSummary;
use unicode_width::UnicodeWidthStr;

use super::progress;
use super::rules::render_bottom_rule;
use super::rules::top_rule;

/// THE MEMBERSHIP: the walk's world, a named law with two faces.
/// [`Membership::Living`] is the dashboard's — the tree is the
/// LIVING story, every configured process EXCEPT the never-summoned
/// (`Idle`) and the laid-to-rest (`Banished`); the corpses show
/// there not at all (their deps are held; they are revivable — but
/// that is the dialogs' glass, not the dashboard's). [`Membership::All`]
/// is the dialogs' — the glass speaks the WHOLE story: an `Idle` dep
/// renders where the walk touches it from the first beat and flips
/// live as the walk raises it, and a restart-of-corpse dialog still
/// shows the corpse. Pure, unit-tested — the one fn the whole walk's
/// membership speaks through. A pinned `Idle` is still no `Living`
/// member: the pin roots nothing the world never summoned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tui) enum Membership {
    /// The dashboard's face: the living story alone.
    Living,
    /// The dialogs' face: the whole story, `Idle` and `Banished`
    /// rendering where the walk touches them.
    All,
}

/// The one membership switch: `Living` excludes the never-summoned
/// and the laid-to-rest, `All` admits the world. Pure, unit-tested.
pub(super) fn is_member(state: &State, membership: Membership) -> bool {
    match membership {
        Membership::All => true,
        Membership::Living => !matches!(state, State::Idle | State::Banished),
    }
}

/// THE SELECTION PREDICATE: the seated category's members — `None`
/// (`<no filter>`) selects everything, the unfiltered law
/// bit-for-bit. The filter touches testimony, roots, and the walk's
/// pin shortcut (the module header's law); it never touches the
/// membership — an inner dep renders wherever the walk reaches it.
/// Pure, unit-tested.
pub(super) fn selected(summary: &ProcessSummary, filter: Option<&BTreeSet<ProcessName>>) -> bool {
    filter.is_none_or(|set| set.contains(&summary.name))
}

/// THE LEDGER: how many selected processes and visible tasks hold each name as a
/// dependency. An excluded parent's hold counts nothing — outside the
/// membership's world the render nests nothing — and so does an
/// unselected one's (the filter's law: testimony comes from the
/// seated category's world alone). Pure, unit-tested.
fn member_refs<'a>(
    summaries: &'a [ProcessSummary],
    tasks: &[&'a TaskSummary],
    filter: Option<&'a BTreeSet<ProcessName>>,
    membership: Membership,
) -> HashMap<&'a ProcessName, usize> {
    let mut refs: HashMap<&ProcessName, usize> = HashMap::new();
    for deps in summaries
        .iter()
        .filter(|summary| is_member(&summary.state, membership) && selected(summary, filter))
        .map(|summary| &summary.depends_on)
        .chain(tasks.iter().map(|task| &task.depends_on))
    {
        for dep in deps {
            *refs.entry(dep).or_default() += 1;
        }
    }
    refs
}

/// THE PROMOTION GATE'S CLOSURE HALF: the process holds at least one
/// MEMBER dependency. A shared LEAF stays exactly where it is
/// referenced — shallow rows under each parent, nothing promoted;
/// outside the membership's world an `Idle`-only closure is no
/// closure. Pure, unit-tested.
fn holds_member_closure(
    summary: &ProcessSummary,
    summaries: &[ProcessSummary],
    membership: Membership,
) -> bool {
    summary.depends_on.iter().any(|dep| {
        summaries
            .iter()
            .any(|candidate| &candidate.name == dep && is_member(&candidate.state, membership))
    })
}

/// THE ROOT RULE: every selected pinned member roots — regardless of
/// nesting, its closure living in its own row — beside every SELECTED
/// member no member references (the ledger's zero-count names; the
/// filter's conjunct rides both clauses, so a pin the category does
/// not select roots nothing and an unselected orphan renders
/// nowhere). THE ORDER: the unreferenced walk first (name-sorted),
/// the pinned whose holds answer to other members after them
/// (name-sorted) — a pinned parent's row never jumps ahead of the
/// parent it answers to, so the pinned leaf reads
/// shallow-row-then-root-row. Pure, unit-tested.
pub(super) fn member_roots<'a>(
    summaries: &'a [ProcessSummary],
    tasks: &[&'a TaskSummary],
    filter: Option<&'a BTreeSet<ProcessName>>,
    membership: Membership,
) -> (Vec<&'a ProcessSummary>, HashMap<&'a ProcessName, usize>) {
    let refs = member_refs(summaries, tasks, filter, membership);
    let members = || {
        summaries
            .iter()
            .filter(|summary| is_member(&summary.state, membership) && selected(summary, filter))
    };
    let mut roots: Vec<&ProcessSummary> = members()
        .filter(|summary| !refs.contains_key(&summary.name))
        .collect();
    roots.sort_by(|a, b| a.name.cmp(&b.name));
    let mut pinned: Vec<&ProcessSummary> = members()
        .filter(|summary| summary.pinned && refs.contains_key(&summary.name))
        .collect();
    pinned.sort_by(|a, b| a.name.cmp(&b.name));
    roots.extend(pinned);
    // Unpinned pure cycles: every node in a cycle without an entry edge
    // or pin has `refs >= 1`, so neither clause above seeds it. Pick the
    // name-first unreachable selected member until every selected member
    // is reachable from `roots`. For any DAG this loop runs zero times.
    let member_map: HashMap<&ProcessName, &ProcessSummary> =
        members().map(|summary| (&summary.name, summary)).collect();
    let mut reachable: HashSet<&ProcessName> = HashSet::new();
    let mut queue: Vec<&ProcessSummary> = roots.clone();
    // The tasks section will walk these branches. The cycle fallback
    // must not also plant them as independent process roots.
    queue.extend(
        tasks
            .iter()
            .flat_map(|t| &t.depends_on)
            .filter_map(|dep| member_map.get(dep).copied()),
    );
    loop {
        while let Some(node) = queue.pop() {
            if !reachable.insert(&node.name) {
                continue;
            }
            for dep in &node.depends_on {
                if let Some(child) = member_map.get(dep)
                    && !reachable.contains(&child.name)
                {
                    queue.push(child);
                }
            }
        }
        let next = member_map
            .values()
            .filter(|summary| !reachable.contains(&summary.name))
            .min_by(|a, b| a.name.cmp(&b.name))
            .copied();
        match next {
            Some(seed) => {
                roots.push(seed);
                queue.push(seed);
            }
            None => break,
        }
    }
    (roots, refs)
}

enum Node<'a> {
    Process(&'a ProcessSummary),
    Task(&'a TaskSummary),
}

/// One row beside its owner — the named walk's unit ([`tree_rows_named`]):
/// the process the row speaks, `None` for the promoted block's
/// separator (nobody's line — the ripple never washes it).
pub(in crate::tui) type NamedRow = (Line<'static>, Option<ProcessName>);

/// The tree rows: THE ROOTS block first (pinned ∪ unreferenced,
/// name-sorted, each root's MEMBER closure nested by THE WALK), then
/// — only when the walk promoted a shared owner — a dim `─`
/// separator and THE PROMOTED block, each shared owner's closure
/// walked whole, name-sorted. A child answers to ONE owner (nesting
/// whole, the walk recursing) or to MANY (a shallow row under every
/// referent, the closure living in the owner's own top-level block).
/// The rows are the dialogs' own face, with the in-flight rows
/// throbbing on `throb` — the driver's beat counter. The
/// [`Membership`] picks the world: the dashboard seats [`Membership::Living`],
/// the dialogs ride [`Membership::All`] through the thin adapter —
/// one law, one place. Each line rides beside its OWNER — the
/// process or task the row names (`None` for a heading)
/// — the ripple's wash keyed by owner
/// ([`super::ripple`]); the dialogs' adapter drops the owners.
pub(in crate::tui) fn tree_rows(
    summaries: &[ProcessSummary],
    glyphs: &Glyphs,
    throb: usize,
    filter: Option<&BTreeSet<ProcessName>>,
    membership: Membership,
) -> Vec<Line<'static>> {
    tree_rows_named(summaries, &[], None, glyphs, throb, filter, membership)
        .into_iter()
        .map(|(row, _)| row)
        .collect()
}

/// The named rows — [`tree_rows`]' own walk, each line beside its
/// owner. The dashboard's, the collapse face's and the bare draw's
/// one seat: the wash addresses rows BY OWNER, so a shared child's
/// every line washes and a separator (nobody's) never does.
pub(in crate::tui) fn tree_rows_named(
    summaries: &[ProcessSummary],
    tasks: &[TaskSummary],
    category: Option<&crate::entity::CategoryName>,
    glyphs: &Glyphs,
    throb: usize,
    filter: Option<&BTreeSet<ProcessName>>,
    membership: Membership,
) -> Vec<NamedRow> {
    let tasks: Vec<_> = tasks
        .iter()
        .filter(|task| {
            is_member(&task.state, Membership::Living)
                && category.is_none_or(|c| task.categories.contains(c))
        })
        .collect();
    let (roots, refs) = member_roots(summaries, &tasks, filter, membership);
    let mut walk = Walk {
        promoted: BTreeSet::new(),
        walked: HashSet::new(),
        refs: &refs,
        summaries,
        filter,
        membership,
    };
    let mut lines = Vec::new();
    for root in roots {
        walk.visit(&mut lines, &root.name, 0);
    }
    let task_start = lines.len();
    for task in tasks {
        lines.push((Node::Task(task), 0));
        walk.children(&mut lines, &task.depends_on, 0);
    }
    // THE PROMOTED BLOCK: each shared owner walked once, its block
    // recorded — a walk may promote a further owner (a shared owner
    // holding another), so the rounds run until the set settles; the
    // shallow law keeps every walk total (a promoted name is never
    // deep-walked under anyone).
    let mut blocks = Vec::new();
    let mut done = BTreeSet::new();
    loop {
        let pending: Vec<ProcessName> = walk.promoted.difference(&done).cloned().collect();
        if pending.is_empty() {
            break;
        }
        for name in &pending {
            done.insert(name.clone());
        }
        for name in pending {
            let mut block = Vec::new();
            walk.visit(&mut block, &name, 0);
            blocks.push((name, block));
        }
    }
    let split = lines.len();
    blocks.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, block) in blocks {
        lines.extend(block);
    }
    // Sorting promoted blocks can put a reference above the nested
    // row that owns its children. Prefer roots, then expanded rows.
    // Only a leaf takes its first occurrence in display order.
    let mut masters = HashMap::new();
    for (i, (node, depth)) in lines.iter().enumerate() {
        let Node::Process(summary) = node else {
            continue;
        };
        let expanded = lines.get(i + 1).is_some_and(|(_, next)| next > depth);
        let master = masters.entry(&summary.name).or_insert(i);
        if *depth == 0 || (expanded && lines[*master].1 != 0) {
            *master = i;
        }
    }
    let mut rows: Vec<NamedRow> = lines
        .into_iter()
        .enumerate()
        .map(|(i, (node, depth))| match node {
            Node::Task(task) => (task_row(task, throb), Some(task.name.clone())),
            Node::Process(summary) => {
                let reference = masters[&summary.name] != i;
                let row = progress::summary_row(summary, depth, glyphs, throb, reference);
                (row, Some(summary.name.clone()))
            }
        })
        .collect();
    let shared = rows.split_off(split);
    let jobs = rows.split_off(task_start);
    let width = rows
        .iter()
        .chain(&jobs)
        .chain(&shared)
        .map(|(row, _)| row.width())
        .max()
        .unwrap_or(0)
        .max("── processes ──".width());
    let mut result = vec![(separator("processes", width), None)];
    result.extend(rows);
    for (label, block) in [("tasks", jobs), ("shared", shared)] {
        if !block.is_empty() {
            result.push((separator(label, width), None));
            result.extend(block);
        }
    }
    result
}

fn task_row(task: &TaskSummary, throb: usize) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let glyph = crate::cli::glyphs::animated_glyph(&task.state, throb);
    let mut spans = vec![
        Span::styled(
            glyph.to_string(),
            crate::tui::monitor::state_glyph_style(task.state.clone()),
        ),
        Span::raw(task.name.to_string()),
        Span::raw(" · "),
        Span::styled(crate::cli::status::state_text(task.state.clone()), dim),
    ];
    if let Some(pid) = task.pid {
        spans.push(Span::raw(" · "));
        spans.push(Span::styled(format!("pid {pid}"), dim));
    }
    Line::from(spans)
}

/// One walk's furniture: the promoted names rising behind the
/// separator, the walked set (the traversal guard — it blocks the
/// further descent, never the row), the ledger, the world, the
/// seated filter, and the membership — shared by every visit, the
/// recursion's context as one.
struct Walk<'a> {
    promoted: BTreeSet<ProcessName>,
    walked: HashSet<ProcessName>,
    refs: &'a HashMap<&'a ProcessName, usize>,
    summaries: &'a [ProcessSummary],
    filter: Option<&'a BTreeSet<ProcessName>>,
    membership: Membership,
}

impl<'a> Walk<'a> {
    /// One depth-first visit: the row (a new MEMBER — the walked set
    /// is the traversal guard, never a row filter), then the member
    /// children in name order, each by THE WALK's law: a PINNED child
    /// (while the seated category selects it — an unselected pin
    /// behaves UNPINNED, the filter's law) or a child held by ≥2
    /// members renders its row and STOPS — the closure living in the
    /// child's own root row (the pin) or in the promoted block (the
    /// shared name, which rises only when the gate holds: shared,
    /// holding a member closure, and NEVER a selected pin — the pin
    /// is already a tree-root, the block would speak it twice); any
    /// other child — a single referent, unpinned or
    /// unselectedly pinned — NESTS WHOLE, the recursion applying the
    /// same rules at each depth. An excluded child renders nothing,
    /// as ever; the filter never prunes inside a kept tree — the
    /// children answer to the membership alone.
    ///
    /// THE GUARD'S LAW: a level the walk reaches renders EVERY dep at
    /// that level — an already-walked name's row still speaks (the
    /// testimony-dropped edges of the filter re-reach nodes another
    /// descent claimed; the promoted block's closure must not lose
    /// them), only the further TRAVERSAL stays blocked (the cycle
    /// defense, and a closure already walked whole elsewhere).
    fn visit(&mut self, lines: &mut Vec<(Node<'a>, usize)>, name: &ProcessName, depth: usize) {
        let walked = !self.walked.insert(name.clone());
        let Some(summary) = self.summaries.iter().find(|summary| &summary.name == name) else {
            return;
        };
        if !is_member(&summary.state, self.membership) {
            return;
        }
        lines.push((Node::Process(summary), depth));
        if walked {
            return;
        }
        self.children(lines, &summary.depends_on, depth);
    }

    fn children(&mut self, lines: &mut Vec<(Node<'a>, usize)>, deps: &[ProcessName], depth: usize) {
        let mut children = deps.to_vec();
        children.sort();
        for child in children {
            let Some(child_summary) = self.summaries.iter().find(|summary| summary.name == child)
            else {
                continue;
            };
            if !is_member(&child_summary.state, self.membership) {
                continue;
            }
            let shared = self.refs.get(&child).copied().unwrap_or(0) >= 2;
            if (child_summary.pinned && selected(child_summary, self.filter)) || shared {
                lines.push((Node::Process(child_summary), depth + 1));
                // THE PROMOTION GATE: a SELECTED PIN never rises — a
                // pinned process is already a tree-root (the roots'
                // own law), its closure living in its own root row,
                // and a second copy behind the separator would be the
                // tree speaking it twice. The gate's other halves
                // stand: the name must be SHARED (a single referent
                // nests whole) and hold a member dependency of its
                // own (a shared LEAF stays exactly where it is
                // referenced; an `Idle`-only closure is no closure).
                // The filter's UNSELECTED pin rides the gate whole —
                // its root was dropped by the filter, the block is
                // where its closure lives.
                if shared
                    && !(child_summary.pinned && selected(child_summary, self.filter))
                    && holds_member_closure(child_summary, self.summaries, self.membership)
                {
                    self.promoted.insert(child);
                }
            } else {
                self.visit(lines, &child, depth + 1);
            }
        }
    }
}

/// Every section uses the width of the widest row in the whole tree.
fn separator(label: &str, width: usize) -> Line<'static> {
    Line::from(Span::styled(
        format!("── {label} {}", "─".repeat(width - label.width() - 4)),
        Style::new().add_modifier(Modifier::DIM),
    ))
}

// THE TREE'S HALF AND ITS BODY, moved beside the walk they render:
// the dashboard's render orchestrates; these are the tree face's
// own painter and hints ([`render_tree_half`], [`render_tree_body`])
// — re-exported at [`super`] for the render site, the collapse face,
// and the bare window's tree.

/// The tree's half: its ONE rule — the top (the bottom border
/// retired; the body grew the freed row) — then the body rows. THE
/// NEEDLE'S HOME: the scroll needle rides the rule grammar's tail
/// slot, built AFTER the clamp (the settled scroll is the only truth
/// the needle may speak — a stale count over a fit view would be a
/// lie) — the TOP rule's tail in the stacked face; the three-columns
/// face spends the half's last row on the BOTTOM rule ([`rules`]'s
/// own two slots), the needle moving down with it — the `↑/↓ scroll`
/// pair speaking where the verbs can work (the focus and the
/// overflow; [`tree_hints`]). THE FILTER'S MARK: the seated category
/// rides the rule's facts slot in BOTH faces — the table's mark
/// verbatim (the caret's yellow after the title, the grammar's own
/// narrow cascade retiring it at tight widths), bare `tree` over
/// `<no filter>` — threaded in as a param from the render site,
/// beside the table's own build. THE CENTERING:
/// the whole tree block centers in the half, both ways. Horizontal —
/// the pad measured against the widest row of ALL rows (not the
/// visible window, so scrolling never shifts the block sideways),
/// and every row carries the same pad, so the nesting's left edge
/// stays a left edge. Vertical — when the tree FITS the body, blank
/// rows open the view (half the slack, floored) and the block floats
/// mid-panel; the moment it overflows, the air retires and the
/// scroll owns the glass. The offset clamps against the real
/// content; an overflowed budget is worth nothing (the half never
/// renders).
///
/// The body is [`render_tree_body`]'s — the rule row spends this
/// half's first row and the body render takes the rest, the clamp
/// settling before the needle reads the scroll it names. Under the
/// sidebar the half's rect is the tree's own — right of the column,
/// the rule and the body receding with it.
#[allow(clippy::too_many_arguments)]
pub(in crate::tui) fn render_tree_half(
    buf: &mut Buffer,
    area: Rect,
    focused: bool,
    hovered: bool,
    rows: &[Line<'static>],
    owners: &[Option<ProcessName>],
    scroll: &mut usize,
    footer: bool,
    refresh: bool,
    facts: Option<Span<'static>>,
    hint: &mut crate::tui::hint::HintSink,
    filter: Option<&BTreeSet<ProcessName>>,
    leavers: &mut super::leaver::Leavers,
    ripples: &super::ripple::Ripples,
    now: std::time::Instant,
) -> crate::tui::float::Track {
    if area.height < 2 || area.width == 0 {
        *scroll = 0;
        return Default::default();
    }
    // THE BODY, first — the clamp inside settles the scroll the
    // needle below reads (the settled scroll is the only truth the
    // needle may speak). THE FOOTER'S ROW: the three-columns face
    // spends the half's last row on the bottom rule, the body's
    // budget one row smaller for it.
    let body = Rect {
        y: area.y + 1,
        height: area.height - if footer { 2 } else { 1 },
        ..area
    };
    let track = render_tree_body(
        buf, body, rows, owners, scroll, filter, leavers, ripples, now,
    );
    // THE NEEDLE'S SLOT: `↑ N` hugging the right cap once the view
    // is scrolled (a top-of-half owes no needle) — the top rule's
    // tail in the stacked face (beside the facts); in the footer face
    // the needle moves DOWN with the rule (the table half's own law),
    // the top rule keeping the title and the facts.
    let needle = if footer {
        None
    } else if *scroll > 0 {
        Some(Span::styled(
            format!("↑ {scroll}"),
            Style::new().add_modifier(Modifier::DIM),
        ))
    } else {
        None
    };
    if footer {
        let legs = tree_hints(
            focused,
            rows.len() > body.height as usize,
            hint.modal_up,
            refresh,
        );
        render_bottom_rule(buf, area, legs, *scroll, hint);
    }
    Paragraph::new(top_rule(
        "tree", facts,
        // The tree's rule carries no search span — the mode is the
        // TABLE's verb; the tree keeps its facts and needle.
        None, needle, focused, hovered, area.width,
    ))
    .render(Rect { height: 1, ..area }, buf);
    track
}

/// The tree half's footer legs: `↑/↓ scroll`
/// rides the tree OWNING the arrows (the focus) and the tree
/// OVERFLOWING its glass (a fit tree has nothing to walk — the
/// keybind-table law: a hint only where the verb can work). A MODAL
/// up hides the slot whole (the keys the leg names answer the
/// modal). Pure.
pub(super) fn tree_hints(
    focused: bool,
    overflow: bool,
    modal_up: bool,
    refresh: bool,
) -> Option<Vec<(&'static str, &'static str)>> {
    if modal_up || !focused {
        return None;
    }
    let mut legs = Vec::new();
    if overflow {
        legs.push(("↑/↓", "scroll"));
    }
    if refresh {
        legs.push(("r", "refresh"));
    }
    (!legs.is_empty()).then_some(legs)
}

/// The tree's BODY, split from the half so the bare window can draw
/// the widget alone: the clamp, then the centered block over
/// whatever area the caller hands — NO rule, no needle, no focus
/// face. THE CENTERING: horizontal — the pad measured against the
/// widest row of ALL rows (not the visible window, so scrolling
/// never shifts the block sideways), every row carrying the same
/// pad, so the nesting's left edge stays a left edge; vertical —
/// when the tree FITS the area, blank rows open the view (half the
/// slack, floored) and the block floats mid-glass; the moment it
/// overflows, the air retires and the scroll owns the glass. The
/// offset clamps against the real content — the render is the one
/// site that always runs. The full dashboard's half is this render
/// plus its rule row; the bare window is this render plus its
/// footer — one body, two frames. THE RIPPLE'S TAIL: the one site
/// that always runs ends in the row washes — each visible row's
/// TEXT strip (the row's first glyph to its last column; the
/// nesting indent is layout, not text, and stays on the page's wash;
/// the block's centering pad and the air past the words' end
/// likewise) tinted by its owner's flying ripples
/// ([`super::ripple`]). THE LEAVER'S SEAT ([`super::leaver`]): the
/// body is also the one site every tree paint runs through, so the
/// SIGHT runs here, after the early-return gate (a one-row strip
/// paints no tree and sights nothing) — the fresh named rows diffed
/// against the last paint's, a leaving line birthing its ghost —
/// and the render's rows become the HELD LIST (a ghost's slot holds
/// its ghost, the fresh lines taking the other slots in order), the
/// standing law running over the held list unchanged; after the
/// wash each ghost on the glass gets its strip and its backspace
/// eats the real time since its last feed. The seated filter rides
/// in beside the rows — the sight's switch basis (a category's
/// change re-roots at once, no leaver born, none surviving).
#[allow(clippy::too_many_arguments)]
pub(in crate::tui) fn render_tree_body(
    buf: &mut Buffer,
    area: Rect,
    rows: &[Line<'static>],
    owners: &[Option<ProcessName>],
    scroll: &mut usize,
    filter: Option<&BTreeSet<ProcessName>>,
    leavers: &mut super::leaver::Leavers,
    ripples: &super::ripple::Ripples,
    now: std::time::Instant,
) -> crate::tui::float::Track {
    if area.height == 0 || area.width == 0 {
        *scroll = 0;
        return Default::default();
    }
    // THE LEAVER'S SIGHT: the paint's own diff at the body's head —
    // the spent pruned, the leaving lines ghosted (the scroll's
    // window the birth's law; off the glass a line leaves silently).
    let budget = area.height as usize;
    let window = *scroll;
    let visible = |slot: usize| slot >= window && slot < window + budget;
    leavers.sight(rows, owners, filter, now, &visible);
    // THE HOLD: the render's rows become the held list — the ghosts
    // standing at their slots, the fresh lines taking the rest in
    // order — and every law below runs over the held list unchanged.
    let held = leavers.hold(rows, owners);
    let (rows, owners): (Vec<Line<'static>>, Vec<Option<ProcessName>>) = held.into_iter().unzip();
    let rows = &rows;
    let owners = &owners;
    // THE CLAMP: the offset settles at the render — the one site that
    // always runs — so a shrink or a shortened catalog can never leave
    // the view stranded past the last row.
    let budget = area.height as usize;
    let max = rows.len().saturating_sub(budget);
    *scroll = (*scroll).min(max);
    let block_width = rows.iter().map(|row| row.width()).max().unwrap_or(0) as u16;
    let pad = area.width.saturating_sub(block_width) / 2;
    // THE VERTICAL AIR: half the slack, and only when the whole tree
    // fits — an overflowing tree has no slack to spend.
    let air = budget.saturating_sub(rows.len()) / 2;
    let mut view: Vec<Line<'static>> = vec![Line::from(String::new()); air];
    view.extend(
        rows.iter()
            .skip(*scroll)
            .take(budget)
            .map(|row| centered(row, pad)),
    );
    Paragraph::new(view).render(area, buf);

    // THE RIPPLE'S TAIL: the visible rows wash — the screen row the
    // render's own arithmetic (the air's rows above them), the strip
    // the row's TEXT: from `pad + lead` past the row's width, clipped
    // to the glass (a row wider than the glass takes the glass's
    // width — the renderer clips, honest at any width). A separator
    // (nobody's line) never washes. THE ORIGIN the text's LEFT edge:
    // the ripple is born there and travels rightward, the intensity
    // falling as it goes.
    let first = (*scroll).min(rows.len());
    let last = rows.len().min(first + budget);
    for (index, (row, owner)) in rows[first..last]
        .iter()
        .zip(owners.iter().skip(first).take(last - first))
        .enumerate()
    {
        let Some(owner) = owner else {
            continue;
        };
        let lead = leading_blanks(row);
        let text = row.width().saturating_sub(lead as usize) as u16;
        let left = pad.saturating_add(lead);
        let width = text.min(area.width.saturating_sub(left));
        if width == 0 {
            continue;
        }
        let strip = Rect {
            x: area.x + left,
            y: area.y + air as u16 + (index + first - *scroll) as u16,
            width,
            height: 1,
        };
        ripples.wash(buf, strip, owner, now, super::ripple::Origin::Left);
    }

    // THE LEAVER'S TAIL: each ghost on the glass gets its strip and
    // feeds — the backspace eating the real time since its last
    // paint, the erased tail falling away from the right.
    leavers.feed(buf, area, pad, air as u16, *scroll, now);
    crate::tui::float::Track::new(area, rows.len(), *scroll)
}

/// A row's leading blank spans' width — the nesting indent, the one
/// layout the ripple's text extent reads out of the row (the glyph
/// ends the walk); the leaver's strip starts past it too (the
/// indent is never backspaced).
pub(super) fn leading_blanks(row: &Line<'static>) -> u16 {
    row.spans
        .iter()
        .take_while(|span| span.content.chars().all(|c| c == ' '))
        .map(|span| span.content.width() as u16)
        .sum()
}

/// One row with the block's centering pad: leading air, then the row
/// whole (its spans untouched — the pad is raw space before them).
fn centered(row: &Line<'static>, pad: u16) -> Line<'static> {
    if pad == 0 {
        return row.clone();
    }
    let mut spans = Vec::with_capacity(row.spans.len() + 1);
    spans.push(Span::raw(" ".repeat(pad as usize)));
    spans.extend(row.spans.iter().cloned());
    Line::from(spans)
}
