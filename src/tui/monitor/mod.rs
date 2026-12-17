//! The monitor: the read-only view of one chosen process —
//! its screen (a client-side `vt100::Parser` fed by the process's
//! output stream — the client's two faces, [`crate::rpc::output`],
//! rendered by tui-term through [`super::term::PaneScreen`]) and its
//! live state (the `/sse/events` lifecycle + the humanize-boundary
//! `/processes` beat, spoken through the status vocabulary). The
//! controls' aim: switching (the instant re-render from a
//! warm parser) and the pin/unpin verbs as ready futures the loop
//! runs outside its arms — plus the restart verb (`r`)
//! — and honors the persistence rule on the pane: the daemon's screen
//! is NEVER reset across attempts (the separators mark the
//! boundaries in a continuous history), so the client parser mirrors
//! it — a client that wiped its grid at every separator would desync
//! from the snapshot replays and the same-history scrollback the
//! server holds.
//!
//! The law this module exists for (the mirror law's warm side): at
//! startup the TUI subscribes to
//! EVERY configured process at once, started or not, one stream each,
//! each feeding its own parser — so a later monitor switch
//! re-renders from an already-warm parser instead of waiting on a new
//! connection. The daemon's screens exist from t=0 (eager
//! allocation), so every subscription is valid immediately.
//!
//! The chosen process is the first of the server's list (sorted by
//! name) unless `--process` named one or the dropdown switched. The
//! geometry comes from `GET /screen` (the wire law: the daemon owns
//! the numbers; the wire is how clients learn them) because a snapshot
//! replay is only faithful into an equal-sized parser.
//!
//! Tasks hold [`Client`] clones and never hold a parser lock across an
//! await — bytes are fed under a per-event lock, the draw and the wheel
//! take the same lock per frame. Stream ends speak the lore line
//! into the ring: the daemon went dark, and the pane keeps the last
//! truth.

mod render;
mod stream;
pub(crate) mod swap;

pub(crate) use render::bottom_border;
pub(crate) use render::process_hints;
pub(super) use render::rule_style;
pub(crate) use render::scroll_word;
pub(crate) use render::scrolled;
pub(crate) use render::state_style;
pub(crate) use render::top_border;
pub(crate) use render::truncate_spans;
pub(crate) use stream::Settled;

use render::horde_spans;
use render::scroll_parser;
use render::strip;
use stream::CategoriesCall;
use stream::ConfigApplyCall;
use stream::ConfigDiscardCall;
use stream::ConfigRescanCall;
use stream::StreamCall;
use stream::UnpinCall;
use stream::detach_at_validated;
use stream::subscription;

use std::collections::HashMap;
use std::num::NonZeroU16;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use ratatui::style::Modifier;
use ratatui::style::Style;
use ratatui::text::Span;
use tokio::sync::watch;
use vt100::Parser;

use super::LOG_TARGET;
use super::freeze;
use crate::cli::glyphs::Glyphs;
use crate::cli::status;
use crate::entity::CategoryName;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::error::tui;
use crate::rpc::Client;
use crate::rpc::sse::SseStream;
use crate::util::logging::RingTee;
use crate::wire::ConfigPendingKind;
use crate::wire::PendingConfig;
use crate::wire::PendingConfigResponse;
use crate::wire::PinRequest;
use crate::wire::ProcessSummary;
use crate::wire::ProcessesSnapshot;
use crate::wire::ScreenGeometry;
use crate::wire::ShutdownResponse;
use crate::wire::UnpinRequest;

#[cfg(test)]
mod tests;

/// The monitor's whole world: one parser per configured process, the
/// geometry they were sized by, the summaries that name the states, and
/// the lifecycle stream the loop drains for transitions.
pub struct Monitor {
    client: Client,
    /// The glyph theme, resolved once in `main` and carried so
    /// the modals speak the same pictograms as the status tree. A
    /// `&'static` table — copying is a reference.
    pub glyphs: &'static Glyphs,
    /// Server-sorted summaries — `/processes`'s own order, so the
    /// chosen process is simply the first.
    pub summaries: Vec<ProcessSummary>,
    /// The process the pane shows (the first name, `--process`'s aim, or
    /// the dropdown's switch — `switch_to`).
    pub chosen: Option<ProcessName>,
    /// The horde line's background throbber face — the walk-throbber's
    /// own machinery (the progress dialog's rolled spinner, the
    /// crate's single throbber). One roll per APPEARANCE: the raise
    /// initializes the field, and every new background session — the
    /// registry's count rising from empty — re-rolls it before its
    /// first stroke walks ([`Monitor::roll_horde_face`], the feed
    /// arm's call). Overlapping operations share the session's face;
    /// a retirement leaves it at rest, the next appearance rolling
    /// a fresh one.
    pub horde_face: &'static crate::cli::glyphs::Spinner,
    /// The swap's sweep — the panel's one animation: the chosen
    /// process changing sweeps the old body away, rows converting top
    /// → bottom, colors washing out to the pane floor and the new
    /// body's in (the rules stay put). See [`swap`].
    pub(crate) swap: swap::SwapState,
    /// The chosen parser lives here too — every parser stays warm
    /// (the fan-out), only one renders.
    parsers: HashMap<ProcessName, Arc<Mutex<Parser>>>,
    /// The daemon-wide lifecycle stream, drained by the window loop.
    /// `None` once it ends — the daemon went dark and the arm retires.
    pub lifecycle: Option<SseStream>,
    /// The boot-time pending discovery (raise's `GET /config/pending`
    /// — the reconnector's audience): the config note's prose when a
    /// pending change PREDATES the window. `None` = nothing pending.
    /// Consumed by the loop's opening (the note rises, the gate
    /// closes).
    pub config_pending_prose: Option<String>,
    /// The aim, published: the seat conversation names its process, so
    /// the resize-seat claim ritual follows the pane —
    /// [`Monitor::switch_to`] sends, the claim task re-claims under
    /// the new name. Seeded with the boot aim (`chosen`).
    aim: watch::Sender<Option<ProcessName>>,
    /// The ring handle, kept so a config apply's ADDED rows can open
    /// subscriptions of their own (the boot fan-out's same task).
    tee: RingTee,
    /// The subscription tasks' handles — THE RETIREMENT LAW. The
    /// stream's own recovery means a task no longer ends when the
    /// server closes its body (it resyncs instead), so a released
    /// name's task is retired HERE: the handle aborts it. A name
    /// released and re-added in one apply would otherwise leave the
    /// old task feeding an orphaned parser forever.
    tasks: HashMap<ProcessName, tokio::task::JoinHandle<()>>,
}

impl Monitor {
    /// Raise the monitor: learn the geometry, learn the catalog, choose
    /// the observed process, open a subscription per process, open the
    /// lifecycle stream. Part of the window's ritual — it runs BEFORE
    /// the alternate screen, so a vanished daemon or a named-but-absent
    /// process fails on the ordinary terminal (the 15 attach rule, one
    /// name deeper).
    ///
    /// `chosen_flag` is `tui --process`: an operator's pre-aimed pane
    /// (the dropdown switches at runtime). `None` keeps
    /// the default: the first of the server's sorted list. `tee` is the
    /// ring handle whose redraw wake the subscription tasks bump — new
    /// output bytes are one of the loop's four render triggers.
    pub async fn raise(
        client: &Client,
        chosen_flag: Option<&str>,
        tee: &RingTee,
        glyphs: &'static Glyphs,
    ) -> Result<Self, tui::Error> {
        let geometry: ScreenGeometry = client.get_json("/screen").await?;
        // The receipt is worth a ring line: the window's whole story —
        // parser geometry, replay fidelity, scrollback depth — rides on
        // these numbers, and the operator should see them at open. The
        // daemon speaks a byte budget; the line beside it is what this
        // client's line-counting parser makes of it (the conversion is
        // temporary — until the client-side engine counts bytes).
        tracing::info!(
            scrollback_capacity = %crate::entity::bytes::humanize(geometry.scrollback_capacity),
            scrollback = geometry.scrollback_lines(),
            "screen {}×{}",
            geometry.rows,
            geometry.cols
        );
        let snapshot: ProcessesSnapshot = client.get_json("/processes").await?;
        let summaries = snapshot.processes;
        let chosen = pick_chosen(chosen_flag, &summaries)?;

        // THE RECONNECTOR'S DISCOVERY: a pending change that predates
        // the window opens GATED — the note is the first thing the
        // operator sees, before any other key does anything.
        let pending: PendingConfigResponse = client.get_json("/config/pending").await?;
        let config_pending_prose = match pending.pending {
            PendingConfig::None => None,
            PendingConfig::Pending { digest } => Some(Self::config_note_prose(
                ConfigPendingKind::Pending,
                &digest,
                None,
            )),
            PendingConfig::Error { message } => Some(Self::config_note_prose(
                ConfigPendingKind::Error,
                "",
                Some(&message),
            )),
        };

        // Per-process parsers, seeded from each process's OWN stored
        // geometry — mixed geometries are representable, and the boot
        // default alone no longer describes the world (the summaries
        // carry each process's truth; `/screen` unnamed only names the
        // boot default).
        let mut parsers = HashMap::new();
        for summary in &summaries {
            parsers.insert(
                summary.name.clone(),
                Arc::new(Mutex::new(fresh_parser(&summary.geometry))),
            );
        }
        let mut tasks = HashMap::new();
        for name in parsers.keys() {
            let task = subscription(
                name.clone(),
                client.clone(),
                Arc::clone(&parsers[name]),
                tee.clone(),
            );
            tasks.insert(name.clone(), tokio::spawn(task));
        }
        let lifecycle = Some(client.sse("/sse/events").await?);
        let aim = watch::channel(chosen.clone()).0;

        Ok(Self {
            client: client.clone(),
            glyphs,
            chosen,
            // The horde's walk-throbber face: the field's
            // initialization — every APPEARANCE (a session's
            // opening) re-rolls it before its first stroke, so this
            // roll is never walked.
            horde_face: crate::cli::throb::roll(glyphs.spinners),
            swap: swap::SwapState::new(),
            summaries,
            parsers,
            lifecycle,
            aim,
            tee: tee.clone(),
            config_pending_prose,
            tasks,
        })
    }

    /// The BARE raise (`necroproc tree`): the snapshot and the
    /// lifecycle stream ONLY — no `/screen` geometry, no per-process
    /// parsers, no output-stream subscriptions, no `/config/pending`
    /// discovery, no aim. The tree needs none of the pane's world; a
    /// bare client coexists with a running full TUI like every CLI
    /// verb — it touches nothing the aimed window owns. The chosen
    /// sits at `None` forever (the tree names every member itself),
    /// and the lifecycle stream is the one live wire: its transitions
    /// sync the summaries the tree renders.
    pub async fn raise_bare(
        client: &Client,
        tee: &RingTee,
        glyphs: &'static Glyphs,
    ) -> Result<Self, tui::Error> {
        let snapshot: ProcessesSnapshot = client.get_json("/processes").await?;
        let lifecycle = Some(client.sse("/sse/events").await?);
        Ok(Self {
            client: client.clone(),
            glyphs,
            chosen: None,
            // The bare window has no horde line — the face rolls
            // only to keep the field total (no feed rides here, so
            // no session ever opens to walk it).
            horde_face: crate::cli::throb::roll(glyphs.spinners),
            swap: swap::SwapState::new(),
            summaries: snapshot.processes,
            parsers: HashMap::new(),
            lifecycle,
            aim: watch::channel(None).0,
            tee: tee.clone(),
            config_pending_prose: None,
            tasks: HashMap::new(),
        })
    }

    /// THE TARGETED REFRESH: the apply's diff moved the
    /// world and the window keeps its feet. NO re-bootstrap — the
    /// summaries re-sync from the daemon (released rows gone, added
    /// rows in), the released parsers leave AND their subscription
    /// tasks are retired (the stream's recovery means a task no
    /// longer ends on the server closing its body — the handle's
    /// abort is the retirement; a name released and re-added in one
    /// apply would otherwise leave the old task feeding an orphaned
    /// parser), the added names warm a parser and a subscription of
    /// their own, and the chosen process re-aims ONLY if it was
    /// released (the boot rule: same name else first). Existing
    /// subscriptions for surviving processes stay AS IS — the
    /// server-side screens did not change.
    pub async fn refresh_world(&mut self, diff: &crate::wire::ConfigDiff) {
        let snapshot: ProcessesSnapshot = match self.client.get_json("/processes").await {
            Ok(snapshot) => snapshot,
            Err(err) => {
                tracing::warn!("the post-apply refresh could not re-sync: {err}");
                return;
            }
        };
        // RELEASED: the parsers leave, the tasks retire. (A released
        // chosen re-aims below.)
        for name in &diff.released {
            self.parsers.remove(name);
            if let Some(task) = self.tasks.remove(name) {
                task.abort();
            }
            tracing::info!("released {name} — its pane is gone");
        }
        // ADDED: fresh parser + subscription — the boot fan-out's
        // same ritual, one row at a time, the handle kept for the
        // next release.
        for name in &diff.added {
            let Some(summary) = snapshot.processes.iter().find(|row| &row.name == name) else {
                continue;
            };
            let parser = Arc::new(parking_lot::Mutex::new(fresh_parser(&summary.geometry)));
            let task = subscription(
                name.clone(),
                self.client.clone(),
                Arc::clone(&parser),
                self.tee.clone(),
            );
            self.tasks.insert(name.clone(), tokio::spawn(task));
            self.parsers.insert(name.clone(), parser);
            tracing::info!("added {name} — its pane warmed");
        }
        // The chosen re-aims ONLY if it was released (same rule as
        // boot: same name else first); the aim moves with the pane.
        let released = self
            .chosen
            .as_ref()
            .is_some_and(|chosen| diff.released.contains(chosen));
        if released {
            let former = self.chosen.clone();
            self.chosen = pick_chosen(None, &snapshot.processes).unwrap_or(None);
            self.aim.send_replace(self.chosen.clone());
            // The release's re-aim swaps the pane too — unless the
            // first of the list IS the released name (the body never
            // visibly changed; the sweep has nothing to wash).
            if self.chosen.is_some() && self.chosen != former {
                self.swap.arm();
            }
        }
        self.summaries = snapshot.processes;
    }

    /// The aim as the claim ritual reads it: a receiver seeded with
    /// the boot aim and following every [`Monitor::switch_to`] — the
    /// resize seat's conversation names its process.
    pub fn aim(&self) -> watch::Receiver<Option<ProcessName>> {
        self.aim.subscribe()
    }

    /// The daemon's truth moved for ONE process (`Resized` on the
    /// lifecycle hub) — that process's parser mirrors it, holder or
    /// not, so the pane stays faithful to a child that now stands at
    /// its holder's window. The OTHER parsers keep their own stored
    /// geometries — mixed geometries are representable, and a resize
    /// on one process is no other process's truth. The scrollback rides
    /// unchanged (vt100 keeps it through set_size).
    pub fn resize_parser(&self, name: &ProcessName, rows: NonZeroU16, cols: NonZeroU16) {
        if let Some(parser) = self.parsers.get(name) {
            parser.lock().set_size(rows, cols);
        }
    }

    /// The chosen process's parser — the pane renders this one screen.
    /// `None` with an empty catalog (no processes configured).
    pub fn chosen_screen(&self) -> Option<Arc<Mutex<Parser>>> {
        let chosen = self.chosen.as_ref()?;
        self.parsers.get(chosen).cloned()
    }

    /// The instant switch: point the pane at another
    /// process. LOCAL — the parser is already warm (every configured
    /// process has been subscribed since the raise), so the next draw
    /// re-renders a screen that has been eating bytes all along: no new
    /// connection, no snapshot wait. The name comes from the dropdown's
    /// snapshot; a name the catalog no longer holds is ignored (the
    /// modal answered from an older truth — the live catalog is fixed
    /// anyway, no hot reload).
    pub fn switch_to(&mut self, name: &ProcessName) {
        if self.parsers.contains_key(name) {
            let former = self.chosen.clone();
            self.chosen = Some(name.clone());
            // The aim moves with the pane: the seat conversation
            // re-claims under the new name (the claim task watches).
            self.aim.send_replace(self.chosen.clone());
            // A REAL swap arms the sweep — a visible body leaving
            // for another. The boot aim (no former) and a same-name
            // no-op stay instant: nothing visibly changed.
            if former.is_some() && former.as_ref() != Some(name) {
                self.swap.arm();
            }
        }
    }

    /// The arrows' walk: the chosen pane rides to the neighbor — the
    /// same [`Monitor::switch_to`] the dropdown's Enter path rides,
    /// so the same-name guard, the aim re-claim, and the swap
    /// sweep come free; the strip's label follows. A one-process
    /// (or empty) catalog is a no-op.
    pub(crate) fn cycle(&mut self, forward: bool) {
        if let Some(neighbor) = cycle_neighbor(&self.summaries, self.chosen.as_ref(), forward) {
            self.switch_to(&neighbor);
        }
    }

    /// The chosen process's preset catalog and the currently active
    /// preset — the picker's snapshot material. `None` with no
    /// chosen process.
    /// Whether the chosen process sits under a pin right now:
    /// the state-adaptive `p` reads this to pick its verb — unpinned
    /// pins, pinned unpins. `false` with no chosen process (the key is
    /// unmapped, like `z`).
    pub fn chosen_is_pinned(&self) -> bool {
        self.chosen_summary().is_some_and(|summary| summary.pinned)
    }

    /// A process's pin as a READY future (the monitor's `p` on its
    /// chosen process, the picker's Enter, the verb menu's `pin`):
    /// `POST /pin` — THE preset-selection verb, on the stream face:
    /// the future resolves when the daemon names the operation's
    /// targets (`validated`) — the detached pump speaks the stages and
    /// the conclusion into the ring from there, and the control slot
    /// is free for the next keystroke. A verdict that refuses the walk
    /// before anything waits (a cycle, an unknown preset) resolves the
    /// future itself — the footer note speaks it. `preset` is the
    /// picker's choice; `None` is the default-pin preset. The name is
    /// the caller's — the chosen process's, or the verb menu's row.
    pub fn pin_process(&self, name: ProcessName, preset: Option<PresetName>) -> StreamCall {
        let client = self.client.clone();
        Box::pin(async move {
            let stream = client
                .post_sse(
                    "/pin",
                    &PinRequest {
                        names: vec![name],
                        preset,
                        categories: Vec::new(),
                    },
                )
                .await?;
            detach_at_validated("pin", stream).await
        })
    }

    /// A process's unpin as a READY future (the monitor's `p` on its
    /// pinned chosen process, the verb menu's `unpin`): `POST /unpin`
    /// releases the pin-ref; the process stops only when nothing else
    /// holds it (the unpin latch). An unpinned process refuses — the
    /// verb keys never ask for that refusal (the toggle and the menu
    /// check the pin state first), but the server's law stands.
    pub fn unpin_process(&self, name: ProcessName) -> UnpinCall {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .post_json(
                    "/unpin",
                    &UnpinRequest {
                        names: vec![name],
                        categories: Vec::new(),
                    },
                )
                .await
        })
    }

    /// A process's in-place restart as a READY future (the monitor's
    /// `r` on its chosen process, the verb menu's `restart`): `POST
    /// /processes/{name}/restart` on the stream face — the corrective
    /// rite (a bounce when alive, a revive when crashed), followed by
    /// the detached pump: the kill and postmortem stages, the
    /// pre-spawn liturgy, the attempt window, the conclusion — each a
    /// ring line as the walk passes it.
    pub fn restart_process(&self, name: ProcessName) -> StreamCall {
        let client = self.client.clone();
        Box::pin(async move {
            let stream = client
                .post_sse(&format!("/processes/{name}/restart"), &())
                .await?;
            detach_at_validated("restart", stream).await
        })
    }

    /// The batch rite as a READY future (`R`): `POST
    /// /processes/revive` on the stream face — the daemon
    /// claims every crashed corpse and hold in ONE sweep and the pump
    /// follows the walks (the corpse rites' stages, the holds'
    /// cascades) to the batch's terminal. GLOBAL: no chosen dependence
    /// — the call carries no name, so even an empty-catalog window
    /// (the parsers' client is all it needs) can send it; zero corpses
    /// refuses 409 and the footer note speaks the refusal.
    pub fn revive(&self) -> StreamCall {
        let client = self.client.clone();
        Box::pin(async move {
            let stream = client.post_sse("/processes/revive", &()).await?;
            detach_at_validated("batch revive", stream).await
        })
    }

    /// The category registry as a READY future (`g`): `GET
    /// /categories` — the respected config's merged registry, one
    /// summary per category with its members. The reply settles as
    /// [`Settled::Categories`]: the dialog rises on the snapshot (the
    /// picker's fetch-at-open law — always fresh, no cache law), an
    /// empty registry speaking the refusal note instead of a dead
    /// glass. MONITOR-SCOPED: only the monitor's `g` dispatches it.
    pub fn fetch_categories(&self) -> CategoriesCall {
        let client = self.client.clone();
        Box::pin(async move { client.get_json("/categories").await })
    }

    /// A category's pin as a READY future (the dialog's `p`): `POST
    /// /pin` aimed by category — the daemon resolves the members (the
    /// catalog's name order) and the `validated` frame names the
    /// RESOLVED set, the loud dialog rising on it. Always loud — the
    /// dialog never opens on the dashboard, so there is no quiet arm.
    pub fn pin_category(&self, category: CategoryName) -> StreamCall {
        let client = self.client.clone();
        Box::pin(async move {
            let stream = client
                .post_sse(
                    "/pin",
                    &PinRequest {
                        names: Vec::new(),
                        preset: None,
                        categories: vec![category],
                    },
                )
                .await?;
            detach_at_validated("pin", stream).await
        })
    }

    /// A category's unpin as a READY future (the dialog's `P`): `POST
    /// /unpin` aimed by category — the release settles WHOLE (the
    /// released names in the reply), the same no-dialog law as every
    /// unpin: the ring lines speak it, no glass rises.
    pub fn unpin_category(&self, category: CategoryName) -> UnpinCall {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .post_json(
                    "/unpin",
                    &UnpinRequest {
                        names: Vec::new(),
                        categories: vec![category],
                    },
                )
                .await
        })
    }

    /// The config acknowledge as a READY future (`a`): `POST
    /// /config/apply` — the pending change swaps into CURRENT and the
    /// catalog views sync. GLOBAL: no chosen dependence. Nothing runs
    /// — the world keeps its pids, screens, pins, followers; a manual
    /// restart speaks the new body. Nothing pending (or a broken-file
    /// pending) refuses 409 and the footer note speaks the refusal.
    pub fn apply_config(&self) -> ConfigApplyCall {
        let client = self.client.clone();
        Box::pin(async move { client.post_json("/config/apply", &()).await })
    }

    /// The config refusal as a READY future (`d`): `POST
    /// /config/discard` — the pending change is thrown away; the file
    /// on disk stays as the user wrote it. GLOBAL. Nothing pending
    /// refuses 409.
    pub fn discard_config(&self) -> ConfigDiscardCall {
        let client = self.client.clone();
        Box::pin(async move { client.post_json("/config/discard", &()).await })
    }

    /// The manual stroke as a READY future (`c`): `POST
    /// /config/rescan` — the watcher's stroke on demand, the
    /// accidental-discard rescue. GLOBAL: no chosen dependence. The
    /// reply is the POST-scan pending state; the settle speaks the
    /// `none` face and leaves the rest to the handler's own SSE
    /// announcement (the arrival arm speaks and gates — no double
    /// render).
    pub fn rescan_config(&self) -> ConfigRescanCall {
        let client = self.client.clone();
        Box::pin(async move { client.post_json("/config/rescan", &()).await })
    }

    /// The daemon's goodbye as a READY future (`s` through its
    /// confirm): `POST /shutdown` on the JSON face — the pins are
    /// released, the cascade runs to its end, the daemon exits. The
    /// reply's arrival IS the settle (the CLI's own law): the window
    /// composes its goodbye and closes. A failed POST settles as the
    /// loop's `Err` arm — the footer note speaks it and the window
    /// stays.
    pub fn shutdown_daemon(&self) -> StreamCall {
        let client = self.client.clone();
        Box::pin(async move {
            let reply: ShutdownResponse = client.post_json("/shutdown", &()).await?;
            Ok(Settled::Shutdown(reply))
        })
    }

    /// The gate's truth re-check, post-refusal: `true` when the
    /// daemon holds NO pending change — consumed elsewhere (a CLI
    /// apply, a rival window) — so the gate can lift. A transport
    /// failure counts as gone (the window retires on a dark daemon
    /// anyway); an invalid-pending refusal keeps the gate (`d` is the
    /// escape).
    pub(crate) async fn config_pending_none(&self) -> bool {
        match self
            .client
            .get_json::<PendingConfigResponse>("/config/pending")
            .await
        {
            Ok(response) => matches!(response.pending, PendingConfig::None),
            Err(_) => true,
        }
    }

    /// The config note's prose — the lifecycle event's and the
    /// boot-time discovery's shared vocabulary. The appliable face
    /// names BOTH keys; the invalid face names the escape.
    pub(crate) fn config_note_prose(
        kind: ConfigPendingKind,
        digest: &str,
        message: Option<&str>,
    ) -> String {
        match kind {
            ConfigPendingKind::Pending => {
                format!("config change pending ({digest}) — a apply · d discard")
            }
            ConfigPendingKind::Error => {
                format!(
                    "config change invalid — {} (d discard)",
                    message.unwrap_or_default()
                )
            }
        }
    }

    /// How many summaries sit in a failed state (`Crashed` or the
    /// `deps-failed` hold) — the horde's crashed bucket and the
    /// footers' `R revive` leg. The batch
    /// rite sweeps both. Client-side
    /// arithmetic over the synced summaries: the states already ride
    /// the wire, so the batch rite costs no schema (the wire law satisfied by
    /// construction).
    pub fn failed_count(&self) -> usize {
        self.summaries
            .iter()
            .filter(|summary| matches!(summary.state, State::Crashed(_) | State::DepsFailed))
            .count()
    }

    /// Wheel the chosen pane's view: positive `lines` toward older
    /// output (into the history), negative toward newer (back to the
    /// live tail). One parser lock, the draw's own; the target clamps at
    /// zero here and at the history's depth inside vt100
    /// ([`Parser::screen`]`().set_scrollback`). A catalog-less monitor
    /// has nothing to scroll.
    pub fn scroll_chosen(&self, lines: isize) {
        if let Some(parser) = self.chosen_screen() {
            scroll_parser(&parser, lines);
        }
    }

    /// Snap the chosen pane's view back to the live tail (scrollback
    /// 0) — `G`'s engine, the keyboard's one-step walk home beside
    /// [`Monitor::scroll_chosen`]'s row-per-press steps and the
    /// wheel's notches. One parser lock, the same one the scroll
    /// rides; a catalog-less monitor has nothing to snap (and the
    /// leg never speaks there — at the tail the key is a no-op).
    pub fn tail_chosen(&self) {
        if let Some(parser) = self.chosen_screen() {
            parser.lock().screen_mut().set_scrollback(0);
        }
    }

    /// The freeze page: the chosen process's pane,
    /// windowed by the same anchor law the renderer uses
    /// ([`super::term::window_start`]), framed and hinted.
    /// `body_rows` × `body_cols` is the caller's truth — the window
    /// loop owns [`super::CHROME_ROWS`] and the terminal's live size —
    /// so the hardcopy is exactly the window the operator was looking
    /// at. The parser lock is held only for the render; SSE keeps
    /// feeding (and the parsers keep changing) while the page is on
    /// the real screen. `None` with an empty catalog — `z` is unmapped
    /// when there is nothing to freeze.
    pub fn freeze_page(&self, body_rows: u16, body_cols: u16) -> Option<String> {
        let parser = self.chosen_screen()?;
        let summary = self.chosen_summary()?;
        let guard = parser.lock();
        Some(freeze::page(&guard, summary, body_rows, body_cols))
    }

    /// Re-read `/processes`: the state strip's truth. Rides every
    /// lifecycle event and the humanize-boundary beat (the uptime
    /// ticks), so the title never shows yesterday's pid.
    pub async fn sync(&mut self) {
        match self
            .client
            .get_json::<ProcessesSnapshot>("/processes")
            .await
        {
            Ok(snapshot) => self.summaries = snapshot.processes,
            Err(err) => tracing::warn!("the process sync failed: {err}"),
        }
    }

    /// The chosen process's summary — the strip's and the footer's
    /// truth (the adaptive hints read it whole: presets, pin, state).
    pub(super) fn chosen_summary(&self) -> Option<&ProcessSummary> {
        let chosen = self.chosen.as_ref()?;
        self.summaries
            .iter()
            .find(|summary| &summary.name == chosen)
    }

    /// The top rule's information spans: the live-state strip
    /// exactly as it was — the name bold (the pinned bit suffixing it
    /// with the palette's pin, the same face every pinned surface
    /// wears), the state colored, the live-attempt facts dim —
    /// carried into the `─══ … ══─` rule by [`top_border`], which
    /// owns the chrome around them. An empty catalog names the
    /// emptiness instead. The batch census does NOT ride here any
    /// more (the horde row's move): the crash count speaks from the
    /// summary row, [`Monitor::summary_spans`].
    pub fn info_spans(&self) -> Vec<Span<'static>> {
        match self.chosen_summary() {
            Some(summary) => strip(summary, self.glyphs),
            None => vec![Span::styled(
                "no processes configured",
                Style::new().add_modifier(Modifier::DIM),
            )],
        }
    }

    /// The horde summary row's spans: delegated to the pure
    /// composer — the draw feeds it the world's throb tick (the
    /// shared beat counter the in-flight bucket's frames walk)
    /// beside the registry's background count (the feed's mirror)
    /// and the rolled walk-face the background throbber turns.
    pub fn horde_spans(&self, tick: usize, background: usize) -> Vec<Span<'static>> {
        horde_spans(&self.summaries, tick, background, self.horde_face)
    }

    /// The walk-face re-rolls: a NEW background session opened (the
    /// registry's count rising from empty — the feed's boundary
    /// wake) and the throbber takes the session's own face. One roll
    /// per appearance, never per stroke — overlapping operations
    /// walk the session's face together; a retirement leaves it at
    /// rest, the next appearance rolling fresh. The roll draws from
    /// the window's own glyph column (the dialog's machinery).
    pub(super) fn roll_horde_face(&mut self) {
        self.horde_face = crate::cli::throb::roll(self.glyphs.spinners);
    }
}

/// A parser shaped by the daemon's geometry — the raise's grids,
/// any future re-seed's, and attach's viewer are the same shape, so a
/// client screen is indistinguishable from the server's: same rows,
/// same cols, and a scrollback that holds at least the history the
/// server keeps. THE CONVERSION IS TEMPORARY (127.2): the daemon
/// speaks a byte budget and this parser still counts lines — the
/// wire type owns the arithmetic.
pub(crate) fn fresh_parser(geometry: &ScreenGeometry) -> Parser {
    Parser::new(
        geometry
            .rows
            .try_into()
            .expect("the daemon's geometry is non-zero"),
        geometry
            .cols
            .try_into()
            .expect("the daemon's geometry is non-zero"),
        geometry.scrollback_lines(),
    )
}

/// The choice the pane renders: `--process` names it (and a name the
/// catalog does not hold fails the ritual — a window aimed at nothing
/// is a lie), `None` falls to the first of the server's sorted list,
/// and an empty catalog aims at nothing, honestly.
fn pick_chosen(
    chosen_flag: Option<&str>,
    summaries: &[ProcessSummary],
) -> Result<Option<ProcessName>, tui::Error> {
    match chosen_flag {
        Some(name) => summaries
            .iter()
            .map(|summary| &summary.name)
            .find(|candidate| candidate.as_str() == name)
            .cloned()
            .map(Some)
            .ok_or_else(|| {
                tui::UnknownProcessSnafu {
                    name: name.to_owned(),
                }
                .build()
            }),
        None => Ok(summaries.first().map(|summary| summary.name.clone())),
    }
}

/// The arrows' neighbor: the chosen name's next (`true`) or previous
/// (`false`) neighbor in the catalog's own world order — the one
/// order `monitor.summaries` holds, the dashboard table and the
/// dropdown speak — WRAPPING both ends. `None` chosen (or a stale
/// name the catalog no longer holds): `true` claims the first,
/// `false` the last. A single-process (or empty) catalog is a no-op
/// (`None`) — the pane already sits where the ring would put it.
pub(crate) fn cycle_neighbor(
    catalog: &[ProcessSummary],
    chosen: Option<&ProcessName>,
    forward: bool,
) -> Option<ProcessName> {
    if catalog.len() < 2 {
        return None;
    }
    let seat = chosen.and_then(|name| catalog.iter().position(|summary| &summary.name == name));
    let next = match seat {
        Some(index) => {
            if forward {
                (index + 1) % catalog.len()
            } else {
                (index + catalog.len() - 1) % catalog.len()
            }
        }
        None => {
            if forward {
                0
            } else {
                catalog.len() - 1
            }
        }
    };
    Some(catalog[next].name.clone())
}

/// How long the loop may sleep before any rendered fact can differ:
/// the nearest [`status::next_uptime_step_ms`] boundary among the ALIVE
/// processes. Uptime is the one strip fact that drifts without an
/// event — pid, preset, and state all arrive on the lifecycle stream —
/// so the beat is exactly the wait until a humanized form next changes
/// (`up 15s` → `up 16s`, `up 1m` → `up 2m`). `None` when nothing is
/// alive: an idle world has nothing to re-read and the beat goes
/// silent entirely — no timer wakeups, no transport chatter.
pub(crate) fn beat_after(summaries: &[ProcessSummary]) -> Option<Duration> {
    summaries
        .iter()
        .filter(|summary| summary.state == State::Alive)
        .filter_map(|summary| summary.uptime_ms)
        .map(|ms| Duration::from_millis(status::next_uptime_step_ms(ms)))
        .min()
}

/// The beat's absolute deadline — [`beat_after`] measured from now.
/// The loop sleeps to a fixed `Instant` re-armed only when the beat
/// fires or an event re-syncs, so wakeups from other arms never
/// restart the countdown.
pub(crate) fn beat_deadline(summaries: &[ProcessSummary]) -> Option<tokio::time::Instant> {
    beat_after(summaries).map(|delay| tokio::time::Instant::now() + delay)
}
