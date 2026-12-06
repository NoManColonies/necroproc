//! The monitor's pure render vocabulary: the horde row, the rules,
//! the spans' truncation, the scroll arithmetic, and the strip.

use parking_lot::Mutex;
use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use unicode_truncate::UnicodeTruncateStr;
use vt100::Parser;

use crate::cli::glyphs::Glyphs;
use crate::cli::status;
use crate::entity::State;
use crate::tui::progress;
use crate::wire::ProcessSummary;

/// The horde summary's composer: one borderless line at the
/// very top of the frame — ABOVE the title rule — speaking the whole
/// world at a glance. Four buckets in fixed order, only the
/// non-empty ones spending cells, each wearing its glyph beside its
/// count: `● N alive` green, `○`↔`◉ N in-progress` cyan (the
/// work-in-flight transits — `Summoning`, `Rising`, `Dying` —
/// something is happening right now; the glyph walks the throbber's
/// two frames by the tick's parity, [`throb_glyph`], the beat
/// counter the dashboard's tree rows share), `◉ N crashed` red
/// (the operator's palette for this row — louder than the strip's
/// amber; a summary is a glance, not a strip), `○ N idle` dim — the
/// WIDE quiet bucket: `Idle` AND the stopped (`Banished`) rest here.
/// The glyphs are the count line's own face — fixed shapes, not the
/// palette's row glyphs (the idle bucket's `○` against the idle
/// row's `◌`). The separators recede dim. An empty catalog renders
/// an empty row — the rule below names the emptiness. This row is
/// the crashed report's HOME (the horde row's move): the strip above
/// it stays bare. Pure — the unit tests own every shape.
pub(super) fn horde_spans(summaries: &[ProcessSummary], tick: usize) -> Vec<Span<'static>> {
    let mut alive = 0usize;
    let mut busy = 0usize;
    let mut crashed = 0usize;
    let mut idle = 0usize;
    for summary in summaries {
        match &summary.state {
            // Degraded keeps the ALIVE bucket: running is running —
            // the horde row's arithmetic is unchanged (the
            // degradation rides the row's glyph and its word, not a
            // new bucket). A deps-failed hold is corpse-like: the
            // CRASHED bucket speaks for it.
            State::Alive | State::Degraded => alive += 1,
            State::Summoning
            | State::Rising
            | State::Dying
            | State::RetryingDeps
            | State::Restarting
            | State::SwappingPreset(_) => busy += 1,
            State::Crashed(_) | State::DepsFailed => crashed += 1,
            State::Idle | State::Banished => idle += 1,
        }
    }
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (glyph, count, word, style) in [
        ("●", alive, "alive", Style::new().fg(Color::Green)),
        (
            // The throbber's own face — the two frames walk by the
            // tick's parity; the const carries a trailing pad, and
            // the count's space is ours to place.
            crate::cli::glyphs::throb_glyph(tick).trim_end(),
            busy,
            "in-progress",
            Style::new().fg(Color::Cyan),
        ),
        ("◉", crashed, "crashed", Style::new().fg(Color::Red)),
        ("○", idle, "idle", rule_style()),
    ] {
        if count == 0 {
            continue;
        }
        if !spans.is_empty() {
            spans.push(Span::styled(" · ", rule_style()));
        }
        spans.push(Span::styled(format!("{glyph} {count} {word}"), style));
    }
    spans
}

/// The chrome style of a rule: the `─` caps and the `═` body
/// recede dim; only the information between them keeps its own styles.
fn rule_style() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

/// Which edge the information hugs (the ruling): the top rule
/// carries the strip at the LEFT, the bottom rule carries the scroll
/// state at the RIGHT — the fill takes the rest of the row either way.
#[derive(Clone, Copy)]
enum Anchor {
    Left,
    Right,
}

/// One rule row, anchored: `─══ <information> ═════════════─` with
/// the information hugging its edge behind a `══`, one space of air
/// each side, and the `═` body running the rest of the way to the far
/// cap (which always keeps at least `══` before it). The vocabulary
/// is the box-drawing pair: the caps are the SINGLE-line bar `─` —
/// the same light stroke as the logging pane's box below — and the
/// body is the DOUBLE-line bar `═`, the heavier chrome marking the
/// monitor's rules. Composed — no `Block`, no side junk. Caps
/// and body speak [`rule_style`]; the info spans ride in with their
/// own styles untouched. A narrow row truncates the information first
/// (`unicode_truncate` — the cut never splits a glyph; the freed cells
/// go back to the body), and below the rule's minimum shape
/// (`─══  ══─`, 8 cols) the mid zone retires and the body runs bare
/// between the caps. Pure — the draw hands it the words and the
/// pane's width; the tests own the arithmetic.
fn rule(info: Option<&[Span<'static>]>, width: u16, anchor: Anchor) -> Line<'static> {
    let mut spans = vec![Span::styled("─", rule_style())];
    if width < 8 {
        if width >= 2 {
            spans.push(Span::styled("═".repeat(width as usize - 2), rule_style()));
            spans.push(Span::styled("─", rule_style()));
        }
        return Line::from(spans);
    }
    let info = info
        .map(|spans| truncate_spans(spans, width - 8))
        .unwrap_or_default();
    let body = Span::styled(
        "═".repeat(width as usize - 6 - spans_width(&info)),
        rule_style(),
    );
    match anchor {
        Anchor::Left => {
            spans.push(Span::styled("══", rule_style()));
            spans.push(Span::styled(" ", rule_style()));
            spans.extend(info);
            spans.push(Span::styled(" ", rule_style()));
            spans.push(body);
        }
        Anchor::Right => {
            spans.push(body);
            spans.push(Span::styled(" ", rule_style()));
            spans.extend(info);
            spans.push(Span::styled(" ", rule_style()));
            spans.push(Span::styled("══", rule_style()));
        }
    }
    spans.push(Span::styled("─", rule_style()));
    Line::from(spans)
}

/// The top rule: the live-state strip hugs the LEFT edge —
/// `─══ api · alive ═════════──` — the `═` body running to the right
/// cap. The draw hands it [`Monitor::info_spans`] and the pane's
/// width.
pub(crate) fn top_border(info: Option<&[Span<'static>]>, width: u16) -> Line<'static> {
    rule(info, width, Anchor::Left)
}

/// The bottom rule: the ruling gives it a job — the SCROLL
/// STATE — and it hugs the RIGHT edge, the mirror of [`top_border`]:
/// `─═══════════ live tail ══─`. `live tail` while the pane sits at
/// the parser's present (scrollback 0), `history ↑ N` once the wheel
/// has walked it back N rows. The draw reads the scrollback under its
/// own parser lock, so the rule names exactly the window the body
/// above it renders — never a beat stale. The state is chrome-speak:
/// dim, like the fill it interrupts.
pub(crate) fn bottom_border(scrollback: usize, width: u16) -> Line<'static> {
    let text = if scrollback == 0 {
        "live tail".to_owned()
    } else {
        format!("history ↑ {scrollback}")
    };
    rule(
        Some(&[Span::styled(text, rule_style())]),
        width,
        Anchor::Right,
    )
}

/// The information's fit for the budget: whole spans while they fit,
/// then one `unicode_truncate` cut — the crate keeps whole glyphs, so
/// a wide `↑` or a CJK name never splits mid-character. The styles
/// ride along untouched. Shared with the draw: the summary row
/// pre-truncates through this same cut — one truncation law for the
/// whole frame.
pub(crate) fn truncate_spans(spans: &[Span<'static>], budget: u16) -> Vec<Span<'static>> {
    let mut left = budget as usize;
    let mut out = Vec::new();
    for span in spans {
        if left == 0 {
            break;
        }
        if span.width() <= left {
            left -= span.width();
            out.push(span.clone());
        } else {
            let (text, _) = span.content.unicode_truncate(left);
            out.push(Span::styled(text.to_owned(), span.style));
            break;
        }
    }
    out
}

/// The spans' display width in cells — the rule's arithmetic is
/// cell-exact, not char-counted.
fn spans_width(spans: &[Span<'static>]) -> usize {
    spans.iter().map(Span::width).sum()
}

/// The wheel's arithmetic: the current scrollback position moved by
/// `delta` notches' worth of rows, never below zero. The upper clamp is
/// vt100's own — `set_scrollback` clamps to the history's depth — so
/// this stays one pure, honest saturating step.
pub(super) fn scrolled(current: usize, delta: isize) -> usize {
    current.saturating_add_signed(delta)
}

/// Wheel one parser's view ([`Monitor::scroll_chosen`]'s engine, free
/// so the tests can drive a bare parser). One lock; the read of the
/// current position and the write of the new one share it, so a
/// subscription task's feed interleaves whole, never between.
pub(super) fn scroll_parser(parser: &Mutex<Parser>, lines: isize) {
    let mut parser = parser.lock();
    let current = parser.screen().scrollback();
    parser.screen_mut().set_scrollback(scrolled(current, lines));
}

/// The strip's spans for one summary — pure, so the words stay
/// unit-tested. THE PIN'S SUFFIX: the summary's pinned bit rides the
/// name — the same face every pinned surface wears
/// ([`progress::pin_suffix`]: the palette's glyph, the CLI pin
/// vocabulary's blue) — between the name and the fact chain, per the
/// row-face grammar; the monitor title is the pinned fact's home on
/// this pane. Field gating mirrors `cli::status::describe` exactly
/// (pid iff alive, uptime iff alive, attempt iff restarted, preset iff
/// selected): one vocabulary, two surfaces.
pub(super) fn strip(summary: &ProcessSummary, glyphs: &Glyphs) -> Vec<Span<'static>> {
    let mut spans = vec![Span::styled(
        summary.name.to_string(),
        Style::new().add_modifier(Modifier::BOLD),
    )];
    if summary.pinned {
        spans.push(progress::pin_suffix(glyphs));
    }
    spans.push(Span::raw(" · "));
    spans.push(Span::styled(
        status::state_text(summary.state.clone()),
        state_style(summary.state.clone()),
    ));
    let mut fact = |text: String| {
        spans.push(Span::raw(" · "));
        spans.push(Span::styled(text, Style::new().add_modifier(Modifier::DIM)));
    };
    if let Some(pid) = summary.pid {
        fact(format!("pid {pid}"));
    }
    if let Some(ms) = summary.uptime_ms {
        fact(format!("up {}", status::humanize_uptime(ms)));
    }
    if summary.restarts > 0 {
        fact(format!("attempt #{}", summary.restarts + 1));
    }
    if let Some(preset) = &summary.active_preset {
        fact(format!("preset {preset}"));
    }
    // The health fact: the strip suffixes only the news — a checked
    // attempt's pending (or, once continuous checks land, failed)
    // rides at the row's end, the same word the status tree speaks
    // ([`crate::entity::Health::as_fact`]). The beat and the lifecycle
    // re-syncs repaint it.
    if let Some(word) = summary.health.as_fact() {
        fact(word.to_string());
    }
    spans
}

/// The state's color: alive speaks green, the summoning/rising
/// transits speak cyan, a crash speaks RED — the corpse's own alarm,
/// glyph and word together (the crashed law) — DEGRADED and the
/// deps-failed hold keep the warning-yellow (running or held, but a
/// human should look — the plan's law: yellow in the state palette),
/// the quiet and dying states recede grey.
/// Roles, not surfaces. Shared with the
/// modals ([`super::modal`]): the dropdown's state dot is the strip's
/// palette.
pub(crate) fn state_style(state: State) -> Style {
    match state {
        State::Alive => Style::new().fg(Color::Green),
        // The retry cascade's command state rides with the other
        // `*-ing` states (cyan): work in progress.
        State::Summoning
        | State::Rising
        | State::RetryingDeps
        | State::Restarting
        | State::SwappingPreset(_) => Style::new().fg(Color::Cyan),
        // The warning pair: the degraded run and the deps-failed hold
        // stay the failed palette's yellow — a human should look, but
        // neither is the corpse's alarm.
        State::Degraded | State::DepsFailed => Style::new().fg(Color::Yellow),
        // The corpse speaks red — glyph and word agree.
        State::Crashed(_) => Style::new().fg(Color::Red),
        State::Idle | State::Banished | State::Dying => Style::new().add_modifier(Modifier::DIM),
    }
}
