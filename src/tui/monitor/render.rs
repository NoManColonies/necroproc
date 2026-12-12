//! The monitor's pure render vocabulary: the horde row, the rules,
//! the spans' truncation, the scroll arithmetic, and the strip.

use parking_lot::Mutex;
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
use crate::tui::theme;
use crate::wire::ProcessSummary;

/// The horde summary's composer: one borderless line at the
/// very top of the frame — ABOVE the title rule — speaking the whole
/// world at a glance. Five buckets in fixed order, only the
/// non-empty ones spending cells, each wearing its glyph beside its
/// count: `● N alive` green, `○`↔`◉ N in-progress` cyan (the
/// work-in-flight transits — `Summoning`, `Rising`, `Dying` —
/// something is happening right now; the glyph walks the throbber's
/// two frames by the tick's parity, [`throb_glyph`], the beat
/// counter the dashboard's tree rows share), `● N degraded`
/// warning-yellow (the state's own unwell news — `Degraded(check)`
/// runs but should be looked at; the deps-failed hold stays
/// corpse-classified below), `◉ N crashed` red
/// (the operator's palette for this row — louder than the strip's
/// amber; a summary is a glance, not a strip), `○ N idle` dim — the
/// WIDE quiet bucket: `Idle` AND the stopped (`Banished`) rest here.
/// The glyphs are the count line's own face — fixed shapes, not the
/// palette's row glyphs (the idle bucket's `○` against the idle
/// row's `◌`). The separators recede dim. An empty catalog renders
/// an empty row — the rule below names the emptiness. This row is
/// the crashed report's HOME (the horde row's move): the strip above
/// it stays bare. Pure — the unit tests own every shape.
///
/// Behind the world's own states rides the FIFTH bucket — the
/// background throbber, the operations registry's voice on the line:
/// the walk-throbber itself (the progress dialog's rolled spinner
/// face, the crate's single throbber — NOT the state dot the
/// in-flight bucket speaks), walking `face` — the session's own
/// roll, taken when the count rose from empty — by the tick while
/// the registry holds ANY in-flight operation, the count riding the
/// label (pluralized honestly), the glyph span in the face's CYAN
/// for the tick (every face spins colored — the dialog title's exact
/// law), and the whole
/// thing — glyph and label alike — gone the moment the list empties.
/// It sits LAST: the line speaks the horde first, the daemon's own
/// background work after. The pulse never wears an outcome — it
/// disappears with the registry, the settled truth reading from
/// `/processes` as always.
pub(super) fn horde_spans(
    summaries: &[ProcessSummary],
    tick: usize,
    background: usize,
    face: &'static crate::cli::glyphs::Spinner,
) -> Vec<Span<'static>> {
    let mut alive = 0usize;
    let mut busy = 0usize;
    let mut degraded = 0usize;
    let mut crashed = 0usize;
    let mut idle = 0usize;
    for summary in summaries {
        match &summary.state {
            // Degraded speaks its OWN bucket — warning-yellow,
            // BEFORE crashed: unwell is news the alive bucket cannot
            // carry (running, but a human should look). A
            // deps-failed hold is corpse-like: the CRASHED bucket
            // speaks for it (the hold is retryable — its own law).
            State::Alive => alive += 1,
            State::Degraded(_) => degraded += 1,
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
        ("●", alive, "alive", Style::new().fg(theme::ALIVE)),
        (
            // The throbber's own face — the two frames walk by the
            // tick's parity; the const carries a trailing pad, and
            // the count's space is ours to place.
            crate::cli::glyphs::throb_glyph(tick).trim_end(),
            busy,
            "in-progress",
            Style::new().fg(theme::WORKING),
        ),
        (
            // The warning yellow — the strip's degraded hue, the
            // same palette the state word speaks.
            "●",
            degraded,
            "degraded",
            Style::new().fg(theme::DEGRADED),
        ),
        ("◉", crashed, "crashed", Style::new().fg(theme::CRASHED)),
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
    // THE BACKGROUND THROBBER: the registry's voice, last — present
    // exactly while operations are in flight, the rolled walk-face
    // turning by the tick (the dialog title's own glyph-and-color
    // law), the count pluralized honestly, gone the moment the list
    // empties. The label is the plan's own words, verbatim.
    if background > 0 {
        if !spans.is_empty() {
            spans.push(Span::styled(" · ", rule_style()));
        }
        let glyph = crate::cli::throb::glyph(face.glyphs, tick);
        match face.color(tick) {
            Some(color) => spans.push(Span::styled(
                glyph.to_string(),
                Style::new().fg(crate::tui::progress::glass_color(color)),
            )),
            None => spans.push(Span::raw(glyph.to_string())),
        }
        spans.push(Span::styled(
            format!(
                " {background} Pending background task{}",
                crate::cli::plural(background),
            ),
            Style::new(),
        ));
    }
    spans
}

/// The chrome style of a rule: the `─` caps and the `═` body
/// recede dim; only the information between them keeps its own styles.
pub(crate) fn rule_style() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

/// The TOP rule, left-anchored by job: `─══ <information> ═════════════─`
/// with the live-state strip hugging its edge behind a `══`, one space
/// of air each side, and the `═` body running the rest of the way to
/// the far cap (which always keeps at least `══` before it). The
/// vocabulary is the box-drawing pair: the caps are the SINGLE-line
/// bar `─` — the same light stroke as the logging pane's box below —
/// and the body is the DOUBLE-line bar `═`, the heavier chrome
/// marking the monitor's rules. Composed — no `Block`, no side junk.
/// Caps and body speak [`rule_style`]; the info spans ride in with
/// their own styles untouched. A narrow row truncates the information
/// first (`unicode_truncate` — the cut never splits a glyph; the
/// freed cells go back to the body), and below the rule's minimum
/// shape (`─══  ══─`, 8 cols) the mid zone retires and the body runs
/// bare between the caps. Pure — the draw hands it the words and the
/// pane's width; the tests own the arithmetic.
fn rule(info: Option<&[Span<'static>]>, width: u16) -> Line<'static> {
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
    spans.push(Span::styled("══", rule_style()));
    spans.push(Span::styled(" ", rule_style()));
    spans.extend(info);
    spans.push(Span::styled(" ", rule_style()));
    spans.push(body);
    spans.push(Span::styled("─", rule_style()));
    Line::from(spans)
}

/// The top rule: the live-state strip hugs the LEFT edge —
/// `─══ api · alive ═════════──` — the `═` body running to the right
/// cap. The draw hands it [`Monitor::info_spans`] and the pane's
/// width.
pub(crate) fn top_border(info: Option<&[Span<'static>]>, width: u16) -> Line<'static> {
    rule(info, width)
}

/// The bottom rule: the ruling gives it TWO jobs — the chosen
/// process's hint legs hug the LEFT edge (behind `══`, the
/// template's own face via [`crate::tui::hint`]), the SCROLL STATE
/// hugs the RIGHT edge: `─══ space presets · p pin ═════ live tail
/// ══─`. `live tail` while the pane sits at the parser's present
/// (scrollback 0), `history ↑ N` once the wheel has walked it back N
/// rows. The draw reads the scrollback under its own parser lock, so
/// the rule names exactly the window the body above it renders —
/// never a beat stale. At narrow widths the hints truncate FIRST
/// (the top rule's law — the cut never splits a glyph), retiring
/// whole when nothing fits; the scroll word keeps the right slot's
/// own law (the alone-rule's truncate). The state is chrome-speak:
/// dim, like the fill it interrupts. Hints ride in already styled —
/// the template's white keys and dim actions stand untouched.
pub(crate) fn bottom_border(
    hints: Option<&[Span<'static>]>,
    scrollback: usize,
    width: u16,
) -> Line<'static> {
    rule_dual(
        hints,
        &[Span::styled(scroll_word(scrollback), rule_style())],
        width,
    )
}

/// The bottom rule's right-slot word: `live tail` while the pane
/// sits at the parser's present (scrollback 0), `history ↑ N` once
/// the wheel has walked it back N rows. One truth for the rule's own
/// span AND the draw's hint-budget arithmetic — the hints' cells
/// never lie against the slot they share the row with.
pub(crate) fn scroll_word(scrollback: usize) -> String {
    if scrollback == 0 {
        "live tail".to_owned()
    } else {
        format!("history ↑ {scrollback}")
    }
}

/// The two-slot rule: the left information hugs its edge behind `══`,
/// the right information hugs its edge before `══` —
/// `─══ <left> ═══════ <right> ══─` — one space of air each side of
/// each slot, the `═` body running between. The left slot truncates
/// first (the hints' law — the cut never splits a glyph) and retires
/// whole when its budget is gone; the right slot keeps the
/// alone-rule's own law (truncated to the remainder). A narrow row
/// below the rule's minimum shape (`─══  ══─`, 8 cols) retires the
/// mid zone entirely — the body runs bare between the caps. Pure —
/// the tests own the arithmetic.
fn rule_dual(left: Option<&[Span<'static>]>, right: &[Span<'static>], width: u16) -> Line<'static> {
    let mut spans = vec![Span::styled("─", rule_style())];
    if width < 8 {
        if width >= 2 {
            spans.push(Span::styled("═".repeat(width as usize - 2), rule_style()));
            spans.push(Span::styled("─", rule_style()));
        }
        return Line::from(spans);
    }
    let right = truncate_spans(right, width - 8);
    let left = left.and_then(|spans| {
        // Both slots' chrome: the caps (2), the `══` pairs (4), and
        // four airs. Nothing left for even one cell retires the
        // hints whole — the scroll word keeps the row's job.
        let budget = (width as usize).saturating_sub(10 + spans_width(&right));
        let cut = truncate_spans(spans, budget as u16);
        (spans_width(&cut) > 0).then_some(cut)
    });
    let body = Span::styled(
        "═".repeat(
            width as usize
                - 6
                - spans_width(&right)
                - left.as_ref().map_or(2, |spans| spans_width(spans) + 4),
        ),
        rule_style(),
    );
    match left {
        Some(left) => {
            spans.push(Span::styled("══", rule_style()));
            spans.push(Span::styled(" ", rule_style()));
            spans.extend(left);
            spans.push(Span::styled(" ", rule_style()));
        }
        None => spans.push(Span::styled("══", rule_style())),
    }
    spans.push(body);
    spans.push(Span::styled(" ", rule_style()));
    spans.extend(right);
    spans.push(Span::styled(" ", rule_style()));
    spans.push(Span::styled("══", rule_style()));
    spans.push(Span::styled("─", rule_style()));
    Line::from(spans)
}

/// The chosen process's own hint legs — the monitor pane's bottom
/// rule's left slot, each leg keeping its own gate (the keybind-table
/// law: a hint only where the verb can work): `space presets` where
/// the chosen catalog holds TWO OR MORE presets (the count is the
/// gate — a chooser of one has nothing to choose); `p pin`/`p unpin`
/// names the toggle's CURRENT action;
/// `r restart` joins only where the daemon's restart gate would take
/// the call (an `Alive` process bounces, a `Crashed` corpse
/// revives, but an `Idle` process was never summoned and a
/// `Banished` one lost its pin's handle — the transitional states
/// hide it too: no restart inside a restart). A MODAL UP hides the
/// slot whole — the footer's truth law reaching the pane: the keys
/// the legs name answer the modal, not the pane (the toggleable
/// kinds' closing legs speak from the footer alone, the rule not
/// repeating them — the dedup holding under glass too), the table
/// rule's own hide-under-a-modal law arriving here. No chosen
/// process, no
/// legs — the rule runs bare to its scroll word. The legs speak
/// [`crate::tui::hint`]'s template: key white, action dim — the
/// compose happens at the draw, where the hover's bold and the
/// targets' recording live. The SCROLL legs ride the parser's own
/// truth, passed in from the draw's lock: `↑/↓ scroll` where the
/// history holds a row to climb into, `G tail` while the seat is
/// away from the live edge. Pure — the unit tests own every state's
/// set, the modal's hold, and the scroll gates.
pub(crate) fn process_hints(
    summary: Option<&ProcessSummary>,
    modal_up: bool,
    scroll_len: usize,
    scrollback: usize,
) -> Option<Vec<(&'static str, &'static str)>> {
    if modal_up {
        return None;
    }
    let summary = summary?;
    let mut legs: Vec<(&'static str, &'static str)> = Vec::new();
    if summary.presets.len() >= 2 {
        legs.push(("space", "presets"));
    }
    legs.push(("p", if summary.pinned { "unpin" } else { "pin" }));
    if matches!(
        summary.state,
        State::Alive | State::Degraded(_) | State::Crashed(_) | State::DepsFailed
    ) {
        legs.push(("r", "restart"));
    }
    // THE PANE'S OWN KEYS, the keybind-table law's gates: the arrows
    // speak where the history can work — a row scrolled off the top
    // exists to climb into (the depth read rides the same
    // parser-locked draw as the rule's scroll word, one snapshot) —
    // and `G tail` only while the pane sits away from the tail, where
    // the key would do nothing. No hint for a verb that cannot work.
    if scroll_len > 0 {
        legs.push(("↑/↓", "scroll"));
    }
    if scrollback > 0 {
        legs.push(("G", "tail"));
    }
    (!legs.is_empty()).then_some(legs)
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
pub(crate) fn scrolled(current: usize, delta: isize) -> usize {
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
        fact(format!("[{preset}]"));
    }
    // The health fact: the strip suffixes only `pending` — a warming
    // check is news the lifecycle state cannot speak (an `alive`
    // process still checking). A failed check is the state's own word
    // now (`degraded health`, the one dialect); none and healthy stay
    // quiet. The beat and the lifecycle re-syncs repaint it.
    if summary.health == crate::entity::Health::Pending {
        fact("pending".to_string());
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
        State::Alive => Style::new().fg(theme::ALIVE),
        // The retry cascade's command state rides with the other
        // `*-ing` states (cyan): work in progress.
        State::Summoning
        | State::Rising
        | State::RetryingDeps
        | State::Restarting
        | State::SwappingPreset(_) => Style::new().fg(theme::WORKING),
        // The warning pair: the degraded run and the deps-failed hold
        // stay the failed palette's yellow — a human should look, but
        // neither is the corpse's alarm.
        State::Degraded(_) | State::DepsFailed => Style::new().fg(theme::DEGRADED),
        // The corpse speaks red — glyph and word agree.
        State::Crashed(_) => Style::new().fg(theme::CRASHED),
        State::Idle | State::Banished | State::Dying => Style::new().add_modifier(Modifier::DIM),
    }
}
