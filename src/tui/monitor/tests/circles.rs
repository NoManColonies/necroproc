use super::*;

#[test]
fn bold_circles_preserve_summary_width_and_narrow_cuts() {
    let world = [summary("api", State::Rising), summary("db", State::Idle)];
    for (tick, glyph) in [(0, "○"), (1, "◉")] {
        let spans = horde_spans(&world, tick, 0, Glyphs::ASCII.spinners[0]);
        let text = format!("{glyph} 1 in-progress · ○ 1 idle");
        let width = text.chars().count();
        assert_eq!(Line::from(spans.clone()).width(), width);
        for budget in 0..=width {
            let cut = truncate_spans(&spans, budget as u16);
            assert_eq!(words(&cut), text.chars().take(budget).collect::<String>());
            for span in cut {
                let circle = matches!(span.content.trim(), "○" | "◉");
                assert_eq!(span.style.add_modifier.contains(Modifier::BOLD), circle);
            }
        }
    }
}
