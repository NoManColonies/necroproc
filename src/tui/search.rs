//! The searchable catalog's shared state — the hand-rolled input (no
//! text-input widget ships with ratatui; a `tui-input` dep would be a
//! deliberate bump for twenty lines), the mode's ladder transitions,
//! and the fuzzy matcher: the case-insensitive subsequence. Pure — no
//! render, no wire. The two surfaces (the dashboard's table half and
//! the process dropdown's glass) each own one of these and speak the
//! same grammar through it:
//!
//! `/` opens the mode; every printable char types (the mode owns the
//! keyboard — `q` types, never quits); only the arrows walk the
//! filtered rows. `enter` submits — the COMMIT BOUNDARY: the mode
//! ends, the filter stands. `esc` in the mode follows that boundary:
//! over a value not yet submitted (the fresh typing) the cancel exits
//! AND clears; over a submitted standing search (the mode
//! re-entered) the esc exits ONLY, the committed value staying.
//! Outside the mode, esc over a standing search clears it; with the
//! search empty, esc is whatever the surface's old esc was (the
//! caller's business — [`Esc::Unhandled`] hands the key back).
//!
//! The reset rides the VALUE, not the gesture: the caller resets its
//! view whenever the query actually changed — an append, a Backspace
//! that popped, and every clear ([`Esc::Cancelled`] /
//! [`Esc::Cleared`]); the value-intact gestures (the no-op open, the
//! submit, the exit-only esc) never reset. [`Search`] reports exactly
//! that: the transitions that change the value are the ones whose
//! callers owe the reset.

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

    /// The tests' query seat — the pure unit tests' way to stand a
    /// query without walking the whole ladder
    /// ([`crate::tui::modal::Kind::modal_glass_slot`]'s own shape).
    #[cfg(test)]
    pub(in crate::tui) fn set_query(&mut self, query: &str) {
        self.query = query.to_owned();
    }

    /// `/`: the mode opens. Over a standing value this is the
    /// RE-ENTRY — the committed bit inherited, so the mode's first
    /// esc will exit without clearing. No value change (the no-op
    /// open never resets the view).
    pub(in crate::tui) fn open(&mut self) {
        self.committed = !self.query.is_empty();
        self.editing = true;
    }

    /// A printable char into the query. Always a value change — the
    /// caller resets its view.
    pub(in crate::tui) fn push(&mut self, c: char) {
        if !self.editing {
            return;
        }
        self.query.push(c);
        self.committed = false;
    }

    /// Backspace: pops the tail. `true` when a char actually came
    /// off — a value change, the caller resets its view; `false` on
    /// an already-empty query (nothing changed, no reset).
    pub(in crate::tui) fn backspace(&mut self) -> bool {
        if !self.editing {
            return false;
        }
        let popped = self.query.pop().is_some();
        if popped {
            self.committed = false;
        }
        popped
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
            self.committed = false;
            return Esc::Cancelled;
        }
        if !self.query.is_empty() {
            // The standing search's undo — the submitted value's
            // clear. A value change: the rows grow back.
            self.query.clear();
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

#[cfg(test)]
mod tests {
    use super::Esc;
    use super::Search;

    #[test]
    fn the_empty_query_matches_everything() {
        let search = Search::new();
        assert!(search.matches(""));
        assert!(search.matches("api"));
        assert!(search.matches("Web-Tier"));
        assert!(!search.filtering(), "empty never filters");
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
