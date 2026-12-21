//! The widget drawer: one frame's geometry — the tab strip (the
//! brand block's logo leading it), the horde
//! strip, the monitor pane (or the dashboard's two halves), the
//! footer row (the version block trailing it, its cells reserved
//! from every text path on the row) — plus the pure helpers the
//! frame and
//! the diary glass share (the footer lines, the severity palette, the
//! wrap accounting).

use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui::layout::Constraint;
use ratatui::layout::Layout;
use ratatui::layout::Rect;
use ratatui::prelude::Widget;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;
use tui_term::widget::PseudoTerminal;

use super::dashboard;

use super::driver::DashboardDriver;
use super::driver::Tab;
use super::monitor::Monitor;
use super::monitor::bottom_border;
use super::monitor::process_hints;
use super::monitor::top_border;
use super::monitor::truncate_spans;
use super::progress;
use super::session::Session;
use super::term::PaneScreen;
use super::theme;

/// The footer row's printable width: the row's own cells minus the
/// version corner's reservation — the corner never yields, so every
/// text path on the row budgets against it, the loop's carousel
/// clock included (the walk's window IS this width minus the inset).
pub(crate) fn footer_printable(cols: u16) -> u16 {
    cols.saturating_sub(theme::version_block().width() as u16)
}

/// The applied receipt's prose — ONE text for both acknowledgment
/// voices. The apply's reply and the daemon's `ConfigApplied` event
/// arrive over two transports in NO fixed order, and the note is
/// latest-wins: only both voices speaking the same words keeps the
/// acknowledgment standing no matter which lands last (the wipe race —
/// the sidebar-apply suite flake's root; the daemon speaks the same
/// diff in both).
pub(crate) fn applied_receipt(diff: &crate::wire::ConfigDiff) -> String {
    let facts: Vec<String> = [
        (diff.released.len(), "released"),
        (diff.restarted.len(), "restarted"),
        (diff.added.len(), "added"),
    ]
    .iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, what)| format!("{count} {what}"))
    .collect();
    if facts.is_empty() {
        String::from("config applied — nothing changed")
    } else {
        format!("config applied — {}", facts.join(", "))
    }
}

/// The window's fixed chrome, in rows: the tab strip takes the
/// topmost row (every page's landing labels), the horde summary the
/// next (the world at a glance), the monitor pane spends a row on
/// each of its borders and the footer takes the bottom row. The old
/// logging pane retired —
/// the ring's render site is the log page now. The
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
/// `q quit · tab procs · z freeze`. The chosen process's
/// own verbs live at the output panel's bottom rule — their
/// state-adaptive gates at [`process_hints`]' home, and `space
/// presets` with them (the keybind is the chosen's own; the footer
/// does not repeat the panel's words — the dedup law). The footer
/// speaks what works on
/// either screen. `R revive` joins only when crashed
/// corpses exist somewhere in the world — the verb is GLOBAL, it
/// needs no chosen process — AND the row still holds the whole line
/// with it: the leg yields to the budget (the wheel's precedent,
/// measured — an unadvertised-but-mapped verb still speaks its
/// refusal if pressed). The freeze is the monitor's own (`z` holds
/// still HERE). `? hint` is the keybind catalog's leg — GLOBAL,
/// its claim running FIRST in the budget order (a constrained row
/// drops every other claim ahead of it — the scarcest cells go to
/// the hint). `s shutdown` is the daemon's goodbye — GLOBAL like
/// the batch rite, either screen speaks it, and its confirm glass is
/// the deliberate step between the key and the wire; the leg is the
/// goodbye claim and yields to the budget like every leg (the row
/// must hold the line it makes). `c rescan` is the manual stroke —
/// the watcher's on-demand pass, GLOBAL, its reply settling as the
/// footer's own note (`none`) or the pending announcement (the
/// other faces); the same claim, the same budget yield.
/// `g category` is the category dialog's key — MONITOR-SCOPED (the
/// dashboard's face is the sidebar, the bare windows unmapped), the
/// third permanent claim with the same yield law. The legs speak
/// [`crate::tui::hint`]'s template — the TEXT is the E2E needles'
/// law, only the spans carry the split. THE MOUSE: the sink's hover
/// bolds its leg (colors and width untouched), and the row's targets
/// land in the session — each leg a click target firing its keybind
/// through the real dispatch, the budget-dropped legs recording
/// nothing. Pure — the draw feeds it the crash census, the row's
/// width, and the origin; the unit tests pin every state's exact
/// line and its targets.
fn footer_line(
    crashed: usize,
    width: u16,
    x: u16,
    y: u16,
    sink: &mut crate::tui::hint::HintSink,
) -> Line<'static> {
    let mut legs: Vec<(&str, &str)> = vec![("q", "quit"), ("tab", "procs"), ("z", "freeze")];
    // The permanent chrome: each claim joins when the row can hold
    // it, its own budget check — the hint leg first (its claim runs
    // FIRST: a constrained row drops every other leg ahead of it,
    // the scarcest cells going to the hint), then the goodbye, the
    // manual stroke, the category dialog (the
    // checks run before the batch rite's, so the row's scarcest
    // cells go to the permanent legs first; the base row is chrome,
    // the legs are claims).
    for (key, verb) in [
        ("?", "hint"),
        ("s", "shutdown"),
        ("c", "rescan"),
        ("g", "category"),
    ] {
        let mut with_leg = legs.clone();
        with_leg.push((key, verb));
        if crate::tui::hint::width(&crate::tui::hint::padded(&with_leg, None)) <= width as usize {
            legs = with_leg;
        }
    }
    if crashed > 0 {
        let mut with_batch = legs.clone();
        with_batch.insert(2, ("R", "revive"));
        if crate::tui::hint::width(&crate::tui::hint::padded(&with_batch, None)) <= width as usize {
            legs = with_batch;
        }
    }
    let hover = sink.hovered();
    let line = Line::from(crate::tui::hint::padded(&legs, hover));
    sink.row(&legs, x, y, width, true);
    line
}

/// The dashboard page's keybinding footer — its navigation plus
/// the global chrome: `q quit · tab/←/→ focus · s
/// shutdown`, ONE line on both halves (the table's own rule carries
/// the halves' differences — `↑/↓ select` and `enter menu` speak at
/// [`table_hints`]' slot under their own gates; the footer does not
/// repeat the rule's words — the dedup law). `R revive` joins only
/// when crashed corpses exist
/// somewhere in the world — the batch rite is daemon-wide, it needs
/// no selection — AND the row holds the line (the budget's law,
/// [`footer_line`]'s own). The monitor's chosen verbs stay
/// unadvertised here — the chosen pane is not the dashboard's story;
/// the menu carries the ROW's verbs instead, state-appropriate, and
/// the freeze has no dashboard key (`z` holds still on the monitor
/// only). `? hint` claims FIRST (the scarcest cells go to the hint
/// leg — a constrained row drops every other claim ahead of it),
/// `s shutdown` the goodbye — GLOBAL
/// chrome, its confirm glass the deliberate step
/// between the key and the wire — and `c rescan` the manual stroke,
/// the same GLOBAL chrome, its reply settling as the footer's own
/// note (`none`) or the pending announcement — each yielding to the
/// budget like every leg ([`footer_line`]'s own law; the permanent
/// claims' checks run
/// after, so the row's scarcest cells go to the permanent legs
/// first). THE FOCUS LEG IS THE FIRST GROUP: `tab/←/→` — three
/// keys, one label; the label speaks the gesture, the gears stay
/// unadvertised (Tab and Right the forward, Left and shift-tab the
/// reverse — the arrows opposite each other exactly as the tab
/// pair is). THE MOUSE: the sink's hover bolds its leg, the row's
/// targets land in the session — the group splitting per key
/// ([`hint::targets`]' own law), the rest whole. Pure — the unit
/// tests pin the line and its targets.
fn dashboard_footer_line(
    crashed: usize,
    width: u16,
    x: u16,
    y: u16,
    sink: &mut crate::tui::hint::HintSink,
) -> Line<'static> {
    let mut legs: Vec<(&str, &str)> = vec![("q", "quit"), ("tab/←/→", "focus")];
    // The permanent chrome: each claim joins when the row can hold
    // it, its own budget check — the hint leg first (its claim runs
    // FIRST: a constrained row drops every other leg ahead of it,
    // the scarcest cells going to the hint), then the goodbye, the
    // manual stroke (the checks run BEFORE the
    // batch rite's, so the row's scarcest cells go to the permanent
    // legs first).
    for (key, verb) in [("?", "hint"), ("s", "shutdown"), ("c", "rescan")] {
        let mut with_leg = legs.clone();
        with_leg.push((key, verb));
        if crate::tui::hint::width(&crate::tui::hint::padded(&with_leg, None)) <= width as usize {
            legs = with_leg;
        }
    }
    if crashed > 0 {
        let mut with_batch = legs.clone();
        with_batch.insert(2, ("R", "revive"));
        if crate::tui::hint::width(&crate::tui::hint::padded(&with_batch, None)) <= width as usize {
            legs = with_batch;
        }
    }
    let hover = sink.hovered();
    let line = Line::from(crate::tui::hint::padded(&legs, hover));
    sink.row(&legs, x, y, width, true);
    line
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
/// child's history (the bottom rule naming the position (`live
/// tail` / `history ↑ N`)); the keyboard rides the same pane — Up/Down
/// one row per press, `G` the live tail's snap (the legs advertise
/// both, gated to the history that can work) — on the log page the
/// wheel and the arrows climb the ring's own scrollback (the seat's
/// law, the same rule grammar naming the distance) — and on the dashboard
/// the wheel scrolls the
/// half under the cursor (seated like unseated — the offset steps,
/// the keys own the cursor) and Up/Down the focused half. `q` quits,
/// `?` opens the keybind catalog (the active page's listing — the
/// documentation face) and closes it again — the toggle, the footer
/// keeping the leg (`? hint`) while the glass owns the keys — `z`
/// freezes, Tab toggles the process dropdown (monitor) or the
/// half focus (dashboard), `1`/`2`/`3` and a label click switch tabs,
/// `space` the preset picker, `p` pins and unpins (the state-adaptive
/// verb), `r` restarts, `g` the category dialog (monitor only — the
/// dashboard's category face is the sidebar). The footer itself is state-adaptive: the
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
        // THE GOODBYE PAGE: while it stands the frame is the page
        // alone — the wash, the title, the tree's body draining —
        // no chrome, no footer, no modal, no hint targets, no
        // cursor claim.
        if state.shutdown.is_some() {
            state.hint_hits.clear();
            state.filter_hits.clear();
            state.filter_hover = None;
            if let Some(page) = state.shutdown.as_mut() {
                super::shutdown::paint(frame.buffer_mut(), area, page, monitor, dashboard);
            }
            return;
        }
        let [strip_area, horde_area, content_area, footer_area] = page_layout(area);

        // THE HINTS' TARGETS: cleared and refilled each frame — the
        // strip_hits law (the geometry settles at the render, the
        // one site that always runs). Every hint site below records
        // through its sink.
        state.hint_hits.clear();
        // THE LOG FILTER'S TARGETS ride the same law: the boxes'
        // rects refill at the log page's own render; on every other
        // page the registry stays empty and the hover reads cleared.
        state.filter_hits.clear();
        // THE SETTING PAGE'S ROW TARGETS the same law: the rows' and
        // the standing pane's options' rects refill at the setting
        // page's own render; on every other page the registries stay
        // empty.
        state.setting_row_hits.clear();
        state.setting_option_hits.clear();
        if state.active != crate::tui::driver::Tab::Logs {
            state.filter_hover = None;
        }
        if state.active != crate::tui::driver::Tab::Setting {
            state.setting_row_hover = None;
            state.setting_option_hover = None;
        }
        // THE SEARCH CARET'S CLAIM beside them: the rule slot's own
        // cell cleared whole each frame (the dashboard's renders
        // re-set it while the mode edits; a retired span leaves None
        // behind).
        dashboard.search_caret = None;

        // THE PREVIEW'S BREATH: the setting page's theme rows wear
        // it — while the cursor STANDS on a theme row the WHOLE
        // FRAME paints in the stepped palette (the retired dialog's
        // whole-frame machinery, inherited: the strip, the footer,
        // the page's own body — the candidate's own voices do the
        // dimming), the guard restoring the session's own at the
        // closure's end. The breath never touches the session's
        // choice — the walk-away is the restoration, the save the
        // only landing. The binding holds the guard to the closure's
        // end — the underscore keeps the name quiet, the scope
        // keeps the breath standing.
        let _breath = (state.active == Tab::Setting)
            .then(|| state.setting.preview_palette())
            .flatten()
            .map(crate::tui::theme::Swap::install);

        // THE PAGE'S WASH: the whole frame first painted the splash's
        // backdrop — the field every layer stands on. The chrome
        // (strip, horde, rules, footer) speaks fg-only spans, so the
        // wash shows through; the sections that own a floor (the
        // monitor's pane, the dashboard's halves, the dialog glasses)
        // recess onto the panel's darker shade over it.
        frame
            .buffer_mut()
            .set_style(area, Style::new().bg(theme::page()));

        // THE TAB STRIP: both screens' topmost row — the labels,
        // the active one bold; the click rects land in the
        // session (the geometry settles inside the render, the
        // one site that always runs). The strip's warning tenant
        // rides the same row — the resize-lock contest's walked
        // chunk, page-gated inside the builder (the monitor tab
        // only). THE MODE'S RESERVATION: the icon owns the row's
        // right end (the version corner's law — the corner never
        // yields), so the strip's whole world ends where the icon
        // begins: the labels' rects, the note's window, the
        // truncation — all inside the shrunk row.
        let icon = theme::mode_icon(state.theme_mode, monitor.glyphs);
        let icon_cells = icon.width() as u16 + 2; // one air cell each side
        let strip_world = Rect {
            width: strip_area.width.saturating_sub(icon_cells),
            ..strip_area
        };
        let (strip_spans, strip_hits) = dashboard::strip(
            state.active,
            monitor.chosen.as_ref(),
            state.strip_note.as_ref(),
            strip_world,
        );
        state.strip_hits = strip_hits;
        state.mode_hit = None;
        frame.render_widget(
            Paragraph::new(Line::from(truncate_spans(&strip_spans, strip_world.width))),
            strip_world,
        );
        // THE MODE ICON: the strip's right end — the current mode's
        // glyph (the sun while light, the moon while dark, per the
        // glyph theme), the click target's rect the icon's own cells
        // plus their air (the corner's click and `0` are the same
        // toggle). Painted after the strip, over the wash — the
        // strip's world cannot reach it.
        let icon_x = strip_area.x + strip_area.width.saturating_sub(icon_cells);
        state.mode_hit = Some(Rect {
            x: icon_x,
            y: strip_area.y,
            width: icon_cells,
            height: 1,
        });
        frame.render_widget(
            Paragraph::new(Line::from(vec![Span::raw(" "), icon, Span::raw(" ")])),
            Rect {
                x: icon_x,
                y: strip_area.y,
                width: icon_cells,
                height: 1,
            },
        );

        // The horde summary: one borderless line — the world at a
        // glance: `● N alive · ○↔◉ N in-progress · ◉ N crashed ·
        // ○ N idle`, each bucket wearing its glyph beside its
        // count, only the non-empty ones spending cells. The
        // in-flight glyph walks the throbber's two frames off the
        // world's shared throb tick (the tree rows' counter —
        // every pulse on either page advances it once), and behind
        // the world's buckets rides the background throbber — the
        // walk-throbber's rolled face (re-rolled with each new
        // session — the registry rising from empty) turning beside
        // `N Pending background task(s)`, the operations registry's
        // count (the feed's mirror) — gone the moment the list
        // empties. The crashed report lives HERE; the strip below
        // stays bare.
        // THE INDENT: the line rides at x + 4 — the block titles'
        // own column — and the truncation budget follows (the
        // rule's own cut, four cells short).
        let horde_x = 4;
        let horde = Line::from(truncate_spans(
            &monitor.horde_spans(dashboard.throb_tick, state.background()),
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

        // THE ACTIVE SCREEN — or, mid-slide, BOTH: the pager's flight
        // composes the glass — each page paints WHOLE (the page fns'
        // internal laws never see the camera; the widths the gates
        // read are always their own), the pager snapshots each and
        // blits the camera's slices at the offsets — while the strip,
        // the horde line, and the footer stay anchored above it and
        // the modals float as ever. Mid-flight the hints answer
        // nothing (both pages would claim the same rows; the landing
        // rewrites the truth). The settled glass renders the active
        // page whole — the hidden screen's state lives in its driver.
        let now = tokio::time::Instant::now();
        match state.pager {
            Some(flight) if !flight.done(now) => {
                let (from_x, to_x) = flight.offsets(flight.progress(now), content_area.width);
                // THE PAGES' OWN GLASSES: each page renders into its
                // OWN clean buffer — never the shared frame — so a
                // page's unpainted cells hold air, never the OTHER
                // page's cells (the shared frame let the outgoing
                // page bleed through the incoming page's holes, and
                // the arrival's direct render popped them off: the
                // artifact). THE WASH RIDES EACH GLASS: the buffers
                // are born with the page's shade, the baseline the
                // frame wash used to give — a widget that paints no
                // background (the tree's rows, the sidebar's gaps)
                // keeps the wash, never the terminal's default. The
                // camera blits the clean slices.
                let mut scratch = Vec::new();
                let mut scratch_filter = Vec::new();
                let mut scratch_rows = Vec::new();
                let mut scratch_options = Vec::new();
                let mut outgoing = ratatui::buffer::Buffer::empty(content_area);
                outgoing.set_style(content_area, Style::new().bg(theme::page()));
                render_page(
                    &mut outgoing,
                    content_area,
                    flight.from(),
                    monitor,
                    dashboard,
                    &mut state.logs,
                    &mut state.setting,
                    state.theme_mode,
                    state.hint_hover,
                    state.filter_hover,
                    state.setting_row_hover,
                    state.setting_option_hover,
                    state.modal.is_some(),
                    &mut scratch,
                    &mut scratch_filter,
                    &mut scratch_rows,
                    &mut scratch_options,
                );
                let mut incoming = ratatui::buffer::Buffer::empty(content_area);
                incoming.set_style(content_area, Style::new().bg(theme::page()));
                render_page(
                    &mut incoming,
                    content_area,
                    flight.to(),
                    monitor,
                    dashboard,
                    &mut state.logs,
                    &mut state.setting,
                    state.theme_mode,
                    state.hint_hover,
                    state.filter_hover,
                    state.setting_row_hover,
                    state.setting_option_hover,
                    state.modal.is_some(),
                    &mut scratch,
                    &mut scratch_filter,
                    &mut scratch_rows,
                    &mut scratch_options,
                );
                // THE CAMERA'S CLEAR: the wash's shade back over the
                // content band before the slices land (the blits tile
                // the whole band — the two pages meet at the camera's
                // edge, no gap).
                frame
                    .buffer_mut()
                    .set_style(content_area, Style::new().bg(theme::page()));
                crate::tui::pager::blit(frame.buffer_mut(), &outgoing, from_x);
                crate::tui::pager::blit(frame.buffer_mut(), &incoming, to_x);
            }
            _ => render_page(
                frame.buffer_mut(),
                content_area,
                state.active,
                monitor,
                dashboard,
                &mut state.logs,
                &mut state.setting,
                state.theme_mode,
                state.hint_hover,
                state.filter_hover,
                state.setting_row_hover,
                state.setting_option_hover,
                state.modal.is_some(),
                &mut state.hint_hits,
                &mut state.filter_hits,
                &mut state.setting_row_hits,
                &mut state.setting_option_hits,
            ),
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
        // Reserve the version corner on every path. The progress
        // dialog and the quiet dashboard both show the closure wait.
        let corner = theme::version_block();
        let corner_cells = corner.width() as u16;
        let footer_width = footer_printable(footer_area.width);
        let footer = match state.note.as_ref() {
            Some(note) => {
                let text = note.visible(footer_width.saturating_sub(2) as usize);
                Line::styled(text, Style::new().fg(theme::error()))
            }
            None => {
                if let Some(leg) = state.modal.as_ref().and_then(|kind| kind.toggle_leg()) {
                    // The toggleable modal's own leg: a click target
                    // like every hint — clicking it fires the closing
                    // key through the real dispatch (the toggle law).
                    let mut sink = crate::tui::hint::HintSink::new(
                        crate::tui::hint::HintSurface::ModalFooter,
                        state.hint_hover,
                        true,
                        &mut state.hint_hits,
                    );
                    let hover = sink.hovered();
                    sink.row(&[leg], footer_area.x, footer_area.y, footer_width, true);
                    Line::from(crate::tui::hint::padded(&[leg], hover))
                } else if matches!(state.modal, None | Some(super::modal::Kind::Progress(_)))
                    && matches!(state.active, Tab::Monitor | Tab::Dashboard)
                    && state.waiting_new_deps()
                {
                    Line::from(" waiting-new-deps")
                } else if state.modal.is_some() {
                    Line::from("")
                } else {
                    match state.active {
                        Tab::Monitor => {
                            let mut sink = crate::tui::hint::HintSink::new(
                                crate::tui::hint::HintSurface::MonitorFooter,
                                state.hint_hover,
                                false,
                                &mut state.hint_hits,
                            );
                            footer_line(
                                monitor.failed_count(),
                                footer_width,
                                footer_area.x,
                                footer_area.y,
                                &mut sink,
                            )
                        }
                        Tab::Dashboard => {
                            let mut sink = crate::tui::hint::HintSink::new(
                                crate::tui::hint::HintSurface::DashboardFooter,
                                state.hint_hover,
                                false,
                                &mut state.hint_hits,
                            );
                            dashboard_footer_line(
                                monitor.failed_count(),
                                footer_width,
                                footer_area.x,
                                footer_area.y,
                                &mut sink,
                            )
                        }
                        Tab::Logs => {
                            let mut sink = crate::tui::hint::HintSink::new(
                                crate::tui::hint::HintSurface::LogsFooter,
                                state.hint_hover,
                                false,
                                &mut state.hint_hits,
                            );
                            crate::tui::logs::LogPage::footer_line(
                                monitor.failed_count(),
                                footer_width,
                                footer_area.x,
                                footer_area.y,
                                &mut sink,
                            )
                        }
                        Tab::Setting => {
                            let mut sink = crate::tui::hint::HintSink::new(
                                crate::tui::hint::HintSurface::SettingFooter,
                                state.hint_hover,
                                false,
                                &mut state.hint_hits,
                            );
                            crate::tui::logs::LogPage::footer_line(
                                monitor.failed_count(),
                                footer_width,
                                footer_area.x,
                                footer_area.y,
                                &mut sink,
                            )
                        }
                    }
                }
            }
        };
        frame.render_widget(Paragraph::new(footer), footer_area);

        // THE CORNER PAINTS LAST: the block at the row's right edge,
        // over the page's wash — a leg's tail never borrows its
        // cells (the budgets above), and nothing under it yields it.
        frame.render_widget(
            Paragraph::new(Line::from(vec![corner])),
            Rect {
                x: footer_area.x + footer_width,
                y: footer_area.y,
                width: corner_cells,
                height: 1,
            },
        );

        // The modal floats LAST, over everything (a centered
        // modal list overlay) — the loop's own arms keep the world
        // spinning underneath it. The dropdown repaints its rows
        // from the synced summaries every frame — the live
        // chooser; the picker and diary paint from their owned
        // truths. THE HINTS' SINK rides in: the glasses' corner
        // hints record their targets and bold the hovered leg —
        // the session's state split at the field level (the modal
        // and the sink borrow different fields). The breath still
        // stands here: the glass and the field's recede paint in
        // the caret row's palette with everything else — the
        // preview is the whole frame's, the closure's end the
        // guard's drop.
        let hover = state.hint_hover;
        let Session {
            modal, hint_hits, ..
        } = state;
        if let Some(kind) = modal.as_mut() {
            kind.render(
                frame,
                area,
                &monitor.summaries,
                &progress::Face {
                    glyphs: monitor.glyphs,
                    throb: dashboard.throb_tick,
                },
                hover,
                hint_hits,
            );
        }

        // THE REAL CURSOR: the search mode's caret claimed at the
        // frame's tail — ratatui hides the cursor every frame that
        // claims none, so the terminal's own caret rides ONLY while
        // a mode edits. The glass's title wins over the rule slot
        // (it floats over the rule); the shape is armed blinking-bar
        // at the boots, the restore handing the default back.
        let caret = modal
            .as_ref()
            .and_then(|kind| kind.search_caret_cell(area.width))
            .or(dashboard.search_caret);
        if let Some((x, y)) = caret {
            frame.set_cursor_position(ratatui::layout::Position::new(x, y));
        }
    })?;

    // THE SCRATCH INSTRUMENT (removed with the verdict): every
    // flush's intended frame — the content hash and the right edge's
    // own text — at the exact wall-clock instant the bytes went out.
    crate::tui::trace::scratch(&format!(
        "FLUSH {} pager={} active={:?} {}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0),
        state.pager.is_some(),
        state.active,
        crate::tui::trace::summarize(completed.buffer),
    ));

    // THE SWAP'S STASH: the body's cells as this paint left them —
    // the next arm's canvas seed (mid-flight paints skip inside the
    // gate — the canvas is the continuity). Only the monitor paints
    // a panel; the dashboard's halves are no one's seed. The goodbye
    // page paints no panel either: its frame is no one's seed.
    if state.active == Tab::Monitor && state.shutdown.is_none() {
        let [_, _, content_area, _] = page_layout(completed.area);
        monitor
            .swap
            .stash(completed.buffer, panel_body(content_area));
    }
    Ok(())
}

/// One page's paint: the monitor's composed rules around the pane
/// (the swap's sweep riding the body), or the dashboard's two
/// halves. Split from [`draw`] so the pager paints BOTH pages whole
/// per mid-flight frame (the camera composes the glass) and the
/// settled glass paints one — the page's internal laws never see the
/// camera. The hints' targets land in the caller's vec: the idle
/// glass records the session's own (the dispatch answers them), a
/// mid-flight frame records a scratch (both pages would claim the
/// same rows — the slide answers no hints; the landing rewrites the
/// truth).
#[allow(clippy::too_many_arguments)]
fn render_page(
    buf: &mut ratatui::buffer::Buffer,
    area: Rect,
    tab: Tab,
    monitor: &mut Monitor,
    dashboard: &mut DashboardDriver,
    logs: &mut crate::tui::logs::LogPage,
    setting: &mut crate::tui::setting::SettingPage,
    theme_mode: crate::tui::theme::ModeState,
    hint_hover: Option<(crate::tui::hint::HintSurface, usize)>,
    filter_hover: Option<usize>,
    row_hover: Option<usize>,
    option_hover: Option<usize>,
    modal_up: bool,
    hits: &mut Vec<(Rect, crate::tui::hint::HintHit)>,
    filter_hits: &mut Vec<(Rect, usize)>,
    row_hits: &mut Vec<(Rect, usize)>,
    option_hits: &mut Vec<(Rect, usize)>,
) {
    match tab {
        Tab::Monitor => {
            // The arm becomes the sweep (if one stands) before
            // anything renders — the canvas overlays the fresh
            // body this very frame.
            monitor.swap.begin();
            // The monitor pane: composed rules — the live-state
            // strip rides the top rule, the scroll state the bottom
            // (the rule grammar): caps and `=` fill dim, the information keeping its
            // own styles, no side junk — which the freeze (17)
            // hardcopies verbatim. No `Block`: the body is the span
            // between the two rule rows, drawn by hand.
            let top = top_border(Some(&monitor.info_spans()), area.width);
            Paragraph::new(top).render(area, buf);
            // The panel's hint legs: the chosen process's own
            // verbs, state-adaptive — no chosen, no hints (the
            // rule runs bare to its scroll word). The compose
            // rides here so the hover's bold lands; the targets
            // record against each bottom rule's own scrollback —
            // the rule the body names is the rule the targets
            // name.
            let mut pane_hint = crate::tui::hint::HintSink::new(
                crate::tui::hint::HintSurface::PaneRule,
                hint_hover,
                modal_up,
                hits,
            );
            let hint_hover = pane_hint.hovered();
            let body = panel_body(area);
            // THE PANEL'S FLOOR: the body recessed one shade below
            // the page — the distinction the wash serves. The pane
            // paints over it (the pane's mapping lands the child's
            // default backgrounds ON this floor), and a quiet pane
            // — no screen yet — keeps the bare floor between its
            // rules.
            buf.set_style(body, Style::new().bg(theme::panel()));
            if let Some(pane) = monitor.chosen_pane() {
                // THE FRAME, pulled (129): the pane's window, asked of
                // its owner when the pane changed since the last frame.
                // The scroll state reads off THAT window — the ruling:
                // the bottom rule names exactly the window the body
                // renders, one consistent snapshot. The legs' scroll
                // gates ride the SAME window: the history's depth is
                // the arrows' truth, the seat's offset `G tail`'s —
                // the legs and the scroll word one pane's one moment.
                let window = pane.window();
                let scrollback = window.offset();
                let hint_legs = process_hints(
                    monitor.chosen_summary(),
                    modal_up,
                    window.history(),
                    scrollback,
                );
                let hints = hint_legs
                    .as_ref()
                    .map(|legs| crate::tui::hint::compose(legs, hint_hover));
                let bottom = bottom_border(hints.as_deref(), scrollback, area.width);
                let screen = PaneScreen::new(&window, body.height, body.width);
                PseudoTerminal::new(&screen).render(body, buf);
                Paragraph::new(bottom).render(
                    Rect {
                        y: area.y + area.height.saturating_sub(1),
                        height: 1,
                        ..area
                    },
                    buf,
                );
                record_pane_hints(&mut pane_hint, hint_legs.as_deref(), area, scrollback);
            } else {
                // No screen behind the pane yet: no history to name —
                // the scroll legs die at the zero depth (the verbs keep
                // their row; the pane has chosen or not either way).
                let hint_legs = process_hints(monitor.chosen_summary(), modal_up, 0, 0);
                let hints = hint_legs
                    .as_ref()
                    .map(|legs| crate::tui::hint::compose(legs, hint_hover));
                let bottom = bottom_border(hints.as_deref(), 0, area.width);
                Paragraph::new(bottom).render(
                    Rect {
                        y: area.y + area.height.saturating_sub(1),
                        height: 1,
                        ..area
                    },
                    buf,
                );
                record_pane_hints(&mut pane_hint, hint_legs.as_deref(), area, 0);
            }
            // THE SWAP'S FLIGHT: the canvas stamped over the
            // fresh render, one real-time notch of the wash eaten —
            // the frame dt (not the draw count) drives it, so a
            // redraw burst never fast-forwards the sweep. A
            // resize mid-flight abandons (the frozen rect no
            // longer names the body — the fresh body stands);
            // a finished flight concludes and owes the heal
            // beat that lays this fresh body's live deltas next
            // pass.
            let dt = monitor.swap.frame_dt();
            let stale = monitor
                .swap
                .flight()
                .is_some_and(|flight| flight.rect_moved(body));
            if stale {
                monitor.swap.abandon();
            } else if let Some(flight) = monitor.swap.flight() {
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
            // and the render reads the snapshot. The hint sink
            // rides along — the table rule's slot records its
            // legs (the modal's truth gating the slot whole).
            let latest = dashboard.latest.clone();
            // THE SCRATCH INSTRUMENT (removed with the verdict): the
            // dashboard render's input fingerprint, per call, both
            // paths — the boundary frames' inputs compared directly.
            crate::tui::trace::scratch(&format!(
                "DASH-IN throb={} sums={} latest={}",
                dashboard.throb_tick,
                format!("{:?}", monitor.summaries).len(),
                format!("{:?}", dashboard.latest).len(),
            ));
            let mut table_hint = crate::tui::hint::HintSink::new(
                crate::tui::hint::HintSurface::TableRule,
                hint_hover,
                modal_up,
                hits,
            );
            dashboard::render(
                buf,
                area,
                &monitor.summaries,
                &latest,
                monitor.glyphs,
                dashboard,
                &mut table_hint,
            );
        }
        // THE LOG PAGE: the ring's tail over the content band — the
        // seat's own render (the rules, the severity-styled rows, the
        // settle), the whole face living in its own module.
        Tab::Logs => logs.render(
            buf,
            area,
            hint_hover,
            filter_hover,
            modal_up,
            hits,
            filter_hits,
        ),
        // THE SETTING PAGE: the draft's centered block — the fields,
        // the walked row's seat, the rules and the widget legs, the
        // standing pane's options right of config, the whole face
        // living in its own module. The theme fields' breath stood at
        // the frame's head (the caller's guard).
        Tab::Setting => {
            setting.render(
                buf,
                area,
                theme_mode,
                hint_hover,
                row_hover,
                option_hover,
                modal_up,
                hits,
                row_hits,
                option_hits,
            );
        }
    }
}

/// The pane rule's hint targets: the left slot's legs — behind `─══
/// ` (the cap, the pair, the air: offset 4, the rule's own chrome) —
/// recorded against the bottom rule's row, the budget the rule's own
/// arithmetic (both slots' chrome, ten cells, minus the scroll
/// word's own). A rule that ran bare (no chosen) records nothing;
/// the scroll word passed here is the one the rendered rule spoke —
/// the rule the body names is the rule the targets name.
fn record_pane_hints(
    sink: &mut crate::tui::hint::HintSink,
    legs: Option<&[(&'static str, &'static str)]>,
    area: Rect,
    scrollback: usize,
) {
    if let Some(legs) = legs {
        let budget = area.width.saturating_sub(
            10 + ratatui::text::Span::raw(super::monitor::scroll_word(scrollback)).width() as u16,
        );
        sink.row(
            legs,
            area.x + 4,
            area.y + area.height.saturating_sub(1),
            budget,
            false,
        );
    }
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
/// and bottom borders stay put while the pane sweeps.
fn panel_body(content: Rect) -> Rect {
    Rect {
        x: content.x,
        y: content.y + 1,
        width: content.width,
        height: content.height.saturating_sub(2),
    }
}

#[cfg(test)]
mod tests;
