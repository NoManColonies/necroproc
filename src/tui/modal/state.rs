//! The modal state's behavior — [`Kind`]'s answer surface beside the
//! constructors and the render (the house split): what Enter acts on,
//! the toggle tests, the cursor's walk (the wrap laws), the mouse's
//! hit-test and seats, and the diary's scroll page. No painting and
//! no construction — the pure state side of the glass.

use ratatui::layout::Rect;

use super::Kind;
use super::Payload;
use crate::wire::ProcessSummary;

impl Kind {
    /// What Enter would act on at the cursor. The dropdown's cursor IS
    /// the payload — the name itself, stable whatever the live list is
    /// doing; `None` past the end of an empty modal (which cannot
    /// open) AND over a filtered-EMPTY set (the search matched
    /// nothing — the name payload must not dispatch a hidden
    /// process; Enter stays inert until the query grows the set
    /// back).
    pub(in crate::tui) fn selected(&self, summaries: &[ProcessSummary]) -> Option<Payload> {
        match self {
            Self::Processes { cursor, search, .. } => {
                let any = summaries
                    .iter()
                    .any(|summary| search.matches(summary.name.as_str()));
                any.then(|| Payload::Process(cursor.clone()))
            }
            Self::Presets {
                payloads, cursor, ..
            }
            | Self::Menu {
                payloads, cursor, ..
            } => payloads.get(*cursor).cloned(),
            // The confirm dispatches through its ACTION, not a
            // payload — [`dispatch_modal`]'s own arm reads the
            // variant whole; `selected` plays no part. The category
            // dialog's dispatch is its OWN keys (`p`/`P`), the
            // category read off the cursor directly — Enter plays no
            // part there either. The theme selector's commit is
            // [`dispatch_modal`]'s own arm too (the caret's name —
            // not a payload).
            Self::Confirm { .. } | Self::Categories { .. } | Self::Themes { .. } => None,
            // The diary is not a chooser; neither is the progress
            // dialog, the operation summary, or the keybind catalog —
            // the catalog's rows are words, not verbs.
            Self::Logs(_) | Self::Progress(_) | Self::Operations(_) | Self::Hints { .. } => None,
        }
    }

    /// The category dialog's cursor — the selected category, `None`
    /// past the end (which cannot open). The `p`/`P` arms' own read.
    pub(in crate::tui) fn selected_category(&self) -> Option<&crate::entity::CategoryName> {
        match self {
            Self::Categories {
                payloads, cursor, ..
            } => payloads.get(*cursor),
            _ => None,
        }
    }

    /// Which modal this is — the toggle keys consult it: Tab toggles
    /// the dropdown, `space` the picker, `L` the log modal (each key's
    /// second press closes its own modal; the OTHER toggle keys are
    /// swallowed while one is up).
    pub(in crate::tui) fn is_processes(&self) -> bool {
        matches!(self, Self::Processes { .. })
    }

    /// The picker's own toggle test — `space` closes only the picker.
    pub(in crate::tui) fn is_presets(&self) -> bool {
        matches!(self, Self::Presets { .. })
    }

    /// The category dialog's own test — the `p`/`P` verbs answer only
    /// here, and Enter no-ops on it (the hint is the whole map: `p`
    /// pin, `P` unpin, `esc` close — no Enter row in it).
    pub(in crate::tui) fn is_categories(&self) -> bool {
        matches!(self, Self::Categories { .. })
    }

    /// The log modal's own toggle test — `L` closes only the log
    /// modal, and the chooser keys (arrows, Enter, `space`, `Tab`)
    /// no-op while it is up: the diary is not a chooser.
    pub(in crate::tui) fn is_logs(&self) -> bool {
        matches!(self, Self::Logs(_))
    }

    /// The footer's truth under THIS modal — the leg the footer
    /// speaks while the kind owns the keyboard: the toggleable kinds
    /// keep their own closing key (`tab procs`, `space presets`,
    /// `D debug`, `? hint`), the non-toggleable (the verb menu, the
    /// progress dialog, the confirm glass) speak none — the footer
    /// blanks while they are up, advertising only what still answers.
    pub(in crate::tui) fn toggle_leg(&self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Processes { .. } => Some(("tab", "procs")),
            Self::Presets { .. } => Some(("space", "presets")),
            Self::Logs(_) => Some(("D", "debug")),
            Self::Hints { .. } => Some(("?", "hint")),
            Self::Themes { .. } => Some(("t", "theme")),
            Self::Menu { .. }
            | Self::Categories { .. }
            | Self::Progress(_)
            | Self::Operations(_)
            | Self::Confirm { .. } => None,
        }
    }

    /// The progress dialog's own test: cursorless — Enter no-ops on it
    /// (it is not a chooser), no toggle key, arrows and wheel work its
    /// scroll seat when overflowing, Esc closes it.
    pub(in crate::tui) fn is_progress(&self) -> bool {
        matches!(self, Self::Progress(_))
    }

    /// The operation summary's own test: cursorless — Enter no-ops on
    /// it, no toggle key, arrows and wheel work its scroll seat when
    /// overflowing, Esc closes it.
    pub(in crate::tui) fn is_operations(&self) -> bool {
        matches!(self, Self::Operations(_))
    }

    /// The keybind catalog's own test: cursorless — Enter no-ops on it
    /// (the rows are documentation, not choices), `?` toggles it, and
    /// the arrows and wheel work its scroll seat, not a cursor.
    pub(in crate::tui) fn is_hints(&self) -> bool {
        matches!(self, Self::Hints { .. })
    }

    /// The theme selector's own toggle test — `t` closes only the
    /// theme glass. A chooser like the rest: the arrows walk it,
    /// Enter commits, the row clicks seat.
    pub(in crate::tui) fn is_themes(&self) -> bool {
        matches!(self, Self::Themes { .. })
    }

    /// The preview's palette: the CARET row's theme while the theme
    /// glass stands — the frame's breath swaps it in for the page's
    /// paint ([`super::super::view`]'s law), `None` for every other
    /// kind (no preview anywhere else). The caret's row always
    /// resolves: the roster is static, the palette's own law.
    pub(in crate::tui) fn preview_palette(&self) -> Option<crate::tui::theme::Palette> {
        match self {
            Self::Themes {
                mode,
                names,
                cursor,
                ..
            } => names
                .get(*cursor)
                .map(|spoken| crate::tui::theme::palette_of(*mode, spoken)),
            _ => None,
        }
    }

    /// Whether this modal is a top-anchored scrollable body (`Hints`,
    /// `Progress`, `Operations`) — arrows, mouse wheel, and silent
    /// `j`/`k` aliases step its scroll seat.
    pub(in crate::tui) fn is_scrollable_body(&self) -> bool {
        self.is_hints() || self.is_progress() || self.is_operations()
    }

    /// Whether this modal scrolls a body with arrows and mouse wheel
    /// (no chooser cursor): the debug log diary plus the top-anchored
    /// scrollable bodies (`Hints`, `Progress`, `Operations`).
    pub(in crate::tui) fn is_scrollable(&self) -> bool {
        self.is_logs() || self.is_scrollable_body()
    }

    /// The verb menu's own test: j/k and the number jumps answer only
    /// here — the digit keys are the GLOBAL tab digits elsewhere, so
    /// the menu alone owns them (a modal swallows them wherever it is
    /// not the menu).
    pub(in crate::tui) fn is_menu(&self) -> bool {
        matches!(self, Self::Menu { .. })
    }

    /// The cursor's position in the LIVE list — narrowed by the
    /// search's query when it filters (the PAINTED index: the rows
    /// the glass shows). The cursor name's place in the searched set,
    /// falling back to the first row if the name is somehow absent (a
    /// ghost never happens — the catalog is config-defined and
    /// stable; the render's reseat keeps the name inside the set).
    pub(super) fn processes_cursor_index(&self, summaries: &[ProcessSummary]) -> usize {
        let Self::Processes { cursor, search, .. } = self else {
            return 0;
        };
        searched(summaries, search)
            .iter()
            .position(|summary| &summary.name == cursor)
            .unwrap_or(0)
    }

    /// THE RENDER'S RESEAT: the capture reseats at every value
    /// change; the render is the one site that always runs, so it
    /// keeps the invariant against a live catalog shift too — a
    /// filtered cursor whose row the fresh truth hides re-seats onto
    /// the first visible row. Over the empty set nothing seats (the
    /// cursor keeps its name; `selected` answers None). The unfiltered
    /// mode never moves the cursor — the dropdown's own law.
    pub(in crate::tui) fn reseat_search(&mut self, summaries: &[ProcessSummary]) {
        let Self::Processes { cursor, search, .. } = self else {
            return;
        };
        if !search.filtering() {
            return;
        }
        let searched = searched(summaries, search);
        if searched.is_empty() || searched.iter().any(|summary| &summary.name == cursor) {
            return;
        }
        if let Some(summary) = searched.first() {
            *cursor = summary.name.clone();
        }
    }

    /// The dropdown's search-mode bit — the capture's gate ([`super::super::search`]):
    /// the glass owns the keys while the mode edits.
    pub(in crate::tui) fn search_editing(&self) -> bool {
        matches!(self, Self::Processes { search, .. } if search.editing())
    }

    /// The dropdown's standing-search bit — a submitted, non-empty
    /// query while the mode is off: the state whose esc is the clear
    /// (the dialog ladder's first step).
    pub(in crate::tui) fn search_standing(&self) -> bool {
        matches!(self, Self::Processes { search, .. } if search.standing())
    }

    /// The dropdown's query — the tests' read ([`Self::modal_glass_slot`]'s
    /// own shape: the tests' pre-render stand-in).
    #[cfg(test)]
    pub(in crate::tui) fn search_query(&self) -> &str {
        match self {
            Self::Processes { search, .. } => search.query(),
            _ => "",
        }
    }

    /// THE DRIFT HOP — "the row comes to you": a key arriving while
    /// the cursor sits OUTSIDE the stored view re-seats the cursor
    /// onto the in-view row nearest its side (the margin's air
    /// included) and answers `true` — the hop IS the key's work (the
    /// walk resumes from the visible row on the next key) and the
    /// VIEW NEVER MOVES (the wheel's free look holds; the old rescue
    /// rewound the whole scroll to where it began — the operator's
    /// catch). `false`: the cursor is in view, the glass is unpainted
    /// yet (the honest pre-frame park keeps the old path), or there
    /// is nothing to walk — the caller steps and settles as ever.
    /// The dropdown seats by NAME through the searched set (the
    /// painted rows' own index space).
    pub(in crate::tui) fn drift_hop(&mut self, summaries: &[ProcessSummary]) -> bool {
        let Some(budget) = self
            .modal_glass()
            .map(|glass| (glass.height as usize).saturating_sub(2))
        else {
            return false;
        };
        // The searched set resolves BEFORE the arm takes its mutable
        // borrow of the variant's fields (up/down's own discipline).
        let searched = match self {
            Self::Processes { search, .. } => searched(summaries, search),
            _ => Vec::new(),
        };
        let (index, len, window) = match self {
            Self::Processes { cursor, window, .. } => (
                searched
                    .iter()
                    .position(|summary| &summary.name == cursor)
                    .unwrap_or(0),
                searched.len(),
                *window,
            ),
            Self::Presets {
                payloads,
                cursor,
                window,
                ..
            }
            | Self::Menu {
                payloads,
                cursor,
                window,
                ..
            } => (*cursor, payloads.len(), *window),
            Self::Categories {
                payloads,
                cursor,
                window,
                ..
            } => (*cursor, payloads.len(), *window),
            // The theme selector's roster always fits — no view, no
            // hop.
            Self::Themes { .. } => return false,
            // The confirm's two rows always fit — no view, no hop.
            Self::Confirm { .. }
            | Self::Logs(_)
            | Self::Progress(_)
            | Self::Operations(_)
            | Self::Hints { .. } => return false,
        };
        let Some(seeded) = window else {
            return false;
        };
        let Some(target) = crate::tui::driver::hop_target(seeded, budget, len, index) else {
            return false;
        };
        match self {
            Self::Processes { cursor, .. } => {
                if let Some(summary) = searched.get(target) {
                    *cursor = summary.name.clone();
                }
            }
            Self::Presets { cursor, .. }
            | Self::Menu { cursor, .. }
            | Self::Categories { cursor, .. } => {
                *cursor = target;
            }
            _ => {}
        }
        true
    }

    /// One row toward the top, wrapping past the first to the last.
    /// The dropdown walks the searched set (the LIVE list narrowed by
    /// the query — the same truth the rows render from), the name
    /// cursor re-anchoring on whatever row the step lands on; the
    /// picker wraps over its own snapshot's length. Empty modals never
    /// open; a filtered-empty set walks nothing (the cursor is
    /// unseated, the arrows inert). THE DRIFT HOP first: a key
    /// arriving on a drifted-out cursor brings the ROW to the
    /// viewport instead of rewinding the scroll.
    pub(in crate::tui) fn up(&mut self, summaries: &[ProcessSummary]) {
        if self.drift_hop(summaries) {
            return;
        }
        // The searched set resolves BEFORE the arm takes its mutable
        // borrow of the variant's fields.
        let searched = match self {
            Self::Processes { search, .. } => searched(summaries, search),
            _ => Vec::new(),
        };
        let index = self.processes_cursor_index(summaries);
        match self {
            Self::Processes { cursor, .. } => {
                let len = searched.len();
                if len == 0 {
                    return;
                }
                if let Some(summary) = searched.get((index + len - 1) % len) {
                    *cursor = summary.name.clone();
                }
            }
            Self::Presets {
                payloads, cursor, ..
            }
            | Self::Menu {
                payloads, cursor, ..
            } => {
                let len = payloads.len();
                if len == 0 {
                    return;
                }
                *cursor = (*cursor + len - 1) % len;
            }
            Self::Categories {
                payloads, cursor, ..
            } => {
                let len = payloads.len();
                if len == 0 {
                    return;
                }
                *cursor = (*cursor + len - 1) % len;
            }
            // The theme selector walks its roster the same wrap.
            Self::Themes { names, cursor, .. } => {
                let len = names.len();
                if len == 0 {
                    return;
                }
                *cursor = (*cursor + len - 1) % len;
            }
            // The confirm walks its own two rows the same wrap.
            Self::Confirm { cursor, .. } => {
                *cursor = (*cursor + 1) % 2;
            }
            // The diary has no cursor and neither has the progress
            // dialog, the operation summary, or the keybind catalog —
            // the arrows are swallowed on all of them (the catalog's
            // arrows work its scroll seat, a separate route).
            Self::Logs(_) | Self::Progress(_) | Self::Operations(_) | Self::Hints { .. } => {}
        }
        // THE KEYS DRAG THE VIEW: the window parks on the walked
        // cursor (in view always — the hop answered any drift).
        self.settle_window(summaries);
    }

    /// One row toward the bottom, wrapping past the last to the
    /// first. The dropdown walks the searched set (the query's own
    /// length). THE DRIFT HOP first, as `up`.
    pub(in crate::tui) fn down(&mut self, summaries: &[ProcessSummary]) {
        if self.drift_hop(summaries) {
            return;
        }
        let searched = match self {
            Self::Processes { search, .. } => searched(summaries, search),
            _ => Vec::new(),
        };
        let index = self.processes_cursor_index(summaries);
        match self {
            Self::Processes { cursor, .. } => {
                let len = searched.len();
                if len == 0 {
                    return;
                }
                if let Some(summary) = searched.get((index + 1) % len) {
                    *cursor = summary.name.clone();
                }
            }
            Self::Presets {
                payloads, cursor, ..
            }
            | Self::Menu {
                payloads, cursor, ..
            } => {
                let len = payloads.len();
                if len == 0 {
                    return;
                }
                *cursor = (*cursor + 1) % len;
            }
            Self::Categories {
                payloads, cursor, ..
            } => {
                let len = payloads.len();
                if len == 0 {
                    return;
                }
                *cursor = (*cursor + 1) % len;
            }
            // The theme selector walks its roster the same wrap.
            Self::Themes { names, cursor, .. } => {
                let len = names.len();
                if len == 0 {
                    return;
                }
                *cursor = (*cursor + 1) % len;
            }
            // The confirm walks its own two rows the same wrap.
            Self::Confirm { cursor, .. } => {
                *cursor = (*cursor + 1) % 2;
            }
            Self::Logs(_) | Self::Progress(_) | Self::Operations(_) | Self::Hints { .. } => {}
        }
        // THE KEYS DRAG THE VIEW: the window parks on the walked
        // cursor (in view always — the hop answered any drift).
        self.settle_window(summaries);
    }

    /// THE WHEEL MOVES THE CONTENT: `lines` rows into the STORED
    /// window — never the cursor (the keys own it; the old wheel
    /// walk is retired). The step clamps at both ends — 0 and the
    /// ceiling `len − budget`, the budget read off the STORED glass
    /// (the paint's own arithmetic; no glass yet parks at 0) — so a
    /// notch past the end is never a lie about what the next paint
    /// shows, and over-scrolling never winds a dead wheel-up. The
    /// dropdown's window is an index window over its SEARCHED set —
    /// in edit mode too (the arrows' own route). The confirm glass
    /// HAS NO WINDOW: its notch swallowed and inert — 108's immunity
    /// stands, the cursor moving by keyboard and click alone. The
    /// hover FOLLOWS THE WHEEL: the rows moved under the pointer, so
    /// the wheel's arm re-hit-tests at the wheel's own cell right
    /// after this step (the cyan carets track the row now under the
    /// pointer — the mouse arm's law, not this method's). The
    /// scrollable bodies never arrive — the wheel arm answers them
    /// first.
    pub(in crate::tui) fn scroll_window(&mut self, lines: isize, summaries: &[ProcessSummary]) {
        let budget = self
            .modal_glass()
            .map(|glass| (glass.height as usize).saturating_sub(2))
            .unwrap_or(0);
        // The searched set resolves BEFORE the arm takes its mutable
        // borrow of the variant's fields (up/down's own discipline).
        let searched = match self {
            Self::Processes { search, .. } => searched(summaries, search),
            _ => Vec::new(),
        };
        match self {
            Self::Processes { window, .. } => {
                let len = searched.len();
                if len == 0 {
                    return;
                }
                let ceiling = len.saturating_sub(budget);
                let seeded = window.unwrap_or(0);
                *window = Some((seeded as isize + lines).clamp(0, ceiling as isize) as usize);
            }
            Self::Presets {
                payloads, window, ..
            }
            | Self::Menu {
                payloads, window, ..
            } => {
                let len = payloads.len();
                if len == 0 {
                    return;
                }
                let ceiling = len.saturating_sub(budget);
                let seeded = window.unwrap_or(0);
                *window = Some((seeded as isize + lines).clamp(0, ceiling as isize) as usize);
            }
            Self::Categories {
                payloads, window, ..
            } => {
                let len = payloads.len();
                if len == 0 {
                    return;
                }
                let ceiling = len.saturating_sub(budget);
                let seeded = window.unwrap_or(0);
                *window = Some((seeded as isize + lines).clamp(0, ceiling as isize) as usize);
            }
            // THE CONFIRM'S IMMUNITY: no window, the notch swallowed
            // whole — the cursor and its hover hold whatever the
            // notch did. The theme selector's roster always fits —
            // the same immunity.
            Self::Confirm { .. } | Self::Themes { .. } => {}
            // The scrollable bodies never arrive (the wheel arm
            // answers them first); the arm stays total regardless.
            Self::Logs(_) | Self::Progress(_) | Self::Operations(_) | Self::Hints { .. } => {}
        }
    }

    /// THE KEYS DRAG THE VIEW — the settle law at KEY time: the
    /// stored window parks on the moved cursor (clamp + fits-whole
    /// guard + margin drag) against the budget remembered in the
    /// stored glass. The MOVING keys answer a drifted-out cursor
    /// with the hop FIRST ([`Self::drift_hop`] — the row comes to
    /// the viewport, the view holds), so this drag's rescue falls to
    /// the ANSWERING keys — the anchor verbs settling before their
    /// dispatch, the search capture parking on a value change. An
    /// unparked window (no paint yet) derives from zero. No glass
    /// yet: nothing to settle against — the first paint parks
    /// instead. The render runs the CLAMP ONLY (never this drag: it
    /// would fight the wheel every frame); the keys are the drag's
    /// one seat.
    pub(in crate::tui) fn settle_window(&mut self, summaries: &[ProcessSummary]) {
        use crate::tui::driver::settle_view;
        let Some(budget) = self
            .modal_glass()
            .map(|glass| (glass.height as usize).saturating_sub(2))
        else {
            return;
        };
        // The searched set resolves BEFORE the arm takes its mutable
        // borrow of the variant's fields (up/down's own discipline).
        let searched = match self {
            Self::Processes { search, .. } => searched(summaries, search),
            _ => Vec::new(),
        };
        match self {
            Self::Processes { cursor, window, .. } => {
                let index = searched
                    .iter()
                    .position(|summary| &summary.name == cursor)
                    .unwrap_or(0);
                let mut window_slot = window.unwrap_or(0);
                settle_view(&mut window_slot, budget, searched.len(), Some(index));
                *window = Some(window_slot);
            }
            Self::Presets {
                payloads,
                cursor,
                window,
                ..
            }
            | Self::Menu {
                payloads,
                cursor,
                window,
                ..
            } => {
                let mut window_slot = window.unwrap_or(0);
                settle_view(&mut window_slot, budget, payloads.len(), Some(*cursor));
                *window = Some(window_slot);
            }
            Self::Categories {
                payloads,
                cursor,
                window,
                ..
            } => {
                let mut window_slot = window.unwrap_or(0);
                settle_view(&mut window_slot, budget, payloads.len(), Some(*cursor));
                *window = Some(window_slot);
            }
            // The confirm's two rows always fit — no window to drag.
            Self::Confirm { .. }
            | Self::Themes { .. }
            | Self::Logs(_)
            | Self::Progress(_)
            | Self::Operations(_)
            | Self::Hints { .. } => {}
        }
    }

    /// The menu's number shortcut: digit `n` (1-based) JUMPS the
    /// cursor to that row — Enter still dispatches (the number is a
    /// navigation shortcut, not a trigger). Past the last row: a
    /// no-op, never a clamp-to-end (a pressed 9 landing on row 4
    /// would be a lie about what Enter would fire).
    pub(in crate::tui) fn jump(&mut self, digit: usize) {
        let Self::Menu {
            payloads, cursor, ..
        } = self
        else {
            return;
        };
        let Some(index) = digit.checked_sub(1) else {
            return;
        };
        if index < payloads.len() {
            *cursor = index;
            // THE KEYS DRAG THE VIEW: the jump is a cursor move —
            // the window parks on the jumped-to row.
            self.settle_window(&[]);
        }
    }

    /// The painted glass of ANY modal — the outside-click dismiss's
    /// judge (the global law: a press off a modal's glass is Esc's
    /// mouse twin, the click consumed). The chooser row-click's
    /// hit-test reads it too.
    pub(in crate::tui) fn modal_glass(&self) -> Option<&Rect> {
        match self {
            Self::Processes { glass, .. }
            | Self::Presets { glass, .. }
            | Self::Menu { glass, .. }
            | Self::Categories { glass, .. }
            | Self::Themes { glass, .. }
            | Self::Confirm { glass, .. }
            | Self::Hints { glass, .. } => glass.as_ref(),
            Self::Logs(diary) => diary.glass.as_ref(),
            Self::Progress(dialog) => dialog.glass.as_ref(),
            Self::Operations(summary) => summary.glass.as_ref(),
        }
    }

    /// The painted glass SLOT, mutably — the tests' pre-paint
    /// stand-in for a rendered frame (the render is the production
    /// writer). The slot itself: a `None` field is writable here,
    /// which `as_mut` on the inner rect could never do.
    #[cfg(test)]
    pub(in crate::tui) fn modal_glass_slot(&mut self) -> Option<&mut Option<Rect>> {
        match self {
            Self::Processes { glass, .. }
            | Self::Presets { glass, .. }
            | Self::Menu { glass, .. }
            | Self::Categories { glass, .. }
            | Self::Themes { glass, .. }
            | Self::Confirm { glass, .. }
            | Self::Hints { glass, .. } => Some(glass),
            Self::Logs(diary) => Some(&mut diary.glass),
            Self::Progress(dialog) => Some(&mut dialog.glass),
            Self::Operations(summary) => Some(&mut summary.glass),
        }
    }

    /// The chooser's row hit-test: which row of the painted glass a
    /// press or motion landed on — the title border spends the
    /// glass's first line, the bottom border the last, the rows one
    /// line each. BOTH AXES gate: the row against the glass's y
    /// band, the column against the glass's x extent — the glass is
    /// content-fit centered, its y band spans the screen width, and
    /// a pointer beside the glass on an aligned row is NOT on the
    /// chooser. `None` off the glass (either axis), on the chrome,
    /// or past the last row (the below-the-rows glass is not a row —
    /// a click there is inert).
    /// The dropdown's row count is the LIVE catalog's (its rows
    /// render fresh every frame); the picker and the menu own theirs.
    /// THE SCROLLED GLASS: the rows map through the STORED WINDOW —
    /// the SAME truth [`paint_list`](super::render) seeded the paint
    /// with (the wheel's steps and the keys' settles live there;
    /// the clamp-only read mirrors the paint) — so a click maps to
    /// the PAINTED index, never the glass's raw geometry. The glass
    /// caps at the screen height on long catalogs; without the
    /// re-derivation a scrolled click would seat the wrong row.
    pub(in crate::tui) fn chooser_row(
        &self,
        column: u16,
        row: u16,
        summaries: &[ProcessSummary],
    ) -> Option<usize> {
        let glass = self.modal_glass()?;
        let first = glass.y.saturating_add(1);
        let floor = glass.y.saturating_add(glass.height.saturating_sub(1));
        if row < first || row >= floor {
            return None;
        }
        if column < glass.x || column >= glass.x.saturating_add(glass.width) {
            return None;
        }
        let (len, cursor, window) = match self {
            // The dropdown's cursor is name-anchored: the index
            // derives from the SEARCHED set (the painted rows' own
            // truth — a filtered glass maps a click to the painted
            // index), the walk's own space.
            Self::Processes {
                search,
                cursor,
                window,
                ..
            } => {
                let searched = searched(summaries, search);
                (
                    searched.len(),
                    searched
                        .iter()
                        .position(|summary| &summary.name == cursor)
                        .unwrap_or(0),
                    window,
                )
            }
            Self::Presets {
                payloads,
                cursor,
                window,
                ..
            }
            | Self::Menu {
                payloads,
                cursor,
                window,
                ..
            } => (payloads.len(), *cursor, window),
            Self::Categories {
                payloads,
                cursor,
                window,
                ..
            } => (payloads.len(), *cursor, window),
            // The theme selector's roster: the snapshot's own rows.
            Self::Themes { names, cursor, .. } => (names.len(), *cursor, &None),
            // The confirm's two rows: the choice's whole surface.
            Self::Confirm { cursor, .. } => (2, *cursor, &None),
            // The catalog's rows are words, not verbs: no row answers
            // a click — the glass is click-inert but its corner.
            Self::Logs(_) | Self::Progress(_) | Self::Operations(_) | Self::Hints { .. } => {
                return None;
            }
        };
        let offset = match window {
            Some(seeded) => {
                let mut clamped = *seeded;
                crate::tui::driver::settle_view(
                    &mut clamped,
                    (glass.height as usize).saturating_sub(2),
                    len,
                    None,
                );
                clamped
            }
            // No paint yet (the paint always runs first — the
            // defensive arm derives what the paint would have
            // parked, without storing it: `&self`).
            None => {
                let mut parked = 0usize;
                crate::tui::driver::settle_view(
                    &mut parked,
                    (glass.height as usize).saturating_sub(2),
                    len,
                    Some(cursor),
                );
                parked
            }
        };
        let index = offset + (row - first) as usize;
        if index >= len {
            return None;
        }
        Some(index)
    }

    /// The cursor's seat at a clicked row — the pre-dispatch half of
    /// the row-click gesture (the dispatch itself is Enter's path).
    /// The dropdown seats by NAME through the SEARCHED set (the
    /// painted rows' own index space; its cursor is name-anchored,
    /// the state-flip law); the picker and the menu seat by index.
    pub(in crate::tui) fn seat_row(&mut self, index: usize, summaries: &[ProcessSummary]) {
        match self {
            Self::Processes { cursor, search, .. } => {
                let searched = searched(summaries, search);
                if let Some(summary) = searched.get(index) {
                    *cursor = summary.name.clone();
                }
            }
            Self::Presets { cursor, .. }
            | Self::Menu { cursor, .. }
            | Self::Categories { cursor, .. } => {
                *cursor = index;
            }
            // The theme selector's roster seats by index like the
            // snapshots'.
            Self::Themes { cursor, .. } => {
                *cursor = index;
            }
            // The confirm's rows seat by index like the snapshots' —
            // the click IS the walk's landing.
            Self::Confirm { cursor, .. } => {
                *cursor = index;
            }
            Self::Logs(_) | Self::Progress(_) | Self::Operations(_) | Self::Hints { .. } => {}
        }
        // NO SETTLE HERE: the click's seat is the mouse's — the mouse
        // never drags the view to the cursor (the wheel moves the
        // content, the keys own it — a click lands on a PAINTED row,
        // in view by construction; only the keys' settle parks).
    }

    /// The hover's seat — the mouse's `Moved` pick ([`Self::chooser_row`]'s
    /// own hit-test, so the row clicks' index law rides along). The
    /// choosers only: the diary and the progress dialog have no rows
    /// to hover, their seat a no-op. Pure sight — the caller never
    /// lets it seat the cursor or dispatch a verb.
    pub(in crate::tui) fn set_hover(&mut self, hover: Option<usize>) {
        match self {
            Self::Processes { hover: seat, .. }
            | Self::Presets { hover: seat, .. }
            | Self::Menu { hover: seat, .. }
            | Self::Categories { hover: seat, .. }
            | Self::Themes { hover: seat, .. }
            | Self::Confirm { hover: seat, .. } => *seat = hover,
            Self::Logs(_) | Self::Progress(_) | Self::Operations(_) | Self::Hints { .. } => {}
        }
    }

    /// Scroll the viewport UP by `rows` lines: the bottom-anchored
    /// diary climbs into older lines (`offset += rows`); the
    /// top-anchored bodies (keybind catalog, progress dialog,
    /// operation summary) step back toward their first row
    /// (`scroll -= rows`, floored at 0).
    pub(in crate::tui) fn scroll_up(&mut self, rows: usize) {
        match self {
            Self::Logs(diary) => diary.offset += rows,
            Self::Hints { scroll, .. } => *scroll = scroll.saturating_sub(rows),
            Self::Progress(dialog) => dialog.scroll = dialog.scroll.saturating_sub(rows),
            Self::Operations(summary) => summary.scroll = summary.scroll.saturating_sub(rows),
            _ => {}
        }
    }

    /// Scroll the viewport DOWN by `rows` lines: the bottom-anchored
    /// diary returns toward the live tail (`offset -= rows`, floored
    /// at 0); the top-anchored bodies (keybind catalog, progress
    /// dialog, operation summary) step toward later rows
    /// (`scroll += rows`, clamped at render to the deepest window).
    pub(in crate::tui) fn scroll_down(&mut self, rows: usize) {
        match self {
            Self::Logs(diary) => diary.offset = diary.offset.saturating_sub(rows),
            Self::Hints { scroll, .. } => *scroll = scroll.saturating_add(rows),
            Self::Progress(dialog) => dialog.scroll = dialog.scroll.saturating_add(rows),
            Self::Operations(summary) => summary.scroll = summary.scroll.saturating_add(rows),
            _ => {}
        }
    }

    /// One page toward the older lines: a glassful of rows — the last
    /// settled view height. The open frame settles before any key can
    /// arrive (the opening `d` draws at the loop's foot), so the
    /// remembered view is always the glass the operator is looking
    /// at; the `max` only keeps a degenerate zero-row glass from
    /// paging in no-ops.
    pub(in crate::tui) fn page_up(&mut self) {
        let page = match self {
            Self::Logs(diary) => diary.view.max(1),
            _ => return,
        };
        self.scroll_up(page);
    }

    /// One page toward the newer lines — toward the live edge.
    pub(in crate::tui) fn page_down(&mut self) {
        let page = match self {
            Self::Logs(diary) => diary.view.max(1),
            _ => return,
        };
        self.scroll_down(page);
    }

    /// `G`/End: release the seat. The offset returns to 0 and the
    /// tail follows again — the detach's undo, whatever the distance.
    pub(in crate::tui) fn diary_live(&mut self) {
        if let Self::Logs(diary) = self {
            diary.offset = 0;
        }
    }
}

/// The searched set: the live summaries the query keeps, in catalog
/// order — the dropdown's one index space under the filter (the rows,
/// the walk, the hit-test, Enter's dispatch all read it). Module-local
/// — the impl's methods share it.
fn searched<'a>(
    summaries: &'a [ProcessSummary],
    search: &crate::tui::search::Search,
) -> Vec<&'a ProcessSummary> {
    summaries
        .iter()
        .filter(|summary| search.matches(summary.name.as_str()))
        .collect()
}
