//! The version dialog — the boot-time mismatch's confirm glass. The
//! constructor (the fact as title, the rows `restart` / `cancel`,
//! cursor born on cancel) is the seat tests'; these pins walk the
//! DISPATCH: cancel ignores the warning (no wire, no mark), restart
//! marks the session and fires the shutdown wire — the remedy's first
//! half (the boot re-runs above the loop at the settle).

use crossterm::event::KeyCode;

use super::*;
use crate::rpc::version_verdict;

/// THE VERSION DIALOG'S TWO CHOICES: born on cancel (the warning's
/// ignore is the safe default), Enter on cancel closes the glass and
/// fires NOTHING (no mark — the session proceeds as-is); the walk up
/// plus Enter fires the shutdown wire UNDER THE MARK — the settle's
/// restart route is armed.
#[test]
fn the_version_dialog_maps_both_choices() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    // The glass opens on the DIVERGED verdict: the fact as title, the
    // cursor born on cancel.
    let verdict = version_verdict(env!("CARGO_PKG_VERSION"), Some("0.9.0"));
    state.modal = Some(Kind::version_mismatch(&verdict));
    let Some(Kind::Confirm {
        action,
        cursor,
        title,
        ..
    }) = state.modal.as_ref()
    else {
        panic!("the version dialog holds");
    };
    assert_eq!(*action, ConfirmAction::RestartDaemon);
    assert_eq!(*cursor, 1, "born on cancel — the ignore is the default");
    assert!(
        title.contains("version mismatch") && title.contains("0.9.0"),
        "the fact names the daemon's version: {title:?}"
    );

    // ENTER ON CANCEL: the glass closes, no wire, no mark — the
    // session proceeds as-is.
    let flow = handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        matches!(flow, Flow::Continue),
        "cancel closes without a wire"
    );
    assert!(state.modal.is_none(), "the glass closed behind the choice");
    assert!(!state.restarting, "cancel ignores the warning");

    // THE RESTART: the walk up off the born cursor plus the Enter —
    // the shutdown wire fires and the mark arms the settle's restart
    // route.
    let verdict = version_verdict(env!("CARGO_PKG_VERSION"), Some("0.9.0"));
    state.modal = Some(Kind::version_mismatch(&verdict));
    let flow = fire_confirm(
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    assert!(
        matches!(flow, Flow::Shutdown(_)),
        "the restart fires the goodbye's wire"
    );
    assert!(state.modal.is_none(), "the glass closed behind the verb");
    assert!(state.restarting, "the settle's restart route is armed");
}

/// THE UNKNOWN FACE: a daemon older than the check names no version —
/// the title says so (UNKNOWN), the same two choices ride.
#[test]
fn the_unknown_version_dialog_says_so() {
    let verdict = version_verdict(env!("CARGO_PKG_VERSION"), None);
    let kind = Kind::version_mismatch(&verdict);
    let Kind::Confirm { action, title, .. } = &kind else {
        panic!("the constructor builds a confirm");
    };
    assert_eq!(*action, ConfirmAction::RestartDaemon);
    assert!(title.contains("unknown"), "the unknown fact: {title:?}");
}
