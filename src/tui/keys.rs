//! The keybinding table: the key dispatch, lifted out of the loop so
//! the verb arms, the modal remaps and their swallow laws are
//! testable without a terminal. The loop calls [`handle_key`] /
//! [`super::mouse::handle_mouse`] and performs what comes back — the
//! screen sequencing stays with the loop ([`Flow::Freeze`]'s
//! handover, for one).

use std::future::Future;
use std::pin::Pin;

use crossterm::event::KeyEvent;
use crossterm::event::KeyModifiers;
use crossterm::terminal::size;

use crate::entity::State;
use crate::error::client::ClientError;
use crate::util::logging::RingTee;

use super::CHROME_ROWS;
use super::driver::DashboardDriver;
use super::driver::Half;
use super::driver::MonitorDriver;
use super::driver::Tab;
use super::modal::ConfirmAction;
use super::modal::Kind;
use super::modal::MenuVerb;
use super::modal::Payload;
use super::monitor::Monitor;
use super::monitor::Settled;
use super::note::Note;
use super::session::Session;
use super::throb_deadline;

/// What one keypress asks of the window: the ordinary redraw (the
/// loop's tail paints every iteration anyway), the quit, the freeze
/// (the page is already framed; the loop performs the screen
/// handover), or a control verb to poll in its own select arm.
pub(super) enum Flow {
    /// Keep the window open; the ordinary redraw follows.
    Continue,
    /// Close the window — `q`, or the ctrl-c reflex.
    Quit,
    /// Send the panes away and pin this hardcopy page to the main
    /// screen (`z` with a pane to frame).
    Freeze(String),
    /// A control verb went out; its future joins the select as its
    /// own arm (the loop installs it).
    Control(Pin<Box<dyn Future<Output = Result<Settled, ClientError>> + Send>>),
    /// A control verb went out QUIETLY: the future joins the same
    /// select arm — the walk runs, the pump detaches at `validated`
    /// and speaks the stages into the ring — but no dialog rises. The
    /// dashboard's tree IS the progress view (its in-flight rows
    /// throbbing the truth); a second glass on top would say nothing
    /// the row doesn't. Refusals keep the footer's voice either way.
    Quiet(Pin<Box<dyn Future<Output = Result<Settled, ClientError>> + Send>>),
}

/// The keypress's dispatch: the acknowledge first (every key
/// clears the last refusal), the ctrl-c reflex, then the modal remaps,
/// the GLOBAL keys (quit, the tab digits, the world verbs, the
/// diary), then the screen-scoped sets — the monitor's verbs (the
/// dropdown, the picker, pin, restart, freeze) and the dashboard's
/// navigation (the half focus, the focused half's scroll). The screen
/// sequencing (the freeze handover's
/// raw-mode dance) stays with the loop — [`Flow::Freeze`] carries the
/// framed page.
pub(super) fn handle_key(
    key: KeyEvent,
    state: &mut Session,
    monitor: &mut Monitor,
    monitor_driver: &mut MonitorDriver,
    dashboard_driver: &mut DashboardDriver,
    tee: &RingTee,
) -> Flow {
    // Ctrl-c stays the reflex exit everywhere —
    // raw mode swallows the terminal's own
    // SIGINT, and a modal — or the config
    // gate — up is no reason to trap a
    // panicking operator.
    if matches!(
        key.code,
        crossterm::event::KeyCode::Char('c')
            if key.modifiers.contains(KeyModifiers::CONTROL)
    ) {
        return Flow::Quit;
    }

    // THE CONFIG GATE: a pending change's footer note owns the
    // keyboard. `a` applies, `d` discards — each DISPATCHES ON ITS
    // OWN PRESS (the deliberate press IS the confirm: the note names
    // the keys, the 409 refusal still speaks through the note, apply
    // is reversible — a newer edit re-pends — and discard never
    // touches the file). Every other key is swallowed — no verb, no
    // modal, no note-clear (the note cannot be dismissed any other
    // way; the world waits for the acknowledge). The gate lifts in
    // the settle arms, when an acknowledge lands or a refusal proves
    // the pending gone.
    if state.config_gate {
        match key.code {
            crossterm::event::KeyCode::Char('a') => {
                return config_flow(true, monitor.apply_config(), Settled::ConfigApplied);
            }
            crossterm::event::KeyCode::Char('d') => {
                return config_flow(true, monitor.discard_config(), Settled::ConfigDiscarded);
            }
            _ => return Flow::Continue,
        }
    }

    // A fresh keypress acknowledges the last refusal (the footer note is a flag, not
    // a timer) — and the carousel's wake goes
    // with it: the ADVANCE GATE disarms, the
    // loop falls back to the ordinary idle
    // tick.
    state.note = None;
    state.advance_at = None;
    match state.modal.as_mut() {
        // A modal up: it owns every keypress
        // but the ctrl-c above. Esc closes;
        // arrows walk the snapshot or scroll
        // the diary's seat); Enter acts
        // on a chooser — a switch is LOCAL
        // (the parser is warm), a pin hands
        // the request to the control future
        // and closes the modal at once (the
        // strip speaks the outcome as the
        // lifecycle events land).
        Some(kind) => match key.code {
            crossterm::event::KeyCode::Esc => {
                state.modal = None;
                Flow::Continue
            }
            // The toggles: each modal closes on
            // its own key's second press — Tab
            // for the dropdown, `space` for the
            // picker, `L` for the
            // log modal. The OTHER
            // toggle keys are swallowed while a
            // modal is up (a modal owns the
            // keyboard) — and so is every verb
            // key: `p` inside a modal is
            // swallowed, never a pin.
            crossterm::event::KeyCode::Tab if kind.is_processes() => {
                state.modal = None;
                Flow::Continue
            }
            crossterm::event::KeyCode::Char(' ') if kind.is_presets() => {
                state.modal = None;
                Flow::Continue
            }
            // THE CATEGORY DIALOG'S VERBS: `p` closes the glass and
            // rides the LOUD walk (the pin aimed by category — the
            // dialog only ever stands on the monitor, so there is no
            // quiet arm; the streamed dialog rises on the validated
            // frame, the RESOLVED set named). `P` closes and settles
            // WHOLE (the release's own law — no dialog ever, the ring
            // lines speaking the released names). The cursor names
            // the aim; the read happens before the take, so a cursor
            // past the rows (which cannot open) closes inertly.
            crossterm::event::KeyCode::Char('p') if kind.is_categories() => {
                let Some(category) = kind.selected_category().cloned() else {
                    state.modal = None;
                    return Flow::Continue;
                };
                state.modal = None;
                Flow::Control(monitor.pin_category(category))
            }
            crossterm::event::KeyCode::Char('P') if kind.is_categories() => {
                let Some(category) = kind.selected_category().cloned() else {
                    state.modal = None;
                    return Flow::Continue;
                };
                state.modal = None;
                let unpinning = monitor.unpin_category(category);
                Flow::Control(Box::pin(
                    async move { unpinning.await.map(Settled::Unpinned) },
                ))
            }
            crossterm::event::KeyCode::Char('L') if kind.is_logs() => {
                state.modal = None;
                Flow::Continue
            }
            // The diary's scroll seat: the
            // arrows walk it a row at a time, a
            // page rides a glassful, `G`/End
            // release the seat back to the live
            // tail — and Enter stays cursorless
            // (the diary is not a chooser).
            crossterm::event::KeyCode::Up if kind.is_logs() => {
                kind.scroll_up(1);
                Flow::Continue
            }
            crossterm::event::KeyCode::Down if kind.is_logs() => {
                kind.scroll_down(1);
                Flow::Continue
            }
            crossterm::event::KeyCode::PageUp if kind.is_logs() => {
                kind.page_up();
                Flow::Continue
            }
            crossterm::event::KeyCode::PageDown if kind.is_logs() => {
                kind.page_down();
                Flow::Continue
            }
            crossterm::event::KeyCode::End | crossterm::event::KeyCode::Char('G')
                if kind.is_logs() =>
            {
                kind.diary_live();
                Flow::Continue
            }
            crossterm::event::KeyCode::Up => {
                kind.up(&monitor.summaries);
                Flow::Continue
            }
            crossterm::event::KeyCode::Down => {
                kind.down(&monitor.summaries);
                Flow::Continue
            }
            // The verb menu's vim walk: j/k ride the same cursor the
            // arrows do — but only THERE. The digit keys stay global
            // chrome (the tab digits) under every other modal; the
            // menu alone reuses both vocabularies for its own rows.
            crossterm::event::KeyCode::Char('j') if kind.is_menu() => {
                kind.down(&monitor.summaries);
                Flow::Continue
            }
            crossterm::event::KeyCode::Char('k') if kind.is_menu() => {
                kind.up(&monitor.summaries);
                Flow::Continue
            }
            crossterm::event::KeyCode::Char(digit @ '1'..='9') if kind.is_menu() => {
                kind.jump(digit.to_digit(10).expect("the pattern guarantees a digit") as usize);
                Flow::Continue
            }
            // Enter acts only where a cursor
            // acts: the log modal, the
            // progress dialog, and the
            // operation summary have none, so
            // Enter no-ops there (the
            // diary is not a chooser; neither
            // dialog is either) — and the
            // category dialog's Enter is
            // inert too (its corner names the
            // whole map: `p`, `P`, `esc` —
            // Enter would close the glass
            // behind a no-op).
            crossterm::event::KeyCode::Enter
                if !kind.is_logs()
                    && !kind.is_progress()
                    && !kind.is_operations()
                    && !kind.is_categories() =>
            {
                // THE DISPATCH: the modal is taken — the helper owns
                // it (every choice closes the glass behind it; the
                // mouse's row-click shares the exact path).
                let kind = state.modal.take().expect("the match guarantees the modal");
                dispatch_modal(kind, state, monitor, monitor_driver, dashboard_driver)
            }
            _ => Flow::Continue,
        },
        None => match key.code {
            crossterm::event::KeyCode::Char('q') => Flow::Quit,
            // THE TAB DIGITS: direct selection — `1` home,
            // `2` the aimed monitor's screen. Global chrome (the strip
            // is both screens'), gated like any key (the config gate
            // above swallows it; a modal above that — drivers swap on
            // no-modal passes only).
            crossterm::event::KeyCode::Char('1') => switch_tab(
                state,
                monitor,
                monitor_driver,
                dashboard_driver,
                Tab::Dashboard,
            ),
            crossterm::event::KeyCode::Char('2') => switch_tab(
                state,
                monitor,
                monitor_driver,
                dashboard_driver,
                Tab::Monitor,
            ),
            // The batch rite (the capital of
            // `r`): revive EVERY crashed corpse in one
            // daemon pass, each rite its own walk. GLOBAL
            // — no chosen dependence, so no `if let` gate:
            // even an empty catalog holds the client. Zero
            // corpses refuses 409; the footer note speaks
            // the refusal (the carousel feeds on it). The
            // streamed face: the future detaches at
            // `validated`, the pump follows the walks. THE
            // FLOW IS SCREEN-SCOPED AT DISPATCH: the
            // dashboard walks it QUIETLY — its tree half IS
            // the progress view (the menu dispatch's law; a
            // second glass on top would say nothing the
            // throbbing rows don't) — while the monitor
            // keeps the loud dialog, the one place the
            // whole batch walk is spelled out there. THE
            // CONFIRM FIRST: the sweep is a bare key's
            // widest reach, so the glass asks before the
            // wire (the dispatch maps the action to the
            // same screen-scoped flow this key used to
            // build).
            crossterm::event::KeyCode::Char('R') => {
                state.modal = Some(Kind::confirm(
                    "revive every crashed process?",
                    ConfirmAction::Revive,
                ));
                Flow::Continue
            }
            // The config acknowledge (`a`):
            // apply the PENDING change — the
            // pointer swaps, the catalog views
            // sync, and NOTHING runs (every
            // pid, screen, pin, follower
            // untouched). The take-effect path
            // is this same keyboard's `r`: a
            // manual restart re-derives from
            // the synced views. GLOBAL —
            // nothing-pending refuses 409 and
            // the footer note speaks it. NO
            // CONFIRM: the dispatch is the
            // keypress itself (the gate arm
            // above shares the shape, its gate
            // truth up by construction — down
            // here the gate block already
            // returned, so the wire shape is
            // the plain one).
            crossterm::event::KeyCode::Char('a') => config_flow(
                state.config_gate,
                monitor.apply_config(),
                Settled::ConfigApplied,
            ),
            // The config refusal (`d`):
            // discard the pending change —
            // the FILE ON DISK STAYS AS
            // WRITTEN and the daemon keeps
            // respecting the old config.
            // GLOBAL. NO CONFIRM: the
            // dispatch is the keypress.
            crossterm::event::KeyCode::Char('d') => config_flow(
                state.config_gate,
                monitor.discard_config(),
                Settled::ConfigDiscarded,
            ),
            // THE MANUAL STROKE (`c`): the rescan — the watcher's
            // stroke on demand, the accidental-discard rescue. GLOBAL.
            // The gate arm above swallows it under the pending note
            // (the gate law absolute — the note names `a`/`d` and
            // never this key); here the wire goes out on the press.
            // The reply settles: the `none` face speaks the CLI's own
            // line and lifts a standing gate; the pending/error faces
            // stay quiet — the handler's announce() fired the SSE and
            // the arrival arm speaks and gates.
            crossterm::event::KeyCode::Char('c') => config_flow(
                state.config_gate,
                monitor.rescan_config(),
                Settled::ConfigRescanned,
            ),
            // The logging dialog (the
            // letter's `L` — retired once for
            // `d`, restored when `d` became
            // the config discard's): the
            // ring's tail as a NEAR-FULL
            // centered overlay, LIVE — the
            // ring has recorded from TUI
            // start and the modal repaints
            // from it every frame; only the
            // old pane's render site moved
            // into it. `L` TOGGLES: the
            // second press closes. GLOBAL
            // chrome — the diary floats over
            // either screen.
            crossterm::event::KeyCode::Char('L') => {
                state.modal = Some(Kind::logs(tee.clone()));
                Flow::Continue
            }
            // THE SHUTDOWN (`s`): the daemon's goodbye gains its key.
            // GLOBAL — the daemon is the world's own, either screen
            // speaks it. The CONFIRM glass first: the question as
            // title, the rows confirm/cancel, the cursor BORN ON
            // CANCEL — the safe default one Enter closes, the firing
            // a walk plus an Enter (the dispatch maps the action to
            // [`Monitor::shutdown_daemon()`]; the config gate above
            // swallows `s` like every key that isn't the
            // acknowledge).
            crossterm::event::KeyCode::Char('s') => {
                state.modal = Some(Kind::confirm(
                    "shut down the daemon?",
                    ConfirmAction::Shutdown,
                ));
                Flow::Continue
            }
            // THE OPERATION SUMMARY (`o`): the registry's whole story
            // in one glass — every in-flight operation from the
            // session's mirror, one section each, the verb and its
            // targets heading the section's own throbber, the rule
            // fill separating the blocks. GLOBAL — the registry is the
            // daemon's own, whichever client issued the walks. The
            // EMPTY registry refuses: the footer note speaks it (the
            // does-nothing face), no glass rises. Esc closes and
            // aborts nothing — the close is the flush, the next open
            // seeding the in-flight set alone.
            crossterm::event::KeyCode::Char('o') => {
                if state.operations.is_empty() {
                    let prose = String::from("no operations in flight");
                    state.note = Some(Note::new(prose, tokio::time::Instant::now()));
                    state.advance_at = state
                        .note
                        .as_ref()
                        .and_then(|walk| walk.next_wake(state.cols.saturating_sub(2) as usize));
                } else {
                    state.modal = Some(Kind::Operations(super::operations::Summary::seed(
                        &state.operations,
                        monitor.glyphs,
                    )));
                }
                Flow::Continue
            }
            // THE SCREEN-SCOPED SETS: the monitor's verbs act on the
            // chosen pane (which the dashboard doesn't show — the
            // read-only screen's navigation takes its place), so each
            // key answers only on its own screen.
            key_code => match state.active {
                // THE MONITOR: the dropdown, the picker, pin, restart,
                // freeze — exactly today's set.
                Tab::Monitor => match key_code {
                    // The freeze: the hardcopy
                    // mode under its operator's name —
                    // the hardcopy. The pane's size at THIS
                    // instant is the layout minus its
                    // chrome; the page frames exactly
                    // the window the operator was
                    // looking at, live tail or scrolled
                    // seat alike. The world keeps
                    // spinning while the page is out —
                    // raw mode off, main screen, the
                    // mouse handed back — and only the
                    // painting pauses (the gate below).
                    crossterm::event::KeyCode::Char('z') => {
                        let (cols, rows) = size().unwrap_or((0, 0));
                        let body_rows = rows.saturating_sub(CHROME_ROWS);
                        match monitor.freeze_page(body_rows, cols) {
                            Some(page) => Flow::Freeze(page),
                            None => Flow::Continue,
                        }
                    }
                    // The dropdown (Tab — the `o`
                    // alias retired): the horde table as
                    // a centered modal — the theme's
                    // state icon, the pin glyph, the
                    // active preset. An empty catalog
                    // never opens one. Tab TOGGLES: the
                    // second press closes. MONITOR-SCOPED
                    // now: the dashboard's own Tab toggles
                    // its halves' focus.
                    crossterm::event::KeyCode::Tab => {
                        if let Some(kind) =
                            Kind::processes(&monitor.summaries, monitor.chosen.as_ref())
                        {
                            // The OPEN arms the dropdown's row pulse:
                            // a horde already holding the stage
                            // throbs from the first frame; a settled
                            // catalog opens silent (the registry's
                            // background count rides the same rule —
                            // a counting registry keeps the pulse,
                            // though the dropdown's rows pulse only
                            // off the stage). (A walk STARTING
                            // under the open chooser re-arms through
                            // the lifecycle arm — the tree rows' own
                            // transition law.)
                            monitor_driver.throb_at =
                                throb_deadline(&monitor.summaries, state.background());
                            state.modal = Some(kind);
                        }
                        Flow::Continue
                    }
                    // The picker (the remap —
                    // `space` took the toggle; the
                    // verb key took the letter): the
                    // monitored process's presets;
                    // Enter pins the chosen one (
                    // the pin API IS the
                    // preset-selection API). `space`
                    // TOGGLES: the second press closes.
                    crossterm::event::KeyCode::Char(' ') => {
                        if let Some(summary) = monitor.chosen_summary()
                            && let Some(kind) = Kind::presets(
                                &summary.presets,
                                summary.active_preset.as_ref(),
                                &summary.name,
                                // The pane raised it: the centered
                                // chooser stands (no row to seat on).
                                None,
                            )
                        {
                            state.modal = Some(kind);
                        }
                        Flow::Continue
                    }
                    // Pin and unpin under ONE
                    // state-adaptive key (one
                    // verb, one key): unpinned pins the
                    // default-pin preset (no modal),
                    // pinned unpins — and each asks
                    // ITS question first: the confirm
                    // glass names the toggle's
                    // direction and the process (the
                    // dispatch maps the action back to
                    // this key's exact wire). The
                    // future settles in its own select
                    // arm either way; the strip speaks
                    // the outcome as the lifecycle
                    // events land (the `preset …` fact
                    // grows, then drops; a running
                    // child's unpin rides its death
                    // banner into the pane).
                    crossterm::event::KeyCode::Char('p') => {
                        let Some(name) = monitor.chosen.clone() else {
                            return Flow::Continue;
                        };
                        if monitor.chosen_is_pinned() {
                            state.modal = Some(Kind::confirm(
                                &format!("unpin \"{name}\"?"),
                                ConfirmAction::Unpin(name),
                            ));
                        } else {
                            state.modal = Some(Kind::confirm(
                                &format!("pin \"{name}\"?"),
                                ConfirmAction::Pin(name),
                            ));
                        }
                        Flow::Continue
                    }
                    // The restart: the corrective rite
                    // — a bounce when alive, a revive when crashed. THE
                    // CONFIRM FIRST: the glass names the
                    // process it would bounce (the
                    // dispatch maps the action back to
                    // this key's exact wire). The future settles in
                    // its own select arm; the strip speaks
                    // the attempt number as the lifecycle
                    // lands, the pane opens on the fresh
                    // attempt's separator.
                    crossterm::event::KeyCode::Char('r') => {
                        let Some(name) = monitor.chosen.clone() else {
                            return Flow::Continue;
                        };
                        state.modal = Some(Kind::confirm(
                            &format!("restart \"{name}\"?"),
                            ConfirmAction::Restart(name),
                        ));
                        Flow::Continue
                    }
                    // THE CATEGORY DIALOG (`g`): the fetch-at-open
                    // selector — `GET /categories` rides the control
                    // flow, the reply's settle raising the glass on
                    // the snapshot (rows `name · N`, the corner
                    // speaking the dialog's own verbs). MONITOR-SCOPED
                    // (user-settled): the dashboard's category face
                    // is the item-51 sidebar, not a dialog, so here —
                    // and only here — the key answers; the bare
                    // windows' own table never mentions it (the
                    // keybind-table law — a hint only where the verb
                    // can work). An EMPTY registry speaks the refusal
                    // note instead of a dead glass. The config gate
                    // above swallows it like every key but `a`/`d`.
                    crossterm::event::KeyCode::Char('g') => {
                        let fetching = monitor.fetch_categories();
                        Flow::Control(Box::pin(
                            async move { fetching.await.map(Settled::Categories) },
                        ))
                    }
                    // The arrows cycle the chosen pane through the
                    // catalog — the neighbor in the one world order
                    // the dashboard table and the dropdown speak,
                    // WRAPPING both ends (`None` chosen: Right claims
                    // the first, Left the last; a one-process catalog
                    // is a no-op). The switch rides `switch_to` — the
                    // dropdown's own path — so the aim re-claims and
                    // the swap dissolves; the strip's label follows.
                    crossterm::event::KeyCode::Right => {
                        monitor.cycle(true);
                        Flow::Continue
                    }
                    crossterm::event::KeyCode::Left => {
                        monitor.cycle(false);
                        Flow::Continue
                    }
                    _ => Flow::Continue,
                },
                // THE DASHBOARD: navigation plus the verb menu — Tab
                // toggles the halves' focus (the dropdown is
                // monitor-scoped); on the table half Up/Down walk the
                // selection cursor (the view follows at the render),
                // on the tree half they stay the scroll they always
                // were (the wheel scrolls either half regardless); and
                // Enter opens the selected row's verb menu — the one
                // dispatch surface the dashboard owns.
                Tab::Dashboard => match key_code {
                    crossterm::event::KeyCode::Tab => {
                        dashboard_driver.focus = match dashboard_driver.focus {
                            Half::Tree => Half::Table,
                            Half::Table => Half::Tree,
                        };
                        Flow::Continue
                    }
                    crossterm::event::KeyCode::Up => {
                        if dashboard_driver.focus == Half::Table {
                            dashboard_driver.move_selection(monitor.summaries.len(), -1);
                        } else {
                            scroll_half(dashboard_driver, -1);
                        }
                        Flow::Continue
                    }
                    crossterm::event::KeyCode::Down => {
                        if dashboard_driver.focus == Half::Table {
                            dashboard_driver.move_selection(monitor.summaries.len(), 1);
                        } else {
                            scroll_half(dashboard_driver, 1);
                        }
                        Flow::Continue
                    }
                    // THE VERB MENU: Enter on the selected row opens
                    // the state-appropriate glass (the modal then owns
                    // the keys; Esc closes, Enter dispatches). THE
                    // TABLE HALF'S KEY: the tree half's Enter is
                    // unmapped — the menu is the row's dispatch and
                    // the tree is click-inert, so its focus owes
                    // nothing to the key (the arrows walk its scroll
                    // instead). No selection — the key is unmapped,
                    // like every gated verb.
                    crossterm::event::KeyCode::Enter if dashboard_driver.focus == Half::Table => {
                        if let Some(selected) = dashboard_driver.table_selected
                            && let Some(summary) = monitor.summaries.get(selected)
                        {
                            // The glass SEATS at the selected row — the
                            // same strip arithmetic the hit-test reads
                            // forward (rule + header above the glass,
                            // the scroll window between them).
                            let strip =
                                selected.saturating_sub(dashboard_driver.table_scroll) as u16;
                            let anchor = dashboard_driver.table_area.y + 2 + strip;
                            state.modal = Some(Kind::menu(summary, anchor));
                        }
                        Flow::Continue
                    }
                    // THE PRESETS CHOOSER: `space`, the monitor's
                    // `space presets` brought to the selection — the
                    // same glass the pane's key raises, built from the
                    // SEATED summary's own facts (the summary carries
                    // its presets and the active bit) and bound to the
                    // ROW's name (the dispatch reads the raiser, never
                    // the monitor's chosen at Enter time). The glass
                    // SEATS on the row — the menu's own anchor
                    // arithmetic. Every state welcome: even a banished
                    // row may re-summon INTO a preset (the pin API IS
                    // the preset-selection API), the daemon's own gate
                    // answering the wire. The toggle stays free — the
                    // standing `space`-closes-the-picker arm is modal
                    // chrome, answering every chooser regardless of
                    // which face raised it.
                    crossterm::event::KeyCode::Char(' ')
                        if dashboard_driver.focus == Half::Table =>
                    {
                        if let Some(selected) = dashboard_driver.table_selected
                            && let Some(summary) = monitor.summaries.get(selected)
                        {
                            let strip =
                                selected.saturating_sub(dashboard_driver.table_scroll) as u16;
                            let anchor = dashboard_driver.table_area.y + 2 + strip;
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
                    // THE ROW'S QUICK VERBS: `p` and `r`, the
                    // monitor's chosen-row pair brought to the
                    // selection — scoped like Enter (the TABLE half's
                    // keys, a seated cursor the gate; the tree half's
                    // keys stay its scroll). `p` asks the pin bit's
                    // own question — every state welcome, the bit
                    // naming the toggle's direction; `r` asks only
                    // where the daemon's gate would take the call —
                    // the pane rule's restart set (`Alive`/`Degraded`
                    // bounce, `Crashed` revives, `DepsFailed` runs the
                    // cascade) — the at-rest states hiding the key.
                    // The glass rises; the dispatch walks the wire
                    // (quietly here — the table is the progress view).
                    crossterm::event::KeyCode::Char('p')
                        if dashboard_driver.focus == Half::Table =>
                    {
                        if let Some(summary) = dashboard_driver
                            .table_selected
                            .and_then(|selected| monitor.summaries.get(selected))
                        {
                            let name = summary.name.clone();
                            state.modal = Some(if summary.pinned {
                                Kind::confirm(
                                    &format!("unpin \"{name}\"?"),
                                    ConfirmAction::Unpin(name),
                                )
                            } else {
                                Kind::confirm(&format!("pin \"{name}\"?"), ConfirmAction::Pin(name))
                            });
                        }
                        Flow::Continue
                    }
                    crossterm::event::KeyCode::Char('r')
                        if dashboard_driver.focus == Half::Table =>
                    {
                        if let Some(summary) = dashboard_driver
                            .table_selected
                            .and_then(|selected| monitor.summaries.get(selected))
                            && matches!(
                                summary.state,
                                State::Alive
                                    | State::Degraded(_)
                                    | State::Crashed(_)
                                    | State::DepsFailed
                            )
                        {
                            let name = summary.name.clone();
                            state.modal = Some(Kind::confirm(
                                &format!("restart \"{name}\"?"),
                                ConfirmAction::Restart(name),
                            ));
                        }
                        Flow::Continue
                    }
                    _ => Flow::Continue,
                },
            },
        },
    }
}

/// THE CONFIG VERBS' FUTURE SHAPE — one body, three dispatch sites:
/// the gate arm, the full window's global arms, and the bare
/// window's arms, each feeding its own call and its gate truth (down
/// by construction at the latter two — the gate arm returns first;
/// the bare window never gates). Gated, the wire refusal folds into
/// [`Settled::ConfigRefused`] — the settle arm re-checks the gate's
/// truth against it; unguarded, the reply (or the error) rides raw.
pub(super) fn config_flow<T: Send + 'static>(
    gated: bool,
    call: Pin<Box<dyn Future<Output = Result<T, ClientError>> + Send>>,
    settled: fn(T) -> Settled,
) -> Flow {
    if gated {
        Flow::Control(Box::pin(async move {
            Ok(match call.await {
                Ok(reply) => settled(reply),
                Err(err) => Settled::ConfigRefused(err),
            })
        }))
    } else {
        Flow::Control(Box::pin(async move { call.await.map(settled) }))
    }
}

/// THE CHOOSERS' DISPATCH — Enter's path at the cursor, the mouse's
/// row-click path at the clicked row (the cursor seats there first).
/// The modal is TAKEN before the call: every choice closes the glass
/// behind it. The dropdown selects and opens its pane; the picker
/// pins the preset on the chosen process; the menu fires its verb —
/// quietly (the tree above speaks the walk), the pane-opening `view
/// output` the one loud exception.
pub(super) fn dispatch_modal(
    kind: Kind,
    state: &mut Session,
    monitor: &mut Monitor,
    monitor_driver: &mut MonitorDriver,
    dashboard_driver: &mut DashboardDriver,
) -> Flow {
    // THE CONFIRM: the act under the cursor IS the choice. The
    // confirm row (cursor 0) fires the action's wire work — the
    // glass already taken closes behind it, exactly every chooser's
    // law; the cancel row (and any stray seat past the two rows)
    // closes without a wire. The cursor is BORN on cancel, so the
    // bare Enter is always the safe close. Each action maps back to
    // the exact flow its bare key builds — the batch rite keeps its
    // screen scoping (quiet on the dashboard, loud on the monitor).
    // The config verbs confirm NO MORE: their keys dispatch on the
    // press itself (the gate arm and the global arms above).
    if let Kind::Confirm { action, cursor, .. } = kind {
        if cursor != 0 {
            return Flow::Continue;
        }
        return match action {
            ConfirmAction::Shutdown => Flow::Control(monitor.shutdown_daemon()),
            ConfirmAction::RestartDaemon => {
                // THE VERSION DIALOG'S RESTART: the shutdown wire is
                // the remedy's first half — the session's mark turns
                // the settle into the window's Restart ending (the
                // boot re-runs above the loop; the fresh summon
                // launches `current_exe`, the upgraded binary, so the
                // re-init lands matched) instead of the goodbye.
                state.restarting = true;
                Flow::Control(monitor.shutdown_daemon())
            }
            ConfirmAction::Pin(name) => match state.active {
                // THE QUIET LAW, ROW-SCOPED: the row verbs ride the
                // `Revive` arm's tab split — on the dashboard the
                // table IS the progress view (the row throbs its own
                // walk, a second glass would say nothing the row
                // doesn't); the monitor keeps the loud dialog (the
                // pane speaks the stages). The bare tabular rides the
                // Dashboard arm — its window being a Dashboard face,
                // already quiet.
                Tab::Dashboard => Flow::Quiet(monitor.pin_process(name, None)),
                Tab::Monitor => Flow::Control(monitor.pin_process(name, None)),
            },
            ConfirmAction::Unpin(name) => {
                let unpinning = monitor.unpin_process(name);
                let call = Box::pin(async move { unpinning.await.map(Settled::Unpinned) });
                match state.active {
                    Tab::Dashboard => Flow::Quiet(call),
                    Tab::Monitor => Flow::Control(call),
                }
            }
            ConfirmAction::Restart(name) => match state.active {
                Tab::Dashboard => Flow::Quiet(monitor.restart_process(name)),
                Tab::Monitor => Flow::Control(monitor.restart_process(name)),
            },
            ConfirmAction::Revive => match state.active {
                // THE QUIET LAW: on the dashboard the tree half IS
                // the progress view — the same walk, no dialog.
                Tab::Dashboard => Flow::Quiet(monitor.revive()),
                Tab::Monitor => Flow::Control(monitor.revive()),
            },
        };
    }
    match kind.selected() {
        Some(Payload::Process(name)) => {
            monitor.switch_to(&name);
            Flow::Continue
        }
        Some(Payload::Preset(preset)) => {
            // The chooser's OWN name dispatches — the raiser's
            // referent, not the monitor's chosen at Enter time (the
            // dashboard's seated row and the monitor's pane raise the
            // same glass).
            let Kind::Presets { name, .. } = kind else {
                return Flow::Continue;
            };
            match state.active {
                // THE QUIET LAW, ROW-SCOPED: the swap rides item 27's
                // tab split — on the dashboard the table IS the
                // progress view (the seated row throbs its own swap);
                // the monitor keeps the loud dialog (the pane speaks
                // the stages). The bare tabular rides the Dashboard
                // arm. The streamed pin resolves itself: the future
                // detaches at `validated` (or speaks the pre-walk
                // refusal itself).
                Tab::Dashboard => Flow::Quiet(monitor.pin_process(name, Some(preset))),
                Tab::Monitor => Flow::Control(monitor.pin_process(name, Some(preset))),
            }
        }
        // The verb menu: dispatch at the cursor, the glass closing
        // behind every verb (the walk speaks in the tree; the pane
        // opens itself).
        Some(Payload::Menu(verb)) => {
            let Kind::Menu { name, anchor, .. } = kind else {
                return Flow::Continue;
            };
            let name = name.clone();
            match verb {
                // `view output` is the procs modal's Enter path,
                // lifted: the pane selects AND the monitor screen
                // rises — the menu lives on the dashboard, so "opens
                // its pane" carries the tab switch the dropdown never
                // needed.
                MenuVerb::View => {
                    monitor.switch_to(&name);
                    switch_tab(
                        state,
                        monitor,
                        monitor_driver,
                        dashboard_driver,
                        Tab::Monitor,
                    );
                    Flow::Continue
                }
                // The QUIET dispatches: the menu's verbs fire without
                // a dialog — the tree above IS the progress view (its
                // in-flight rows throbbing the walk), the diary
                // carrying the stages; a refusal still speaks the
                // footer note. `view output` is the one loud path (it
                // opens the pane, and the pane is the point).
                MenuVerb::Pin => Flow::Quiet(monitor.pin_process(name, None)),
                MenuVerb::Unpin => {
                    let unpinning = monitor.unpin_process(name);
                    Flow::Quiet(Box::pin(
                        async move { unpinning.await.map(Settled::Unpinned) },
                    ))
                }
                MenuVerb::Restart => Flow::Quiet(monitor.restart_process(name)),
                // The presets chooser RE-RAISES: the menu closes
                // behind it, the glass seating on the SAME row (the
                // menu's own anchor carried over). The payloads read
                // the summaries — the dispatch owns the monitor — and
                // the name binding is the menu's own (the dispatch's
                // authoritative referent).
                MenuVerb::Presets => {
                    if let Some(summary) = monitor.summaries.iter().find(|s| s.name == name)
                        && let Some(kind) = Kind::presets(
                            &summary.presets,
                            summary.active_preset.as_ref(),
                            &summary.name,
                            Some(anchor),
                        )
                    {
                        state.modal = Some(kind);
                    }
                    Flow::Continue
                }
                // The GLOBAL batch rite: no name rides it — the sweep
                // claims every crashed corpse.
                MenuVerb::Revive => Flow::Quiet(monitor.revive()),
            }
        }
        // An empty modal cannot open.
        None => Flow::Continue,
    }
}

/// THE SCREEN SWITCH: the incoming side derives its deadlines fresh
/// from the current summaries (its activation rule); the outgoing
/// side's stored state — scroll offsets, half focus, the latest
/// frame — persists in its struct untouched, so the round-trip loses
/// nothing. A no-op on the tab already up. Gated like any key by the
/// caller: the config gate swallows it, a modal owns the keyboard.
pub(super) fn switch_tab(
    state: &mut Session,
    monitor: &mut Monitor,
    monitor_driver: &mut MonitorDriver,
    dashboard_driver: &mut DashboardDriver,
    to: Tab,
) -> Flow {
    if state.active == to {
        return Flow::Continue;
    }
    state.active = to;
    // The flip drops the swap whole: the panel was not visibly
    // swapping anymore — an armed swap (the menu's `view output`
    // aims AND flips) goes instant, a mid-flight dissolve dies, and
    // a monitor-era stash cannot freeze itself into a later arrival.
    monitor.swap.reset();
    match to {
        Tab::Monitor => monitor_driver.activate(&monitor.summaries, state.background()),
        Tab::Dashboard => dashboard_driver.activate(&monitor.summaries, state.background()),
    }
    Flow::Continue
}

/// The focused half's scroll: one row per press (the diary arrows'
/// step), saturating at both ends — the render clamps the top against
/// the real content, this saturates the bottom.
fn scroll_half(driver: &mut DashboardDriver, lines: isize) {
    match driver.focus {
        Half::Tree => {
            driver.tree_scroll = step_scroll(driver.tree_scroll, lines);
        }
        Half::Table => {
            driver.table_scroll = step_scroll(driver.table_scroll, lines);
        }
    }
}

/// One scroll step, saturating: down (positive) never wraps past the
/// last row's neighborhood — the render is the final clamp; up stops
/// at the top.
pub(super) fn step_scroll(offset: usize, lines: isize) -> usize {
    if lines < 0 {
        offset.saturating_sub(lines.unsigned_abs())
    } else {
        offset.saturating_add(lines as usize)
    }
}

#[cfg(test)]
mod tests;
