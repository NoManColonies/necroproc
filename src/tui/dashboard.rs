//! The dashboard: the TUI's landing screen — the living tree on the
//! top half, the whole catalog as a flat table on the bottom, and the
//! tab strip both screens share. Past the width gate the tree half's
//! left edge gains the CATEGORY SIDEBAR ([`sidebar`]): the registry's
//! rows under their own rule, the seat IS the filter, and the filter
//! reaches both halves — the table rendering the seated category's
//! subset, the tree re-rooting over the filtered law ([`tree`]).
//!
//! THE TOP HALF is the verb progress dialog's craft grown into a
//! screen region: every configured process EXCEPT `Idle` and
//! `Banished` — the corpses (`Crashed`, `DepsFailed`) show too, their
//! deps are held and they are revivable; the tree is the living
//! story, not the pid census, and pid-less rows render state without
//! a pid, which the row face already speaks. THE OWNERSHIP LAW
//! ([`tree`]): every pinned member roots beside every member no
//! member references; a child answers to one owner (nesting whole)
//! or to many (a shallow row under each, the child itself promoted
//! to the top level behind a separator) — so a pinned process's
//! closure lives in its own root row and a world with no pins and no
//! shared dependencies nests exactly the old depth. The rows are the
//! dialog's own ([`progress::summary_row`]) — one vocabulary, live
//! from the synced summaries — and the whole block CENTERS in the
//! half: one left pad for every row, measured against the widest row
//! of all of them (not the visible window, so scrolling never shifts
//! the block sideways), the nesting's left edge kept — and vertically
//! when the tree fits, the block floating mid-panel until overflow
//! hands the glass to the scroll. THE PIN: a pinned process's name
//! wears the palette's thumbtack as a SUFFIX, in the CLI pin
//! vocabulary's blue — the ROW FACE's own ([`progress::summary_row`],
//! so the verb dialog and the monitor tree speak it alike). The
//! table's name carries NO suffix: the table has the fact's own
//! FIRST COLUMN — the glyph there, blank otherwise — so the marker
//! can never eat into the name beside it.
//!
//! THE BOTTOM HALF is the flat table of ALL configured processes —
//! including the `Banished` and `Idle` the tree leaves out — gutter ·
//! pin · name · preset (`—` when unselected) · state · pid · uptime ·
//! runs · cpu · memory · disk · hover-end (the accumulated read/write
//! PAIR,
//! slash-joined, spaces dropped), name-sorted, human units, `—`
//! wherever the stats frame carries no row (the same live gate as
//! `pid`: absence IS the `None`). The frame is joined by NAME
//! against the summaries — telemetry rides its own channel, the truth
//! its own; the table is where the two meet. The face is ratatui's
//! own [`Table`]: the header pinned to its row, the rows scrolling
//! beneath, the columns laid by the computed budgets ([`columns`]) —
//! the eleven gaps between them breathing one-to-two cells wide when
//! the window can afford it, the name spending the rest. THE STRIPES:
//! the rows alternate the two shades — even rows 236, odd the base
//! 234 — and the widget paints a row's strip WHOLE (the gaps
//! included), so each stripe is one continuous band over the base the
//! half paints under everything; the header keeps its dim face on the
//! base, and the glass below the last row rests on it too. THE
//! MARKS: the selector's law — the keyboard-selected row speaks the
//! gutter's yellow `>`, the mouse-hovered row the cyan `>` and the
//! end's cyan `<` (hover wins when they coincide), no inverted bar
//! anywhere. And the
//! half's top rule reads TITLE-ALONE — the bare title, the tree
//! rule's exact shape, the focus keeping the title's bold face.
//!
//! Each half scrolls independently when its content overflows: the
//! wheel scrolls the half under the cursor (the geometry written
//! back at render — the one site that always runs), Up/Down scroll
//! the FOCUSED half, and the focused half's border speaks (its title
//! bold where the other recedes dim).

use ratatui::Frame;
use ratatui::layout::Constraint;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Row;
use ratatui::widgets::Table;
use ratatui::widgets::TableState;
use unicode_width::UnicodeWidthStr;

use crate::cli::glyphs::Glyphs;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::wire::ProcessSummary;
use crate::wire::StatsFrame;

use super::driver::DashboardDriver;
use super::driver::Half;
use super::driver::Tab;
use super::driver::settle_table_view;
use super::progress;
use super::theme;

mod rows;
mod sidebar;
mod tree;

pub(super) use self::rows::table_header;
pub(super) use self::rows::table_rows;
pub(in crate::tui) use self::sidebar::SIDEBAR_MIN_COLS;
pub(in crate::tui) use self::sidebar::filtered_catalog;
pub(in crate::tui) use self::sidebar::sidebar_hit;
use self::tree::tree_rows;
// The bare window draws the tree body alone — the widget's one truth,
// re-exported so `super::dashboard::tree_rows` reaches `tui::bare`.
pub(super) use self::tree::tree_rows as bare_tree_rows;

/// The table's column budgets: fixed cells for every fact but the
/// name and the preset — the surplus lifted toward those two
/// columns' catalog contents first (the ladder in
/// [`columns`]), the name absorbing the tail. The budgets ARE the
/// widget's columns: a [`Constraint::Length`] per fact, the name's
/// width computed first. The header speaks the same widths, so the
/// columns never shift between the header and the rows.
const PRESET_CELLS: u16 = 7;
const STATE_CELLS: u16 = 15;
const PID_CELLS: u16 = 7;
const UPTIME_CELLS: u16 = 6;
/// The pin column — the FIRST fact: the palette's thumbtack for the
/// pinned, blank otherwise, one cell whole (the dedicated cell
/// absorbs a wide themed glyph's overflow where a name suffix would
/// let it eat the name).
const PIN_CELLS: u16 = 1;
/// The gutter column — FIRST of all, before the pin: the selector's
/// own mark. The keyboard-selected row carries the yellow `>`
/// ([`theme::CARET`]), the mouse-hovered row the cyan `>`
/// ([`theme::WORKING`]) — hover wins when they coincide — and an
/// unmarked row spends a blank cell.
const GUTTER_CELLS: u16 = 1;
/// The hover-end column — LAST of all, after disk: the hovered row's
/// cyan `<` ([`theme::WORKING`]); an unhovered row spends a blank.
const END_CELLS: u16 = 1;
/// The runs column — the header names the summary's restarts plus
/// the FIRST run (`runs`, 4 cells whole; extremes truncate honestly).
const RUNS_CELLS: u16 = 4;
const CPU_CELLS: u16 = 6;
const MEMORY_CELLS: u16 = 9;
/// The disk pair: two compacted human counts joined by `/`
/// (`5.3MiB/1.2GiB`); extremes truncate honestly.
const DISK_CELLS: u16 = 14;
const FIXED_CELLS: u16 = GUTTER_CELLS
    + PIN_CELLS
    + PRESET_CELLS
    + STATE_CELLS
    + PID_CELLS
    + UPTIME_CELLS
    + RUNS_CELLS
    + CPU_CELLS
    + MEMORY_CELLS
    + DISK_CELLS
    + END_CELLS;

/// The twelve columns make eleven gaps.
const COLUMN_GAPS: u16 = 11;
/// The name column's floor (a 1-cell name column would truncate every
/// name into noise; below the floor the row overflows and the
/// renderer clips — honest at any width).
const NAME_FLOOR: u16 = 8;

/// The columns' layout for one render, with the air between them —
/// THE SURPLUS LADDER, content before air. THE BASE first: the
/// fixed facts at their `Length` budgets, the floors (the name's 8,
/// the preset's 7), and the eleven gaps' FIRST cell — the minimum
/// space (below it the floors clamp and the renderer clips, honest
/// at any width; the gap's first cell rides only where the width
/// permits). Then the surplus, in order: the NAME lifts toward
/// `widest_name` — the catalog's widest, never past its content;
/// the PRESET lifts toward `widest_preset` — the widest active
/// preset text, the `—` the presetless contribute, a preset longer
/// than its seven cells finally whole when the width holds it, the
/// name's floor never dropped; the GAPS' SECOND cell — one more per
/// gap, never a third, demoted behind both contents; and the
/// REMAINDER to the name — the absorber's tail. The honesty law
/// stands: a fact wider than its column truncates as ever. The
/// widths are all COMPUTED, every fact a plain `Length`: the
/// widget's solver shares a `Min`'s slack with the trailing air,
/// which would drift the columns off the budgets the header and the
/// rows both speak. The facts are CATALOG-SCOPED
/// ([`column_facts`]) — a scroll never reflows the header, the
/// widths move only when the catalog moves. Returns the gap width
/// and the columns in the rows' cell order.
pub(super) fn columns(
    table_width: u16,
    widest_name: u16,
    widest_preset: u16,
) -> (u16, [Constraint; 12]) {
    // THE BASE: the floors and the gaps' first cell, where the
    // width permits it — the surplus starts above that.
    let spare = table_width.saturating_sub(FIXED_CELLS + NAME_FLOOR);
    let mut air = u16::from(spare >= COLUMN_GAPS);
    let mut surplus = spare.saturating_sub(air * COLUMN_GAPS);
    let mut name = NAME_FLOOR;
    let mut preset = PRESET_CELLS;

    // (a) THE NAME TO CONTENT — lifted toward the catalog's widest,
    // never past it; the surplus caps the lift when the width runs
    // out mid-way.
    let name_lift = widest_name.saturating_sub(name).min(surplus);
    name += name_lift;
    surplus -= name_lift;

    // (b) THE PRESET TO CONTENT — the lift spends the surplus, not
    // the name: the name's floor never dropped.
    let preset_lift = widest_preset.saturating_sub(preset).min(surplus);
    preset += preset_lift;
    surplus -= preset_lift;

    // (c) THE GAPS' SECOND CELL — one more per gap, never a third.
    if surplus >= COLUMN_GAPS {
        air = 2;
        surplus -= COLUMN_GAPS;
    }

    // (d) THE REMAINDER TO THE NAME — the absorber's role survives
    // as the ladder's tail.
    name += surplus;

    (
        air,
        [
            Constraint::Length(GUTTER_CELLS),
            Constraint::Length(PIN_CELLS),
            Constraint::Length(name),
            Constraint::Length(preset),
            Constraint::Length(STATE_CELLS),
            Constraint::Length(PID_CELLS),
            Constraint::Length(UPTIME_CELLS),
            Constraint::Length(RUNS_CELLS),
            Constraint::Length(CPU_CELLS),
            Constraint::Length(MEMORY_CELLS),
            Constraint::Length(DISK_CELLS),
            Constraint::Length(END_CELLS),
        ],
    )
}

/// The catalog's two column facts — the widest name and the widest
/// active-preset text (the `—` the presetless contribute, one cell),
/// measured in display cells over the WHOLE catalog. CATALOG-SCOPED
/// on purpose: a viewport reading would shift the columns on every
/// walk — the widths move only when the catalog moves. Pure.
pub(super) fn column_facts(summaries: &[ProcessSummary]) -> (u16, u16) {
    let mut widest_name = 0;
    let mut widest_preset = 1; // the `—` speaks even over a presetless horde
    for summary in summaries {
        widest_name = widest_name.max(summary.name.to_string().width() as u16);
        let preset = summary
            .active_preset
            .as_ref()
            .map(|preset| preset.to_string())
            .unwrap_or_else(|| String::from("—"));
        widest_preset = widest_preset.max(preset.width() as u16);
    }
    (widest_name, widest_preset)
}

/// The tab strip's label for one tab: `[1] dashboard` — self-naming —
/// and `[2] monitor: <aimed>` (the aimed process's name; `—` when the
/// catalog aims at nothing). Pure, unit-tested.
fn tab_label(tab: Tab, chosen: Option<&ProcessName>) -> String {
    match tab {
        Tab::Dashboard => String::from("[1] dashboard"),
        Tab::Monitor => match chosen {
            Some(name) => format!("[2] monitor: {name}"),
            None => String::from("[2] monitor: —"),
        },
    }
}

/// The tab strip: both screens' topmost row — the two labels joined
/// by ` · `, the ACTIVE tab bold where the other recedes dim. The
/// click rects ride back with the spans: one per label, exactly the
/// cells the label spends, so a MouseDown routes by label. Pure, so
/// the arithmetic is unit-tested.
pub(super) fn strip(
    active: Tab,
    chosen: Option<&ProcessName>,
    area: Rect,
) -> (Vec<Span<'static>>, Vec<(Rect, Tab)>) {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let mut spans = vec![Span::raw(" ")];
    let mut hits = Vec::new();
    let mut x = area.x + 1;
    for (index, tab) in [Tab::Dashboard, Tab::Monitor].into_iter().enumerate() {
        let label = tab_label(tab, chosen);
        if index > 0 {
            spans.push(Span::styled(" · ", dim));
            x += 3;
        }
        let style = if tab == active {
            Style::new().add_modifier(Modifier::BOLD)
        } else {
            dim
        };
        spans.push(Span::styled(label.clone(), style));
        hits.push((
            Rect {
                x,
                y: area.y,
                width: label.width() as u16,
                height: 1,
            },
            tab,
        ));
        x += label.width() as u16;
    }
    (spans, hits)
}

/// The dashboard's frame: the content area split into the two halves
/// — the tree on top, the catalog below — each half a bordered region
/// whose border speaks the focus and whose bottom rule carries the
/// scroll needle. THE SIDEBAR: past the width gate the tree half's
/// LEFT edge gains the category column (its own top rule `categories`,
/// the focused face speaking) — the tree's rule and body recede to
/// the remaining width, the table half below untouched; below the
/// gate the filter RESETS to `<no filter>` and a Categories focus
/// falls home to the tree (an invisible filter is a trap, a focused
/// invisible column a stranded one). The scroll offsets clamp HERE,
/// at the render (the one site that always runs), the halves'
/// geometry riding back to the driver for the wheel's under-cursor
/// routing — the split EXPLICIT ARITHMETIC (the tree the top
/// floor-half, the catalog the rest): no solver ambiguity on an odd
/// height, the geometry every frame speaks the geometry the seat
/// arithmetic reads. THE FILTER: the seated category's member set —
/// the table renders the subset (the seat addressing filtered rows
/// only), the tree re-roots over the filtered law, the filtered
/// table's rule NAMES the category so a narrowed table never
/// masquerades as the world; the chrome counts stay global. `modal_up`
/// is the footer's truth law reaching the panel: while a modal owns
/// the keyboard, the half's in-panel hints (`↑/↓ select`, `enter
/// menu`) hide — the keys they name answer the modal, not the
/// table.
pub(super) fn render(
    frame: &mut Frame,
    area: Rect,
    summaries: &[ProcessSummary],
    stats: &StatsFrame,
    glyphs: &Glyphs,
    driver: &mut DashboardDriver,
    hint: &mut crate::tui::hint::HintSink,
) {
    let tree_height = area.height / 2;
    let tree_area = Rect {
        height: tree_height,
        ..area
    };
    let table_area = Rect {
        y: area.y + tree_height,
        height: area.height - tree_height,
        ..area
    };
    driver.table_area = table_area;

    // THE SIDEBAR'S GATE: width alone decides the column — its rows,
    // its width (the widest row, floored at the rule's own minimum,
    // the cap clamping), and the tree's recede. Below the gate the
    // view resets (the shrink law) and the focus falls home; the
    // render is the one site that always runs.
    let column = if area.width >= SIDEBAR_MIN_COLS {
        let rows = sidebar::sidebar_rows(driver.seat, &driver.categories);
        driver.seat = driver.seat.min(driver.categories.len());
        let width = sidebar::sidebar_width(&rows)
            .clamp(sidebar::SIDEBAR_FLOOR, sidebar::SIDEBAR_CAP)
            .min(area.width);
        let column = Rect { width, ..tree_area };
        driver.sidebar_area = column;
        driver.tree_area = Rect {
            x: area.x + width,
            width: area.width.saturating_sub(width),
            ..tree_area
        };
        Some((column, rows))
    } else {
        driver.seat = 0;
        driver.sidebar_scroll = 0;
        driver.sidebar_area = Rect::default();
        driver.tree_area = tree_area;
        if driver.focus == Half::Categories {
            driver.focus = Half::Tree;
        }
        None
    };

    // THE TREE: the seated filter's law — `None` (`<no filter>`) is
    // the unfiltered law bit-for-bit.
    let filter = driver.filter_set();
    let tree = tree_rows(summaries, glyphs, driver.throb_tick, filter.as_ref());
    match column {
        Some((rect, rows)) => {
            render_sidebar_half(
                frame,
                rect,
                driver.focus == Half::Categories,
                &rows,
                driver.seat,
                &mut driver.sidebar_scroll,
            );
            render_tree_half(
                frame,
                driver.tree_area,
                driver.focus == Half::Tree,
                &tree,
                &mut driver.tree_scroll,
            );
        }
        None => {
            render_tree_half(
                frame,
                driver.tree_area,
                driver.focus == Half::Tree,
                &tree,
                &mut driver.tree_scroll,
            );
        }
    }

    // THE SELECTION'S CLAMP — the render's law, the same one the
    // scrolls keep: a shrunken CATALOG — or a freshly seated filter —
    // can never leave the cursor dangling past the last VISIBLE row,
    // and an empty view has no cursor at all. THE HOVER READS THE
    // SAME LAW: the pointer's seat clamps to the fresh view at the
    // render — motion holds the truth between frames, the render
    // holds it against a view that moved under it. BOTH ADDRESS THE
    // FILTERED catalog: hidden rows are unaddressable.
    let visible = filtered_catalog(summaries, filter.as_ref());
    driver.table_selected = match driver.table_selected {
        Some(selected) if !visible.is_empty() => Some(selected.min(visible.len() - 1)),
        _ => None,
    };
    driver.hover = match driver.hover {
        Some(hover) if !visible.is_empty() => Some(hover.min(visible.len() - 1)),
        _ => None,
    };

    let header = table_header();
    let rows = table_rows(&visible, stats, glyphs, driver.table_selected, driver.hover);
    // The half's own hint legs read the SEATED ROW — the summary
    // the cursor names, the pin bit and the restart gate the row
    // verbs' legs speak (the clamp already ran at the render).
    // THE CATALOG'S TWO COLUMN FACTS — the ladder's inputs,
    // measured over the WHOLE catalog (a scroll — and a filter seat —
    // never reflows the header): the widest name and the widest
    // active preset.
    let facts = column_facts(summaries);
    // THE FILTERED TABLE'S MARK: the rule names the active category
    // (the selection's yellow — the sidebar caret's own voice) so a
    // narrowed table never masquerades as the world; `<no filter>`
    // runs the bare title.
    let rule_facts = driver
        .seated_category()
        .map(|name| Span::styled(name.to_string(), Style::new().fg(theme::CARET)));
    render_table_half(
        frame,
        table_area,
        top_rule(
            "processes",
            rule_facts,
            None,
            driver.focus == Half::Table,
            table_area.width,
        ),
        header,
        rows,
        facts,
        driver.table_selected.and_then(|i| visible.get(i).copied()),
        driver,
        hint,
    );
}

/// The tree's half: its ONE rule — the top (the bottom border
/// retired; the body grew the freed row) — then the body rows. THE
/// NEEDLE'S NEW HOME: the scroll needle rides the top rule's right
/// end, in the rule grammar's tail slot, built AFTER the clamp (the
/// settled scroll is the only truth the needle may speak — a stale
/// count over a fit view would be a lie). THE CENTERING: the whole
/// tree block centers in the half, both ways. Horizontal — the pad
/// measured against the widest row of ALL rows (not the visible
/// window, so scrolling never shifts the block sideways), and every
/// row carries the same pad, so the nesting's left edge stays a left
/// edge. Vertical — when the tree FITS the body, blank rows open the
/// view (half the slack, floored) and the block floats mid-panel;
/// the moment it overflows, the air retires and the scroll owns the
/// glass. The offset clamps against the real content; an overflowed
/// budget is worth nothing (the half never renders).
///
/// The body is [`render_tree_body`]'s — the rule row spends this
/// half's first row and the body render takes the rest, the clamp
/// settling before the needle reads the scroll it names. Under the
/// sidebar the half's rect is the tree's own — right of the column,
/// the rule and the body receding with it.
fn render_tree_half(
    frame: &mut Frame,
    area: Rect,
    focused: bool,
    rows: &[Line<'static>],
    scroll: &mut usize,
) {
    if area.height < 2 || area.width == 0 {
        *scroll = 0;
        return;
    }
    // THE BODY, first — the clamp inside settles the scroll the
    // needle below reads (the settled scroll is the only truth the
    // needle may speak).
    let body = Rect {
        y: area.y + 1,
        height: area.height - 1,
        ..area
    };
    render_tree_body(frame, body, rows, scroll);
    // THE SCROLL NEEDLE: the top rule's tail — `↑ N` hugging the
    // right cap once the view is scrolled (a top-of-half owes no
    // needle), the same dim face the bottom rule speaks.
    let dim = Style::new().add_modifier(Modifier::DIM);
    let needle = (*scroll > 0)
        .then(|| format!("↑ {scroll}"))
        .map(|prose| Span::styled(prose, dim));
    frame.render_widget(
        Paragraph::new(top_rule("tree", None, needle, focused, area.width)),
        Rect { height: 1, ..area },
    );
}

/// The sidebar's half: its ONE rule — the top (`categories`, the
/// focused face speaking, the tree rule's exact grammar) — then the
/// column's rows, left-flush (the caret hangs in the head cell, the
/// text column never shifts). The clamp and the seat's
/// ensure-visible drag settle here — the one site that always runs —
/// the scroll never stranded past the last row, the seat always on
/// the glass.
fn render_sidebar_half(
    frame: &mut Frame,
    area: Rect,
    focused: bool,
    rows: &[Line<'static>],
    seat: usize,
    scroll: &mut usize,
) {
    if area.height < 2 || area.width == 0 {
        *scroll = 0;
        return;
    }
    // THE CLAMP, then the seat's drag: the window moves just enough
    // to bring the seat back (the table's own ensure-visible law).
    let budget = (area.height - 1) as usize;
    *scroll = (*scroll).min(rows.len().saturating_sub(budget));
    if seat < *scroll {
        *scroll = seat;
    } else if seat >= *scroll + budget {
        *scroll = seat + 1 - budget;
    }
    let body = Rect {
        y: area.y + 1,
        height: area.height - 1,
        ..area
    };
    let view: Vec<Line<'static>> = rows.iter().skip(*scroll).take(budget).cloned().collect();
    frame.render_widget(Paragraph::new(view), body);
    frame.render_widget(
        Paragraph::new(top_rule("categories", None, None, focused, area.width)),
        Rect { height: 1, ..area },
    );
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
/// footer — one body, two frames.
pub(super) fn render_tree_body(
    frame: &mut Frame,
    area: Rect,
    rows: &[Line<'static>],
    scroll: &mut usize,
) {
    if area.height == 0 || area.width == 0 {
        *scroll = 0;
        return;
    }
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
    frame.render_widget(Paragraph::new(view), area);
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
fn render_table_half(
    frame: &mut Frame,
    area: Rect,
    rule: Line<'static>,
    header: Row<'static>,
    rows: Vec<Row<'static>>,
    facts: (u16, u16),
    selected_summary: Option<&ProcessSummary>,
    driver: &mut DashboardDriver,
    hint: &mut crate::tui::hint::HintSink,
) {
    let scroll = &mut driver.table_scroll;
    let selected = driver.table_selected;
    if area.height < 3 || area.width == 0 {
        *scroll = 0;
        return;
    }
    frame.render_widget(Paragraph::new(rule), Rect { height: 1, ..area });

    let body = Rect {
        y: area.y + 1,
        height: area.height - 2,
        ..area
    };
    settle_table_view(scroll, body.height, rows.len(), selected);
    // THE FLOOR, under everything: the panel's own shade — paint
    // patches only the bg the rows don't speak — the stripes land
    // over one floor.
    frame
        .buffer_mut()
        .set_style(body, Style::new().bg(theme::PANEL));

    let (air, widths) = columns(body.width, facts.0, facts.1);
    let catalog = rows.len();
    let table = Table::new(rows, widths).header(header).column_spacing(air);
    frame.render_stateful_widget(table, body, &mut TableState::new().with_offset(*scroll));
    // The half's own hint legs, read AFTER the clamp (the cursor the
    // rule names is the cursor the body shows) — and under the
    // modal's truth law: a modal owning the keys hides the hints
    // whole. The legs ride to the rule's render, where the compose
    // (the hover's bold) and the targets' recording live.
    let hints = table_hints(driver.focus, catalog, selected_summary, hint.modal_up);
    render_bottom_rule(frame, area, hints, *scroll, hint);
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
/// advertisement alone. A MODAL UP hides the slot whole (the keys
/// the legs name answer the modal). The legs speak
/// [`crate::tui::hint`]'s template — the compose at the rule's
/// render (the hover's bold, the targets). Pure.
fn table_hints(
    focus: Half,
    catalog: usize,
    selected: Option<&ProcessSummary>,
    modal_up: bool,
) -> Option<Vec<(&'static str, &'static str)>> {
    if modal_up {
        return None;
    }
    let mut legs: Vec<(&'static str, &'static str)> = Vec::new();
    if focus == Half::Table && catalog > 0 {
        legs.push(("↑/↓", "select"));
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
pub(super) fn table_hit(
    area: Rect,
    scroll: usize,
    len: usize,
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
    Some(((row - first) as usize).saturating_add(scroll).min(last))
}

/// The bottom rule with the scroll needle hugging the right edge —
/// `↑ N` once the view is scrolled, bare body otherwise (a top-of-
/// half owes no needle) — and, table-half days, the hint legs hugging
/// the LEFT edge behind `══` (the template's own face): the
/// half's own keybinds, advertised only where they can work (the
/// keybind-table law). At narrow widths the hints truncate FIRST —
/// the cut never splits a glyph — retiring whole when nothing fits;
/// the needle keeps its own floor (below needle + 8 the row runs
/// bare, the needle retiring rather than cramp).
fn render_bottom_rule(
    frame: &mut Frame,
    area: Rect,
    legs: Option<Vec<(&'static str, &'static str)>>,
    scroll: usize,
    hint: &mut crate::tui::hint::HintSink,
) {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let needle = (scroll > 0)
        .then(|| format!("↑ {scroll}"))
        .map(|prose| Span::styled(prose, dim));
    let hover = hint.hover;
    let hints = legs
        .as_ref()
        .map(|legs| crate::tui::hint::compose(legs, hover));
    frame.render_widget(
        Paragraph::new(bottom_rule(hints.as_deref(), needle.clone(), area.width)),
        Rect {
            y: area.y + area.height - 1,
            height: 1,
            ..area
        },
    );
    // THE HINTS' TARGETS: the left slot's legs — behind `─══ ` (the
    // cap, the pair, the air: offset 4, the rule's own chrome) —
    // recorded against the rule row, the budget the rule's own
    // arithmetic (both slots' chrome, ten cells, minus the needle's
    // own). A leg the budget cut records nothing — an invisible hint
    // is no target.
    if let Some(legs) = legs {
        let needle_cells = needle.as_ref().map_or(0, |span| span.width()) as u16;
        hint.row(
            &legs,
            area.x + 4,
            area.y + area.height.saturating_sub(1),
            area.width.saturating_sub(10 + needle_cells),
            false,
        );
    }
}

/// One rule row — the house grammar ([`super::monitor`]'s composed
/// rules): the `─` caps, the `═` body, the information keeping its
/// own style behind one space of air — the TITLE rides bare, the
/// grammar's `══ ` before it and ` ` after it its whole air, so the
/// word sits exactly at column 4 (the horde summary's own indent).
/// The dashboard's halves carry
/// the focus in the TITLE (bold where the other half recedes dim),
/// and the info slot may carry FACTS beside the title — the table
/// half's daemon-wide link — joined by the three-cell ` · `; the
/// TAIL slot (the tree's one rule is its only bearer — the table
/// passes `None`) carries the scroll needle hugging the right cap.
/// The accounting: cap, `══`, air, info, air, body, [air, tail, air,
/// `══`], cap — six cells of chrome around the whole information
/// (ten with a tail, the bottom rule's own arithmetic), so the body
/// runs `width − 6 − info` (− tail − 4 more on tail days) and the
/// line lands exactly on the width. THE NARROW
/// CASCADE: the needle wins over the `═` body — the body shrinks to
/// nothing before the tail retires whole (rather cramps than lies,
/// the bottom rule's own law) — and the mid-zone law stands under
/// both: below the rule's minimum the title retires and the body
/// runs bare between the caps, the tail gone with it.
fn top_rule(
    title: &'static str,
    facts: Option<Span<'static>>,
    tail: Option<Span<'static>>,
    focused: bool,
    width: u16,
) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let title_style = if focused {
        Style::new().add_modifier(Modifier::BOLD)
    } else {
        dim
    };
    // THE INFO SLOT: the title, then — facts days — the three-cell
    // join and the facts themselves.
    let info_cells =
        title.width() as u16 + facts.as_ref().map_or(0, |span| span.width() as u16 + 3);
    let tail_cells = tail.as_ref().map_or(0, |span| span.width() as u16);
    let mut spans = vec![Span::styled("─", dim)];
    // THE TAIL'S RULE: ten cells of chrome around info + tail; the
    // body takes what remains (its floor is nothing — the airs merge
    // at the fit's edge). Below the fit the tail retires whole and
    // today's rule runs on.
    if let Some(tail) = tail.filter(|_| width >= info_cells + tail_cells + 10) {
        let body = Span::styled(
            "═".repeat(width as usize - 10 - info_cells as usize - tail_cells as usize),
            dim,
        );
        spans.push(Span::styled("══ ", dim));
        spans.push(Span::styled(title, title_style));
        if let Some(facts) = facts {
            spans.push(Span::styled(" · ", dim));
            spans.push(facts);
        }
        spans.push(Span::styled(" ", dim));
        spans.push(body);
        spans.push(Span::styled(" ", dim));
        spans.push(tail);
        spans.push(Span::styled(" ", dim));
        spans.push(Span::styled("══", dim));
        spans.push(Span::styled("─", dim));
        return Line::from(spans);
    }
    if width < info_cells + 8 {
        if width >= 2 {
            spans.push(Span::styled("═".repeat(width as usize - 2), dim));
            spans.push(Span::styled("─", dim));
        }
        return Line::from(spans);
    }
    let body = Span::styled("═".repeat(width as usize - 6 - info_cells as usize), dim);
    spans.push(Span::styled("══ ", dim));
    spans.push(Span::styled(title, title_style));
    if let Some(facts) = facts {
        spans.push(Span::styled(" · ", dim));
        spans.push(facts);
    }
    spans.push(Span::styled(" ", dim));
    spans.push(body);
    spans.push(Span::styled("─", dim));
    Line::from(spans)
}

/// THE NET RULE'S GATE: whether the horde holds something running —
/// the link facts only speak while a child serves or a walk moves.
/// The bottom rule, two-slot: the hint legs hug the LEFT edge behind
/// `══` (`─══ ↑/↓ select ═══════ ↑ 3 ══─` — the house grammar), the
/// scroll needle hugs the RIGHT edge before `══`. The hints truncate
/// first (both slots' chrome is ten cells plus the needle; nothing
/// left for even one cell retires the hints whole — the needle keeps
/// the row's job); the needle's own floor stands (`width < needle +
/// 8` runs the row bare). The accounting: cap, [`══`, air, hints,
/// air], body, [air, needle, air], `══`, cap. Either way the line
/// lands exactly on the width. Pure — the tests own the arithmetic.
fn bottom_rule(
    hints: Option<&[Span<'static>]>,
    needle: Option<Span<'static>>,
    width: u16,
) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let needle_cells = needle.as_ref().map_or(0, |span| span.width() as u16);
    let mut spans = vec![Span::styled("─", dim)];
    if width < 8 || (needle.is_some() && width < needle_cells + 8) {
        if width >= 2 {
            spans.push(Span::styled("═".repeat(width as usize - 2), dim));
            spans.push(Span::styled("─", dim));
        }
        return Line::from(spans);
    }
    // The hints' budget: both slots' chrome (10) plus the needle;
    // nothing left retires them whole (the cut never splits a glyph).
    let hints = hints.and_then(|spans| {
        let budget = width.saturating_sub(10 + needle_cells);
        let cut = super::monitor::truncate_spans(spans, budget);
        cut.iter()
            .map(|span| span.width())
            .sum::<usize>()
            .gt(&0)
            .then_some(cut)
    });
    let hint_cells = hints
        .as_ref()
        .map(|spans| spans.iter().map(|span| span.width() as u16).sum::<u16>())
        .unwrap_or(0);
    // The body fills whatever the slots leave: cap + `══` + cap is the
    // bare floor (4); the needle spends its cells and two airs; the
    // hints spend theirs and their four (`══` pair included).
    let body = Span::styled(
        "═".repeat(
            width as usize
                - 4
                - if needle.is_some() {
                    needle_cells as usize + 2
                } else {
                    0
                }
                - if hints.is_some() {
                    hint_cells as usize + 4
                } else {
                    0
                },
        ),
        dim,
    );
    if let Some(hints) = hints {
        spans.push(Span::styled("══", dim));
        spans.push(Span::styled(" ", dim));
        spans.extend(hints);
        spans.push(Span::styled(" ", dim));
    }
    spans.push(body);
    if let Some(needle) = needle {
        spans.push(Span::styled(" ", dim));
        spans.push(needle);
        spans.push(Span::styled(" ", dim));
    }
    spans.push(Span::styled("══", dim));
    spans.push(Span::styled("─", dim));
    Line::from(spans)
}

#[cfg(test)]
mod tests;
