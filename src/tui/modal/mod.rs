//! The modals: the process dropdown (Tab —
//! the `o` alias retired) and the preset picker (`space`, the
//! remap) as centered list overlays, each TOGGLING — the opening
//! key's second press closes its own modal; Esc closes either. The
//! dropdown is the horde table as a modal —
//! the state icon from the glyph theme (no emoji anywhere in the
//! crate), colored by the strip's own state palette, the pin glyph
//! (blue, the status tree's pin role) when pinned, the active preset —
//! and Enter switches the monitored process,
//! which is instant by the fan-out law (every parser is already warm,
//! so the pane re-renders with no connection and no snapshot wait). The
//! picker lists the monitored process's presets from the `/processes`
//! snapshot; choosing one issues `POST /pin` — the pin API IS the
//! preset-selection API, so the choice pins as a root (or swaps,
//! the swap path) by plain pin semantics. The logging dialog joins them
//! (`L` — the toggle key the footer advertises): the ring's tail
//! as a NEAR-FULL centered overlay, LIVE — the old fixed pane
//! retired and this modal is the ring's only render site now.
//!
//! The arrows are a carousel: Up past the first row wraps to the last,
//! Down past the last to the first — a direction, not a wall. The log
//! modal has no cursor — Enter no-ops while it is up — but its arrows
//! scroll: the diary's seat walks the ring's wrapped grid a row
//! at a time, end-anchored, so the window's content stands still while
//! the tail moves beneath it; `G`/End release the seat and PgUp/PgDn
//! ride a glassful per press. The wheel is the diary's while its glass
//! is up, the pane's otherwise.
//!
//! A modal keeps only its VIEW STATE — and what its rows are of. The
//! dropdown (Tab) is LIVE: it owns nothing but its name-anchored
//! cursor, and its rows rebuild from the SYNCED summaries every frame
//! (the resync that feeds the top summary and the strip feeds the
//! chooser identically — one fact, three surfaces, zero drift), so a
//! crash, a pin, or a preset swap landing while the chooser is up
//! repaints the truth with no close and no reopen. The picker
//! (`space`) stays a SNAPSHOT taken at open — its rows are a preset
//! catalog, not the horde, and the catalog cannot shift under the
//! cursor; the log modal is the other LIVE modal — it holds the ring
//! itself and repaints from it every frame (no cursor to protect, and
//! a frozen diary would not be a tail) — though a DETACHED seat holds
//! its content still: the pin, not a snapshot.
//!
//! The key mechanics live in the window loop ([`super`]): a modal owns
//! every keypress but ctrl-c — arrows move, Enter acts, Esc closes —
//! and while one is up the world keeps spinning underneath (the
//! deferred-render law paints it around the overlay).

mod diary;
mod glass;
mod rows;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::Block;
use ratatui::widgets::Borders;
use ratatui::widgets::Clear;
use ratatui::widgets::List;
use ratatui::widgets::ListState;
use ratatui::widgets::Paragraph;

use super::progress::Dialog;
use super::text::diary_rows;
use super::text::tail_rows;
use super::theme;
use crate::cli::glyphs::Glyphs;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::util::logging::RingTee;
use crate::wire::ProcessSummary;

use diary::Diary;
use rows::menu_items;
use rows::menu_rows;
use rows::preset_rows;
use rows::process_rows;

#[cfg(test)]
mod tests;

/// What Enter acts on, index-aligned with the modal's rows: switch the
/// monitored process, pin the monitored process with this preset, or
/// fire one of the verb menu's rows on its process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Payload {
    Process(ProcessName),
    Preset(PresetName),
    Menu(MenuVerb),
}

/// The verb menu's rows — one verb each, exactly what [`Kind::Menu`]
/// dispatches on Enter. `RestartCrashed` is the GLOBAL batch rite: it
/// carries no name, the sweep claims every crashed corpse in one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuVerb {
    View,
    Pin,
    Unpin,
    Restart,
    RestartCrashed,
}

/// The confirm glass's payload — the deliberate act a bare keybind
/// must name before the wire sees it. The process verbs carry the
/// chosen name (the dispatch needs the target; the title carried the
/// question at open). The dispatch is the only per-action code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ConfirmAction {
    /// `s` — the daemon's goodbye: `POST /shutdown`, the pins
    /// released, the cascade settled — and the window's own finish
    /// line ([`super::window`]'s goodbye).
    Shutdown,
    /// `p` on a chosen, unpinned process — pin the default-pin
    /// preset.
    Pin(ProcessName),
    /// `p` on a chosen, pinned process — unpin.
    Unpin(ProcessName),
    /// `r` — the chosen process's corrective rite: a bounce when
    /// alive, a revive when crashed.
    Restart(ProcessName),
    /// `R` — the GLOBAL batch rite: every crashed corpse in one
    /// daemon pass, the walk screen-scoped at dispatch (quiet on the
    /// dashboard, loud on the monitor — the old bare key's law).
    RestartCrashed,
    /// `a` — accept the pending config change (the gate's own glass
    /// or the bare global's; the dispatch builds the gate's
    /// future shape when the gate still stands).
    Apply,
    /// `d` — throw the pending config change away; the file on disk
    /// stays as written.
    Discard,
}

/// A modal on the glass — one variant per kind, each carrying only
/// what its law needs. The dropdown is LIVE and owns nothing but its
/// view state: the title (built at open, naming the monitored
/// process) and the cursor — anchored by NAME, not index, so a state
/// flip under the cursor moves the icon, never the selection (rows
/// are keyed by process; membership is stable (the catalog is
/// config-defined), but the name is
/// the honest identity regardless). Its rows render from the synced
/// summaries every frame. The picker is the snapshot: the preset
/// catalog's rows, payloads, and index cursor owned from open (the
/// catalog cannot shift under the cursor). The log modal holds the
/// ring itself — the other LIVE render — plus the scroll SEAT
/// ([`Diary`]): detached, the window's content is pinned while the
/// tail moves beneath it — the pin, not a snapshot.
pub(super) enum Kind {
    /// The confirm glass: one deliberate act (`action`) asking its
    /// question, two rows — `confirm` / `cancel` — the cursor BORN ON
    /// CANCEL (the safe default: one Enter closes, firing takes the
    /// walk plus the Enter). The chooser's own face and mouse ride
    /// along (the walk, the row click, the hover); the dispatch maps
    /// the action to its wire work ([`ConfirmAction`]). The component
    /// is the reusable shape — future bare-keybind confirms join as
    /// new actions.
    Confirm {
        title: String,
        action: ConfirmAction,
        cursor: usize,
        hover: Option<usize>,
        glass: Option<Rect>,
    },
    /// The dropdown: LIVE, name-anchored, rows rendered fresh — the
    /// in-flight rows throbbing on `tick` (the modal's own beat
    /// counter, advanced by the window's throb pulse while the
    /// chooser is up and the horde holds the stage).
    Processes {
        title: String,
        cursor: ProcessName,
        tick: usize,
        /// The mouse's hover seat — the `Moved` pick's row ([`Self::set_hover`]),
        /// sight only: it never seats the cursor, never dispatches.
        hover: Option<usize>,
        glass: Option<Rect>,
    },
    /// The picker: the snapshot law — catalog rows + index cursor.
    Presets {
        title: String,
        payloads: Vec<Payload>,
        rows: Vec<Line<'static>>,
        cursor: usize,
        /// The mouse's hover seat — sight only, the cursor's own law
        /// untouched ([`Self::set_hover`]).
        hover: Option<usize>,
        glass: Option<Rect>,
    },
    /// The verb menu: the dashboard's selected row, under its own
    /// glass. The snapshot law too — `menu_items` reads the row's
    /// state and pin ONCE at open (the rows are the state's verdict,
    /// and the state cannot flip while the menu owns the keys);
    /// j/k + the arrows walk, a number jumps, Enter dispatches, Esc
    /// closes. The glass is SEATED: `anchor` is the screen row that
    /// opened it (the click's strip, or the selection's own strip) —
    /// the glass's top lands there, sliding up just enough to fit;
    /// `glass` is the rendered rect, written back at the render (the
    /// one site that always runs) — the outside-click dismiss's
    /// "outside".
    Menu {
        title: String,
        name: ProcessName,
        payloads: Vec<Payload>,
        rows: Vec<Line<'static>>,
        cursor: usize,
        /// The mouse's hover seat — sight only, the cursor's own law
        /// untouched ([`Self::set_hover`]).
        hover: Option<usize>,
        anchor: u16,
        glass: Option<Rect>,
    },
    /// The diary: the ring's live source and its scroll seat.
    Logs(Diary),
    /// The verb progress dialog: the streamed control verbs' story —
    /// LIVE throughout (rows rebuilt from the synced summaries every
    /// frame, the conclusion included), no cursor, no seat. Esc closes
    /// it and aborts nothing.
    Progress(Dialog),
}

impl Kind {
    /// The dropdown: every configured process in the server's own
    /// order (sorted by name), cursor opening on the monitored
    /// process — anchored by NAME. Nothing else is owned: the rows
    /// render from the synced summaries every frame. `None` with an
    /// empty catalog — the key is unmapped when there is nothing to
    /// choose, like `z` with nothing to freeze. The empty-catalog rule
    /// runs at OPEN time.
    pub(super) fn processes(
        summaries: &[ProcessSummary],
        chosen: Option<&ProcessName>,
    ) -> Option<Self> {
        let first = summaries.first()?.name.clone();
        // The cursor rests on the monitored process — unless the
        // catalog does not carry it (a ghost never happens — the
        // catalog is config-defined — but
        // the fallback is the first row, the old index-0 law).
        let cursor = chosen
            .cloned()
            .filter(|chosen| summaries.iter().any(|summary| &summary.name == chosen))
            .unwrap_or(first);
        Some(Self::Processes {
            title: format!(
                " processes · {} ",
                chosen
                    .map(|name| name.to_string())
                    .unwrap_or_else(|| "none".into()),
            ),
            cursor,
            tick: 0,
            hover: None,
            glass: None,
        })
    }

    /// The picker: the monitored process's presets (from the
    /// `/processes` snapshot), cursor opening on the currently active
    /// preset — Enter on a fresh open is an idempotent re-pin, never an
    /// accidental swap. `None` with no chosen process or an empty
    /// catalog (normalize guarantees at least one preset, so the empty
    /// catalog is belt-and-suspenders).
    pub(super) fn presets(
        presets: &[PresetName],
        active: Option<&PresetName>,
        chosen: Option<&ProcessName>,
    ) -> Option<Self> {
        if presets.is_empty() {
            return None;
        }
        let cursor = active
            .and_then(|active| presets.iter().position(|preset| preset == active))
            .unwrap_or(0);
        Some(Self::Presets {
            title: format!(
                " presets · {} ",
                chosen
                    .map(|name| name.to_string())
                    .unwrap_or_else(|| "none".into()),
            ),
            payloads: presets
                .iter()
                .map(|preset| Payload::Preset(preset.clone()))
                .collect(),
            rows: preset_rows(presets, active),
            cursor,
            hover: None,
            glass: None,
        })
    }

    /// The verb menu on one summary (the dashboard's selected row):
    /// the process name as title, the state-appropriate rows from
    /// [`menu_items`] — view output always; pin/unpin by the pin bit;
    /// restart where the daemon's gate would take it; restart crashed
    /// (the global batch rite) only on the corpses. No `None` case:
    /// view output exists in every state, so the menu always has a
    /// row to open on.
    pub(super) fn menu(summary: &ProcessSummary, anchor: u16) -> Self {
        let items = menu_items(&summary.state, summary.pinned);
        Self::Menu {
            title: format!(" {} ", summary.name),
            name: summary.name.clone(),
            payloads: items.iter().map(|(verb, _)| Payload::Menu(*verb)).collect(),
            rows: menu_rows(&items),
            cursor: 0,
            hover: None,
            anchor,
            glass: None,
        }
    }

    /// The confirm glass on one deliberate act: the question as
    /// title (padded into the border like every chooser's), the rows
    /// `confirm` / `cancel`, the cursor born on CANCEL — the safe
    /// default one Enter closes, the firing a walk plus an Enter.
    pub(super) fn confirm(title: &str, action: ConfirmAction) -> Self {
        Self::Confirm {
            title: format!(" {title} "),
            action,
            cursor: 1,
            hover: None,
            glass: None,
        }
    }

    /// The logging dialog (under the operator's key `L`): the ring's
    /// tail as a NEAR-FULL centered
    /// overlay, LIVE — the ring has recorded from TUI start and the
    /// modal repaints from it every frame (the redraw trigger rides
    /// unchanged), so lines that land while it is up appear without
    /// a reopen; the old pane's render site moved here.
    /// No payloads, no cursor: Enter no-ops while it is up; the
    /// arrows and the wheel are its scroll seat, opening at
    /// the live tail.
    pub(super) fn logs(ring: RingTee) -> Self {
        let capacity = ring.capacity();
        Self::Logs(Diary {
            title: format!(" logging (capacity {capacity}) "),
            tee: ring,
            offset: 0,
            seen: 0,
            view: 0,
            glass: None,
        })
    }

    /// What Enter would act on at the cursor. The dropdown's cursor IS
    /// the payload — the name itself, stable whatever the live list is
    /// doing; `None` only past the end of an empty modal, which cannot
    /// open.
    pub(super) fn selected(&self) -> Option<Payload> {
        match self {
            Self::Processes { cursor, .. } => Some(Payload::Process(cursor.clone())),
            Self::Presets {
                payloads, cursor, ..
            }
            | Self::Menu {
                payloads, cursor, ..
            } => payloads.get(*cursor).cloned(),
            // The confirm dispatches through its ACTION, not a
            // payload — [`dispatch_modal`]'s own arm reads the
            // variant whole; `selected` plays no part.
            Self::Confirm { .. } => None,
            // The diary is not a chooser; neither is the progress
            // dialog.
            Self::Logs(_) | Self::Progress(_) => None,
        }
    }

    /// Which modal this is — the toggle keys consult it: Tab toggles
    /// the dropdown, `space` the picker, `L` the log modal (each key's
    /// second press closes its own modal; the OTHER toggle keys are
    /// swallowed while one is up).
    pub(super) fn is_processes(&self) -> bool {
        matches!(self, Self::Processes { .. })
    }

    /// The picker's own toggle test — `space` closes only the picker.
    pub(super) fn is_presets(&self) -> bool {
        matches!(self, Self::Presets { .. })
    }

    /// The log modal's own toggle test — `L` closes only the log
    /// modal, and the chooser keys (arrows, Enter, `space`, `Tab`)
    /// no-op while it is up: the diary is not a chooser.
    pub(super) fn is_logs(&self) -> bool {
        matches!(self, Self::Logs(_))
    }

    /// The footer's truth under THIS modal — the leg the footer
    /// speaks while the kind owns the keyboard: the toggleable kinds
    /// keep their own closing key (`tab procs`, `space presets`,
    /// `L logs`), the non-toggleable (the verb menu, the progress
    /// dialog, the confirm glass) speak none — the footer blanks
    /// while they are up, advertising only what still answers.
    pub(super) fn toggle_leg(&self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Processes { .. } => Some(("tab", "procs")),
            Self::Presets { .. } => Some(("space", "presets")),
            Self::Logs(_) => Some(("L", "logs")),
            Self::Menu { .. } | Self::Progress(_) | Self::Confirm { .. } => None,
        }
    }

    /// The progress dialog's own test: cursorless and seatless like
    /// the diary — Enter no-ops on it (it is not a chooser) — but it
    /// has no toggle key and no scroll seat either; only Esc closes
    /// it.
    pub(super) fn is_progress(&self) -> bool {
        matches!(self, Self::Progress(_))
    }

    /// The verb menu's own test: j/k and the number jumps answer only
    /// here — the digit keys are the GLOBAL tab digits elsewhere, so
    /// the menu alone owns them (a modal swallows them wherever it is
    /// not the menu).
    pub(super) fn is_menu(&self) -> bool {
        matches!(self, Self::Menu { .. })
    }

    /// The cursor's position in the LIVE list: the cursor name's
    /// place in the synced summaries, falling back to the first row
    /// if the name is somehow absent (a ghost never happens —
    /// the catalog is config-defined and stable).
    fn processes_cursor_index(&self, summaries: &[ProcessSummary]) -> usize {
        let Self::Processes { cursor, .. } = self else {
            return 0;
        };
        summaries
            .iter()
            .position(|summary| &summary.name == cursor)
            .unwrap_or(0)
    }

    /// One row toward the top, wrapping past the first to the last.
    /// The dropdown walks the LIVE list (the summaries the loop keeps
    /// synced — the same truth the rows render from), the name cursor
    /// re-anchoring on whatever row the step lands on; the picker
    /// wraps over its own snapshot's length. Empty modals never open,
    /// so the modulo is safe; the guard keeps it honest anyway.
    pub(super) fn up(&mut self, summaries: &[ProcessSummary]) {
        // The index resolves BEFORE the arm takes its mutable borrow
        // of the cursor field.
        let index = self.processes_cursor_index(summaries);
        match self {
            Self::Processes { cursor, .. } => {
                let len = summaries.len();
                if len == 0 {
                    return;
                }
                if let Some(summary) = summaries.get((index + len - 1) % len) {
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
            // The confirm walks its own two rows the same wrap.
            Self::Confirm { cursor, .. } => {
                *cursor = (*cursor + 1) % 2;
            }
            // The diary has no cursor and neither has the progress
            // dialog — the arrows are swallowed on both.
            Self::Logs(_) | Self::Progress(_) => {}
        }
    }

    /// One row toward the bottom, wrapping past the last to the first.
    pub(super) fn down(&mut self, summaries: &[ProcessSummary]) {
        let index = self.processes_cursor_index(summaries);
        match self {
            Self::Processes { cursor, .. } => {
                let len = summaries.len();
                if len == 0 {
                    return;
                }
                if let Some(summary) = summaries.get((index + 1) % len) {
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
            // The confirm walks its own two rows the same wrap.
            Self::Confirm { cursor, .. } => {
                *cursor = (*cursor + 1) % 2;
            }
            Self::Logs(_) | Self::Progress(_) => {}
        }
    }

    /// The menu's number shortcut: digit `n` (1-based) JUMPS the
    /// cursor to that row — Enter still dispatches (the number is a
    /// navigation shortcut, not a trigger). Past the last row: a
    /// no-op, never a clamp-to-end (a pressed 9 landing on row 4
    /// would be a lie about what Enter would fire).
    pub(super) fn jump(&mut self, digit: usize) {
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
        }
    }

    /// The painted glass of ANY modal — the outside-click dismiss's
    /// judge (the global law: a press off a modal's glass is Esc's
    /// mouse twin, the click consumed). The chooser row-click's
    /// hit-test reads it too.
    pub(super) fn modal_glass(&self) -> Option<&Rect> {
        match self {
            Self::Processes { glass, .. }
            | Self::Presets { glass, .. }
            | Self::Menu { glass, .. }
            | Self::Confirm { glass, .. } => glass.as_ref(),
            Self::Logs(diary) => diary.glass.as_ref(),
            Self::Progress(dialog) => dialog.glass.as_ref(),
        }
    }

    /// The painted glass SLOT, mutably — the tests' pre-paint
    /// stand-in for a rendered frame (the render is the production
    /// writer). The slot itself: a `None` field is writable here,
    /// which `as_mut` on the inner rect could never do.
    #[cfg(test)]
    pub(super) fn modal_glass_slot(&mut self) -> Option<&mut Option<Rect>> {
        match self {
            Self::Processes { glass, .. }
            | Self::Presets { glass, .. }
            | Self::Menu { glass, .. }
            | Self::Confirm { glass, .. } => Some(glass),
            Self::Logs(diary) => Some(&mut diary.glass),
            Self::Progress(dialog) => Some(&mut dialog.glass),
        }
    }

    /// The chooser's row hit-test: which row of the painted glass a
    /// press landed on — the title border spends the glass's first
    /// line, the bottom border the last, the rows one line each.
    /// `None` off the glass, on the chrome, or past the last row (the
    /// below-the-rows glass is not a row — a click there is inert).
    /// The dropdown's row count is the LIVE catalog's (its rows
    /// render fresh every frame); the picker and the menu own theirs.
    pub(super) fn chooser_row(&self, row: u16, summaries: &[ProcessSummary]) -> Option<usize> {
        let glass = self.modal_glass()?;
        let first = glass.y.saturating_add(1);
        let floor = glass.y.saturating_add(glass.height.saturating_sub(1));
        if row < first || row >= floor {
            return None;
        }
        let index = (row - first) as usize;
        let len = match self {
            Self::Processes { .. } => summaries.len(),
            Self::Presets { payloads, .. } | Self::Menu { payloads, .. } => payloads.len(),
            // The confirm's two rows: the choice's whole surface.
            Self::Confirm { .. } => 2,
            Self::Logs(_) | Self::Progress(_) => return None,
        };
        if index >= len {
            return None;
        }
        Some(index)
    }

    /// The cursor's seat at a clicked row — the pre-dispatch half of
    /// the row-click gesture (the dispatch itself is Enter's path).
    /// The dropdown seats by NAME (its cursor is name-anchored, the
    /// state-flip law); the picker and the menu seat by index.
    pub(super) fn seat_row(&mut self, index: usize, summaries: &[ProcessSummary]) {
        match self {
            Self::Processes { cursor, .. } => {
                if let Some(summary) = summaries.get(index) {
                    *cursor = summary.name.clone();
                }
            }
            Self::Presets { cursor, .. } | Self::Menu { cursor, .. } => {
                *cursor = index;
            }
            // The confirm's rows seat by index like the snapshots' —
            // the click IS the walk's landing.
            Self::Confirm { cursor, .. } => {
                *cursor = index;
            }
            Self::Logs(_) | Self::Progress(_) => {}
        }
    }

    /// The hover's seat — the mouse's `Moved` pick ([`Self::chooser_row`]'s
    /// own hit-test, so the row clicks' index law rides along). The
    /// choosers only: the diary and the progress dialog have no rows
    /// to hover, their seat a no-op. Pure sight — the caller never
    /// lets it seat the cursor or dispatch a verb.
    pub(super) fn set_hover(&mut self, hover: Option<usize>) {
        match self {
            Self::Processes { hover: seat, .. }
            | Self::Presets { hover: seat, .. }
            | Self::Menu { hover: seat, .. }
            | Self::Confirm { hover: seat, .. } => *seat = hover,
            Self::Logs(_) | Self::Progress(_) => {}
        }
    }

    /// The diary's scroll seat: `rows` wrapped rows toward
    /// OLDER lines. The seat is END-ANCHORED — [`Diary::settle`] pins
    /// the window against the moving tail at every render — and the
    /// oldest-row clamp lands at that same settle, so over-scrolling
    /// past the retained depth costs nothing: the frame this key
    /// triggers seats the window on the first rows.
    pub(super) fn scroll_up(&mut self, rows: usize) {
        if let Self::Logs(diary) = self {
            diary.offset += rows;
        }
    }

    /// Toward NEWER lines. The live edge clamps at 0 — the seat
    /// releases and the tail follows again.
    pub(super) fn scroll_down(&mut self, rows: usize) {
        if let Self::Logs(diary) = self {
            diary.offset = diary.offset.saturating_sub(rows);
        }
    }

    /// One page toward the older lines: a glassful of rows — the last
    /// settled view height. The open frame settles before any key can
    /// arrive (the opening `d` draws at the loop's foot), so the
    /// remembered view is always the glass the operator is looking
    /// at; the `max` only keeps a degenerate zero-row glass from
    /// paging in no-ops.
    pub(super) fn page_up(&mut self) {
        let page = match self {
            Self::Logs(diary) => diary.view.max(1),
            _ => return,
        };
        self.scroll_up(page);
    }

    /// One page toward the newer lines — toward the live edge.
    pub(super) fn page_down(&mut self) {
        let page = match self {
            Self::Logs(diary) => diary.view.max(1),
            _ => return,
        };
        self.scroll_down(page);
    }

    /// `G`/End: release the seat. The offset returns to 0 and the
    /// tail follows again — the detach's undo, whatever the distance.
    pub(super) fn diary_live(&mut self) {
        if let Self::Logs(diary) = self {
            diary.offset = 0;
        }
    }

    /// Paint the modal onto the frame. The dropdown renders its rows
    /// from the SYNCED summaries fresh every frame (the resync that
    /// feeds the top summary and the strip feeds the chooser
    /// identically) and resolves its name cursor against them; the
    /// picker paints its owned snapshot; the diary repaints from the
    /// ring. The choosers: a Clear wipes
    /// the centered rectangle (the overlay owns its glass, not a
    /// composite), then the bordered list with the cursor marked by a
    /// yellow `>` in the gutter (the rows' own styles untouched) and
    /// the hovered row wrapped in its cyan pair ([`Self::paint_list`]
    /// — sight the mouse moved in, never a seat). The
    /// box fits whichever is wider: the rows (highlight gutter +
    /// borders, the hovered row's wrap counted) or the title (which
    /// draws inside the top border and
    /// clips otherwise). The log modal: a NEAR-FULL centered glass
    /// the ~90% ruling — the diary deserves the room a chooser
    /// never needed), rendered through its scroll seat — which is why
    /// the seat is mutable: the settle (the pin's reconciliation and
    /// both clamps) runs inside the render, the one site that always
    /// runs, so every frame seats the window on the ring's current
    /// truth.
    pub(super) fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        summaries: &[ProcessSummary],
        glyphs: &Glyphs,
    ) {
        // The dropdown's cursor index resolves before the match's
        // mutable borrow (the picker carries its own index and the
        // diary no cursor, so this is a no-op for them).
        let index = self.processes_cursor_index(summaries);
        match self {
            Self::Processes {
                title,
                tick,
                hover,
                glass,
                ..
            } => {
                // The LIVE rows — rebuilt every frame through the same
                // vocabulary the summary strip speaks (unchanged
                // pixels, now fresh) — the in-flight rows throbbing on
                // the modal's own tick.
                let rows = process_rows(summaries, glyphs, *tick);
                *glass = Some(Self::render_list(frame, area, title, &rows, index, *hover));
            }
            Self::Presets {
                title,
                rows,
                cursor,
                hover,
                glass,
                ..
            } => {
                *glass = Some(Self::render_list(frame, area, title, rows, *cursor, *hover));
            }
            // The verb menu: the chooser's content-fit glass, but
            // SEATED — its top on the row that opened it — and its
            // rect riding back in the variant (the outside-click
            // dismiss's law).
            Self::Menu {
                title,
                rows,
                cursor,
                hover,
                anchor,
                glass,
                ..
            } => {
                *glass = Some(Self::render_menu(
                    frame, area, title, rows, *cursor, *anchor, *hover,
                ));
            }
            // The confirm: the question as title, the two rows plain
            // — the cursor's yellow and the hover's cyan carry the
            // face (the words themselves style nothing, the choice's
            // weight is the glass's own).
            Self::Confirm {
                title,
                cursor,
                hover,
                glass,
                ..
            } => {
                let rows = vec![Line::raw("confirm"), Line::raw("cancel")];
                *glass = Some(Self::render_list(
                    frame, area, title, &rows, *cursor, *hover,
                ));
            }
            Self::Logs(diary) => Self::render_diary(diary, frame, area),
            // The progress dialog paints itself — its rows read the
            // synced summaries (live throughout, conclusion included),
            // its title carries the throbber while the walk runs.
            Self::Progress(dialog) => dialog.render(frame, area, summaries, glyphs),
        }
    }

    /// The choosers' glass: content-fit, centered, the yellow `>`
    /// cursor riding the gutter, the hovered row wrapped in its cyan
    /// pair. Returns the glass — the click law's "on the rows" rides
    /// back in the variant.
    fn render_list(
        frame: &mut Frame,
        area: Rect,
        title: &str,
        rows: &[Line<'static>],
        cursor: usize,
        hover: Option<usize>,
    ) -> Rect {
        let (width, height) = glass::list_size(area, title, rows, hover);
        let glass = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        };
        Self::paint_list(frame, glass, title, rows, cursor, hover);
        glass
    }

    /// The verb menu's glass: the chooser's content-fit size, but
    /// SEATED at the row that opened it — the glass's top lands on
    /// the anchor row (the click's strip, or the selection's own
    /// strip), sliding up just enough to fit when the row sits near
    /// the floor. The x keeps the choosers' centering (the row strip
    /// spans the width; near is the vertical's story). Returns the
    /// glass — the caller rides it back in the variant.
    fn render_menu(
        frame: &mut Frame,
        area: Rect,
        title: &str,
        rows: &[Line<'static>],
        cursor: usize,
        anchor: u16,
        hover: Option<usize>,
    ) -> Rect {
        let (width, height) = glass::list_size(area, title, rows, hover);
        let glass = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            // The seat: top on the anchor, clamped into the screen
            // both ways — a stale anchor (a resize under a closed
            // glass never happens; a walked-onto row at the window's
            // floor) slides the glass up, never off.
            y: anchor
                .max(area.y)
                .min(area.y + area.height.saturating_sub(height)),
            width,
            height,
        };
        Self::paint_list(frame, glass, title, rows, cursor, hover);
        glass
    }

    /// The glass itself: the clear, the bordered list, the yellow `>`
    /// cursor riding the gutter — the choosers' and the menu's shared
    /// face — and the HOVERED row wrapped in its cyan pair ([`theme::WORKING`]):
    /// the `<` rides the row's own line (one space of air, hugging
    /// the tail — nothing before it shifts), the `> ` patched into
    /// the two-cell gutter AFTER the render, where the highlight
    /// symbol's blanks already live — a line-level prefix would shove
    /// the hovered row's text two cells past its siblings'. On
    /// coincide the hover wins the gutter: the cursor's yellow yields
    /// until the mouse leaves, then returns. The glass measures the
    /// wrap in ([`list_size`]) — a wrap clipped is a wrap half-true,
    /// the hint's own law.
    fn paint_list(
        frame: &mut Frame,
        glass: Rect,
        title: &str,
        rows: &[Line<'static>],
        cursor: usize,
        hover: Option<usize>,
    ) {
        frame.render_widget(Clear, glass);
        // The dialog's floor: the glass recesses onto the panel's
        // shade over the page's wash — the Clear wipes what the pages
        // painted, the patch lays the dialog's own floor in.
        frame
            .buffer_mut()
            .set_style(glass, Style::new().bg(theme::PANEL));
        // The wrap's tail: the hovered row's line grows the one cyan
        // `<` — the rows' snapshot stays pure, the patch lives only
        // in this frame's paint.
        let painted: Vec<Line<'static>> = rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                if hover == Some(index) {
                    let mut spans = row.spans.clone();
                    spans.push(Span::styled(" <", Style::new().fg(theme::WORKING)));
                    Line::from(spans)
                } else {
                    row.clone()
                }
            })
            .collect();
        let mut state = ListState::default().with_selected(Some(cursor));
        let list = List::new(painted)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(title)
                    // The keys' hint: the bottom border's right
                    // corner, the template's own face — the glass's
                    // one constant affordance (the walk dialog's
                    // `esc close`, grown to the chooser's full map).
                    .title_bottom(glass::chooser_hint()),
            )
            // The cursor's mark (the operator's ruling): a yellow `>`
            // in the gutter — the rows' own styles stand untouched, no
            // inverted bar. The symbol is a styled Line, so the color
            // rides the prefix alone; the space beside it stays bare
            // alignment.
            .highlight_symbol(Line::from(vec![
                Span::styled(">", Style::new().fg(theme::CARET)),
                Span::raw(" "),
            ]));
        frame.render_stateful_widget(list, glass, &mut state);
        // The wrap's head: the hovered row's two gutter cells speak
        // the cyan — patched after the render, the offset read off
        // the state the widget just wrote (the scroll's truth; the
        // content-fit glass rides offset 0, [`Kind::chooser_row`]'s
        // index law). On coincide this paints OVER the cursor's
        // yellow — the yield is the patch, the return is the patch's
        // absence.
        if let Some(hovered) = hover {
            let y = glass
                .y
                .saturating_add(1 + (hovered as u16).saturating_sub(state.offset() as u16));
            let wrap = Style::new().fg(theme::WORKING);
            let buffer = frame.buffer_mut();
            if let Some(cell) = buffer.cell_mut((glass.x.saturating_add(1), y)) {
                cell.set_symbol(">").set_style(wrap);
            }
            if let Some(cell) = buffer.cell_mut((glass.x.saturating_add(2), y)) {
                cell.set_symbol(" ").set_style(wrap);
            }
        }
    }

    /// The log modal's glass: ~90% of the window, centered (the
    /// ruling) — the same Clear-then-block overlay discipline, the
    /// same title the old pane wore riding in from the seat. Two
    /// seats: offset 0 renders
    /// the live tail exactly as `tail_rows` always has (newest at the
    /// bottom, whole lines, the watched event's tail concession); a
    /// DETACHED offset reads a straight window out of the
    /// wrapped grid ([`diary_rows`]) — rows cut at the glass edges
    /// the way a pager cuts a page — and the title names the
    /// distance from home (`· ↑N`). The bottom border's right corner
    /// names the diary's own keys (`↑↓ scroll · esc close` — the
    /// wheel and the toggle stay unadvertised). The settle runs
    /// first: the pin's reconciliation and both clamps ride the
    /// render.
    fn render_diary(diary: &mut Diary, frame: &mut Frame, area: Rect) {
        let width = area.width * 9 / 10;
        let height = area.height * 9 / 10;
        let glass = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        };
        diary.glass = Some(glass);

        frame.render_widget(Clear, glass);
        // The dialog's floor: the same panel shade the other glasses
        // recess onto (the chooser above, the progress walk beside).
        frame
            .buffer_mut()
            .set_style(glass, Style::new().bg(theme::PANEL));
        let view = glass.height.saturating_sub(2) as usize;
        let body_width = glass.width.saturating_sub(2);
        let lines = diary.settle(body_width, view);
        let body = if diary.offset == 0 {
            tail_rows(&lines, view, body_width)
        } else {
            let rows = diary_rows(&lines, body_width);
            let end = rows.len() - diary.offset;
            rows[end - view..end].to_vec()
        };
        // The detached seat names its distance from the live edge —
        // the operator's answer to "how far from home am I".
        let title = if diary.offset == 0 {
            diary.title.clone()
        } else {
            format!("{} · ↑{} ", diary.title.trim_end(), diary.offset)
        };
        let pane = Paragraph::new(body).block(
            Block::default()
                .borders(Borders::ALL)
                .title(title.as_str())
                // The diary earns its hint: the scroll and the close
                // speak from the same corner the selector glasses
                // do (the wheel and the toggle stay unadvertised).
                .title_bottom(glass::diary_hint()),
        );
        frame.render_widget(pane, glass);
    }
}
