//! The table's half — the renderer between the rules (the catalog
//! as ratatui's own [`Table`]), its hint legs, and the mouse's two
//! seats (the row hit and the title hit) — split beside the
//! dashboard's own render (the house tests-file pattern; the file
//! law).

use super::*;

/// The table's half: its ready-made top rule — the bare title (the
/// tree rule's exact shape), built at the
/// render where the width and the focus live — and between the rules
/// the catalog as ratatui's own [`Table`]: the header pinned to the
/// body's first row, the rows scrolling beneath it, the columns laid
/// by [`columns`] (its air included). THE BASE SHADE paints the body
/// first, under everything: the gaps, the below-last-row glass, every
/// cell the rows' own stripes don't cover. The offset clamps against
/// the real content — one row tighter than a headerless half, the
/// header's row being spent — and a body that holds only the header
/// holds no rows and owes no offset.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_table_half(
    buf: &mut Buffer,
    area: Rect,
    rule: Line<'static>,
    header: Row<'static>,
    rows: Vec<Row<'static>>,
    owners: &[&ProcessSummary],
    facts: (u16, u16),
    selected_summary: Option<&ProcessSummary>,
    driver: &mut DashboardDriver,
    hint: &mut crate::tui::hint::HintSink,
    now: std::time::Instant,
) {
    let scroll = &mut driver.table_scroll;
    if area.height < 3 || area.width == 0 {
        *scroll = 0;
        return;
    }
    Paragraph::new(rule).render(Rect { height: 1, ..area }, buf);

    let body = Rect {
        y: area.y + 1,
        height: area.height - 2,
        ..area
    };
    // THE RENDER CLAMPS ONLY: the cursor's drag lives at key time
    // (the keys own the cursor; a drag here would fight the wheel
    // every frame) — the offset stays where the wheel and the keys
    // left it, legal against the catalog's length. The DATA BUDGET
    // is remembered here for the keys' settle (the header spends the
    // body's first row).
    settle_table_view(scroll, body.height, rows.len(), None);
    driver.table_budget = (body.height as usize).saturating_sub(1);
    // THE FLOOR, under everything: the panel's own shade — paint
    // patches only the bg the rows don't speak — the stripes land
    // over one floor.
    buf.set_style(body, Style::new().bg(theme::panel()));

    let (air, widths) = columns(body.width, facts.0, facts.1);
    let catalog = rows.len();
    let table = Table::new(rows, widths).header(header).column_spacing(air);
    StatefulWidget::render(
        table,
        body,
        buf,
        &mut TableState::new().with_offset(*scroll),
    );
    // THE RIPPLE'S TAIL: the visible rows wash — the screen row the
    // render's own arithmetic (the header spends the body's first
    // row), the strip the body's FULL width (a stripe has no centered
    // text to stop at: the gaps and the air ride the grade like the
    // facts). THE ORIGIN the MIDDLE: the ring travels both ways.
    let ripples = &driver.ripples;
    for (index, summary) in owners
        .iter()
        .enumerate()
        .skip(*scroll)
        .take((body.height as usize).saturating_sub(1))
    {
        let strip = Rect {
            x: body.x,
            y: body.y + 1 + (index - *scroll) as u16,
            width: body.width,
            height: 1,
        };
        ripples.wash(buf, strip, &summary.name, now, ripple::Origin::Centre);
    }
    // The half's own hint legs, read AFTER the clamp (the cursor the
    // rule names is the cursor the body shows) — and under the
    // modal's truth law: a modal owning the keys hides the hints
    // whole. The legs ride to the rule's render, where the compose
    // (the hover's bold) and the targets' recording live.
    let hints = table_hints(
        driver.focus,
        catalog,
        selected_summary,
        driver.table_search.editing(),
        driver.table_search.standing(),
        hint.modal_up,
    );
    render_bottom_rule(buf, area, hints, *scroll, hint);
}

/// The table half's own hint legs — its bottom rule's left slot, each
/// leg keeping its own gate (the keybind-table law: a hint only
/// where the verb can work): `↑/↓ select` rides the table half OWNING
/// the arrows over a catalog to walk; `enter menu` rides the CURSOR's
/// existence ON THE OWNING HALF (the tree half's Enter is unmapped).
/// THE ROW'S QUICK VERBS behind the nav set, the monitor rule's own
/// face: `space presets` over a seated row whose catalog holds TWO
/// OR MORE presets (the count is the gate — a chooser of one has
/// nothing to choose, and a hint never advertises what cannot work),
/// `p pin`/`p
/// unpin` by the bit, and `r restart` uniform over the daemon's
/// restart gate (the at-rest states hide the leg — the label uniform
/// per the rule-slot law, the MENU rows keeping their per-state
/// faces). NO ROW-SCOPED `R revive` — the batch rite keeps its global
/// advertisement alone. `/ search` rides the FOCUSED TABLE alone —
/// always, the catalog's size beside the point (the verb works over
/// the empty set the same as the full — it opens the mode; the walk
/// leg keeps its own gate, arrows over nothing walk nothing). THE
/// STANDING VALUE'S UNDO: `esc clear` rides beside the search leg
/// while a submitted query stands — the next esc's own truth (the
/// ladder's first step; over nothing esc stays unmapped, so no idle
/// leg speaks it). THE MODE'S OWN FACE:
/// while the search mode owns the half, the standing legs hide whole
/// and the rule speaks the mode's two verbs only —
/// `esc cancel · enter submit`, in that order (the needle keeps its
/// slot — it is position, not a keybind). A MODAL UP hides the slot
/// whole (the keys
/// the legs name answer the modal). The legs speak
/// [`crate::tui::hint`]'s template — the compose at the rule's
/// render (the hover's bold, the targets). Pure.
pub(in crate::tui) fn table_hints(
    focus: Half,
    catalog: usize,
    selected: Option<&ProcessSummary>,
    search_editing: bool,
    search_standing: bool,
    modal_up: bool,
) -> Option<Vec<(&'static str, &'static str)>> {
    if modal_up {
        return None;
    }
    if search_editing {
        return Some(vec![("esc", "cancel"), ("enter", "submit")]);
    }
    let mut legs: Vec<(&'static str, &'static str)> = Vec::new();
    if focus == Half::Table {
        if catalog > 0 {
            legs.push(("↑/↓", "select"));
        }
        legs.push(("/", "search"));
        if search_standing {
            legs.push(("esc", "clear"));
        }
    }
    if focus == Half::Table && selected.is_some() {
        legs.push(("enter", "menu"));
    }
    if let Some(summary) = selected.filter(|_| focus == Half::Table) {
        if summary.presets.len() >= 2 {
            legs.push(("space", "presets"));
        }
        legs.push(("p", if summary.pinned { "unpin" } else { "pin" }));
        if matches!(
            summary.state,
            State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed
        ) {
            legs.push(("r", "restart"));
        }
    }
    (!legs.is_empty()).then_some(legs)
}

/// The table half's hit-test: which catalog row a click (or the
/// pointer's rest) landed on. The geometry is the render's own read
/// back: the FULL half spends its first two rows on the top rule and
/// the header and its last on the bottom rule (`area.y + 2` opens
/// the glass, `area.y + height − 1` closes it); the BARE tabular
/// body spends its first row on the header alone and keeps no rule
/// in the rect at all — the footer lives outside the body — so the
/// glass is `area.y + 1` through the rect's last row. The scroll
/// window converts the clicked strip to a catalog index — clamped
/// to the catalog, so a click on the below-last-row glass still
/// seats the cursor at the end. `None` off the glass entirely (the
/// rules are chrome; the empty catalog has nothing to seat). Pure,
/// so the geometry is unit-tested without a terminal.
pub(in crate::tui) fn table_hit(
    area: Rect,
    scroll: usize,
    len: usize,
    column: u16,
    row: u16,
    bare: bool,
) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let first = area.y + if bare { 1 } else { 2 };
    let floor = if bare {
        area.y.saturating_add(area.height)
    } else {
        area.y.saturating_add(area.height.saturating_sub(1))
    };
    if row < first || row >= floor {
        return None;
    }
    if column < area.x || column >= area.x.saturating_add(area.width) {
        return None;
    }
    Some(((row - first) as usize).saturating_add(scroll).min(last))
}

/// THE TITLE CHROME'S HIT-TEST: which half's RULE row a click (or the
/// pointer's rest) landed on. Row 0 of a recorded half's area — the
/// rule the renderer paints there (full halves and the collapsed
/// face's one-row strips alike: the strip IS its half's row 0), both
/// axes gating (the row against the area's head, the column against
/// its extent). THE ZERO RECTS ROUTE NOWHERE: below the sidebar's
/// width gate the column's rect is zeroed by the render's gate, and
/// before the first dashboard frame every rect is — a click on a
/// face the dashboard never recorded is a click on nothing. The
/// areas are disjoint by construction (the sidebar's seam cell splits
/// it from the tree in every face that has both), so the halves'
/// order below is only a reading order, never a priority fight.
/// Pure, so the geometry is unit-tested without a terminal. THE BARE
/// WINDOWS paint no rules — their bodies record row 0 as a body (or
/// header) row, and the mark this test arms renders nothing there;
/// the focus it arms plays no part in the bare keys.
pub(in crate::tui) fn title_hit(
    tree: Rect,
    table: Rect,
    sidebar: Rect,
    column: u16,
    row: u16,
) -> Option<Half> {
    let on_head = |rect: Rect| {
        rect.height > 0
            && rect.width > 0
            && row == rect.y
            && column >= rect.x
            && column < rect.x.saturating_add(rect.width)
    };
    if on_head(tree) {
        return Some(Half::Tree);
    }
    if on_head(table) {
        return Some(Half::Table);
    }
    if on_head(sidebar) {
        return Some(Half::Categories);
    }
    None
}
