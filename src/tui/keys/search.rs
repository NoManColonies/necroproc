//! The search mode's capture: the block that lets the mode OWN the
//! keyboard — the config gate's own shape, run before the modal match
//! and the global arms ([`super::handle_key`]'s insertion point). The
//! three surfaces each own their input:
//!
//! - the dropdown ([`Kind::Processes`], the `Tab` glass) — `/` opens
//!   the mode whenever the glass is up; while editing, printables and
//!   Backspace edit at the caret (the cursor re-seating onto the
//!   first filtered row on a VALUE change — the reset rides the
//!   value), the ARROWS belong to the input — Left/Right walk the
//!   caret, Up/Down swallowed (the selection waits for the mode to
//!   end), enter submits, esc follows the commit-boundary ladder, and
//!   everything else is swallowed (`q` types, Tab waits); with the
//!   mode off, a standing search keeps esc for the clear (the dialog
//!   ladder: clear, then close);
//! - the dashboard's table half — `/` opens only on the focus
//!   (the focus-gated-verb law); while editing the same grammar runs
//!   over the table's own [`Search`], the reset zeroing the selection
//!   and the scroll;
//! - the monitor's chosen pane — `/` captures a terminal once. Up/Down
//!   scroll the results even during editing; the other arrows edit.
//!
//! Everything the mode does not own falls through (`None`): the
//! arrows and the walk OUTSIDE the mode ride the ordinary dispatch —
//! whose catalog reads are all filtered ([`super::dash`]'s and the
//! modal state's own) — so a standing search narrows every consumer
//! with no second index space.

use crossterm::event::KeyEvent;

use crate::entity::ProcessName;
use crate::tui::driver::DashboardDriver;
use crate::tui::driver::Half;
use crate::tui::driver::Tab;
use crate::tui::modal::Kind;
use crate::tui::monitor::Monitor;
use crate::tui::search::Esc;
use crate::tui::session::Session;
use crate::wire::ProcessSummary;

use super::Flow;

/// The capture: `Some(flow)` when the mode (or one of its opens)
/// took the key, `None` when the key falls through to the ordinary
/// dispatch. The config gate above outranks the mode; ctrl-c above
/// that — neither reaches here.
pub(super) fn capture(
    key: KeyEvent,
    state: &mut Session,
    monitor: &mut Monitor,
    dashboard_driver: &mut DashboardDriver,
) -> Option<Flow> {
    // THE DROPDOWN: the glass up — the mode's keys, its open, and
    // the standing clear all answer here.
    if let Some(kind) = state.modal.as_mut() {
        if kind.is_processes() {
            return dropdown_capture(kind, key, monitor);
        }
        // The other modals swallow as always — the capture is not
        // their business.
        return None;
    }
    if state.active == Tab::Monitor {
        return match monitor.search_key(key.code) {
            Ok(false) => None,
            Ok(true) => Some(Flow::Continue),
            Err(err) => {
                let prose = format!("scrollback search failed: {err}");
                tracing::warn!(target: crate::tui::LOG_TARGET, "{prose}");
                state.note = Some(crate::tui::note::Note::new(
                    prose,
                    tokio::time::Instant::now(),
                ));
                Some(Flow::Continue)
            }
        };
    }
    // THE TABLE: the dashboard's table half owns the keys while the
    // mode is on it.
    if state.active == Tab::Dashboard && dashboard_driver.table_search.editing() {
        return table_capture(key, dashboard_driver);
    }
    // THE TABLE'S OPEN: `/`, focus-gated like every table verb (the
    // tree half's `/` stays unmapped).
    if state.active == Tab::Dashboard
        && dashboard_driver.focus == Half::Table
        && key.code == crossterm::event::KeyCode::Char('/')
    {
        dashboard_driver.table_search.open();
        return Some(Flow::Continue);
    }
    None
}

/// The dropdown's capture: editing owns every key (the modal-match
/// law, sharpened); a standing search keeps only esc (the clear —
/// the dialog ladder's second step is the modal match's close);
/// `/` opens the mode; everything else falls through to the modal
/// match, whose walks and dispatch read the FILTERED set (the
/// filter-aware `up`/`down`/`selected`).
fn dropdown_capture(kind: &mut Kind, key: KeyEvent, monitor: &Monitor) -> Option<Flow> {
    if kind.search_editing() {
        match key.code {
            crossterm::event::KeyCode::Char(c) => {
                if let Kind::Processes { search, cursor, .. } = kind {
                    search.push(c);
                    reseat(cursor, search, &monitor.summaries);
                    // A VALUE CHANGE re-parks the window: the settle
                    // rides the reseat (the keys own the cursor).
                    kind.settle_window(&monitor.summaries);
                }
                return Some(Flow::Continue);
            }
            crossterm::event::KeyCode::Backspace => {
                if let Kind::Processes { search, cursor, .. } = kind
                    && search.backspace()
                {
                    reseat(cursor, search, &monitor.summaries);
                    // A VALUE CHANGE re-parks the window: the settle
                    // rides the reseat.
                    kind.settle_window(&monitor.summaries);
                }
                return Some(Flow::Continue);
            }
            // THE INPUT'S OWN ARROWS: Left/Right walk the caret —
            // never a value change, no reseat, no settle. Up/Down are
            // SWALLOWED (the selection waits for the mode to end —
            // the filtered walk is the standing keys' own, the
            // ordinary dispatch's filter-aware walk over the set).
            crossterm::event::KeyCode::Left => {
                if let Kind::Processes { search, .. } = kind {
                    search.left();
                }
                return Some(Flow::Continue);
            }
            crossterm::event::KeyCode::Right => {
                if let Kind::Processes { search, .. } = kind {
                    search.right();
                }
                return Some(Flow::Continue);
            }
            crossterm::event::KeyCode::Up | crossterm::event::KeyCode::Down => {
                return Some(Flow::Continue);
            }
            // The submit: the mode ends, the filter stands.
            crossterm::event::KeyCode::Enter => {
                if let Kind::Processes { search, .. } = kind {
                    search.submit();
                }
                return Some(Flow::Continue);
            }
            // The ladder's in-mode escs: the fresh cancel (exit AND
            // clear — the value change reseats the cursor onto the
            // grown set) or the re-entry's exit-only (the committed
            // value stands; no reset).
            crossterm::event::KeyCode::Esc => {
                if let Kind::Processes { search, cursor, .. } = kind {
                    let cleared = matches!(search.esc(), Esc::Cancelled);
                    if cleared {
                        reseat(cursor, search, &monitor.summaries);
                        // THE CLEAR re-parks the window: the settle
                        // rides the reseat.
                        kind.settle_window(&monitor.summaries);
                    }
                }
                return Some(Flow::Continue);
            }
            // THE MODE OWNS THE KEYBOARD: Tab waits for the mode to
            // end; `p`/`space`/digits type or wait — nothing
            // dispatches while the caret stands.
            _ => return Some(Flow::Continue),
        }
    }
    // THE STANDING SEARCH'S ESC: the clear (the ladder's first step —
    // the next esc falls through to the modal match's close).
    if key.code == crossterm::event::KeyCode::Esc && kind.search_standing() {
        if let Kind::Processes { search, cursor, .. } = kind {
            let cleared = matches!(search.esc(), Esc::Cleared);
            if cleared {
                reseat(cursor, search, &monitor.summaries);
                // THE CLEAR re-parks the window: the settle rides the
                // reseat.
                kind.settle_window(&monitor.summaries);
            }
        }
        return Some(Flow::Continue);
    }
    // THE DROPDOWN'S OPEN: `/` whenever the glass is up.
    if key.code == crossterm::event::KeyCode::Char('/') {
        if let Kind::Processes { search, .. } = kind {
            search.open();
        }
        return Some(Flow::Continue);
    }
    None
}

/// The table's capture: the mode owns the dashboard's keyboard while
/// editing — printables type (the reset zeroing the selection and the
/// scroll), the arrows walk the filtered catalog, enter submits, esc
/// follows the commit-boundary ladder, everything else is swallowed.
/// The table's capture: the mode owns the dashboard's keyboard while
/// editing — printables type at the caret (the reset zeroing the
/// selection and the scroll), the input's own arrows (Left/Right the
/// caret, Up/Down swallowed), enter submits, esc follows the
/// commit-boundary ladder, everything else is swallowed.
fn table_capture(key: KeyEvent, dashboard_driver: &mut DashboardDriver) -> Option<Flow> {
    match key.code {
        crossterm::event::KeyCode::Char(c) => {
            dashboard_driver.table_search.push(c);
            reset_view(dashboard_driver);
            Some(Flow::Continue)
        }
        crossterm::event::KeyCode::Backspace => {
            if dashboard_driver.table_search.backspace() {
                reset_view(dashboard_driver);
            }
            Some(Flow::Continue)
        }
        // THE INPUT'S OWN ARROWS: Left/Right walk the caret (never a
        // value change, no reset); Up/Down are SWALLOWED — the
        // selection waits for the mode to end (the filtered walk is
        // the standing keys' own, the ordinary dispatch's walk over
        // the narrowed catalog).
        crossterm::event::KeyCode::Left => {
            dashboard_driver.table_search.left();
            Some(Flow::Continue)
        }
        crossterm::event::KeyCode::Right => {
            dashboard_driver.table_search.right();
            Some(Flow::Continue)
        }
        crossterm::event::KeyCode::Up | crossterm::event::KeyCode::Down => Some(Flow::Continue),
        crossterm::event::KeyCode::Enter => {
            dashboard_driver.table_search.submit();
            Some(Flow::Continue)
        }
        crossterm::event::KeyCode::Esc => {
            // The fresh cancel's clear is a value change — the view
            // resets; the re-entry's exit-only esc never does.
            if matches!(dashboard_driver.table_search.esc(), Esc::Cancelled) {
                reset_view(dashboard_driver);
            }
            Some(Flow::Continue)
        }
        // THE MODE OWNS THE KEYBOARD: `q` types, `p`/`r`/`space` type
        // (never pin, restart, presets), Tab and the digits wait for
        // the mode to end.
        _ => Some(Flow::Continue),
    }
}

/// THE RESET, TABLE-SHAPED: the selection and the scroll zero onto
/// the top of the (newly narrowed or grown) set — the render's clamp
/// unseats the cursor over an empty set (the empty result's honest
/// face).
fn reset_view(dashboard_driver: &mut DashboardDriver) {
    dashboard_driver.table_selected = Some(0);
    dashboard_driver.table_scroll = 0;
}

/// THE RESEAT, DROPDOWN-SHAPED: a value change re-seats the name
/// cursor onto the first row the fresh query keeps — the first
/// visible row, the stale index never trusted. Over the empty set
/// nothing seats (the cursor keeps its stale name; `selected()`
/// answers None — Enter stays inert).
fn reseat(
    cursor: &mut ProcessName,
    search: &crate::tui::search::Search,
    summaries: &[ProcessSummary],
) {
    if let Some(summary) = summaries
        .iter()
        .find(|summary| search.matches(summary.name.as_str()))
    {
        *cursor = summary.name.clone();
    }
}
