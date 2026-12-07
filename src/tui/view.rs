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
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use tui_term::widget::PseudoTerminal;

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

/// The window's fixed chrome, in rows: the tab strip takes the
/// topmost row (both screens' landing labels), the horde summary the
/// next (the world at a glance), the monitor pane spends a row on
/// each of its borders and the footer takes the bottom row. The old
/// logging pane retired —
/// the ring's only render site is the `L` modal now. The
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
/// `q quit · tab procs · space presets · z freeze · L logs`. The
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
        ("space", "presets"),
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
        with_batch.insert(3, ("R", "restart crashed"));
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
/// pane retired: the ring's only render site is the `L`
/// modal, which floats over this frame when it is up. A refused control verb speaks in the footer's
/// place (the themed error in the footer) until the next
/// keypress acknowledges it — walking its window when the prose is
/// wide (the carousel), static when it fits; an open modal floats last, over
/// everything, and the footer tells the truth under it — a
/// toggleable modal's own leg, or a blank row under the
/// non-toggleable kinds. The monitor follows its child by construction: the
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
        // THE INDENT: the line rides at x + 4 — the block titles'
        // own column — and the truncation budget follows (the
        // rule's own cut, four cells short).
        let horde_x = 4;
        let horde = Line::from(truncate_spans(
            &monitor.horde_spans(dashboard.throb_tick),
            horde_area.width.saturating_sub(horde_x),
        ));
        frame.render_widget(
            Paragraph::new(horde),
            Rect {
                x: horde_area.x + horde_x,
                width: horde_area.width.saturating_sub(horde_x),
                ..horde_area
            },
        );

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
                    state.modal.is_some(),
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
        // template's spans. And UNDER A MODAL the footer tells
        // the truth: a modal owns the keyboard, so the row
        // advertises only what still answers — a toggleable modal
        // keeps its own closing key's leg ([`modal::Kind::
        // toggle_leg`]), a non-toggleable one (the verb menu, the
        // progress dialog, the confirm glass) blanks the row
        // whole; the note, when one stands, still wins.
        let footer = match state.note.as_ref() {
            Some(note) => {
                let text = note.visible(footer_area.width.saturating_sub(2) as usize);
                Line::styled(text, Style::new().fg(theme::ERROR))
            }
            None => {
                if let Some(leg) = state.modal.as_ref().and_then(|kind| kind.toggle_leg()) {
                    Line::from(crate::tui::hint::padded(&[leg]))
                } else if state.modal.is_some() {
                    Line::from("")
                } else {
                    match state.active {
                        Tab::Monitor => footer_line(monitor.failed_count(), footer_area.width),
                        Tab::Dashboard => dashboard_footer_line(
                            monitor.failed_count(),
                            dashboard.focus == Half::Table,
                            footer_area.width,
                        ),
                    }
                }
            }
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

    use super::DashboardDriver;
    use super::Monitor;
    use super::Session;
    use super::Tab;
    use super::dashboard_footer_line;
    use super::draw;
    use super::footer_line;
    use super::theme;
    use crate::cli::glyphs::Glyphs;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::tui::modal::ConfirmAction;
    use crate::tui::modal::Kind;
    use ratatui::text::Line;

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
    /// now ([`process_hints`]' tests own their gates). `space
    /// presets` joined the base (the keybind is real; the footer
    /// speaks it), `s shutdown` sits there too (the goodbye is
    /// global chrome); `R restart crashed` joins only where corpses
    /// exist, the budget yielding it (the row must hold the line it
    /// makes).
    #[test]
    fn the_footer_without_a_chosen_process_speaks_only_the_always_set() {
        assert_eq!(
            footer_line(0, 80)
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>(),
            " q quit · tab procs · space presets · z freeze · L logs · s shutdown ",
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
        // The census speaks — but the base row grew `space presets`
        // and the budget now governs: the full line (base + the
        // goodbye + the batch leg) is 89 cells, so an 80-col row
        // yields the batch leg whole. An unadvertised-but-mapped
        // verb still works — `R` answers its keybind-table law even
        // where the row cannot carry its words.
        assert_eq!(
            text(footer_line(1, 80)),
            " q quit · tab procs · space presets · z freeze · L logs · s shutdown ",
            "the batch leg yields to the budget at 80"
        );
        // No census, no batch leg.
        assert_eq!(
            text(footer_line(0, 80)),
            " q quit · tab procs · space presets · z freeze · L logs · s shutdown ",
        );
        // THE BUDGET LAW, BOTH LEGS: the base row with `space
        // presets` is 56 cells, with `s shutdown` 69 — a 68-col row
        // yields the goodbye whole, the 69-col one holds it. The
        // batch line with everything aboard is 89 cells — an 88-col
        // row yields R (the goodbye's slot is the scarcer claim),
        // the 89-col row holds all of it.
        assert_eq!(
            text(footer_line(0, 55)),
            " q quit · tab procs · space presets · z freeze · L logs ",
            "the goodbye yields to the budget"
        );
        assert_eq!(
            text(footer_line(0, 69)),
            " q quit · tab procs · space presets · z freeze · L logs · s shutdown ",
            "the wider row holds the goodbye"
        );
        assert_eq!(
            text(footer_line(1, 88)),
            " q quit · tab procs · space presets · z freeze · L logs · s shutdown ",
            "the batch leg yields before the goodbye"
        );
        assert_eq!(
            text(footer_line(1, 89)),
            " q quit · tab procs · space presets · R restart crashed · z freeze · L logs · s shutdown ",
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

    /// THE HORDE'S INDENT, against the real `draw`: the summary line
    /// rides at x + 4 — the block titles' own column (the titles sit
    /// exactly there once their embedded padding dropped) — and the
    /// truncation budget follows (four cells short of the row).
    #[test]
    fn the_horde_line_indents_to_the_titles_column() {
        fn summary() -> crate::wire::ProcessSummary {
            crate::wire::ProcessSummary {
                name: crate::entity::ProcessName::new("api"),
                state: crate::entity::State::Alive,
                health: crate::entity::Health::None,
                geometry: crate::wire::ScreenGeometry {
                    rows: 24,
                    cols: 80,
                    scrollback: 1000,
                },
                pid: Some(7),
                uptime_ms: Some(1_000),
                restarts: 0,
                last_death: None,
                pinned: false,
                active_preset: None,
                default_pin_preset: crate::entity::PresetName::new("default"),
                default_dep_preset: crate::entity::PresetName::new("default"),
                presets: vec![crate::entity::PresetName::new("default")],
                depends_on: Vec::new(),
                cwd: None,
            }
        }
        let mut monitor = Monitor::fixture(vec![summary()], None);
        let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[]);
        let mut session = Session::new(
            std::sync::Arc::new(parking_lot::Mutex::new(None)),
            Tab::Dashboard,
        );

        let backend = TestBackend::new(40, 12);
        let mut terminal = Terminal::new(backend).expect("the test terminal");
        draw(&mut terminal, &mut monitor, &mut dashboard, &mut session).expect("the draw");

        // Row 1 is the horde's: four cells of air, then the world.
        let buffer = terminal.backend().buffer();
        let row: String = (0..40)
            .map(|x| buffer[(x, 1)].symbol().to_string())
            .collect();
        assert!(
            row.starts_with("    ● 1 alive"),
            "the horde line rides at the titles' column: {row:?}"
        );
    }

    /// THE FOOTER'S TRUTH UNDER A MODAL, pinned per kind through the
    /// real `draw`: a modal owns the keyboard, so the row advertises
    /// only what still answers — the toggleable kinds keep their own
    /// closing key's leg (`tab procs`, `space presets`, `L logs`),
    /// the non-toggleable (the verb menu, the progress dialog, the
    /// confirm glass) blank the row whole. The note, when one
    /// stands, still wins over every kind.
    #[test]
    fn the_footer_tells_the_truth_under_a_modal() {
        fn summary() -> crate::wire::ProcessSummary {
            crate::wire::ProcessSummary {
                name: crate::entity::ProcessName::new("api"),
                state: crate::entity::State::Idle,
                health: crate::entity::Health::None,
                geometry: crate::wire::ScreenGeometry {
                    rows: 24,
                    cols: 80,
                    scrollback: 1000,
                },
                pid: None,
                uptime_ms: None,
                restarts: 0,
                last_death: None,
                pinned: false,
                active_preset: None,
                default_pin_preset: crate::entity::PresetName::new("default"),
                default_dep_preset: crate::entity::PresetName::new("default"),
                presets: vec![crate::entity::PresetName::new("default")],
                depends_on: Vec::new(),
                cwd: None,
            }
        }

        let mut monitor = Monitor::fixture(
            vec![summary()],
            Some(crate::entity::ProcessName::new("api")),
        );
        let mut dashboard = DashboardDriver::new(Box::pin(tokio_stream::pending()), &[]);
        let mut session = Session::new(
            std::sync::Arc::new(parking_lot::Mutex::new(None)),
            Tab::Monitor,
        );

        let backend = TestBackend::new(40, 12);
        let mut terminal = Terminal::new(backend).expect("the test terminal");

        // One draw per kind; the footer's trimmed row is the pin.
        fn footer_of(
            kind: Kind,
            terminal: &mut ratatui::Terminal<TestBackend>,
            monitor: &mut Monitor,
            dashboard: &mut DashboardDriver,
            session: &mut Session,
        ) -> String {
            session.modal = Some(kind);
            draw(terminal, monitor, dashboard, session).expect("the draw");
            let buffer = terminal.backend().buffer();
            (0..40)
                .map(|x| buffer[(x, 11)].symbol())
                .collect::<String>()
                .trim()
                .to_owned()
        }

        // The toggleable three keep their own closing key's leg —
        // the footer still speaks the key that answers.
        let dropdown =
            Kind::processes(&monitor.summaries, monitor.chosen.as_ref()).expect("the dropdown");
        assert_eq!(
            footer_of(
                dropdown,
                &mut terminal,
                &mut monitor,
                &mut dashboard,
                &mut session
            ),
            "tab procs",
            "the dropdown's own leg"
        );
        let picker = Kind::presets(&[PresetName::new("default")], None, None).expect("the picker");
        assert_eq!(
            footer_of(
                picker,
                &mut terminal,
                &mut monitor,
                &mut dashboard,
                &mut session
            ),
            "space presets",
            "the picker's own leg"
        );
        let diary = Kind::logs(crate::util::logging::RingTee::new(8));
        assert_eq!(
            footer_of(
                diary,
                &mut terminal,
                &mut monitor,
                &mut dashboard,
                &mut session
            ),
            "L logs",
            "the diary's own leg"
        );

        // The non-toggleable three blank the row whole — nothing the
        // footer names answers while they own the keys.
        let menu = Kind::menu(&summary(), 4);
        assert_eq!(
            footer_of(
                menu,
                &mut terminal,
                &mut monitor,
                &mut dashboard,
                &mut session
            ),
            "",
            "the verb menu blanks the footer"
        );
        let (_sender, concluded) = tokio::sync::watch::channel(false);
        let progress = Kind::Progress(crate::tui::progress::Dialog::new(
            crate::tui::progress::ProgressSeed {
                verb: String::from("pin"),
                roots: vec![ProcessName::new("api")],
                concluded,
            },
            &Glyphs::ASCII,
        ));
        assert_eq!(
            footer_of(
                progress,
                &mut terminal,
                &mut monitor,
                &mut dashboard,
                &mut session
            ),
            "",
            "the progress dialog blanks the footer"
        );
        let confirm = Kind::confirm("shut down the daemon?", ConfirmAction::Shutdown);
        assert_eq!(
            footer_of(
                confirm,
                &mut terminal,
                &mut monitor,
                &mut dashboard,
                &mut session
            ),
            "",
            "the confirm glass blanks the footer"
        );

        // The note still wins: with a refusal standing, even a
        // toggleable modal's leg yields to the note's prose.
        session.note = Some(crate::tui::note::Note::new(
            String::from("the walk refused"),
            tokio::time::Instant::now(),
        ));
        let dropdown =
            Kind::processes(&monitor.summaries, monitor.chosen.as_ref()).expect("the dropdown");
        assert_eq!(
            footer_of(
                dropdown,
                &mut terminal,
                &mut monitor,
                &mut dashboard,
                &mut session
            ),
            "the walk refused",
            "the note wins under a modal too"
        );
    }
}
