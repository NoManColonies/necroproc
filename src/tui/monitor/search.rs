//! A search owns one frozen terminal until the page lifts. Positions are
//! absolute screen rows; only the visible slice ever becomes a cell grid.
use std::sync::Arc;

use crossterm::event::KeyCode;
use ratatui::style::Color;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;

use super::Monitor;
use super::render;
use crate::screen::Cell;
use crate::screen::Paint;
use crate::screen::Window;
use crate::screen::terminals::Hit;
use crate::screen::terminals::Id;
use crate::screen::terminals::Terminals;
use crate::tui::freeze;
use crate::tui::search::Esc;
use crate::tui::search::Search;
use crate::tui::search::query_window;
use crate::tui::theme;

#[cfg(test)]
mod tests;

pub(in crate::tui) struct Page {
    owner: Arc<Terminals>,
    id: Id,
    input: Search,
    original: Window,
    hits: Vec<Hit>,
    sections: Vec<Section>,
    offset: usize, // rows above the results tail, like the live pane
    height: u16,
    grid: Option<Window>,
}

impl Drop for Page {
    fn drop(&mut self) {
        self.owner.free(self.id);
    }
}

impl Monitor {
    pub(in crate::tui) fn search_key(&mut self, key: KeyCode) -> Result<bool, String> {
        let Some(page) = &mut self.search else {
            if key != KeyCode::Char('/') {
                return Ok(false);
            }
            let Some(pane) = self.chosen_pane() else {
                return Ok(false);
            };
            let (id, original) = self.terminals.capture(pane.id())?;
            let mut input = Search::new();
            input.open();
            self.swap.reset();
            self.search = Some(Page {
                owner: self.terminals.clone(),
                id,
                input,
                height: original.rows(),
                original,
                hits: Vec::new(),
                sections: Vec::new(),
                offset: 0,
                grid: None,
            });
            return Ok(true);
        };
        let editing = page.input.editing();
        match key {
            KeyCode::Esc => {
                if page.input.esc() != Esc::Exit {
                    self.search = None;
                }
            }
            KeyCode::Char('/') if !editing => page.input.open(),
            _ if !editing => return Ok(false),
            KeyCode::Char(c) => {
                page.input.push(c);
                page.refresh()?;
            }
            KeyCode::Backspace if page.input.backspace() => page.refresh()?,
            KeyCode::Left => page.input.left(),
            KeyCode::Right => page.input.right(),
            KeyCode::Up => page.scroll(1),
            KeyCode::Down => page.scroll(-1),
            KeyCode::Enter => page.input.submit(),
            _ => {}
        }
        Ok(true)
    }
}

#[derive(Debug)]
struct Section {
    top: usize, // index of the opening rule in the result list
    first: usize,
    end: usize, // exclusive screen row
    position: usize,
}

impl Section {
    fn next(&self) -> usize {
        self.top + (self.end - self.first) + 3
    }
}

fn sections(hits: &[Hit], total: usize) -> Vec<Section> {
    let mut list: Vec<Section> = Vec::new();
    for hit in hits {
        let first = hit.start.0.saturating_sub(3);
        let end = (hit.end.0 + 4).min(total);
        if let Some(last) = list.last_mut()
            && first <= last.end
        {
            last.end = last.end.max(end);
        } else {
            list.push(Section {
                top: list.last().map_or(0, Section::next),
                first,
                end,
                position: total - 1 - hit.start.0,
            });
        }
    }
    list
}

impl Page {
    fn refresh(&mut self) -> Result<(), String> {
        self.offset = 0;
        self.grid = None;
        self.hits.clear();
        self.sections.clear();
        if self.input.filtering() {
            self.hits = self.owner.find(self.id, self.input.query())?;
            self.sections = sections(
                &self.hits,
                self.original.history() + usize::from(self.original.rows()),
            );
        }
        Ok(())
    }

    pub(in crate::tui) fn resize(&mut self, rows: u16, cols: u16) {
        // The holder's local resize is echoed by the daemon. A matching
        // echo must not discard scrolling since that first reflow.
        if (rows, cols) == (self.original.rows(), self.original.cols()) {
            return;
        }
        self.height = rows;
        self.owner.resize(self.id, rows, cols);
        if let Some(frame) = self.owner.window(self.id, None) {
            self.original = frame;
        }
        if let Err(err) = self.refresh() {
            tracing::warn!(target: crate::tui::LOG_TARGET, "scrollback search failed: {err}");
        }
    }

    pub(in crate::tui) fn limit(&self) -> usize {
        self.sections
            .last()
            .map_or(0, Section::next)
            .saturating_sub(self.height.into())
    }

    pub(super) fn scroll(&mut self, lines: isize) {
        let next = self.offset.saturating_add_signed(lines).min(self.limit());
        if next != self.offset {
            self.offset = next;
            self.grid = None;
        }
    }

    fn count(&self) -> String {
        let n = self.hits.len();
        format!("{n} match{}", if n == 1 { "" } else { "es" })
    }

    pub(in crate::tui) fn word(&self) -> Option<String> {
        self.input.filtering().then(|| {
            let mut word = self.count();
            if self.offset > 0 {
                word.push_str(&format!(" ↑ {}", self.offset));
            }
            word
        })
    }

    pub(in crate::tui) fn title(
        &self,
        info: &[Span<'static>],
        width: u16,
    ) -> (Line<'static>, Option<u16>) {
        let room = width.saturating_sub(8);
        let mut spans = render::truncate_spans(info, room.saturating_sub(16));
        if !spans.is_empty() {
            spans.push(Span::raw(" "));
        }
        let used = spans.iter().map(Span::width).sum::<usize>() as u16;
        let query = query_window(
            self.input.query(),
            self.input.caret(),
            room.saturating_sub(used + 2),
        );
        let x = 5 + used + query.caret_cell;
        spans.push(Span::styled(
            format!("/{} ", query.text),
            Style::new().fg(theme::warn()),
        ));
        (
            render::top_border(Some(&spans), width),
            (self.input.editing() && room >= 2 && x < width).then_some(x),
        )
    }

    pub(in crate::tui) fn window(&mut self, rows: u16, cols: u16) -> &Window {
        self.height = rows;
        if !self.input.filtering() {
            return &self.original;
        }
        if self
            .grid
            .as_ref()
            .is_none_or(|w| (w.rows(), w.cols()) != (rows, cols))
        {
            self.offset = self.offset.min(self.limit());
            self.grid = Some(self.compose(rows, cols));
        }
        self.grid.as_ref().expect("composed results")
    }

    pub(super) fn hardcopy(&mut self, rows: u16, cols: u16) -> String {
        let title = format!("search {} · {}", self.input.query(), self.count());
        freeze::results(self.window(rows, cols), &title, rows, cols)
    }

    fn compose(&self, rows: u16, cols: u16) -> Window {
        let mut grid = Window::new(rows, cols);
        let mut source: Option<Window> = None;
        let top = self.limit() - self.offset;
        let mut index = self.sections.partition_point(|s| s.next() <= top);
        for y in 0..rows {
            let line = top + usize::from(y);
            let Some(section) = self.sections.get(index) else {
                break;
            };
            let offset = line - section.top;
            if line + 1 == section.next() {
                index += 1; // blank gap, including after the last section
            } else if offset == 0 || line + 2 == section.next() {
                separator(&mut grid, y, section.position);
            } else {
                let row = section.first + offset - 1;
                if source
                    .as_ref()
                    .is_none_or(|w| row >= w.history() - w.offset() + usize::from(w.rows()))
                {
                    source = self.owner.window_from(self.id, Some(row), source);
                }
                if let Some(w) = &source {
                    let src = (row - (w.history() - w.offset())) as u16;
                    let first = self.hits.partition_point(|hit| hit.end.0 < row);
                    let mut hits = self.hits[first..].iter().peekable();
                    for x in 0..cols.min(w.cols()) {
                        while hits.peek().is_some_and(|hit| hit.end < (row, x)) {
                            hits.next();
                        }
                        let mut cell = w.cell(src, x).expect("visible cell").clone();
                        if hits.peek().is_some_and(|hit| hit.start <= (row, x)) {
                            cell.invert();
                        }
                        grid.put(y, x, cell);
                    }
                }
            }
        }
        grid
    }
}

fn separator(grid: &mut Window, y: u16, position: usize) {
    let ink = match theme::working() {
        Color::Cyan => Paint::Idx(6),
        Color::Indexed(i) => Paint::Idx(i),
        Color::Rgb(r, g, b) => Paint::Rgb(r, g, b),
        _ => Paint::Default,
    };
    let head = format!("@@@ {position} ");
    let mut chars = head.chars();
    for x in 0..grid.cols() {
        let glyph = chars.next().unwrap_or('─');
        grid.put(
            y,
            x,
            Cell::new(glyph.encode_utf8(&mut [0; 4]), ink, Paint::Default, 0),
        );
    }
}
