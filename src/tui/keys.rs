//! The keybinding table: the key and wheel dispatch, lifted out of
//! the loop so the verb arms, the modal remaps and their swallow
//! laws are testable without a terminal. The loop calls
//! [`handle_key`] / [`handle_mouse`] and performs what comes back —
//! the screen sequencing stays with the loop ([`Flow::Freeze`]'s
//! handover, for one).

use std::future::Future;
use std::pin::Pin;

use crossterm::event::KeyEvent;
use crossterm::event::KeyModifiers;
use crossterm::event::MouseEvent;
use crossterm::event::MouseEventKind;
use crossterm::terminal::size;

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
    // keyboard. `a` applies, `d` discards — each by ITS CONFIRM now:
    // the glass rises over the gate and answers its own keys THROUGH
    // it (the arrows walk the two rows, Enter dispatches the same
    // wire the bare keys built, Esc closes back to the bare gate).
    // Every other key is swallowed — no verb, no modal, no
    // note-clear (the note cannot be dismissed any other way; the
    // world waits for the acknowledge). The gate lifts in the settle
    // arms, when an acknowledge lands or a refusal proves the
    // pending gone.
    if state.config_gate {
        let confirm_up = matches!(state.modal.as_ref(), Some(Kind::Confirm { .. }));
        match key.code {
            crossterm::event::KeyCode::Char('a') if !confirm_up => {
                state.modal = Some(Kind::confirm(
                    "apply the pending config?",
                    ConfirmAction::Apply,
                ));
                return Flow::Continue;
            }
            crossterm::event::KeyCode::Char('d') if !confirm_up => {
                state.modal = Some(Kind::confirm(
                    "discard the pending config?",
                    ConfirmAction::Discard,
                ));
                return Flow::Continue;
            }
            // The risen glass's own keys — and ONLY its keys: the
            // guards keep every other verb swallowed even while the
            // glass is up.
            crossterm::event::KeyCode::Esc if confirm_up => {
                state.modal = None;
                return Flow::Continue;
            }
            crossterm::event::KeyCode::Up if confirm_up => {
                if let Some(kind) = state.modal.as_mut() {
                    kind.up(&monitor.summaries);
                }
                return Flow::Continue;
            }
            crossterm::event::KeyCode::Down if confirm_up => {
                if let Some(kind) = state.modal.as_mut() {
                    kind.down(&monitor.summaries);
                }
                return Flow::Continue;
            }
            crossterm::event::KeyCode::Enter if confirm_up => {
                let kind = state
                    .modal
                    .take()
                    .expect("the guard guarantees the confirm");
                return dispatch_modal(kind, state, monitor, monitor_driver, dashboard_driver);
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
            // acts: the log modal and the
            // progress dialog have none, so
            // Enter no-ops there (the
            // diary is not a chooser; the
            // dialog is not either).
            crossterm::event::KeyCode::Enter if !kind.is_logs() && !kind.is_progress() => {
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
                    "restart every crashed process?",
                    ConfirmAction::RestartCrashed,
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
            // the footer note speaks it. THE
            // CONFIRM FIRST: the glass asks
            // before the wire (the dispatch
            // builds this key's exact future,
            // the gate's shape included when
            // the gate still stands).
            crossterm::event::KeyCode::Char('a') => {
                state.modal = Some(Kind::confirm(
                    "apply the pending config?",
                    ConfirmAction::Apply,
                ));
                Flow::Continue
            }
            // The config refusal (`d`):
            // discard the pending change —
            // the FILE ON DISK STAYS AS
            // WRITTEN and the daemon keeps
            // respecting the old config.
            // GLOBAL. THE CONFIRM FIRST: the
            // glass asks before the wire.
            crossterm::event::KeyCode::Char('d') => {
                state.modal = Some(Kind::confirm(
                    "discard the pending config?",
                    ConfirmAction::Discard,
                ));
                Flow::Continue
            }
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
                            // catalog opens silent. (A walk STARTING
                            // under the open chooser re-arms through
                            // the lifecycle arm — the tree rows' own
                            // transition law.)
                            monitor_driver.throb_at = throb_deadline(&monitor.summaries);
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
                        if let Some((presets, active)) = monitor.chosen_presets()
                            && let Some(kind) =
                                Kind::presets(presets, active, monitor.chosen.as_ref())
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
                    _ => Flow::Continue,
                },
            },
        },
    }
}

/// THE CHOOSERS' DISPATCH — Enter's path at the cursor, the mouse's
/// row-click path at the clicked row (the cursor seats there first).
/// The modal is TAKEN before the call: every choice closes the glass
/// behind it. The dropdown selects and opens its pane; the picker
/// pins the preset on the chosen process; the menu fires its verb —
/// quietly (the tree above speaks the walk), the pane-opening `view
/// output` the one loud exception.
fn dispatch_modal(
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
    // the exact flow its bare key used to build — the config verbs
    // rebuild the gate's future shape while the gate still stands,
    // and the batch rite keeps its screen scoping (quiet on the
    // dashboard, loud on the monitor).
    if let Kind::Confirm { action, cursor, .. } = kind {
        if cursor != 0 {
            return Flow::Continue;
        }
        return match action {
            ConfirmAction::Shutdown => Flow::Control(monitor.shutdown_daemon()),
            ConfirmAction::Pin(name) => Flow::Control(monitor.pin_process(name, None)),
            ConfirmAction::Unpin(name) => {
                let unpinning = monitor.unpin_process(name);
                Flow::Control(Box::pin(
                    async move { unpinning.await.map(Settled::Unpinned) },
                ))
            }
            ConfirmAction::Restart(name) => Flow::Control(monitor.restart_process(name)),
            ConfirmAction::RestartCrashed => match state.active {
                // THE QUIET LAW: on the dashboard the tree half IS
                // the progress view — the same walk, no dialog.
                Tab::Dashboard => Flow::Quiet(monitor.restart_crashed()),
                Tab::Monitor => Flow::Control(monitor.restart_crashed()),
            },
            ConfirmAction::Apply => {
                let applying = monitor.apply_config();
                if state.config_gate {
                    // THE GATE'S SHAPE: the refusal folds into
                    // [`Settled::ConfigRefused`] — the settle arm
                    // re-checks the gate's truth against it.
                    Flow::Control(Box::pin(async move {
                        Ok(match applying.await {
                            Ok(reply) => Settled::ConfigApplied(reply),
                            Err(err) => Settled::ConfigRefused(err),
                        })
                    }))
                } else {
                    Flow::Control(Box::pin(async move {
                        applying.await.map(Settled::ConfigApplied)
                    }))
                }
            }
            ConfirmAction::Discard => {
                let discarding = monitor.discard_config();
                if state.config_gate {
                    Flow::Control(Box::pin(async move {
                        Ok(match discarding.await {
                            Ok(reply) => Settled::ConfigDiscarded(reply),
                            Err(err) => Settled::ConfigRefused(err),
                        })
                    }))
                } else {
                    Flow::Control(Box::pin(async move {
                        discarding.await.map(Settled::ConfigDiscarded)
                    }))
                }
            }
        };
    }
    match kind.selected() {
        Some(Payload::Process(name)) => {
            monitor.switch_to(&name);
            Flow::Continue
        }
        Some(Payload::Preset(preset)) => {
            match monitor.chosen.clone() {
                // The streamed pin resolves itself: the future
                // detaches at `validated` (or speaks the pre-walk
                // refusal itself).
                Some(name) => Flow::Control(monitor.pin_process(name, Some(preset))),
                // An empty modal cannot open.
                None => Flow::Continue,
            }
        }
        // The verb menu: dispatch at the cursor, the glass closing
        // behind every verb (the walk speaks in the tree; the pane
        // opens itself).
        Some(Payload::Menu(verb)) => {
            let Kind::Menu { name, .. } = kind else {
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
                // The GLOBAL batch rite: no name rides it — the sweep
                // claims every crashed corpse.
                MenuVerb::RestartCrashed => Flow::Quiet(monitor.restart_crashed()),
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
fn switch_tab(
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
        Tab::Monitor => monitor_driver.activate(&monitor.summaries),
        Tab::Dashboard => dashboard_driver.activate(&monitor.summaries),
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
fn step_scroll(offset: usize, lines: isize) -> usize {
    if lines < 0 {
        offset.saturating_sub(lines.unsigned_abs())
    } else {
        offset.saturating_add(lines as usize)
    }
}

/// The mouse: the DIARY owns the wheel while its modal is up —
/// up toward older diary lines, down toward the live
/// tail. Otherwise the wheel follows the screen: the chosen pane on
/// the monitor, the half under the CURSOR on the dashboard (the
/// halves' geometry written back at render — before the first frame
/// a wheel lands nowhere). A MouseDown on a tab-strip label selects
/// that tab (the strip's click rects land in the session at render;
/// a modal owns the clicks as it owns the keys); a press inside the
/// dashboard's catalog seats the cursor — the right button opens the
/// verb menu on the clicked row ([`super::dashboard::table_hit`]'s
/// pure hit-test), the left button seats alone, the tree stays
/// click-inert. Mouse MOTION over an up chooser is the hover's whole
/// story (pure sight — it seats nothing, dispatches nothing); every
/// other gesture (drags, motion over the pages, middle clicks) is
/// unmapped; the arm falls through to the redraw.
pub(super) fn handle_mouse(
    mouse: MouseEvent,
    state: &mut Session,
    monitor: &mut Monitor,
    monitor_driver: &mut MonitorDriver,
    dashboard_driver: &mut DashboardDriver,
) -> Flow {
    if let Some(lines) = wheel_delta(mouse.kind) {
        match state.modal.as_mut() {
            Some(kind) if kind.is_logs() => {
                if lines > 0 {
                    kind.scroll_up(lines as usize);
                } else {
                    kind.scroll_down(lines.unsigned_abs());
                }
            }
            // The monitor's pane: the wheel is its scrollback seat.
            _ if state.active == Tab::Monitor => monitor.scroll_chosen(lines),
            // The dashboard's halves: the half UNDER THE CURSOR —
            // focus plays no part (the wheel is a pointing gesture).
            // The wheel's sign flips here: the halves are top-anchored
            // views, so wheel-up (positive, toward older/first rows)
            // STEPS THE OFFSET DOWN — the pane's own seat scrolls from
            // the bottom and keeps the raw sign.
            _ => {
                let over_tree = rect_covers(&dashboard_driver.tree_area, mouse.column, mouse.row);
                let over_table = rect_covers(&dashboard_driver.table_area, mouse.column, mouse.row);
                if over_tree {
                    dashboard_driver.tree_scroll =
                        step_scroll(dashboard_driver.tree_scroll, -lines);
                } else if over_table {
                    dashboard_driver.table_scroll =
                        step_scroll(dashboard_driver.table_scroll, -lines);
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
        if let Some(kind) = state.modal.as_mut() {
            let row = kind.chooser_row(mouse.row, &monitor.summaries);
            kind.set_hover(row);
        } else if state.active == Tab::Dashboard {
            // THE TABLE'S HOVER: the same hit-test the row clicks
            // ride maps the screen row (off the rows clears); the
            // render clamps the seat to the fresh catalog. Pure
            // sight — the cyan marks, nothing else.
            dashboard_driver.hover = super::dashboard::table_hit(
                dashboard_driver.table_area,
                dashboard_driver.table_scroll,
                monitor.summaries.len(),
                mouse.row,
            );
        }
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
        state.modal = None;
        return Flow::Continue;
    }
    // THE CHOOSERS' ROW CLICKS: a LEFT press on a chooser's row is
    // that row's choice — the cursor seats at the clicked row and
    // Enter's dispatch fires (the dropdown's pane, the picker's pin,
    // the menu's verb — the quiet laws included). The glass chrome
    // (title, borders) and the below-the-rows glass are not rows:
    // inert. The right button stays unmapped ON the glass (its
    // context work was the dismissal off it).
    if let MouseEventKind::Down(crossterm::event::MouseButton::Left) = mouse.kind
        && let Some(index) = state
            .modal
            .as_ref()
            .and_then(|kind| kind.chooser_row(mouse.row, &monitor.summaries))
    {
        if let Some(kind) = state.modal.as_mut() {
            kind.seat_row(index, &monitor.summaries);
        }
        let kind = state.modal.take().expect("just matched");
        return dispatch_modal(kind, state, monitor, monitor_driver, dashboard_driver);
    }
    // THE TAB STRIP'S CLICKS: a press inside a label's rect selects
    // that tab. A modal owns the clicks as it owns the keys; the
    // switch itself is [`switch_tab`]'s (gated, fresh-deriving).
    if let MouseEventKind::Down(crossterm::event::MouseButton::Left) = mouse.kind
        && state.modal.is_none()
    {
        for (rect, tab) in &state.strip_hits {
            if rect_covers(rect, mouse.column, mouse.row) {
                switch_tab(state, monitor, monitor_driver, dashboard_driver, *tab);
                return Flow::Continue;
            }
        }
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
    // stale on the monitor screen.
    let context_click = match mouse.kind {
        MouseEventKind::Down(crossterm::event::MouseButton::Left) => Some(false),
        MouseEventKind::Down(crossterm::event::MouseButton::Right) => Some(true),
        _ => None,
    };
    if let Some(context) = context_click
        && state.modal.is_none()
        && state.active == Tab::Dashboard
        && rect_covers(&dashboard_driver.table_area, mouse.column, mouse.row)
        && let Some(selected) = super::dashboard::table_hit(
            dashboard_driver.table_area,
            dashboard_driver.table_scroll,
            monitor.summaries.len(),
            mouse.row,
        )
    {
        dashboard_driver.table_selected = Some(selected);
        dashboard_driver.focus = Half::Table;
        if context && let Some(summary) = monitor.summaries.get(selected) {
            state.modal = Some(Kind::menu(summary, mouse.row));
        }
    }
    Flow::Continue
}

/// Whether the cell at (column, row) sits inside the rect — the
/// half-area and strip-hit routing's one test (right/bottom edges
/// exclusive, the ratatui geometry).
fn rect_covers(rect: &ratatui::layout::Rect, column: u16, row: u16) -> bool {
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
/// the mapping is unit-tested without a terminal.
fn wheel_delta(kind: MouseEventKind) -> Option<isize> {
    match kind {
        MouseEventKind::ScrollUp => Some(WHEEL_STEP),
        MouseEventKind::ScrollDown => Some(-WHEEL_STEP),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
