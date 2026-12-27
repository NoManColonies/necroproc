use super::super::glass::Scrollbar;
use super::super::glass::paint_scrollbar;
use super::*;
use crate::tui::theme;
use ratatui::layout::Rect;

#[test]
fn proportional_thumb_rounds_and_reaches_both_corners() {
    let glass = Rect::new(7, 8, 30, 20);
    for total in [0, 17, 18] {
        assert!(Scrollbar::new(glass, total, 0).is_none());
    }
    let start = Scrollbar::new(glass, 36, 0).unwrap();
    assert_eq!((start.head, start.len), (8, 10));
    let mid = Scrollbar::new(glass, 36, 9).unwrap();
    assert_eq!(mid.head, 13);
    assert_eq!(mid.offset(8, 16, 3), 9);
    assert_eq!(mid.offset(8, 0, 3), 0);
    assert_eq!(mid.offset(8, 99, 3), 18);
    let end = Scrollbar::new(glass, 36, usize::MAX).unwrap();
    assert_eq!(end.head + end.len, glass.bottom());
    assert_eq!(Scrollbar::new(glass, 25, 0).unwrap().len, 14);
    assert_eq!(Scrollbar::new(glass, 10000, 0).unwrap().len, 1);
}

#[test]
fn filtered_dropdown_retires_the_thumb_and_confirms_never_get_one() {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let summaries: Vec<_> = (0..24)
        .map(|i| summary(&format!("svc-{i}"), State::Idle))
        .collect();
    let mut kind = Kind::processes(&summaries, None).unwrap();
    let rows = rows_of_in(&mut kind, &summaries, &mut terminal);
    assert!(rows.iter().any(|r| r.contains('\u{2512}')));
    let Kind::Processes { search, .. } = &mut kind else {
        unreachable!()
    };
    search.open();
    search.push('9');
    let rows = rows_of_in(&mut kind, &summaries, &mut terminal);
    assert!(
        rows.iter()
            .all(|r| !r.contains(['\u{2512}', '\u{2503}', '\u{251a}']))
    );

    let mut tiny = Terminal::new(TestBackend::new(80, 3)).unwrap();
    let mut confirm = Kind::confirm("quit?", ConfirmAction::Shutdown);
    let rows = rows_of(&mut confirm, &mut tiny);
    assert!(rows[0].contains('\u{2556}'));
    assert!(rows[2].contains('\u{255c}'));
}

#[test]
fn picker_thumb_keeps_the_panel_and_leaves_fitting_glass_untouched() {
    let mut terminal = Terminal::new(TestBackend::new(80, 40)).unwrap();
    let presets: Vec<_> = (0..36).map(|i| preset_item(format!("p{i}"))).collect();
    let mut kind = Kind::presets(&presets, None, &ProcessName::new("api"), None).unwrap();
    rows_of(&mut kind, &mut terminal);
    let glass = *kind.modal_glass().unwrap();
    let x = glass.right() - 1;
    let buf = terminal.backend().buffer();
    for i in 0..10 {
        let cell = &buf[(x, glass.y + i)];
        assert_eq!(cell.symbol(), if i == 0 { "\u{2512}" } else { "\u{2503}" });
        assert_eq!((cell.fg, cell.bg), (theme::brand(), theme::panel()));
        assert!(!cell.modifier.contains(Modifier::DIM));
    }
    assert_eq!(buf[(x, glass.y + 10)].symbol(), "\u{2551}");
    kind.scroll_window(18, &[]);
    rows_of(&mut kind, &mut terminal);
    let buf = terminal.backend().buffer();
    assert_eq!(buf[(x, glass.bottom() - 1)].symbol(), "\u{251a}");
    assert_eq!(buf[(x, glass.y)].symbol(), "\u{2556}");
    let mut fitting = Kind::presets(&presets[..2], None, &ProcessName::new("api"), None).unwrap();
    rows_of(&mut fitting, &mut terminal);
    let buf = terminal.backend().buffer();
    let mut copy = buf.clone();
    paint_scrollbar(&mut copy, *fitting.modal_glass().unwrap(), 2, 0);
    assert_eq!(&copy, buf);
}
