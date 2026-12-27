//! A temporary overlay. Each painter records the exact window it drew;
//! mouse input uses the same geometry until the next frame.
use std::time::Duration;

use crossterm::event::MouseButton::Left;
use crossterm::event::MouseEvent;
use crossterm::event::MouseEventKind::Down;
use crossterm::event::MouseEventKind::Drag;
use crossterm::event::MouseEventKind::Up;
use ratatui::buffer::Buffer;
use ratatui::layout::Position;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use tokio::time::Instant;
use unicode_width::UnicodeWidthStr;

use super::driver::DashboardDriver;
use super::driver::Tab;
use super::modal::glass::Scrollbar;
use super::monitor::Monitor;
use super::session::Session;
use super::theme;

const IDLE: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct Tracks {
    pub tree: Track,
    pub table: Track,
    pub sidebar: Track,
    pub pane: Track,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Track {
    pub area: Rect,
    total: usize,
    offset: usize,
}

impl Track {
    pub fn new(area: Rect, total: usize, offset: usize) -> Self {
        Self {
            area,
            total,
            offset,
        }
    }

    pub fn below_header(mut area: Rect, total: usize, offset: usize) -> Self {
        area.y = area.y.saturating_add(1);
        area.height = area.height.saturating_sub(1);
        Self::new(area, total, offset)
    }

    pub fn sidebar(mut area: Rect, total: usize, offset: usize) -> Self {
        area.height = area.height.saturating_sub(1);
        Self::below_header(area, total, offset)
    }

    pub fn pane(area: Rect, history: usize, offset: usize) -> Self {
        Self::new(area, history + usize::from(area.height), offset)
    }

    pub fn limit(self) -> usize {
        self.total.saturating_sub(self.area.height.into())
    }

    fn bar(self, seat: Seat) -> Option<Scrollbar> {
        Scrollbar::with_view(
            self.area,
            self.area.height.into(),
            self.total,
            seat.convert(self, self.offset),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Seat {
    Tree,
    Table,
    Sidebar,
    Logs,
    Pane(crate::screen::terminals::Id),
    Search,
}

impl Seat {
    // The same reflection converts in both directions.
    fn convert(self, track: Track, offset: usize) -> usize {
        match self {
            Self::Logs | Self::Pane(_) | Self::Search => track.limit().saturating_sub(offset),
            _ => offset,
        }
    }

    fn seek(
        self,
        offset: usize,
        session: &mut Session,
        dashboard: &mut DashboardDriver,
        monitor: &mut Monitor,
    ) {
        match self {
            Self::Tree => dashboard.tree_scroll = offset,
            Self::Table => dashboard.table_scroll = offset,
            Self::Sidebar => dashboard.sidebar_scroll = offset,
            Self::Logs => session.logs.seek(offset),
            Self::Search => {
                if let Some(page) = &mut monitor.search {
                    page.seek(offset);
                }
            }
            Self::Pane(_) => {
                if let Some(pane) = monitor.chosen_pane() {
                    pane.seek(offset);
                }
            }
        }
    }
}

struct Shown {
    seat: Seat,
    until: Instant,
    grab: Option<u16>,
}

#[derive(Default)]
pub(super) struct Floating(Option<Shown>);

impl Floating {
    pub fn clear(&mut self) {
        self.0 = None;
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.0
            .as_ref()
            .filter(|s| s.grab.is_none())
            .map(|s| s.until)
    }

    fn expire(&mut self, now: Instant) {
        if self.deadline().is_some_and(|at| at <= now) {
            self.clear();
        }
    }
}

pub(super) async fn wait(deadline: Option<Instant>) {
    match deadline {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

impl Session {
    fn tracks(
        &self,
        d: &DashboardDriver,
        monitor: &Monitor,
    ) -> impl Iterator<Item = (Seat, Track)> + use<> {
        let tracks = &d.tracks;
        let targets = match self.active {
            _ if self.modal.is_some() || self.frozen || self.pager.is_some() => [None; 3],
            Tab::Dashboard => [
                Some((Seat::Tree, tracks.tree)),
                Some((Seat::Table, tracks.table)),
                Some((Seat::Sidebar, tracks.sidebar)),
            ],
            Tab::Monitor => {
                let seat = if monitor.search.is_some() {
                    Some(Seat::Search)
                } else {
                    monitor.chosen_pane().map(|pane| Seat::Pane(pane.id()))
                };
                [seat.map(|seat| (seat, tracks.pane)), None, None]
            }
            Tab::Logs => [Some((Seat::Logs, self.logs.track)), None, None],
            Tab::Setting => [None; 3],
        };
        targets.into_iter().flatten()
    }

    pub(super) fn paint_float(&mut self, buf: &mut Buffer, d: &DashboardDriver, monitor: &Monitor) {
        self.floating.expire(Instant::now());
        let Some(shown) = &self.floating.0 else {
            return;
        };
        let Some((track, bar)) = self
            .tracks(d, monitor)
            .filter(|(seat, _)| *seat == shown.seat)
            .find_map(|(seat, track)| track.bar(seat).map(|bar| (track, bar)))
        else {
            self.floating.clear();
            return;
        };
        let x = track.area.right() - 1;
        for y in bar.head..bar.head + bar.len {
            // A wide glyph ending here would swallow the overlay in
            // the terminal diff. Blank its lead for this frame only.
            if x > track.area.x && buf[(x - 1, y)].symbol().width() > 1 {
                buf[(x - 1, y)].set_symbol(" ");
            }
            let cell = &mut buf[(x, y)];
            cell.set_symbol("┃").set_fg(theme::brand());
            cell.modifier
                .remove(Modifier::DIM | Modifier::REVERSED | Modifier::HIDDEN);
        }
    }

    pub(super) fn float_mouse(
        &mut self,
        mouse: MouseEvent,
        d: &mut DashboardDriver,
        monitor: &mut Monitor,
    ) -> bool {
        let now = Instant::now();
        self.floating.expire(now);
        let mut targets = self.tracks(d, monitor);
        let pos = Position::new(mouse.column, mouse.row);
        if let Some(shown) = &mut self.floating.0 {
            if matches!(mouse.kind, Down(_) | Up(_)) {
                shown.grab = None;
            }
            if let Some(grab) = shown.grab {
                let seat = shown.seat;
                let Some((track, bar)) = targets
                    .find(|(s, _)| *s == seat)
                    .and_then(|(_, track)| track.bar(seat).map(|bar| (track, bar)))
                else {
                    self.floating.clear();
                    return false;
                };
                if mouse.kind == Drag(Left) || track.area.contains(pos) {
                    shown.until = now + IDLE;
                }
                if mouse.kind != Drag(Left) {
                    return false;
                }
                let offset = seat.convert(track, bar.offset(track.area.y, pos.y, grab));
                seat.seek(offset, self, d, monitor);
                return true;
            }
        }
        let Some((seat, track)) = targets.find(|(_, t)| t.area.contains(pos)) else {
            return false;
        };
        let Some(bar) = track.bar(seat) else {
            self.floating.clear();
            return false;
        };
        // Only a thumb already visible before this event owns the press.
        let covered = self.floating.0.as_ref().is_some_and(|s| s.seat == seat)
            && pos.x == track.area.right() - 1
            && (bar.head..bar.head + bar.len).contains(&pos.y);
        let grab = (covered && mouse.kind == Down(Left)).then(|| pos.y - bar.head);
        self.floating.0 = Some(Shown {
            seat,
            until: now + IDLE,
            grab,
        });
        covered && matches!(mouse.kind, Down(_))
    }
}
