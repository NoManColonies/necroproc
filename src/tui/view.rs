//! The widget drawer: one frame's geometry — the tab strip, the horde
//! strip, the monitor pane (or the dashboard's two halves), the
//! footer row — plus the pure helpers the frame and
//! the diary glass share (the footer lines, the severity palette, the
//! wrap accounting).

use std::io::Stdout;

use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Constraint;
use ratatui::layout::Layout;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use tracing::Level;
use tui_term::widget::PseudoTerminal;
use unicode_truncate::UnicodeTruncateStr;
use unicode_width::UnicodeWidthStr;

use crate::entity::State;
use crate::util::logging::LogLine;
use crate::wire::ProcessSummary;

use super::dashboard;
use super::driver::DashboardDriver;
use super::driver::Tab;
use super::monitor::Monitor;
use super::monitor::bottom_border;
use super::monitor::top_border;
use super::monitor::truncate_spans;
use super::session::Session;
use super::term::PaneScreen;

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
        Level::ERROR => Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
        Level::WARN => Style::new().fg(Color::Yellow),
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

/// The dashboard's keybinding footer — its own navigation plus the
/// global chrome: `q quit · tab focus · up/down scroll · enter menu ·
/// L logs`. `enter menu` names the dashboard's one dispatch surface —
/// the selected row's verb menu (the selection itself rides the table
/// half; Up/Down walk it, the wheel scrolls). The monitor's verbs stay
/// unadvertised here: the chosen pane is not the dashboard's story —
/// the menu carries the ROW's verbs instead, state-appropriate. Pure —
/// the unit tests pin the line.
fn dashboard_footer_line() -> String {
    String::from(" q quit · tab focus · up/down scroll · enter menu · L logs ")
}

/// The keybinding footer: state-adaptive — the law that hints
/// appear only when the verb can work. The always set is `q quit · tab
/// procs · z freeze`, `L logs` riding with it (the diary is
/// one key away in every state); `space presets` joins only when the
/// chosen process has a preset catalog to pick from; `p pin`/`p
/// unpin` names the toggle's CURRENT action (the state-adaptive
/// verb); and `r restart` joins only where the daemon's restart gate
/// would take the call — an `Alive` process bounces, a `Crashed`
/// corpse revives, but an `Idle` process was never summoned and a
/// `Banished` one lost its pin's handle, so either way the verb would
/// 409 (`NotSummoned`). The transitional states (`Summoning`/`Rising`)
/// hide it too — no restart inside a restart. `R batch` joins
/// only when crashed corpses exist somewhere in the world — the verb
/// is GLOBAL, it needs no chosen process — AND the row still holds
/// the whole line with it: the leg yields to the budget (the wheel's
/// precedent, measured — a full footer plus the batch leg overruns
/// narrow rows, and an unadvertised-but-mapped verb still speaks its
/// refusal if pressed). A refused verb still speaks via the footer
/// note); this line merely stops advertising what cannot work.
/// Pure — the draw feeds it the chosen summary, the crash census and
/// the row's width; the unit tests pin every state's exact line.
fn footer_line(summary: Option<&ProcessSummary>, crashed: usize, width: u16) -> String {
    let mut legs = vec!["q quit", "tab procs"];
    if let Some(summary) = summary {
        if !summary.presets.is_empty() {
            legs.push("space presets");
        }
        legs.push(if summary.pinned { "p unpin" } else { "p pin" });
        if matches!(
            summary.state,
            State::Alive | State::Degraded | State::Crashed(_) | State::DepsFailed
        ) {
            legs.push("r restart");
        }
    }
    let batch_at = legs.len();
    legs.push("L logs");
    legs.push("z freeze");
    // The batch leg rides after the single r's slot (the restart
    // family together) — but only if the row can hold the line it
    // makes. The air each side is part of the honest measure.
    if crashed > 0
        && format!(" {} ", legs.join(" · ")).width() + " · R batch".width() <= width as usize
    {
        legs.insert(batch_at, "R batch");
    }
    format!(" {} ", legs.join(" · "))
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
pub(super) fn draw(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    monitor: &Monitor,
    dashboard: &mut DashboardDriver,
    state: &mut Session,
) -> std::io::Result<()> {
    terminal
        .draw(|frame| {
            let area = frame.area();
            let [strip_area, horde_area, content_area, footer_area] = Layout::vertical([
                Constraint::Length(STRIP_ROWS),
                Constraint::Length(1),
                Constraint::Min(0),
                Constraint::Length(FOOTER_ROWS),
            ])
            .areas(area);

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
                    // The monitor pane: composed rules — the live-state
                    // strip rides the top rule, the scroll state the bottom
                    // (the rule grammar): caps and `=` fill dim, the information keeping its
                    // own styles, no side junk — which the freeze (17)
                    // hardcopies verbatim. No `Block`: the body is the span
                    // between the two rule rows, drawn by hand.
                    let top = top_border(Some(&monitor.info_spans()), content_area.width);
                    frame.render_widget(Paragraph::new(top), content_area);
                    let body = Rect {
                        x: content_area.x,
                        y: content_area.y + 1,
                        width: content_area.width,
                        height: content_area.height.saturating_sub(2),
                    };
                    if let Some(parser) = monitor.chosen_screen() {
                        let guard = parser.lock();
                        // The scroll state reads under THIS lock — the ruling:
                        // the bottom rule names exactly the window the body
                        // renders, one consistent snapshot.
                        let bottom = bottom_border(guard.screen().scrollback(), content_area.width);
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
                        let bottom = bottom_border(0, content_area.width);
                        frame.render_widget(
                            Paragraph::new(bottom),
                            Rect {
                                y: content_area.y + content_area.height.saturating_sub(1),
                                height: 1,
                                ..content_area
                            },
                        );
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
            // on the next keypress. The screen's own set rides under
            // the note: the monitor's state-adaptive line, or the
            // dashboard's read-only set.
            let footer = match state.note.as_ref() {
                Some(note) => {
                    let text = note.visible(footer_area.width.saturating_sub(2) as usize);
                    Line::styled(text, Style::new().fg(Color::Red))
                }
                None => Line::from(match state.active {
                    Tab::Monitor => footer_line(
                        monitor.chosen_summary(),
                        monitor.failed_count(),
                        footer_area.width,
                    ),
                    Tab::Dashboard => dashboard_footer_line(),
                }),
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
        })
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use ratatui::style::Color;
    use ratatui::style::Modifier;
    use ratatui::style::Style;

    use super::footer_line;
    use super::severity_style;
    use super::tail_rows;
    use super::wrap_chunks;
    use crate::entity::CrashReason;
    use crate::entity::PresetName;
    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::util::logging::LogLine;
    use crate::wire::ProcessSummary;
    use tracing::Level;

    fn log(text: &str) -> LogLine {
        LogLine {
            level: Level::INFO,
            text: text.to_owned(),
        }
    }

    fn summary(name: &str, state: State) -> ProcessSummary {
        ProcessSummary {
            name: ProcessName::new(name),
            state,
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
            default_pin_preset: PresetName::new("default"),
            default_dep_preset: PresetName::new("default"),
            presets: vec![PresetName::new("default")],
            depends_on: Vec::new(),
            cwd: None,
        }
    }

    #[test]
    fn the_footer_without_a_chosen_process_speaks_only_the_always_set() {
        assert_eq!(
            footer_line(None, 0, 80),
            " q quit · tab procs · L logs · z freeze ",
        );
    }

    #[test]
    fn the_footer_names_the_toggle_action_and_offers_the_restart_when_it_can_work() {
        let mut alive = summary("api", State::Alive);
        assert_eq!(
            footer_line(Some(&alive), 0, 80),
            " q quit · tab procs · space presets · p pin · r restart · L logs · z freeze ",
        );
        alive.pinned = true;
        assert_eq!(
            footer_line(Some(&alive), 0, 80),
            " q quit · tab procs · space presets · p unpin · r restart · L logs · z freeze ",
        );
        // DEGRADED keeps the restart leg: the verb works exactly as
        // it does from Alive (the whitelist law).
        let degraded = summary("api", State::Degraded);
        assert_eq!(
            footer_line(Some(&degraded), 0, 80),
            " q quit · tab procs · space presets · p pin · r restart · L logs · z freeze ",
            "the restart hint survives the degradation"
        );
    }

    #[test]
    fn the_footer_hides_the_restart_where_the_daemon_would_refuse_it() {
        for state in [
            State::Idle,
            State::Summoning,
            State::Rising,
            State::Banished,
        ] {
            let quiet = summary("api", state.clone());
            assert_eq!(
                footer_line(Some(&quiet), 0, 80),
                " q quit · tab procs · space presets · p pin · L logs · z freeze ",
                "no restart hint at {state:?} — the verb would 409"
            );
        }
        let corpse = summary("api", State::Crashed(CrashReason::LostDependency));
        assert_eq!(
            footer_line(Some(&corpse), 0, 80),
            " q quit · tab procs · space presets · p pin · r restart · L logs · z freeze ",
            "the corpse revive is the restart's own case"
        );
    }

    /// The batch leg: the crash census advertises the GLOBAL
    /// verb wherever corpses exist — with the chosen process idle
    /// (no restart leg of its own) — and the budget yields it: the
    /// full footer plus the leg overruns 80 columns, so the widest
    /// state drops the leg while a wider row holds it.
    #[test]
    fn the_footer_offers_the_batch_rite_where_crashes_exist_and_the_row_holds_it() {
        let quiet = summary("api", State::Idle);
        assert_eq!(
            footer_line(Some(&quiet), 1, 80),
            " q quit · tab procs · space presets · p pin · R batch · L logs · z freeze ",
            "the global verb rides with an idle chosen process"
        );
        assert_eq!(
            footer_line(Some(&quiet), 0, 80),
            " q quit · tab procs · space presets · p pin · L logs · z freeze ",
            "no census, no batch leg"
        );

        // The budget law: the full footer (presets + unpin + restart)
        // plus the leg is 91 cells — over the 80-col row, the leg
        // stays home; a 100-col row holds it, right after the single
        // r's slot.
        let mut alive = summary("api", State::Alive);
        alive.pinned = true;
        assert_eq!(
            footer_line(Some(&alive), 1, 80),
            " q quit · tab procs · space presets · p unpin · r restart · L logs · z freeze ",
            "the leg yields to the budget (the wheel's precedent)"
        );
        assert_eq!(
            footer_line(Some(&alive), 1, 100),
            " q quit · tab procs · space presets · p unpin · r restart · R batch · L logs · z freeze ",
            "the wider row holds the leg"
        );

        // A bare catalog (no presets) frees the cells: the leg fits at
        // 80 again.
        let mut bare = summary("api", State::Idle);
        bare.presets.clear();
        assert_eq!(
            footer_line(Some(&bare), 2, 80),
            " q quit · tab procs · p pin · R batch · L logs · z freeze ",
            "the bare footer holds the leg at 80"
        );
    }

    #[test]
    fn the_footer_hides_the_picker_hint_when_the_catalog_is_empty() {
        let mut bare = summary("api", State::Idle);
        bare.presets.clear();
        assert_eq!(
            footer_line(Some(&bare), 0, 80),
            " q quit · tab procs · p pin · L logs · z freeze "
        );
    }

    /// The dashboard's footer: its navigation, the menu hint (the
    /// dashboard's one dispatch surface — the selected row's verb
    /// menu), and the global chrome; the monitor's verbs are not
    /// advertised (the keybind-table law — the dashboard shows no
    /// pane to act on). The tab selection is the strip's business.
    #[test]
    fn the_dashboard_footer_speaks_its_set() {
        assert_eq!(
            super::dashboard_footer_line(),
            " q quit · tab focus · up/down scroll · enter menu · L logs "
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
        assert_eq!(error.fg, Some(Color::Red));
        assert!(error.add_modifier.contains(Modifier::BOLD));

        assert_eq!(severity_style(Level::WARN).fg, Some(Color::Yellow));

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
}
