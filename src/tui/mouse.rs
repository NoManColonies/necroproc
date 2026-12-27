//! The mouse dispatch: the wheel, the motion, and the clicks,
//! lifted out of the loop so the hover laws, the dismissal, and the
//! click routing are testable without a terminal. The loop calls
//! [`keys::handle_key`] / [`handle_mouse`] and performs what comes
//! back. THE HINTS ANSWER THE MOUSE here: a motion over a recorded
//! hint leg sets the hover (pure sight — the bold), and a LEFT press
//! on a target fires the leg's keybind through the REAL dispatch —
//! a synthesized key event fed to [`keys::handle_key`], so every law
//! rides free: the modal remap, the config gate, the confirm
//! glasses, the quiet laws.

use crossterm::event::KeyEvent;
use crossterm::event::KeyModifiers;
use crossterm::event::MouseEvent;
use crossterm::event::MouseEventKind;

use super::driver::DashboardDriver;
use super::driver::Half;
use super::driver::MonitorDriver;
use super::driver::Tab;
use super::keys;
use super::keys::Flow;
use super::modal::Kind;
use super::monitor::Monitor;
use super::note::Note;
use super::session::Session;

/// The dashboard's visible catalog — the walk, the hit-test, the
/// context menu's shared index space (the seat's filter view and the
/// search's query, the keys' own helper's twin).
fn visible_catalog<'a>(
    monitor: &'a Monitor,
    driver: &DashboardDriver,
) -> Vec<super::dashboard::Entry<'a>> {
    driver.entries(&monitor.summaries)
}

pub(super) fn handle_mouse(
    mouse: MouseEvent,
    state: &mut Session,
    monitor: &mut Monitor,
    monitor_driver: &mut MonitorDriver,
    dashboard_driver: &mut DashboardDriver,
) -> Flow {
    // THE GOODBYE PAGE'S LOCKDOWN: every mouse event dead while the
    // page stands — no wheel, no hover, no click routes anywhere.
    if state.shutdown.is_some() {
        return Flow::Continue;
    }
    if state.float_mouse(mouse, dashboard_driver, monitor) {
        return Flow::Continue;
    }
    if matches!(
        mouse.kind,
        MouseEventKind::Down(_) | MouseEventKind::Up(_) | MouseEventKind::Drag(_)
    ) && let Some(kind) = state.modal.as_mut()
        && kind.scrollbar_mouse(mouse, &monitor.summaries)
    {
        return Flow::Continue;
    }
    if let Some(page) = &mut monitor.search {
        let active = state.active == Tab::Monitor && state.modal.is_none();
        let pos = ratatui::layout::Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::Moved | MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                page.point(active.then_some(pos))
            }
            MouseEventKind::Down(crossterm::event::MouseButton::Left)
                if active && page.expand(pos) =>
            {
                return Flow::Continue;
            }
            _ => {}
        }
    }
    if let Some(lines) = wheel_delta(mouse.kind) {
        match state.modal.as_mut() {
            // The scrollable bodies (keybind catalog, progress
            // dialog, operation summary): the wheel rides their scroll
            // seat (unadvertised surplus — the corner speaks the arrows
            // alone).
            Some(kind) if kind.is_scrollable_body() => {
                if lines > 0 {
                    kind.scroll_up(lines as usize);
                } else {
                    kind.scroll_down(lines.unsigned_abs());
                }
            }
            // THE CHOOSERS: a modal owns the mouse as it owns the keys
            // — a notch steps the open chooser's STORED WINDOW (the
            // content scrolls under a steady cursor — item 109: the
            // wheel moves the content, the keys own it), three rows,
            // clamped at both ends, wherever the pointer sits. The
            // confirm glass is IMMUNE: no window, its notch swallowed
            // and inert — the cursor moves by keyboard and click
            // alone. THE HOVER FOLLOWS THE WHEEL: the rows moved
            // under the pointer, so the arm re-hit-tests at the
            // wheel's own cell — the cyan carets track whichever row
            // now rests there (the Moved arm's law, riding the
            // scroll; off the rows the hover clears, as motion
            // clears it).
            Some(kind) => {
                kind.scroll_window(-lines, &monitor.summaries);
                let row = kind.chooser_row(mouse.column, mouse.row, &monitor.summaries);
                kind.set_hover(row);
            }
            // The monitor's pane: the wheel is its scrollback seat.
            _ if state.active == Tab::Monitor => monitor.scroll_chosen(lines),
            // THE LOG PAGE: the seat scrolls from the bottom and
            // keeps the raw sign — wheel-up climbs toward the older
            // lines, wheel-down returns (the pane's own law; the page
            // has no cursor for the wheel to leave alone).
            _ if state.active == Tab::Logs => state.logs.wheel(lines),
            // The dashboard's halves: the surface UNDER THE CURSOR —
            // focus plays no part in the routing (the wheel is a
            // pointing gesture). The wheel's sign flips here: the
            // surfaces are top-anchored views, so wheel-up (positive,
            // toward older/first rows) STEPS THE OFFSET DOWN — the
            // pane's own seat scrolls from the bottom and keeps the
            // raw sign. The sidebar's rect routes first (it lives
            // inside the tree half's former area); its rect is zero
            // below the width gate, routing nowhere.
            _ => {
                let over_sidebar =
                    rect_covers(&dashboard_driver.sidebar_area, mouse.column, mouse.row);
                let over_tree = rect_covers(&dashboard_driver.tree_area, mouse.column, mouse.row);
                let over_table = rect_covers(&dashboard_driver.table_area, mouse.column, mouse.row);
                if over_sidebar {
                    dashboard_driver.sidebar_scroll =
                        keys::step_scroll(dashboard_driver.sidebar_scroll, -lines);
                    // THE HOVER FOLLOWS THE WHEEL: the column's rows
                    // moved under the pointer — the same hit-test the
                    // motion rides, re-run at the wheel's own cell
                    // (the rule and the float rows clear it, as
                    // motion does).
                    dashboard_driver.sidebar_hover = super::dashboard::sidebar_hit(
                        dashboard_driver.sidebar_area,
                        dashboard_driver.sidebar_scroll,
                        dashboard_driver.categories.len() + 1,
                        mouse.row,
                    );
                } else if over_tree {
                    dashboard_driver.tree_scroll =
                        keys::step_scroll(dashboard_driver.tree_scroll, -lines);
                } else if over_table {
                    // THE WHEEL MOVES THE CONTENT — SEATED OR NOT, one
                    // law (item 109): the offset steps, the cursor,
                    // the focus and the hover untouched. The view
                    // follows the KEYS, never the wheel: a drifted-out
                    // cursor returns on the first key that moves or
                    // answers it (the settle law at key time; the
                    // render clamps only). THE HOVER FOLLOWS THE
                    // WHEEL: the rows moved under the pointer — the
                    // table's hit-test re-run at the wheel's own cell
                    // (the header and the rules clear it, as motion
                    // does).
                    dashboard_driver.table_scroll =
                        keys::step_scroll(dashboard_driver.table_scroll, -lines);
                    let visible = visible_catalog(monitor, dashboard_driver);
                    dashboard_driver.hover = super::dashboard::table_hit(
                        dashboard_driver.table_area,
                        dashboard_driver.table_scroll,
                        visible.len(),
                        mouse.column,
                        mouse.row,
                        dashboard_driver.table_bare,
                    );
                }
            }
        }
        return Flow::Continue;
    }
    // THE CHOOSERS' HOVER: mouse MOTION over an up chooser hit-tests
    // the row under the cursor through [`Kind::chooser_row`] — the
    // row clicks' own index law (the content-fit glass; the dropdown
    // only scrolls when the rows exceed the screen) — and seats
    // NOTHING, dispatches NOTHING: the hover is pure sight, the arm
    // always falls through to the redraw. Off the rows (the chrome,
    // the below-the-rows glass, another page entirely) the hover
    // clears; with no modal up the motion stays inert.
    if let MouseEventKind::Moved = mouse.kind {
        let mut on_rows = false;
        if let Some(kind) = state.modal.as_mut() {
            let row = kind.chooser_row(mouse.column, mouse.row, &monitor.summaries);
            kind.set_hover(row);
            on_rows = row.is_some();
        } else if state.active == Tab::Dashboard {
            // THE TABLE'S HOVER: the same hit-test the row clicks
            // ride maps the screen row (off the rows clears); the
            // render clamps the seat to the fresh VISIBLE catalog.
            // Pure sight — the cyan marks, nothing else. The geometry
            // law rides the driver (the full half's rules bracket
            // the glass; the bare tabular body's header alone does).
            let visible = visible_catalog(monitor, dashboard_driver);
            dashboard_driver.hover = super::dashboard::table_hit(
                dashboard_driver.table_area,
                dashboard_driver.table_scroll,
                visible.len(),
                mouse.column,
                mouse.row,
                dashboard_driver.table_bare,
            );
            // THE SIDEBAR'S HOVER: the same hit-test the clicks ride,
            // gated by the column's rect (the hit-test maps rows
            // alone) — the cyan carets while the pointer rests on a
            // row, blank cells the moment it leaves. Pure sight: it
            // seats nothing, drags no scroll (the seat alone drags).
            dashboard_driver.sidebar_hover =
                if rect_covers(&dashboard_driver.sidebar_area, mouse.column, mouse.row) {
                    super::dashboard::sidebar_hit(
                        dashboard_driver.sidebar_area,
                        dashboard_driver.sidebar_scroll,
                        dashboard_driver.categories.len() + 1,
                        mouse.row,
                    )
                } else {
                    None
                };
            // THE TITLES' HOVER: the rule row the pointer rests on —
            // the render arms the half's cyan (hover wins over focus,
            // cyan bold where they coincide). Pure sight, as ever: it
            // seats nothing, dispatches nothing; the motion's own arm
            // clears it the moment the pointer leaves the chrome.
            dashboard_driver.title_hover = super::dashboard::title_hit(
                dashboard_driver.tree_area,
                dashboard_driver.table_area,
                dashboard_driver.sidebar_area,
                mouse.column,
                mouse.row,
            );
        } else if state.active == Tab::Logs {
            // THE LOG FILTER'S HOVER: the same hit-test the clicks
            // ride maps the pointer's cell to a box (the boxes' rects
            // recorded at the render, the strip_hits law; off the
            // boxes clears). Pure sight — the box's label bolds in
            // the working cyan; it seats nothing, dispatches
            // nothing.
            state.filter_hover = state
                .filter_hits
                .iter()
                .find(|(rect, _)| rect_covers(rect, mouse.column, mouse.row))
                .map(|(_, index)| *index);
        } else if state.active == Tab::Setting {
            // THE SETTING PAGE'S SIGHT: the standing pane's options
            // first (a cell is option or row, never both), then the
            // rows — the same hit-tests the clicks ride (the rects
            // recorded at the render, the strip_hits law; off them
            // clears). Pure sight — the hit speaks the cyan pair in
            // the render; it seats nothing, dispatches nothing.
            state.setting_option_hover = state
                .setting_option_hits
                .iter()
                .find(|(rect, _)| rect_covers(rect, mouse.column, mouse.row))
                .map(|(_, index)| *index);
            state.setting_row_hover = if state.setting_option_hover.is_some() {
                None
            } else {
                state
                    .setting_row_hits
                    .iter()
                    .find(|(rect, _)| rect_covers(rect, mouse.column, mouse.row))
                    .map(|(_, index)| *index)
            };
        }
        // THE HINTS' HOVER: after the row checks — a cell is row or
        // hint, never both (a row's match clears the hover whole).
        // Pure sight, as ever: the hover addresses the leg the
        // render bolds; it seats nothing and dispatches nothing.
        state.hint_hover = if on_rows {
            None
        } else {
            state
                .hint_hits
                .iter()
                .find(|(rect, _)| rect_covers(rect, mouse.column, mouse.row))
                .map(|(_, hit)| (hit.surface, hit.leg))
        };
        return Flow::Continue;
    }
    // THE OUTSIDE CLICK DISMISSES — THE GLOBAL RULE: any modal up
    // (chooser, diary, progress dialog), a press off its glass is
    // the dismiss gesture — Esc's mouse twin, the click consumed
    // (it seats nothing, opens nothing; the diary and the dialog
    // close aborting nothing, exactly Esc's semantics). The glass
    // rides in the modal (the geometry settles at the render, the
    // one site that always runs); before the first frame paints it,
    // the click stays inert.
    if let Some(glass) = state.modal.as_ref().and_then(Kind::modal_glass)
        && let MouseEventKind::Down(button) = mouse.kind
        && matches!(
            button,
            crossterm::event::MouseButton::Left | crossterm::event::MouseButton::Right
        )
        && !rect_covers(glass, mouse.column, mouse.row)
    {
        // THE TWIN'S LAW, SHARED WITH THE SEARCH: the dismiss
        // gesture is Esc's mouse twin — and the dropdown's esc IS the
        // search ladder now. The fresh cancel exits AND clears, the
        // re-entered mode's esc exits only, the standing search's
        // clears — only the bare glass (no mode, no query) dismisses
        // whole ([`Esc::Unhandled`] is the old esc's answer).
        if state.modal.as_ref().is_some_and(Kind::is_processes) {
            let outcome = match state.modal.as_mut() {
                Some(Kind::Processes { search, .. }) => search.esc(),
                _ => unreachable!("just matched the processes kind"),
            };
            match outcome {
                crate::tui::search::Esc::Unhandled => state.modal = None,
                // The exit-only esc: the committed value stands.
                crate::tui::search::Esc::Exit => {}
                // A clear — the value changed, the cursor reseats
                // onto the grown set.
                crate::tui::search::Esc::Cancelled | crate::tui::search::Esc::Cleared => {
                    if let Some(Kind::Processes { cursor, search, .. }) = state.modal.as_mut()
                        && let Some(summary) = monitor
                            .summaries
                            .iter()
                            .find(|summary| search.matches(summary.name.as_str()))
                    {
                        *cursor = summary.name.clone();
                    }
                }
            }
            return Flow::Continue;
        }
        state.modal = None;
        return Flow::Continue;
    }
    // THE CHOOSERS' ROW CLICKS: a LEFT press on a chooser's row is
    // that row's choice — the cursor seats at the clicked row and
    // Enter's dispatch fires (the dropdown's pane, the picker's pin,
    // the menu's verb — the quiet laws included). The category
    // dialog is the one SEATING-ONLY chooser: its verbs are its own
    // keys (`p`/`P`), Enter plays no part there, so a click seats
    // the cursor and the glass stays (the operator reads the seat,
    // then fires the verb). The glass chrome
    // (title, borders) and the below-the-rows glass are not rows:
    // inert. The right button stays unmapped ON the glass (its
    // context work was the dismissal off it).
    if let MouseEventKind::Down(crossterm::event::MouseButton::Left) = mouse.kind
        && let Some(index) = state
            .modal
            .as_ref()
            .and_then(|kind| kind.chooser_row(mouse.column, mouse.row, &monitor.summaries))
    {
        let categories_only = state.modal.as_ref().is_some_and(Kind::is_categories);
        if let Some(kind) = state.modal.as_mut() {
            kind.seat_row(index, &monitor.summaries);
        }
        if categories_only {
            return Flow::Continue;
        }
        let kind = state.modal.take().expect("just matched");
        return keys::dispatch_modal(kind, state, monitor, monitor_driver, dashboard_driver);
    }
    // THE HINTS' CLICKS: a LEFT press on a recorded hint target
    // fires the leg's keybind through the REAL dispatch — a
    // synthesized key event fed to [`keys::handle_key`], every law
    // riding free (the modal remap, the config gate, the confirm
    // glasses, the quiet laws). The right press stays inert on
    // hints; a budget-dropped leg recorded nothing — an invisible
    // hint is no target. The arm sits here: after the dismissal and
    // the chooser rows (hints live on chrome the rows never
    // occupy), before the tab strip.
    if let MouseEventKind::Down(crossterm::event::MouseButton::Left) = mouse.kind
        && let Some((_, hit)) = state
            .hint_hits
            .iter()
            .find(|(rect, _)| rect_covers(rect, mouse.column, mouse.row))
    {
        return keys::handle_key(
            KeyEvent::new(hit.key, KeyModifiers::NONE),
            state,
            monitor,
            monitor_driver,
            dashboard_driver,
        );
    }
    // THE LOG FILTER'S CLICKS: a LEFT press on a checkbox's rect
    // walks the filter's cursor to it and flips it — the click IS
    // the space on the box it chose (the eye's seat follows, the
    // next space answers the same box). The direct verb, the tab
    // strip's own law; the right press stays unmapped; a modal owns
    // the clicks as it owns the keys; other pages' registries are
    // empty (the rects refill only on the log page's render).
    if let MouseEventKind::Down(crossterm::event::MouseButton::Left) = mouse.kind
        && state.modal.is_none()
        && state.active == Tab::Logs
    {
        for (rect, index) in &state.filter_hits {
            if rect_covers(rect, mouse.column, mouse.row) {
                state.logs.click_box(*index);
                return Flow::Continue;
            }
        }
    }
    // THE SETTING PAGE'S CLICKS: a LEFT press on the standing pane's
    // option picks it (the click IS the space on the option it chose
    // — the mode's pick the live move, the leaf stamped behind); a
    // LEFT press on a row's rect walks the page's cursor to it and
    // plays the row's interact — the click IS the space on the row
    // it chose (the eye's seat follows; a radio field's interact
    // opens its pane, the draft fields answer their own laws). The
    // options' registry reads first — a cell is option or row, never
    // both. The right press stays unmapped; a modal owns the clicks
    // as it owns the keys; other pages' registries are empty (the
    // rects refill only on the setting page's render).
    if let MouseEventKind::Down(crossterm::event::MouseButton::Left) = mouse.kind
        && state.modal.is_none()
        && state.active == Tab::Setting
    {
        for (rect, index) in &state.setting_option_hits {
            if rect_covers(rect, mouse.column, mouse.row) {
                let index = *index;
                if let Some(moved) = state.setting.click_option(index) {
                    let leaf = moved.leaf();
                    match moved {
                        crate::tui::setting::ModeMove::Pin(mode) => state.pin_mode(mode),
                        crate::tui::setting::ModeMove::System => state.follow_system(),
                    }
                    state.setting.stamp_default(leaf);
                }
                return Flow::Continue;
            }
        }
        for (rect, index) in &state.setting_row_hits {
            if rect_covers(rect, mouse.column, mouse.row) {
                let index = *index;
                let prose = state.setting.click_row(index, state.theme_mode);
                if let Some(prose) = prose {
                    state.note = Some(Note::new(prose, tokio::time::Instant::now()));
                    state.rearm_note();
                }
                return Flow::Continue;
            }
        }
    }
    // THE TAB STRIP'S CLICKS: a press inside a label's rect selects
    // that tab. A modal owns the clicks as it owns the keys; the
    // switch itself is [`keys::switch_tab`]'s (gated, fresh-deriving).
    if let MouseEventKind::Down(crossterm::event::MouseButton::Left) = mouse.kind
        && state.modal.is_none()
    {
        if state
            .seal_hit
            .is_some_and(|rect| rect_covers(&rect, mouse.column, mouse.row))
        {
            if cfg!(target_os = "macos") && !state.config_gate {
                state.seal_pending = true;
                return Flow::Control(monitor.set_seal(!state.sealed));
            }
            return Flow::Continue;
        }
        for (rect, tab) in &state.strip_hits {
            if rect_covers(rect, mouse.column, mouse.row) {
                keys::switch_tab(state, monitor, *tab);
                return Flow::Continue;
            }
        }
        // THE MODE ICON'S CLICK: the corner affordance's rect — the
        // flip replayed as the `0` key through the REAL dispatch, so
        // the gate's and the modal's laws ride free (the labels'
        // guard above keeps parity; here the synthesized key meets
        // them anyway).
        if let Some(rect) = state.mode_hit
            && rect_covers(&rect, mouse.column, mouse.row)
        {
            return keys::handle_key(
                KeyEvent::new(crossterm::event::KeyCode::Char('0'), KeyModifiers::NONE),
                state,
                monitor,
                monitor_driver,
                dashboard_driver,
            );
        }
    }
    // THE TITLES' CLICKS: a LEFT press on a recorded half's RULE row
    // (row 0 of its area — full halves and the collapsed face's
    // one-row strips alike) focuses that half. THE RAISE GESTURE: on
    // the collapsed face the strip click hands the room to the half
    // under the pointer — the raise the Tab cycle walks, aimed by the
    // mouse. Titles are chrome inert everywhere else (no seat, no
    // verb); the arm sits BEFORE the row arms (a rule row belongs to
    // no glass), after the tab strip, and a modal owns the clicks as
    // it owns the keys.
    if let MouseEventKind::Down(crossterm::event::MouseButton::Left) = mouse.kind
        && state.modal.is_none()
        && state.active == Tab::Dashboard
        && let Some(half) = super::dashboard::title_hit(
            dashboard_driver.tree_area,
            dashboard_driver.table_area,
            dashboard_driver.sidebar_area,
            mouse.column,
            mouse.row,
        )
    {
        dashboard_driver.focus = half;
        return Flow::Continue;
    }
    // THE SIDEBAR'S SEAT: a left press inside the column's body seats
    // the row — THE SEAT IS THE FILTER, the filter follows at once —
    // and carries the focus like the table's own click. The rule row
    // is chrome; the below-last-row glass clamps to the end (the
    // table's own law). The right button stays unmapped here (the
    // column has no context menu); below the width gate the rect is
    // zero and routes nothing.
    if let MouseEventKind::Down(crossterm::event::MouseButton::Left) = mouse.kind
        && state.modal.is_none()
        && state.active == Tab::Dashboard
        && rect_covers(&dashboard_driver.sidebar_area, mouse.column, mouse.row)
        && let Some(seat) = super::dashboard::sidebar_hit(
            dashboard_driver.sidebar_area,
            dashboard_driver.sidebar_scroll,
            dashboard_driver.categories.len() + 1,
            mouse.row,
        )
    {
        dashboard_driver.seat = seat;
        dashboard_driver.focus = Half::Categories;
        return Flow::Continue;
    }
    // THE TABLE'S ROW CLICKS: a press inside the catalog's glass
    // seats the cursor — the left button moves it (the keyboard's
    // Up/Down and Enter take over from there), the right button moves
    // it AND opens the verb menu (the context-menu gesture). The seat
    // carries the half's focus too: the keys answer the row the
    // click chose (the arrows walk from it). The tree half is
    // click-inert (the wheel is its whole mouse), the rules are
    // chrome, a modal owns the clicks as it owns the keys, and only
    // the dashboard's own geometry answers — the driver's areas are
    // stale on the monitor screen. THE INDEX SPACE IS THE VISIBLE
    // catalog: hidden rows are unaddressable.
    let context_click = match mouse.kind {
        MouseEventKind::Down(crossterm::event::MouseButton::Left) => Some(false),
        MouseEventKind::Down(crossterm::event::MouseButton::Right) => Some(true),
        _ => None,
    };
    if let Some(context) = context_click
        && state.modal.is_none()
        && state.active == Tab::Dashboard
        && rect_covers(&dashboard_driver.table_area, mouse.column, mouse.row)
    {
        let visible = visible_catalog(monitor, dashboard_driver);
        if let Some(selected) = super::dashboard::table_hit(
            dashboard_driver.table_area,
            dashboard_driver.table_scroll,
            visible.len(),
            mouse.column,
            mouse.row,
            dashboard_driver.table_bare,
        ) {
            dashboard_driver.table_selected = Some(selected);
            dashboard_driver.focus = Half::Table;
            if !context && let super::dashboard::Entry::Marker { name, .. } = visible[selected] {
                dashboard_driver.toggle_workspace(name, &monitor.summaries);
            }
            if context && let super::dashboard::Entry::Process(summary) = visible[selected] {
                state.modal = Some(Kind::menu(
                    summary,
                    super::modal::Anchor {
                        row: mouse.row,
                        band: dashboard_driver.table_area,
                    },
                ));
            }
        }
    }
    Flow::Continue
}

/// Whether the cell at (column, row) sits inside the rect — the
/// half-area, strip-hit, and hint-target routing's one test
/// (right/bottom edges exclusive, the ratatui geometry).
pub(super) fn rect_covers(rect: &ratatui::layout::Rect, column: u16, row: u16) -> bool {
    column >= rect.x
        && column < rect.x.saturating_add(rect.width)
        && row >= rect.y
        && row < rect.y.saturating_add(rect.height)
}

/// Rows one wheel notch travels — the terminal convention of a few
/// lines per tick, not one row per agonizing scroll.
const WHEEL_STEP: isize = 3;

/// The wheel's meaning: up toward older output, down toward newer, and
/// every other mouse gesture (clicks, drags, motion) unmapped. Pure, so
/// the mapping is unit-tested without a terminal — and shared, so the
/// monitor pane and the attach viewer wheel identically.
pub(crate) fn wheel_delta(kind: MouseEventKind) -> Option<isize> {
    match kind {
        MouseEventKind::ScrollUp => Some(WHEEL_STEP),
        MouseEventKind::ScrollDown => Some(-WHEEL_STEP),
        _ => None,
    }
}
