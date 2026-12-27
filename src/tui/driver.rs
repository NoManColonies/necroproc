//! The screen drivers: each landing screen owns its loop arms in one
//! long-lived struct, and the loop selects over ONLY the active
//! screen's arms — a hidden page's tick computation is never
//! invoked; not skipped, UNPOLLED. The [`MonitorDriver`] carries
//! exactly the monitor arms that were the loop's own (the ring's
//! redraw wake, the uptime beat, the progress dialog's throb); the
//! [`DashboardDriver`] carries the stats stream, the dashboard's
//! own uptime beat (the table's uptime column) and the ripple's and
//! the leaver's frame beats (derived at the dashboard render's
//! tail, ONE `now` serving sight, wash and beat — the sweep's
//! post-draw discipline
//! moved to the render that owns the wash). Both follow the
//! house deadline discipline — an ABSOLUTE instant stored on the
//! struct, re-derived only at the mutation moments, copied into the
//! future at each pass — so wakeups from other arms never restart a
//! countdown, and `None` is a future that never completes (the
//! deferred-render law: none of these arms is a constant tick).
//!
//! The throb's arming rule ([`throb_deadline`]) is shared by every
//! pulsing surface, and its second voice — the operations registry's
//! background count — rides in beside the stage law; the feed that
//! counts it lives in [`super::operations`] (the lifecycle stream's
//! own loop-level seat, above both pages).
//!
//! The swap: the loop keeps one driver arm, matched on the active
//! tab — the outgoing side's pending futures simply drop (they are
//! rebuilt per pass, so a hidden screen's deadline arithmetic and
//! wake assembly never run), while its STATE — scroll offsets, half
//! focus, the stored latest frame — persists in the struct, so the
//! round-trip loses nothing. Activation derives the incoming side's
//! deadlines fresh from the current truth; watch semantics carry the
//! gaps (a ring wake arriving while the dashboard is up lands in the
//! unpolled receiver, and the monitor's first paint on return catches
//! up; a stats frame arriving while the monitor is up waits in its
//! stream's buffers until the dashboard returns — no arm wakes for a
//! hidden screen).

use std::pin::Pin;
use std::time::Duration;

use futures_core::Stream;
use ratatui::layout::Rect;
use tokio::sync::watch;
use tokio_stream::StreamExt;

use crate::entity::ProcessName;
use crate::error::client::ClientError;
use crate::rpc::sse::SseEvent;
use crate::wire::ProcessSummary;
use crate::wire::StatsFrame;

use super::LOG_TARGET;
use super::modal::Kind;
use super::monitor::beat_deadline;
use super::search::Search;
use super::session::Session;

/// Which landing screen is up. The no-flag landing is the dashboard;
/// `--process` keeps today's aimed landing (tab 2 active).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Dashboard,
    Monitor,
    Logs,
    Setting,
}

/// Which dashboard surface owns Up/Down. Focus starts at the tree and
/// cycles with the dashboard's own Tab — Tree → Table → Categories →
/// Tree where the sidebar renders (the width gate's truth; below it
/// the cycle degrades to today's two-stop Tree ⇄ Table, the
/// Categories stop being an invisible column); the wheel's ROUTING
/// ignores it — the surface under the cursor answers — and the wheel
/// carries NO focus either (item 109: the wheel moves the content,
/// the keys own the cursor; only a click's seat and the keys move
/// the focus).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Half {
    Tree,
    Table,
    /// The category sidebar: Up/Down move the seat and the filter
    /// follows (the seat IS the filter); the sidebar owns no Enter.
    Categories,
}

/// What the monitor screen's arms woke for — exactly the loop's three
/// former triggers, moved behind the driver.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum MonitorWake {
    /// Fresh content in a pane or the ring (the tee's channel
    /// bumped — bursts coalesce).
    Redraw,
    /// A humanized uptime next changes (the beat).
    Beat,
    /// The progress dialog's throbber pulse.
    Throb,
    /// The swap's frame beat — one notch of the panel sweep's
    /// flight (plus the heal beat past its end).
    Swap,
}

/// What the dashboard screen's arms woke for.
#[derive(Debug)]
pub(super) enum DashboardWake {
    /// A decoded stats frame landed (a change on the watch — the
    /// sampler's cadence, never a backlog).
    Frame(StatsFrame),
    /// The table's uptime column next changes (the dashboard's own
    /// beat).
    Beat,
    /// The tree rows' throbber pulse — armed while any process is
    /// in-flight (the dialog throb's discipline, transplanted to the
    /// dashboard's own stage).
    Throb,
    /// The ripple's frame beat — one frame of the flying ripples
    /// (plus the heal wake past the twenty-fourth frame, the paint
    /// that returns the rows to their base).
    Ripple,
    /// The leaver's frame beat — one backspace boundary among the
    /// flying ghosts (the wake past a ghost's last cell is its
    /// close, the paint that shuts the line).
    Leaver,
    /// The stats stream ended — a dark daemon. The arm retires into
    /// pending and quiets without ending the window (the lifecycle
    /// stream's own retirement discipline).
    Ended,
}

/// The union the loop's single driver arm selects over: which screen
/// woke and why. The arm's handler re-derives only the ACTIVE
/// driver's deadlines — the hidden side derives at its activation.
#[derive(Debug)]
pub(super) enum Wake {
    Monitor(MonitorWake),
    Dashboard(DashboardWake),
    /// The log page's ring redraw — fresh lines landed (the clone's
    /// `changed` resolved; the handler is the draw itself).
    Logs,
}

/// The MONITOR screen's driver: the ring redraw wake, the uptime
/// beat, the dialog throb — exactly today's arms, moved behind one
/// struct.
pub(super) struct MonitorDriver {
    /// The tee's redraw watch (fresh log lines and fed pane bytes
    /// bump it). The sender can never drop — the tee outlives the
    /// loop — so the arm's error case never fires.
    redraw: watch::Receiver<u64>,
    /// The strip's uptime beat: the stored ABSOLUTE deadline,
    /// re-derived only at the mutation moments (the beat firing, a
    /// sync, a lifecycle transition, an activation).
    pub(super) beat_at: Option<tokio::time::Instant>,
    /// The monitor page's throbber pulse: the dialog's walk (armed
    /// at the rise, advanced by its pulses), the dropdown's rows, and
    /// the horde line's in-flight bucket (armed while any summary
    /// holds the stage). Re-derived ONLY at the pulse and at the
    /// mutation moments — disarmed the moment nothing pulses.
    pub(super) throb_at: Option<tokio::time::Instant>,
    /// The swap sweep's frame beat: armed after each draw while
    /// the flight runs (plus the one heal beat past its end) — see
    /// [`crate::tui::monitor::swap`]. Never derived here — the loop's
    /// post-draw site owns the arithmetic; the frozen world disarms
    /// at the wake (no frames run, the deadline would fire hot).
    pub(super) swap_at: Option<tokio::time::Instant>,
}

impl MonitorDriver {
    /// The monitor's driver at the raise: the beat and the horde's
    /// throb armed from the boot truth (in-flight work holding the
    /// stage at the raise keeps the glance's busy glyph walking
    /// from frame one, and a registry already holding background
    /// tasks keeps the summary's pulse armed — the seed lands on
    /// the feed's first frames), no dialog up.
    pub(super) fn new(
        redraw: watch::Receiver<u64>,
        summaries: &[ProcessSummary],
        background: usize,
    ) -> Self {
        Self {
            redraw,
            beat_at: beat_deadline(summaries),
            throb_at: throb_deadline(summaries, background),
            swap_at: None,
        }
    }

    /// ACTIVATION — the incoming side derives its deadlines fresh
    /// from the current truth. The throb derives too: the modal
    /// gates the switch (a dialog or the dropdown up means no
    /// activation can run), so the pulse arriving here is always the
    /// horde line's own — in-flight work holding the stage at the
    /// switch keeps its busy glyph walking from frame one, and a
    /// background task mid-walk keeps the summary's pulse armed.
    pub(super) fn activate(&mut self, summaries: &[ProcessSummary], background: usize) {
        self.beat_at = beat_deadline(summaries);
        self.throb_at = throb_deadline(summaries, background);
    }

    /// One pass's arms: the redraw wake, the beat, the throb — none a
    /// constant tick. Rebuilt every loop pass from the STORED
    /// deadlines (copied in — wakeups from other arms never restart
    /// the countdown), selected to the first.
    pub(super) async fn wait(&mut self) -> MonitorWake {
        let redraw = async {
            // A senders-gone error would mean the tee died before the
            // loop — cannot happen; the arm completes either way and
            // the pass repaints (today's own semantics, moved).
            let _ = self.redraw.changed().await;
            MonitorWake::Redraw
        };
        let beat_at = self.beat_at;
        let beat = async {
            match beat_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending::<()>().await,
            }
            MonitorWake::Beat
        };
        let throb_at = self.throb_at;
        let throb = async {
            match throb_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending::<()>().await,
            }
            MonitorWake::Throb
        };
        let swap_at = self.swap_at;
        let swap = async {
            match swap_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending::<()>().await,
            }
            MonitorWake::Swap
        };
        tokio::select! {
            wake = redraw => wake,
            wake = beat => wake,
            wake = throb => wake,
            wake = swap => wake,
        }
    }
}

/// The DASHBOARD screen's driver: the stats stream, the table's
/// uptime beat, and the halves' view state — everything the
/// round-trip must preserve.
pub(super) struct DashboardDriver {
    /// The stats stream, subscribed at the window's raise beside the
    /// lifecycle stream. Ended by a dark daemon, it retires into a
    /// pending future ([`DashboardDriver::retire`]) and quiets without
    /// ending the window — the next `1` press renders `—` stats
    /// against the ring's carried news; `q` remains the exit.
    stats: Pin<Box<dyn Stream<Item = Result<SseEvent, ClientError>> + Send>>,
    /// The latest frame — persists across tab switches, so the
    /// round-trip loses nothing (a frame arriving while the monitor
    /// is up waits in the stream's buffers and lands on return).
    pub(super) latest: StatsFrame,
    /// The table's uptime beat: the stored ABSOLUTE deadline, the
    /// monitor beat's own discipline with the table's rule — every
    /// attempt with an uptime (alive | degraded) renders the column,
    /// so the beat waits for the nearest boundary among them all.
    pub(super) beat_at: Option<tokio::time::Instant>,
    /// The tree rows' throbber pulse: armed while any summary is
    /// in-flight, re-derived ONLY at the pulse (and at the mutation
    /// moments — the sync, an activation). The dialog throb's own
    /// discipline, transplanted.
    pub(super) throb_at: Option<tokio::time::Instant>,
    /// The tree rows' throbber beat counter — the frames' parity
    /// (`○`↔`◉` by [`crate::cli::glyphs::throb_glyph`]). Advances only
    /// at the pulse. THE WORLD'S TICK: the horde summary's in-flight
    /// bucket takes its frame from the same counter (every pulse on
    /// either page advances it once), so the glance above both pages
    /// throbs in step with the tree.
    pub(super) throb_tick: usize,
    /// THE RIPPLES ([`super::dashboard::ripple`]): the flying pile
    /// and the last-seen states — a state change ripples its row, the
    /// sight run at the dashboard render's head, the wash at the body
    /// renders' tails. Lives on the driver, so the round-trip keeps
    /// it.
    pub(super) ripples: super::dashboard::ripple::Ripples,
    /// The ripple's frame beat: the stored ABSOLUTE deadline,
    /// derived at the RENDER'S TAIL (the earliest boundary among the
    /// flying; the frozen world disarms at the wake — no frames run,
    /// the deadline would fire hot) — the swap deadline's own
    /// discipline, the dashboard's seat.
    pub(super) ripple_at: Option<tokio::time::Instant>,
    /// THE LEAVERS ([`super::dashboard::leaver`]): the flying ghosts
    /// and the last paint's named lines — a tree row that leaves is
    /// backspaced away, the sight run inside the body render, the
    /// strips fed at the renders' tails. Lives on the driver, so the
    /// round-trip keeps it.
    pub(super) leavers: super::dashboard::leaver::Leavers,
    /// The leaver's frame beat: the ripple deadline's own discipline
    /// (the stored ABSOLUTE deadline, derived at the render's tail,
    /// disarmed at the wake).
    pub(super) leaver_at: Option<tokio::time::Instant>,
    /// Each half's scroll offset, clamped at render (the scroll math
    /// settles inside the render, the one site that always runs).
    pub(super) tree_scroll: usize,
    pub(super) table_scroll: usize,
    /// The table's REMEMBERED data budget — the render sites' own
    /// arithmetic (the full half's rule and header spent, the bare
    /// tabular's header alone), written back each frame for the
    /// KEYS' key-time settle ([`Self::settle_selection`]; the diary's
    /// `view` precedent). The wheel and the render never read it.
    pub(super) table_budget: usize,
    /// The sidebar's own scroll offset, clamped at render — the seat's
    /// ensure-visible drag lives there too. The wheel scrolls it like
    /// any surface under the cursor.
    pub(super) sidebar_scroll: usize,
    /// THE SIDEBAR'S CATALOG: the category wire's registry (the boot
    /// fetch beside `/processes`; the apply's event re-fetches — the
    /// item-50 dialog keeps its fetch-at-open, both faces reading the
    /// same endpoint).
    pub(super) categories: Vec<crate::wire::CategorySummary>,
    /// The sidebar's seated row — 0 is `<no filter>` (the default
    /// seat: nothing selected), 1.. index the catalog in its resolved
    /// order. THE SEAT IS THE FILTER: arrows move it, the filter
    /// follows; the mouse seats it too.
    pub(super) seat: usize,
    /// The table half's selection cursor — the row the Up/Down walk
    /// moves and the verb menu opens on (index into the synced
    /// summaries, clamped at render; `None` until the first walk and
    /// on an empty catalog).
    pub(super) table_selected: Option<usize>,
    /// THE SEARCH CARET'S CLAIM — the rule slot's own: the absolute
    /// cell where the table's search mode parks the terminal's
    /// cursor while it edits ([`rules::search_caret_cell`]'s answer,
    /// the site that owns the rule recording it). Cleared by the
    /// view each frame (the hint_hits law — the geometry settles at
    /// the render, the one site that always runs), claimed by the
    /// view at the frame's tail; ratatui hides the cursor every
    /// frame that claims none.
    pub(in crate::tui) search_caret: Option<(u16, u16)>,
    /// THE TABLE'S SEARCH: the `/` mode's shared state — query,
    /// editing bit, the commit boundary ([`Search`]). The filter
    /// persists across focus moves and tab round-trips (the driver's
    /// persistence law); only the esc ladder clears it.
    pub(in crate::tui) table_search: Search,
    pub(in crate::tui) folded: std::collections::BTreeSet<String>,
    /// The table half's mouse-hover seat — the row the pointer rests
    /// on (the `Moved` arm's `table_hit` write; clamped at render by
    /// the same law as the cursor). Pure sight: it seats nothing,
    /// dispatches nothing — the cyan marks are its whole voice.
    pub(super) hover: Option<usize>,
    /// The sidebar's mouse-hover row — the column row the pointer
    /// rests on (the `Moved` arm's `sidebar_hit` write, gated by the
    /// column's rect; clamped at render by the seat's law). Pure
    /// sight, same as the table's: the cyan carets are its whole
    /// voice — the seated row's yellow `>` rides where the hover
    /// doesn't.
    pub(super) sidebar_hover: Option<usize>,
    /// The title chrome's mouse-hover half — the rule row the pointer
    /// rests on (the `Moved` arm's [`dashboard::title_hit`] write,
    /// dashboard tab only). Pure sight: the cyan title is its whole
    /// voice — it seats nothing, dispatches nothing; the click is the
    /// focus's own arm. HOVER WINS over focus: cyan where they
    /// differ, cyan bold where they coincide.
    pub(super) title_hover: Option<Half>,
    /// Which half owns Up/Down. The constructor seats the TABLE: the
    /// catalog is the work surface — Enter's menu, `space` presets,
    /// and the `p`/`r` verbs answer there — while the tree is the
    /// read-only story; a boot lands with the cursor where the work
    /// is. The fall-home stays Tree regardless (the filter-visibility
    /// law, not a default statement), and the Tab cycle walks from
    /// wherever focus stands.
    pub(super) focus: Half,
    /// The halves' screen geometry, written back at render — the
    /// wheel's under-cursor routing reads it. Zero until the first
    /// dashboard frame (the wheel routed nowhere before that).
    pub(super) tree_area: Rect,
    pub(super) tracks: super::float::Tracks,
    pub(super) table_area: Rect,
    /// The sidebar column's screen geometry — the wheel's and the
    /// click's routing read it. Zero until a rendering frame (and
    /// zero below the width gate: the column is absent, its rect
    /// routes nowhere).
    pub(super) sidebar_area: Rect,
    /// The table's geometry law: FALSE in the full window — the top
    /// rule, the header, and the bottom rule bracket the glass —
    /// TRUE in the bare tabular window, whose body spends its first
    /// row on the header alone and keeps no rule in the rect (the
    /// footer lives outside it). [`dashboard::table_hit`]'s and the
    /// menu anchor's knob. The dashboard's own default (the
    /// constructor's); the bare window writes it true for its
    /// tabular kind.
    pub(super) table_bare: bool,
}

impl DashboardDriver {
    /// Task-only startup also needs a pulse. Keep any earlier deadline.
    pub(super) fn arm_tasks(&mut self, tasks: &[crate::wire::TaskSummary]) {
        if self.throb_at.is_none() && tasks.iter().any(|t| t.state.is_in_flight()) {
            self.throb_at = Some(tokio::time::Instant::now() + super::progress::THROB_STEP);
        }
    }

    /// The dashboard's driver at the raise: the stream in, the beat
    /// armed from the boot truth, the throb armed by the same truth,
    /// the view at its defaults.
    pub(super) fn new(
        stats: Pin<Box<dyn Stream<Item = Result<SseEvent, ClientError>> + Send>>,
        summaries: &[ProcessSummary],
        background: usize,
        categories: Vec<crate::wire::CategorySummary>,
    ) -> Self {
        Self {
            stats,
            latest: StatsFrame::unsampled(),
            beat_at: dashboard_beat_deadline(summaries),
            throb_at: throb_deadline(summaries, background),
            throb_tick: 0,
            ripples: super::dashboard::ripple::Ripples::new(),
            ripple_at: None,
            leavers: super::dashboard::leaver::Leavers::new(),
            leaver_at: None,
            tree_scroll: 0,
            table_scroll: 0,
            table_budget: 0,
            sidebar_scroll: 0,
            categories,
            seat: 0,
            table_selected: None,
            search_caret: None,
            table_search: Search::new(),
            folded: Default::default(),
            hover: None,
            sidebar_hover: None,
            title_hover: None,
            focus: Half::Table,
            tree_area: Rect::default(),
            tracks: Default::default(),
            table_area: Rect::default(),
            sidebar_area: Rect::default(),
            table_bare: false,
        }
    }

    /// ACTIVATION — the same fresh-derivation rule as the monitor's,
    /// with the dashboard's own beat and throb rules. The ripple's
    /// deadline DISARMS here: a standing instant left from before the
    /// tab switch would fire hot on return (its paint already flew —
    /// the first render after re-activation derives the boundary
    /// fresh at its tail). THE LEAVER'S DEADLINE DISARMS for the
    /// same reason. Every other field is deliberately
    /// untouched: scrolls, focus, the stored latest frame, the throb
    /// counter (a phase, not a view state), and the ripples and
    /// leavers — the sight's diff basis is the last-seen truth, kept
    /// across the round-trip so a hidden dashboard's change ripples
    /// (and a ghost that flew mid-hide closes on return, spent).
    pub(super) fn activate(&mut self, summaries: &[ProcessSummary], background: usize) {
        self.beat_at = dashboard_beat_deadline(summaries);
        self.throb_at = throb_deadline(summaries, background);
        self.ripple_at = None;
        self.leaver_at = None;
    }

    /// The table half's selection cursor, walked by Up/Down: the
    /// ring WRAPS — a step past either edge lands on the opposite
    /// end (`rem_euclid` over the catalog's length, so a held key
    /// keeps circling) — and THE KEYS DRAG THE VIEW: the settle law
    /// runs here, at key time, parking the window on the walked
    /// cursor (the wheel moves the content; the keys own the cursor).
    /// THE DRIFT HOP: a key arriving while the seat sits OUTSIDE the
    /// remembered view brings the ROW to the viewport — the seat
    /// re-seats onto the nearest in-view row and the step is done by
    /// the hop (the view holds; the walk resumes from the visible
    /// row). The first press on an untouched half lights row 0; an
    /// empty catalog has no cursor at all.
    pub(super) fn move_selection(&mut self, len: usize, step: isize) {
        if len == 0 {
            self.table_selected = None;
            self.settle_selection(len);
            return;
        }
        // The first press LIGHTS row 0 — the step applies only once a
        // cursor exists to move.
        let Some(selected) = self.table_selected else {
            self.table_selected = Some(0);
            self.settle_selection(len);
            return;
        };
        // THE DRIFT HOP before the step: the row comes to the
        // viewport, the scroll never rewinds.
        if let Some(target) = hop_target(self.table_scroll, self.table_budget, len, selected) {
            self.table_selected = Some(target);
            return;
        }
        self.table_selected = Some((selected as isize + step).rem_euclid(len as isize) as usize);
        self.settle_selection(len);
    }

    /// THE KEYS' VIEW SETTLE — the shared law at key time, the drag's
    /// one seat on the table (the render clamps only: a drag there
    /// would fight the wheel every frame). The budget is the
    /// REMEMBERED data height — written by the render sites each
    /// frame (the diary's `view` precedent; a no-render-yet zero
    /// parks the offset at the top — the honest pre-frame park).
    pub(super) fn settle_selection(&mut self, len: usize) {
        let mut scroll = self.table_scroll;
        settle_view(&mut scroll, self.table_budget, len, self.table_selected);
        self.table_scroll = scroll;
    }

    /// THE SIDEBAR'S SEAT WALK: the house's wrapping ring over the
    /// column's rows — `<no filter>` included — a step past either
    /// end landing on the opposite row, a held key keeps circling.
    /// The filter follows the seat (the seat IS the filter). THE KEYS
    /// DRAG THE VIEW: the settle law parks the column's window on the
    /// walked seat, the budget remembered in `sidebar_area` (the
    /// float row and the rule are chrome — the body's budget is the
    /// height minus both). THE DRIFT HOP: a key arriving while the
    /// seat sits outside the column's view brings the ROW to the
    /// viewport — the seat re-seats onto the nearest in-view row, the
    /// view holds.
    pub(super) fn move_seat(&mut self, step: isize) {
        let rows = self.categories.len() + 1;
        let budget = (self.sidebar_area.height as usize).saturating_sub(2);
        if let Some(target) = hop_target(self.sidebar_scroll, budget, rows, self.seat) {
            self.seat = target;
            return;
        }
        self.seat = (self.seat as isize + step).rem_euclid(rows as isize) as usize;
        let mut scroll = self.sidebar_scroll;
        settle_view(&mut scroll, budget, rows, Some(self.seat));
        self.sidebar_scroll = scroll;
    }

    /// The seated category — `None` at `<no filter>` (seat 0) or past
    /// a shrunken catalog (the render clamps the seat; the keys can
    /// run between renders, so the read clamps too).
    pub(super) fn seated_category(&self) -> Option<&crate::entity::CategoryName> {
        let seat = self.seat.min(self.categories.len());
        if seat == 0 {
            None
        } else {
            Some(&self.categories[seat - 1].name)
        }
    }

    /// THE FILTER'S SET: the seated category's members — `None`
    /// selects everything (`<no filter>`, the unfiltered law
    /// bit-for-bit). The tree's and the table's one filter voice.
    pub(super) fn filter_set(&self) -> Option<std::collections::BTreeSet<ProcessName>> {
        let seat = self.seat.min(self.categories.len());
        (seat > 0).then(|| self.categories[seat - 1].members.iter().cloned().collect())
    }

    /// THE APPLY'S REFRESH: the fresh wire replaces the catalog — and
    /// a refresh that REMOVES the seated category resets the filter
    /// to `<no filter>` (a stale seat on a vanished category is the
    /// invisible-filter trap, the shrink law's spirit); a seat the
    /// fresh registry still holds keeps its row (by NAME — the
    /// resolved order may shuffle).
    pub(super) fn apply_categories(&mut self, fresh: Vec<crate::wire::CategorySummary>) {
        let seated = self.seated_category().cloned();
        self.categories = fresh;
        if let Some(name) = seated
            && !self.categories.iter().any(|category| category.name == name)
        {
            self.seat = 0;
        }
    }

    /// The retirement: a dark daemon's stream becomes a future that
    /// never completes — the arm quiets, the last frame stays on the
    /// glass (the lifecycle stream's own discipline).
    pub(super) fn retire(&mut self) {
        self.stats = Box::pin(tokio_stream::pending());
    }
    /// One pass's arms: the stats stream's next frame and the beat —
    /// none a constant tick. Undecodable frames are warned and
    /// skipped INSIDE the wake (a lying frame never wakes the loop);
    /// a transport death or a stream end comes back as
    /// [`DashboardWake::Ended`].
    pub(super) async fn wait(&mut self) -> DashboardWake {
        let stats = async {
            loop {
                match self.stats.next().await {
                    Some(Ok(event)) => match serde_json::from_str::<StatsFrame>(&event.data) {
                        Ok(frame) => return DashboardWake::Frame(frame),
                        Err(err) => tracing::warn!(
                            target: LOG_TARGET,
                            "a stats frame lied about the wire: {err}"
                        ),
                    },
                    Some(Err(err)) => {
                        tracing::warn!(target: LOG_TARGET, "the stats stream failed: {err}");
                        return DashboardWake::Ended;
                    }
                    None => {
                        tracing::warn!(
                            target: LOG_TARGET,
                            "stream to /sse/stats ended — the daemon shut down"
                        );
                        return DashboardWake::Ended;
                    }
                }
            }
        };
        let beat_at = self.beat_at;
        let beat = async {
            match beat_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending::<()>().await,
            }
            DashboardWake::Beat
        };
        let throb_at = self.throb_at;
        let throb = async {
            match throb_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending::<()>().await,
            }
            DashboardWake::Throb
        };
        let ripple_at = self.ripple_at;
        let ripple = async {
            match ripple_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending::<()>().await,
            }
            DashboardWake::Ripple
        };
        let leaver_at = self.leaver_at;
        let leaver = async {
            match leaver_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending::<()>().await,
            }
            DashboardWake::Leaver
        };
        tokio::select! {
            wake = stats => wake,
            wake = beat => wake,
            wake = throb => wake,
            wake = ripple => wake,
            wake = leaver => wake,
        }
    }
}

/// The dashboard beat's rule: the nearest [`status::next_uptime_step_ms`]
/// boundary among every attempt that RENDERS an uptime — alive and
/// degraded alike (the table's column speaks both, where the monitor's
/// strip beat waits only on the alive; the dashboard's rule is the
/// honest one for its own surface). `None` when nothing is live: the
/// beat goes silent entirely — no timer wakeups.
pub(super) fn dashboard_beat_after(summaries: &[ProcessSummary]) -> Option<Duration> {
    summaries
        .iter()
        .filter_map(|summary| summary.uptime_ms)
        .map(|ms| Duration::from_millis(crate::cli::status::next_uptime_step_ms(ms)))
        .min()
}

/// The beat's absolute deadline — [`dashboard_beat_after`] measured
/// from now.
pub(super) fn dashboard_beat_deadline(
    summaries: &[ProcessSummary],
) -> Option<tokio::time::Instant> {
    dashboard_beat_after(summaries).map(|delay| tokio::time::Instant::now() + delay)
}

/// The throb's arming rule, shared by every pulsing surface — the
/// dashboard's tree rows, the procs dropdown's rows, the horde
/// summary's in-flight bucket, and the horde summary's background
/// bucket: armed exactly while any summary is
/// in-flight — a summoning/rising/restarting/swapping/dying process
/// holds the stage, its row throbbing `○`↔`◉` one pulse per
/// [`super::progress::THROB_STEP`] — OR the operations registry
/// holds a background task (the summary line's pending-bucket's own
/// voice: the daemon working under a settled world keeps the pulse
/// walking — the feed's count rides in beside the stage law, and the
/// pulse never owes its walk to a summary that is not itself moving).
/// `None` when the world is settled AND the registry is empty: the
/// pulse goes silent entirely — no timer wakeups (the stored-
/// deadline discipline; the dialog throb's own law, transplanted).
pub(super) fn throb_deadline(
    summaries: &[ProcessSummary],
    background: usize,
) -> Option<tokio::time::Instant> {
    (background > 0 || summaries.iter().any(|summary| summary.state.is_in_flight()))
        .then(|| tokio::time::Instant::now() + super::progress::THROB_STEP)
}

/// The feed's conclusion frame → the throbber's verdict: `Success`
/// speaks success, `Failure` failure, anything else is no verdict at
/// all (a frame that is somehow no terminal freezes nothing — the
/// forgotten id's own law, one rule for both callers).
pub(super) fn outcome_of(frame: &crate::wire::WalkProgress) -> Option<crate::cli::throb::Outcome> {
    match frame {
        crate::wire::WalkProgress::Success(_) => Some(crate::cli::throb::Outcome::Succeeded),
        crate::wire::WalkProgress::Failure { .. } => Some(crate::cli::throb::Outcome::Failed),
        _ => None,
    }
}

/// THE THROB'S RE-ARM from fresh truth: the ACTIVE driver's pulse
/// deadline re-derived — a walk holding the stage in flight or the
/// registry holding a background task keeps the pulse armed, a
/// settled world with an empty registry disarming it (the stage law
/// and the registry's background voice in one derivation, so every
/// transition site speaks one rule). The throb rides the STAGE, not
/// the dropdown: the horde line's busy bucket pulses whenever
/// in-flight work holds the stage (the dropdown's own rows pulse
/// under the same arm). A live progress dialog's pulse is its walk's
/// own (armed at the rise, advanced by its pulses) — a transition
/// must not touch it (the monitor's exception; the dashboard's
/// re-arm is the stage's own law). THE GOODBYE PAGE the second
/// exception: while it stands a settled world disarms nothing — its
/// own pulse is the carousel's third tenant, and the driver's
/// throb is no transition site's to stomp mid-drain. The BEAT is
/// the callers' own: the lifecycle arm re-arms it from the
/// summaries, the operations arm has no summary news.
pub(super) fn rearm_throb(
    monitor_driver: &mut MonitorDriver,
    dashboard_driver: &mut DashboardDriver,
    summaries: &[ProcessSummary],
    state: &Session,
) {
    if state.shutdown.is_some() {
        return;
    }
    match state.active {
        Tab::Monitor => {
            if !matches!(state.modal, Some(Kind::Progress(_))) {
                monitor_driver.throb_at = throb_deadline(summaries, state.background());
            }
        }
        Tab::Dashboard => {
            dashboard_driver.throb_at = throb_deadline(summaries, state.background());
        }
        // THE LOG PAGE OWNS NO STAGE: no driver, no summaries — the
        // throb is the other pages' alone.
        Tab::Logs => {}
        // THE SETTING PAGE OWNS NO STAGE either: no driver, no
        // summaries.
        Tab::Setting => {}
    }
}

/// The table view's viewport arithmetic — the clamp (and, with a
/// cursor, the settle law whole), shared by the full half
/// (`dashboard::render_table_half`) and the bare tabular body
/// (`super::bare`). THE RENDER PASSES NO CURSOR (item 109): it runs
/// the CLAMP ONLY — a shrink or a shortened catalog can never leave
/// the view stranded past the last row (the render is the one site
/// that always runs) — while the cursor's drag lives at key time
/// ([`DashboardDriver::settle_selection`]; a drag here would fight
/// the wheel every frame). The key sites pass `Some(cursor)` and
/// speak the whole law. The widget's header spends the first row of
/// the given height — the data budget is the rest. A zero budget (a
/// one-row glass) parks the offset at the top.
pub(super) fn settle_table_view(
    scroll: &mut usize,
    body_height: u16,
    len: usize,
    selected: Option<usize>,
) {
    settle_view(
        scroll,
        (body_height as usize).saturating_sub(1),
        len,
        selected,
    );
}

/// The cursor's air at the window's edges: the OPTIMISTIC MARGIN —
/// the seated row keeps this many rows of company below (and asks
/// this many above) instead of riding the bare edge. The margin
/// lives MID-LIST: at the ends the drag's answer clamps to the
/// ceiling `len − budget` (as the floor clamps at 0), so the last
/// rows park flush on the edge — no empty air beyond the catalog.
pub(super) const EDGE_MARGIN: usize = 2;

/// THE SHARED SETTLE LAW — the one viewport arithmetic every seated
/// window speaks: [`settle_table_view`]'s clamp, then the cursor's
/// drag with a margin. THE RENDER CLAMPS ONLY (item 109: the wheel
/// moves the content, the keys own the cursor — callers pass
/// `None` for the cursor and the law answers the clamp alone, so a
/// shrink can never strand the view past the last row); the KEY
/// sites pass the cursor and speak the law whole. Then THE
/// FITS-WHOLE GUARD: a catalog that fits the window never scrolls —
/// the clamp has already parked the offset at 0, and the margin is
/// moot (the last option always sits within the margin of the
/// bottom edge; without the guard the drag would shove rows off the
/// top of a glass that never needed to scroll). Then the margin
/// drag: the cursor nearer the top edge than the margin pulls the
/// window down to its seat (floor 0), the cursor within the margin
/// of the bottom edge pushes the window up until the seat parks
/// `margin` rows above it — THE ANSWER CLAMPED TO THE CEILING
/// `len − budget`, exactly as the floor clamps at 0, so the ends
/// are FLUSH: the last rows walk down to the bottom edge instead of
/// scrolling empty air, the first rows walking up to the top edge
/// (no empty rows at either end). THE GUARD: the margin lives only
/// while the fixed point does — `budget ≥ 2·margin + 1` (a dragged
/// seat must quiet both edges, or the top and bottom drags fight
/// across frames) — so the working margin is [`EDGE_MARGIN`] capped
/// at `(budget − 1) / 2`: full air from budget 5, and tiny glasses
/// degrade toward the edge-tight law one rung at a time, never
/// flip-flopping. A zero margin IS the old ensure-visible law
/// bit-for-bit. A zero budget (a one-row glass) parks the offset at
/// the top. Callers own the budget's arithmetic (each face's own
/// chrome); the window the law returns speaks one truth for the
/// table half, the bare tabular, the sidebar's seat, and the
/// choosers' paint and hit-test alike.
pub(super) fn settle_view(scroll: &mut usize, budget: usize, len: usize, cursor: Option<usize>) {
    if budget == 0 {
        *scroll = 0;
        return;
    }
    *scroll = (*scroll).min(len.saturating_sub(budget));
    if len <= budget {
        // THE FITS-WHOLE GUARD: the whole catalog is in the window —
        // the clamp has already parked the offset at 0, and the
        // margin is moot when there is nothing to scroll. (Without
        // it the bottom drag fires on a fitting list's last row —
        // the last option ALWAYS sits within the margin of the
        // bottom edge — shoving rows off the top of a glass that
        // never needed to scroll.)
        return;
    }
    let Some(cursor) = cursor else {
        return;
    };
    let margin = EDGE_MARGIN.min((budget - 1) / 2);
    if cursor < *scroll + margin {
        *scroll = cursor.saturating_sub(margin);
    } else if cursor + margin >= *scroll + budget {
        // THE CEILING: the drag's answer clamps to the window's
        // ceiling exactly as the floor clamps at 0 — on the last
        // rows the cursor walks DOWN to the bottom edge, never past
        // the last row into empty air.
        *scroll = (cursor + margin + 1 - budget).min(len.saturating_sub(budget));
    }
}

/// THE DRIFT HOP'S TARGET — "the row comes to you" (the operator's
/// catch on 109's rescue): a key arriving while the cursor sits
/// OUTSIDE the view re-seats the cursor onto the in-view row nearest
/// its side — the margin's air included — and the VIEW NEVER MOVES
/// (the wheel's free look holds; the old rescue rewound the whole
/// scroll to where it began). `None`: the cursor is in view, or
/// there is no view yet (budget 0 — the honest pre-frame park) — no
/// hop owed, the caller steps and settles as ever. The offset reads
/// through the law's own clamp first, so an over-scrolled window
/// answers the truth the next paint will speak. Pure.
pub(super) fn hop_target(scroll: usize, budget: usize, len: usize, cursor: usize) -> Option<usize> {
    if budget == 0 || len == 0 {
        return None;
    }
    let mut offset = scroll;
    settle_view(&mut offset, budget, len, None);
    if cursor >= offset && cursor < offset + budget {
        return None;
    }
    let margin = EDGE_MARGIN.min((budget - 1) / 2);
    Some(if cursor < offset {
        (offset + margin).min(offset + budget - 1).min(len - 1)
    } else {
        (offset + budget - 1)
            .saturating_sub(margin)
            .max(offset)
            .min(len - 1)
    })
}

#[cfg(test)]
mod tests;
