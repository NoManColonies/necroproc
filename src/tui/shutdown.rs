//! The goodbye page: the shutdown's lockdown glass. On a local
//! shutdown, restart or an announcement from the daemon,
//! the whole frame becomes ONE page — the wash, row one the title in
//! the rules' grammar with the throbber leading the walked sentence,
//! and below it the standalone tree's body, draining: a row throbs
//! while its process dies and leaves as it is banished, the page
//! ending as the title alone. Every key and every mouse event is dead
//! while the page stands — ctrl-c alone keeps its reflex — and the
//! reply or clean lifecycle end breaks the loop through the farewell frame, the
//! page the glass's last sight; a failed settle lifts the page, the
//! footer speaks the refusal, the keys return. The page rides the
//! dashboard driver's arms (the ghosts fly, the rows throb) whichever
//! tab stood at the goodbye, and its own pulse — the spinner's, and
//! the sentence's walk when wide — is the carousel's third tenant.

use std::pin::Pin;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::prelude::Widget;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::cli::glyphs::Glyphs;
use crate::cli::glyphs::Spinner;
use crate::cli::throb;
use crate::error::client::ClientError;

use super::dashboard;
use super::dashboard::Membership;
use super::driver::DashboardDriver;
use super::monitor::Monitor;
use super::monitor::Settled;
use super::note::Note;
use super::progress::THROB_STEP;
use super::progress::glass_color;
use super::session::Session;
use super::theme;

/// THE SENTENCE (ruled): the walked words in the title's slot — the
/// goodbye named whole, the daemon's work named, the window's own
/// fate named.
const SENTENCE: &str = "necroproc is shutting down — the daemon is laying every process to rest and this window closes when the last one rests";

/// The title's grammar, in cells: `─══ ` leading, the spinner and its
/// air, the sentence's window, then the trailing air, the floor's two
/// bars and the cap. The window is the row minus the chrome — the
/// walked chunk padded to it, so the fill never wobbles.
const LEAD_CELLS: u16 = 4;
const SPIN_CELLS: u16 = 2;
const TAIL_CELLS: u16 = 4;

/// The sentence's window at a row width — the chrome's remainder,
/// floored at nothing (a row too narrow for the sentence parks the
/// walk: the title speaks the spinner alone, the pulse standing).
pub(super) fn title_window(cols: u16) -> usize {
    cols.saturating_sub(LEAD_CELLS + SPIN_CELLS + TAIL_CELLS) as usize
}

/// The page itself: the third tenant's walk, the rolled face, the
/// pulse counter, the stored wake, and the body's scroll seat.
pub(super) struct Page {
    /// Only an announcement delegates completion to the lifecycle stream.
    announced: Option<usize>,
    /// THE THIRD TENANT: the walked sentence — one machine, three
    /// tenants now (the footer's refusal, the strip's warning, this
    /// goodbye). The ADVANCE GATE governs it: only a WIDE window
    /// walks.
    note: Note,
    /// The face — one roll per rise, like every throbber in the
    /// crate. The page never concludes: the spinner walks until the
    /// glass drops.
    face: &'static Spinner,
    /// The page's own pulse counter — the title spinner's frames.
    /// One pulse per [`THROB_STEP`] while the page stands, whatever
    /// the world is doing (the page's pulse is its own, the
    /// dashboard's row pulse no substitute).
    tick: usize,
    /// The stored wake: the earlier of the sentence's boundary and
    /// the pulse's — re-derived only at the mutation moments (the
    /// rise, a step, a resize). `None` never: the pulse never
    /// disarms while the page stands — a settled world disarms
    /// nothing here.
    pub(super) at: Option<tokio::time::Instant>,
    /// The body's scroll seat: the arrows and the wheel are dead
    /// (the ruled no-scroll), so the render's clamp is the seat's
    /// only mover — a tall tree clipping at its last row.
    scroll: usize,
}

impl Page {
    pub(super) fn new(glyphs: &'static Glyphs, now: tokio::time::Instant) -> Self {
        Self {
            announced: None,
            note: Note::new(String::from(SENTENCE), now),
            face: throb::roll(glyphs.spinners),
            tick: 0,
            at: None,
            scroll: 0,
        }
    }

    /// THE RE-ARM: the stored wake the earlier of the sentence's own
    /// boundary (the ADVANCE GATE's silence — a static title owes no
    /// walk) and the pulse's. The pulse stands whatever the sentence
    /// does: the wake is never `None` while the page lives.
    pub(super) fn rearm(&mut self, window: usize, now: tokio::time::Instant) {
        let walk = if window > 0 {
            self.note.next_wake(window)
        } else {
            None
        };
        let pulse = now + THROB_STEP;
        self.at = Some(walk.map_or(pulse, |boundary| boundary.min(pulse)));
    }

    /// THE STEP at a fired wake: the pulse first (one spinner frame
    /// per pulse — the page's own, never disarming), the sentence
    /// advanced iff ITS OWN boundary was due — an unrelated firing
    /// (the footer's deadline, the strip's) never moves the walk —
    /// then the re-arm. THE GATE holds defensively here too: a wake
    /// that is not the page's own (its stored deadline standing)
    /// moves nothing, the session's arm never even reaching here
    /// for one.
    pub(super) fn step(&mut self, window: usize, now: tokio::time::Instant) {
        if !self.at.is_some_and(|at| at <= now) {
            return;
        }
        let walk_due = window > 0
            && self
                .note
                .next_wake(window)
                .is_some_and(|boundary| boundary <= now);
        if walk_due {
            self.note.advance(window, now);
        }
        self.tick += 1;
        self.rearm(window, now);
    }

    /// THE TITLE: row one in the rules' grammar — the dim `─══ `
    /// leading, the rolled face's spinner stroke in its own color,
    /// the walked chunk padded to its window so the fill never
    /// wobbles, the trailing air, the floor's two bars and the cap.
    fn title(&self, cols: u16) -> Line<'static> {
        let dim = Style::new().add_modifier(Modifier::DIM);
        let window = title_window(cols);
        let mut chunk = self.note.visible(window);
        // THE PAD: the chunk fills its window at every seat — the
        // bars behind it never change length as the walk advances.
        let pad = window.saturating_sub(chunk.width());
        chunk.push_str(&" ".repeat(pad));
        let glyph = throb::glyph(self.face.glyphs, self.tick);
        let spinner = match self.face.color(self.tick) {
            Some(color) => Span::styled(glyph.to_string(), Style::new().fg(glass_color(color))),
            None => Span::raw(glyph.to_string()),
        };
        let spans = vec![
            Span::styled("─", dim),
            Span::styled("══", dim),
            Span::styled(" ", dim),
            spinner,
            Span::styled(" ", dim),
            Span::raw(chunk),
            Span::styled(" ", dim),
            Span::styled("══", dim),
            Span::styled("─", dim),
        ];
        Line::from(spans)
    }
}

/// THE RISE: the goodbye wire installed as the control verb, the
/// page built (the face rolled, the sentence on its opening breath)
/// and the pulse armed — the footer's note and its wake dropping
/// with them (the page replaces the whole frame; a standing refusal
/// has no seat on it). The confirm glass closed behind the dispatch;
/// nothing else survives.
pub(super) fn rise(
    call: Pin<Box<dyn Future<Output = Result<Settled, ClientError>> + Send>>,
    state: &mut Session,
    glyphs: &'static Glyphs,
) {
    state.control = call;
    state.control_quiet = false;
    state.note = None;
    state.advance_at = None;
    state.shutdown = Some(Page::new(glyphs, tokio::time::Instant::now()));
    state.rearm_page();
}

/// Lock input on the first announcement. The full window arms the
/// page's animation; bare windows use only its input gate.
pub(super) fn heard(state: &mut Session, glyphs: &'static Glyphs, unpinned: usize) -> bool {
    if state.shutdown.is_some() || state.restarting {
        return false;
    }
    state.modal = None;
    state.note = None;
    state.advance_at = None;
    state.control = Box::pin(std::future::pending());
    state.control_quiet = false;
    let mut page = Page::new(glyphs, tokio::time::Instant::now());
    page.announced = Some(unpinned);
    state.shutdown = Some(page);
    true
}

pub(super) fn stream_ended(state: &Session) -> Option<String> {
    state
        .shutdown
        .as_ref()?
        .announced
        .map(super::ending::goodbye_line)
}

/// A local shutdown or restart still has its own reply in flight.
/// Bare windows report the failure through the log alone.
pub(super) fn stream_failed(state: &mut Session, message: Option<String>) {
    if state
        .shutdown
        .as_ref()
        .is_some_and(|page| page.announced.is_some())
    {
        state.shutdown = None;
        state.note = message.map(|text| Note::new(text, tokio::time::Instant::now()));
        state.rearm_note();
    }
}

/// THE PAINT: the frame is the page alone. The wash; row one the
/// title; below it the standalone tree's exact call — the named rows
/// under [`Membership::Living`], no filter, the scroll the page's
/// own dead seat (the render clamps it). THE TREE DRAINS: the
/// ripple's sight runs at the head (a dying row's state change
/// births its wash), the leaver's ghosts take their slots, and the
/// ripple's and the leaver's beats derive at the draw's tail — the
/// dashboard driver's arms carry them (the page rides those arms).
pub(super) fn paint(
    buf: &mut Buffer,
    area: Rect,
    page: &mut Page,
    monitor: &mut Monitor,
    driver: &mut DashboardDriver,
) {
    // THE WASH: the splash's backdrop field, as every frame speaks
    // it — the page's chrome rides fg-only spans over it.
    buf.set_style(area, Style::new().bg(theme::page()));
    // ROW ONE: the title, whole width, one row.
    let title = page.title(area.width);
    Paragraph::new(title).render(
        Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: 1,
        },
        buf,
    );
    // THE BODY: the standalone tree's exact call over the frame's
    // remainder — a one-row frame leaves it nothing (the title
    // alone is the page at that height).
    let body = Rect {
        x: area.x,
        y: area.y.saturating_add(1),
        width: area.width,
        height: area.height.saturating_sub(1),
    };
    let now = std::time::Instant::now();
    // THE RIPPLE'S SIGHT at the head — the bare paint's own diff,
    // ONE `now` serving sight, wash and beat.
    driver.ripples.sight(&monitor.summaries, now);
    let (tree, owners): (Vec<_>, Vec<_>) = dashboard::bare_tree_rows_named(
        &monitor.summaries,
        &monitor.task_summaries,
        None,
        monitor.glyphs,
        driver.throb_tick,
        None,
        Membership::Living,
    )
    .into_iter()
    .unzip();
    dashboard::render_tree_body(
        buf,
        body,
        &tree,
        &owners,
        &mut page.scroll,
        None,
        &mut driver.leavers,
        &driver.ripples,
        now,
    );
    // THE BEATS, derived at the draw's tail: the earliest boundary
    // among the flying, `None` once none fly.
    driver.ripple_at = driver
        .ripples
        .next_wake(now)
        .map(tokio::time::Instant::from_std);
    driver.leaver_at = driver
        .leavers
        .next_wake(now)
        .map(tokio::time::Instant::from_std);
}

#[cfg(test)]
mod tests;
