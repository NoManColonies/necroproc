//! The log page: the world's third landing screen — the ring's tail
//! as a page, the diary's seat moved whole out of the retired modal.
//! The source is the client's own log ring ([`RingTee`], live from
//! TUI start); the seat carries the END-ANCHORED scroll offset and
//! the seen/view ledger, and [`LogPage::settle`] is the pin's
//! reconciliation, run inside the render (the one site that always
//! runs). The body wears top and bottom rules like the monitor page
//! — the title riding the top rule, the widget's own hint legs and
//! the scroll state the bottom one — and the global footer is the
//! page's plain chrome face. No summaries, no driver: the ring is
//! already alive, so the page's arrival re-syncs nothing. The page's
//! one control is the severity filter: a strip of four checkboxes
//! between the horde line and the bordered body, the flood narrowed
//! to the severities the eye wants — VIEW-ONLY (the ring keeps
//! recording everything; the filter hides rows at render and never
//! drops a line), TRACE riding Debug's box (one verbose gate).

use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Widget;
use tracing::Level;

use crate::tui::hint::HintHit;
use crate::tui::hint::HintSink;
use crate::tui::hint::HintSurface;
use crate::tui::text::diary_rows;
use crate::tui::text::tail_rows;
use crate::tui::theme;
use crate::util::logging::LogLine;
use crate::util::logging::RingTee;

/// The body's own hint legs — the widget footer's home (the user's
/// word: never the global footer). The wheel and the motions ride
/// their arrows' twins un-advertised; the rule names exactly the
/// advertised pairs — the scrollback's and the filter's.
const BODY_LEGS: [(&str, &str); 4] = [
    ("↑/↓", "scroll"),
    ("G", "tail"),
    ("←/→", "focus"),
    ("space", "toggle"),
];

/// The filter's four boxes' seats: the flags' slots in the array and
/// the cursor's stops, in the user's order — Debug first (TRACE
/// riding its gate), Info, Warning, Error.
const DEBUG_BOX: usize = 0;
const INFO_BOX: usize = 1;
const WARNING_BOX: usize = 2;
const ERROR_BOX: usize = 3;
const BOX_COUNT: usize = 4;

/// The walked box's label — the user's word.
fn box_label(index: usize) -> &'static str {
    match index {
        DEBUG_BOX => "Debug",
        INFO_BOX => "Info",
        WARNING_BOX => "Warning",
        _ => "Error",
    }
}

/// The box's voice: each label wearing its severity's own face — the
/// lines' faces (the filter labels the flood, it never restyles it):
/// Debug dim, Info the plain foreground, Warning the transit yellow,
/// Error the alarm red.
fn box_face(index: usize) -> Style {
    match index {
        DEBUG_BOX => Style::new().add_modifier(Modifier::DIM),
        INFO_BOX => Style::new(),
        WARNING_BOX => Style::new().fg(theme::warn()),
        _ => Style::new().fg(theme::error()),
    }
}

/// The log page's live source and its scrollback seat: the ring
/// itself, plus the END-ANCHORED scroll offset — wrapped rows
/// measured BACK from the live edge, so 0 is the live tail and every
/// older row is one step further from home. The anchor is what makes
/// the pin: lines landing at the tail add rows BELOW the detached
/// window, so the offset grows by exactly those rows (reconciled
/// against [`LogPage::seen`] at each render) and the window's content
/// stands still. `view` remembers the last settled body height —
/// the PgUp/PgDn step. The title rides here too — the capacity
/// speaks from the top rule.
pub(super) struct LogPage {
    title: String,
    tee: RingTee,
    offset: usize,
    seen: usize,
    view: usize,
    pub(super) track: super::float::Track,
    /// The severity filter: which boxes stand checked (the flags in
    /// the [`DEBUG_BOX`] order) and which box the cursor walks —
    /// page-scoped state, born all-checked each boot (no config
    /// leaf; gone when the session ends). View-only: the gate hides
    /// rows at render, the ring's record stays whole beneath it.
    boxes: [bool; BOX_COUNT],
    cursor: usize,
}

impl LogPage {
    /// The page's seat at the boot: the ring cloned whole (the modal
    /// cloned it at open — the same law, the seat born with the
    /// session instead), the offset at the live tail, the ledger
    /// empty. The title names the capacity — the operator's one
    /// number for how deep the scrollback can climb.
    pub(super) fn new(tee: RingTee) -> Self {
        let capacity = tee.capacity();
        Self {
            title: format!("logging (capacity {capacity})"),
            tee,
            offset: 0,
            seen: 0,
            view: 0,
            track: Default::default(),
            boxes: [true; BOX_COUNT],
            cursor: 0,
        }
    }

    /// The ring's re-seat, reflected: the ceiling moved under the
    /// page — the title re-speaks the capacity (the operator's one
    /// number for how deep the scrollback can climb). The scroll seat
    /// self-heals at the next settle (the offset clamps over the
    /// visible rows).
    pub(super) fn reseat(&mut self) {
        self.title = format!("logging (capacity {})", self.tee.capacity());
    }

    /// The ring's live ceiling — the setting page's draft birth reads
    /// it (the resolved winner when the file is absent).
    pub(super) fn capacity(&self) -> usize {
        self.tee.capacity()
    }

    /// The seat's rows above the live edge — the tests' read (the
    /// fields stay page-internal).
    #[cfg(test)]
    pub(super) fn offset(&self) -> usize {
        self.offset
    }

    /// The filter's cursor seat — the tests' read.
    #[cfg(test)]
    pub(super) fn cursor(&self) -> usize {
        self.cursor
    }

    /// The filter's checked flags — the tests' read.
    #[cfg(test)]
    pub(super) fn boxes(&self) -> [bool; BOX_COUNT] {
        self.boxes
    }

    /// Reconcile the scroll seat against the ring's CURRENT truth at
    /// the render width — THE END-ANCHOR PIN. The lines that landed
    /// since the last render add rows BELOW the detached window, so
    /// the offset grows by exactly those rows and the window's
    /// content stands still while the tail moves beneath it; at the
    /// live edge the bump is skipped (the tail follows anyway, and
    /// the ledger still advances so the NEXT detach pins from the
    /// fresh truth). The ledger measures the FILTERED truth while a
    /// filter stands — hidden landings add no rows below the window
    /// (the gate hides at render, it never moves the seat), and the
    /// offset clamps over the visible rows, re-seating after a
    /// toggle shrank the flood. The offset clamps at both ends: 0,
    /// and the oldest retained VISIBLE row — fallen lines are gone,
    /// the window never climbs into the void, and a ring smaller
    /// than the body has no scrollback at all. Returns the VISIBLE
    /// lines for the render to wrap.
    fn settle(&mut self, body: Rect) -> Vec<LogLine> {
        let width = body.width;
        let view = usize::from(body.height);
        let lines = self.tee.lines();
        let start = self.seen.min(lines.len());
        let landed: usize = lines[start..]
            .iter()
            .filter(|line| self.shows(line.level))
            .map(|line| crate::tui::text::wrap_chunks(&line.text, width).len())
            .sum();
        if self.offset > 0 {
            self.offset += landed;
        }
        self.seen = lines.len();
        self.view = view;
        let visible: Vec<LogLine> = lines
            .into_iter()
            .filter(|line| self.shows(line.level))
            .collect();
        let total: usize = visible
            .iter()
            .map(|line| crate::tui::text::wrap_chunks(&line.text, width).len())
            .sum();
        self.offset = self.offset.min(total.saturating_sub(view));
        self.track = super::float::Track::new(body, total, self.offset);
        visible
    }

    pub(super) fn seek(&mut self, offset: usize) {
        self.offset = offset.min(self.track.limit());
    }

    /// Climb toward the older lines — `offset += rows` (the render's
    /// clamp holds the ceiling; the seat never tracks the total).
    pub(super) fn scroll_up(&mut self, rows: usize) {
        self.offset += rows;
    }

    /// Return toward the live tail — `offset -= rows`, floored at
    /// zero (the live edge).
    pub(super) fn scroll_down(&mut self, rows: usize) {
        self.offset = self.offset.saturating_sub(rows);
    }

    /// A page toward the older lines — one full body height, the
    /// last settled view (at least one row before the first render).
    fn page_up(&mut self) {
        self.offset += self.view.max(1);
    }

    /// A page back toward the live tail — one full body height.
    fn page_down(&mut self) {
        self.offset = self.offset.saturating_sub(self.view.max(1));
    }

    /// Home — `G` snaps the seat back to the live edge from any
    /// depth (the output pane's own verb, the tail's one key).
    fn home(&mut self) {
        self.offset = 0;
    }

    /// The wheel's notch: the seat scrolls from the bottom and keeps
    /// the raw sign — wheel-up climbs toward the older lines,
    /// wheel-down returns (the pane's own law; the wheel moves the
    /// content, the keys own nothing here — the page has no cursor).
    pub(super) fn wheel(&mut self, notches: isize) {
        if notches > 0 {
            self.scroll_up(notches as usize);
        } else {
            self.scroll_down(notches.unsigned_abs());
        }
    }

    /// The filter's gate: whether a line's severity passes the
    /// boxes — TRACE riding Debug's box (the ring parses a fifth
    /// severity the boxes never name, and Debug's flag shows and
    /// hides both together, one verbose gate). The unknown floor is
    /// INFO, so every line answers one box.
    fn shows(&self, level: Level) -> bool {
        match level {
            Level::ERROR => self.boxes[ERROR_BOX],
            Level::WARN => self.boxes[WARNING_BOX],
            Level::DEBUG | Level::TRACE => self.boxes[DEBUG_BOX],
            Level::INFO => self.boxes[INFO_BOX],
        }
    }

    /// The filter's walk: one step along the boxes, WRAPPING both
    /// ends (the dialog walk's law). The cursor never touches the
    /// scroll seat.
    fn walk(&mut self, step: isize) {
        self.cursor = ((self.cursor as isize + step).rem_euclid(BOX_COUNT as isize)) as usize;
    }

    /// The toggle: the walked box flips — the gate hides its
    /// severity at the next render, the clamp re-seating the scroll
    /// seat if the visible flood shrank beneath it. The ring's
    /// record is untouched (the filter is view-only).
    fn toggle(&mut self) {
        self.boxes[self.cursor] = !self.boxes[self.cursor];
    }

    /// The mouse's click: the cursor walks to the clicked box and
    /// the box flips — the click IS the space on the box it chose
    /// (the eye's seat follows, the next space answers the same
    /// box). The scroll seat untouched; the ring's record whole.
    pub(super) fn click_box(&mut self, index: usize) {
        self.cursor = index;
        self.boxes[index] = !self.boxes[index];
    }

    /// The page's own keys — the arrows' behaviors and their
    /// un-advertised twins: the up/down arrows and `j`/`k` step the
    /// scroll one row, the left/right arrows and `h`/`l` walk the
    /// filter's boxes (wrapping both ends — the filter's cursor
    /// rides left/right alone, never stealing the scrollback's
    /// keys), space toggles the walked one, PgUp/PgDn page a body
    /// height, `End`/`G` snap home — `G` never consults the filter
    /// (the tail shows the chosen flood). The `h`/`l` twins stay
    /// un-advertised (no hint leg names them; their voice is the
    /// silence).
    pub(super) fn key(&mut self, code: crossterm::event::KeyCode) {
        match code {
            crossterm::event::KeyCode::Up | crossterm::event::KeyCode::Char('k') => {
                self.scroll_up(1);
            }
            crossterm::event::KeyCode::Down | crossterm::event::KeyCode::Char('j') => {
                self.scroll_down(1);
            }
            crossterm::event::KeyCode::Left | crossterm::event::KeyCode::Char('h') => {
                self.walk(-1);
            }
            crossterm::event::KeyCode::Right | crossterm::event::KeyCode::Char('l') => {
                self.walk(1);
            }
            crossterm::event::KeyCode::Char(' ') => self.toggle(),
            crossterm::event::KeyCode::PageUp => self.page_up(),
            crossterm::event::KeyCode::PageDown => self.page_down(),
            crossterm::event::KeyCode::End | crossterm::event::KeyCode::Char('G') => {
                self.home();
            }
            _ => {}
        }
    }

    /// The page's body over the content area: THE FILTER STRIP first
    /// — the page's own row between the horde line and the bordered
    /// content, never inside the borders — then the top rule (the
    /// title's capacity), the recessed body, and the bottom rule
    /// (the widget's own hint legs and the scroll state — `live
    /// tail` at the edge, `history ↑ N` once the seat has climbed N
    /// rows). The strip paints the four checkboxes in the user's
    /// order, each label wearing its severity's own voice, the
    /// WALKED box UNDERLINED (the seat's sight rides the label's own
    /// cells — no characters move for it) and the HOVERED box BOLD
    /// in the working cyan (the dialogs' hover law: on coincide the
    /// hover's voices ride beside the underline, and an unwalked
    /// box's bold waits out of view until the hover calls it). Each
    /// box's group records its click rect (the
    /// strip_hits law — a press walks the cursor to the box and
    /// toggles it). The body recesses onto the panel's
    /// shade like the monitor's; the rows are the ring's tail
    /// severity-styled through the filter's gate — the live tail at
    /// offset 0, a straight window out of the wrapped grid once
    /// detached. The settle runs first: the pin's reconciliation and
    /// both clamps ride the render, over the filtered truth.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render(
        &mut self,
        buf: &mut ratatui::buffer::Buffer,
        area: Rect,
        hint_hover: Option<(HintSurface, usize)>,
        filter_hover: Option<usize>,
        modal_up: bool,
        hits: &mut Vec<(Rect, HintHit)>,
        filter_hits: &mut Vec<(Rect, usize)>,
    ) {
        let strip_row = Rect { height: 1, ..area };
        let mut spans: Vec<Span<'static>> = Vec::new();
        let mut column = strip_row.x;
        for (index, checked) in self.boxes.iter().enumerate() {
            if index > 0 {
                spans.push(Span::raw("  "));
                column += 2;
            }
            // THE WALKED BOX SPEAKS ITS SEAT as an UNDERLINE on the
            // label's own cells — no characters move for it (the
            // user's word: less column shifting) — and the hovered
            // box goes BOLD in the working cyan, the hover's voices
            // riding beside the underline on coincide (the dialogs'
            // hover law). An unwalked, unhovered box keeps its plain
            // face: no gutter, no inverted bar, the rows' own faces
            // standing untouched.
            let hovered = filter_hover == Some(index);
            let walked = index == self.cursor;
            let mut face = box_face(index);
            if hovered {
                face = face.fg(theme::working()).add_modifier(Modifier::BOLD);
            }
            if walked {
                face = face.add_modifier(Modifier::UNDERLINED);
            }
            let start = column;
            let mark = if *checked { "[x]" } else { "[ ]" };
            let label = format!("{mark} {}", box_label(index));
            column += Span::raw(label.as_str()).width() as u16;
            spans.push(Span::styled(label, face));
            filter_hits.push((
                Rect {
                    x: start,
                    y: strip_row.y,
                    width: column - start,
                    height: 1,
                },
                index,
            ));
        }
        ratatui::widgets::Paragraph::new(Line::from(spans)).render(strip_row, buf);
        let top_row = Rect {
            y: area.y.saturating_add(1),
            height: 1,
            ..area
        };
        let top =
            crate::tui::monitor::top_border(Some(&[Span::raw(self.title.clone())]), area.width);
        ratatui::widgets::Paragraph::new(top).render(top_row, buf);
        let body = Rect {
            x: area.x,
            y: area.y.saturating_add(2),
            width: area.width,
            height: area.height.saturating_sub(3),
        };
        // THE PAGE'S FLOOR: the body recessed one shade below the
        // page — the monitor's own distinction.
        buf.set_style(body, ratatui::style::Style::new().bg(theme::panel()));
        let view = body.height as usize;
        let lines = self.settle(body);
        let rows = if self.offset == 0 {
            tail_rows(&lines, view, body.width)
        } else {
            let grid = diary_rows(&lines, body.width);
            let end = grid.len() - self.offset;
            grid[end - view..end].to_vec()
        };
        ratatui::widgets::Paragraph::new(rows).render(body, buf);
        let bottom_row = Rect {
            y: area.y.saturating_add(area.height.saturating_sub(1)),
            height: 1,
            ..area
        };
        let mut sink = HintSink::new(HintSurface::LogsRule, hint_hover, modal_up, hits);
        let hover = sink.hovered();
        let bottom = crate::tui::monitor::bottom_border(
            Some(&crate::tui::hint::compose(&BODY_LEGS, hover)),
            self.offset,
            area.width,
        );
        ratatui::widgets::Paragraph::new(bottom).render(bottom_row, buf);
        // THE WIDGET RULE'S TARGETS: the left slot's legs — behind
        // `─══` (the cap, the pair, the air: offset 4, the rule's own
        // chrome) — recorded against the bottom rule's row, the
        // budget the rule's own arithmetic (both slots' chrome, ten
        // cells, minus the scroll word's own). A rule too narrow for
        // the legs records nothing, exactly the slots' law.
        let budget = area.width.saturating_sub(
            10 + Span::raw(crate::tui::monitor::scroll_word(self.offset)).width() as u16,
        );
        sink.row(&BODY_LEGS, area.x + 4, bottom_row.y, budget, false);
    }

    /// The log page's global footer — the plain chrome face the user
    /// settled:
    /// `q quit · ? hint · s shutdown · c rescan` — ONE
    /// line, no process verbs, no `z freeze`, no `g category`; `R
    /// revive` joins under its gate (crashed corpses exist) and
    /// yields to the row's width like every leg — the other pages'
    /// exact face. Every leg a hover-bolded click target through the
    /// real dispatch. Pure — the draw feeds it the crash census, the
    /// row's width, and the origin; the unit tests pin the line and
    /// its targets. THE SETTING PAGE'S TOO: the fourth stop's global
    /// footer is this same face, this same body — one law, one
    /// render site per page.
    pub(super) fn footer_line(
        crashed: usize,
        width: u16,
        x: u16,
        y: u16,
        sink: &mut HintSink,
    ) -> Line<'static> {
        let mut legs: Vec<(&str, &str)> = vec![
            ("q", "quit"),
            ("?", "hint"),
            ("s", "shutdown"),
            ("c", "rescan"),
        ];
        if crashed > 0 {
            let mut with_batch = legs.clone();
            with_batch.insert(1, ("R", "revive"));
            if crate::tui::hint::width(&crate::tui::hint::padded(&with_batch, None))
                <= width as usize
            {
                legs = with_batch;
            }
        }
        let hover = sink.hovered();
        let line = Line::from(crate::tui::hint::padded(&legs, hover));
        sink.row(&legs, x, y, width, true);
        line
    }
}

#[cfg(test)]
mod tests;
