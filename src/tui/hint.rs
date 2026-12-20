//! The keybind hint vocabulary: one template everywhere a key meets
//! its words — `<key> <action>`, the key span WHITE, the action span
//! DIM, the ` · ` separators dim — the page footers, the panel
//! rules' hint slots, and the modal hints all speak it. The template
//! speaks MOUSE too: every hint site records its legs' clickable
//! targets at render (the strip_hits law — the geometry settles at
//! the render, the one site that always runs), a click on a target
//! fires the keybind through the REAL dispatch (a synthesized key
//! event fed to [`crate::tui::keys`]), and a motion over a leg
//! bolds it — colors and width untouched. The walk dialog's `esc
//! close` stays the one sight-only hint (Esc's own hand; the walk's
//! paint keeps its exactly-once law). Pure — the unit tests own the
//! spans, the targets, and the rects.

use std::ops::Range;

use crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Span;

use crate::tui::theme;

/// Which hint surface a hit or hover names — the render sites are
/// distinct, so the hover's bold lands on the site that owns the leg
/// and nowhere else, and a click routes through the surface's own
/// recorded rects.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HintSurface {
    /// The monitor page's footer.
    MonitorFooter,
    /// The dashboard page's footer.
    DashboardFooter,
    /// The footer under a toggleable modal — its one closing key's
    /// leg ([`super::modal::Kind::toggle_leg`]).
    ModalFooter,
    /// The dashboard table half's bottom rule's left slot.
    TableRule,
    /// The dashboard sidebar's floating hint row — the column's
    /// bottom row, the legs alone (no border grammar), present only
    /// while the column is focused over a real seat.
    SidebarRule,
    /// The monitor pane's bottom rule's left slot — the chosen
    /// process's own verbs.
    PaneRule,
    /// Every selector glass's right corner — the dropdown, the
    /// presets picker, the verb menu, the confirm glass, the
    /// category dialog.
    ChooserHint,
    /// The log page's global footer — the plain chrome face.
    LogsFooter,
    /// The setting page's global footer — the plain chrome face.
    SettingFooter,
    /// The log page's bottom rule's left slot — the widget's own
    /// hint legs (the user's word: never the global footer).
    LogsRule,
    /// The setting page's bottom rule's left slot — the widget's own
    /// hint legs (the user's word: never the global footer).
    SettingRule,
    /// The keybind catalog's right corner — the close always, the
    /// scroll only while the content overflows.
    HintsHint,
    /// The verb progress dialog's right corner — the close always, the
    /// scroll only while the rows overflow the capped glass.
    ProgressHint,
    /// The operation summary dialog's right corner — the close always,
    /// the scroll only while the sections overflow the capped glass.
    OperationsHint,
    /// The bare windows' own footer (`necroproc tree`,
    /// `necroproc tabular`) — the rules' grammar's `─══ … ══─` row's
    /// legs.
    BareFooter,
}

/// One recorded hint target: the surface the leg rides, the leg's
/// index in its row (the hover-bold's address), and the key a click
/// dispatches — the real keybind, replayed as a bare key event.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct HintHit {
    pub(crate) surface: HintSurface,
    pub(crate) leg: usize,
    pub(crate) key: KeyCode,
}

/// One hint site's render context: the surface the hits name, the
/// session's raw hover address ([`HintSink::hovered`] filters it to
/// the sink's own surface — a render site that shares its sink
/// re-addresses via [`HintSink::with_surface`]), the modal's truth
/// (the slots that hide under a modal read it — the footer sites
/// read their own arms instead), and the session's sink the target
/// rects land in. One sink threaded through every hint site; the
/// vector is cleared and refilled each frame (the strip_hits law:
/// the geometry settles at the render, the one site that always
/// runs).
pub(crate) struct HintSink<'a> {
    pub(crate) surface: HintSurface,
    hover: Option<(HintSurface, usize)>,
    pub(crate) modal_up: bool,
    hits: &'a mut Vec<(Rect, HintHit)>,
}

impl<'a> HintSink<'a> {
    /// The frame's hint context: the session's hover address
    /// (`(surface, leg)`) kept raw — the filter to this sink's own
    /// surface reads at [`HintSink::hovered`], so a shared sink can
    /// re-address to another site's surface whole.
    pub(crate) fn new(
        surface: HintSurface,
        hover: Option<(HintSurface, usize)>,
        modal_up: bool,
        hits: &'a mut Vec<(Rect, HintHit)>,
    ) -> Self {
        Self {
            surface,
            hover,
            modal_up,
            hits,
        }
    }

    /// The same context re-addressed to another surface: a render
    /// that hosts two hint sites under one session sink (the
    /// dashboard's table rule and the sidebar's float) reborrows the
    /// hits once per site — the hover address kept raw, the new
    /// surface's own [`HintSink::hovered`] doing the filtering.
    pub(crate) fn with_surface(&mut self, surface: HintSurface) -> HintSink<'_> {
        HintSink {
            surface,
            hover: self.hover,
            modal_up: self.modal_up,
            hits: &mut *self.hits,
        }
    }

    /// The session's hover address filtered to this sink's own
    /// surface — the bold's seat; another site's hover bolds nothing
    /// here.
    pub(crate) fn hovered(&self) -> Option<usize> {
        self.hover
            .filter(|(hit_surface, _)| *hit_surface == self.surface)
            .map(|(_, leg)| leg)
    }

    /// Records a composed hint row's targets against the origin: the
    /// offsets follow [`compose`]/[`padded`]'s own arithmetic (one
    /// leading air when the row is padded, the three-cell ` · `
    /// between legs), each target checked against the row's budget —
    /// a leg the budget cut records nothing (an invisible hint is no
    /// target). `air` is whether the row carries [`padded`]'s
    /// leading space; the corner hints pass their line's own first
    /// cell as `x`, so the arithmetic is the caller's either way.
    pub(crate) fn row(&mut self, legs: &[(&str, &str)], x: u16, y: u16, budget: u16, air: bool) {
        let mut offset = usize::from(air);
        for (index, (key, action)) in legs.iter().enumerate() {
            if index > 0 {
                offset += 3; // the ` · ` separator
            }
            for (key, cells) in targets(key, action) {
                let end = offset + cells.end;
                if end <= budget as usize {
                    self.hits.push((
                        Rect {
                            x: x.saturating_add((offset + cells.start) as u16),
                            y,
                            width: (cells.end - cells.start) as u16,
                            height: 1,
                        },
                        HintHit {
                            surface: self.surface,
                            leg: index,
                            key,
                        },
                    ));
                }
            }
            offset += Span::raw(*key).width() + 1 + Span::raw(*action).width();
        }
    }
}

/// The leg's clickable slices: each key's code with the leg cells it
/// claims — THE GRANULARITY LAW. A single-key leg is clickable AS A
/// WHOLE, key and action cells alike (the words are the key's own
/// name); a GROUPED leg splits per key (`↑/↓` → one cell each, the
/// `/` joining the glyphs inert, `up/down` → the words, the slash
/// inert, `tab/←/→` → the word and each arrow, the slashes inert)
/// and its label stays inert. Unmapped key strings speak but
/// don't click.
pub(crate) fn targets(key: &str, action: &str) -> Vec<(KeyCode, Range<usize>)> {
    let whole = Span::raw(key).width() + 1 + Span::raw(action).width();
    match key {
        // THE GROUPS: each key its own cells, the glue inert.
        "↑/↓" => vec![(KeyCode::Up, 0..1), (KeyCode::Down, 2..3)],
        "up/down" => vec![(KeyCode::Up, 0..2), (KeyCode::Down, 3..7)],
        "tab/←/→" => vec![
            (KeyCode::Tab, 0..3),
            (KeyCode::Left, 4..5),
            (KeyCode::Right, 6..7),
        ],
        // THE WHOLE LEGS: the named keybind's own cells, words
        // included.
        "tab" => vec![(KeyCode::Tab, 0..whole)],
        "space" => vec![(KeyCode::Char(' '), 0..whole)],
        "enter" => vec![(KeyCode::Enter, 0..whole)],
        "esc" => vec![(KeyCode::Esc, 0..whole)],
        single if single.chars().count() == 1 => {
            let ch = single.chars().next().expect("the guard matched");
            vec![(KeyCode::Char(ch), 0..whole)]
        }
        _ => Vec::new(),
    }
}

/// The chrome style of a hint: the actions and separators recede
/// dim; only the keys keep their white (the eye lands on the key).
fn dim() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

/// One hint leg's spans: `<key> <action>` — the key white, the
/// action dim behind it (the space rides the action's span; one leg,
/// two spans). THE HOVER: the leg under the pointer wears BOLD on
/// both spans — colors and width untouched (white→bold-white,
/// dim→bold-dim); an unhovered row renders byte-identical.
pub(crate) fn leg(key: &str, action: &str, hovered: bool) -> Vec<Span<'static>> {
    let mut key_style = Style::new().fg(theme::key());
    let mut action_style = dim();
    if hovered {
        key_style = key_style.add_modifier(Modifier::BOLD);
        action_style = action_style.add_modifier(Modifier::BOLD);
    }
    vec![
        Span::styled(key.to_owned(), key_style),
        Span::styled(format!(" {action}"), action_style),
    ]
}

/// The hint row's spans: whole legs joined by the dim ` · ` — no
/// air: the panel slots and the footers add their own (the footer's
/// air is part of its honest measure, the panel slots' air is the
/// rule's own chrome). The hovered leg's index bolds that leg alone;
/// the separators never bold.
pub(crate) fn compose(legs: &[(&str, &str)], hovered: Option<usize>) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    for (index, (key, action)) in legs.iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled(" · ", dim()));
        }
        spans.extend(leg(key, action, hovered == Some(index)));
    }
    spans
}

/// The composed row with one space of air each end — the footer's
/// own shape (the air is part of the budget's honest measure).
pub(crate) fn padded(legs: &[(&str, &str)], hovered: Option<usize>) -> Vec<Span<'static>> {
    let mut spans = vec![Span::raw(" ")];
    spans.extend(compose(legs, hovered));
    spans.push(Span::raw(" "));
    spans
}

/// The spans' total width — the budget laws' measure.
pub(crate) fn width(spans: &[Span<'static>]) -> usize {
    spans.iter().map(|span| span.width()).sum()
}

#[cfg(test)]
mod tests {
    use super::HintHit;
    use super::HintSink;
    use super::HintSurface;
    use super::compose;
    use super::leg;
    use super::padded;
    use super::targets;
    use super::theme;
    use super::width;
    use crossterm::event::KeyCode;
    use ratatui::layout::Rect;
    use ratatui::style::Modifier;

    /// The template: the key span WHITE, the action dim, the
    /// separators dim — one vocabulary everywhere a key meets its
    /// words.
    #[test]
    fn the_leg_splits_key_and_action_along_the_template() {
        let spans = leg("q", "quit", false);
        assert_eq!(spans.len(), 2, "key and action, one leg");
        assert_eq!(spans[0].content, "q");
        assert_eq!(
            spans[0].style.fg,
            Some(theme::key()),
            "the key speaks white"
        );
        assert_eq!(spans[1].content, " quit");
        assert!(
            spans[1].style.fg.is_none() && spans[1].style.add_modifier.contains(Modifier::DIM),
            "the action recedes dim"
        );
    }

    /// THE HOVER'S FACE: the hovered leg's BOTH spans wear BOLD —
    /// colors untouched, width untouched; the unhovered row renders
    /// byte-identical to the plain face.
    #[test]
    fn the_hover_bolds_both_spans_of_its_leg_alone() {
        let spans = compose(&[("q", "quit"), ("L", "logs")], Some(1));
        assert_eq!(spans.len(), 5);
        // The unhovered first leg stands plain.
        assert!(!spans[0].style.add_modifier.contains(Modifier::BOLD));
        assert!(!spans[1].style.add_modifier.contains(Modifier::BOLD));
        // The hovered leg: BOLD on both spans, colors untouched.
        assert!(
            spans[3].style.fg == Some(theme::key())
                && spans[3].style.add_modifier.contains(Modifier::BOLD),
            "the key speaks bold white"
        );
        assert!(
            spans[4].style.fg.is_none()
                && spans[4].style.add_modifier.contains(Modifier::DIM)
                && spans[4].style.add_modifier.contains(Modifier::BOLD),
            "the action speaks bold dim"
        );
        // The separator never bolds.
        assert!(!spans[2].style.add_modifier.contains(Modifier::BOLD));
        // The width stands — bold is a face, not a shape.
        let hovered: String = spans.iter().map(|span| span.content.as_ref()).collect();
        assert_eq!(hovered, "q quit · L logs");
        let plain = compose(&[("q", "quit"), ("L", "logs")], None);
        assert_eq!(width(&spans), width(&plain), "bold moves no cell");
        // And the unhovered row is byte-identical to the old face.
        for (hovered_span, plain_span) in spans.iter().zip(plain.iter()) {
            assert_eq!(hovered_span.content, plain_span.content);
        }
    }

    #[test]
    fn the_compose_joins_legs_with_the_dim_separator() {
        let spans = compose(&[("q", "quit"), ("tab", "procs")], None);
        assert_eq!(spans.len(), 5, "two legs, one separator");
        assert_eq!(spans[2].content, " · ");
        assert!(spans[2].style.add_modifier.contains(Modifier::DIM));
        // The words read exactly as they always have — the text is
        // the E2E needles' law.
        let text: String = spans.iter().map(|span| span.content.as_ref()).collect();
        assert_eq!(text, "q quit · tab procs");
        assert!(width(&spans) == 18, "the measure is the text's");
    }

    #[test]
    fn the_padded_row_carries_the_air_each_end() {
        let spans = padded(&[("L", "logs")], None);
        let text: String = spans.iter().map(|span| span.content.as_ref()).collect();
        assert_eq!(text, " L logs ", "the air is part of the measure");
        assert_eq!(width(&spans), 8);
    }

    /// THE GRANULARITY LAW: a single-key leg is one target covering
    /// the whole leg, key and action cells alike.
    #[test]
    fn the_single_key_leg_targets_the_whole_leg() {
        let hit = targets("q", "quit");
        assert_eq!(hit, vec![(KeyCode::Char('q'), 0..6)], "key and words alike");
        assert_eq!(targets("L", "logs"), vec![(KeyCode::Char('L'), 0..6)]);
        assert_eq!(targets("enter", "menu"), vec![(KeyCode::Enter, 0..10)]);
        assert_eq!(targets("esc", "close"), vec![(KeyCode::Esc, 0..9)]);
        assert_eq!(targets("p", "pin"), vec![(KeyCode::Char('p'), 0..5)]);
        assert_eq!(
            targets("space", "presets"),
            vec![(KeyCode::Char(' '), 0..13)]
        );
        assert_eq!(targets("tab", "procs"), vec![(KeyCode::Tab, 0..9)]);
    }

    /// THE GROUPS: `↑/↓` splits per glyph — one cell each, the `/`
    /// joining the glyphs and the label inert; `up/down` splits per
    /// word — the slash inert, the label inert; `tab/←/→` splits per
    /// key — the word and each arrow their own cells, the slashes
    /// and the label inert.
    #[test]
    fn the_grouped_legs_split_per_key_with_the_glue_inert() {
        assert_eq!(
            targets("↑/↓", "select"),
            vec![(KeyCode::Up, 0..1), (KeyCode::Down, 2..3)],
            "one cell per glyph, the slash and the label speak for \
             neither"
        );
        assert_eq!(
            targets("up/down", "scroll"),
            vec![(KeyCode::Up, 0..2), (KeyCode::Down, 3..7)],
            "the words click, the slash and the label do not"
        );
        assert_eq!(
            targets("tab/←/→", "focus"),
            vec![
                (KeyCode::Tab, 0..3),
                (KeyCode::Left, 4..5),
                (KeyCode::Right, 6..7),
            ],
            "the word and each arrow click, the slashes and the label \
             do not"
        );
    }

    /// THE RECORDED ROW: each leg's targets land as rects against
    /// the origin — the padded row's leading air and the three-cell
    /// separators follow compose's own arithmetic; the hit carries
    /// the surface, the leg's index, and the key.
    #[test]
    fn the_sink_records_each_legs_cells_against_the_origin() {
        let mut hits = Vec::new();
        let mut sink = HintSink::new(HintSurface::MonitorFooter, None, false, &mut hits);
        sink.row(&[("q", "quit"), ("L", "logs")], 10, 23, 80, true);
        assert_eq!(
            sink.hits.as_slice(),
            vec![
                (
                    Rect {
                        x: 11,
                        y: 23,
                        width: 6,
                        height: 1
                    },
                    HintHit {
                        surface: HintSurface::MonitorFooter,
                        leg: 0,
                        key: KeyCode::Char('q')
                    }
                ),
                (
                    Rect {
                        x: 20,
                        y: 23,
                        width: 6,
                        height: 1
                    },
                    HintHit {
                        surface: HintSurface::MonitorFooter,
                        leg: 1,
                        key: KeyCode::Char('L')
                    }
                ),
            ],
            "air, leg, separator, leg — the padded row's own map"
        );
    }

    /// THE GROUPED ROW: `↑/↓ select · enter menu` records two
    /// one-cell targets for the group and the whole-leg target for
    /// the single key.
    #[test]
    fn the_sink_records_the_groups_cells_individually() {
        let mut hits = Vec::new();
        let mut sink = HintSink::new(HintSurface::TableRule, None, false, &mut hits);
        sink.row(&[("↑/↓", "select"), ("enter", "menu")], 3, 11, 80, false);
        assert_eq!(
            sink.hits
                .iter()
                .map(|(rect, hit)| (rect.x, rect.width, hit.key, hit.leg))
                .collect::<Vec<_>>(),
            vec![
                (3, 1, KeyCode::Up, 0),
                (5, 1, KeyCode::Down, 0),
                (16, 10, KeyCode::Enter, 1),
            ],
            "the group splits, the single leg holds whole — the offsets \
             the row's own arithmetic (the leg width, then the separator)"
        );
    }

    /// THE BUDGET: a leg the row's budget cut records nothing — an
    /// invisible hint is no target; the legs that fit whole still
    /// speak.
    #[test]
    fn the_budget_dropped_leg_records_nothing() {
        let mut hits = Vec::new();
        let mut sink = HintSink::new(HintSurface::MonitorFooter, None, false, &mut hits);
        // ` L logs ` fits in 8; the separator and the next leg don't.
        sink.row(&[("L", "logs"), ("s", "shutdown")], 0, 23, 8, true);
        assert_eq!(sink.hits.len(), 1, "only the leg the budget kept");
        assert_eq!(sink.hits[0].1.key, KeyCode::Char('L'));
        // A cut into the single-key leg's own cells kills it too.
        sink.row(&[("q", "quit")], 0, 23, 4, true);
        assert_eq!(
            sink.hits.len(),
            1,
            "the cut leg lies if clicked — it records nothing"
        );
    }

    /// THE HOVER FILTER: the sink keeps only the session's hover
    /// address that names its own surface — another site's hover
    /// bolds nothing here.
    #[test]
    fn the_sink_filters_the_hover_to_its_own_surface() {
        let mut hits = Vec::new();
        let sink = HintSink::new(
            HintSurface::PaneRule,
            Some((HintSurface::MonitorFooter, 0)),
            false,
            &mut hits,
        );
        assert_eq!(sink.hovered(), None, "another surface's hover is not mine");
        let sink = HintSink::new(
            HintSurface::PaneRule,
            Some((HintSurface::PaneRule, 2)),
            false,
            &mut hits,
        );
        assert_eq!(sink.hovered(), Some(2), "my own hover seats the bold");
    }

    /// THE SHARED SINK: [`HintSink::with_surface`] re-addresses the
    /// context to another site's surface — the raw hover kept, the
    /// new surface's own filter reading it, the hits reborrowed for
    /// the re-addressed sink alone.
    #[test]
    fn the_shared_sink_readdresses_the_surface_keeping_the_raw_hover() {
        let mut hits = Vec::new();
        let mut sink = HintSink::new(
            HintSurface::TableRule,
            Some((HintSurface::SidebarRule, 1)),
            false,
            &mut hits,
        );
        assert_eq!(
            sink.hovered(),
            None,
            "the sidebar's hover is not the table rule's"
        );
        let sidebar = sink.with_surface(HintSurface::SidebarRule);
        assert_eq!(
            sidebar.hovered(),
            Some(1),
            "the re-addressed sink reads its own surface's hover"
        );
        // The reborrow ends with the re-addressed sink's scope; the
        // host sink stands after it.
        assert_eq!(
            sink.hovered(),
            None,
            "the host sink stands after the reborrow ends"
        );
    }
}
