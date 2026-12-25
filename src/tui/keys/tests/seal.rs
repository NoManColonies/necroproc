use super::*;

#[test]
fn seal_click_obeys_platform_and_window_gates() {
    let (mut monitor, mut state, mut md, mut dd) = world();
    state.seal_hit = Some(ratatui::layout::Rect::new(55, 23, 17, 1));
    let mut click = |state: &mut Session, column| {
        let event = MouseEvent {
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column,
            row: 23,
            modifiers: KeyModifiers::NONE,
        };
        matches!(
            handle_mouse(event, state, &mut monitor, &mut md, &mut dd),
            Flow::Control(_)
        )
    };
    for sealed in [false, true] {
        state.sealed = sealed;
        for x in [56, 63] {
            assert_eq!(click(&mut state, x), cfg!(target_os = "macos"));
        }
    }
    assert!(!click(&mut state, 72));
    state.config_gate = true;
    assert!(!click(&mut state, 56));
    state.config_gate = false;
    state.modal = Kind::processes(&[summary("api", State::Alive)], None);
    assert!(state.modal.is_some());
    assert!(!click(&mut state, 56));
    state.modal = None;
    crate::tui::shutdown::rise(
        Box::pin(std::future::pending()),
        &mut state,
        &crate::cli::glyphs::Glyphs::ASCII,
    );
    assert!(!click(&mut state, 56));
}

#[test]
fn seal_receipts_respect_newer_events_and_pending_notes() {
    let (_, mut state, _, _) = world();
    state.seal_pending = true;
    state.seal_receipt(Some("abc".into()));
    assert!(state.sealed);
    assert_eq!(
        state.note.as_ref().unwrap().visible(100),
        "config sealed (digest abc)"
    );
    state.seal_pending = true;
    state.seal_receipt(None);
    assert!(!state.sealed);
    assert_eq!(state.note.as_ref().unwrap().visible(100), "config unsealed");
    state.seal_pending = true;
    state.seal_event(true);
    state.seal_event(false);
    state.seal_receipt(Some("abc".into()));
    assert!(!state.sealed);
    state.config_gate = true;
    state.note = Some(Note::new("pending".into(), tokio::time::Instant::now()));
    state.seal_receipt(None);
    assert_eq!(state.note.as_ref().unwrap().visible(100), "pending");
}
