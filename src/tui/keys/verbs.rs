//! The modal dispatch: the ENTER path's verb mapping — the confirm
//! glass's actions, the choosers' payloads, and the verb menu's
//! items — lifted beside the keymap so the
//! quiet laws and the tab splits stay testable without a terminal.
//! [`crate::tui::keys`] raises the glasses; this maps their choices
//! to the wire.

use super::ConfirmAction;
use super::DashboardDriver;
use super::Flow;
use super::Kind;
use super::MenuVerb;
use super::Monitor;
use super::MonitorDriver;
use super::Payload;
use super::Session;
use super::Settled;
use super::Tab;

/// THE CHOOSERS' DISPATCH — Enter's path at the cursor, the mouse's
/// row-click path at the clicked row (the cursor seats there first).
/// The modal is TAKEN before the call: every choice closes the glass
/// behind it. The dropdown selects and opens its pane; the picker
/// pins the preset on the chosen process; the menu fires its verb —
/// quietly (the tree above speaks the walk), the pane-opening `view
/// output` the one loud exception.
pub(in crate::tui) fn dispatch_modal(
    kind: Kind,
    state: &mut Session,
    monitor: &mut Monitor,
    _monitor_driver: &mut MonitorDriver,
    _dashboard_driver: &mut DashboardDriver,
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
            // THE GOODBYE: the wire goes out AND the page rises — the
            // loop's install arms hand the flow to [`shutdown::rise`]
            // (the bare windows take the wire plain).
            ConfirmAction::Shutdown => Flow::Shutdown(monitor.shutdown_daemon()),
            ConfirmAction::RestartDaemon => {
                // THE VERSION DIALOG'S RESTART: the shutdown wire is
                // the remedy's first half — the session's mark turns
                // the settle into the window's Restart ending (the
                // boot re-runs above the loop; the fresh summon
                // launches `current_exe`, the upgraded binary, so the
                // re-init lands matched) instead of the goodbye. The
                // goodbye page rises with it — the same lockdown
                // glass while the daemon settles.
                state.restarting = true;
                Flow::Shutdown(monitor.shutdown_daemon())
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
                // THE LOG PAGE OWNS NO ROWS: no quiet view exists —
                // the loud dialog speaks the walk. The setting page
                // the same: no rows to throb.
                Tab::Logs => Flow::Control(monitor.pin_process(name, None)),
                Tab::Setting => Flow::Control(monitor.pin_process(name, None)),
            },
            ConfirmAction::Unpin(name) => {
                let unpinning = monitor.unpin_process(name);
                let call = Box::pin(async move { unpinning.await.map(Settled::Unpinned) });
                match state.active {
                    Tab::Dashboard => Flow::Quiet(call),
                    Tab::Monitor => Flow::Control(call),
                    Tab::Logs => Flow::Control(call),
                    Tab::Setting => Flow::Control(call),
                }
            }
            ConfirmAction::Restart(name) => match state.active {
                Tab::Dashboard => Flow::Quiet(monitor.restart_process(name)),
                Tab::Monitor => Flow::Control(monitor.restart_process(name)),
                Tab::Logs => Flow::Control(monitor.restart_process(name)),
                Tab::Setting => Flow::Control(monitor.restart_process(name)),
            },
            // THE SIDEBAR'S QUICK VERBS: the glass asked (like every
            // control verb); the confirm walks QUIETLY — the dashboard
            // is the quiet law's page, no progress dialog (the rows
            // speak the walk). No screen split: the sidebar only ever
            // stands on the dashboard, the glass cannot be raised
            // anywhere else.
            ConfirmAction::PinCategory(category) => Flow::Quiet(monitor.pin_category(category)),
            ConfirmAction::UnpinCategory(category) => {
                let unpinning = monitor.unpin_category(category);
                Flow::Quiet(Box::pin(
                    async move { unpinning.await.map(Settled::Unpinned) },
                ))
            }
            ConfirmAction::Revive => match state.active {
                // THE QUIET LAW: on the dashboard the tree half IS
                // the progress view — the same walk, no dialog.
                Tab::Dashboard => Flow::Quiet(monitor.revive()),
                Tab::Monitor => Flow::Control(monitor.revive()),
                // The batch rite from the log page: loud — no rows
                // exist there to throb. The setting page the same.
                Tab::Logs => Flow::Control(monitor.revive()),
                Tab::Setting => Flow::Control(monitor.revive()),
            },
            ConfirmAction::Migrate { path, body } => {
                // THE MIGRATION'S WRITE: the glass carried the exact
                // bytes (the snapshot law — rendered at the boot
                // stage from the yaml's live values), the confirm
                // puts them at the resolved path. The write touches
                // the toml only — the yaml keeps its dead weight,
                // byte for byte. This boot continues uninterrupted
                // (the values are identical, nothing visibly
                // changes); the ring carries the receipt (or the
                // refusal — a cosmetic write never fails a window,
                // and the offer stands until the file exists).
                // THE EAR'S GUARD: the file may have appeared since
                // the glass rose (a hand-made file the live ear
                // already applied) — the snapshot never clobbers a
                // file that stands.
                if path.exists() {
                    tracing::info!(
                        target: crate::tui::LOG_TARGET,
                        "the settings file already stands — the migration keeps its bytes"
                    );
                } else {
                    match std::fs::write(&path, &body) {
                        Ok(()) => tracing::info!(
                            target: crate::tui::LOG_TARGET,
                            "the settings migrate to {}",
                            path.display()
                        ),
                        Err(error) => tracing::warn!(
                            target: crate::tui::LOG_TARGET,
                            "the settings' migration refuses: {error}"
                        ),
                    }
                }
                Flow::Continue
            }
            ConfirmAction::SaveSetting { path, body } => {
                // THE SAVE'S WRITE: the glass carried the exact bytes
                // (the snapshot law — the draft serialized whole at
                // open), the confirm puts them at the resolved path.
                // THE PAGE'S WHOLE ACT: the write lands, and 148's
                // ear takes the rest (the theme, the glyphs, the ring
                // re-seat from the file's settle — the page never
                // applies a field itself; the file is the only
                // landing). An overwrite IS the save's meaning — no
                // exists-guard here, the migration's twin's one
                // difference. The verdict rides the ring (a cosmetic
                // write never fails a window).
                match std::fs::write(&path, &body) {
                    Ok(()) => tracing::info!(
                        target: crate::tui::LOG_TARGET,
                        "the settings save to {}",
                        path.display()
                    ),
                    Err(error) => tracing::warn!(
                        target: crate::tui::LOG_TARGET,
                        "the settings' save refuses: {error}"
                    ),
                }
                Flow::Continue
            }
            ConfirmAction::ResetSetting => {
                // THE RESET'S ACT: the draft restores to the
                // vocabulary's own defaults — the file and the
                // session untouched (the reset is ink to ink; the
                // save, when it comes, writes the defaults whole).
                state.setting.reset();
                Flow::Continue
            }
        };
    }
    match kind.selected(&monitor.summaries) {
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
                // The log page owns no rows — the chooser cannot
                // raise there; the loud arm is the honest safety. The
                // setting page the same.
                Tab::Logs => Flow::Control(monitor.pin_process(name, Some(preset))),
                Tab::Setting => Flow::Control(monitor.pin_process(name, Some(preset))),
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
                    super::switch_tab(state, monitor, Tab::Monitor);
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
