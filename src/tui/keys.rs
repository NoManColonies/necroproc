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

use crate::error::client::ClientError;

use super::CHROME_ROWS;
use super::driver::DashboardDriver;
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
pub(in crate::tui) use verbs::dispatch_modal;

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
    /// THE GOODBYE'S WIRE: the shutdown verb (the confirm row's
    /// choice, the version dialog's restart the marked twin) joins
    /// the select as its own arm AND the goodbye page rises — the
    /// whole frame the lockdown glass while the daemon settles. The
    /// bare windows install it as a plain control: no page there.
    Shutdown(Pin<Box<dyn Future<Output = Result<Settled, ClientError>> + Send>>),
}

/// The keypress's dispatch: the acknowledge first (every key
/// clears the last refusal), the ctrl-c reflex, then the modal remaps,
/// the GLOBAL keys (quit, the tab digits, the world verbs), then the
/// screen-scoped sets — the monitor's verbs (the
/// dropdown, the picker, pin, restart, freeze), the dashboard's
/// navigation (the half focus, the focused half's scroll), and the
/// log page's scroll seat. The screen
/// sequencing (the freeze handover's
/// raw-mode dance) stays with the loop — [`Flow::Freeze`] carries the
/// framed page.
pub(super) fn handle_key(
    key: KeyEvent,
    state: &mut Session,
    monitor: &mut Monitor,
    monitor_driver: &mut MonitorDriver,
    dashboard_driver: &mut DashboardDriver,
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

    // THE GOODBYE PAGE'S LOCKDOWN: while the page stands, every key
    // is dead — ctrl-c alone kept its reflex above. The world the
    // page shows is the daemon's own settle; no key has work here.
    if state.shutdown.is_some() {
        return Flow::Continue;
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
    // THE SEARCH MODE'S CAPTURE: the mode owns the keyboard before
    // the modal match and the global arms — the config gate's own
    // shape, seated below it (the gate outranks the mode) and above
    // them (a typed `q` never quits, a typed `p` never pins, the
    // dropdown's Tab waits for the mode to end). `None` falls
    // through: the ordinary dispatch — whose catalog reads are all
    // filtered — takes the key.
    if let Some(flow) = search::capture(key, state, monitor, dashboard_driver) {
        return flow;
    }
    match state.modal.as_mut() {
        // A modal up: it owns every keypress
        // but the ctrl-c above. Esc closes;
        // arrows walk the snapshot or scroll
        // the top-anchored bodies); Enter acts
        // on a chooser — a switch is LOCAL
        // (the pane is warm), a pin hands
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
            // picker, `D` for the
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
            // The keybind catalog's toggle: `?` a second time closes
            // the glass — the same law the dropdown's Tab and the
            // picker's space ride (each modal closes on its own key's
            // second press). Every OTHER key
            // stays swallowed: the glass owns the keyboard, the
            // catalog is read-only documentation.
            crossterm::event::KeyCode::Char('?') if kind.is_hints() => {
                state.modal = None;
                Flow::Continue
            }
            // The scrollable bodies (keybind catalog, progress
            // dialog, operation summary): arrows step the scroll seat
            // one row at a time — no cursor to walk.
            crossterm::event::KeyCode::Up if kind.is_scrollable_body() => {
                kind.scroll_up(1);
                Flow::Continue
            }
            crossterm::event::KeyCode::Down if kind.is_scrollable_body() => {
                kind.scroll_down(1);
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
            // THE VIM WALK: `j`/`k` ride the same step as Down/Up —
            // scrolling the top-anchored scrollable dialogs (`Hints`,
            // `Progress`, `Operations`) and walking the cursor across
            // the five choosers (`Processes`, `Presets`, `Categories`,
            // `Menu`, `Confirm`). The digit keys stay the tab digits
            // under every chooser
            // but the menu, whose digit-jump stays. Silent aliases: no
            // leg, no corner hint, no catalog row names them.
            crossterm::event::KeyCode::Char('j') => {
                if kind.is_scrollable_body() {
                    kind.scroll_down(1);
                } else {
                    kind.down(&monitor.summaries);
                }
                Flow::Continue
            }
            crossterm::event::KeyCode::Char('k') => {
                if kind.is_scrollable_body() {
                    kind.scroll_up(1);
                } else {
                    kind.up(&monitor.summaries);
                }
                Flow::Continue
            }
            crossterm::event::KeyCode::Char(digit @ '1'..='9') if kind.is_menu() => {
                kind.jump(digit.to_digit(10).expect("the pattern guarantees a digit") as usize);
                Flow::Continue
            }
            // Enter acts only where a cursor
            // acts: the progress dialog and
            // the operation summary have
            // none, so Enter no-ops there
            // (neither dialog is a chooser) —
            // and the
            // category dialog's Enter is
            // inert too (its corner names the
            // whole map: `p`, `P`, `esc` —
            // Enter would close the glass
            // behind a no-op).
            crossterm::event::KeyCode::Enter
                if !kind.is_scrollable_body() && !kind.is_categories() =>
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
            // `2` the aimed monitor's screen, `3` the log page,
            // `4` the setting page. Global chrome (the strip is
            // every page's), gated like any key (the config gate
            // above swallows it; a modal above that — drivers swap
            // on no-modal passes only).
            crossterm::event::KeyCode::Char('1') => switch_tab(state, monitor, Tab::Dashboard),
            crossterm::event::KeyCode::Char('2') => switch_tab(state, monitor, Tab::Monitor),
            crossterm::event::KeyCode::Char('3') => switch_tab(state, monitor, Tab::Logs),
            crossterm::event::KeyCode::Char('4') => switch_tab(state, monitor, Tab::Setting),
            // THE TAB CYCLE: `H` previous, `L` next, WRAPPING the
            // strip — the same global chrome the digits speak, beside
            // them, riding [`switch_tab`] through the same pager.
            // Nothing claims the capitals anywhere (the menu claims
            // only digits, plus item 84's j/k), and the strip keeps
            // its digit faces — the cycle is keyboard vocabulary.
            crossterm::event::KeyCode::Char('H') => {
                switch_tab(state, monitor, cycle_tab(state.active, false));
                Flow::Continue
            }
            crossterm::event::KeyCode::Char('L') => {
                switch_tab(state, monitor, cycle_tab(state.active, true));
                Flow::Continue
            }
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
            // THE KEYBIND CATALOG (`?`): the ACTIVE page's every
            // keybind, grouped by surface — the full window's
            // documentation face, the footers staying the live face.
            // GLOBAL chrome — both pages speak the key; the bare
            // windows stay unmapped-and-unhinted (the keybind-table
            // law's shape). The config gate above swallows it; a
            // modal up swallows it — the catalog's OWN glass
            // excepted (`?` again closes it, the toggle law's arm
            // above) — so this arm runs with no modal: the glass
            // owns the keys, the catalog never stacks.
            crossterm::event::KeyCode::Char('?') => {
                state.modal = Some(Kind::hints(state.active));
                Flow::Continue
            }
            // THE MODE FLIP (`0`): the digit layer's third key,
            // beside the tabs' `1`/`2` — the corner's click's same
            // toggle. The flip re-resolves the OTHER mode's theme
            // (the session's pick for it first, then the boot
            // snapshot's, then its default — the per-mode memory).
            // THE FLIP PERSISTS (the user's word): the move lands the
            // leaf in the setting file directly — no glass — the
            // corner's click riding this same arm through the real
            // dispatch. The bytes come from the page (the file's
            // truth restated whole with the leaf stamped, or the
            // winners' materialization when no file stands), the
            // write's verdict rides the ring, and 148's ear takes the
            // rest (the stroke re-resolves and lands the same state).
            // From the system state the flip lands on the DISPLAYED
            // mode's opposite, manual — the state re-enters only
            // through the setting page's radio, a hot
            // `theme.default: system`, or the next boot. GLOBAL
            // chrome — gated like every key, swallowed under a modal
            // (the tabs' digits' own law).
            crossterm::event::KeyCode::Char('0') => {
                state.flip_mode();
                let leaf = state.theme_mode.leaf();
                let birth = crate::tui::setting::DraftBirth::gather(
                    state,
                    monitor.glyphs,
                    state.logs.capacity(),
                    Some(leaf),
                );
                match state.setting.persist_flip(leaf, &birth) {
                    Some(body) => {
                        let path = state.setting.write_path().to_path_buf();
                        match std::fs::write(&path, &body) {
                            Ok(()) => tracing::info!(
                                target: crate::tui::LOG_TARGET,
                                "the mode's flip persists to {}",
                                path.display()
                            ),
                            Err(error) => tracing::warn!(
                                target: crate::tui::LOG_TARGET,
                                "the mode's flip refuses: {error}"
                            ),
                        }
                    }
                    None => tracing::warn!(
                        target: crate::tui::LOG_TARGET,
                        "the mode's flip declines: the setting file stands \
                         unparsable — settle it and flip again; the live \
                         flip stands until the next boot"
                    ),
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
                    // the swap sweeps; the strip's label follows.
                    crossterm::event::KeyCode::Right => {
                        monitor.cycle(true);
                        Flow::Continue
                    }
                    crossterm::event::KeyCode::Left => {
                        monitor.cycle(false);
                        Flow::Continue
                    }
                    // THE PANE'S KEYBOARD SCROLL: Up climbs into the
                    // history ONE row per press (the house's step — the
                    // wheel keeps its three-row tick), Down walks back
                    // toward the present, and `G` — the capital
                    // convention; lowercase `g` stays the category fetch
                    // above — snaps the live tail home in one step. The
                    // owner clamps both ends itself (0 and the history's
                    // depth); a catalog-less pane has nothing to move.
                    // HINT CLICKS RIDE FREE: the legs' synthesized
                    // Up/Down/`G` land on these arms, every law above
                    // inherited.
                    crossterm::event::KeyCode::Up => {
                        monitor.scroll_chosen(1);
                        Flow::Continue
                    }
                    crossterm::event::KeyCode::Down => {
                        monitor.scroll_chosen(-1);
                        Flow::Continue
                    }
                    crossterm::event::KeyCode::Char('G') => {
                        monitor.tail_chosen();
                        Flow::Continue
                    }
                    // THE VIM MOTIONS: silent aliases, never advertised
                    // (no leg, no corner hint, no catalog row names
                    // them — the absence pins hold that line): `h`/`l`
                    // the cycle's reverse and forward gears exactly as
                    // Left/Right, `j`/`k` the pane's walk exactly as
                    // Down/Up. THE SAME ARMS — every law above (the
                    // owner's clamps, the catalog-less no-ops) inherited
                    // whole.
                    crossterm::event::KeyCode::Char('h') => {
                        monitor.cycle(false);
                        Flow::Continue
                    }
                    crossterm::event::KeyCode::Char('l') => {
                        monitor.cycle(true);
                        Flow::Continue
                    }
                    crossterm::event::KeyCode::Char('j') => {
                        monitor.scroll_chosen(-1);
                        Flow::Continue
                    }
                    crossterm::event::KeyCode::Char('k') => {
                        monitor.scroll_chosen(1);
                        Flow::Continue
                    }
                    _ => Flow::Continue,
                },
                // THE DASHBOARD: navigation plus the verb menu — the
                // whole set lives beside the table
                // ([`dash::dashboard_key`]), the file law's own split.
                Tab::Dashboard => dash::dashboard_key(key_code, state, monitor, dashboard_driver),
                // THE LOG PAGE: the scroll seat's own verbs (the
                // arrows, the pages, `G`, and their un-advertised
                // twins) — the seat answers, nothing else is scoped
                // here.
                Tab::Logs => {
                    state.logs.key(key_code);
                    Flow::Continue
                }
                // THE SETTING PAGE: the draft's own verbs — the walk,
                // space's per-field interact, `r` the reset glass,
                // enter the save glass (ALWAYS the save). The glass
                // lands in the modal seat, a refusal prose speaks the
                // footer note (the carousel's voice), and the radio's
                // move lands through the session's own doors (the
                // page's live seat, the session the only applier).
                Tab::Setting => {
                    let (glass, prose, r#move) = crate::tui::setting::key(key_code, state);
                    if let Some(kind) = glass {
                        state.modal = Some(kind);
                    }
                    if let Some(prose) = prose {
                        state.note = Some(Note::new(prose, tokio::time::Instant::now()));
                        state.rearm_note();
                    }
                    if let Some(moved) = r#move {
                        // THE LIVE MOVE through the session's
                        // doors, the leaf stamped behind it — the
                        // save, when it comes, carries the choice
                        // into the file (the mode's persistence
                        // through the page's own law).
                        let leaf = moved.leaf();
                        match moved {
                            crate::tui::setting::ModeMove::Pin(mode) => state.pin_mode(mode),
                            crate::tui::setting::ModeMove::System => state.follow_system(),
                        }
                        state.setting.stamp_default(leaf);
                    }
                    Flow::Continue
                }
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

/// THE SCREEN SWITCH: the gesture arms the pager's slide instead of
/// teleporting — the session's truth is the DESTINATION from the
/// arm's instant (the strip's bold label, the footer, the keys all
/// answer it while the glass still travels), and the completion lands
/// the ARRIVAL, where the incoming side derives its deadlines fresh
/// from the current summaries (its activation rule — the loop's
/// slide arm); the outgoing side's stored state — scroll offsets,
/// half focus, the latest frame — persists in its struct untouched,
/// so the round-trip loses nothing. Mid-flight the target FLIPS (the
/// pager's own law: the offset continuing from wherever it is). A
/// no-op on the tab already up. Gated like any key by the caller:
/// the config gate swallows it, a modal owns the keyboard.
/// The strip's ring — the order the labels paint, the order `H`/`L`
/// cycle. The dashboard::strip paints the same sequence.
const TAB_RING: [Tab; 4] = [Tab::Dashboard, Tab::Monitor, Tab::Logs, Tab::Setting];

/// The cycle's stop: one step along [`TAB_RING`], WRAPPING both ends
/// (the previous of the first is the last, the next of the last is
/// the first).
fn cycle_tab(from: Tab, forward: bool) -> Tab {
    let index = TAB_RING
        .iter()
        .position(|tab| *tab == from)
        .expect("the session only sits on ring tabs");
    let step = if forward { 1 } else { TAB_RING.len() - 1 };
    TAB_RING[(index + step) % TAB_RING.len()]
}

pub(super) fn switch_tab(state: &mut Session, monitor: &mut Monitor, to: Tab) -> Flow {
    if state.active == to {
        return Flow::Continue;
    }
    match state.pager.as_mut() {
        Some(flight) => flight.flip(to, tokio::time::Instant::now()),
        None => {
            let now = tokio::time::Instant::now();
            state.pager = Some(crate::tui::pager::Pager::arm(state.active, to, now));
            state.pager_at = Some(now + crate::tui::pager::PAGER_TICK);
        }
    }
    state.active = to;
    // The flip drops the swap whole: the panel was not visibly
    // swapping anymore — an armed swap (the menu's `view output`
    // aims AND flips) goes instant, a mid-flight sweep dies, and
    // a monitor-era stash cannot seed a later arrival's canvas.
    monitor.swap.reset();
    Flow::Continue
}

/// THE ARRIVAL: the flight's completion, the loop's slide arm's
/// whole body — the pager retires and the incoming side derives its
/// deadlines fresh from the current summaries (the activation rule).
/// The keys' own fn: the switch's second half, one convergence point
/// beside [`switch_tab`].
pub(super) fn arrive(
    state: &mut Session,
    monitor: &Monitor,
    monitor_driver: &mut MonitorDriver,
    dashboard_driver: &mut DashboardDriver,
) {
    state.pager = None;
    state.pager_at = None;
    match state.active {
        Tab::Monitor => monitor_driver.activate(&monitor.summaries, state.background()),
        Tab::Dashboard => dashboard_driver.activate(&monitor.summaries, state.background()),
        // THE LOG PAGE OWNS NO SUMMARIES: the ring is already alive —
        // the arrival re-syncs nothing.
        Tab::Logs => {}
        // THE SETTING PAGE'S ACTIVATION: the draft re-borns — the
        // file's truth when the file exists, else the resolved
        // winners (the page's own rule; the ink is disposable by
        // law, the arrival its birth). The mode's state untouched:
        // the radios are the session's live seat, never the draft's.
        Tab::Setting => {
            let leaf = state.setting.source_leaf();
            let birth = crate::tui::setting::DraftBirth::gather(
                state,
                monitor.glyphs,
                state.logs.capacity(),
                leaf,
            );
            state.setting.reborn(&birth);
        }
    }
}

#[cfg(test)]
mod tests;

mod dash;
pub(super) use dash::table_key;
mod search;
mod verbs;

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
