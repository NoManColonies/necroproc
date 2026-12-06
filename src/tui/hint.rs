//! The keybind hint vocabulary: one template everywhere a key meets
//! its words — `<key> <action>`, the key span WHITE, the action span
//! DIM, the ` · ` separators dim — the page footers, the panel
//! rules' hint slots, and the modal hints all speak it. Pure — the
//! unit tests own the spans.

use ratatui::style::Color;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Span;

/// The chrome style of a hint: the actions and separators recede
/// dim; only the keys keep their white (the eye lands on the key).
fn dim() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

/// One hint leg's spans: `<key> <action>` — the key white, the
/// action dim behind it (the space rides the action's span; one leg,
/// two spans).
pub(crate) fn leg(key: &str, action: &str) -> Vec<Span<'static>> {
    vec![
        Span::styled(key.to_owned(), Style::new().fg(Color::White)),
        Span::styled(format!(" {action}"), dim()),
    ]
}

/// The hint row's spans: whole legs joined by the dim ` · ` — no
/// air: the panel slots and the footers add their own (the footer's
/// air is part of its honest measure, the panel slots' air is the
/// rule's own chrome).
pub(crate) fn compose(legs: &[(&str, &str)]) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    for (index, (key, action)) in legs.iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled(" · ", dim()));
        }
        spans.extend(leg(key, action));
    }
    spans
}

/// The composed row with one space of air each end — the footer's
/// own shape (the air is part of the budget's honest measure).
pub(crate) fn padded(legs: &[(&str, &str)]) -> Vec<Span<'static>> {
    let mut spans = vec![Span::raw(" ")];
    spans.extend(compose(legs));
    spans.push(Span::raw(" "));
    spans
}

/// The spans' total width — the budget laws' measure.
pub(crate) fn width(spans: &[Span<'static>]) -> usize {
    spans.iter().map(|span| span.width()).sum()
}

#[cfg(test)]
mod tests {
    use super::compose;
    use super::leg;
    use super::padded;
    use super::width;
    use ratatui::style::Color;
    use ratatui::style::Modifier;

    /// The template: the key span WHITE, the action dim, the
    /// separators dim — one vocabulary everywhere a key meets its
    /// words.
    #[test]
    fn the_leg_splits_key_and_action_along_the_template() {
        let spans = leg("q", "quit");
        assert_eq!(spans.len(), 2, "key and action, one leg");
        assert_eq!(spans[0].content, "q");
        assert_eq!(
            spans[0].style.fg,
            Some(Color::White),
            "the key speaks white"
        );
        assert_eq!(spans[1].content, " quit");
        assert!(
            spans[1].style.fg.is_none() && spans[1].style.add_modifier.contains(Modifier::DIM),
            "the action recedes dim"
        );
    }

    #[test]
    fn the_compose_joins_legs_with_the_dim_separator() {
        let spans = compose(&[("q", "quit"), ("tab", "procs")]);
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
        let spans = padded(&[("L", "logs")]);
        let text: String = spans.iter().map(|span| span.content.as_ref()).collect();
        assert_eq!(text, " L logs ", "the air is part of the measure");
        assert_eq!(width(&spans), 8);
    }
}
