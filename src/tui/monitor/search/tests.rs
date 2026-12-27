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

fn capture(hits: &[usize]) -> Monitor {
    let text = (0..50)
        .map(|i| {
            if hits.contains(&i) {
                format!("hit {i}")
            } else {
                format!("row {i}")
            }
        })
        .collect::<Vec<_>>()
        .join("\r\n");
    let mut m = open(&text, "hit");
    m.search.as_mut().unwrap().body = Rect::new(2, 3, 12, 24);
    m
}

#[test]
fn opening_and_closing_grow_independently_and_anchor_when_scrolled() {
    let mut m = capture(&[10]);
    let p = m.search.as_mut().unwrap();
    p.window(10, 12);
    let opening = Position::new(13, 3);
    let closing = Position::new(2, 11);
    for pos in [
        Position::new(1, 3),
        Position::new(14, 3),
        Position::new(2, 4),
        Position::new(2, 12),
    ] {
        assert!(!p.expand(pos));
    }
    for offset in [3, 6, 7] {
        assert!(p.expand(opening));
        if offset < 7 {
            assert_eq!(
                row(p.window(10, 12), 0),
                format!("@@@ {} ─────", 42 + offset)
            );
        }
        assert_eq!(
            (p.offset, p.sections[0].first, p.sections[0].end),
            (offset, 7 - offset, 14)
        );
    }
    assert_eq!(row(p.window(10, 12), 0), "@@@ end ────");
    assert!(!p.expand(opening));
    p.scroll(-7);
    for end in [17, 20] {
        assert!(p.expand(closing));
        assert_eq!(
            (p.offset, p.sections[0].first, p.sections[0].end),
            (0, 0, end)
        );
        assert_eq!(row(p.window(10, 12), 7), format!("row {}", end - 1));
        assert_eq!(row(p.window(10, 12), 8), format!("@@@ {} ─────", 50 - end));
    }
}

#[test]
fn spent_rules_start_inert_and_partial_growth_reaches_the_floor() {
    let mut m = capture(&[0, 44]);
    let p = m.search.as_mut().unwrap();
    assert_eq!(row(p.window(24, 12), 0), "@@@ end ────");
    assert!(!p.expand(Position::new(2, 3)));
    assert!(p.expand(Position::new(2, 18)));
    assert_eq!(row(p.window(24, 12), 16), "row 49");
    assert_eq!(row(p.window(24, 12), 17), "@@@ end ────");
    assert!(!p.expand(Position::new(2, 20)));
    let mut m = capture(&[49]);
    let p = m.search.as_mut().unwrap();
    assert_eq!(row(p.window(24, 12), 5), "@@@ end ────");
    assert!(!p.expand(Position::new(2, 8)));
}

#[test]
fn collisions_from_either_side_keep_both_outer_positions() {
    for y in [8, 10] {
        let mut m = capture(&[10, 18, 40]);
        let p = m.search.as_mut().unwrap();
        p.window(30, 12);
        assert!(p.expand(Position::new(2, 3 + y)));
        assert_eq!(p.sections.len(), 2);
        assert_eq!(
            (p.sections[0].first, p.sections[0].end, p.sections[1].top),
            (7, 22, 18)
        );
        let grid = p.window(30, 12);
        assert_eq!(row(grid, 0), "@@@ 42 ─────");
        assert_eq!(row(grid, 8), "row 14");
        assert_eq!(row(grid, 16), "@@@ 28 ─────");
        assert_eq!(row(grid, 18), "@@@ 12 ─────");
    }
}

#[test]
fn edit_resize_and_switch_discard_growth() {
    let mut m = capture(&[10]);
    let pos = Position::new(2, 3);
    assert!(m.search.as_mut().unwrap().expand(pos));
    m.search_key(KeyCode::Backspace).unwrap();
    let p = m.search.as_mut().unwrap();
    assert_eq!(p.sections[0].first, 7);
    assert!(p.expand(pos));
    p.resize(20, 80);
    assert_eq!(p.sections[0].first, 7);
    assert!(p.expand(pos));
    let other = ProcessName::new("other");
    m.attach_parser(&other);
    m.switch_to(&other);
    assert!(m.search.is_none());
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
            assert_eq!(list[1].first, 5);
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
    for (y, position) in [(0, 47), (8, 41)] {
        assert_eq!(row(grid, y), format!("@@@ {position} ─────"));
    }
    assert_eq!(row(grid, 1), "row 2");
    assert_eq!(row(grid, 7), "row 8");
    assert_eq!(row(grid, 9), "");
    assert_eq!(row(grid, 10), "@@@ 37 ─────");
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
fn numbered_and_end_rules_stay_dim_across_the_grid_and_hardcopy() {
    let mut m = capture(&[49]);
    let page = m.search.as_mut().unwrap();
    let grid = page.window(10, 12);
    for (y, text) in [(0, "@@@ 3 ──────"), (5, "@@@ end ────")] {
        assert_eq!(row(grid, y), text);
        for x in 0..grid.cols() {
            let cell = grid.cell(y, x).unwrap();
            assert_eq!((cell.fg(), cell.bg()), (Paint::Default, Paint::Default));
            assert!(cell.dim() && !cell.bold());
        }
    }
    let copy = page.hardcopy(10, 12);
    assert!(copy.contains("\x1b[2m@@@ 3 ──────"), "{copy:?}");
    assert!(copy.contains("\x1b[2m@@@ end ────"), "{copy:?}");
    assert!(!copy.contains("\x1b[36m"));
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
    assert_eq!(page.total() - 1 - page.hits[0].start.0, 120);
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
