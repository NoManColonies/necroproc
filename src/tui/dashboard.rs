//! The dashboard: the TUI's landing screen — the living tree on the
//! top half, the whole catalog as a flat table on the bottom, and the
//! tab strip both screens share. Past the width gate the tree half's
//! left edge gains the CATEGORY SIDEBAR ([`sidebar`]): the registry's
//! rows under their own rule — the title at the house grammar's
//! seat, air its only chrome — the whole column recessed on the
//! monitor pane's floor, running seamless to the tree's edge — the
//! seat IS the filter, and the filter
//! reaches both halves — the table rendering the seated category's
//! subset, the tree re-rooting over the filtered law ([`tree`]).
//! THE WIDE FACE: past 180 columns the panels leave the stack for
//! THREE columns — sidebar · tree · table, left to right, each full
//! height, one seam dividing tree from table (the sidebar's own
//! retired — its panel seamless) — the sidebar's
//! budget its own law (the widest row, floored 18, capped 28), the
//! rest splitting half tree / half table, the tree taking the floor
//! (the stacked face's own precedent, the tree half's floor-half);
//! 120–179 keeps the stack (the sidebar beside the tree half alone)
//! and below 120 the sidebar is absent — the recorded areas keep the
//! hover, the wheel, and the clicks exact across every face. THE
//! WIDE TREE'S FOOTER: in this face the tree half spends its last
//! row on the bottom rule — the needle's slot moving down with it
//! (the top rule title-alone), the `↑/↓ scroll` pair speaking where
//! the verbs can work; the sidebar's float and the table's rule
//! their own laws, untouched.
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
//! to the top level behind a separator — never a selected pin: the
//! pin is already a tree-root, its closure living in its own root
//! row, and only the filter's unselected pin may rise) — so a pinned
//! process's closure lives in its own root row and a world with no pins and no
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
//! base, and the glass below the last row rests on it too. AND A
//! STATE CHANGE RIPPLES ITS ROW ([`ripple`]): the paint's own sight
//! diffs the summaries against the last-seen states, and a changed
//! state ripples its row tinted toward the new state — the table's
//! from the MIDDLE out (the ring both ways), the tree's from its
//! text's LEFT edge (one front travelling rightward, the intensity
//! falling as it goes) — the table's whole stripe, the tree's text
//! only, the ripples stacking and the newest tent winning where
//! tents share a column. AND A ROW THAT LEAVES THE TREE IS
//! BACKSPACED AWAY ([`leaver`]): the leaving row holds its line
//! while its text is erased from the right, one cell every 10ms,
//! the line shutting on the last cell — the seated category's
//! switch exempt (the tree re-roots at once), the dialogs playing
//! nothing. THE
//! MARKS: the selector's law — the keyboard-selected row speaks the
//! gutter's yellow `>`, the mouse-hovered row the cyan `>` and the
//! end's cyan `<` (hover wins when they coincide), no inverted bar
//! anywhere. And under a seated filter the narrowed halves mark
//! themselves — the table's and the tree's top rules alike name the
//! active category in the caret's yellow, one facts slot one voice
//! (`processes · web`, `tree · web`); over `<no filter>` both run
//! title-alone (the bare title, the focus keeping the bold face).
//!
//! Each half scrolls independently when its content overflows: the
//! wheel scrolls the half under the cursor (the geometry written
//! back at render — the one site that always runs) — seated like
//! unseated, one law: the offset steps, the keys own the cursor —
//! Up/Down scroll
//! the FOCUSED half (the table's walking its visible selection, the
//! keys' settle parking the view on the walked row), and the focused
//! half's border speaks (its title
//! bold where the other recedes dim).

use ratatui::buffer::Buffer;
use ratatui::layout::Constraint;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Row;
use ratatui::widgets::StatefulWidget;
use ratatui::widgets::Table;
use ratatui::widgets::TableState;
use ratatui::widgets::Widget;
use unicode_width::UnicodeWidthStr;

use crate::cli::glyphs::Glyphs;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::wire::ProcessSummary;
use crate::wire::StatsFrame;

use super::CHROME_ROWS;
use super::driver::DashboardDriver;
use super::driver::Half;
use super::driver::Tab;
use super::driver::settle_table_view;
use super::note::Note;
use super::progress;
use super::theme;

mod collapse;
pub(crate) mod leaver;
pub(crate) mod ripple;
mod rows;
mod rules;
mod sidebar;
mod tree;

pub(super) use self::rows::table_header;
pub(super) use self::rows::table_rows;
use self::rules::render_bottom_rule;
pub(in crate::tui) use self::rules::top_rule;
pub(in crate::tui) use self::sidebar::SIDEBAR_MIN_COLS;
pub(in crate::tui) use self::sidebar::filtered_catalog;
pub(in crate::tui) use self::sidebar::sidebar_hit;
pub(in crate::tui) use self::tree::Membership;
pub(in crate::tui) use self::tree::render_tree_body;
pub(super) use self::tree::render_tree_half;
pub(in crate::tui) use self::tree::tree_rows;
pub(in crate::tui) use self::tree::tree_rows_named;
// The bare window draws the tree body alone — the widget's one truth,
// re-exported so `super::dashboard::tree_rows` reaches `tui::bare` —
// NAMED, the ripple's wash keyed by owner.
pub(super) use self::tree::tree_rows_named as bare_tree_rows_named;

/// THE WIDE FACE'S GATE: past 180 columns the panels leave the
/// stack for three columns — sidebar · tree · table, left to right,
/// each full height — 120–179 keeping today's law (the sidebar
/// beside the tree-over-table stack) and below 120 the sidebar-less
/// stack.
const THREE_COL_MIN_COLS: u16 = 180;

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

/// THE STRIP'S WARNING, the resize-lock contest's sentence: the
/// aimed process named, the truth spoken (the pane's size is the
/// holder's), and the release named (the lock frees when their
/// window exits — the disappearance law's own promise). Pure, so the
/// words stay unit-tested.
pub(super) fn strip_warning(name: &ProcessName) -> String {
    format!(
        "Warning: Other session is holding the resize seat for {name} — \
         this pane's size is theirs, and the view may be mangled until it exits"
    )
}

/// THE WARNING TAIL'S WINDOW: the strip row's free cells past the
/// logo, the two labels, and their separators — where the walked
/// chunk lives, two cells of air reserved ahead of it (the chunk's
/// own seam, never flush against the label). The gate's arithmetic —
/// the geometry's, not the text's: the render passes the CURRENT
/// window each frame, so a resize re-derives it. Pure, unit-tested.
pub(super) fn strip_note_window(row_width: u16, chosen: Option<&ProcessName>) -> usize {
    let consumed = " NECROPROC ".width()
        + 1
        + tab_label(Tab::Dashboard, None).width()
        + 3
        + tab_label(Tab::Monitor, chosen).width()
        + 2;
    (row_width as usize).saturating_sub(consumed)
}

/// The tab strip: both screens' topmost row — THE LOGO leading (the
/// brand block's ` NECROPROC ` at the row's own left edge — identity
/// chrome, no click target), then the two labels joined by ` · `,
/// the ACTIVE tab bold where the other recedes dim. The click rects
/// ride back with the spans: one per label, exactly the cells the
/// label spends, so a MouseDown routes by label — their geometry
/// shifted by the logo's cells (the render-time law). Pure, so the
/// arithmetic is unit-tested.
///
/// THE WARNING'S TAIL — the strip's carousel tenant: when the
/// resize seat is contested (the caller hands the standing note) and
/// the MONITOR tab is active (the PAGE GATE — one comparison), the
/// walked chunk rides after the labels in `theme::WARN` yellow (the
/// log line's WARN severity voice), display-only and inert to the
/// mouse (the click targets stay exactly the labels' cells). On the
/// dashboard the row keeps today's plain labels even while the lock
/// is contested — the walk itself continues behind the scenes (the
/// machine is tab-blind; the gate is the display's, not the
/// walker's). The note's own clamp truncates the chunk to the
/// window; [`super::view`]'s `truncate_spans` remains the row's
/// final guard.
pub(super) fn strip(
    active: Tab,
    chosen: Option<&ProcessName>,
    note: Option<&Note>,
    area: Rect,
) -> (Vec<Span<'static>>, Vec<(Rect, Tab)>) {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let logo = crate::tui::theme::brand_block("NECROPROC");
    let mut spans = vec![logo.clone(), Span::raw(" ")];
    let mut hits = Vec::new();
    let mut x = area.x + logo.width() as u16 + 1;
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
    // THE TENANT'S FACE: the page gate first — the tail speaks only
    // under the monitor tab — then the chunk, clamped to the free
    // window and wearing the warning yellow. The seam's two cells
    // are the window's own subtraction.
    if active == Tab::Monitor
        && let Some(note) = note
    {
        let window = strip_note_window(area.width, chosen);
        let chunk = note.visible(window);
        if !chunk.is_empty() {
            spans.push(Span::raw("  "));
            spans.push(Span::styled(
                chunk,
                Style::new().fg(crate::tui::theme::WARN),
            ));
        }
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
    buf: &mut Buffer,
    area: Rect,
    summaries: &[ProcessSummary],
    stats: &StatsFrame,
    glyphs: &Glyphs,
    driver: &mut DashboardDriver,
    hint: &mut crate::tui::hint::HintSink,
) {
    // THE RIPPLE'S SIGHT — the paint's own diff at the render's head,
    // ONE `now` captured here serving sight, wash and beat: a changed
    // state births its row's ripple (the first paint seeding
    // silently), and the flying pile prunes its spent.
    let now = std::time::Instant::now();
    driver.ripples.sight(summaries, now);

    // THE WIDE FACE'S GATE: width alone decides the columns' face —
    // past 180 the panels lay out side by side (the arithmetic in
    // the sidebar's gate below), under it the stacked law stands.
    let wide = area.width >= THREE_COL_MIN_COLS;

    // THE COLLAPSED FACE'S GATE: height under the roof (the chrome
    // counted back in — [`collapse`] compares TERMINAL rows) and not
    // wide: the whole face hands to the collapse render — ONE live
    // half over the other's title strip, focus keeping its panel's
    // interior at any height. [`collapse`] keeps every law this
    // render keeps — the sidebar's gate, the clamp, the recorded
    // areas — so the routing never learns the face changed. The
    // early return became a call: the ripple's beat derives below
    // this face too.
    if !wide && area.height + CHROME_ROWS < collapse::COLLAPSE_MAX_ROWS {
        collapse::render(buf, area, summaries, stats, glyphs, driver, hint, now);
        driver.ripple_at = driver
            .ripples
            .next_wake(now)
            .map(tokio::time::Instant::from_std);
        driver.leaver_at = driver
            .leavers
            .next_wake(now)
            .map(tokio::time::Instant::from_std);
        return;
    }

    let tree_height = area.height / 2;
    let stacked_tree_area = Rect {
        height: tree_height,
        ..area
    };
    let mut table_area = Rect {
        y: area.y + tree_height,
        height: area.height - tree_height,
        ..area
    };

    // THE SIDEBAR'S GATE: width alone decides the column — its rows,
    // its width (the widest row, floored at the rule's own minimum,
    // the cap clamping), and the recorded rect: the column's cells
    // PLUS the retired seam's cell (the panel seamless — paint and
    // routing alike), while the tree keeps paying `width + 1` (the
    // geometry arithmetic untouched, only ownership moves), and the
    // hover's clamp rides the seat's. Below the gate the view resets
    // (the shrink law) and the focus falls home; the render is the
    // one site that always runs.
    let column = if area.width >= SIDEBAR_MIN_COLS {
        let rows = sidebar::sidebar_rows(driver.seat, driver.sidebar_hover, &driver.categories);
        driver.seat = driver.seat.min(driver.categories.len());
        driver.sidebar_hover = driver
            .sidebar_hover
            .map(|hover| hover.min(driver.categories.len()));
        let width = sidebar::sidebar_width(&rows)
            .clamp(sidebar::SIDEBAR_FLOOR, sidebar::SIDEBAR_CAP)
            .min(area.width);
        if wide {
            // THE THREE COLUMNS: sidebar · tree · table, left to
            // right, each full height. The sidebar's budget its own
            // law (the widest row, floored 18, capped 28 — the
            // stacked face's arithmetic bit-for-bit); the rest after
            // the two seams splits half tree / half table, the tree
            // taking the FLOOR (the stacked face's own precedent —
            // the tree half's floor-half), the table the odd cell's
            // ceiling. Explicit arithmetic, no solver — the recorded
            // areas are the geometry every frame speaks.
            let remaining = area.width - width - 2;
            let tree_width = remaining / 2;
            // THE RETIRED SEAM'S CELL: the column's rect grows by it
            // (the panel seamless — the backdrop paints it, the
            // routing answers it); the tree's x keeps paying
            // `width + 1`.
            let sidebar_rect = Rect {
                width: width + 1,
                ..area
            };
            let tree_rect = Rect {
                x: area.x + width + 1,
                width: tree_width,
                ..area
            };
            table_area = Rect {
                x: tree_rect.x + tree_width + 1,
                width: remaining - tree_width,
                ..area
            };
            driver.sidebar_area = sidebar_rect;
            driver.tree_area = tree_rect;
            Some((sidebar_rect, rows))
        } else {
            // THE RETIRED SEAM'S CELL: the wide face's growth, the
            // stacked face alike — the column's rect covers the cell
            // the tree still pays.
            let sidebar_rect = Rect {
                width: width + 1,
                ..stacked_tree_area
            };
            driver.sidebar_area = sidebar_rect;
            driver.tree_area = Rect {
                x: area.x + width + 1,
                width: area.width.saturating_sub(width + 1),
                ..stacked_tree_area
            };
            Some((sidebar_rect, rows))
        }
    } else {
        driver.seat = 0;
        driver.sidebar_scroll = 0;
        driver.sidebar_hover = None;
        driver.sidebar_area = Rect::default();
        driver.tree_area = stacked_tree_area;
        if driver.focus == Half::Categories {
            driver.focus = Half::Tree;
        }
        None
    };
    driver.table_area = table_area;

    // THE TREE: the seated filter's law — `None` (`<no filter>`) is
    // the unfiltered law bit-for-bit — over the LIVING world (the
    // dashboard's membership; the dialogs ride `All` through the
    // thin adapter).
    let filter = driver.filter_set();
    // THE NAMED TREE: the rows beside their owners — the wash keyed
    // by owner ([`ripple`]).
    let (tree, owners): (Vec<_>, Vec<_>) = tree_rows_named(
        summaries,
        glyphs,
        driver.throb_tick,
        filter.as_ref(),
        Membership::Living,
    )
    .into_iter()
    .unzip();
    // THE NARROWED HALVES' MARK: the rules name the active category
    // (the selection's yellow — the sidebar caret's own voice) so a
    // narrowed half never masquerades as the world; `<no filter>`
    // runs the bare titles. One build, both bearers — the tree
    // threads it into its rule beside the table's own.
    let rule_facts = driver
        .seated_category()
        .map(|name| Span::styled(name.to_string(), Style::new().fg(theme::CARET)));
    // THE SEARCH'S SPAN: the input riding the table rule's info slot
    // after the facts — the mode's own face ([`rules::search_span`]).
    let search_span = rules::search_span(&driver.table_search, glyphs);
    match column {
        Some((rect, rows)) => {
            // THE SURVIVING SEAM: the tree│table divide in the three
            // columns' face alone — the sidebar's own seam retired
            // (the column's panel runs seamless to the tree's edge,
            // the former seam's cell the column's own air).
            if wide {
                rules::render_seam(
                    buf,
                    Rect {
                        x: driver.tree_area.x + driver.tree_area.width,
                        width: 1,
                        ..area
                    },
                );
            }
            // THE COLUMN'S OWN HINT SURFACE: the shared session sink
            // re-addressed to the sidebar's float — the table rule's
            // legs and the float's legs recording under distinct
            // surfaces (the hover-bold's address names the site that
            // owns the leg).
            let mut sidebar_sink = hint.with_surface(crate::tui::hint::HintSurface::SidebarRule);
            sidebar::render_sidebar_half(
                buf,
                rect,
                driver.focus == Half::Categories,
                driver.title_hover == Some(Half::Categories),
                &rows,
                driver.seat,
                &mut driver.sidebar_scroll,
                &mut sidebar_sink,
            );
            render_tree_half(
                buf,
                driver.tree_area,
                driver.focus == Half::Tree,
                driver.title_hover == Some(Half::Tree),
                &tree,
                &owners,
                &mut driver.tree_scroll,
                wide,
                rule_facts.clone(),
                hint,
                filter.as_ref(),
                &mut driver.leavers,
                &driver.ripples,
                now,
            );
        }
        None => {
            render_tree_half(
                buf,
                driver.tree_area,
                driver.focus == Half::Tree,
                driver.title_hover == Some(Half::Tree),
                &tree,
                &owners,
                &mut driver.tree_scroll,
                false,
                rule_facts.clone(),
                hint,
                filter.as_ref(),
                &mut driver.leavers,
                &driver.ripples,
                now,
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
    let visible = filtered_catalog(summaries, filter.as_ref(), &driver.table_search);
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
    render_table_half(
        buf,
        table_area,
        top_rule(
            "processes",
            rule_facts,
            search_span,
            None,
            driver.focus == Half::Table,
            driver.title_hover == Some(Half::Table),
            table_area.width,
        ),
        header,
        rows,
        &visible,
        facts,
        driver.table_selected.and_then(|i| visible.get(i).copied()),
        driver,
        hint,
        now,
    );
    // THE RIPPLE'S BEAT, derived at the render's tail: the earliest
    // boundary among the flying, `None` once none fly — the beat
    // spins only while ripples fly. THE LEAVER'S BEAT beside it: the
    // earliest backspace boundary among the flying ghosts.
    driver.ripple_at = driver
        .ripples
        .next_wake(now)
        .map(tokio::time::Instant::from_std);
    driver.leaver_at = driver
        .leavers
        .next_wake(now)
        .map(tokio::time::Instant::from_std);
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
    buf.set_style(body, Style::new().bg(theme::PANEL));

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
fn table_hints(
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
pub(super) fn table_hit(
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
pub(super) fn title_hit(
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

#[cfg(test)]
mod tests;
