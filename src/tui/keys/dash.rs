//! The dashboard's own dispatch — the focus cycle, the seat walk,
//! the table's verb surface — lifted beside the keybinding table so
//! the table file stays legible (the house tests-file pattern; the
//! file law). The arms are the monitor's mirrors with the dashboard's
//! own index space: every surface addresses the VISIBLE catalog under
//! the seated filter, never the raw summaries.

use crossterm::event::KeyCode;

use crate::entity::State;
use crate::wire::ProcessSummary;

use super::Flow;
use super::step_scroll;
use crate::tui::driver::DashboardDriver;
use crate::tui::driver::Half;
use crate::tui::driver::Tab;
use crate::tui::modal::ConfirmAction;
use crate::tui::modal::Kind;
use crate::tui::monitor::Monitor;
use crate::tui::session::Session;

/// The dashboard's own dispatch: Tab and Right cycle the focus
/// forward, Left and shift-tab the reverse (the dropdown is
/// monitor-scoped); on the table half Up/Down walk the selection
/// cursor over the VISIBLE catalog (the view follows at the render),
/// under the sidebar they walk the seat (the filter following), on
/// the tree half they stay the scroll they always were (the wheel
/// scrolls any surface regardless); Enter opens the selected row's
/// verb menu — the one dispatch surface the dashboard owns. THE
/// SIDEBAR OWNS NO ENTER: the seat is the application (the arrows
/// already selected), so the key answers only on the table half.
pub(super) fn dashboard_key(
    key_code: KeyCode,
    state: &mut Session,
    monitor: &mut Monitor,
    dashboard_driver: &mut DashboardDriver,
) -> Flow {
    match key_code {
        // THE CYCLE, TWO PAIRS: Tab and Right ride the forward
        // sequence; Left and shift-tab ride the reverse — the arrows
        // opposite each other exactly as the tab pair is (one
        // gesture per direction, two keys per gear). `l`/`h` ride
        // the same gears as silent aliases — never advertised (the
        // absence pins hold that line).
        KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => {
            // THE FORWARD GEAR: Tree → Table → Categories → Tree
            // where the sidebar renders (the width gate's truth, the
            // session's cols); below the gate the two-stop toggle —
            // the cycle can't degrade onto a dead stop, and the
            // render resets a Categories focus the shrink left
            // standing.
            dashboard_driver.focus = cycle_forward(state, dashboard_driver.focus);
            Flow::Continue
        }
        KeyCode::Left | KeyCode::BackTab | KeyCode::Char('h') => {
            // THE REVERSE GEAR: Categories → Table → Tree where the
            // sidebar renders; below the gate the two-stop toggle,
            // whose inverse is itself. A focus the shrink stranded
            // on Categories still answers (the render homes it; the
            // dispatch never meets a dead stop either way).
            dashboard_driver.focus = cycle_reverse(state, dashboard_driver.focus);
            Flow::Continue
        }
        // THE WALK, `k`/`j` its silent aliases — the same arms, the
        // focused half's own step (the table's seat, the column's
        // seat, the tree's scroll).
        KeyCode::Up | KeyCode::Char('k') => {
            match dashboard_driver.focus {
                Half::Table => {
                    let visible = visible_catalog(monitor, dashboard_driver);
                    dashboard_driver.move_selection(visible.len(), -1);
                }
                Half::Categories => dashboard_driver.move_seat(-1),
                Half::Tree => scroll_half(dashboard_driver, -1),
            }
            Flow::Continue
        }
        KeyCode::Down | KeyCode::Char('j') => {
            match dashboard_driver.focus {
                Half::Table => {
                    let visible = visible_catalog(monitor, dashboard_driver);
                    dashboard_driver.move_selection(visible.len(), 1);
                }
                Half::Categories => dashboard_driver.move_seat(1),
                Half::Tree => scroll_half(dashboard_driver, 1),
            }
            Flow::Continue
        }
        // THE VERB MENU: Enter on the selected row opens the
        // state-appropriate glass (the modal then owns the keys; Esc
        // closes, Enter dispatches). THE TABLE HALF'S KEY: the tree
        // half's Enter is unmapped — the menu is the row's dispatch
        // and the tree is click-inert, so its focus owes nothing to
        // the key (the arrows walk its scroll instead). No selection
        // — the key is unmapped, like every gated verb.
        KeyCode::Enter if dashboard_driver.focus == Half::Table => {
            if let Some(selected) = dashboard_driver.table_selected
                && let Some(summary) = visible_catalog(monitor, dashboard_driver)
                    .get(selected)
                    .copied()
            {
                // THE KEYS ANSWER THE CURSOR: the settle first — the
                // drifted-out seat parks back into view, so the
                // anchor's strip arithmetic reads a painted row.
                dashboard_driver.settle_selection(visible_catalog(monitor, dashboard_driver).len());
                // The glass SEATS at the selected row — the same
                // strip arithmetic the hit-test reads forward (rule +
                // header above the glass, the scroll window between
                // them).
                let strip = selected.saturating_sub(dashboard_driver.table_scroll) as u16;
                let anchor = super::super::modal::Anchor {
                    row: dashboard_driver.table_area.y + 2 + strip,
                    band: dashboard_driver.table_area,
                };
                state.modal = Some(Kind::menu(summary, anchor));
            }
            Flow::Continue
        }
        // THE PRESETS CHOOSER: `space`, the monitor's `space presets`
        // brought to the selection — the same glass the pane's key
        // raises, built from the SEATED summary's own facts (the
        // summary carries its presets and the active bit) and bound
        // to the ROW's name (the dispatch reads the raiser, never the
        // monitor's chosen at Enter time). The glass SEATS on the row
        // — the menu's own anchor arithmetic. Every state welcome:
        // even a banished row may re-summon INTO a preset (the pin
        // API IS the preset-selection API), the daemon's own gate
        // answering the wire. The toggle stays free — the standing
        // `space`-closes-the-picker arm is modal chrome, answering
        // every chooser regardless of which face raised it.
        KeyCode::Char(' ') if dashboard_driver.focus == Half::Table => {
            if let Some(selected) = dashboard_driver.table_selected
                && let Some(summary) = visible_catalog(monitor, dashboard_driver)
                    .get(selected)
                    .copied()
            {
                // THE KEYS ANSWER THE CURSOR: the settle first — the
                // drifted-out seat parks back into view, so the
                // anchor's strip arithmetic reads a painted row.
                dashboard_driver.settle_selection(visible_catalog(monitor, dashboard_driver).len());
                let strip = selected.saturating_sub(dashboard_driver.table_scroll) as u16;
                let anchor = super::super::modal::Anchor {
                    row: dashboard_driver.table_area.y + 2 + strip,
                    band: dashboard_driver.table_area,
                };
                if let Some(kind) = Kind::presets(
                    &summary.presets,
                    summary.active_preset.as_ref(),
                    &summary.name,
                    Some(anchor),
                ) {
                    state.modal = Some(kind);
                }
            }
            Flow::Continue
        }
        // THE ROW'S QUICK VERBS: `p` and `r`, the monitor's
        // chosen-row pair brought to the selection — scoped like
        // Enter (the TABLE half's keys, a seated cursor the gate; the
        // tree half's keys stay its scroll). `p` asks the pin bit's
        // own question — every state welcome, the bit naming the
        // toggle's direction; `r` asks only where the daemon's gate
        // would take the call — the pane rule's restart set
        // (`Alive`/`Degraded` bounce, `Crashed` revives, `DepsFailed`
        // runs the cascade) — the at-rest states hiding the key. The
        // glass rises; the dispatch walks the wire (quietly here —
        // the table is the progress view).
        KeyCode::Char('p') if dashboard_driver.focus == Half::Table => {
            if let Some(summary) = dashboard_driver.table_selected.and_then(|selected| {
                visible_catalog(monitor, dashboard_driver)
                    .get(selected)
                    .copied()
            }) {
                let name = summary.name.clone();
                state.modal = Some(if summary.pinned {
                    Kind::confirm(&format!("unpin \"{name}\"?"), ConfirmAction::Unpin(name))
                } else {
                    Kind::confirm(&format!("pin \"{name}\"?"), ConfirmAction::Pin(name))
                });
            }
            Flow::Continue
        }
        KeyCode::Char('r') if dashboard_driver.focus == Half::Tree => {
            Flow::Control(monitor.refresh_tasks())
        }
        KeyCode::Char('r') if dashboard_driver.focus == Half::Table => {
            if let Some(summary) = dashboard_driver.table_selected.and_then(|selected| {
                visible_catalog(monitor, dashboard_driver)
                    .get(selected)
                    .copied()
            }) && matches!(
                summary.state,
                State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed
            ) {
                let name = summary.name.clone();
                state.modal = Some(Kind::confirm(
                    &format!("restart \"{name}\"?"),
                    ConfirmAction::Restart(name),
                ));
            }
            Flow::Continue
        }
        // THE CATEGORY'S QUICK VERBS: `p` and `P` under the SIDEBAR's
        // focus — the item-50 dialog's pair brought to the seated
        // category, asking through the CONFIRM GLASS like every
        // control verb (`pin "cat"?` / `unpin "cat"?`, the cursor
        // born on cancel). The confirm's dispatch walks QUIETLY (the
        // dashboard is the quiet law's page — no progress dialog; the
        // rows speak the walk as they flip; a refusal rides the
        // footer note). The request is the category-aimed shape (no
        // names): the daemon resolves the members, the `validated`
        // frame naming the resolved set. THE GATES: the key answers
        // only where the seat is a REAL category — over `<no filter>`
        // (seat 0) and past a shrunken catalog it is unmapped (the
        // gated-verb law; below the width gate the focus can never
        // stand here at all). `p`'s TABLE arm above keeps the row
        // toggle's confirm — the focus repoints the key; `P` is the
        // column's own (the uppercase unmapped everywhere else).
        KeyCode::Char('p') if dashboard_driver.focus == Half::Categories => {
            if let Some(category) = dashboard_driver.seated_category().cloned() {
                state.modal = Some(Kind::confirm(
                    &format!("pin \"{category}\"?"),
                    ConfirmAction::PinCategory(category),
                ));
            }
            Flow::Continue
        }
        KeyCode::Char('P') if dashboard_driver.focus == Half::Categories => {
            if let Some(category) = dashboard_driver.seated_category().cloned() {
                state.modal = Some(Kind::confirm(
                    &format!("unpin \"{category}\"?"),
                    ConfirmAction::UnpinCategory(category),
                ));
            }
            Flow::Continue
        }
        // THE STANDING SEARCH'S UNDO: esc over a submitted query
        // clears it (the rows grow back — the view resets to the
        // top); esc over nothing stays the old unmapped key. The
        // mode's own escs never reach here — the capture owns the
        // keys while editing ([`super::search`]).
        KeyCode::Esc => {
            if matches!(
                dashboard_driver.table_search.esc(),
                crate::tui::search::Esc::Cleared
            ) {
                dashboard_driver.table_selected = Some(0);
                dashboard_driver.table_scroll = 0;
            }
            Flow::Continue
        }
        _ => Flow::Continue,
    }
}

/// The table's VISIBLE catalog under the seated filter AND the
/// search's query — the walk, the hit-test, the menu, and the quick
/// verbs' shared index space
/// ([`super::super::dashboard::filtered_catalog`]'s derivation over
/// the driver's own filter and [`Search`]). The seat's one read;
/// hidden rows are unaddressable. Keys-siblings share it (the
/// search capture's arrows walk the same set).
pub(super) fn visible_catalog<'a>(
    monitor: &'a Monitor,
    driver: &DashboardDriver,
) -> Vec<&'a ProcessSummary> {
    let filter = driver.filter_set();
    super::super::dashboard::filtered_catalog(
        &monitor.summaries,
        filter.as_ref(),
        &driver.table_search,
    )
}

/// The focus cycle's forward step — Tab and the horizontal arrows'
/// shared face: Tree → Table → Categories → Tree where the sidebar
/// renders (the width gate's truth, the session's cols), the
/// two-stop toggle below it. Pure — the unit tests pin every stop.
fn cycle_forward(state: &Session, focus: Half) -> Half {
    match focus {
        Half::Tree => Half::Table,
        Half::Table if state.cols >= super::super::dashboard::SIDEBAR_MIN_COLS => Half::Categories,
        Half::Table => Half::Tree,
        Half::Categories => Half::Tree,
    }
}

/// The focus cycle's reverse step — shift-tab's own face, the true
/// inverse: Categories → Table → Tree where the sidebar renders; a
/// Tree focus comes home around to Categories. Below the gate the
/// two-stop toggle, whose inverse is itself (Tree ↔ Table both
/// ways); a Categories focus the shrink stranded (the render homes
/// it before the dispatch can meet it) still answers — Table.
/// Pure — the unit tests pin every stop.
fn cycle_reverse(state: &Session, focus: Half) -> Half {
    match focus {
        Half::Tree if state.cols >= super::super::dashboard::SIDEBAR_MIN_COLS => Half::Categories,
        Half::Tree => Half::Table,
        Half::Table => Half::Tree,
        Half::Categories => Half::Table,
    }
}

/// The focused half's scroll: one row per press (the diary arrows'
/// step), saturating at both ends — the render clamps the top against
/// the real content, this saturates the bottom. The sidebar owns no
/// arrows-scroll: under its focus the arrows walk the seat.
fn scroll_half(driver: &mut DashboardDriver, lines: isize) {
    match driver.focus {
        Half::Tree => {
            driver.tree_scroll = step_scroll(driver.tree_scroll, lines);
        }
        Half::Table => {
            driver.table_scroll = step_scroll(driver.table_scroll, lines);
        }
        Half::Categories => {}
    }
}

// The `Tab` arm's guard reads the enum only — the monitor's match
// above never names [`Tab`] here; the import stands for the docs'
// links' sake.
const _: Option<Tab> = None;
