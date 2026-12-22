use super::*;
use crate::entity::ProcessName;

fn open(text: &str, query: &str) -> Monitor {
    let name = ProcessName::new("monk");
    let mut monitor = Monitor::fixture(vec![], Some(name.clone()));
    monitor.attach_parser(&name);
    monitor.feed_chosen(text.as_bytes());
    monitor.search_key(KeyCode::Char('/')).unwrap();
    for c in query.chars() {
        monitor.search_key(KeyCode::Char(c)).unwrap();
    }
    monitor
}

fn row(w: &Window, y: u16) -> String {
    (0..w.cols())
        .map(|x| w.cell(y, x).unwrap().text())
        .collect()
}

#[test]
fn context_touching_and_gap_boundaries() {
    for distance in [6, 7, 8] {
        let hits = [0, distance].map(|r| Hit {
            start: (r, 0),
            end: (r, 1),
        });
        let list = sections(&hits, 12);
        assert_eq!(list.len(), if distance == 8 { 2 } else { 1 });
        assert_eq!(list[0].first, 0);
        assert_eq!(list.last().unwrap().end, distance + 4);
        if distance == 8 {
            assert_eq!(list[1].top, 7);
            assert_eq!(list[1].position, 3);
        }
    }
}

#[test]
fn context_from_history_with_full_width_rules_marks_and_hardcopy() {
    let text = (0..50)
        .map(|i| match i {
            5 => "\x1b[31;44mHit\x1b[7mHIT\x1b[0m hit".to_owned(),
            15 => "hit".to_owned(),
            _ => format!("row {i}"),
        })
        .collect::<Vec<_>>()
        .join("\r\n");
    let mut m = open(&text, "hit");
    let page = m.search.as_mut().unwrap();
    let grid = page.window(20, 12);
    for y in [0, 8] {
        assert_eq!(row(grid, y), "@@@ 44 ─────");
        assert!((0..12).all(|x| grid.cell(y, x).unwrap().fg() == Paint::Idx(6)));
    }
    assert_eq!(row(grid, 1), "row 2");
    assert_eq!(row(grid, 7), "row 8");
    assert_eq!(row(grid, 9), "");
    assert_eq!(row(grid, 10), "@@@ 34 ─────");
    for x in 0..3 {
        let c = grid.cell(4, x).unwrap();
        assert_eq!((c.fg(), c.bg()), (Paint::Idx(4), Paint::Idx(1)));
        assert!(!grid.cell(4, x + 3).unwrap().inverse());
        assert!(grid.cell(4, x + 7).unwrap().inverse());
    }
    let copy = page.hardcopy(20, 12);
    assert!(copy.contains("search hit · 4 matches"));
    assert!(copy.contains("\x1b[34;41mHit\x1b[31;44mHIT"));
    assert!(copy.contains("\x1b[7mhit"));
    assert_eq!(row(page.window(10, 2), 0), "@@");
}

#[test]
fn only_an_edit_or_resize_resets_the_list_and_escape_frees_the_copy() {
    let mut m = open(&"phrase\r\n".repeat(60), "");
    m.scroll_chosen(-3);
    let id = m.search.as_ref().unwrap().id;
    assert_eq!(m.search.as_ref().unwrap().offset, 0);
    m.feed_chosen(b"phrase\r\n");
    m.search_key(KeyCode::Char('p')).unwrap();
    m.search_key(KeyCode::Up).unwrap();
    m.search_key(KeyCode::Left).unwrap();
    m.search_key(KeyCode::Backspace).unwrap();
    assert_eq!(m.search.as_ref().unwrap().word().unwrap(), "60 matches ↑ 1");
    m.search_key(KeyCode::Right).unwrap();
    m.search_key(KeyCode::Char('x')).unwrap();
    assert_eq!(m.search.as_ref().unwrap().word().unwrap(), "0 matches");
    m.search_key(KeyCode::Backspace).unwrap();
    m.scroll_chosen(100);
    assert_eq!(m.search.as_ref().unwrap().offset, 40);
    m.search_key(KeyCode::Down).unwrap();
    assert_eq!(m.search.as_ref().unwrap().offset, 39);
    let page = m.search.as_mut().unwrap();
    page.resize(10, 4);
    assert_eq!(page.offset, 0);
    assert_eq!(page.sections[0].position, 120);
    assert_eq!(page.hits.len(), 60);
    m.search_key(KeyCode::Enter).unwrap();
    m.search_key(KeyCode::Char('/')).unwrap();
    m.search_key(KeyCode::Esc).unwrap();
    assert_eq!(m.search.as_ref().unwrap().id, id);
    m.search_key(KeyCode::Esc).unwrap();
    assert!(m.terminals.window(id, None).is_none());
    assert_eq!(m.chosen_offset(), 0);
}

#[test]
fn a_wrapped_hit_marks_both_rows_and_extends_context_from_its_end() {
    let mut m = open(
        "a\r\nb\r\nc\r\nd\r\nabcdError:\r\ne\r\nf\r\ng\r\nh",
        "error",
    );
    let page = m.search.as_mut().unwrap();
    page.resize(10, 6);
    let w = page.window(11, 6);
    assert_eq!(row(w, 1), "b");
    assert_eq!(row(w, 8), "g");
    assert!(!w.cell(4, 3).unwrap().inverse());
    assert!(w.cell(4, 4).unwrap().inverse());
    assert!(w.cell(5, 2).unwrap().inverse());
    assert!(!w.cell(5, 3).unwrap().inverse());
}
