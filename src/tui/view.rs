//! The widget drawer: one frame's geometry — the tab strip, the horde
//! strip, the monitor pane (or the dashboard's two halves), the
//! footer row — plus the pure helpers the frame and
//! the diary glass share (the footer lines, the severity palette, the
//! wrap accounting).

use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui::layout::Constraint;
use ratatui::layout::Layout;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use tracing::Level;
use tui_term::widget::PseudoTerminal;
use unicode_truncate::UnicodeTruncateStr;

use crate::util::logging::LogLine;

use super::dashboard;
use super::driver::DashboardDriver;
use super::driver::Half;
use super::driver::Tab;
use super::monitor::Monitor;
use super::monitor::bottom_border;
use super::monitor::process_hints;
use super::monitor::top_border;
use super::monitor::truncate_spans;
use super::session::Session;
use super::term::PaneScreen;
use super::theme;

/// Split `text` into rows of at most `width` display cells, grapheme- and
/// width-aware. THE WRAP IS THE ACCOUNTING: every chunk renders as
/// exactly one row, so the tail-follow math below never predicts what
/// ratatui would do — we own the wrap outright (hard, terminal-style,
/// like every other surface this project renders through, from the CLI's
/// passthrough to the vt100 monitor). Ring text is ANSI-free by
/// construction (the styled-chrome boundary), so cell widths are trustworthy.
pub(super) fn wrap_chunks(text: &str, width: u16) -> Vec<&str> {
    if width == 0 {
        return vec![text];
    }
    let mut chunks = Vec::new();
    let mut rest = text;
    loop {
        let (chunk, _) = rest.unicode_truncate(width as usize);
        if chunk.is_empty() && !rest.is_empty() {
            // A lone grapheme wider than the whole pane: give it its own
            // row and force-advance — the renderer clips the spill.
            let boundary = rest
                .char_indices()
                .nth(1)
                .map(|(index, _)| index)
                .unwrap_or(rest.len());
            chunks.push(&rest[..boundary]);
            rest = &rest[boundary..];
        } else {
            chunks.push(chunk);
            rest = &rest[chunk.len()..];
        }
        if rest.is_empty() {
            return chunks;
        }
    }
}

/// The diary's body: the ring's tail as pre-wrapped rows, newest at the
/// bottom. The view is a contiguous suffix of the ring — older lines
/// drop whole rather than break the story — with one concession: a
/// newest line longer than the glass shows its LAST rows, the way a
/// terminal at the bottom does, so the event being watched is never
/// fully hidden. Wrapping means one log line can occupy several rows;
/// accounting rides [`wrap_chunks`], never a prediction. Shared by the
/// log modal's glass (the render site the old pane
/// retired into).
pub(super) fn tail_rows<'a>(lines: &'a [LogLine], view: usize, width: u16) -> Vec<Line<'a>> {
    if view == 0 {
        return Vec::new();
    }
    let mut rows: Vec<Line<'a>> = Vec::with_capacity(view);
    for line in lines.iter().rev() {
        let mut chunks = wrap_chunks(&line.text, width);
        if rows.len() + chunks.len() > view {
            if rows.is_empty() {
                chunks.drain(..chunks.len() - view);
            } else {
                break;
            }
        }
        let style = severity_style(line.level);
        rows.extend(
            chunks
                .into_iter()
                .rev()
                .map(|chunk| Line::styled(chunk, style)),
        );
    }
    rows.reverse();
    rows
}

/// The diary's FULL wrapped grid at this width: every line wrapped
/// into rows, oldest first, each row wearing its line's severity.
/// The live tail ([`tail_rows`]) is a suffix view of this with
/// terminal concessions (whole lines at the top edge, the watched
/// event's last rows at the bottom); a DETACHED scroll window
/// reads the grid straight — rows cut at the glass edges the way a
/// pager cuts a page. Shared with the log modal's scroll math, whose
/// clamp and pin both count these rows.
pub(super) fn diary_rows<'a>(lines: &'a [LogLine], width: u16) -> Vec<Line<'a>> {
    let mut rows = Vec::new();
    for line in lines {
        let style = severity_style(line.level);
        rows.extend(
            wrap_chunks(&line.text, width)
                .into_iter()
                .map(|chunk| Line::styled(chunk, style)),
        );
    }
    rows
}

/// The severity palette: the role semantics, spoken in ratatui
/// styles — alarms red+bold (`error`), warnings yellow (the transit
/// yellow of a message that is not yet a failure), the common INFO case
/// speaks uncolored, and DEBUG/TRACE recede dim. Roles, not surfaces:
/// a re-theme revises this one function.
fn severity_style(level: Level) -> Style {
    match level {
        Level::ERROR => Style::new().fg(theme::ERROR).add_modifier(Modifier::BOLD),
        Level::WARN => Style::new().fg(theme::WARN),
        Level::DEBUG | Level::TRACE => Style::new().add_modifier(Modifier::DIM),
        Level::INFO => Style::new(),
    }
}

/// The window's fixed chrome, in rows: the tab strip takes the
/// topmost row (both screens' landing labels), the horde summary the
/// next (the world at a glance), the monitor pane spends a row on
/// each of its borders and the footer takes the bottom row. The old
/// logging pane retired —
/// the ring's only render site is the `d` modal now. The
/// auto-exec'er (`rpc::summon`)
/// subtracts [`CHROME_ROWS`] from ITS terminal height before passing
/// `--default-parser-row` to the daemon, so a same-sized window shows a
/// child's screen border-to-border — no instant scrollback, no clipped
/// tail. The sum is compile-checked against the layout below; change
/// the layout here or the launcher's default geometry lies.
const STRIP_ROWS: u16 = 1;
const FOOTER_ROWS: u16 = 1;
pub const CHROME_ROWS: u16 = STRIP_ROWS + FOOTER_ROWS + 3; // + horde row + top/bottom rules

/// The monitor page's keybinding footer — the GLOBAL chrome only:
/// `q quit · tab procs · R restart crashed · z freeze · L logs`. The
/// chosen process's own verbs left for the output panel's bottom
/// rule — their state-adaptive gates live at [`process_hints`]' home
/// now. The footer speaks what works on
/// either screen. `R restart crashed` joins only when crashed
/// corpses exist somewhere in the world — the verb is GLOBAL, it
/// needs no chosen process — AND the row still holds the whole line
/// with it: the leg yields to the budget (the wheel's precedent,
/// measured — an unadvertised-but-mapped verb still speaks its
/// refusal if pressed). The freeze is the monitor's own (`z` holds
/// still HERE). `s shutdown` is the daemon's goodbye — GLOBAL like
/// the batch rite, either screen speaks it, and its confirm glass is
/// the deliberate step between the key and the wire; the leg sits in
/// the base row and yields to the budget like every leg (the row
/// must hold the line it makes). The legs speak
/// [`crate::tui::hint`]'s template — the TEXT is the E2E needles'
/// law, only the spans carry the split. Pure — the draw feeds it the
/// crash census and the row's width; the unit tests pin every
/// state's exact line.
fn footer_line(crashed: usize, width: u16) -> Line<'static> {
    let mut legs: Vec<(&str, &str)> = vec![
        ("q", "quit"),
        ("tab", "procs"),
        ("z", "freeze"),
        ("L", "logs"),
    ];
    // The goodbye's leg joins when the row can hold it (the budget's
    // own check — the base row is chrome, the leg is a claim).
    let mut with_shutdown = legs.clone();
    with_shutdown.push(("s", "shutdown"));
    if crate::tui::hint::width(&crate::tui::hint::padded(&with_shutdown)) <= width as usize {
        legs = with_shutdown;
    }
    if crashed > 0 {
        let mut with_batch = legs.clone();
        with_batch.insert(2, ("R", "restart crashed"));
        if crate::tui::hint::width(&crate::tui::hint::padded(&with_batch)) <= width as usize {
            legs = with_batch;
        }
    }
    Line::from(crate::tui::hint::padded(&legs))
}

/// The dashboard page's keybinding footer — its own navigation plus
/// the global chrome: `q quit · tab focus · up/down scroll · enter
/// menu · R restart crashed · L logs`. `enter menu` names the
/// dashboard's one dispatch surface — the selected row's verb menu
/// (the selection itself rides the table half; Up/Down walk it, the
/// wheel scrolls) — and rides the TABLE half's focus: Enter is the
/// table half's key (the tree half's is unmapped), so the hint only
/// speaks where the verb can work (the keybind-table law).
/// `R restart crashed` joins only when crashed corpses exist
/// somewhere in the world — the batch rite is daemon-wide, it needs
/// no selection — AND the row holds the line (the budget's law,
/// [`footer_line`]'s own). The monitor's chosen verbs stay
/// unadvertised here — the chosen pane is not the dashboard's story;
/// the menu carries the ROW's verbs instead, state-appropriate, and
/// the freeze has no dashboard key (`z` holds still on the monitor
/// only). `s shutdown` sits in the base row — the goodbye is GLOBAL
/// chrome like `L logs`, its confirm glass the deliberate step
/// between the key and the wire — yielding to the budget like every
/// leg ([`footer_line`]'s own law; the batch rite's check runs
/// after, so the row's scarcest cells go to the permanent legs
/// first). Pure — the unit tests pin the line.
fn dashboard_footer_line(crashed: usize, menu_live: bool, width: u16) -> Line<'static> {
    let mut legs: Vec<(&str, &str)> = vec![("q", "quit"), ("tab", "focus"), ("up/down", "scroll")];
    if menu_live {
        legs.push(("enter", "menu"));
    }
    legs.push(("L", "logs"));
    // The goodbye's leg joins when the row can hold it — and its
    // check runs BEFORE the batch rite's, so the row's scarcest
    // cells go to the permanent legs first.
    let mut with_shutdown = legs.clone();
    with_shutdown.push(("s", "shutdown"));
    if crate::tui::hint::width(&crate::tui::hint::padded(&with_shutdown)) <= width as usize {
        legs = with_shutdown;
    }
    if crashed > 0 {
        let mut with_batch = legs.clone();
        with_batch.insert(3, ("R", "restart crashed"));
        if crate::tui::hint::width(&crate::tui::hint::padded(&with_batch)) <= width as usize {
            legs = with_batch;
        }
    }
    Line::from(crate::tui::hint::padded(&legs))
}

/// One frame (the layout's geometry): the tab strip speaks the
/// topmost row — `[1] dashboard · [2] monitor: <aimed>`, the active
/// tab bold, every label a click target (the rects land in the
/// session for the mouse dispatch) — then the horde summary speaks
/// its row (`● N alive · ○↔◉ N in-progress · ◉ N crashed · ○ N
/// idle`, the world at a glance, each bucket wearing its glyph, the
/// crashed report's home), then the ACTIVE SCREEN fills
/// everything above the footer: the monitor's composed rules around
/// the chosen process's screen, or the dashboard's two halves (the
/// tree, the catalog table), and the keybinding footer as the
/// bottom-most row (the monitor's state-adaptive line, or the
/// dashboard's read-only set). The old logging
/// pane retired: the ring's only render site is the `d`
/// modal, which floats over this frame when it is up. A refused control verb speaks in the footer's
/// place (the themed error in the footer) until the next
/// keypress acknowledges it — walking its window when the prose is
/// wide (the carousel), static when it fits; an open modal floats last, over
/// everything. The monitor follows its child by construction: the
/// parsers fill from the fan-out tasks, the strip re-syncs on
/// lifecycle events and the humanize-boundary beat, and every wake
/// paints the pane fresh. The wheel scrolls the pane through the
/// child's history — or, while the diary is up, the diary itself
/// (the seat's law) — the bottom rule naming the position (`live
/// tail` / `history ↑ N`); on the dashboard the wheel scrolls the
/// half under the cursor and Up/Down the focused half. `q` quits,
/// `z` freezes, Tab toggles the process dropdown (monitor) or the
/// half focus (dashboard), `1`/`2` and a label click switch tabs,
/// `space` the preset picker, `p` pins and unpins (the state-adaptive
/// verb), `r` restarts. The footer itself is state-adaptive: the
/// keybinding hints appear only where the verb can work, per
/// [`footer_line`]. The
/// modal rides the mutable seat: the scroll math settles inside
/// the render, the one site that always runs.
pub(super) fn draw<B: Backend>(
    terminal: &mut Terminal<B>,
    monitor: &mut Monitor,
    dashboard: &mut DashboardDriver,
    state: &mut Session,
) -> Result<(), B::Error> {
    let completed = terminal.draw(|frame| {
        let area = frame.area();
        let [strip_area, horde_area, content_area, footer_area] = page_layout(area);

        // THE PAGE'S WASH: the whole frame first painted the splash's
        // backdrop — the field every layer stands on. The chrome
        // (strip, horde, rules, footer) speaks fg-only spans, so the
        // wash shows through; the sections that own a floor (the
        // monitor's pane, the dashboard's halves, the dialog glasses)
        // recess onto the panel's darker shade over it.
        frame
            .buffer_mut()
            .set_style(area, Style::new().bg(theme::PAGE));

        // THE TAB STRIP: both screens' topmost row — the labels,
        // the active one bold; the click rects land in the
        // session (the geometry settles inside the render, the
        // one site that always runs).
        let (strip_spans, strip_hits) =
            dashboard::strip(state.active, monitor.chosen.as_ref(), strip_area);
        state.strip_hits = strip_hits;
        frame.render_widget(
            Paragraph::new(Line::from(truncate_spans(&strip_spans, strip_area.width))),
            strip_area,
        );

        // The horde summary: one borderless line — the world at a
        // glance: `● N alive · ○↔◉ N in-progress · ◉ N crashed ·
        // ○ N idle`, each bucket wearing its glyph beside its
        // count, only the non-empty ones spending cells. The
        // in-flight glyph walks the throbber's two frames off the
        // world's shared throb tick (the tree rows' counter —
        // every pulse on either page advances it once). The
        // crashed report lives HERE; the strip below stays bare.
        // Pre-truncated through the rule's own cut.
        let horde = Line::from(truncate_spans(
            &monitor.horde_spans(dashboard.throb_tick),
            horde_area.width,
        ));
        frame.render_widget(Paragraph::new(horde), horde_area);

        // THE ACTIVE SCREEN: the monitor's pane, or the
        // dashboard's halves. The hidden screen is simply not
        // drawn — its state lives in its driver.
        match state.active {
            Tab::Monitor => {
                // The arm becomes the flight (if one stands) before
                // anything renders — the dissolve overlays the fresh
                // body this very frame.
                monitor.swap.begin();
                // The monitor pane: composed rules — the live-state
                // strip rides the top rule, the scroll state the bottom
                // (the rule grammar): caps and `=` fill dim, the information keeping its
                // own styles, no side junk — which the freeze (17)
                // hardcopies verbatim. No `Block`: the body is the span
                // between the two rule rows, drawn by hand.
                let top = top_border(Some(&monitor.info_spans()), content_area.width);
                frame.render_widget(Paragraph::new(top), content_area);
                // The panel's hint legs: the chosen process's own
                // verbs, state-adaptive — no chosen, no hints (the
                // rule runs bare to its scroll word).
                let hints = process_hints(monitor.chosen_summary());
                let body = panel_body(content_area);
                // THE PANEL'S FLOOR: the body recessed one shade below
                // the page — the distinction the wash serves. The pane
                // paints over it (the vt100 mapping lands the child's
                // default backgrounds ON this floor), and a quiet pane
                // — no screen yet — keeps the bare floor between its
                // rules.
                frame
                    .buffer_mut()
                    .set_style(body, Style::new().bg(theme::PANEL));
                if let Some(parser) = monitor.chosen_screen() {
                    let guard = parser.lock();
                    // The scroll state reads under THIS lock — the ruling:
                    // the bottom rule names exactly the window the body
                    // renders, one consistent snapshot.
                    let bottom = bottom_border(
                        hints.as_deref(),
                        guard.screen().scrollback(),
                        content_area.width,
                    );
                    let pane = PaneScreen::new(guard.screen(), body.height, body.width);
                    frame.render_widget(PseudoTerminal::new(&pane), body);
                    frame.render_widget(
                        Paragraph::new(bottom),
                        Rect {
                            y: content_area.y + content_area.height.saturating_sub(1),
                            height: 1,
                            ..content_area
                        },
                    );
                } else {
                    let bottom = bottom_border(hints.as_deref(), 0, content_area.width);
                    frame.render_widget(
                        Paragraph::new(bottom),
                        Rect {
                            y: content_area.y + content_area.height.saturating_sub(1),
                            height: 1,
                            ..content_area
                        },
                    );
                }
                // THE SWAP'S FLIGHT: the frozen body stamped over
                // the fresh render, one real-time notch eaten — the
                // frame dt (not the draw count) drives it, so a
                // redraw burst never fast-forwards the dissolve. A
                // resize mid-flight abandons (the frozen rect no
                // longer names the body — the fresh body stands);
                // a finished flight concludes and owes the heal
                // beat that paints this fresh body next pass.
                let dt = monitor.swap.frame_dt();
                let stale = monitor
                    .swap
                    .flight()
                    .is_some_and(|flight| flight.rect_moved(body));
                if stale {
                    monitor.swap.abandon();
                } else if let Some(flight) = monitor.swap.flight() {
                    let buf = frame.buffer_mut();
                    flight.overlay(buf);
                    flight.step(buf, dt);
                    if flight.is_done() {
                        monitor.swap.conclude();
                    }
                }
            }
            Tab::Dashboard => {
                // The frame copies out first: the driver is
                // borrowed mutably for the geometry write-back,
                // and the render reads the snapshot.
                let latest = dashboard.latest.clone();
                dashboard::render(
                    frame,
                    content_area,
                    &monitor.summaries,
                    &latest,
                    monitor.glyphs,
                    dashboard,
                );
            }
        }

        // The footer: the window's mapped controls, one row — or
        // the last refusal's line, red (a 409's prose has no
        // manners). The note is a carousel: a WIDE
        // prose walks its printable window (the loop advances it
        // on the stored deadline; this render only reads the
        // current seat), a short one sits static. Controls return
        // on the next keypress. Each page's own set rides under
        // the note: the monitor's global chrome, or the
        // dashboard's navigation set — both in the hint
        // template's spans.
        let footer = match state.note.as_ref() {
            Some(note) => {
                let text = note.visible(footer_area.width.saturating_sub(2) as usize);
                Line::styled(text, Style::new().fg(theme::ERROR))
            }
            None => match state.active {
                Tab::Monitor => footer_line(monitor.failed_count(), footer_area.width),
                Tab::Dashboard => dashboard_footer_line(
                    monitor.failed_count(),
                    dashboard.focus == Half::Table,
                    footer_area.width,
                ),
            },
        };
        frame.render_widget(Paragraph::new(footer), footer_area);

        // The modal floats LAST, over everything (a centered
        // modal list overlay) — the loop's own arms keep the world
        // spinning underneath it. The dropdown repaints its rows
        // from the synced summaries every frame — the live
        // chooser; the picker and diary paint from their owned
        // truths.
        if let Some(kind) = state.modal.as_mut() {
            kind.render(frame, area, &monitor.summaries, monitor.glyphs);
        }
    })?;

    // THE SWAP'S STASH: the body's cells as this paint left them —
    // the next arm's dissolve freezes exactly what the operator sees.
    // Only the monitor paints a panel; the dashboard's halves are no
    // one's frozen body.
    if state.active == Tab::Monitor {
        let [_, _, content_area, _] = page_layout(completed.area);
        monitor
            .swap
            .stash(completed.buffer, panel_body(content_area));
    }
    Ok(())
}

/// The page's four bands: the strip, the horde line, the content (the
/// monitor's panel or the dashboard's halves), the footer. One solve —
/// the render's closure and the swap's stash read the same truth.
fn page_layout(area: Rect) -> [Rect; 4] {
    Layout::vertical([
        Constraint::Length(STRIP_ROWS),
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(FOOTER_ROWS),
    ])
    .areas(area)
}

/// The panel's body: the content minus its two rule rows — the top
/// and bottom borders stay put while the pane dissolves.
fn panel_body(content: Rect) -> Rect {
    Rect {
        x: content.x,
        y: content.y + 1,
        width: content.width,
        height: content.height.saturating_sub(2),
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Modifier;
    use ratatui::style::Style;

    use super::DashboardDriver;
    use super::Monitor;
    use super::Session;
    use super::Tab;
    use super::dashboard_footer_line;
    use super::draw;
    use super::footer_line;
    use super::severity_style;
    use super::tail_rows;
    use super::theme;
    use super::wrap_chunks;
    use crate::util::logging::LogLine;
    use ratatui::text::Line;
    use tracing::Level;

    fn log(text: &str) -> LogLine {
        LogLine {
            level: Level::INFO,
            text: text.to_owned(),
        }
    }

    /// The footers speak the hint template: the key spans WHITE, the
    /// action spans dim — the split the TestBackend pins see (the
    /// text is the E2E needles' law and carries no split).
    #[test]
    fn the_footers_wear_the_template_on_their_spans() {
        let footer = footer_line(0, 80);
        let key = footer
            .spans
            .iter()
            .find(|span| span.content == "q")
            .expect("the quit key speaks");
        assert_eq!(
            key.style.fg,
            Some(theme::KEY),
            "the key speaks the key white"
        );
        let action = footer
            .spans
            .iter()
            .find(|span| span.content.contains("quit"))
            .expect("the quit action speaks");
        assert!(
            action.style.fg.is_none() && action.style.add_modifier.contains(Modifier::DIM),
            "the action recedes dim"
        );
        let separator = footer
            .spans
            .iter()
            .find(|span| span.content == " · ")
            .expect("the separator speaks");
        assert!(separator.style.add_modifier.contains(Modifier::DIM));
    }

    /// The monitor page's footer: the GLOBAL chrome only — the
    /// chosen process's own verbs live at the panel rule's left slot
    /// now ([`process_hints`]' tests own their gates). `s shutdown`
    /// sits in the base row (the goodbye is global chrome); `R
    /// restart crashed` joins only where corpses exist, the budget
    /// yielding it (the row must hold the line it makes).
    #[test]
    fn the_footer_without_a_chosen_process_speaks_only_the_always_set() {
        assert_eq!(
            footer_line(0, 80)
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>(),
            " q quit · tab procs · z freeze · L logs · s shutdown ",
        );
    }

    #[test]
    fn the_footer_offers_the_batch_rite_where_crashes_exist_and_the_row_holds_it() {
        let text = |line: Line<'static>| -> String {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        };
        // The census speaks: the global verb rides the row.
        assert_eq!(
            text(footer_line(1, 80)),
            " q quit · tab procs · R restart crashed · z freeze · L logs · s shutdown ",
        );
        // No census, no batch leg.
        assert_eq!(
            text(footer_line(0, 80)),
            " q quit · tab procs · z freeze · L logs · s shutdown ",
        );
        // THE BUDGET LAW, BOTH LEGS: the base row with `s shutdown`
        // is 53 cells — a 52-col row yields the goodbye whole, the
        // 53-col one holds it. The batch line with `s` aboard is 73
        // cells — a 72-col row yields R (the goodbye's slot is the
        // scarcer claim), the 73-col row holds both.
        assert_eq!(
            text(footer_line(0, 52)),
            " q quit · tab procs · z freeze · L logs ",
            "the goodbye yields to the budget"
        );
        assert_eq!(
            text(footer_line(0, 53)),
            " q quit · tab procs · z freeze · L logs · s shutdown ",
            "the wider row holds the goodbye"
        );
        assert_eq!(
            text(footer_line(1, 72)),
            " q quit · tab procs · z freeze · L logs · s shutdown ",
            "the batch leg yields before the goodbye"
        );
        assert_eq!(
            text(footer_line(1, 73)),
            " q quit · tab procs · R restart crashed · z freeze · L logs · s shutdown ",
            "the widest row holds both"
        );
    }

    /// The dashboard's footer: its navigation, the menu hint (the
    /// dashboard's one dispatch surface — the selected row's verb
    /// menu — riding the TABLE half's focus: the tree half's Enter is
    /// unmapped, the hint only where the verb can work), and the
    /// global chrome — `R restart crashed` riding the census with the
    /// budget's law (the batch rite is daemon-wide, no selection
    /// needed). The freeze is NOT here: the dashboard has nothing to
    /// freeze (`z` holds still on the monitor only), and the
    /// monitor's chosen verbs stay unadvertised (the keybind-table
    /// law — the dashboard shows no pane to act on).
    #[test]
    fn the_dashboard_footer_speaks_its_set() {
        let text = |line: Line<'static>| -> String {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect()
        };
        // The table half owns the menu: the leg speaks there...
        assert_eq!(
            text(dashboard_footer_line(0, true, 80)),
            " q quit · tab focus · up/down scroll · enter menu · L logs · s shutdown "
        );
        // ...and hides under the tree half — Enter is unmapped there.
        assert_eq!(
            text(dashboard_footer_line(0, false, 80)),
            " q quit · tab focus · up/down scroll · L logs · s shutdown "
        );
        // The census speaks; the batch leg rides before the menu
        // hint — but the goodbye's slot is the scarcer claim: at 80
        // columns the full line cannot hold both, and the census leg
        // yields (the monitor footer still speaks it; the batch rite
        // keeps its row there).
        assert_eq!(
            text(dashboard_footer_line(1, true, 80)),
            " q quit · tab focus · up/down scroll · enter menu · L logs · s shutdown ",
            "the goodbye holds its slot; the batch leg yields"
        );
        // Menu-less, the batch leg keeps its nav slot — and both fit.
        assert_eq!(
            text(dashboard_footer_line(1, false, 80)),
            " q quit · tab focus · up/down scroll · R restart crashed · L logs · s shutdown "
        );
        // The budget law, re-measured: the menu-less full line with
        // the batch leg is 79 cells — an 78-col row yields it, the
        // 79-col one holds it. The goodbye's own boundary sits at 72
        // with the menu live: a 71-col row yields it too.
        assert_eq!(
            text(dashboard_footer_line(1, false, 78)),
            " q quit · tab focus · up/down scroll · L logs · s shutdown ",
            "the batch leg yields to the budget"
        );
        assert_eq!(
            text(dashboard_footer_line(1, false, 79)),
            " q quit · tab focus · up/down scroll · R restart crashed · L logs · s shutdown ",
            "the wider row holds the leg"
        );
        assert_eq!(
            text(dashboard_footer_line(0, true, 71)),
            " q quit · tab focus · up/down scroll · enter menu · L logs ",
            "the goodbye yields to the budget here too"
        );
        assert_eq!(
            text(dashboard_footer_line(0, true, 72)),
            " q quit · tab focus · up/down scroll · enter menu · L logs · s shutdown ",
            "the wider row holds the goodbye"
        );
    }

    #[test]
    fn a_short_line_is_one_row() {
        assert_eq!(wrap_chunks("hello", 78), vec!["hello"]);
        assert_eq!(
            wrap_chunks("", 78),
            vec![""],
            "an empty line still renders one row"
        );
    }

    #[test]
    fn a_long_line_splits_at_the_cell_width_without_loss() {
        let text = "x".repeat(200);
        let chunks = wrap_chunks(&text, 78);
        assert_eq!(chunks.len(), 3, "78 + 78 + 44");
        assert_eq!(chunks[0].len(), 78);
        assert_eq!(chunks[1].len(), 78);
        assert_eq!(chunks[2].len(), 44);
        assert_eq!(chunks.concat(), text, "the wrap loses nothing");
    }

    #[test]
    fn wide_graphemes_count_two_cells_and_never_split() {
        // 你 is two cells wide: a width-3 pane fits one per row.
        assert_eq!(wrap_chunks("你好", 4), vec!["你好"]);
        assert_eq!(wrap_chunks("你好", 3), vec!["你", "好"]);
        // A grapheme wider than the whole pane still advances — one
        // row of its own, never an infinite loop.
        assert_eq!(wrap_chunks("你", 1), vec!["你"]);
    }

    #[test]
    fn the_tail_shows_the_newest_whole_lines_in_order() {
        let lines = vec![log("one"), log("two"), log("three")];
        let rows = tail_rows(&lines, 2, 78);
        let text: Vec<_> = rows.iter().map(|row| row.to_string()).collect();
        assert_eq!(
            text,
            vec!["two", "three"],
            "a contiguous suffix, newest last"
        );
    }

    #[test]
    fn a_line_that_cannot_fit_whole_is_dropped_not_split() {
        // The middle line needs three rows; two are free after the
        // newest — the whole line steps aside (older content would
        // misorder the story), the newest stays.
        let lines = vec![log("old"), log("a b c d e f g h i j"), log("new")];
        let rows = tail_rows(&lines, 3, 6);
        let text: Vec<_> = rows.iter().map(|row| row.to_string()).collect();
        assert_eq!(text, vec!["new"]);
    }

    #[test]
    fn a_newest_line_longer_than_the_pane_shows_its_last_rows() {
        // A terminal at the bottom: the event being watched keeps its
        // tail visible even when it alone overflows the pane.
        let lines = vec![log("0123456789")];
        let rows = tail_rows(&lines, 3, 3);
        let text: Vec<_> = rows.iter().map(|row| row.to_string()).collect();
        assert_eq!(text, vec!["345", "678", "9"]);
    }

    #[test]
    fn the_severity_style_rides_every_wrapped_row() {
        let lines = vec![LogLine {
            level: Level::ERROR,
            text: "loud loud loud loud loud loud".to_owned(),
        }];
        let rows = tail_rows(&lines, 10, 10);
        assert!(rows.len() > 1, "the line wrapped: {:?}", rows.len());
        for row in &rows {
            assert_eq!(row.style, severity_style(Level::ERROR));
        }
    }

    #[test]
    fn an_empty_viewport_renders_nothing() {
        let lines = vec![log("one")];
        assert!(tail_rows(&lines, 0, 78).is_empty());
    }

    #[test]
    fn the_severity_palette_names_its_meanings() {
        // The role semantics in ratatui clothes: alarms loud,
        // warnings the message-yellow, INFO uncolored, the quiet tail
        // dim.
        let error = severity_style(Level::ERROR);
        assert_eq!(error.fg, Some(theme::ERROR));
        assert!(error.add_modifier.contains(Modifier::BOLD));

        assert_eq!(severity_style(Level::WARN).fg, Some(theme::WARN));

        assert_eq!(
            severity_style(Level::INFO),
            Style::new(),
            "the common case speaks uncolored"
        );

        for quiet in [Level::DEBUG, Level::TRACE] {
            let style = severity_style(quiet);
            assert_eq!(style.fg, None);
            assert!(style.add_modifier.contains(Modifier::DIM));
        }
    }

    /// THE WASH, pinned at the cells: drawn through the real `draw`
    /// (a TestBackend, no daemon), the chrome — strip, horde, both
    /// rules, footer — rides the splash's backdrop while the
    /// monitor's body recesses onto the panel's darker floor, screen
    /// or no screen (a quiet pane keeps the bare floor between its
    /// rules). The page/panel distinction, the theme's whole point.
    #[test]
    fn the_page_washes_and_the_panel_recesses() {
        let mut monitor = Monitor::fixture(vec![], None);
        let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[]);
        let mut session = Session::new(
            std::sync::Arc::new(parking_lot::Mutex::new(None)),
            Tab::Monitor,
        );

        let backend = TestBackend::new(40, 12);
        let mut terminal = Terminal::new(backend).expect("the test terminal");
        draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");

        // 12 rows: 0 the strip, 1 the horde, 2 the top rule, 3..10
        // the body (no screen — the bare floor), 10 the bottom rule,
        // 11 the footer.
        let buffer = terminal.backend().buffer();
        let bg = |x: u16, y: u16| buffer[(x, y)].bg;
        assert_eq!(bg(0, 0), theme::PAGE, "the strip rides the page");
        assert_eq!(bg(0, 1), theme::PAGE, "the horde rides the page");
        assert_eq!(bg(0, 2), theme::PAGE, "the top rule rides the page");
        assert_eq!(bg(0, 3), theme::PANEL, "the body's top-left recesses");
        assert_eq!(bg(39, 9), theme::PANEL, "the body's bottom-right recesses");
        assert_eq!(bg(0, 10), theme::PAGE, "the bottom rule rides the page");
        assert_eq!(bg(0, 11), theme::PAGE, "the footer rides the page");
    }
}
