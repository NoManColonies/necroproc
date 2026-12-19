//! The diary glass's shared text helpers: the hard wrap (the
//! cell-width accounting the tail-follow math rides), the tail
//! window, the wrapped grid, and the severity palette — the ring's
//! one face everywhere its words render (the modal's render site,
//! the old pane's heir). Pure — the unit tests own the wrap, the
//! tail window, and the palette's roles.

use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Line;
use tracing::Level;

use crate::util::logging::LogLine;

use unicode_truncate::UnicodeTruncateStr;

use crate::tui::theme;

/// Split `text` into rows of at most `width` display cells, grapheme- and
/// width-aware. THE WRAP IS THE ACCOUNTING: every chunk renders as
/// exactly one row, so the tail-follow math below never predicts what
/// ratatui would do — we own the wrap outright (hard, terminal-style,
/// like every other surface this project renders through, from the CLI's
/// passthrough to the monitor pane). Ring text is ANSI-free by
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
        Level::ERROR => Style::new().fg(theme::error()).add_modifier(Modifier::BOLD),
        Level::WARN => Style::new().fg(theme::warn()),
        Level::DEBUG | Level::TRACE => Style::new().add_modifier(Modifier::DIM),
        Level::INFO => Style::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::severity_style;
    use super::tail_rows;
    use super::theme;
    use super::wrap_chunks;
    use crate::util::logging::LogLine;
    use ratatui::style::Modifier;
    use ratatui::style::Style;
    use tracing::Level;

    fn log(text: &str) -> LogLine {
        LogLine {
            level: Level::INFO,
            text: text.to_owned(),
        }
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
        assert_eq!(error.fg, Some(theme::error()));
        assert!(error.add_modifier.contains(Modifier::BOLD));

        assert_eq!(severity_style(Level::WARN).fg, Some(theme::warn()));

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
