//! The collapsed face: the dashboard's height gate — a terminal too
//! short for the stack (under [`COLLAPSE_MAX_ROWS`] rows, the chrome
//! counted back in) trades the two-half stack for ONE live panel and
//! one title strip. THE RAISE LAW: focus keeps its half alive — the
//! focused half takes `height − 1` and renders WHOLE (its rule, its
//! body, its legs, the needle — the renderer's own face, whatever
//! half holds the arrows), the other half its title strip, ONE row,
//! rule-only. A collapsed tree strip with the sidebar is one row
//! SPLIT: the `categories` rule under the sidebar's width (the
//! retired seam's cell included), the `tree` rule under the rest.
//! Focus drives the face however it moves — the Tab cycle, the keys,
//! a strip click — the room and the body following at once, so a
//! resize never strands the work: the panel under the cursor keeps
//! its interior at any height. The strip's scroll zeroes at the
//! renderer's own height gate (a one-row glass holds no window — the
//! clamp law for free), the focused half's scroll clamps against its
//! real body. The recorded areas stay EXACT (the geometry every
//! frame speaks — the wheel, the hover, and the clicks route by them
//! at every face). The wide face (the width gate's three columns) is
//! immune: width decides the columns' face, height this one.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use ratatui::widgets::Widget;

use crate::cli::glyphs::Glyphs;
use crate::tui::driver::DashboardDriver;
use crate::tui::driver::Half;
use crate::wire::ProcessSummary;
use crate::wire::StatsFrame;

use super::rules::search_span;
use super::rules::top_rule;
use super::sidebar::SIDEBAR_MIN_COLS;
use super::sidebar::filtered_catalog;
use super::sidebar::{self};
use super::theme;

// The stacked face's own machinery, shared whole: the half renderers
// (the strip trips their gates), the row builders, the column facts.
use super::Membership;
use super::column_facts;
use super::render_table_half;
use super::render_tree_half;
use super::table_header;
use super::table_rows;
use super::tree_rows_named;

/// THE COLLAPSE GATE'S ROOF, in TERMINAL rows: the render's area rode
/// in under the chrome, so the gate adds [`crate::tui::CHROME_ROWS`]
/// back before comparing. Below it — and below the wide face's gate —
/// the dashboard raises one half over the other's strip; at it or
/// past, the stacked law stands.
pub(super) const COLLAPSE_MAX_ROWS: u16 = 40;

/// The collapsed face's render: the focused half whole, the strip
/// rule-only. The sidebar's gate keeps the stacked face's own law
/// (width alone decides the column — the seat's clamp, the shrink
/// reset, the focus's fall-home), and the render keeps the clamp law
/// (the one site that always runs): the cursor and the hover settle
/// against the filtered catalog at every face. The sight ran at the
/// caller's head; the ripple's wash rides the halves' renders, ONE
/// `now` handed in.
#[allow(clippy::too_many_arguments)]
pub(super) fn render(
    buf: &mut Buffer,
    area: Rect,
    summaries: &[ProcessSummary],
    tasks: &[crate::wire::TaskSummary],
    stats: &StatsFrame,
    glyphs: &Glyphs,
    driver: &mut DashboardDriver,
    hint: &mut crate::tui::hint::HintSink,
    now: std::time::Instant,
) {
    // THE SIDEBAR'S GATE: the stacked face's arithmetic verbatim —
    // the rows, the seat's clamp, the hover's, the width (the widest
    // row, floored at the rule's own minimum, the cap clamping).
    // Below the gate the view resets and the focus falls home.
    let column = if area.width >= SIDEBAR_MIN_COLS {
        let rows = sidebar::sidebar_rows(driver.seat, driver.sidebar_hover, &driver.categories);
        driver.seat = driver.seat.min(driver.categories.len());
        driver.sidebar_hover = driver
            .sidebar_hover
            .map(|hover| hover.min(driver.categories.len()));
        let width = sidebar::sidebar_width(&rows)
            .clamp(sidebar::SIDEBAR_FLOOR, sidebar::SIDEBAR_CAP)
            .min(area.width);
        Some(width)
    } else {
        driver.seat = 0;
        driver.sidebar_scroll = 0;
        driver.sidebar_hover = None;
        driver.sidebar_area = Rect::default();
        if driver.focus == Half::Categories {
            driver.focus = Half::Tree;
        }
        None
    };

    // THE CLAMP LAW — the same one the stacked face runs, the render
    // the one site that always runs: a shrunken catalog can never
    // leave the cursor (or the hover) dangling past the last VISIBLE
    // row, and an empty view has no cursor at all. Both address the
    // FILTERED catalog.
    let filter = driver.filter_set();
    driver.leavers.select(driver.seated_category().cloned());
    let visible = filtered_catalog(summaries, filter.as_ref(), &driver.table_search);
    driver.table_selected = match driver.table_selected {
        Some(selected) if !visible.is_empty() => Some(selected.min(visible.len() - 1)),
        _ => None,
    };
    driver.hover = match driver.hover {
        Some(hover) if !visible.is_empty() => Some(hover.min(visible.len() - 1)),
        _ => None,
    };

    // THE MARK: the seated category's name in the selection's yellow
    // — the stacked face's own facts slot, both bearers — and the
    // search's input riding after it (the mode's own face), its
    // window under the rule's own budget (the rect spans the face's
    // whole width).
    let rule_facts = driver
        .seated_category()
        .map(|name| Span::styled(name.to_string(), Style::new().fg(theme::caret())));
    let facts_cells = rule_facts
        .as_ref()
        .map_or(0, |span| 3 + span.width() as u16);
    let search_budget =
        super::rules::query_budget(area.width, "processes".len() as u16, facts_cells);
    let search_span = search_span(&driver.table_search, search_budget);

    // THE ARITHMETIC (explicit, no solver): the stack's order keeps —
    // the tree half top, the table below — focus taking the room
    // (`height − 1`), the other half its title strip. Categories
    // focus rides the top half (the sidebar lives there).
    let top_focused = !matches!(driver.focus, Half::Table);
    let top_height = if top_focused {
        area.height.saturating_sub(1)
    } else {
        1.min(area.height)
    };
    let bottom_height = if top_focused {
        1.min(area.height)
    } else {
        area.height.saturating_sub(1)
    };
    let top_y = area.y;
    let bottom_y = area.y + top_height;

    // THE TOP HALF'S RECTS: with the sidebar, the column's rect grown
    // across its retired seam's cell and the tree receding by it —
    // the stacked face's own shapes, the collapsed heights riding.
    let (sidebar_rect, tree_rect) = match column {
        Some(width) => {
            let seam_cell = width + 1;
            let sidebar_rect = Rect {
                width: seam_cell.min(area.width),
                y: top_y,
                height: top_height,
                ..area
            };
            let tree_rect = Rect {
                x: area.x + seam_cell,
                width: area.width.saturating_sub(seam_cell),
                y: top_y,
                height: top_height,
            };
            driver.sidebar_area = sidebar_rect;
            driver.tree_area = tree_rect;
            (Some(sidebar_rect), tree_rect)
        }
        None => {
            let tree_rect = Rect {
                y: top_y,
                height: top_height,
                ..area
            };
            driver.tree_area = tree_rect;
            (None, tree_rect)
        }
    };
    let table_rect = Rect {
        y: bottom_y,
        height: bottom_height,
        ..area
    };
    driver.table_area = table_rect;
    // THE REAL CURSOR'S CLAIM: the rule slot's own cell — the strip
    // fallback paints the same rect, so one claim serves both paths
    // (the view clears it each frame and claims it at the tail).
    if let Some(offset) = super::rules::search_caret_cell(
        &driver.table_search,
        table_rect.width,
        "processes".len() as u16,
        facts_cells,
    ) {
        driver.search_caret = Some((table_rect.x + offset, table_rect.y));
    }

    // THE HALVES' RENDERS — the same calls the stacked face makes,
    // the collapsed heights riding: the renderer whose half holds the
    // room paints whole (rule, body, legs, needle), the renderer
    // whose half is the strip trips its own height gate — the scroll
    // zeroes there, nothing paints, and the strip rule below is the
    // face's own brush. The rows ride NAMED beside their owners — the
    // ripple's wash keyed by owner ([`super::ripple`]).
    let (tree, tree_owners): (Vec<_>, Vec<_>) = tree_rows_named(
        summaries,
        tasks,
        driver.seated_category(),
        glyphs,
        driver.throb_tick,
        filter.as_ref(),
        Membership::Living,
    )
    .into_iter()
    .unzip();
    if let Some(sidebar_rect) = sidebar_rect {
        let rows = sidebar::sidebar_rows(driver.seat, driver.sidebar_hover, &driver.categories);
        let mut sidebar_sink = hint.with_surface(crate::tui::hint::HintSurface::SidebarRule);
        sidebar::render_sidebar_half(
            buf,
            sidebar_rect,
            driver.focus == Half::Categories,
            driver.title_hover == Some(Half::Categories),
            &rows,
            driver.seat,
            &mut driver.sidebar_scroll,
            &mut sidebar_sink,
        );
    }
    render_tree_half(
        buf,
        tree_rect,
        driver.focus == Half::Tree,
        driver.title_hover == Some(Half::Tree),
        &tree,
        &tree_owners,
        &mut driver.tree_scroll,
        false,
        false,
        rule_facts.clone(),
        hint,
        filter.as_ref(),
        &mut driver.leavers,
        &driver.ripples,
        now,
    );

    let disk = super::show_disk(table_rect.width);
    let header = table_header(disk);
    let rows = table_rows(
        &visible,
        stats,
        glyphs,
        driver.table_selected,
        driver.hover,
        disk,
    );
    let facts = column_facts(summaries);
    render_table_half(
        buf,
        table_rect,
        top_rule(
            "processes",
            rule_facts,
            // The span rides both faces' rules (the gates are mutually
            // exclusive — the strip paints only where the half's own
            // gate tripped) — the clone is the move law's price.
            search_span.clone(),
            None,
            driver.focus == Half::Table,
            driver.title_hover == Some(Half::Table),
            table_rect.width,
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

    // THE STRIP RULES: wherever a renderer's gate held — the strip's
    // one row, or a glass too small for the face at all — collapse
    // paints the rule itself, the half's own voice (dim where the
    // arrows answer elsewhere, bold in a degenerate glass that tripped
    // the focused half's gate too). The categories rule rides the
    // column's width when the strip split it.
    if let Some(sidebar_rect) = sidebar_rect.filter(|rect| rect.height < 3) {
        Paragraph::new(sidebar::sidebar_rule(
            driver.focus == Half::Categories,
            driver.title_hover == Some(Half::Categories),
            sidebar_rect.width,
        ))
        .render(
            Rect {
                height: 1,
                ..sidebar_rect
            },
            buf,
        );
    }
    if tree_rect.height < 2 {
        Paragraph::new(top_rule(
            "tree",
            None,
            None,
            None,
            driver.focus == Half::Tree,
            driver.title_hover == Some(Half::Tree),
            tree_rect.width,
        ))
        .render(
            Rect {
                height: 1,
                ..tree_rect
            },
            buf,
        );
    }
    if table_rect.height < 3 {
        Paragraph::new(top_rule(
            "processes",
            None,
            search_span.clone(),
            None,
            driver.focus == Half::Table,
            driver.title_hover == Some(Half::Table),
            table_rect.width,
        ))
        .render(
            Rect {
                height: 1,
                ..table_rect
            },
            buf,
        );
    }
}
