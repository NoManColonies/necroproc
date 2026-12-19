//! The modals: the process dropdown (Tab —
//! the `o` alias retired) and the preset picker (`space`, the
//! remap) as centered list overlays, each TOGGLING — the opening
//! key's second press closes its own modal; Esc closes either. The
//! dropdown is the horde table as a modal —
//! the state icon from the glyph theme (no emoji anywhere in the
//! crate), colored by the strip's own state palette, the pin glyph
//! (blue, the status tree's pin role) when pinned, the active preset —
//! and Enter switches the monitored process,
//! which is instant by the fan-out law (every pane is already warm,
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

mod catalog;
mod diary;
mod glass;
mod render;
mod rows;
mod state;

pub(crate) use glass::DIALOG_BORDER;
#[cfg(test)]
pub(crate) use glass::DIALOG_MAX_HEIGHT;
pub(crate) use glass::dialog_height;
pub(crate) use glass::dim_border;
pub(crate) use glass::scroll_legs;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;

use super::operations::Summary;
use super::progress::Dialog;
use super::progress::Face;
use super::theme;
use crate::entity::CategoryName;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::tui::driver::Tab;
use crate::util::logging::RingTee;
use crate::wire::PresetSummary;
use crate::wire::ProcessSummary;

use diary::Diary;
use rows::categories_rows;
use rows::menu_items;
use rows::menu_rows;
use rows::preset_rows;
use rows::process_rows;
use rows::theme_rows;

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
/// dispatches on Enter. `Revive` is the GLOBAL batch rite: it
/// carries no name, the sweep claims every crashed corpse in one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuVerb {
    View,
    Pin,
    Unpin,
    /// The presets chooser, re-raised for the menu's own row —
    /// every state's row (the pin API IS the preset-selection API:
    /// a corpse may re-summon INTO a preset).
    Presets,
    Restart,
    Revive,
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
    Revive,
    /// The sidebar's quick verbs — the SEATED category's pin/unpin,
    /// the glass asking like every control verb (`pin "cat"?` /
    /// `unpin "cat"?`). The dispatch rides the dashboard's quiet law
    /// (the walk detaching with no progress dialog): the sidebar only
    /// ever stands on the dashboard, so there is no loud arm to
    /// split.
    PinCategory(CategoryName),
    UnpinCategory(CategoryName),
    /// the version dialog's restart — the mismatch remedy's first
    /// half: the shutdown wire under the session's restart mark (the
    /// settle ends the window with [`super::ending::Ending::Restart`],
    /// the boot re-runs above it), never the goodbye. The glass's
    /// rows speak the choice: `restart` / `cancel`.
    RestartDaemon,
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
/// The seated glass's seat: the screen row that raised it (the
/// glass's top lands there, sliding up just enough to fit) and the
/// raising panel's band — the glass centers its x within the band,
/// so a row's menu hugs its own pane in the wide face (the stacked
/// faces' band IS the screen, the arithmetic degenerating to the
/// screen-center those faces always spoke).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Anchor {
    pub(in crate::tui) row: u16,
    pub(in crate::tui) band: Rect,
}

pub(super) enum Kind {
    /// The confirm glass: one deliberate act (`action`) asking its
    /// question, two rows — `confirm` / `cancel` — the cursor BORN ON
    /// CANCEL (the safe default: one Enter closes, firing takes the
    /// walk plus the Enter). The chooser's own face and mouse ride
    /// along (the row click, the hover — the wheel swallowed, no
    /// window to scroll); the dispatch maps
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
    /// chooser is up and the horde holds the stage). The search rides
    /// the snapshot law — the shared [`Search`] (query, editing bit,
    /// the commit boundary) dies with the glass.
    Processes {
        title: String,
        cursor: ProcessName,
        /// The searchable dropdown: `/` opens the mode over the
        /// glass, the query filters the rows live — never the glass's
        /// height (the floor is the live catalog's own count) — and
        /// the esc ladder rides the commit boundary ([`Search`]).
        search: crate::tui::search::Search,
        tick: usize,
        /// The STORED WINDOW — the glass's scrolled head, the wheel's
        /// and the keys' truth (item 109: the wheel moves the
        /// content, the keys own the cursor). `None` = not yet
        /// parked: the FIRST paint derives it from the cursor and
        /// stores it; afterwards the paint runs the clamp only, the
        /// keys drag it (the settle law), the wheel steps it.
        window: Option<usize>,
        /// The mouse's hover seat — the `Moved` pick's row ([`Self::set_hover`]),
        /// sight only: it never seats the cursor, never dispatches.
        hover: Option<usize>,
        glass: Option<Rect>,
    },
    /// The picker: the snapshot law — catalog rows + index cursor.
    /// The chooser's OWN target rides in the variant (`name`): the
    /// monitor's chosen pane and the dashboard's seated row raise the
    /// same glass, and the dispatch reads the raiser's name — never
    /// the monitor's chosen at Enter time (the two referents part
    /// ways the moment the dashboard raises). The glass SEATS on its
    /// row where a row raised it: `anchor` is the seat that opened
    /// it — the screen row (the glass's top lands there, sliding up
    /// just enough to fit) and the raising panel's band (the x
    /// centers within it — the glass hugs its pane in the wide
    /// face); `None` centers (the monitor's pane-raised face,
    /// unchanged).
    Presets {
        title: String,
        name: ProcessName,
        payloads: Vec<Payload>,
        rows: Vec<Line<'static>>,
        cursor: usize,
        /// The STORED WINDOW — the wheel's and the keys' truth (the
        /// dropdown's field owns the law's words).
        window: Option<usize>,
        /// The mouse's hover seat — sight only, the cursor's own law
        /// untouched ([`Self::set_hover`]).
        hover: Option<usize>,
        anchor: Option<Anchor>,
        glass: Option<Rect>,
    },
    /// The category selector (`g`, the monitor's dialog): the
    /// snapshot law too — the registry's rows (`name · N`), payloads,
    /// and index cursor owned from open (the picker's fetch-at-open
    /// law: the dialog owns its snapshot, no cache). The dispatch is
    /// NOT Enter's — the corner hint speaks the dialog's own verbs
    /// (`p pin · P unpin · esc close`): `p` closes and rides the loud
    /// walk, `P` closes and settles whole. Enter is inert here (the
    /// hint is the whole map); a row click seats the cursor and
    /// nothing else. Centered always — a bare key raised it, no row
    /// to seat on.
    Categories {
        payloads: Vec<crate::entity::CategoryName>,
        rows: Vec<Line<'static>>,
        cursor: usize,
        /// The STORED WINDOW — the wheel's and the keys' truth (the
        /// dropdown's field owns the law's words).
        window: Option<usize>,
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
    /// closes. The glass is SEATED: `anchor` is the seat that
    /// opened it — the click's or the selection's strip (the glass's
    /// top lands on the row, sliding up just enough to fit) and the
    /// table's band (the x centers within it — the menu hugs its
    /// pane in the wide face);
    /// `glass` is the rendered rect, written back at the render (the
    /// one site that always runs) — the outside-click dismiss's
    /// "outside".
    Menu {
        title: String,
        name: ProcessName,
        payloads: Vec<Payload>,
        rows: Vec<Line<'static>>,
        cursor: usize,
        /// The STORED WINDOW — the wheel's and the keys' truth (the
        /// dropdown's field owns the law's words).
        window: Option<usize>,
        /// The mouse's hover seat — sight only, the cursor's own law
        /// untouched ([`Self::set_hover`]).
        hover: Option<usize>,
        anchor: Anchor,
        glass: Option<Rect>,
    },
    /// The diary: the ring's live source and its scroll seat.
    Logs(Diary),
    /// The verb progress dialog: the streamed control verbs' story —
    /// LIVE throughout (rows rebuilt from the synced summaries every
    /// frame, the conclusion included), no cursor, no seat. Esc closes
    /// it and aborts nothing.
    Progress(Dialog),
    /// The operation summary: the registry's whole story, one section
    /// per in-flight operation — the `o` glass. LIVE throughout (the
    /// rows read the synced summaries, the live sections' glyphs turn
    /// by the world's tick), no cursor, no seat; a section that
    /// concludes freezes in place and stays until Esc — the close is
    /// the flush. Esc closes and aborts nothing.
    Operations(Summary),
    /// The keybind catalog (`?`): the page's every keybind and its
    /// action, grouped by surface — the full window's documentation
    /// face, the footers staying the LIVE face. The one read-only
    /// chooser: NO cursor, NO hover, NO dispatch — a row click is
    /// inert (the rows are words, not verbs); Esc closes, the
    /// outside-click dismisses (the global law), and the arrows work
    /// the scroll seat when the content overflows the screen (the
    /// corner hint advertising the scroll only while it exists — the
    /// chooser dropdown's own law). The content is the STATIC catalog
    /// ([`catalog`] — the listing is the law, unconditional), the
    /// separators sized at the render (the glass's inner width, the
    /// operations summary's separator law grown a centered header).
    Hints {
        title: String,
        sections: Vec<catalog::Section>,
        /// The scroll seat — body rows above the window; clamped at
        /// the render, the one site that always runs (the diary's
        /// own shape).
        scroll: usize,
        glass: Option<Rect>,
    },
    /// The theme selector (`t`): the palette's session chooser — the
    /// MODE-SCOPED snapshot law too: the CURRENT mode's roster names
    /// owned from open (a mode's other themes are a flip away, never
    /// a cross-family Enter; the flip is the corner's click or `0`,
    /// both swallowed while a modal owns the keys — the glass's mode
    /// cannot move mid-open). The rows carry the roster's own
    /// ` · active` marker (the session's current name for the mode —
    /// the one Enter would idempotently re-commit), the index cursor
    /// opens on it, and Enter commits the caret's theme to the
    /// SESSION (never the config). THE HOVER IS THE PREVIEW'S SEAT
    /// AND THE CARET ITS TRUTH: while the glass stands, the page
    /// behind it paints in the caret row's palette ([`Session`]'s
    /// preview breath — the active palette pointed elsewhere for one
    /// frame's paint, restored at the drop), so the operator sees
    /// each theme before Enter takes it; Esc closes and nothing
    /// happened (the breath never touched the session's choice — the
    /// rollback IS the close). Centered always — a bare key raised
    /// it, no row to seat on.
    Themes {
        mode: crate::tui::theme::Mode,
        /// The mode's roster, spoken — the rows' own words and the
        /// commit's referents.
        names: Vec<&'static str>,
        rows: Vec<Line<'static>>,
        cursor: usize,
        /// The mouse's hover seat — sight only ([`Self::set_hover`]).
        hover: Option<usize>,
        glass: Option<Rect>,
    },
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
            search: crate::tui::search::Search::new(),
            tick: 0,
            window: None,
            hover: None,
            glass: None,
        })
    }

    /// The picker: a process's presets (from the `/processes`
    /// snapshot — the summary carries them), cursor opening on the
    /// currently active preset — Enter on a fresh open is an
    /// idempotent re-pin, never an accidental swap. The target is the
    /// raiser's own name (the monitor's chosen pane, the dashboard's
    /// seated row, the bare tabular's walked row — the dispatch's
    /// authoritative referent). `anchor` seats the glass on the row
    /// that opened it where a row did (its x centered in the
    /// raising panel's band); `None` keeps the centered chooser (the
    /// monitor's pane-raised face). `None` return below
    /// TWO presets — a chooser of one has nothing to choose, `default`
    /// or not; the count is the gate (normalize guarantees at least
    /// one, so `< 2` is the whole law), every raise path no-opping
    /// through its `if let Some` fallthrough.
    pub(super) fn presets(
        presets: &[PresetSummary],
        active: Option<&PresetName>,
        chosen: &ProcessName,
        anchor: Option<Anchor>,
    ) -> Option<Self> {
        if presets.len() < 2 {
            return None;
        }
        let cursor = active
            .and_then(|active| presets.iter().position(|preset| &preset.name == active))
            .unwrap_or(0);
        Some(Self::Presets {
            title: format!(" presets · {chosen} "),
            name: chosen.clone(),
            payloads: presets
                .iter()
                .map(|preset| Payload::Preset(preset.name.clone()))
                .collect(),
            rows: preset_rows(presets, active),
            cursor,
            window: None,
            hover: None,
            anchor,
            glass: None,
        })
    }

    /// The category selector on the fetched registry: one row per
    /// category, `name · N` (the count DERIVING from the members —
    /// the wire's own arithmetic, no second truth), the cursor born
    /// on the first row, the title naming the glass. `None` on the
    /// EMPTY registry — the settle arm speaks the refusal note
    /// instead of raising a dead glass.
    pub(super) fn categories(categories: &[crate::wire::CategorySummary]) -> Option<Self> {
        if categories.is_empty() {
            return None;
        }
        Some(Self::Categories {
            payloads: categories
                .iter()
                .map(|summary| summary.name.clone())
                .collect(),
            rows: categories_rows(categories),
            cursor: 0,
            window: None,
            hover: None,
            glass: None,
        })
    }

    /// The verb menu on one summary (the dashboard's selected row):
    /// the process name as title, the state-appropriate rows from
    /// [`menu_items`] — view output always; pin/unpin by the pin bit;
    /// presets only where the summary's catalog holds two or more
    /// (the count is the gate); restart where the daemon's gate would
    /// take it; revive (the global batch rite) only on the corpses.
    /// No `None` case: view output exists in every state, so the
    /// menu always has a row to open on.
    pub(super) fn menu(summary: &ProcessSummary, anchor: Anchor) -> Self {
        let items = menu_items(&summary.state, summary.pinned, &summary.presets);
        Self::Menu {
            title: format!(" {} ", summary.name),
            name: summary.name.clone(),
            payloads: items.iter().map(|(verb, _)| Payload::Menu(*verb)).collect(),
            rows: menu_rows(&items),
            cursor: 0,
            window: None,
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

    /// The version dialog: the boot-time mismatch's confirm glass.
    /// The fact as title — both versions named when the daemon named
    /// one, the UNKNOWN named when it didn't (the pre-check wire) —
    /// the rows `restart` / `cancel`, the cursor born on CANCEL (the
    /// warning's ignore is the safe default): `restart` issues the
    /// shutdown verb and re-initializes the client (the normal init
    /// path — the fresh summon launches `current_exe`, the upgraded
    /// binary, so the re-init lands matched); `cancel` ignores the
    /// warning, the session proceeds as-is.
    pub(super) fn version_mismatch(verdict: &crate::rpc::VersionVerdict) -> Self {
        let own = env!("CARGO_PKG_VERSION");
        let title = match verdict {
            crate::rpc::VersionVerdict::Matched => String::from(" version matched "),
            crate::rpc::VersionVerdict::Diverged { daemon } => {
                format!(" version mismatch — daemon {daemon}, client {own} ")
            }
            crate::rpc::VersionVerdict::Unknown => {
                format!(" version mismatch — daemon's version unknown, client {own} ")
            }
        };
        Self::Confirm {
            title,
            action: ConfirmAction::RestartDaemon,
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

    /// The keybind catalog (under the operator's key `?`): the ACTIVE
    /// page's listing — the dashboard's surfaces or the monitor's —
    /// from the static catalog ([`catalog::for_page`]). Content-fit,
    /// centered, read-only: the rows are words, not verbs, so no
    /// cursor is born and nothing is seated.
    pub(super) fn hints(tab: Tab) -> Self {
        Self::Hints {
            title: String::from(" keybinds "),
            sections: catalog::for_page(tab),
            scroll: 0,
            glass: None,
        }
    }

    /// The theme selector: the CURRENT mode's roster, the rows built
    /// once at open (the snapshot law — the roster is static, the
    /// active name fixed for the glass's life), the cursor anchored
    /// on the active row (Enter on a fresh open is an idempotent
    /// re-commit, never an accidental swap — the picker's own law).
    /// An empty roster cannot happen (each mode's roster carries its
    /// default at least), so the constructor speaks no `Option`: the
    /// glass always has a row to stand on.
    pub(super) fn themes(mode: crate::tui::theme::Mode, active: &str) -> Self {
        let names: Vec<&'static str> = crate::tui::theme::roster_names(mode).to_vec();
        let cursor = names
            .iter()
            .position(|spoken| *spoken == active)
            .unwrap_or(0);
        let rows = theme_rows(&names, Some(active));
        Self::Themes {
            mode,
            names,
            rows,
            cursor,
            hover: None,
            glass: None,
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
    /// THE CARET'S CLAIM: the glass's own — where the terminal's
    /// cursor lands while the search mode edits: the title's row
    /// (the top rail), the composed prefix measured to the caret's
    /// boundary ([`render::composed_caret_cell`]) off the inner
    /// edge. The budget [`render::window_budget`] shares with the
    /// paint, the same screen width the caller's frame speaks — the
    /// claim always matches the painted window. None while the mode
    /// is off, no glass stands, or another kind is up (the cursor
    /// belongs to no one then). Pure.
    pub(in crate::tui) fn search_caret_cell(&self, screen_width: u16) -> Option<(u16, u16)> {
        let Self::Processes {
            title,
            search,
            glass,
            ..
        } = self
        else {
            return None;
        };
        let glass = glass.as_ref()?;
        let budget = render::window_budget(screen_width, title);
        let column = render::composed_caret_cell(title, search, budget)?;
        Some((glass.x + 1 + column, glass.y))
    }

    pub(super) fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        summaries: &[ProcessSummary],
        face: &Face<'_>,
        hint_hover: Option<(crate::tui::hint::HintSurface, usize)>,
        hits: &mut Vec<(Rect, crate::tui::hint::HintHit)>,
    ) {
        // THE RENDER'S RESEAT first (the one site that always runs —
        // the cursor kept inside the searched set against a live
        // catalog shift), then the searched index for the paint.
        self.reseat_search(summaries);
        let index = self.processes_cursor_index(summaries);
        match self {
            Self::Processes {
                title,
                search,
                tick,
                window,
                hover,
                glass,
                ..
            } => {
                // The LIVE rows — narrowed by the query (the searched
                // set, catalog order kept) — rebuilt every frame
                // through the same vocabulary the summary strip speaks
                // (unchanged pixels, now fresh) — the in-flight rows
                // throbbing on the modal's own tick.
                let searched: Vec<&ProcessSummary> = summaries
                    .iter()
                    .filter(|summary| search.matches(summary.name.as_str()))
                    .collect();
                let rows = process_rows(&searched, face.glyphs, *tick);
                // THE COMPOSED TITLE: the query rides the title (the
                // glass grows with the input — `list_size`'s floor is
                // the title's own), the mode's window under the
                // screen's own budget — the terminal's cursor riding
                // INSIDE it while the mode edits.
                let budget = render::window_budget(area.width, title);
                let composed = render::composed_title(title, search, budget);
                // THE LEGS' THREE FACES: while the mode edits, the
                // standing keybinds hide whole — the corner speaks
                // the mode's two verbs only; over a SUBMITTED value
                // the esc leg speaks its next truth (`esc clear` —
                // the close rides the second esc); the idle legs
                // return whole once the value is gone.
                let legs = if search.editing() {
                    glass::search_legs()
                } else if search.standing() {
                    glass::chooser_standing_legs()
                } else {
                    glass::chooser_legs()
                };
                // THE WIDTH'S FLOOR: the regular corner's measure —
                // the mode's shorter legs never collapse the glass
                // (the layout holds while the mode opens and ends).
                let floor = glass::chooser_floor_width();
                // THE HEIGHT'S FLOOR: the LIVE catalog's own count —
                // the query narrows the ROWS alone, never the glass
                // (the room the dropped rows leave stays inside,
                // bare). Unconditional: with an empty query the
                // searched set IS the catalog and the floor is a
                // no-op — the height never reads the query.
                let floor_rows = summaries.len();
                // THE HOVER'S CLAMP: a hover left stale by a
                // narrowing query seats nothing past the searched set
                // (the render clamps it; the next motion re-seats).
                if hover.is_some_and(|index| index >= rows.len()) {
                    *hover = None;
                }
                let mut hint = crate::tui::hint::HintSink::new(
                    crate::tui::hint::HintSurface::ChooserHint,
                    hint_hover,
                    true,
                    hits,
                );
                *glass = Some(Self::render_list(
                    frame, area, composed, &rows, index, window, *hover, &mut hint, &legs, floor,
                    floor_rows,
                ));
            }
            Self::Presets {
                title,
                rows,
                cursor,
                window,
                hover,
                anchor,
                glass,
                ..
            } => {
                let mut hint = crate::tui::hint::HintSink::new(
                    crate::tui::hint::HintSurface::ChooserHint,
                    hint_hover,
                    true,
                    hits,
                );
                // A row raised it: the glass SEATS on that row (the
                // menu's own law); the pane raised it: the centered
                // chooser stands.
                *glass = Some(match *anchor {
                    Some(seat) => Self::render_seated_list(
                        frame,
                        area,
                        Line::from(title.clone()),
                        rows,
                        *cursor,
                        window,
                        *hover,
                        &mut hint,
                        seat,
                        &glass::chooser_legs(),
                    ),
                    None => Self::render_list(
                        frame,
                        area,
                        Line::from(title.clone()),
                        rows,
                        *cursor,
                        window,
                        *hover,
                        &mut hint,
                        &glass::chooser_legs(),
                        0,
                        0,
                    ),
                });
            }
            // THE CATEGORY DIALOG: the centered snapshot glass, its
            // own corner (`p pin · P unpin · esc close`) — the same
            // chooser face, the dialog's own verb map.
            Self::Categories {
                rows,
                cursor,
                window,
                hover,
                glass,
                ..
            } => {
                let mut hint = crate::tui::hint::HintSink::new(
                    crate::tui::hint::HintSurface::ChooserHint,
                    hint_hover,
                    true,
                    hits,
                );
                *glass = Some(Self::render_list(
                    frame,
                    area,
                    Line::from(" categories "),
                    rows,
                    *cursor,
                    window,
                    *hover,
                    &mut hint,
                    &glass::categories_legs(),
                    0,
                    0,
                ));
            }
            // THE THEME SELECTOR: the centered snapshot glass — the
            // mode's roster, the caret walking it, the corner's own
            // map (`enter choose`). The rows are the variant's own
            // (built at open, the active name's marker riding); the
            // PREVIEW is not this arm's work — the frame's breath
            // swaps the active palette before the page paints (the
            // draw's own law), so this glass paints in the session's
            // palette whatever the caret hovers.
            Self::Themes {
                rows,
                cursor,
                hover,
                glass,
                ..
            } => {
                let mut hint = crate::tui::hint::HintSink::new(
                    crate::tui::hint::HintSurface::ChooserHint,
                    hint_hover,
                    true,
                    hits,
                );
                *glass = Some(Self::render_list(
                    frame,
                    area,
                    Line::from(" themes "),
                    rows,
                    *cursor,
                    &mut None,
                    *hover,
                    &mut hint,
                    &glass::theme_legs(),
                    0,
                    0,
                ));
            }
            // The verb menu: the chooser's content-fit glass, but
            // SEATED — its top on the row that opened it — and its
            // rect riding back in the variant (the outside-click
            // dismiss's law). The seat is the shared helper's (the
            // presets chooser's row-raised face rides the same).
            Self::Menu {
                title,
                rows,
                cursor,
                window,
                hover,
                anchor,
                glass,
                ..
            } => {
                let mut hint = crate::tui::hint::HintSink::new(
                    crate::tui::hint::HintSurface::ChooserHint,
                    hint_hover,
                    true,
                    hits,
                );
                *glass = Some(Self::render_seated_list(
                    frame,
                    area,
                    Line::from(title.clone()),
                    rows,
                    *cursor,
                    window,
                    *hover,
                    &mut hint,
                    *anchor,
                    &glass::chooser_legs(),
                ));
            }
            // The confirm: the question as title, the two rows plain
            // — the cursor's yellow and the hover's cyan carry the
            // face (the words themselves style nothing, the choice's
            // weight is the glass's own). The first row speaks the
            // CHOICE: the version dialog's remedy is named (`restart`);
            // every other confirm keeps the bare `confirm`.
            Self::Confirm {
                title,
                action,
                cursor,
                hover,
                glass,
            } => {
                let first = if matches!(action, ConfirmAction::RestartDaemon) {
                    "restart"
                } else {
                    "confirm"
                };
                let rows = vec![Line::raw(first), Line::raw("cancel")];
                let mut hint = crate::tui::hint::HintSink::new(
                    crate::tui::hint::HintSurface::ChooserHint,
                    hint_hover,
                    true,
                    hits,
                );
                *glass = Some(Self::render_list(
                    frame,
                    area,
                    Line::from(title.clone()),
                    &rows,
                    *cursor,
                    &mut None,
                    *hover,
                    &mut hint,
                    &glass::chooser_legs(),
                    0,
                    0,
                ));
            }
            Self::Logs(diary) => {
                // The diary speaks its own corner — same shape, its
                // own legs, its own surface.
                let mut hint = crate::tui::hint::HintSink::new(
                    crate::tui::hint::HintSurface::DiaryHint,
                    hint_hover,
                    true,
                    hits,
                );
                Self::render_diary(diary, frame, area, &mut hint);
            }
            // The progress dialog paints itself — its rows read the
            // synced summaries (live throughout, conclusion included),
            // its title carries the throbber while the walk runs, and
            // its body scrolls when the capped glass overflows.
            Self::Progress(dialog) => {
                let mut hint = crate::tui::hint::HintSink::new(
                    crate::tui::hint::HintSurface::ProgressHint,
                    hint_hover,
                    true,
                    hits,
                );
                dialog.render(frame, area, summaries, face.glyphs, &mut hint);
            }
            // The operation summary paints itself — one section per
            // registry entry, the rows reading the synced summaries
            // (live throughout), the live sections' glyphs turning by
            // the world tick the drawer passes, scrolling when the
            // capped glass overflows.
            Self::Operations(summary) => {
                let mut hint = crate::tui::hint::HintSink::new(
                    crate::tui::hint::HintSurface::OperationsHint,
                    hint_hover,
                    true,
                    hits,
                );
                summary.render(frame, area, summaries, face.glyphs, face.throb, &mut hint);
            }
            // The keybind catalog paints its static body — the
            // sections' rows between the flanked-header separators
            // (each header at the page's shared action column),
            // windowed by the scroll seat when the content overflows.
            Self::Hints {
                title,
                sections,
                scroll,
                glass,
            } => {
                let mut hint = crate::tui::hint::HintSink::new(
                    crate::tui::hint::HintSurface::HintsHint,
                    hint_hover,
                    true,
                    hits,
                );
                *glass = Some(Self::render_hints(
                    frame, area, title, sections, scroll, &mut hint,
                ));
            }
        }

        // THE FIELD'S RECEDE: the kind painted, the rect stands — the
        // complement dims. Every kind holds its glass (the mouse's
        // outside-click law already stored them: the four choosers on
        // the variant, the diary and the progress dialog on their
        // own state), so ONE site dims for all six kinds — and all
        // three faces inherit free (the monitor, the dashboard, and
        // the bare window paint their modals through this entry).
        // The glass's own cells never walk — the speech inside keeps
        // its faces.
        let glass = match self {
            Self::Processes { glass, .. }
            | Self::Presets { glass, .. }
            | Self::Menu { glass, .. }
            | Self::Categories { glass, .. }
            | Self::Themes { glass, .. }
            | Self::Confirm { glass, .. }
            | Self::Hints { glass, .. } => *glass,
            Self::Logs(diary) => diary.glass,
            Self::Progress(dialog) => dialog.glass,
            Self::Operations(summary) => summary.glass,
        };
        if let Some(glass) = glass {
            glass::dim_field(frame.buffer_mut(), glass);
        }
    }
}
