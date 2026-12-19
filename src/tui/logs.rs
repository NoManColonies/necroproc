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
//! already alive, so the page's arrival re-syncs nothing.

use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Widget;

use crate::tui::hint::HintHit;
use crate::tui::hint::HintSink;
use crate::tui::hint::HintSurface;
use crate::tui::text::diary_rows;
use crate::tui::text::tail_rows;
use crate::tui::theme;
use crate::util::logging::LogLine;
use crate::util::logging::RingTee;

/// The body's own hint legs — the widget footer's home (the user's
/// word: never the global footer). The wheel scrolls too, and the
/// motions ride their arrows' twins un-advertised; the rule names
/// exactly the advertised pair.
const BODY_LEGS: [(&str, &str); 2] = [("↑/↓", "scroll"), ("G", "tail")];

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
        }
    }

    /// The seat's rows above the live edge — the tests' read (the
    /// fields stay page-internal).
    #[cfg(test)]
    pub(super) fn offset(&self) -> usize {
        self.offset
    }

    /// Reconcile the scroll seat against the ring's CURRENT truth at
    /// the render width — THE END-ANCHOR PIN. The lines that landed
    /// since the last render add rows BELOW the detached window, so
    /// the offset grows by exactly those rows and the window's
    /// content stands still while the tail moves beneath it; at the
    /// live edge the bump is skipped (the tail follows anyway, and
    /// the ledger still advances so the NEXT detach pins from the
    /// fresh truth). The offset then clamps at both ends: 0, and the
    /// oldest retained row — fallen lines are gone, the window never
    /// climbs into the void, and a ring smaller than the body has no
    /// scrollback at all. Returns the ring's snapshot for the render
    /// to wrap.
    fn settle(&mut self, width: u16, view: usize) -> Vec<LogLine> {
        let lines = self.tee.lines();
        let start = self.seen.min(lines.len());
        let landed: usize = lines[start..]
            .iter()
            .map(|line| crate::tui::text::wrap_chunks(&line.text, width).len())
            .sum();
        if self.offset > 0 {
            self.offset += landed;
        }
        self.seen = lines.len();
        self.view = view;
        let total: usize = lines
            .iter()
            .map(|line| crate::tui::text::wrap_chunks(&line.text, width).len())
            .sum();
        self.offset = self.offset.min(total.saturating_sub(view));
        lines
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

    /// The page's own keys — the arrows' behaviors and their
    /// un-advertised twins (the user's word: mapped, never
    /// advertised): the arrows and `j`/`k` step the scroll one row,
    /// PgUp/PgDn page a body height, `End`/`G` snap home. `h`/`l`
    /// are the arrows' horizontal twins — inert on this page until
    /// the filter's walk lands, consumed all the same (their voice
    /// is the silence: no catalog row, no hint leg names them).
    pub(super) fn key(&mut self, code: crossterm::event::KeyCode) {
        match code {
            crossterm::event::KeyCode::Up | crossterm::event::KeyCode::Char('k') => {
                self.scroll_up(1);
            }
            crossterm::event::KeyCode::Down | crossterm::event::KeyCode::Char('j') => {
                self.scroll_down(1);
            }
            crossterm::event::KeyCode::PageUp => self.page_up(),
            crossterm::event::KeyCode::PageDown => self.page_down(),
            crossterm::event::KeyCode::End | crossterm::event::KeyCode::Char('G') => {
                self.home();
            }
            _ => {}
        }
    }

    /// The page's body over the content area: the top rule names the
    /// ring (the title's capacity), the bottom rule carries the
    /// widget's own hint legs and the scroll state — `live tail` at
    /// the edge, `history ↑ N` once the seat has climbed N rows (the
    /// monitor's own grammar, the offset as the scrollback). The
    /// body recesses onto the panel's shade like the monitor's; the
    /// rows are the ring's tail severity-styled — the live tail at
    /// offset 0, a straight window out of the wrapped grid once
    /// detached. The settle runs first: the pin's reconciliation and
    /// both clamps ride the render.
    pub(super) fn render(
        &mut self,
        buf: &mut ratatui::buffer::Buffer,
        area: Rect,
        hint_hover: Option<(HintSurface, usize)>,
        modal_up: bool,
        hits: &mut Vec<(Rect, HintHit)>,
    ) {
        let top =
            crate::tui::monitor::top_border(Some(&[Span::raw(self.title.clone())]), area.width);
        ratatui::widgets::Paragraph::new(top).render(area, buf);
        let body = Rect {
            x: area.x,
            y: area.y.saturating_add(1),
            width: area.width,
            height: area.height.saturating_sub(2),
        };
        // THE PAGE'S FLOOR: the body recessed one shade below the
        // page — the monitor's own distinction.
        buf.set_style(body, ratatui::style::Style::new().bg(theme::panel()));
        let view = body.height as usize;
        let lines = self.settle(body.width, view);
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
    /// `q quit · ? hint · s shutdown · c rescan · t theme` — ONE
    /// line, no process verbs, no `z freeze`, no `g category`; `R
    /// revive` joins under its gate (crashed corpses exist) and
    /// yields to the row's width like every leg — the other pages'
    /// exact face. Every leg a hover-bolded click target through the
    /// real dispatch. Pure — the draw feeds it the crash census, the
    /// row's width, and the origin; the unit tests pin the line and
    /// its targets.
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
            ("t", "theme"),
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
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;
    use ratatui::style::Modifier;
    use std::io::Write as _;
    use tracing_subscriber::fmt::MakeWriter as _;

    use super::*;

    /// The page drawn whole over the test glass — the rows read back
    /// one String per row (the render-path proofs: frames compared,
    /// never predicted).
    fn rows_of(page: &mut LogPage, terminal: &mut Terminal<TestBackend>) -> Vec<String> {
        let frame = terminal
            .draw(|frame| {
                let area = frame.area();
                page.render(frame.buffer_mut(), area, None, false, &mut Vec::new());
            })
            .expect("the page renders");
        let screen = frame.buffer;
        (0..screen.area.height)
            .map(|y| {
                (0..screen.area.width)
                    .map(|x| screen[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect()
    }

    /// THE END-ANCHOR PIN (the diary's law, moved): a detached
    /// window's content stands still while lines land beneath it —
    /// the offset grows by exactly the rows the new lines added, the
    /// body is unchanged, the newest line stays below the window,
    /// and `G` releases the seat back to the tail. Render-path
    /// proof via TestBackend.
    #[test]
    fn the_detached_page_holds_its_content_while_lines_land() {
        let tee = RingTee::new(100);
        let mut page = LogPage::new(tee.clone());
        {
            let mut writer = tee.make_writer();
            for i in 0..25 {
                writeln!(writer, "line {i:02}").expect("the ring accepts the line");
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

        // The open frame: the ledger advances to the ring's present
        // (25 lines seen) — from here the pin has something to hold.
        rows_of(&mut page, &mut terminal);

        // Three rows up from the live edge — mid-ring, where the
        // CLAMP holds nothing: the pin alone must hold the window.
        page.scroll_up(3);
        let pinned = rows_of(&mut page, &mut terminal);
        let rule = &pinned[23];
        assert!(
            rule.contains("history ↑ 3"),
            "the rule names the distance: {rule:?}"
        );

        // Five lines land while detached: the body holds, the seat's
        // distance grows by the rows they added (five one-row lines),
        // and the newest line stays below the window.
        {
            let mut writer = tee.make_writer();
            for i in 25..30 {
                writeln!(writer, "line {i:02}").expect("the ring accepts the line");
            }
        }
        let still = rows_of(&mut page, &mut terminal);
        assert!(
            pinned[23].contains("history ↑ 3") && still[23].contains("history ↑ 8"),
            "the seat grew by exactly the landed rows: {:?} → {:?}",
            pinned[23],
            still[23],
        );
        assert_eq!(
            &pinned[1..23] as &[String],
            &still[1..23],
            "the window's content stood still"
        );
        assert!(
            still[1..23].iter().all(|row| !row.contains("line 29")),
            "the newest line stayed below the window"
        );

        // `G` releases the seat: the tail returns and the newest line
        // surfaces without a reopen.
        page.key(crossterm::event::KeyCode::Char('G'));
        let live = rows_of(&mut page, &mut terminal);
        assert!(
            live[23].contains("live tail"),
            "the released seat rides the live edge: {:?}",
            live[23]
        );
        assert!(
            live[1..23].iter().any(|row| row.contains("line 29")),
            "the live tail follows again"
        );
    }

    /// The seat clamps at BOTH ends: over-scrolling up seats the
    /// window on the first rows (the oldest line surfaces, the rule
    /// names the whole retained depth), over-scrolling down releases
    /// to the live tail, and a down-scroll at the live edge stays
    /// there (saturating — no underflow, no wrap).
    #[test]
    fn the_page_scroll_clamps_at_the_oldest_row_and_the_live_edge() {
        let tee = RingTee::new(100);
        let mut page = LogPage::new(tee.clone());
        {
            let mut writer = tee.make_writer();
            for i in 0..30 {
                writeln!(writer, "row {i:02}").expect("the ring accepts the line");
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

        page.scroll_up(1000);
        let top = rows_of(&mut page, &mut terminal);
        assert!(
            top[1..23].iter().any(|row| row.contains("row 00")),
            "the oldest retained row is the window's top"
        );
        assert!(
            top[23].contains("history ↑ 8"),
            "the clamp IS the retained depth: 30 rows − 22: {:?}",
            top[23]
        );

        page.scroll_down(1000);
        let live = rows_of(&mut page, &mut terminal);
        assert!(
            live[1..23].iter().any(|row| row.contains("row 29")),
            "the live edge seats on the newest line"
        );
        assert!(
            live[23].contains("live tail"),
            "the live edge wears no distance: {:?}",
            live[23]
        );

        page.scroll_down(4);
        let steady = rows_of(&mut page, &mut terminal);
        assert_eq!(&live[1..23] as &[String], &steady[1..23]);
        assert_eq!(live[23], steady[23]);
    }

    /// The page step is a bodyful (the settled view), and the pin
    /// cooperates with the clamp: a page past the retained depth
    /// lands ON the clamp, scrolled distance holds across new lines,
    /// and a page down past the live edge saturates there.
    #[test]
    fn the_page_pages_by_the_body_and_holds_across_landings() {
        let tee = RingTee::new(100);
        let mut page = LogPage::new(tee.clone());
        {
            let mut writer = tee.make_writer();
            for i in 0..30 {
                writeln!(writer, "row {i:02}").expect("the ring accepts the line");
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
        rows_of(&mut page, &mut terminal); // the open frame: settles view = 22

        // One page: 22 rows demanded, but the retained depth is 8 —
        // the clamp seats the window on the first rows.
        page.key(crossterm::event::KeyCode::PageUp);
        let paged = rows_of(&mut page, &mut terminal);
        assert!(
            paged[23].contains("history ↑ 8"),
            "a page past the depth lands on the clamp: {:?}",
            paged[23]
        );

        // Three rows down, then two lines land: the body holds and
        // the seat grows by exactly those rows.
        page.key(crossterm::event::KeyCode::Char('j'));
        page.key(crossterm::event::KeyCode::Char('j'));
        page.key(crossterm::event::KeyCode::Char('j'));
        let held = rows_of(&mut page, &mut terminal);
        assert!(held[23].contains("history ↑ 5"), "{:?}", held[23]);
        {
            let mut writer = tee.make_writer();
            writeln!(writer, "row 30").expect("the ring accepts the line");
            writeln!(writer, "row 31").expect("the ring accepts the line");
        }
        let still = rows_of(&mut page, &mut terminal);
        assert_eq!(
            &held[1..23] as &[String],
            &still[1..23],
            "the pin holds a scrolled window too"
        );
        assert!(
            still[23].contains("history ↑ 7"),
            "the seat grew by the landed rows: {:?}",
            still[23]
        );

        // A page down past the live edge saturates there.
        page.key(crossterm::event::KeyCode::PageDown);
        let live = rows_of(&mut page, &mut terminal);
        assert!(
            live[23].contains("live tail"),
            "the page down released the seat: {:?}",
            live[23]
        );
        assert!(
            live[1..23].iter().any(|row| row.contains("row 31")),
            "the live tail shows the newest line"
        );
    }

    /// THE PAGE WEARS ITS RULES: the top rule names the ring (the
    /// title's capacity riding the left slot), the bottom rule
    /// carries the widget's own hint legs and the scroll state —
    /// `live tail` at the edge.
    #[test]
    fn the_page_wears_its_rules() {
        let mut page = LogPage::new(RingTee::new(8));
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
        let screen = rows_of(&mut page, &mut terminal);

        assert!(
            screen[0].starts_with("─══ logging (capacity 8) "),
            "the title rides the top rule: {:?}",
            screen[0]
        );
        assert!(
            screen[23].starts_with("─══ ↑/↓ scroll · G tail "),
            "the legs ride the bottom rule's left slot: {:?}",
            screen[23]
        );
        assert!(
            screen[23].contains(" live tail "),
            "the scroll state rides the right slot: {:?}",
            screen[23]
        );
    }

    /// THE WIDGET RULE'S FACE: the legs speak the house template —
    /// key white, action dim — and NOTHING else: the wheel and the
    /// motions stay unadvertised (the user's word), the rule names
    /// exactly the two legs.
    #[test]
    fn the_widget_rule_names_exactly_its_two_legs_in_the_template_face() {
        let mut page = LogPage::new(RingTee::new(8));
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
        let frame = terminal
            .draw(|frame| {
                let area = frame.area();
                page.render(frame.buffer_mut(), area, None, false, &mut Vec::new());
            })
            .expect("the page renders");
        let screen = &frame.buffer;
        let row: String = (0..screen.area.width)
            .map(|x| screen[(x, 23)].symbol())
            .collect();

        let at = row.find("↑/↓ scroll").expect("the scroll leg");
        let x = row[..at].chars().count() as u16;
        assert_eq!(
            screen[(x, 23)].style().fg,
            Some(Color::White),
            "the key speaks white"
        );
        let action = x + "↑/↓ ".chars().count() as u16;
        assert!(
            screen[(action, 23)]
                .style()
                .add_modifier
                .contains(Modifier::DIM),
            "the action recedes dim"
        );
        assert!(
            !row.contains("wheel") && !row.contains("esc") && !row.contains("j"),
            "the rule is exactly the two legs: {row:?}"
        );
    }

    /// THE FOOTER IS THE PLAIN CHROME: the five legs in the user's
    /// settled order, nothing else — no process verbs, no `z
    /// freeze`, no `g category` — and `R revive` joins under its
    /// gate (crashed corpses exist), dropping when the row cannot
    /// hold it.
    #[test]
    fn the_log_footer_is_the_plain_chrome_face() {
        let mut hits = Vec::new();
        let mut sink = HintSink::new(HintSurface::LogsFooter, None, false, &mut hits);
        let line = LogPage::footer_line(0, 200, 0, 0, &mut sink);
        let text: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(
            text, " q quit · ? hint · s shutdown · c rescan · t theme ",
            "the five legs, the settled order: {text:?}"
        );

        let mut hits = Vec::new();
        let mut sink = HintSink::new(HintSurface::LogsFooter, None, false, &mut hits);
        let line = LogPage::footer_line(2, 200, 0, 0, &mut sink);
        let text: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(
            text, " q quit · R revive · ? hint · s shutdown · c rescan · t theme ",
            "the batch rite joins under its gate: {text:?}"
        );

        let mut hits = Vec::new();
        let mut sink = HintSink::new(HintSurface::LogsFooter, None, false, &mut hits);
        let line = LogPage::footer_line(2, 60, 0, 0, &mut sink);
        let text: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(
            text, " q quit · ? hint · s shutdown · c rescan · t theme ",
            "the rite yields to the row's width: {text:?}"
        );
    }

    /// THE KEYS AND THEIR TWINS: `k`/`j` ride the arrows' step, PgUp
    /// pages a bodyful, `End` and `G` both snap home — and `h`/`l`
    /// are consumed inertly (the arrows' horizontal twins: no walk
    /// exists on this page, the silence is the law until the
    /// filter's walk lands).
    #[test]
    fn the_page_keys_step_page_and_snap_and_the_twins_stay_silent() {
        let tee = RingTee::new(100);
        let mut page = LogPage::new(tee.clone());
        {
            let mut writer = tee.make_writer();
            for i in 0..30 {
                writeln!(writer, "row {i:02}").expect("the ring accepts the line");
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
        rows_of(&mut page, &mut terminal); // view settles at 22

        page.key(crossterm::event::KeyCode::Char('k'));
        assert_eq!(page.offset(), 1, "k climbs one row");
        page.key(crossterm::event::KeyCode::Up);
        assert_eq!(page.offset(), 2, "the arrow rides the same step");
        page.key(crossterm::event::KeyCode::PageUp);
        assert_eq!(page.offset(), 24, "PgUp pages a bodyful");
        page.key(crossterm::event::KeyCode::Char('j'));
        assert_eq!(page.offset(), 23, "j returns one row");
        page.key(crossterm::event::KeyCode::End);
        assert_eq!(page.offset(), 0, "End snaps home");

        page.key(crossterm::event::KeyCode::Up);
        page.key(crossterm::event::KeyCode::Char('h'));
        page.key(crossterm::event::KeyCode::Char('l'));
        assert_eq!(page.offset(), 1, "the horizontal twins stay silent");
        page.key(crossterm::event::KeyCode::PageDown);
        assert_eq!(page.offset(), 0, "PgDown saturates at the live edge");
    }

    /// THE WHEEL KEEPS THE RAW SIGN: the seat scrolls from the
    /// bottom — wheel-up climbs toward the older lines, wheel-down
    /// returns (the pane's own law).
    #[test]
    fn the_wheel_climbs_on_up_and_returns_on_down() {
        let mut page = LogPage::new(RingTee::new(8));
        page.wheel(3);
        assert_eq!(page.offset(), 3, "wheel-up climbs");
        page.wheel(-2);
        assert_eq!(page.offset(), 1, "wheel-down returns");
        page.wheel(-5);
        assert_eq!(page.offset(), 0, "the return saturates at the edge");
    }
}
