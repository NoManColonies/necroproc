//! The screen drivers: each landing screen owns its loop arms in one
//! long-lived struct, and the loop selects over ONLY the active
//! screen's arms — a hidden page's tick computation is never
//! invoked; not skipped, UNPOLLED. The [`MonitorDriver`] carries
//! exactly the monitor arms that were the loop's own (the ring's
//! redraw wake, the uptime beat, the progress dialog's throb); the
//! [`DashboardDriver`] carries the stats stream and the dashboard's
//! own uptime beat (the table's uptime column). Both follow the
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
use super::session::Session;

/// Which landing screen is up. The no-flag landing is the dashboard;
/// `--process` keeps today's aimed landing (tab 2 active).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Dashboard,
    Monitor,
}

/// Which dashboard surface owns Up/Down. Focus starts at the tree and
/// cycles with the dashboard's own Tab — Tree → Table → Categories →
/// Tree where the sidebar renders (the width gate's truth; below it
/// the cycle degrades to today's two-stop Tree ⇄ Table, the
/// Categories stop being an invisible column); the wheel ignores it —
/// the wheel always scrolls the surface under the cursor.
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
    /// Fresh content in a parser or the ring (the tee's channel
    /// bumped — bursts coalesce).
    Redraw,
    /// A humanized uptime next changes (the beat).
    Beat,
    /// The progress dialog's throbber pulse.
    Throb,
    /// The swap's frame beat — one notch of the panel dissolve's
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
}

/// The MONITOR screen's driver: the ring redraw wake, the uptime
/// beat, the dialog throb — exactly today's arms, moved behind one
/// struct.
pub(super) struct MonitorDriver {
    /// The tee's redraw watch (fresh log lines and fed parser bytes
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
    /// The swap dissolve's frame beat: armed after each draw while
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
    /// Each half's scroll offset, clamped at render (the scroll math
    /// settles inside the render, the one site that always runs).
    pub(super) tree_scroll: usize,
    pub(super) table_scroll: usize,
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
            tree_scroll: 0,
            table_scroll: 0,
            sidebar_scroll: 0,
            categories,
            seat: 0,
            table_selected: None,
            hover: None,
            sidebar_hover: None,
            title_hover: None,
            focus: Half::Table,
            tree_area: Rect::default(),
            table_area: Rect::default(),
            sidebar_area: Rect::default(),
            table_bare: false,
        }
    }

    /// ACTIVATION — the same fresh-derivation rule as the monitor's,
    /// with the dashboard's own beat and throb rules. Every other
    /// field is deliberately untouched: scrolls, focus, the stored
    /// latest frame, and the throb counter (a phase, not a view
    /// state) persist the round-trip.
    pub(super) fn activate(&mut self, summaries: &[ProcessSummary], background: usize) {
        self.beat_at = dashboard_beat_deadline(summaries);
        self.throb_at = throb_deadline(summaries, background);
    }

    /// The table half's selection cursor, walked by Up/Down: the
    /// ring WRAPS — a step past either edge lands on the opposite
    /// end (`rem_euclid` over the catalog's length, so a held key
    /// keeps circling) — and the view follows at the render (the
    /// ensure-visible seat). The first press on an untouched half
    /// lights row 0; an empty catalog has no cursor at all.
    pub(super) fn move_selection(&mut self, len: usize, step: isize) {
        if len == 0 {
            self.table_selected = None;
            return;
        }
        // The first press LIGHTS row 0 — the step applies only once a
        // cursor exists to move.
        let Some(selected) = self.table_selected else {
            self.table_selected = Some(0);
            return;
        };
        self.table_selected = Some((selected as isize + step).rem_euclid(len as isize) as usize);
    }

    /// THE SIDEBAR'S SEAT WALK: the house's wrapping ring over the
    /// column's rows — `<no filter>` included — a step past either
    /// end landing on the opposite row, a held key keeps circling.
    /// The filter follows the seat (the seat IS the filter).
    pub(super) fn move_seat(&mut self, step: isize) {
        let rows = self.categories.len() + 1;
        self.seat = (self.seat as isize + step).rem_euclid(rows as isize) as usize;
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
        tokio::select! {
            wake = stats => wake,
            wake = beat => wake,
            wake = throb => wake,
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
/// re-arm is the stage's own law). The BEAT is the callers' own: the
/// lifecycle arm re-arms it from the summaries, the operations arm
/// has no summary news.
pub(super) fn rearm_throb(
    monitor_driver: &mut MonitorDriver,
    dashboard_driver: &mut DashboardDriver,
    summaries: &[ProcessSummary],
    state: &Session,
) {
    match state.active {
        Tab::Monitor => {
            if !matches!(state.modal, Some(Kind::Progress(_))) {
                monitor_driver.throb_at = throb_deadline(summaries, state.background());
            }
        }
        Tab::Dashboard => {
            dashboard_driver.throb_at = throb_deadline(summaries, state.background());
        }
    }
}

/// The table view's viewport arithmetic — the clamp and the
/// selection's seat in one pass, the render-side twin of
/// [`DashboardDriver::move_selection`]'s walk, shared by the full
/// half (`dashboard::render_table_half`) and the bare tabular body
/// (`super::bare`): the offset settles against the catalog (a shrink
/// or a shortened catalog can never leave the view stranded past the
/// last row — the render is the one site that always runs), then the
/// cursor drags the window just enough to bring its row back (the
/// ensure-visible law; the clamp still caps the top, so the seat
/// never over-slides). The widget's header spends the first row of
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
/// this many above) instead of riding the bare edge.
pub(super) const EDGE_MARGIN: usize = 2;

/// THE SHARED SETTLE LAW — the one viewport arithmetic every seated
/// window speaks: [`settle_table_view`]'s clamp, then the cursor's
/// drag with a margin. The clamp stands first (a shrink can never
/// strand the view past the last row), then the margin drag: the
/// cursor nearer the top edge than the margin pulls the window down
/// to its seat (floor 0), the cursor within the margin of the bottom
/// edge pushes the window up until the seat parks `margin` rows above
/// it — rows scrolling underneath, blanks where the catalog ends.
/// THE GUARD: the margin lives only while the fixed point does —
/// `budget ≥ 2·margin + 1` (a dragged seat must quiet both edges, or
/// the top and bottom drags fight across frames) — so the working
/// margin is [`EDGE_MARGIN`] capped at `(budget − 1) / 2`: full air
/// from budget 5, and tiny glasses degrade toward the edge-tight law
/// one rung at a time, never flip-flopping. A zero margin IS the old
/// ensure-visible law bit-for-bit. A zero budget (a one-row glass)
/// parks the offset at the top. Callers own the budget's arithmetic
/// (each face's own chrome); the window the law returns speaks one
/// truth for the table half, the bare tabular, the sidebar's seat,
/// and the choosers' paint and hit-test alike.
pub(super) fn settle_view(scroll: &mut usize, budget: usize, len: usize, cursor: Option<usize>) {
    if budget == 0 {
        *scroll = 0;
        return;
    }
    *scroll = (*scroll).min(len.saturating_sub(budget));
    let Some(cursor) = cursor else {
        return;
    };
    let margin = EDGE_MARGIN.min((budget - 1) / 2);
    if cursor < *scroll + margin {
        *scroll = cursor.saturating_sub(margin);
    } else if cursor + margin >= *scroll + budget {
        *scroll = cursor + margin + 1 - budget;
    }
}

#[cfg(test)]
mod tests {
    use std::pin::Pin;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;
    use std::task::Context;
    use std::task::Poll;

    use futures_core::Stream;
    use tokio::sync::watch;

    use crate::entity::ProcessName;
    use crate::entity::State;
    use crate::error::client::ClientError;
    use crate::rpc::sse::SseEvent;
    use crate::wire::ProcessStats;
    use crate::wire::ProcessSummary;

    use super::DashboardDriver;
    use super::DashboardWake;
    use super::MonitorDriver;
    use super::MonitorWake;

    fn summary(name: &str, state: State, uptime_ms: Option<u64>) -> ProcessSummary {
        ProcessSummary {
            name: ProcessName::new(name),
            state,
            health: crate::entity::Health::None,
            geometry: crate::wire::ScreenGeometry {
                rows: 24,
                cols: 80,
                scrollback: 1000,
            },
            pid: None,
            uptime_ms,
            restarts: 0,
            last_death: None,
            pinned: false,
            active_preset: None,
            default_pin_preset: crate::entity::PresetName::new("default"),
            default_dep_preset: crate::entity::PresetName::new("default"),
            presets: vec![crate::entity::PresetName::new("default")],
            depends_on: Vec::new(),
            cwd: None,
        }
    }

    /// A stream that counts its polls — the unpolled arm's witness.
    #[derive(Clone)]
    struct ProbeStream(Arc<AtomicUsize>);

    impl ProbeStream {
        fn new() -> (Self, Self) {
            let counter = Arc::new(AtomicUsize::new(0));
            (Self(Arc::clone(&counter)), Self(counter))
        }

        fn polls(&self) -> usize {
            self.0.load(Ordering::SeqCst)
        }
    }

    impl Stream for ProbeStream {
        type Item = Result<SseEvent, ClientError>;

        fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Poll::Pending
        }
    }

    fn stats_row(name: &str) -> ProcessStats {
        ProcessStats {
            name: ProcessName::new(name),
            pid: 42,
            cpu_percent: 1.5,
            memory_bytes: 1024,
            disk_read_bytes: 0,
            disk_written_bytes: 0,
        }
    }

    /// ACTIVATION derives the deadlines fresh: a driver standing at
    /// the idle-world silence arms its beat the moment an alive
    /// summary arrives, and a stale deadline is replaced, not kept.
    #[test]
    fn activation_derives_the_beat_fresh() {
        let (tx, rx) = watch::channel(0u64);
        let mut monitor = MonitorDriver::new(rx, &[], 0);
        assert_eq!(monitor.beat_at, None, "an idle world owes no beat");

        let alive = [summary("api", State::Alive, Some(0))];
        monitor.activate(&alive, 0);
        assert!(monitor.beat_at.is_some(), "the fresh truth arms the beat");

        let mut dashboard =
            DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
        assert_eq!(dashboard.beat_at, None);
        dashboard.activate(&alive, 0);
        assert!(dashboard.beat_at.is_some());
        let _ = tx;
    }

    /// THE ROUND-TRIP LOSES NOTHING: activation re-derives the beat
    /// and nothing else — the stored latest frame, the scroll offsets
    /// and the half focus persist untouched.
    #[test]
    fn activation_keeps_the_dashboard_state() {
        let mut dashboard = DashboardDriver::new(
            Box::pin(tokio_stream::pending()),
            &[summary("api", State::Alive, Some(0))],
            0,
            Vec::new(),
        );
        dashboard.latest.processes.push(stats_row("api"));
        dashboard.latest.sampled_at_ms = 7;
        dashboard.tree_scroll = 3;
        dashboard.table_scroll = 5;
        dashboard.focus = super::Half::Table;

        dashboard.activate(&[], 0);

        assert_eq!(dashboard.latest.sampled_at_ms, 7);
        assert_eq!(dashboard.latest.processes.len(), 1);
        assert_eq!(dashboard.tree_scroll, 3);
        assert_eq!(dashboard.table_scroll, 5);
        assert_eq!(dashboard.focus, super::Half::Table);
    }

    /// THE TREE THROB'S RULE: armed exactly while a process is in
    /// flight — a rising row holds the stage; the settled world owes
    /// no pulse. ACTIVATION derives the deadline fresh, like the
    /// beat's.
    #[test]
    fn the_tree_throb_counts_only_in_flight_work() {
        let rising = summary("api", State::Rising, None);
        let alive = summary("pg", State::Alive, Some(0));
        let corpse = summary(
            "corpse",
            State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
            None,
        );

        assert!(
            super::throb_deadline(std::slice::from_ref(&rising), 0).is_some(),
            "the rising row holds the stage"
        );
        assert_eq!(
            super::throb_deadline(&[alive.clone(), corpse], 0),
            None,
            "the settled world owes no pulse"
        );

        // The driver raised in a settled world stands disarmed; the
        // fresh truth of an in-flight summary arms it.
        let mut dashboard =
            DashboardDriver::new(Box::pin(tokio_stream::pending()), &[alive], 0, Vec::new());
        assert_eq!(dashboard.throb_at, None);
        assert_eq!(dashboard.throb_tick, 0, "the counter starts at rest");
        dashboard.activate(std::slice::from_ref(&rising), 0);
        assert!(dashboard.throb_at.is_some());
    }

    /// THE BACKGROUND THROB'S RULE: the registry holding a task arms
    /// the pulse on its OWN voice — a settled world (no summary in
    /// flight) still walks while the daemon works; the empty registry
    /// leaves the rule exactly as it stood (the stage alone decides).
    /// And the driver raised against a counting registry arms from
    /// the seed.
    #[test]
    fn the_background_throb_counts_the_registry() {
        let settled = summary("api", State::Alive, Some(0));

        assert!(
            super::throb_deadline(std::slice::from_ref(&settled), 1).is_some(),
            "one background task pulses a settled world"
        );
        assert!(
            super::throb_deadline(&[], 3).is_some(),
            "a counting registry alone arms the pulse"
        );
        assert_eq!(
            super::throb_deadline(&[], 0),
            None,
            "the empty registry adds no voice"
        );

        // The raise and the activation derive from the seed: a
        // registry already holding tasks (the feed's snapshot landed
        // before the boot truth was read) keeps the pulse armed from
        // frame one.
        let mut dashboard =
            DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 2, Vec::new());
        assert!(
            dashboard.throb_at.is_some(),
            "the seed arms the raise's pulse"
        );
        dashboard.activate(&[settled], 0);
        assert_eq!(
            dashboard.throb_at, None,
            "the empty registry settles the pulse back"
        );
    }

    /// THE HIDDEN SIDE'S ARMS STAND UNPOLLED: the monitor's wait
    /// returns on its own trigger while the dashboard's stats stream
    /// is never touched — not skipped, unpolled.
    #[tokio::test]
    async fn the_monitor_wake_polls_no_dashboard_arm() {
        let (tx, rx) = watch::channel(1u64);
        let (probe, witness) = ProbeStream::new();
        let mut monitor = MonitorDriver::new(rx, &[], 0);
        let mut dashboard = DashboardDriver::new(Box::pin(probe), &[], 0, Vec::new());

        // The bump: a fresh receiver has already seen the channel's
        // boot value, so `changed()` answers the NEXT send — exactly
        // the tee's discipline. Without it the wake waits forever.
        tx.send(2).expect("the tee bumps");
        let wake = monitor.wait().await;
        assert_eq!(wake, MonitorWake::Redraw, "the armed watch fires first");
        assert_eq!(witness.polls(), 0, "the hidden stream stood unpolled");
        let _ = &mut dashboard;
    }

    /// And the mirror: the dashboard's wait answers with a decoded
    /// frame (the transport delivering full SSE events) while the
    /// monitor's arms are simply not IN the future — the structure is
    /// the guarantee; the frame's decode is the proof the arm works.
    /// A lying frame is warned and skipped INSIDE the wake, and the
    /// stream's end surfaces as the retirement.
    #[tokio::test]
    async fn the_dashboard_wake_decodes_a_frame_and_skips_a_lying_one() {
        // The SSE wire shape, exactly as the daemon writes it — a
        // good frame, then one the wire lies with (undecodable), then
        // the end.
        let frame_stream = tokio_stream::iter(vec![
            Ok::<SseEvent, ClientError>(SseEvent {
                name: String::from("stats"),
                data: String::from(
                    r#"{"sampled_at_ms":11,"processes":[{"name":"api","pid":42,"cpu_percent":1.5,"memory_bytes":1024,"disk_read_bytes":0,"disk_written_bytes":0}]}"#,
                ),
            }),
            Ok(SseEvent {
                name: String::from("stats"),
                data: String::from("{not json"),
            }),
        ]);
        let mut dashboard = DashboardDriver::new(Box::pin(frame_stream), &[], 0, Vec::new());

        let wake = dashboard.wait().await;
        let DashboardWake::Frame(frame) = wake else {
            panic!("expected a frame, got {wake:?}");
        };
        assert_eq!(frame.sampled_at_ms, 11);
        assert_eq!(frame.processes.len(), 1);

        let wake = dashboard.wait().await;
        assert!(
            matches!(wake, DashboardWake::Ended),
            "end of stream retires: {wake:?}"
        );
    }

    /// The dashboard beat's rule: every attempt that renders an
    /// uptime — alive AND degraded — counts; the rested, the dead and
    /// the never-summoned do not, and a world without live attempts
    /// owes no beat at all.
    #[test]
    fn the_dashboard_beat_counts_every_live_attempt() {
        let alive = summary("api", State::Alive, Some(30_000));
        let degraded = summary(
            "pg",
            State::Degraded(crate::entity::DegradedReason::Check),
            Some(90_000),
        );
        let corpse = summary(
            "corpse",
            State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
            None,
        );
        let rested = summary("rested", State::Banished, None);
        let never = summary("never", State::Idle, None);

        // The alive child: `up 30s` flips every second below the
        // minute — one second to the next change. The degraded's
        // `up 1m` holds a whole minute — thirty seconds to `up 2m`.
        // The nearest of the two RENDERS, so the beat exists.
        let both = super::dashboard_beat_after(&[alive.clone(), degraded]);
        assert!(both.is_some(), "degraded renders an uptime: {both:?}");

        // Only alive, half a minute in: the next change is
        // `up 31s`, one second away.
        assert_eq!(
            super::dashboard_beat_after(&[alive]),
            Some(std::time::Duration::from_secs(1)),
        );

        // No live attempt anywhere: the beat is silent.
        let quiet = super::dashboard_beat_after(&[corpse, rested, never]);
        assert_eq!(quiet, None, "the rested and dead owe no beat");
    }

    /// THE TABLE'S SELECTION WALK: the first press lights row 0 (the
    /// step applies only once a cursor exists), both edges WRAP —
    /// the ring turns over the catalog — and an empty catalog has no
    /// cursor at all.
    #[test]
    fn the_selection_walks_the_ring_and_lights_on_first_press() {
        let mut dashboard =
            DashboardDriver::new(Box::pin(tokio_stream::pending()), &[], 0, Vec::new());
        assert_eq!(dashboard.table_selected, None, "an untouched half is dark");

        dashboard.move_selection(3, 1);
        assert_eq!(
            dashboard.table_selected,
            Some(0),
            "the first press lights row 0"
        );
        dashboard.move_selection(3, 1);
        dashboard.move_selection(3, 1);
        assert_eq!(dashboard.table_selected, Some(2));
        dashboard.move_selection(3, 1);
        assert_eq!(
            dashboard.table_selected,
            Some(0),
            "the bottom wraps to the top"
        );
        dashboard.move_selection(3, -1);
        assert_eq!(
            dashboard.table_selected,
            Some(2),
            "the top wraps back to the bottom"
        );

        dashboard.move_selection(0, 1);
        assert_eq!(
            dashboard.table_selected, None,
            "an empty catalog has no cursor"
        );
    }
}
