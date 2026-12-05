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
use super::modal::Kind;
use super::modal::Payload;
use super::monitor::Monitor;
use super::monitor::Settled;
use super::session::Session;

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
}

/// The keypress's dispatch: the acknowledge first (every key
/// clears the last refusal), the ctrl-c reflex, then the modal remaps
/// or the verb keys. The screen sequencing (the freeze handover's
/// raw-mode dance) stays with the loop — [`Flow::Freeze`] carries the
/// framed page.
pub(super) fn handle_key(
    key: KeyEvent,
    state: &mut Session,
    monitor: &mut Monitor,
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
    // keyboard. `a` applies, `d` discards, EVERYTHING else is
    // swallowed — no verb, no modal, no note-clear (the note cannot
    // be dismissed any other way; the world waits for the
    // acknowledge). The gate lifts in the settle arms, when an
    // acknowledge lands or a refusal proves the pending gone.
    if state.config_gate {
        match key.code {
            crossterm::event::KeyCode::Char('a') => {
                let applying = monitor.apply_config();
                return Flow::Control(Box::pin(async move {
                    Ok(match applying.await {
                        Ok(reply) => Settled::ConfigApplied(reply),
                        Err(err) => Settled::ConfigRefused(err),
                    })
                }));
            }
            crossterm::event::KeyCode::Char('d') => {
                let discarding = monitor.discard_config();
                return Flow::Control(Box::pin(async move {
                    Ok(match discarding.await {
                        Ok(reply) => Settled::ConfigDiscarded(reply),
                        Err(err) => Settled::ConfigRefused(err),
                    })
                }));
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
            // picker (`space`), `d` for the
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
            // Enter acts only where a cursor
            // acts: the log modal and the
            // progress dialog have none, so
            // Enter no-ops there (the
            // diary is not a chooser; the
            // dialog is not either).
            crossterm::event::KeyCode::Enter if !kind.is_logs() && !kind.is_progress() => {
                match kind.selected() {
                    Some(Payload::Process(name)) => {
                        monitor.switch_to(&name);
                        state.modal = None;
                        Flow::Continue
                    }
                    Some(Payload::Preset(preset)) => {
                        let pinning = monitor.pin_chosen(Some(preset));
                        state.modal = None;
                        match pinning {
                            // The streamed pin resolves itself: the
                            // future detaches at `validated` (or speaks
                            // the pre-walk refusal itself).
                            Some(pinning) => Flow::Control(pinning),
                            None => Flow::Continue,
                        }
                    }
                    // An empty modal cannot open.
                    None => {
                        state.modal = None;
                        Flow::Continue
                    }
                }
            }
            _ => Flow::Continue,
        },
        None => match key.code {
            crossterm::event::KeyCode::Char('q') => Flow::Quit,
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
            // second press closes.
            crossterm::event::KeyCode::Tab => {
                if let Some(kind) = Kind::processes(&monitor.summaries, monitor.chosen.as_ref()) {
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
                    && let Some(kind) = Kind::presets(presets, active, monitor.chosen.as_ref())
                {
                    state.modal = Some(kind);
                }
                Flow::Continue
            }
            // Pin and unpin under ONE
            // state-adaptive key (one
            // verb, one key): unpinned pins the
            // default-pin preset (no modal),
            // pinned unpins. The future
            // settles in its own select arm
            // either way; the strip speaks the
            // outcome as the lifecycle events
            // land (the `preset …` fact grows,
            // then drops; a running child's
            // unpin rides its death
            // banner into the pane).
            crossterm::event::KeyCode::Char('p') => {
                if monitor.chosen_is_pinned() {
                    if let Some(unpinning) = monitor.unpin_chosen() {
                        return Flow::Control(Box::pin(async move {
                            unpinning.await.map(Settled::Unpinned)
                        }));
                    }
                } else if let Some(pinning) = monitor.pin_chosen(None) {
                    return Flow::Control(pinning);
                }
                Flow::Continue
            }
            // The restart: the corrective rite
            // — a bounce when alive, a revive when crashed. The future settles in
            // its own select arm; the strip speaks
            // the attempt number as the lifecycle
            // lands, the pane opens on the fresh
            // attempt's separator.
            crossterm::event::KeyCode::Char('r') => {
                if let Some(restarting) = monitor.restart_chosen() {
                    return Flow::Control(restarting);
                }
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
            // `validated`, the pump follows the walks.
            crossterm::event::KeyCode::Char('R') => Flow::Control(monitor.restart_crashed()),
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
            // the footer note speaks it.
            crossterm::event::KeyCode::Char('a') => {
                let applying = monitor.apply_config();
                Flow::Control(Box::pin(async move {
                    applying.await.map(Settled::ConfigApplied)
                }))
            }
            // The config refusal (`d`):
            // discard the pending change —
            // the FILE ON DISK STAYS AS
            // WRITTEN and the daemon keeps
            // respecting the old config.
            // GLOBAL.
            crossterm::event::KeyCode::Char('d') => {
                let discarding = monitor.discard_config();
                Flow::Control(Box::pin(async move {
                    discarding.await.map(Settled::ConfigDiscarded)
                }))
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
            // second press closes.
            crossterm::event::KeyCode::Char('L') => {
                state.modal = Some(Kind::logs(tee.clone()));
                Flow::Continue
            }
            _ => Flow::Continue,
        },
    }
}

/// The wheel (the second
/// seat): the DIARY owns it while its modal is up —
/// up toward older diary lines, down toward the live
/// tail — and the chosen pane keeps it otherwise.
/// Everything else a mouse can do (clicks, drags,
/// motion) is unmapped; the arm falls through to the
/// redraw.
pub(super) fn handle_mouse(mouse: MouseEvent, state: &mut Session, monitor: &Monitor) {
    if let Some(lines) = wheel_delta(mouse.kind) {
        match state.modal.as_mut() {
            Some(kind) if kind.is_logs() => {
                if lines > 0 {
                    kind.scroll_up(lines as usize);
                } else {
                    kind.scroll_down(lines.unsigned_abs());
                }
            }
            _ => monitor.scroll_chosen(lines),
        }
    }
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
mod tests {
    use std::sync::Arc;

    use crossterm::event::KeyCode;
    use crossterm::event::KeyEvent;
    use crossterm::event::KeyEventKind;
    use crossterm::event::KeyEventState;
    use crossterm::event::KeyModifiers;

    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::tui::SeatToken;
    use crate::tui::modal::Kind;
    use crate::tui::monitor::Monitor;
    use crate::tui::note::Note;
    use crate::tui::session::Session;
    use crate::util::logging::RingTee;
    use crate::wire::ProcessSummary;

    use super::Flow;
    use super::handle_key;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    fn summary(name: &str, state: State) -> ProcessSummary {
        ProcessSummary {
            name: ProcessName::new(name),
            state,
            health: crate::entity::Health::None,
            geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            pid: None,
            uptime_ms: None,
            restarts: 0,
            last_death: None,
            pinned: false,
            active_preset: None,
            default_pin_preset: crate::entity::PresetName::new("default"),
            default_dep_preset: crate::entity::PresetName::new("default"),
            presets: vec![crate::entity::PresetName::new("default")],
            depends_on: Vec::new(),
            cwd: None,
        }
    }

    /// A raised-looking monitor (no daemon behind it) and the session
    /// that would ride the loop — the dispatch's stand-ins.
    fn world() -> (Monitor, Session, RingTee) {
        let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
        let monitor = Monitor::fixture(summaries, Some(ProcessName::new("api")));
        let seat: SeatToken = Arc::new(parking_lot::Mutex::new(None));
        let session = Session::new(seat, &monitor.summaries);
        (monitor, session, RingTee::new(8))
    }

    fn cursor_of(state: &Session) -> Option<String> {
        match state.modal.as_ref() {
            Some(Kind::Processes { cursor, .. }) => Some(cursor.as_str().to_string()),
            _ => None,
        }
    }

    /// `q` quits the open world; under a modal it is swallowed — a
    /// stray quit from inside a list being browsed is how windows
    /// lose work.
    #[test]
    fn q_quits_the_open_world_and_waits_behind_a_modal() {
        let (mut monitor, mut state, tee) = world();

        assert!(matches!(
            handle_key(key(KeyCode::Char('q')), &mut state, &mut monitor, &tee),
            Flow::Quit
        ));

        state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
        assert!(matches!(
            handle_key(key(KeyCode::Char('q')), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        assert!(state.modal.is_some(), "the modal stays up behind `q`");
    }

    /// Ctrl-c is the reflex exit everywhere — raw mode swallows the
    /// terminal's own SIGINT, and a modal up is no reason to trap a
    /// panicking operator.
    #[test]
    fn ctrl_c_quits_even_under_a_modal() {
        let (mut monitor, mut state, tee) = world();
        state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());

        let ctrl_c = KeyEvent {
            code: KeyCode::Char('c'),
            modifiers: KeyModifiers::CONTROL,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        };
        assert!(matches!(
            handle_key(ctrl_c, &mut state, &mut monitor, &tee),
            Flow::Quit
        ));
    }

    /// The acknowledge law: any keypress clears the last refusal and
    /// disarms the carousel's ADVANCE GATE — acknowledgement, not a
    /// timer.
    #[test]
    fn a_fresh_keypress_acknowledges_the_refusal() {
        let (mut monitor, mut state, tee) = world();
        state.note = Some(crate::tui::note::Note::new(
            "the gate refused".to_owned(),
            tokio::time::Instant::now(),
        ));
        state.advance_at = Some(tokio::time::Instant::now());

        handle_key(key(KeyCode::Char('x')), &mut state, &mut monitor, &tee);
        assert!(state.note.is_none(), "the note is a flag, not a timer");
        assert!(state.advance_at.is_none(), "the advance gate disarms");
    }

    /// The toggles: each modal closes on its own key's second press,
    /// and the OTHER toggle keys are swallowed while a modal is up —
    /// a modal owns the keyboard. Esc closes any.
    #[test]
    fn the_toggles_close_only_their_own_modal() {
        let (mut monitor, mut state, tee) = world();
        let picker = || {
            Kind::presets(
                &[crate::entity::PresetName::new("chant")],
                None,
                Some(&ProcessName::new("api")),
            )
            .expect("the catalog opens")
        };

        // Tab closes the dropdown (its own key's second press)…
        state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());
        assert!(matches!(
            handle_key(key(KeyCode::Tab), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        assert!(state.modal.is_none(), "Tab toggled the dropdown shut");

        // …but over the picker Tab is swallowed: the picker stays.
        state.modal = Some(picker());
        handle_key(key(KeyCode::Tab), &mut state, &mut monitor, &tee);
        assert!(state.modal.is_some(), "a modal owns the keyboard");

        // Esc closes any.
        assert!(matches!(
            handle_key(key(KeyCode::Esc), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        assert!(state.modal.is_none());
    }

    /// Every verb key is swallowed inside a modal — `p` inside a
    /// modal is swallowed, never a pin.
    #[test]
    fn a_verb_key_inside_a_modal_is_swallowed() {
        let (mut monitor, mut state, tee) = world();
        state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());

        assert!(matches!(
            handle_key(key(KeyCode::Char('p')), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        assert!(state.modal.is_some(), "the modal stays up");
    }

    /// The arrows walk the LIVE dropdown (the cursor anchored by
    /// name) and are swallowed when no modal holds them.
    #[test]
    fn the_arrows_walk_the_dropdown_and_fall_through_without_one() {
        let (mut monitor, mut state, tee) = world();
        state.modal = Kind::processes(&monitor.summaries, monitor.chosen.as_ref());

        assert!(matches!(
            handle_key(key(KeyCode::Down), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        assert_eq!(cursor_of(&state).as_deref(), Some("web"), "api → web");

        state.modal = None;
        assert!(matches!(
            handle_key(key(KeyCode::Up), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        assert!(state.modal.is_none(), "no modal, no chooser to walk");
    }

    /// The diary opens under `L` and the arrows route to its scroll
    /// seat, not to a chooser.
    #[test]
    fn l_opens_the_diary_and_the_arrows_scroll_it() {
        let (mut monitor, mut state, tee) = world();

        assert!(matches!(
            handle_key(key(KeyCode::Char('L')), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        assert!(state.modal.as_ref().is_some_and(|kind| kind.is_logs()));

        handle_key(key(KeyCode::Up), &mut state, &mut monitor, &tee);
        assert!(
            state.modal.as_ref().is_some_and(|kind| kind.is_logs()),
            "the diary stays up — the arrow scrolled its seat"
        );
    }

    /// The config acknowledge (`a`) and refusal (`d`) are GLOBAL
    /// control verbs — the call is handed to the loop's control slot
    /// regardless of the world's state (nothing-pending refuses 409 in
    /// the daemon; the footer note speaks it). The future is never
    /// polled here — the assertion is the Flow, not the reply.
    #[test]
    fn a_and_d_are_the_config_verbs_control_calls() {
        let (mut monitor, mut state, tee) = world();

        assert!(matches!(
            handle_key(key(KeyCode::Char('a')), &mut state, &mut monitor, &tee),
            Flow::Control(_)
        ));
        state.control = Box::pin(std::future::pending());
        assert!(matches!(
            handle_key(key(KeyCode::Char('d')), &mut state, &mut monitor, &tee),
            Flow::Control(_)
        ));
    }

    /// THE CONFIG GATE: with the pending note up, EVERY keybind
    /// except `a`/`d` is swallowed — no verb, no modal, no freeze, no
    /// quit (`q` is a keybind; ctrl-c alone keeps the reflex) — and
    /// the note cannot be dismissed by any of them. The gate lifts
    /// only in the settle arms (not the keys' business).
    #[test]
    fn the_config_gate_swallows_every_keybind_but_a_and_d() {
        let (mut monitor, mut state, tee) = world();
        state.config_gate = true;
        state.note = Some(Note::new(
            "config change pending (abc) — a apply · d discard".to_string(),
            tokio::time::Instant::now(),
        ));

        // The verbs: swallowed.
        assert!(matches!(
            handle_key(key(KeyCode::Char('p')), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        assert!(matches!(
            handle_key(key(KeyCode::Char('r')), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        // The diary: swallowed (`L` never opens it under the gate).
        assert!(matches!(
            handle_key(key(KeyCode::Char('L')), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        assert!(state.modal.is_none(), "no modal rises under the gate");
        // `q` is a keybind — swallowed too.
        assert!(matches!(
            handle_key(key(KeyCode::Char('q')), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        // The note SURVIVED every swallow (it cannot be dismissed any
        // other way).
        assert!(
            state.note.is_some(),
            "the pending note stays up until a or d"
        );

        // The acknowledges: the ONLY keys that act.
        assert!(matches!(
            handle_key(key(KeyCode::Char('a')), &mut state, &mut monitor, &tee),
            Flow::Control(_)
        ));
        state.control = Box::pin(std::future::pending());
        assert!(matches!(
            handle_key(key(KeyCode::Char('d')), &mut state, &mut monitor, &tee),
            Flow::Control(_)
        ));
    }

    /// Ctrl-c keeps the reflex under the gate — the panicking-operator
    /// law holds in every state.
    #[test]
    fn ctrl_c_quits_even_under_the_config_gate() {
        let (mut monitor, mut state, tee) = world();
        state.config_gate = true;

        let mut ctrl_c = key(KeyCode::Char('c'));
        ctrl_c
            .modifiers
            .insert(crossterm::event::KeyModifiers::CONTROL);
        assert!(matches!(
            handle_key(ctrl_c, &mut state, &mut monitor, &tee),
            Flow::Quit
        ));
    }

    /// The config verbs stay verbs with a modal up? No — a modal owns
    /// the keyboard: `a` inside a modal is swallowed, never an apply.
    #[test]
    fn a_is_swallowed_while_a_modal_is_up() {
        let (mut monitor, mut state, tee) = world();
        state.modal = Some(Kind::logs(tee.clone()));

        assert!(matches!(
            handle_key(key(KeyCode::Char('a')), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        assert!(
            state.modal.as_ref().is_some_and(|kind| kind.is_logs()),
            "the diary stays up — the key was swallowed"
        );
    }

    /// The progress dialog: cursorless and seatless — Enter no-ops on
    /// it (it is not a chooser), the verb keys are swallowed while it
    /// is up (a modal owns the keyboard), and Esc alone closes it.
    #[test]
    fn the_progress_dialog_owns_the_keyboard_until_esc() {
        let (mut monitor, mut state, tee) = world();
        let (_sender, concluded) = tokio::sync::watch::channel(false);
        state.modal = Some(Kind::Progress(super::super::progress::Dialog::new(
            super::super::progress::ProgressSeed {
                verb: String::from("pin"),
                roots: vec![ProcessName::new("api")],
                concluded,
            },
            &crate::cli::glyphs::Glyphs::ASCII,
        )));

        // Enter no-ops — the dialog is not a chooser — and the modal
        // stays.
        assert!(matches!(
            handle_key(key(KeyCode::Enter), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        assert!(
            state.modal.as_ref().is_some_and(|kind| kind.is_progress()),
            "Enter never closed the dialog"
        );
        // The verb keys are swallowed: `r` inside the dialog is
        // swallowed, never a restart.
        assert!(matches!(
            handle_key(key(KeyCode::Char('r')), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        assert!(
            state.modal.as_ref().is_some_and(|kind| kind.is_progress()),
            "the dialog stays up — the key was swallowed"
        );
        // Esc closes it — the whole gesture, aborting nothing.
        assert!(matches!(
            handle_key(key(KeyCode::Esc), &mut state, &mut monitor, &tee),
            Flow::Continue
        ));
        assert!(state.modal.is_none(), "Esc closed the dialog");
    }
}
