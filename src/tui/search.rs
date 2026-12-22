//! The searchable catalog's shared state — the hand-rolled input (no
//! text-input widget ships with ratatui; a `tui-input` dep would be a
//! deliberate bump for thirty lines), the mode's ladder transitions,
//! and the fuzzy matcher: the case-insensitive subsequence. Pure — no
//! render, no wire. The monitor shares the input and ladder, but uses
//! native terminal search and lets Up/Down scroll during editing.
//! The two catalog surfaces (the dashboard's table half and
//! the process dropdown's glass) each own one of these and speak the
//! same grammar through it:
//!
//! `/` opens the mode; every printable char types (the mode owns the
//! keyboard — `q` types, never quits); the ARROWS belong to the INPUT
//! while the mode edits — Left/Right move the caret through the typed
//! text (typing inserts at it, Backspace eats before it), Up/Down are
//! swallowed (a one-line input has no vertical walk; the selection
//! waits for the mode to end — the filtered walk is the standing
//! keys' own). `enter` submits — the COMMIT BOUNDARY: the mode ends,
//! the filter stands. `esc` in the mode follows that boundary: over a
//! value not yet submitted (the fresh typing) the cancel exits AND
//! clears; over a submitted standing search (the mode re-entered) the
//! esc exits ONLY, the committed value staying. Outside the mode, esc
//! over a standing search clears it; with the search empty, esc is
//! whatever the surface's old esc was (the caller's business —
//! [`Esc::Unhandled`] hands the key back).
//!
//! The reset rides the VALUE, not the gesture: the caller resets its
//! view whenever the query actually changed — an insert, a Backspace
//! that ate, and every clear ([`Esc::Cancelled`] /
//! [`Esc::Cleared`]); the value-intact gestures (the no-op open, the
//! submit, the exit-only esc, the caret's own left/right) never
//! reset. [`Search`] reports exactly that: the transitions that
//! change the value are the ones whose callers owe the reset.

/// What one `esc` asks of the surface, per the ladder. The caller
/// performs: `Exit`/`Unhandled` change no value (no view reset);
/// `Cancelled`/`Cleared` cleared the query (the rows grow back —
/// reset the view to the top).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tui) enum Esc {
    /// The mode was off and the query empty — the old esc, handed
    /// back (the glass closes; the table's esc stays unmapped).
    Unhandled,
    /// The mode ended over a submitted (committed) value — the
    /// exit-only esc. The value stands; no reset.
    Exit,
    /// The fresh cancel: the mode ended AND the uncommitted typing
    /// cleared whole. The value changed — reset the view.
    Cancelled,
    /// The standing search's undo: the mode was already off, the
    /// esc cleared the submitted query. The value changed — reset
    /// the view.
    Cleared,
}

/// The search mode's state on one surface: the query, the editing
/// bit, and the commit boundary's own bookkeeping. The invariant the
/// transitions keep: a query that exists while the mode is OFF is
/// always a submitted one — every uncommitted escape route clears
/// whole. That invariant is what lets `/` over a standing value know
/// it is a re-entry (the esc then exits without clearing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct Search {
    /// The query — the filter's own text. Empty matches everything
    /// (the unfiltered law).
    query: String,
    /// The caret — the char INDEX into the query the next keystroke
    /// speaks at (a char count, never a byte offset: the queries are
    /// typed chars, so index == boundary always). Left/Right walk it,
    /// typing inserts before it, Backspace eats before it. Invariant:
    /// `caret <= query.chars().count()`.
    caret: usize,
    /// The mode's bit: the surface owns the keyboard while this
    /// stands.
    editing: bool,
    /// The commit boundary: whether the current value was submitted
    /// (`enter`) and not typed over since. Set at the submit, cleared
    /// by any edit; `/` over a standing (non-empty, mode-off) query
    /// inherits it — the re-entry the esc ladder reads.
    committed: bool,
}

impl Search {
    pub(in crate::tui) fn new() -> Self {
        Self {
            query: String::new(),
            caret: 0,
            editing: false,
            committed: false,
        }
    }

    /// The mode's bit — the capture's gate: the surface's keys are
    /// owned whole while this stands.
    pub(in crate::tui) fn editing(&self) -> bool {
        self.editing
    }

    /// A submitted, non-empty query standing while the mode is off —
    /// the state whose esc is the clear (never the old esc).
    pub(in crate::tui) fn standing(&self) -> bool {
        !self.editing && !self.query.is_empty()
    }

    /// Whether the query narrows anything at all — the matcher's own
    /// gate (empty matches everything).
    pub(in crate::tui) fn filtering(&self) -> bool {
        !self.query.is_empty()
    }

    /// The query's text — the render faces' input.
    pub(in crate::tui) fn query(&self) -> &str {
        &self.query
    }

    /// The caret's char index — the render faces' input (the caret CELL
    /// is computed from it at the render — the terminal's own cursor
    /// rides there; [`query_window`] sizes the visible query).
    pub(in crate::tui) fn caret(&self) -> usize {
        self.caret
    }

    /// The tests' query seat — the pure unit tests' way to stand a
    /// query without walking the whole ladder
    /// ([`crate::tui::modal::Kind::modal_glass_slot`]'s own shape).
    #[cfg(test)]
    pub(in crate::tui) fn set_query(&mut self, query: &str) {
        self.query = query.to_owned();
        self.caret = query.chars().count();
    }

    /// `/`: the mode opens. Over a standing value this is the
    /// RE-ENTRY — the committed bit inherited, so the mode's first
    /// esc will exit without clearing. The caret parks at the END
    /// (the natural continuation of the value — typing appends until
    /// an arrow says otherwise). No value change (the no-op open
    /// never resets the view).
    pub(in crate::tui) fn open(&mut self) {
        self.committed = !self.query.is_empty();
        self.caret = self.query.chars().count();
        self.editing = true;
    }

    /// A printable char INSERTED AT THE CARET (before the char under
    /// it — `po|st` taking `s` reads `post`), the caret stepping past
    /// its own insert. Always a value change — the caller resets its
    /// view.
    pub(in crate::tui) fn push(&mut self, c: char) {
        if !self.editing {
            return;
        }
        let head = self.query.chars().take(self.caret).collect::<String>();
        let tail = self.query.chars().skip(self.caret).collect::<String>();
        self.query = format!("{head}{c}{tail}");
        self.caret += 1;
        self.committed = false;
    }

    /// Backspace: eats the char BEFORE the caret. `true` when a char
    /// actually came off — a value change, the caller resets its
    /// view; `false` on an already-empty query or a caret at the
    /// head (nothing changed, no reset).
    pub(in crate::tui) fn backspace(&mut self) -> bool {
        if !self.editing || self.caret == 0 {
            return false;
        }
        let head = self.query.chars().take(self.caret - 1).collect::<String>();
        let tail = self.query.chars().skip(self.caret).collect::<String>();
        self.query = format!("{head}{tail}");
        self.caret -= 1;
        self.committed = false;
        true
    }

    /// LEFT: the caret steps back one char (bounded at the head).
    /// Never a value change — the caller owes no reset. Inert
    /// outside the mode.
    pub(in crate::tui) fn left(&mut self) {
        if self.editing {
            self.caret = self.caret.saturating_sub(1);
        }
    }

    /// RIGHT: the caret steps forward one char (bounded at the tail).
    /// Never a value change — the caller owes no reset. Inert
    /// outside the mode.
    pub(in crate::tui) fn right(&mut self) {
        if self.editing {
            self.caret = (self.caret + 1).min(self.query.chars().count());
        }
    }

    /// `enter`: the COMMIT BOUNDARY — the mode ends, the filter
    /// stands, the value is committed. No value change (a submit over
    /// a standing search never resets the view).
    pub(in crate::tui) fn submit(&mut self) {
        if !self.editing {
            return;
        }
        self.editing = false;
        self.committed = true;
    }

    /// `esc`, per the ladder — see [`Esc`] for the caller's duties.
    pub(in crate::tui) fn esc(&mut self) -> Esc {
        if self.editing {
            self.editing = false;
            if self.committed {
                // The re-entry's exit-only esc: the committed value
                // stays standing, the view untouched.
                return Esc::Exit;
            }
            // The fresh cancel: nothing was committed, the typing
            // goes whole.
            self.query.clear();
            self.caret = 0;
            self.committed = false;
            return Esc::Cancelled;
        }
        if !self.query.is_empty() {
            // The standing search's undo — the submitted value's
            // clear. A value change: the rows grow back.
            self.query.clear();
            self.caret = 0;
            self.committed = false;
            return Esc::Cleared;
        }
        Esc::Unhandled
    }

    /// The fuzzy match: the case-insensitive subsequence — the
    /// query's chars in order against the name. The empty query
    /// matches everything (the unfiltered law).
    pub(in crate::tui) fn matches(&self, name: &str) -> bool {
        is_match(&self.query, name)
    }
}

/// The matcher, free-standing — the pure core [`Search::matches`]
/// speaks. A filter, never a re-rank: the caller keeps the catalog's
/// order (the walk, the hit-test, Enter's dispatch all read the
/// searched set in the world's own order).
fn is_match(query: &str, name: &str) -> bool {
    let query = query.to_lowercase();
    let mut wanted = query.chars();
    // The first char to find — an empty query matches everything.
    let Some(mut needle) = wanted.next() else {
        return true;
    };
    for c in name.to_lowercase().chars() {
        if c == needle {
            match wanted.next() {
                Some(next) => needle = next,
                // Every query char found, in order.
                None => return true,
            }
        }
    }
    false
}

/// One edit's visible query — [`query_window`]'s answer. The window
/// law keeps the caret's cell visible under any query length: the
/// composer paints this text and the terminal's own cursor lands at
/// [`QueryWindow::caret_cell`] inside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tui) struct QueryWindow {
    /// The visible text — the query whole when it fits the budget,
    /// else the window containing the caret (a head-trimmed tail
    /// window, the trimmed head marked [`QueryWindow::head_trimmed`]).
    pub(in crate::tui) text: String,
    /// The caret's CELL offset inside `text` — where the terminal's
    /// own cursor lands (between `text`'s chars per the caret's char
    /// index: after the whole window when the caret parked at the
    /// query's tail).
    pub(in crate::tui) caret_cell: u16,
    /// Whether the head was cut to fit (`…` marks it in the composer).
    pub(in crate::tui) head_trimmed: bool,
}

/// THE WINDOW LAW (the real cursor's own): the query's visible window
/// under a cell budget. A query that fits paints whole — the caret
/// cell its prefix's width. An overflowing query paints a window that
/// ALWAYS contains the caret: the greedy walks the head forward (the
/// window hugging the query's tail) until the caret's own boundary
/// would be crossed, then walks the tail back — the maximal fitting
/// window that still holds the caret, tail-anchored. The trimmed head
/// reserves one cell for the `…` marker (a second pass under the
/// shorter budget — the marker only ever pushes the window further
/// tail-ward). Degenerates stay honest: a budget that cannot even
/// hold the caret's own char keeps that char (the glass clips it —
/// the claim clamps nowhere). Pure — the composers and the caret
/// cells both read it, the pins own the arithmetic.
pub(in crate::tui) fn query_window(query: &str, caret: usize, budget: u16) -> QueryWindow {
    use unicode_width::UnicodeWidthStr;

    const ELLIPSIS: &str = "\u{2026}"; // … — the trimmed head's marker
    let chars: Vec<char> = query.chars().collect();
    let width_between = |from: usize, to: usize| -> u16 {
        chars[from..to]
            .iter()
            .map(|c| c.to_string().width() as u16)
            .sum()
    };

    // The whole query fits: the window IS the query.
    if width_between(0, chars.len()) <= budget {
        return QueryWindow {
            text: query.to_owned(),
            caret_cell: width_between(0, caret),
            head_trimmed: false,
        };
    }
    // The greedy: the head walks forward while it can (never past the
    // caret), then the tail walks back (never past the caret's own
    // char) — the maximal fitting window containing the caret.
    let greedy = |budget: u16| -> (usize, usize) {
        let (mut from, mut to) = (0, chars.len());
        while to > from && width_between(from, to) > budget {
            if from < caret {
                from += 1;
            } else if to > caret + 1 {
                to -= 1;
            } else {
                break; // the caret's own char overflows alone — it stays
            }
        }
        (from, to)
    };

    // First pass under the whole budget: an untrimmed answer is done
    // (the text may still be tail-clipped — the caret at the head
    // walks the tail back, the head intact).
    let (from, to) = greedy(budget);
    if from == 0 {
        return QueryWindow {
            text: chars[..to].iter().collect(),
            caret_cell: width_between(0, caret),
            head_trimmed: false,
        };
    }

    // The head trimmed: the `…` marker spends its cell — a second
    // pass under the shorter budget (its window can only sit further
    // tail-ward, the trim staying true).
    let marker = ELLIPSIS.width() as u16;
    let (from, to) = greedy(budget.saturating_sub(marker));
    QueryWindow {
        text: format!("{ELLIPSIS}{}", chars[from..to].iter().collect::<String>()),
        caret_cell: marker + width_between(from, caret),
        head_trimmed: true,
    }
}

#[cfg(test)]
mod tests {
    use super::Esc;
    use super::Search;
    use super::query_window;

    /// THE WINDOW LAW'S PINS: a fitting query paints whole (the caret
    /// cell its prefix's width); an overflowing query paints the
    /// tail-anchored window containing the caret, the trimmed head
    /// marked — and the degenerates stay honest (the caret's own
    /// char kept, the marker spending its cell, a tail-clip at the
    /// head's caret unmarked).
    #[test]
    fn the_window_law_fits_trims_and_keeps_the_caret() {
        // Fits: the query whole, the caret cell the prefix's width.
        let window = query_window("post", 4, 10);
        assert_eq!(window.text, "post");
        assert_eq!(window.caret_cell, 4);
        assert!(!window.head_trimmed);

        // Overflows, caret at the tail: the maximal tail window that
        // fits, the caret at its end, the head marked.
        let window = query_window("abcdefghij", 10, 5);
        assert_eq!(window.text, "\u{2026}ghij");
        assert_eq!(window.caret_cell, 5, "the marker plus the tail's four");
        assert!(window.head_trimmed);

        // Overflows, caret mid: the window holds the caret's seat and
        // everything after it that fits — the caret right after the
        // marker when the tail alone spends the budget.
        let window = query_window("abcdefghij", 3, 5);
        assert_eq!(window.text, "\u{2026}defg");
        assert_eq!(window.caret_cell, 1, "the caret before 'd'");
        assert!(window.head_trimmed);

        // Overflows, caret at the head: the tail walks back — the
        // maximal head that fits, no marker (the head is intact).
        let window = query_window("abcdefghij", 0, 5);
        assert_eq!(window.text, "abcde");
        assert_eq!(window.caret_cell, 0);
        assert!(!window.head_trimmed);

        // Degenerate: the caret's own char alone overflows the
        // budget — the char stays (the tail's guard), the glass
        // clips (the claim clamps nowhere). A budget that holds the
        // wide char fits the marker before it.
        let window = query_window("\u{5b57}a", 0, 1);
        assert_eq!(window.text, "\u{5b57}");
        assert_eq!(window.caret_cell, 0);
        let window = query_window("\u{5b57}a", 2, 2);
        assert_eq!(window.text, "\u{2026}a");
        assert_eq!(window.caret_cell, 2, "the marker plus the wide char");
        assert!(window.head_trimmed);
    }

    #[test]
    fn the_empty_query_matches_everything() {
        let search = Search::new();
        assert!(search.matches(""));
        assert!(search.matches("api"));
        assert!(search.matches("Web-Tier"));
        assert!(!search.filtering(), "empty never filters");
    }

    /// THE CARET RIDES THE ARROWS: Left/Right walk it (bounded at
    /// both ends), typing INSERTS at it, Backspace eats before it —
    /// `pst` walked to `p|st` taking `o` reads `post`.
    #[test]
    fn the_caret_rides_the_arrows_and_the_keystrokes() {
        let mut search = Search::new();
        search.open();
        for c in "pst".chars() {
            search.push(c);
        }
        assert_eq!(search.query(), "pst");
        assert_eq!(search.caret(), 3, "the caret parked at the tail");

        // LEFT ×2: the caret steps back over 's' onto the head gap.
        search.left();
        search.left();
        assert_eq!(search.caret(), 1);
        search.left();
        search.left();
        assert_eq!(search.caret(), 0, "the head bounds");

        // The INSERT at the head: `o` before `p` reads "opst".
        search.push('o');
        assert_eq!(search.query(), "opst");
        assert_eq!(search.caret(), 1, "the caret stepped past its insert");

        // Backspace EATS BEFORE THE CARET: the 'o' goes.
        assert!(search.backspace());
        assert_eq!(search.query(), "pst");
        assert_eq!(search.caret(), 0);

        // RIGHT walks forward, bounded at the tail.
        search.right();
        search.right();
        assert_eq!(search.caret(), 2);
        search.right();
        search.right();
        search.right();
        assert_eq!(search.caret(), 3, "the tail bounds");

        // Backspace at the tail pops the 't'; at the HEAD it eats
        // nothing.
        assert!(search.backspace());
        assert_eq!(search.query(), "ps");
        search.left();
        search.left();
        assert!(!search.backspace(), "the head eats nothing");
        assert_eq!(search.query(), "ps", "nothing came off");
        assert_eq!(search.caret(), 0);
    }

    /// THE CARET RESPECTS THE MODE: the open parks it at the END (the
    /// natural continuation), the clear zeroes it whole, the
    /// outside-the-mode arrows are inert.
    #[test]
    fn the_caret_respects_the_mode_and_the_clear() {
        let mut search = Search::new();
        search.set_query("api");

        // The open parks at the end; typing appends.
        search.open();
        assert_eq!(search.caret(), 3, "the open parks at the tail");
        search.push('x');
        assert_eq!(search.query(), "apix", "the tail append");
        search.submit();

        // The RE-ENTRY parks at the end of the standing value.
        search.open();
        assert_eq!(search.caret(), 4, "the re-entry parks at the tail");

        // The exit-only esc keeps the value (and its parked caret);
        // the standing CLEAR zeroes the caret whole.
        assert!(matches!(search.esc(), Esc::Exit));
        assert!(matches!(search.esc(), Esc::Cleared));
        assert_eq!(search.query(), "");
        assert_eq!(search.caret(), 0, "the clear zeroes the caret");

        // The FRESH CANCEL zeroes too.
        search.open();
        search.push('w');
        assert!(matches!(search.esc(), Esc::Cancelled));
        assert_eq!(search.caret(), 0, "the cancel zeroes the caret");

        // The arrows OUTSIDE the mode are inert.
        search.right();
        search.left();
        assert_eq!(search.caret(), 0, "the mode-off arrows never move");

        // The caret at the HEAD: the insert speaks first, the mode's
        // re-entry over an empty query parks at 0.
        search.open();
        assert_eq!(search.caret(), 0, "the empty query's park is the head");
        search.push('a');
        assert_eq!(search.query(), "a", "the head insert");
    }

    #[test]
    fn the_matcher_is_a_case_insensitive_subsequence() {
        let mut search = Search::new();
        search.query = String::from("ap");
        assert!(search.matches("api"));
        assert!(search.matches("postgres-api"), "in order, with gaps");
        assert!(!search.matches("pa"), "order matters");
        assert!(!search.matches("web"), "no match, no match");

        search.query = String::from("AP");
        assert!(search.matches("api"), "the query folds");
        search.query = String::from("wB");
        assert!(search.matches("Web-Tier"), "the name folds too");
    }

    #[test]
    fn a_single_char_match_is_a_contains_in_order() {
        let mut search = Search::new();
        search.query = String::from("e");
        assert!(search.matches("web"));
        assert!(!search.matches("api"));
    }

    #[test]
    fn open_starts_the_mode_and_inherits_the_commit_boundary() {
        // Fresh open over nothing: uncommitted — the esc cancels.
        let mut search = Search::new();
        search.open();
        assert!(search.editing());
        assert!(!search.committed);

        // The re-entry over a standing value: committed — the esc
        // exits only.
        let mut standing = Search::new();
        standing.query = String::from("api");
        standing.committed = true;
        standing.open();
        assert!(standing.editing());
        assert!(standing.committed, "the standing value is the re-entry");
    }

    #[test]
    fn push_edits_and_uncommits() {
        let mut search = Search::new();
        search.open();
        search.push('a');
        search.push('p');
        assert_eq!(search.query(), "ap");
        assert!(!search.committed, "the typing is uncommitted");

        search.submit();
        assert!(search.committed);
        search.open();
        search.push('i');
        assert!(!search.committed, "an edit over the re-entry uncommits");
    }

    #[test]
    fn push_outside_the_mode_is_inert() {
        let mut search = Search::new();
        search.push('x');
        assert_eq!(search.query(), "", "the mode owns the typing");
    }

    #[test]
    fn backspace_reports_whether_the_value_changed() {
        let mut search = Search::new();
        search.open();
        assert!(!search.backspace(), "nothing to pop — no change");

        search.push('a');
        assert!(search.backspace(), "the pop is a change");
        assert_eq!(search.query(), "");
        assert!(!search.committed);
    }

    #[test]
    fn submit_ends_the_mode_and_commits() {
        let mut search = Search::new();
        search.open();
        search.push('a');
        search.submit();
        assert!(!search.editing());
        assert!(search.committed);
        assert_eq!(search.query(), "a", "the filter stands");
    }

    #[test]
    fn the_esc_ladder_follows_the_commit_boundary() {
        // Fresh typing: the cancel — exit AND clear.
        let mut fresh = Search::new();
        fresh.open();
        fresh.push('a');
        assert_eq!(fresh.esc(), Esc::Cancelled);
        assert!(!fresh.editing());
        assert_eq!(fresh.query(), "", "the typing goes whole");

        // The re-entered mode over a standing value: exit only.
        let mut standing = Search::new();
        standing.query = String::from("api");
        standing.committed = true;
        standing.open();
        assert_eq!(standing.esc(), Esc::Exit);
        assert!(!standing.editing());
        assert_eq!(standing.query(), "api", "the committed value stays");

        // Outside the mode over a standing search: the clear.
        assert_eq!(standing.esc(), Esc::Cleared);
        assert_eq!(standing.query(), "");

        // Outside the mode, empty: the old esc, handed back.
        assert_eq!(standing.esc(), Esc::Unhandled);
    }

    #[test]
    fn the_dialogs_two_step_ladder_holds_on_both_paths() {
        // The fresh search: cancel, then close — two escs.
        let mut fresh = Search::new();
        fresh.open();
        fresh.push('w');
        assert_eq!(fresh.esc(), Esc::Cancelled, "esc 1: the cancel");
        assert_eq!(fresh.esc(), Esc::Unhandled, "esc 2: the close's key back");

        // The standing search left alone: clear, then close.
        let mut standing = Search::new();
        standing.query = String::from("w");
        standing.committed = true;
        assert_eq!(standing.esc(), Esc::Cleared, "esc 1: the clear");
        assert_eq!(
            standing.esc(),
            Esc::Unhandled,
            "esc 2: the close's key back"
        );

        // The re-entered mode over a standing value: three —
        // exit-keep, clear, close.
        let mut reentered = Search::new();
        reentered.query = String::from("w");
        reentered.committed = true;
        reentered.open();
        assert_eq!(reentered.esc(), Esc::Exit, "esc 1: exit, the value kept");
        assert_eq!(reentered.esc(), Esc::Cleared, "esc 2: the clear");
        assert_eq!(reentered.esc(), Esc::Unhandled, "esc 3: the close");
    }

    #[test]
    fn submit_then_type_then_esc_cancels_the_fresh_typing() {
        let mut search = Search::new();
        search.open();
        search.push('a');
        search.submit();
        search.open();
        search.push('b');
        assert_eq!(search.query(), "ab");
        assert_eq!(
            search.esc(),
            Esc::Cancelled,
            "the new typing is uncommitted"
        );
        assert_eq!(search.query(), "", "the whole value clears");
    }
}
