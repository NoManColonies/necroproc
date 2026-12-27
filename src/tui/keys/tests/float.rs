use std::io::Write as _;
use std::time::Duration;

use crossterm::event::MouseButton::Left;
use crossterm::event::MouseButton::Right;
use crossterm::event::MouseEventKind::Down;
use crossterm::event::MouseEventKind::Drag;
use crossterm::event::MouseEventKind::Moved;
use crossterm::event::MouseEventKind::ScrollDown;
use crossterm::event::MouseEventKind::Up;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;
use tokio::time::Instant;
use tokio::time::advance;
use tracing_subscriber::fmt::MakeWriter as _;

use super::*;
use crate::tui::theme;
use crate::tui::view::draw;
use crate::util::logging::RingTee;

struct Rig {
    monitor: Monitor,
    state: Session,
    driver: MonitorDriver,
    dash: DashboardDriver,
    terminal: Terminal<TestBackend>,
}

impl Rig {
    fn new(tab: Tab) -> Self {
        let (monitor, mut state, driver, dash) = world();
        state.active = tab;
        Self {
            monitor,
            state,
            driver,
            dash,
            terminal: Terminal::new(TestBackend::new(80, 24)).unwrap(),
        }
    }

    fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
        handle_mouse(
            MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            },
            &mut self.state,
            &mut self.monitor,
            &mut self.driver,
            &mut self.dash,
        );
    }

    fn frame(&mut self) -> Buffer {
        draw(
            &mut self.terminal,
            &mut self.monitor,
            &mut self.dash,
            &mut self.state,
        )
        .unwrap();
        self.terminal.backend().buffer().clone()
    }
}

#[tokio::test(start_paused = true)]
async fn the_clock_belongs_to_the_last_mouse_event_inside_an_overflowing_body() {
    let mut r = Rig::new(Tab::Logs);
    let tee = RingTee::new(100);
    r.state.logs = crate::tui::logs::LogPage::new(tee.clone());
    r.frame();
    r.mouse(Moved, 20, 8);
    assert_eq!(r.state.floating.deadline(), None);
    for i in 0..40 {
        writeln!(tee.make_writer(), "{i:02} {}", "x".repeat(78)).unwrap();
    }
    let plain = r.frame();
    r.mouse(Moved, 20, 3);
    assert_eq!(r.state.floating.deadline(), None);
    r.mouse(Moved, 20, 8);
    let at = Instant::now() + Duration::from_secs(2);
    assert_eq!(r.state.floating.deadline(), Some(at));
    let painted = r.frame();
    for y in 0..24 {
        for x in 0..80 {
            let cell = &painted[(x, y)];
            if cell.symbol() == "┃" {
                assert_eq!(x, 79);
                assert_eq!(cell.fg, theme::brand());
                assert!(!cell.modifier.contains(Modifier::DIM));
                assert_eq!(cell.bg, plain[(x, y)].bg);
            } else {
                assert_eq!(cell, &plain[(x, y)]);
            }
        }
    }
    assert_eq!(painted[(79, 21)].symbol(), "┃");
    advance(Duration::from_secs(1)).await;
    r.mouse(Moved, 79, 23);
    r.state.logs.key(KeyCode::PageUp);
    assert_ne!(r.frame()[(79, 21)].symbol(), "┃");
    assert_eq!(r.state.floating.deadline(), Some(at));
    crate::tui::float::wait(r.state.floating.deadline()).await;
    assert_eq!(Instant::now(), at);
    assert!(r.frame().content.iter().all(|c| c.symbol() != "┃"));
    r.state.logs.key(KeyCode::End);
    assert_eq!(r.frame(), plain);
    assert_eq!(r.state.floating.deadline(), None);
    r.mouse(Moved, 40, 10);
    r.mouse(Down(Left), 79, 21);
    advance(Duration::from_secs(4)).await;
    assert_eq!(r.state.floating.deadline(), None);
    assert_eq!(r.frame()[(79, 21)].symbol(), "┃");
    r.mouse(Drag(Left), 0, 0);
    assert_eq!(r.state.logs.offset(), r.state.logs.track.limit());
    r.mouse(Up(Left), 0, 0);
    assert_eq!(
        r.state.floating.deadline(),
        Some(Instant::now() + Duration::from_secs(2))
    );
    r.mouse(Drag(Left), 79, 21);
    assert_ne!(r.state.logs.offset(), 0);
}

#[test]
fn a_resize_repositions_the_thumb_without_renewing_its_deadline() {
    let mut r = Rig::new(Tab::Dashboard);
    r.monitor.summaries = (0..30)
        .map(|i| summary(&format!("p{i}"), State::Idle))
        .collect();
    r.frame();
    let area = r.dash.tracks.table.area;
    r.mouse(Moved, area.x, area.y);
    let at = r.state.floating.deadline().unwrap();
    r.terminal = Terminal::new(TestBackend::new(100, 16)).unwrap();
    let mut buf = r.frame();
    let y = r.dash.tracks.table.area.y;
    assert_eq!(buf[(99, y)].symbol(), "┃");
    assert_eq!(r.state.floating.deadline(), Some(at));
    // A wide final character occupies both cells. Its lead must
    // yield too or ratatui skips the thumb's column in the diff.
    buf[(98, y)].set_symbol("界");
    buf[(99, y)].modifier.insert(Modifier::DIM);
    r.state.paint_float(&mut buf, &r.dash, &r.monitor);
    assert_eq!(buf[(98, y)].symbol(), " ");
    assert_eq!(buf[(99, y)].symbol(), "┃");
    assert!(!buf[(99, y)].modifier.contains(Modifier::DIM));
    r.terminal = Terminal::new(TestBackend::new(100, 90)).unwrap();
    assert!(r.frame().content.iter().all(|c| c.symbol() != "┃"));
    assert_eq!(r.state.floating.deadline(), None);
}

#[test]
fn table_grab_yields_no_row_and_moving_between_bodies_shows_only_one_thumb() {
    let mut r = Rig::new(Tab::Dashboard);
    r.terminal = Terminal::new(TestBackend::new(80, 42)).unwrap();
    r.monitor.summaries = (0..30)
        .map(|i| summary(&format!("app{i}"), State::Alive))
        .collect();
    r.dash.table_selected = Some(4);
    r.frame();
    let table = r.dash.tracks.table;
    let x = table.area.right() - 1;
    let y = table.area.y;
    assert!(table.limit() > 0);
    r.mouse(Moved, x, y);
    assert_eq!(r.frame()[(x, y)].symbol(), "┃");
    r.mouse(Down(Right), x, y);
    assert!(r.state.modal.is_none());
    r.mouse(Down(Left), x, y);
    r.mouse(Drag(Left), 0, 41);
    assert_eq!(r.dash.table_scroll, table.limit());
    assert_eq!(r.dash.table_selected, Some(4));
    r.mouse(Up(Left), 0, 41);
    r.frame();
    r.mouse(Down(Left), x - 1, y);
    assert_eq!(r.dash.table_selected, Some(table.limit()));
    let tree = r.dash.tracks.tree;
    assert!(tree.limit() > 0);
    r.mouse(ScrollDown, 10, 4);
    let buf = r.frame();
    let edge = tree.area.right() - 1;
    let head = (tree.area.y..tree.area.bottom())
        .find(|&y| buf[(edge, y)].symbol() == "┃")
        .unwrap();
    assert_ne!(buf[(x, table.area.bottom() - 1)].symbol(), "┃");
    r.mouse(Down(Left), edge, head);
    r.mouse(Drag(Left), edge, 23);
    assert_eq!(r.dash.tree_scroll, tree.limit());
}

#[test]
fn sidebar_drag_leaves_the_category_and_focus_in_place() {
    let mut r = Rig::new(Tab::Dashboard);
    r.terminal = Terminal::new(TestBackend::new(160, 18)).unwrap();
    r.dash.focus = Half::Tree;
    r.dash.categories = (0..40)
        .map(|i| crate::wire::CategorySummary {
            name: crate::entity::CategoryName::new(format!("c{i}")),
            members: Vec::new(),
        })
        .collect();
    r.frame();
    let track = r.dash.tracks.sidebar;
    let focus = r.dash.focus;
    let x = track.area.right() - 1;
    let y = track.area.y;
    assert!(track.limit() > 0);
    r.mouse(Moved, x, y);
    assert_eq!(r.frame()[(x, y)].symbol(), "┃");
    r.mouse(Down(Left), x, y);
    r.mouse(Drag(Left), 159, 17);
    assert_eq!(r.dash.sidebar_scroll, track.limit());
    assert_eq!(r.dash.seat, 0);
    assert_eq!(r.dash.focus, focus);
}

#[test]
fn pane_and_search_seek_independently_and_thumb_clicks_protect_the_rule() {
    let mut r = Rig::new(Tab::Monitor);
    r.monitor.attach_parser(&ProcessName::new("api"));
    r.monitor.feed_chosen(&b"before\r\n".repeat(30));
    r.monitor.feed_chosen(&b"hit\r\n".repeat(40));
    r.frame();
    r.mouse(Moved, 40, 10);
    r.mouse(Down(Left), 79, 21);
    r.mouse(Drag(Left), 79, 0);
    let depth = r.monitor.chosen_history();
    assert!(depth > 0);
    assert_eq!(r.monitor.chosen_offset(), depth);
    for c in "/hit".chars() {
        r.monitor.search_key(KeyCode::Char(c)).unwrap();
    }
    r.frame();
    r.mouse(Drag(Left), 79, 0);
    let limit = r.monitor.search.as_ref().unwrap().limit();
    assert!(limit > 0);
    assert_eq!(r.state.floating.deadline(), None);
    r.mouse(Moved, 40, 10);
    assert_eq!(r.frame()[(79, 21)].symbol(), "┃");
    r.mouse(Down(Left), 79, 21);
    r.mouse(Drag(Left), 79, 0);
    r.mouse(Up(Left), 79, 3);
    let top = r.frame();
    assert_eq!(top[(0, 3)].symbol(), "@");
    assert_eq!(top[(79, 3)].symbol(), "┃");
    r.mouse(Down(Left), 79, 3);
    assert_eq!(r.monitor.search.as_ref().unwrap().limit(), limit);
    r.mouse(Down(Left), 78, 3);
    assert_eq!(r.monitor.search.as_ref().unwrap().limit(), limit + 3);
    assert_eq!(r.monitor.chosen_offset(), depth);
}

#[test]
fn modal_and_tab_changes_retire_a_grab_even_when_the_old_body_returns() {
    let mut r = Rig::new(Tab::Dashboard);
    r.monitor.summaries = (0..40)
        .map(|i| summary(&format!("p{i}"), State::Idle))
        .collect();
    for modal in [true, false] {
        r.frame();
        let area = r.dash.tracks.table.area;
        r.mouse(Moved, area.x, area.y);
        r.mouse(Down(Left), area.right() - 1, area.y);
        if modal {
            r.state.modal = Some(Kind::confirm("quit?", ConfirmAction::Shutdown));
        } else {
            r.state.active = Tab::Logs;
        }
        r.frame();
        r.state.active = Tab::Dashboard;
        r.state.modal = None;
        r.frame();
        r.mouse(Drag(Left), 79, 23);
        assert_eq!(r.dash.table_scroll, 0);
    }
}
