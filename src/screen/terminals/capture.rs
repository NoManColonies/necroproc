//! All engine references stay on the owner. Only coordinates and viewport
//! cells cross the channel, never a reference into a reflowable page.
use std::sync::atomic::Ordering;
use std::sync::mpsc::sync_channel;

use libghostty_vt::Error;
use libghostty_vt::point::Space;
use libghostty_vt::search::MatchBuffer;
use libghostty_vt::search::Search;
use libghostty_vt::snapshot::Decoder;
use libghostty_vt::terminal::ScrollViewport;

use super::Id;
use super::Message;
use super::Seat;
use super::Terminals;
use super::Window;
use super::WindowReader;

pub(super) const CONTINUATION: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Hit {
    pub start: (usize, u16),
    pub end: (usize, u16),
}

impl Terminals {
    pub(crate) fn capture(&self, source: Id) -> Result<(Id, Window), String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (reply, rx) = sync_channel(0);
        self.send(Message::Capture { source, id, reply });
        let frame = rx.recv().map_err(|_| "terminal owner stopped")??;
        Ok((id, frame))
    }

    pub(crate) fn find(&self, id: Id, needle: &str) -> Result<Vec<Hit>, String> {
        let (reply, rx) = sync_channel(0);
        self.send(Message::Find {
            id,
            needle: needle.to_owned(),
            reply,
        });
        rx.recv().map_err(|_| "terminal owner stopped")?
    }
}

impl Seat {
    pub(super) fn capture(&self) -> Result<Self, Error> {
        let offset = self.terminal.scrollbar()?.offset;
        let bytes = self
            .terminal
            .encode_snapshot_alloc(None)?
            .ok_or(Error::InvalidValue)?;
        let mut decoder = Decoder::new_buf(&bytes)?;
        decoder
            .set_compress_history_enabled(true)?
            .set_max_continuation_bytes(CONTINUATION)?;
        let mut terminal = decoder.decode()?;
        // Unlike the line cap, None for bytes restores a 10,000-byte limit.
        terminal
            .set_scrollback_max_lines(None)?
            .set_scrollback_max_bytes(Some(usize::MAX))?;
        terminal.scroll_viewport(ScrollViewport::Row(offset as usize))?;
        Ok(Self {
            terminal,
            capacity: None,
            reader: WindowReader::new(),
        })
    }

    pub(super) fn find(&mut self, needle: &str) -> Result<Vec<Hit>, Error> {
        let term = &mut self.terminal;
        let mut search = Search::new(term)?;
        search.set_needle(term, needle)?.run(term)?;
        let mut storage = MatchBuffer::new();
        let mut hits = Vec::with_capacity(search.total_matches()?);
        for selection in search.matches(term, &mut storage)? {
            let point = |p| {
                let c = term
                    .point_from_grid_ref(p, Space::Screen)?
                    .ok_or(Error::InvalidValue)?;
                Ok::<_, Error>((c.y as usize, c.x))
            };
            hits.push(Hit {
                start: point(selection.start())?,
                end: point(selection.end())?,
            });
        }
        hits.reverse();
        Ok(hits)
    }

    // Read a viewport containing `row` without disturbing the empty query's
    // anchor. The final viewport clamps at the bottom of the screen.
    pub(super) fn read_at(&mut self, row: usize, buffer: Option<Window>) -> Window {
        let bar = self.terminal.scrollbar().expect("live scrollbar");
        let history = (bar.total - bar.len) as usize;
        self.terminal
            .scroll_viewport(ScrollViewport::Row(row.min(history)))
            .expect("valid row");
        let window = self.window(buffer);
        self.terminal
            .scroll_viewport(ScrollViewport::Row(bar.offset as usize))
            .expect("restore viewport");
        window
    }
}
