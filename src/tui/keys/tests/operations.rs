//! The operation summary's keybind tests: `o` opens the registry's
//! glass seeded from the session's mirror, the EMPTY registry
//! refuses with the footer note, a modal up swallows the key, and
//! Enter no-ops on the summary (it is not a chooser).

use crossterm::event::KeyCode;

use super::Flow;
use super::handle_key;
use super::key;
use super::world;
use crate::tui::modal::Kind;
use crate::wire::OperationView;

/// A registry entry over `api` — the mirror fixture's stand-in.
fn view(id: u64) -> OperationView {
    serde_json::from_str(&format!(
        r#"{{"id":{id},"kind":"restart","targets":[{{"name":"api","preset":null}}],"stage":null,"registered_at":"2026-01-01T00:00:00Z"}}"#
    ))
    .expect("the fixture decodes")
}

/// `o` OPENS THE REGISTRY'S GLASS: with the mirror holding entries,
/// the dispatch raises the operation summary — the sections seeded
/// from the mirror alone (the flush law's other face — no frozen
/// history rides an open).
#[test]
fn o_opens_the_summary_seeded_from_the_mirror() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.operations = vec![view(1), view(2)];

    let flow = handle_key(
        key(KeyCode::Char('o')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );

    assert!(matches!(flow, Flow::Continue));
    assert!(
        matches!(state.modal, Some(Kind::Operations(_))),
        "the glass rises"
    );
}

/// THE EMPTY REGISTRY REFUSES: no entries in flight, `o` raises
/// nothing — the footer note speaks the refusal (the does-nothing
/// face) and the glass stays down.
#[test]
fn o_on_an_empty_registry_refuses_with_the_footer_note() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();

    let flow = handle_key(
        key(KeyCode::Char('o')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );

    assert!(matches!(flow, Flow::Continue));
    assert!(state.modal.is_none(), "no glass over an empty registry");
    let note = state.note.as_ref().expect("the refusal speaks");
    assert!(
        note.visible(state.cols.saturating_sub(2) as usize)
            .contains("no operations in flight"),
        "the does-nothing prose rides the footer"
    );
}

/// A MODAL OWNS THE KEYBOARD: with the dropdown up, `o` is swallowed
/// — the other toggle keys' own law; the summary is Esc's to close.
#[test]
fn o_is_swallowed_while_a_modal_is_up() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.operations = vec![view(1)];
    state.modal = Some(Kind::logs(tee.clone()));

    let flow = handle_key(
        key(KeyCode::Char('o')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );

    assert!(matches!(flow, Flow::Continue));
    assert!(
        matches!(state.modal, Some(Kind::Logs(_))),
        "the diary stands; the key was swallowed"
    );
}

/// ENTER NO-OPS ON THE SUMMARY: it is not a chooser — the cursorless
/// dialog's own law — the glass stays up, nothing dispatches.
#[test]
fn enter_no_ops_on_the_summary() {
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.operations = vec![view(1)];
    state.modal = Some(Kind::Operations(
        super::super::super::operations::Summary::seed(&state.operations, monitor.glyphs),
    ));

    let flow = handle_key(
        key(KeyCode::Enter),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );

    assert!(matches!(flow, Flow::Continue));
    assert!(
        matches!(state.modal, Some(Kind::Operations(_))),
        "the glass stays; Enter dispatched nothing"
    );
}

/// ARROWS, `j`/`k`, AND MOUSE WHEEL SCROLL BOTH `Operations` AND
/// `Progress`: Down / `j` / ScrollDown advance `scroll`, Up / `k` /
/// ScrollUp step back toward 0 (floored at 0).
#[test]
fn arrows_and_wheel_scroll_operations_and_progress_dialogs() {
    use crossterm::event::KeyModifiers;
    use crossterm::event::MouseEvent;
    use crossterm::event::MouseEventKind;

    let wheel = |up: bool| MouseEvent {
        kind: if up {
            MouseEventKind::ScrollUp
        } else {
            MouseEventKind::ScrollDown
        },
        column: 20,
        row: 10,
        modifiers: KeyModifiers::NONE,
    };

    // OPERATIONS: arrows + j/k + wheel.
    let (mut monitor, mut state, tee, mut monitor_driver, mut dashboard_driver) = world();
    state.operations = vec![view(1)];
    state.modal = Some(Kind::Operations(
        super::super::super::operations::Summary::seed(&state.operations, monitor.glyphs),
    ));

    let _ = handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let _ = handle_key(
        key(KeyCode::Char('j')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Some(Kind::Operations(summary)) = state.modal.as_ref() else {
        panic!("operations modal up");
    };
    assert_eq!(summary.scroll, 2, "Down and j each advance by 1");

    let _ = handle_key(
        key(KeyCode::Char('k')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Some(Kind::Operations(summary)) = state.modal.as_ref() else {
        panic!("operations modal up");
    };
    assert_eq!(summary.scroll, 1, "k stepped back once");

    let _ = super::handle_mouse(
        wheel(false),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Some(Kind::Operations(summary)) = state.modal.as_ref() else {
        panic!("operations modal up");
    };
    assert_eq!(summary.scroll, 4, "wheel down advanced by 3");

    let _ = super::handle_mouse(
        wheel(true),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let _ = handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Some(Kind::Operations(summary)) = state.modal.as_ref() else {
        panic!("operations modal up");
    };
    assert_eq!(summary.scroll, 0, "wheel up + Up returned to 0");

    // PROGRESS: arrows + j/k + wheel.
    state.modal = Some(Kind::Progress(super::super::super::progress::Dialog::new(
        super::super::super::progress::ProgressSeed {
            verb: String::from("pin"),
            roots: vec![crate::entity::ProcessName::new("api")],
            concluded: tokio::sync::watch::channel(None).1,
        },
        &crate::cli::glyphs::Glyphs::ASCII,
    )));

    let _ = handle_key(
        key(KeyCode::Down),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let _ = handle_key(
        key(KeyCode::Char('j')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Some(Kind::Progress(dialog)) = state.modal.as_ref() else {
        panic!("progress modal up");
    };
    assert_eq!(dialog.scroll, 2, "Down and j each advance progress by 1");

    let _ = handle_key(
        key(KeyCode::Char('k')),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Some(Kind::Progress(dialog)) = state.modal.as_ref() else {
        panic!("progress modal up");
    };
    assert_eq!(dialog.scroll, 1, "k stepped progress back by 1");

    let _ = super::handle_mouse(
        wheel(false),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Some(Kind::Progress(dialog)) = state.modal.as_ref() else {
        panic!("progress modal up");
    };
    assert_eq!(dialog.scroll, 4, "wheel down advanced progress by 3");

    let _ = super::handle_mouse(
        wheel(true),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let _ = handle_key(
        key(KeyCode::Up),
        &mut state,
        &mut monitor,
        &mut monitor_driver,
        &mut dashboard_driver,
        &tee,
    );
    let Some(Kind::Progress(dialog)) = state.modal.as_ref() else {
        panic!("progress modal up");
    };
    assert_eq!(dialog.scroll, 0, "wheel up + Up returned to 0");
}
