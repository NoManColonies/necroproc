//! The setting page's body: the centered block, the two rules, the
//! rows' faces, and the standing selector's pane — the render's own
//! law, moved beside its paint.

use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Widget;

use super::DARK_ROW;
use super::GLYPH_FACES;
use super::GLYPH_ROW;
use super::LIGHT_ROW;
use super::MODE_ROW;
use super::RING_ROW;
use super::ROW_COUNT;
use super::SettingPage;
use super::options;
use crate::tui::hint::HintHit;
use crate::tui::hint::HintSink;
use crate::tui::hint::HintSurface;
use crate::tui::theme;

/// The body's own hint legs — the widget footer's home (the user's
/// word, byte for byte). Enter ALWAYS means save — never the field's;
/// the legs speak the four verbs and nothing else. The selector's
/// standing pane speaks its own ([`SELECTOR_LEGS`]).
const BODY_LEGS: [(&str, &str); 4] = [
    ("↑/↓", "select"),
    ("space", "interact"),
    ("r", "reset"),
    ("enter", "save"),
];

/// The selector pane's own legs — the footer's word while the pane
/// stands (the chooser's shape: the walk, the focus, the pick, the
/// close).
const SELECTOR_LEGS: [(&str, &str); 4] = [
    ("↑/↓", "select"),
    ("←/→", "focus"),
    ("space", "pick"),
    ("esc", "close"),
];

/// The page's title — the top rule's word.
const TITLE: &str = " setting ";

impl SettingPage {
    /// The page's body over the content area: THE CENTERED BLOCK
    /// first (the tree body's own law — half the horizontal slack
    /// around the block's widest row, half the vertical air above the
    /// first row when everything fits; an overflowing block clamps to
    /// the top), then the top rule (the title), the bottom rule (the
    /// widget's own hint legs — the selector's own while its pane
    /// stands), the draft's rows — each its field's label and value,
    /// the walked row speaking its seat visibly (the caret idiom the
    /// choosers speak: the yellow `>` in the gutter), the hovered row
    /// wrapped in the cyan pair (the dialogs' own sight). The
    /// selector's standing pane renders right of config: the `│` bar
    /// in the dim face between, the options the selectable list —
    /// the first option anchored to the field's own row, the yellow
    /// gutter on the walked option, the current choice's filled disk,
    /// the hovered option the cyan pair wears. The theme fields
    /// breathe through the caller's palette (the breath installed
    /// whole-frame before this render runs). The rows' and options'
    /// click rects land in the caller's registries — the click IS the
    /// walk's seat plus the interact on the row it chose (an option's
    /// click the pick). The mode state rides in as the copy it is:
    /// the mode row's truth read, never written (the live seat's
    /// movers are the pick's law).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::tui) fn render(
        &mut self,
        buf: &mut ratatui::buffer::Buffer,
        area: Rect,
        theme_mode: theme::ModeState,
        hint_hover: Option<(HintSurface, usize)>,
        row_hover: Option<usize>,
        option_hover: Option<usize>,
        modal_up: bool,
        hits: &mut Vec<(Rect, HintHit)>,
        row_hits: &mut Vec<(Rect, usize)>,
        option_hits: &mut Vec<(Rect, usize)>,
    ) {
        let top_row = Rect { height: 1, ..area };
        let top = crate::tui::monitor::top_border(Some(&[Span::raw(TITLE.to_owned())]), area.width);
        ratatui::widgets::Paragraph::new(top).render(top_row, buf);
        let bottom_row = Rect {
            y: area.y.saturating_add(area.height.saturating_sub(1)),
            height: 1,
            ..area
        };
        let mut sink = HintSink::new(HintSurface::SettingRule, hint_hover, modal_up, hits);
        let hover = sink.hovered();
        let legs: &[(&str, &str)] = if self.selector.is_some() {
            &SELECTOR_LEGS
        } else {
            &BODY_LEGS
        };
        let bottom = crate::tui::monitor::bottom_border(
            Some(&crate::tui::hint::compose(legs, hover)),
            0,
            area.width,
        );
        ratatui::widgets::Paragraph::new(bottom).render(bottom_row, buf);
        // THE WIDGET RULE'S TARGETS: the left slot's legs — behind
        // `─══` (the cap, the pair, the air: offset 4, the rule's own
        // chrome). The page has no scroll seat (the block centers or
        // clamps), so the rule's right slot stays bare.
        let budget = area.width.saturating_sub(10);
        sink.row(legs, area.x + 4, bottom_row.y, budget, false);

        let body = Rect {
            x: area.x,
            y: area.y.saturating_add(1),
            width: area.width,
            height: area.height.saturating_sub(2),
        };
        // THE BLOCK'S ROWS, composed fresh each frame — the draft's
        // truth (the edit's buffer speaking the capacity while the
        // caret stands there), the mode the session's state —
        // then the CENTERING (the tree body's own law): half the
        // horizontal slack around the block's widest row, half the
        // vertical air above the first row when everything fits; an
        // overflowing block clamps to the top (no air, no pad).
        let raw: Vec<Line<'static>> = (0..ROW_COUNT)
            .map(|index| self.row(index, theme_mode, row_hover))
            .collect();
        let widest = raw.iter().map(|row| row.width()).max().unwrap_or(0);
        let pad = (body.width as usize).saturating_sub(widest) / 2;
        let air = (body.height as usize).saturating_sub(raw.len()) / 2;
        let indent = " ".repeat(pad);
        let mut view: Vec<Line<'static>> = vec![Line::from(String::new()); air];
        view.extend(raw.into_iter().map(|row| {
            let mut indented = vec![Span::raw(indent.clone())];
            indented.extend(row.spans);
            Line::from(indented)
        }));
        ratatui::widgets::Paragraph::new(view).render(body, buf);

        // THE SEATS: the walked row's rect — the row's own cells at
        // its painted address (the block's origin: the pad left, the
        // air above) — recorded for the click's routing (the
        // strip_hits law: the geometry settles at the render, the one
        // site that always runs).
        row_hits.clear();
        for index in 0..ROW_COUNT {
            let y = body.y + air as u16 + index as u16;
            if y >= body.y + body.height {
                break;
            }
            row_hits.push((
                Rect {
                    x: body.x,
                    y,
                    width: body.width,
                    height: 1,
                },
                index,
            ));
        }

        // THE SELECTOR'S PANE: right of the config block — the `│`
        // bar in the dim face two cells after the block's widest row,
        // the options two cells past the bar, the FIRST OPTION
        // ANCHORED to the field's own row (the pane's y the field's
        // painted y). Each option its own line: the gutter (the
        // walked option the yellow mark), the disk (the current
        // choice filled), the name; the hovered option the cyan pair
        // wears (the dialogs' sight — the pair wins the gutter on
        // coincide). The options' rects join the registry beside the
        // rows' (the mouse reads the options first — a cell is one
        // or the other).
        option_hits.clear();
        if let Some(selector) = &self.selector {
            let names = options(selector.field);
            let anchor_y = body.y + air as u16 + selector.field as u16;
            let block_right = body.x + pad as u16 + widest as u16;
            let sep_x = block_right.saturating_add(2);
            let opts_x = sep_x.saturating_add(2);
            let current = self.current_index(selector.field, theme_mode, &names);
            for (index, name) in names.iter().enumerate() {
                let y = anchor_y + index as u16;
                if y >= body.y + body.height {
                    break;
                }
                if let Some(cell) = buf.cell_mut((sep_x, y)) {
                    cell.set_symbol("\u{2502}");
                    cell.set_style(Style::new().add_modifier(Modifier::DIM));
                }
                let line = self.option_line(index, selector.cursor, current, name, option_hover);
                let pane = Rect {
                    x: opts_x,
                    y,
                    width: body.width.saturating_sub(opts_x - body.x),
                    height: 1,
                };
                ratatui::widgets::Paragraph::new(line).render(pane, buf);
                option_hits.push((
                    Rect {
                        x: opts_x,
                        y,
                        width: pane.width,
                        height: 1,
                    },
                    index,
                ));
            }
        }
    }

    /// One option's line — the gutter (the walked option the yellow
    /// mark, the hovered pair the cyan that wins it on coincide),
    /// the disk (the current choice filled), the spoken name; the
    /// hovered option's cyan tail hugs the line's end (the dialogs'
    /// own wrap).
    fn option_line(
        &self,
        index: usize,
        cursor: usize,
        current: usize,
        name: &'static str,
        hovered: Option<usize>,
    ) -> Line<'static> {
        let hov = hovered == Some(index);
        let mut spans: Vec<Span<'static>> = Vec::new();
        if hov {
            spans.push(Span::styled("> ", Style::new().fg(theme::working())));
        } else if cursor == index {
            spans.push(Span::styled("> ", Style::new().fg(theme::caret())));
        } else {
            spans.push(Span::raw("  "));
        }
        let disk = if index == current { "●" } else { "○" };
        let mut disk_face = Style::new();
        if hov {
            disk_face = disk_face.add_modifier(Modifier::BOLD);
        }
        spans.push(Span::styled(format!("{disk} "), disk_face));
        spans.push(Span::raw(name.to_owned()));
        if hov {
            spans.push(Span::styled(" <", Style::new().fg(theme::working())));
        }
        Line::from(spans)
    }

    /// One row's line — the label and the value, the walked row's
    /// caret gutter (the choosers' idiom: the yellow `>` where the
    /// cursor stands), the hovered row wrapped in the cyan pair (the
    /// dialogs' own sight: `> ` wins the gutter on coincide — the
    /// yellow yields until the mouse leaves — and the ` <` hugs the
    /// line's tail). The mode reads the session's STATE (the live
    /// seat); the capacity's value is the edit's buffer while the
    /// caret stands in it; every other value the draft's.
    fn row(
        &self,
        index: usize,
        theme_mode: theme::ModeState,
        hovered: Option<usize>,
    ) -> Line<'static> {
        let walked = index == self.cursor;
        let hov = hovered == Some(index);
        let mut spans: Vec<Span<'static>> = Vec::new();
        if hov {
            // THE PAIR'S HEAD: cyan wins the gutter on coincide.
            spans.push(Span::styled("> ", Style::new().fg(theme::working())));
        } else if walked {
            spans.push(Span::styled("> ", Style::new().fg(theme::caret())));
        } else {
            spans.push(Span::raw("  "));
        }
        let (label, value) = match index {
            GLYPH_ROW => (
                "glyphs",
                GLYPH_FACES
                    .iter()
                    .find(|(_, theme)| *theme == self.draft.glyphs)
                    .map(|(spoken, _)| (*spoken).to_owned())
                    .unwrap_or_else(|| String::from("ascii")),
            ),
            RING_ROW => (
                "ring capacity",
                self.edit
                    .clone()
                    .unwrap_or_else(|| self.draft.ring_capacity.to_string()),
            ),
            LIGHT_ROW => ("theme light", self.draft.light.to_owned()),
            DARK_ROW => ("theme dark", self.draft.dark.to_owned()),
            MODE_ROW => (
                "mode",
                match theme_mode {
                    theme::ModeState::Light => String::from("light"),
                    theme::ModeState::Dark => String::from("dark"),
                    theme::ModeState::System(_) => String::from("system"),
                },
            ),
            _ => (
                "skip intro",
                if self.draft.skip_intro {
                    String::from("[x]")
                } else {
                    String::from("[ ]")
                },
            ),
        };
        // THE LABEL dim, the value in the plain face — the hint
        // template's own voices.
        spans.push(Span::styled(
            format!("{label}: "),
            Style::new().add_modifier(Modifier::DIM),
        ));
        spans.push(Span::styled(value, Style::new()));
        if hov {
            spans.push(Span::styled(" <", Style::new().fg(theme::working())));
        }
        Line::from(spans)
    }
}
