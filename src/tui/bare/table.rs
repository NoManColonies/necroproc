//! The tabular's bare body, beside the table it renders: the
//! widget's own face under the file law (the child topic-file
//! pattern) — the header + the full catalog over the WHOLE body
//! rect, the cursor's and hover's clamp, the ripple's tail wash.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Table;
use ratatui::widgets::TableState;

use crate::wire::ProcessSummary;

use super::Monitor;
use super::dashboard;
use super::theme;
use crate::tui::driver::DashboardDriver;
use crate::tui::driver::settle_table_view;

/// The table's bare body: the header + the full catalog over the
/// WHOLE body rect — no rules above or below (the footer lives
/// outside), the columns computed over the body's own width (the
/// surplus ladder and the name-floor law holding — the dashboard's
/// ONE [`dashboard::columns`] fn, hiding disk below 90 cells;
/// below the name's floor the row overflows and the
/// renderer clips — honest at any width). The cursor and the hover
/// clamp against the fresh catalog at the render (the one site that
/// always runs — a shrunken catalog can never leave either dangling
/// past the last row), the viewport settles (the clamp, then the
/// ensure-visible seat — [`settle_table_view`]), the
/// panel's floor paints under everything, and the striped rows land
/// over it — the selection's yellow gutter and the hover's cyan
/// marks speaking the chooser law exactly as the full half's do. THE
/// RIPPLE'S TAIL: the visible rows wash after them — the screen row
/// the render's own arithmetic (the header spends the body's first
/// row), the strip the body's FULL width (a stripe has no centered
/// text to stop at).
pub(super) fn bare_table_body(
    frame: &mut Frame,
    area: Rect,
    monitor: &Monitor,
    dashboard: &mut DashboardDriver,
    now: std::time::Instant,
) {
    if area.height == 0 || area.width == 0 {
        dashboard.table_scroll = 0;
        return;
    }
    // THE RENDER'S CLAMP: the cursor and the hover settle against the
    // fresh catalog — the full render's own law, the bare window's
    // one site.
    dashboard.table_selected = match dashboard.table_selected {
        Some(selected) if !monitor.summaries.is_empty() => {
            Some(selected.min(monitor.summaries.len() - 1))
        }
        _ => None,
    };
    dashboard.hover = match dashboard.hover {
        Some(hover) if !monitor.summaries.is_empty() => {
            Some(hover.min(monitor.summaries.len() - 1))
        }
        _ => None,
    };
    let (widest_name, widest_preset) = dashboard::column_facts(&monitor.summaries);
    let (air, widths) = dashboard::columns(area.width, widest_name, widest_preset);
    let disk = dashboard::show_disk(area.width);
    let header = dashboard::table_header(disk);
    let catalog: Vec<&ProcessSummary> = monitor.summaries.iter().collect();
    let rows = dashboard::table_rows(
        &catalog,
        &dashboard.latest,
        monitor.glyphs,
        dashboard.table_selected,
        dashboard.hover,
        disk,
    );
    // THE RENDER CLAMPS ONLY; the DATA BUDGET feeds the keys' settle.
    settle_table_view(&mut dashboard.table_scroll, area.height, rows.len(), None);
    dashboard.table_budget = (area.height as usize).saturating_sub(1);
    // THE FLOOR, under everything: the panel's own shade — paint
    // patches only the bg the rows don't speak (the below-last-row
    // glass shows the floor, as the half's does).
    frame
        .buffer_mut()
        .set_style(area, Style::new().bg(theme::panel()));
    let table = Table::new(rows, widths).header(header).column_spacing(air);
    frame.render_stateful_widget(
        table,
        area,
        &mut TableState::new().with_offset(dashboard.table_scroll),
    );
    // THE RIPPLE'S TAIL: the wash rides the same viewport the rows
    // spoke — the owner read straight off the catalog, the strip the
    // body's full width. THE ORIGIN the MIDDLE: the ring travels
    // both ways.
    let ripples = &dashboard.ripples;
    for (index, summary) in catalog
        .iter()
        .enumerate()
        .skip(dashboard.table_scroll)
        .take((area.height as usize).saturating_sub(1))
    {
        let strip = Rect {
            x: area.x,
            y: area.y + 1 + (index - dashboard.table_scroll) as u16,
            width: area.width,
            height: 1,
        };
        ripples.wash(
            frame.buffer_mut(),
            strip,
            &summary.name,
            now,
            dashboard::ripple::Origin::Centre,
        );
    }
}
