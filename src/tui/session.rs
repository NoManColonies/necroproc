//! The window's application state: the select loop's locals lifted
//! into one struct — DISTINCT from [`super::monitor::Monitor`], which
//! stays the daemon's mirror. The loop owns the machinery (the
//! terminal, the event stream, the lifecycle stream); this owns the
//! meaning. What is NOT here: the screens' own deadline arms — those
//! live in the drivers ([`super::driver`]), one per landing screen,
//! swapped by the active tab below.

use std::future::Future;
use std::pin::Pin;

use crossterm::terminal::size;
use ratatui::layout::Rect;

use crate::entity::ProcessName;
use crate::error::client::ClientError;
use crate::wire::OperationView;

use super::SeatToken;
use super::driver::Tab;
use super::modal::Kind;
use super::monitor::Settled;
use super::note::Note;

/// The window's application state: what one open window means, as
/// distinct from what the daemon is doing (the monitor's charge) and
/// how a frame is painted (the drawer's).
pub(super) struct Session {
    /// WHICH LANDING SCREEN is up: the dashboard or the monitor. The
    /// no-flag landing is the dashboard; `--process` keeps the aimed
    /// landing. The loop's single driver arm matches on it — a hidden
    /// page's tick computation is never invoked (its futures are not
    /// even built), and a modal gates the swap like any other key.
    pub(super) active: Tab,
    // THE OPERATIONS REGISTRY'S MIRROR: the in-flight entries as the
    // feed spoke them — the seed (the snapshot at connect), a
    // registration's push, a conclusion's removal. Two readers: the
    // summary line's background throbber counts them
    // ([`Session::background`]), and the operation summary (`o`)
    // seeds its sections from them — one section per entry, fresh at
    // every open. Loop-level state, not a landing screen's — the
    // summary line rides above both pages.
    pub(super) operations: Vec<OperationView>,
    // The freeze: true while the hardcopy page is on
    // the real screen. The loop keeps consuming every trigger — SSE
    // bytes, ring lines, the beat, lifecycle transitions — but paints
    // nothing; the panes live on the alt screen we have left.
    pub(super) frozen: bool,
    // The modals (dropdown, picker, diary — with their key remaps): the
    // dropdown (Tab) as a centered LIVE chooser — its rows repaint
    // from the synced summaries every frame, the cursor anchored by
    // name — the preset picker (`space`) as a centered snapshot, and
    // the log modal (`D`) as a NEAR-FULL LIVE overlay —
    // each TOGGLING: the opening key's second press closes its own
    // modal; Esc closes any. While one is up it owns every keypress
    // but ctrl-c — arrows move the choosers' cursors (wrapping around
    // the ends) and scroll the diary's seat (end-anchored, `G`/
    // End releasing it back to the tail), Enter acts on the choosers
    // and no-ops on the diary; the OTHER toggle keys
    // are swallowed, and so is every verb key — `p` inside a modal is
    // swallowed, never a pin. `q` waits behind the close, because a
    // stray quit from inside a list being browsed is how windows lose
    // work.
    pub(super) modal: Option<Kind>,
    pub(super) floating: super::float::Floating,
    // The last refused verb's footer note (the themed error in
    // the footer). Set when a control call settles wrong; cleared by
    // the NEXT keypress — acknowledgement, not a timer (the
    // deferred-render law has no clock for it). The note
    // carries the carousel: a WIDE note breathes at the head, walks
    // its window one char per [`CAROUSEL_STEP`], breathes at the
    // tail, restarts — LATEST-WINS.
    pub(super) note: Option<Note>,
    // The carousel's stored wake: an ABSOLUTE instant,
    // re-derived only at the mutation moments (arrival,
    // acknowledgement, an advance step, a resize) — the
    // `beat_deadline` discipline — so wakeups from other arms never
    // restart the countdown. `None` is the ADVANCE GATE: note-free or
    // a static-width note owes no wake, and the loop falls back to
    // the ordinary idle tick.
    pub(super) advance_at: Option<tokio::time::Instant>,
    // THE TAB STRIP'S CLICK TARGETS: one rect per label, written at
    // every render (the scroll math settles inside the render, the
    // one site that always runs) — a MouseDown routes by label. Empty
    // before the first frame (a click routed nowhere).
    pub(super) strip_hits: Vec<(Rect, Tab)>,
    // THE MODE ICON'S CLICK TARGET: the strip's right-end rect —
    // the corner affordance's cells, written at every render (the
    // strip_hits law), a MouseDown replaying the `0` flip through
    // the real dispatch (the corner's click and `0` are the same
    // toggle). `None` before the first frame.
    pub(super) mode_hit: Option<Rect>,
    pub(super) seal_hit: Option<Rect>,
    pub(super) sealed: bool,
    pub(super) seal_pending: bool,
    // THE HINTS' CLICK TARGETS: every hint site's leg targets,
    // recorded at render (the strip_hits law — the geometry settles
    // at the one site that always runs), cleared and refilled each
    // frame — a MouseDown on a rect fires the leg's keybind through
    // the real dispatch. Empty before the first frame.
    pub(super) hint_hits: Vec<(ratatui::layout::Rect, crate::tui::hint::HintHit)>,
    // THE HINTS' HOVER: the leg under the pointer — (surface, leg
    // index) — set by the mouse's Moved arm, read by the render
    // (the leg's spans wear BOLD). Pure sight: it seats nothing and
    // dispatches nothing.
    pub(super) hint_hover: Option<(crate::tui::hint::HintSurface, usize)>,
    // THE LOG FILTER'S CLICK TARGETS: one rect per checkbox, written
    // at every render of the log page (the strip_hits law — the
    // geometry settles at the one site that always runs), cleared and
    // refilled each frame — a MouseDown on a rect walks the filter's
    // cursor to the box and toggles it. Empty before the first frame
    // and on every other page (a click routed nowhere).
    pub(super) filter_hits: Vec<(Rect, usize)>,
    // THE LOG FILTER'S HOVER: the box under the pointer, set by the
    // mouse's Moved arm, read by the render (the box's label bolds
    // in the working cyan). Pure sight: it seats nothing and
    // dispatches nothing.
    pub(super) filter_hover: Option<usize>,
    // THE SETTING PAGE'S ROW TARGETS: one rect per row, written at
    // every render of the setting page (the strip_hits law — the
    // geometry settles at the one site that always runs), cleared and
    // refilled each frame — a MouseDown on a rect walks the page's
    // cursor to the row and plays its interact. Empty before the
    // first frame and on every other page.
    pub(super) setting_row_hits: Vec<(Rect, usize)>,
    // THE SETTING PAGE'S ROW HOVER: the row under the pointer, set
    // by the mouse's Moved arm, read by the render (the row speaks
    // the cyan pair). Pure sight: it seats nothing and dispatches
    // nothing.
    pub(super) setting_row_hover: Option<usize>,
    // THE SETTING PAGE'S OPTION TARGETS: the standing selector's
    // options' rects, written at every render of the setting page
    // (the same law the rows' keep) — a MouseDown on one picks the
    // option. Empty before the first frame, on every other page, and
    // while no pane stands.
    pub(super) setting_option_hits: Vec<(Rect, usize)>,
    // THE SETTING PAGE'S OPTION HOVER: the option under the pointer,
    // set by the mouse's Moved arm, read by the render (the option
    // speaks the cyan pair). Pure sight, as ever.
    pub(super) setting_option_hover: Option<usize>,
    // The window's live width, for the gate's printable-space
    // arithmetic. Seeded once at the loop's start and kept fresh by
    // the resize arm — the only thing that can move it.
    pub(super) cols: u16,
    // One control verb in flight: the pin/unpin future the
    // key arm installed, polled by its own select arm. The daemon's
    // health gate can outlast a keystroke's patience — awaiting the
    // call IN the key arm would freeze every trigger for up to the
    // gate's window — so the call runs OUTSIDE the arms and the loop
    // keeps living until it settles. Idle between verbs: a future that
    // never completes (the lifecycle arm's own retirement idiom).
    pub(super) control: Pin<Box<dyn Future<Output = Result<Settled, ClientError>> + Send>>,
    // Whether the verb in flight is a QUIET one ([`Flow::Quiet`]): its
    // `Streaming` settle keeps the seed for the ring's pump but never
    // rises the dialog — the tree speaks the walk. Set at install
    // (every install sets it), read at the settle, reset with the
    // slot.
    pub(super) control_quiet: bool,
    // The resize seat's shared cell: the claim task writes the
    // granted token, the loop's resize arm reads it — the holder
    // speaks under its aimed process's name.
    pub(super) seat_token: SeatToken,
    // THE CONFIG GATE: a pending change's footer note owns the
    // keyboard. While it is up, `a` (apply) and `d` (discard) are the
    // only keys that act — every OTHER keybind is swallowed (no verb,
    // no modal, no note-clear; the note cannot be dismissed any other
    // way) and the world waits for the acknowledge. Ctrl-c alone keeps
    // its reflex (the panicking-operator law holds under every state).
    // The gate rises with a `ConfigChanged` event (or a boot-time
    // pending discovery) and lifts ONLY when an acknowledge settles —
    // or when a refusal proves the pending is already gone elsewhere.
    pub(super) config_gate: bool,
    // THE RESTART MARK: the version dialog's restart choice is in
    // flight — the shutdown settle it commands ends the window loop
    // with [`super::ending::Ending::Restart`] (the boot re-runs above
    // it, the fresh summon landing matched) instead of the goodbye.
    // False for every other shutdown: the settle is the ordinary
    // goodbye.
    pub(super) restarting: bool,
    // THE PAGER'S FLIGHT: armed by the screen switch (the keys, the
    // strip's label clicks — one convergence point), it carries the
    // page axis' transition — the page leaving, the page arriving,
    // the clock the easing reads ([`super::pager::Pager`]). `None`
    // is the settled glass: one page whole. Mid-flight BOTH pages
    // render live (the drivers persist; the camera composes the
    // band); the completion lands the ARRIVAL — the incoming driver
    // re-syncs from the current summaries (the activation rule), the
    // pager retires.
    pub(super) pager: Option<super::pager::Pager>,
    // The slide's stored wake: the tick's absolute instant, armed at
    // the arm/flip/step moments only (the beat_deadline discipline —
    // unrelated wakeups never restart the cadence). `None` is the
    // quiet glass.
    pub(super) pager_at: Option<tokio::time::Instant>,
    // THE STRIP'S CONTEST CHANNEL: the shared resize-seat ritual's
    // refused fact (the refused lap's aimed process, `None` when the
    // seat is ours or unclaimed) — the loop's watch arm turns each
    // move into the strip note's truth below. The ritual is the
    // speaker; the session only listens.
    pub(super) strip_note_rx: tokio::sync::watch::Receiver<Option<ProcessName>>,
    // THE STRIP'S WARNING NOTE: the resize-lock warning as a carousel
    // tenant — [`Note`] REUSED directly (one machine, two tenants:
    // the footer's refusal and the strip's contest), the refused
    // fact arriving fresh (LATEST-WINS) and the fact clearing
    // dropping the note WHOLE (no walk-out — the disappearance law:
    // the warning lives exactly as long as the lock is somebody
    // else's).
    pub(super) strip_note: Option<Note>,
    // The strip tenant's stored wake: the same absolute-instant
    // discipline as the footer's [`Session::advance_at`] — the loop
    // arms the EARLIER of the two and advances whichever is due.
    // `None` is the ADVANCE GATE: note-free or a static-width note
    // owes no wake.
    pub(super) strip_note_at: Option<tokio::time::Instant>,
    /// The log page's seat: the ring's scroll ledger where the
    /// retired modal's kind carried it — born with a dead stand-in
    /// ring, the full window swapping the live one in right after
    /// (the strip's contest channel's own shape).
    pub(super) logs: crate::tui::logs::LogPage,
    /// The setting page's seat: the client's settings file's draft
    /// and its walk — born with the built-in defaults and a dead
    /// stand-in path, the full window swapping the live one in (the
    /// paths are the boot chain's own, fixed for the window's life
    /// exactly as the ear's). The ARRIVAL re-borns the draft (the
    /// page's own activation rule): the file's truth when the file
    /// exists, else the resolved winners.
    pub(super) setting: crate::tui::setting::SettingPage,
    // THE GOODBYE PAGE ([`super::shutdown::Page`]): risen by the
    // confirm row's dispatch (the version dialog's restart the twin)
    // — the whole frame becomes the lockdown page, the daemon's
    // settle running under it. `None` is every ordinary moment; the
    // settle's failure lifts it (the footer speaks, the keys
    // return), the settle's arrival ends the window through the
    // farewell frame — the page the glass's last sight. Its stored
    // wake is the carousel's third tenant ([`Session::carousel_wake`]).
    pub(super) shutdown: Option<super::shutdown::Page>,
    // THE THEME'S SESSION: the current mode STATE, the boot snapshot's
    // per-mode selections (read once at boot — the module's own
    // install), and the session's own picks per mode. The active
    // palette itself lives in the theme module (the render
    // reads it through the role accessors); the session holds the
    // RESOLUTION's inputs — pick > snapshot > default, per mode —
    // and re-installs at every mover: the setting page's radio, the
    // mode flip (the corner's click, `0`), the setting file's live
    // ear (its stroke swaps the inputs whole and clears the picks —
    // the file is the truth at that instant). Nothing here persists;
    // the next boot reads the config fresh.
    pub(super) theme_mode: crate::tui::theme::ModeState,
    pub(super) theme_snapshot: crate::tui::theme::Snapshot,
    pub(super) theme_pick: [Option<&'static str>; 2],
}

impl Session {
    /// A mode's name as the session resolves it — the resolution's
    /// own truth (pick > snapshot > default): the draft's birth reads
    /// both modes' winners (the page speaks both families), the
    /// retirement pins read the current mode's through the same
    /// door.
    pub(super) fn resolved_name(&self, mode: crate::tui::theme::Mode) -> &'static str {
        crate::tui::theme::resolve_name(
            mode,
            self.theme_pick[mode.index()],
            self.theme_snapshot[mode.index()],
        )
    }

    /// THE FLIP: the other mode becomes current, and the active
    /// palette re-resolves for it — the session's own pick for that
    /// mode first, then the boot snapshot's, then the mode's
    /// default. THE PER-MODE MEMORY: a pick this session made
    /// survives the flip round-trip, per mode. From the system state
    /// the flip lands on the DISPLAYED mode's opposite, manual (the
    /// toggle's own meaning). Session-only — the config never moves.
    pub(super) fn flip_mode(&mut self) {
        self.theme_mode = self.theme_mode.flip();
        self.install_theme();
    }

    /// THE RADIO'S PIN: a mode pinned from the setting page's radio —
    /// the choice moves live (the palette re-resolves), session-only,
    /// the config never moving.
    pub(super) fn pin_mode(&mut self, mode: crate::tui::theme::Mode) {
        self.theme_mode = crate::tui::theme::ModeState::from(mode);
        self.install_theme();
    }

    /// THE RADIO'S SYSTEM CHOICE: the following state entered — the
    /// machine's appearance asked ONCE (the boot's own blocking
    /// detect), its answer adopted as the carried mode. The state
    /// persists until a manual move, a hot `theme.default`, or the
    /// session's end.
    pub(super) fn follow_system(&mut self) {
        self.theme_mode =
            crate::tui::theme::ModeState::System(crate::tui::theme::machine_appearance());
        self.install_theme();
    }

    /// Point the active palette at the current mode's resolution —
    fn install_theme(&mut self) {
        let mode = self.theme_mode.mode();
        crate::tui::theme::set_active(crate::tui::theme::resolve(
            mode,
            self.theme_pick[mode.index()],
            self.theme_snapshot[mode.index()],
        ));
    }

    /// THE FILE'S STROKE: the setting file's settled edit — the
    /// resolution's inputs swap whole to the file's truth (the
    /// snapshot re-read, the session's picks cleared: the file
    /// overrides the session's flips at that instant), the mode
    /// STATE re-resolved through the chain, the palette re-installed.
    /// Session-only — the daemon never hears the file.
    pub(super) fn apply_file_theme(
        &mut self,
        snapshot: crate::tui::theme::Snapshot,
        mode: crate::tui::theme::ModeState,
    ) {
        self.theme_snapshot = snapshot;
        self.theme_pick = [None, None];
        self.theme_mode = mode;
        self.install_theme();
    }

    /// The note's fade re-arm: the ONE re-derivation of the stored
    /// deadline — every note-speaker calls this right after speaking
    /// (the footer's printable width is the walk's bound; nowhere
    /// else fires it, so unrelated wakeups never restart the
    /// carousel's cadence).
    pub(super) fn rearm_note(&mut self) {
        self.advance_at = self.note.as_ref().and_then(|walk| {
            walk.next_wake(super::view::footer_printable(self.cols).saturating_sub(2) as usize)
        });
    }
    /// The strip tenant's fade re-arm: the footer's twin — the ONE
    /// re-derivation of the strip note's stored deadline, at its own
    /// mutation moments (the fact's arrival/clear, an advance step, a
    /// resize). The window is the caller's arithmetic (the strip's
    /// free cells — row width past the logo, the labels, and their
    /// separators); the session knows no geometry beyond the width.
    pub(super) fn rearm_strip_note(&mut self, window: usize) {
        self.strip_note_at = self
            .strip_note
            .as_ref()
            .and_then(|walk| walk.next_wake(window));
    }
    /// THE STRIP'S FACT, LANDED: the watch arm's whole law in one
    /// method. An arrival builds the warning fresh — LATEST-WINS, the
    /// footer's own assignment shape (`strip_note =
    /// Some(Note::new(..))` — a fresh walk from the head breath); a
    /// clear drops the note WHOLE — no walk-out, the label simply
    /// returns next frame (the disappearance law: the warning lives
    /// exactly as long as the lock is somebody else's). Either way
    /// the stored wake re-derives: the arrival's breath, the clear's
    /// silence.
    pub(super) fn strip_fact(
        &mut self,
        fact: Option<ProcessName>,
        window: usize,
        now: tokio::time::Instant,
    ) {
        self.strip_note = fact.map(|name| Note::new(super::dashboard::strip_warning(&name), now));
        self.rearm_strip_note(window);
    }
    /// BOTH CAROUSELS' STEP at a fired wake: whichever tenant's stored
    /// deadline is DUE advances (both → both), the other's countdown
    /// untouched — unrelated firings never restart a stored deadline
    /// (the discipline both tenants obey) — and each re-derives its
    /// own wake at its own mutation. THE THIRD TENANT beside them:
    /// the goodbye page's own wake — its pulse (one spinner frame,
    /// never disarming while the page stands) and, at its own
    /// boundary, the sentence's next seat ([`super::shutdown`]).
    pub(super) fn advance_carousels(&mut self, now: tokio::time::Instant, strip_window: usize) {
        if self.advance_at.is_some_and(|at| at <= now) {
            if let Some(walk) = &mut self.note {
                walk.advance(
                    super::view::footer_printable(self.cols).saturating_sub(2) as usize,
                    now,
                );
            }
            self.rearm_note();
        }
        if self.strip_note_at.is_some_and(|at| at <= now) {
            if let Some(walk) = &mut self.strip_note {
                walk.advance(strip_window, now);
            }
            self.rearm_strip_note(strip_window);
        }
        if let Some(page) = self.shutdown.as_mut()
            && page.at.is_some_and(|at| at <= now)
        {
            page.step(super::shutdown::title_window(self.cols), now);
        }
    }

    /// ALL THE CAROUSELS' WAKE: the earlier of the three stored
    /// deadlines — the footer note's, the strip note's, the goodbye
    /// page's (one machine, three tenants). All `None`: nothing owes
    /// a wake — the loop keeps the ordinary idle tick (the ADVANCE
    /// GATE's shared face).
    pub(super) fn carousel_wake(&self) -> Option<tokio::time::Instant> {
        super::note::next_carousel_wake(
            self.advance_at,
            self.strip_note_at,
            self.shutdown.as_ref().and_then(|page| page.at),
        )
    }

    /// THE GOODBYE PAGE'S stored wake re-derived: at the rise and at
    /// every resize — the window moved, so the sentence's window
    /// moved with it (a parked title can start walking on a grow,
    /// a walker park on a shrink — the gate is the geometry's).
    pub(super) fn rearm_page(&mut self) {
        let now = tokio::time::Instant::now();
        if let Some(page) = self.shutdown.as_mut() {
            page.rearm(super::shutdown::title_window(self.cols), now);
        }
    }
    /// The registry's in-flight count — the summary line's background
    /// throbber's whole truth: present exactly while it counts, gone
    /// the moment it reads zero.
    pub(super) fn background(&self) -> usize {
        self.operations.len()
    }

    pub(super) fn waiting_new_deps(&self) -> bool {
        self.operations
            .iter()
            .any(|entry| matches!(entry.stage, Some(crate::wire::WalkProgress::WaitingNewDeps)))
    }

    /// The loop's opening state: the landing screen (the dashboard
    /// unless `--process` aimed one), the width from the live terminal
    /// (80 when the size read fails), and everything else at its idle
    /// value — no modal, no note, no verb in flight, unfrozen. The
    /// screens' beat deadlines are the drivers' business (each derives
    /// fresh at its construction and its activation). THE STRIP'S
    /// CHANNEL arrives DEAD — no speaker (a bare stand-in for every
    /// constructor but the full window's; the receiver errs at once);
    /// the full window swaps in the shared ritual's live receiver
    /// right after ([`super::window`]).
    pub(super) fn new(seat_token: SeatToken, landing: Tab) -> Self {
        let (strip_note_tx, strip_note_rx) = tokio::sync::watch::channel(None);
        drop(strip_note_tx);
        Self {
            active: landing,
            operations: Vec::new(),
            frozen: false,
            modal: None,
            floating: Default::default(),
            note: None,
            advance_at: None,
            strip_hits: Vec::new(),
            mode_hit: None,
            seal_hit: None,
            sealed: false,
            seal_pending: false,
            hint_hits: Vec::new(),
            hint_hover: None,
            filter_hits: Vec::new(),
            filter_hover: None,
            setting_row_hits: Vec::new(),
            setting_row_hover: None,
            setting_option_hits: Vec::new(),
            setting_option_hover: None,
            cols: size().map_or(80, |(found, _)| found),
            control: Box::pin(std::future::pending()),
            control_quiet: false,
            seat_token,
            config_gate: false,
            restarting: false,
            pager: None,
            pager_at: None,
            strip_note_rx,
            strip_note: None,
            strip_note_at: None,
            logs: crate::tui::logs::LogPage::new(crate::util::logging::RingTee::new(
                crate::util::logging::DEFAULT_RING_CAPACITY,
            )),
            setting: crate::tui::setting::SettingPage::new(
                std::path::PathBuf::from("necroproc-setting.toml"),
                None,
            ),
            shutdown: None,
            theme_mode: crate::tui::theme::boot_mode(),
            theme_snapshot: *crate::tui::theme::boot_snapshot(),
            theme_pick: [None, None],
        }
    }
}

impl Session {
    pub(super) fn seal_event(&mut self, sealed: bool) {
        self.sealed = sealed;
        self.seal_pending = false;
    }

    pub(super) fn seal_receipt(&mut self, digest: Option<String>) {
        // A later unseal or break can reach us before our HTTP reply.
        if self.seal_pending {
            self.seal_event(digest.is_some());
        }
        if !self.config_gate {
            let receipt = crate::cli::seal::receipt(digest);
            self.note = Some(Note::new(
                receipt.trim_end().to_owned(),
                tokio::time::Instant::now(),
            ));
            self.rearm_note();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use parking_lot::Mutex;

    use super::Session;
    use super::Tab;
    use crate::entity::ProcessName;
    use crate::tui::dashboard::strip_warning;
    use crate::tui::note::Note;
    use crate::tui::view::footer_printable;

    fn a_session() -> Session {
        Session::new(Arc::new(Mutex::new(None)), Tab::Monitor)
    }

    /// THE THEME'S SESSION LAW: a bare session boots dark on the
    /// mode's default (the unit-test snapshot carries no config —
    /// the install's layers absent); the flip re-resolves the OTHER
    /// mode (its default with no pick, no snapshot); the pick records
    /// the session's own name per mode and re-installs; the
    /// flip round-trip restores the committed pick (the per-mode
    /// memory); and nothing here ever touches a config — the picks
    /// die with the session.
    #[test]
    fn the_theme_session_resolves_flips_and_remembers_per_mode() {
        use crate::tui::theme;

        // The process-wide palette is the session's read — pin it
        // to the dark seat at the head so the assertions read this
        // test's own moves alone (the static is global, the suites'
        // order nobody's contract).
        theme::set_active(theme::Palette::DRACULA);
        let mut session = a_session();
        assert_eq!(
            session.theme_mode,
            theme::ModeState::Dark,
            "bare boots dark pinned"
        );
        assert_eq!(
            session.resolved_name(session.theme_mode.mode()),
            "dracula",
            "the dark default"
        );
        assert_eq!(
            theme::active(),
            theme::Palette::DRACULA,
            "the unit default is the dark seat"
        );

        // THE FLIP: light serves, its default installed.
        session.flip_mode();
        assert_eq!(session.theme_mode, theme::ModeState::Light);
        assert_eq!(
            session.resolved_name(session.theme_mode.mode()),
            "dracula-light"
        );
        assert_eq!(theme::active(), theme::Palette::DRACULA_LIGHT);

        // THE PICK: the session's own name for the light mode —
        // the roster's own name spoken back.
        session.theme_pick[theme::Mode::Light.index()] = Some("dracula-light");
        session.install_theme();
        assert_eq!(
            session.resolved_name(session.theme_mode.mode()),
            "dracula-light"
        );
        assert_eq!(
            session.theme_pick[theme::Mode::Light.index()],
            Some("dracula-light"),
            "the pick rides the mode's own slot"
        );

        // THE PER-MODE MEMORY: flip away and back — the pick
        // restores (the same palette at launch, the LAW is the
        // resolution's order: pick > snapshot > default).
        session.flip_mode();
        assert_eq!(
            session.resolved_name(session.theme_mode.mode()),
            "dracula",
            "the dark mode's own"
        );
        session.flip_mode();
        assert_eq!(session.theme_mode, theme::ModeState::Light);
        assert_eq!(
            session.resolved_name(session.theme_mode.mode()),
            "dracula-light"
        );
        assert_eq!(theme::active(), theme::Palette::DRACULA_LIGHT);

        // THE OTHER MODE'S PICK DOES NOT MOVE THE CURRENT FACE:
        // the pick records for its mode, the active palette stays
        // the current mode's resolution.
        session.theme_pick[theme::Mode::Dark.index()] = Some("dracula");
        assert_eq!(theme::active(), theme::Palette::DRACULA_LIGHT);
        session.flip_mode();
        assert_eq!(
            theme::active(),
            theme::Palette::DRACULA,
            "the flipped-to mode serves its pick"
        );
    }

    /// THE FILE'S STROKE, the session-level law: the setting file's
    /// settled edit swaps the resolution's inputs WHOLE — the snapshot
    /// re-read from the file's truth, the session's own picks CLEARED
    /// (the file overrides the session's flips at that instant), the
    /// mode re-resolved, the active palette re-installed to match.
    #[test]
    fn the_file_s_stroke_swaps_the_inputs_whole_and_clears_the_picks() {
        use crate::tui::theme;

        theme::set_active(theme::Palette::DRACULA);
        let mut session = a_session();
        // A session pick stands — the stroke must sweep it.
        session.theme_pick[theme::Mode::Dark.index()] = Some("gruvbox-dark");
        session.install_theme();
        assert_eq!(
            session.resolved_name(session.theme_mode.mode()),
            "gruvbox-dark"
        );

        // THE STROKE: the file's snapshot carries a light-mode name,
        // the file's mode is light.
        let ui = crate::config::Ui {
            theme: Some(crate::config::UiTheme {
                default: Some(crate::config::DefaultMode::Light),
                light: Some("solarized-light".to_owned()),
                dark: None,
            }),
            ..Default::default()
        };
        let (snapshot, source) = theme::snapshot_of(&ui);
        let mode = theme::state_of(source);
        session.apply_file_theme(snapshot, mode);

        assert_eq!(
            session.theme_mode,
            theme::ModeState::Light,
            "the file's mode"
        );
        assert_eq!(
            session.theme_pick,
            [None, None],
            "the picks cleared — the file is the truth at that instant"
        );
        assert_eq!(
            session.theme_snapshot[theme::Mode::Light.index()],
            Some("solarized-light"),
            "the file's snapshot rides"
        );
        assert_eq!(
            session.resolved_name(session.theme_mode.mode()),
            "solarized-light"
        );
        assert_eq!(
            theme::active(),
            theme::Palette::SOLARIZED_LIGHT,
            "the palette re-installed to the file's resolution"
        );
        theme::set_active(theme::Palette::DRACULA);
    }

    fn prose() -> String {
        strip_warning(&ProcessName::new("hermit"))
    }

    /// THE STRIP'S FACT, the session-level law: an arrival builds the
    /// warning fresh — LATEST-WINS, a mid-walk tenant replaced by a
    /// new head breath (the footer's own assignment shape); a clear
    /// drops the note WHOLE and the stored wake dies with it (the
    /// clear owes no wake — the disappearance law).
    #[test]
    fn the_strip_fact_builds_fresh_and_clears_whole() {
        let mut session = a_session();
        let window = 40;
        let now = tokio::time::Instant::now();

        // The arrival, over a standing mid-walk tenant: the chunk
        // reads from the sentence's head again, and the stored wake
        // is the BREATH — a fresh walker's opening (a stepped tenant
        // would owe a 150ms step instead).
        session.strip_note = Some(Note::new(prose(), now));
        session.rearm_strip_note(window);
        session
            .strip_note
            .as_mut()
            .expect("the tenant stands")
            .advance(window, now);
        session
            .strip_note
            .as_mut()
            .expect("the tenant stands")
            .advance(window, now);
        session.strip_fact(Some(ProcessName::new("hermit")), window, now);
        let walk = session.strip_note.as_ref().expect("the arrival rebuilds");
        assert_eq!(
            walk.visible(window),
            prose().chars().take(window).collect::<String>(),
            "the fresh walk reads from the head"
        );
        assert!(
            session.strip_note_at.expect("the wake stands") > now + Duration::from_secs(2),
            "the fresh walker's first wake is its opening breath"
        );

        // THE CLEAR: the note drops whole — and no wake stands (the
        // ADVANCE GATE's face: nothing owes the loop a tick).
        session.strip_fact(None, window, now);
        assert!(session.strip_note.is_none(), "no walk-out — dropped whole");
        assert_eq!(session.strip_note_at, None, "the clear owes no wake");
    }

    /// THE TWO-TENANT STEP: `advance_carousels` advances whichever
    /// stored deadline is DUE — either tenant alone, and both
    /// together — and never steals a step for the tenant whose
    /// deadline stands (unrelated firings never move a countdown).
    #[test]
    fn the_step_advances_whichever_tenant_is_due() {
        let now = tokio::time::Instant::now();
        let past = now - Duration::from_secs(1);
        let future = now + Duration::from_secs(30);
        let footer_window = footer_printable(80) as usize - 2;
        let walker = "abcdefgh".repeat(30);

        // The footer due alone: its seat moves, the strip's stands.
        let mut session = a_session();
        session.note = Some(Note::new(walker.clone(), now));
        session.strip_note = Some(Note::new(prose(), now));
        session.advance_at = Some(past);
        session.strip_note_at = Some(future);
        let strip_before = session
            .strip_note
            .as_ref()
            .expect("strip tenant")
            .visible(40);
        session.advance_carousels(now, 40);
        let footer_after = session
            .note
            .as_ref()
            .expect("footer")
            .visible(footer_window);
        assert_ne!(footer_after, walker, "the due footer walked");
        assert_eq!(
            session
                .strip_note
                .as_ref()
                .expect("strip tenant")
                .visible(40),
            strip_before,
            "the standing deadline stole no step"
        );

        // The strip due alone: its breath spent — the stored wake is
        // a STEP now, not a breath (the walk began).
        let mut session = a_session();
        session.strip_note = Some(Note::new(prose(), now));
        session.strip_note_at = Some(past);
        session.advance_carousels(now, 40);
        assert!(
            session.strip_note_at.expect("the wake stands") < now + Duration::from_secs(1),
            "the step's wake — a breath would stand seconds away"
        );

        // BOTH due: both advance in one firing, each re-deriving its
        // own stored wake.
        let mut session = a_session();
        session.note = Some(Note::new(walker, now));
        session.strip_note = Some(Note::new(prose(), now));
        session.advance_at = Some(past);
        session.strip_note_at = Some(past);
        session.advance_carousels(now, 40);
        assert!(
            session.advance_at.is_some() && session.strip_note_at.is_some(),
            "both tenants re-derived their stored wakes"
        );
        assert!(
            session.strip_note_at.expect("the strip's wake") < now + Duration::from_secs(1),
            "the strip's breath spent too"
        );
    }
}
