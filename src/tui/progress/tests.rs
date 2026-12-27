//! The progress dialog's unit pins: the pure row face, the
//! dialog's throb (title and rows in step), and the TestBackend
//! glass — extracted beside the module (the house tests-file
//! pattern) so the file law holds.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Color;
use ratatui::style::Modifier;

use super::Dialog;
use super::Outcome;
use super::ProgressSeed;
use super::THROB_STEP;
use super::glass_color;
use super::rows;
use super::summary_row;
use crate::cli::glyphs::Glyphs;
use crate::entity::PresetName;
use crate::entity::ProcessName;
use crate::entity::State;
use crate::tui::hint::HintHit;
use crate::tui::hint::HintSink;
use crate::tui::hint::HintSurface;
use crate::wire::ProcessSummary;

fn render_dialog(
    dialog: &mut Dialog,
    frame: &mut ratatui::Frame,
    summaries: &[ProcessSummary],
    glyphs: &Glyphs,
) -> Vec<(ratatui::layout::Rect, HintHit)> {
    let mut hits = Vec::new();
    let mut sink = HintSink::new(HintSurface::ProgressHint, None, true, &mut hits);
    dialog.render(frame, frame.area(), summaries, glyphs, &mut sink);
    hits
}

fn summary(name: &str, state: State) -> ProcessSummary {
    ProcessSummary {
        name: ProcessName::new(name),
        state,
        health: crate::entity::Health::None,
        geometry: crate::wire::ScreenGeometry {
            rows: 24,
            cols: 80,
            scrollback_capacity: crate::config::DEFAULT_SCROLLBACK_CAPACITY,
        },
        pid: None,
        uptime_ms: None,
        restarts: 0,
        last_death: None,
        pinned: false,
        active_preset: None,
        default_pin_preset: PresetName::new("default"),
        default_dep_preset: PresetName::new("default"),
        presets: vec![crate::wire::PresetSummary {
            name: PresetName::new("default"),
            depends_on: Vec::new(),
            deferred: false,
        }],
        depends_on: Vec::new(),
        cyclic: Vec::new(),
        deferred: false,
        cwd: None,
    }
}

fn name(line: &ratatui::text::Line<'_>) -> String {
    line.spans
        .iter()
        .map(|span| span.content.to_string())
        .collect()
}

/// The whole screen as rows of symbols — the drawn truth.
fn screen(terminal: &Terminal<TestBackend>) -> Vec<String> {
    let area = terminal.backend().buffer().area;
    (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| terminal.backend().buffer()[(x, y)].symbol())
                .collect()
        })
        .collect()
}

fn seed(
    verb: &str,
    roots: &[&str],
) -> (
    ProgressSeed,
    tokio::sync::watch::Sender<Option<super::Outcome>>,
) {
    let (sender, concluded) = tokio::sync::watch::channel(None);
    (
        ProgressSeed {
            verb: verb.to_owned(),
            roots: roots.iter().map(|name| ProcessName::new(*name)).collect(),
            concluded,
        },
        sender,
    )
}

/// The glass nests the closure: the affected root's dep rides one
/// indent deep — the prefix icon colored by the strip's state
/// palette, the facts dim, the absent facts spending no cells. The
/// thin adapter's own pin: the affected set piped into the
/// dashboard's ownership tree, the wider membership riding.
#[test]
fn the_tree_nests_the_closure_and_the_facts_dim() {
    let mut api = summary("api", State::Alive);
    api.active_preset = Some(PresetName::new("production"));
    api.pid = Some(52);
    api.depends_on = vec![ProcessName::new("postgres")];
    let mut postgres = summary("postgres", State::Alive);
    postgres.active_preset = Some(PresetName::new("default"));
    postgres.pid = Some(7);
    let summaries = vec![api, postgres];

    let lines = rows(&summaries, &[ProcessName::new("api")], &Glyphs::ASCII, 0);

    assert_eq!(lines.len(), 3, "heading, root and dep: {lines:?}");
    assert!(name(&lines[0]).starts_with("── processes ──"));
    let lines = &lines[1..];
    assert_eq!(name(&lines[0]), "● api · [production] · alive · pid 52");
    assert_eq!(
        name(&lines[1]),
        "  ● postgres · [default] · alive · pid 7",
        "one indent per depth: {:?}",
        name(&lines[1])
    );
    // The icon speaks the strip's palette (alive green); the name
    // carries no style; the facts are dim (spans: indent, icon,
    // name, separator, fact).
    assert_eq!(lines[0].spans[1].style.fg, Some(Color::Green));
    assert_eq!(lines[0].spans[2].style, ratatui::style::Style::new());
    assert_eq!(
        lines[0].spans[4].style.add_modifier,
        Modifier::DIM,
        "every fact after the name is dim"
    );
}

/// An idle cast member — the glass's WIDER membership: an affected
/// `Idle` root renders from the first beat (`All` admits the world
/// the dashboard's `Living` face excludes), and no preset, no pid —
/// the row is the icon, the name, the state word, nothing else.
#[test]
fn an_idle_row_spends_no_cells_on_absent_facts() {
    let api = summary("api", State::Idle);
    let lines = rows(&[api], &[ProcessName::new("api")], &Glyphs::ASCII, 0);
    assert_eq!(name(&lines[1]), "◌ api · idle");
}

/// An in-flight row throbs on the beat: the resting hollow at even
/// ticks, the beating fisheye at odd — the state word unmoved, the
/// glyph riding the state's own style throughout.
#[test]
fn an_in_flight_row_throbs_on_the_beat() {
    let api = summary("api", State::Rising);
    let at_rest = rows(
        std::slice::from_ref(&api),
        &[ProcessName::new("api")],
        &Glyphs::ASCII,
        0,
    );
    let at_beat = rows(&[api], &[ProcessName::new("api")], &Glyphs::ASCII, 1);
    assert_eq!(name(&at_rest[1]), "○ api · rising");
    assert_eq!(name(&at_beat[1]), "◉ api · rising", "one pulse, one flip");
    // The frame changes; the color does not — the state's own
    // style (rising speaks the transit family) rides both frames.
    assert_eq!(at_rest[1].spans[1].style, at_beat[1].spans[1].style);
}

/// The swap's vanish law, pinned at the pure layer: the same
/// roots over CHANGED dep edges rebuild different rows — the old
/// preset's dropped dep simply leaves (the live render follows
/// without a close or a reopen).
#[test]
fn changed_edges_rebuild_the_rows() {
    let mut api = summary("api", State::Alive);
    api.depends_on = vec![ProcessName::new("postgres")];
    let postgres = summary("postgres", State::Alive);
    let mut swapped = summary("api", State::Alive);
    swapped.depends_on = vec![ProcessName::new("redis")];
    let redis = summary("redis", State::Alive);
    let roots = [ProcessName::new("api")];

    let before = rows(&[api, postgres], &roots, &Glyphs::ASCII, 0);
    let after = rows(&[swapped, redis], &roots, &Glyphs::ASCII, 1);

    assert!(name(&before[2]).contains("postgres"));
    assert!(
        name(&after[2]).contains("redis"),
        "the old dep's row vanished: {:?}",
        name(&after[2])
    );
    assert!(!name(&after[2]).contains("postgres"));
}

/// THE CORPSE'S DIALOG (the wider membership): a restart-of-corpse
/// glass still shows the corpse — its row roots and speaks the
/// crashed word — and its deps nest beneath (under `All` the walk
/// renders whatever it touches). A root the snapshot lost stays
/// silent, never a panic.
#[test]
fn a_corpses_restart_shows_the_corpse_and_nests_its_deps() {
    let mut api = summary(
        "api",
        State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
    );
    api.depends_on = vec![ProcessName::new("postgres")];
    let postgres = || summary("postgres", State::DepsFailed);
    let lines = rows(
        &[api, postgres()],
        &[ProcessName::new("api")],
        &Glyphs::ASCII,
        0,
    );
    assert_eq!(
        lines.len(),
        3,
        "heading, corpse and its held dep: {lines:?}"
    );
    let lines = &lines[1..];
    let text = name(&lines[0]);
    assert!(
        text.contains("api") && text.contains("crashed"),
        "the corpse's row speaks its state word: {text:?}"
    );
    assert!(
        name(&lines[1]).contains("postgres"),
        "the held dep nests beneath the corpse: {:?}",
        name(&lines[1])
    );

    // The snapshot lost the root: only the heading remains.
    let ghost = rows(
        &[postgres()],
        &[ProcessName::new("ghost")],
        &Glyphs::ASCII,
        0,
    );
    assert_eq!(ghost.len(), 1);
    assert_eq!(name(&ghost[0]), "── processes ──");
}

#[test]
fn only_the_circle_adds_bold_across_states_and_ticks() {
    use crate::entity::CrashReason;
    use crate::entity::DegradedReason;
    use crate::tui::monitor::state_style;
    for state in [
        State::Idle,
        State::Banished,
        State::Alive,
        State::Dying,
        State::Rising,
        State::Summoning,
        State::Restarting,
        State::RetryingDeps,
        State::SwappingPreset(PresetName::new("default")),
        State::DepsFailed,
        State::Degraded(DegradedReason::Check),
        State::Crashed(CrashReason::SpawnFailed),
    ] {
        let process = summary("api", state.clone());
        for tick in [0, 1] {
            let row = summary_row(&process, 0, &Glyphs::ASCII, tick, false);
            assert_eq!(
                row.spans[1].content,
                crate::cli::glyphs::animated_glyph(&state, tick)
            );
            assert_eq!(
                row.spans[1].style,
                state_style(state.clone()).add_modifier(Modifier::BOLD)
            );
            assert_eq!(row.spans[2].style, ratatui::style::Style::new());
            assert_eq!(row.spans[4].style.add_modifier, Modifier::DIM);
        }
    }
}

/// The dialog's rows throb in step with the title: an in-flight
/// cast member's glyph flips across the pulses, and rests at the
/// conclusion — where the title wears the terminal, the glass's pulse stills.
#[test]
fn the_rows_throb_with_the_title_and_rest_at_the_conclusion() {
    let (dialog_seed, sender) = seed("restart", &["doomed"]);
    let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);

    let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");
    let summaries = vec![summary("doomed", State::Rising)];
    // One body row + borders = 3 rows, centered in 12 → glass
    // rows 4..7: the title riding row 4, the body row 5.
    let row_of = |dialog: &mut Dialog, terminal: &mut Terminal<TestBackend>| {
        let frame = terminal
            .draw(|frame| {
                let _ = render_dialog(dialog, frame, &summaries, &Glyphs::ASCII);
            })
            .expect("the dialog renders");
        crate::tui::assert_bold_circles(frame.buffer);
        (0..frame.buffer.area.width)
            .map(|x| frame.buffer[(x, 6)].symbol())
            .collect::<String>()
    };

    let resting = row_of(&mut dialog, &mut terminal);
    assert!(
        resting.contains("○ doomed · rising"),
        "the open walks the resting frame: {resting:?}"
    );

    // One pulse: the row's glyph flips with the title's.
    dialog.advance();
    let pulsed = row_of(&mut dialog, &mut terminal);
    assert!(
        pulsed.contains("◉ doomed · rising"),
        "one pulse flips the row: {pulsed:?}"
    );

    // The conclusion: the row rests again — the pulse leaves with
    // the walk, the glass keeps living.
    sender
        .send(Some(Outcome::Succeeded))
        .expect("the pump fires the watch");
    let stilled = row_of(&mut dialog, &mut terminal);
    assert!(
        stilled.contains("○ doomed · rising"),
        "the conclusion stills the row: {stilled:?}"
    );
}

/// The title: the verb and the targets while the walk runs (the
/// throbber glyph riding first and MOVING with each pulse), the
/// glyph gone at the conclusion.
#[test]
fn the_title_names_the_operation_and_the_verdict_wears_the_terminal() {
    let (dialog_seed, sender) = seed("pin", &["api", "web"]);
    let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);

    let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");
    let summaries = vec![summary("api", State::Idle), summary("web", State::Idle)];
    // Two body rows + borders = 4 rows, centered in 12 → glass
    // rows 4..8, the title riding row 4.
    let title_row = |dialog: &mut Dialog, terminal: &mut Terminal<TestBackend>| {
        let frame = terminal
            .draw(|frame| {
                let _ = render_dialog(dialog, frame, &summaries, &Glyphs::ASCII);
            })
            .expect("the dialog renders");
        (0..frame.buffer.area.width)
            .map(|x| frame.buffer[(x, 3)].symbol())
            .collect::<String>()
    };

    let still = title_row(&mut dialog, &mut terminal);
    assert!(
        still.contains("- pin · api, web"),
        "the glyph rides first: {still:?}"
    );
    // One pulse: the glyph moves — the title is the walk's pulse.
    dialog.advance();
    let pulsed = title_row(&mut dialog, &mut terminal);
    assert!(
        pulsed.contains("\\ pin · api, web") && !pulsed.contains("- pin"),
        "the pulse moves the glyph: {pulsed:?}"
    );

    // The conclusion: the face's TERMINAL swaps in — the plain
    // column's checkmark riding first, the verb and targets beside —
    // and the glass stays live (the next test pins that). The
    // throbber never disappears at the end: a walk that landed keeps
    // speaking.
    sender
        .send(Some(Outcome::Succeeded))
        .expect("the pump fires the watch");
    let stilled = title_row(&mut dialog, &mut terminal);
    assert!(
        stilled.contains("\u{2714} pin · api, web "),
        "the verdict wears the terminal glyph: {stilled:?}"
    );
    assert!(
        !stilled.contains("- pin")
            && !stilled.contains("\\ pin")
            && !stilled.contains("| pin")
            && !stilled.contains("/ pin"),
        "no cycle stroke rides the landed title: {stilled:?}"
    );
}

/// The themed face colors its glyph: a rolled NERD face's first
/// tick rides the title IN its color — the glass crossing's one
/// span owns the glyph, the words stay plain.
#[test]
fn the_themed_title_colors_the_glyph() {
    let (dialog_seed, _sender) = seed("pin", &["api"]);
    let mut dialog = Dialog::new(dialog_seed, &Glyphs::NERD);
    let face = dialog.face;
    let want = glass_color(face.color(0).expect("the themed face carries a color"));
    let glyph = face.glyphs[0].to_string();

    let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");
    let summaries = vec![summary("api", State::Idle)];
    let frame = terminal
        .draw(|frame| {
            let _ = render_dialog(&mut dialog, frame, &summaries, &Glyphs::NERD);
        })
        .expect("the dialog renders");
    // The title rides row 4 (two body rows + borders, centered in
    // 12) — find the glyph's cell among it.
    let cells: Vec<_> = (0..frame.buffer.area.width)
        .map(|x| {
            let cell = &frame.buffer[(x, 4)];
            (cell.symbol().to_string(), cell.style())
        })
        .collect();
    let (_, style) = cells
        .iter()
        .find(|(symbol, _)| symbol == &glyph)
        .expect("the face's first glyph rides the title");
    assert_eq!(
        style.fg,
        Some(want),
        "the glyph rides in the face's color: {style:?}"
    );
    // The words after the glyph stay plain — the color is the
    // throbber's, not the sentence's. The cell two past the glyph
    // is the verb's first letter (one blank separates them).
    let hit_index = cells
        .iter()
        .position(|(symbol, _)| symbol == &glyph)
        .expect("the face's first glyph rides the title");
    let verb_cell = cells
        .get(hit_index + 2)
        .expect("the verb follows the glyph");
    assert_ne!(
        verb_cell.1.fg,
        Some(want),
        "the verb stays out of the face's color: {:?}",
        verb_cell.1
    );
}

/// THE LIVE LAW: the rows track the hub — before AND after the
/// conclusion. No frame is captured at the walk's terminal; the
/// world's further motion repaints the glass like any other beat.
#[test]
fn the_rows_track_the_hub_before_and_after_the_conclusion() {
    let (dialog_seed, sender) = seed("pin", &["api"]);
    let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);
    let mut terminal = Terminal::new(TestBackend::new(60, 12)).expect("the test terminal");

    // Live: api idle, the row says so.
    let idle = vec![summary("api", State::Idle)];
    terminal
        .draw(|frame| {
            let _ = render_dialog(&mut dialog, frame, &idle, &Glyphs::ASCII);
        })
        .expect("the live dialog renders");
    let live = screen(&terminal);
    assert!(
        live.iter().any(|row| row.contains("◌ api · idle")),
        "the live row tracks the hub: {live:?}"
    );

    // The conclusion lands, then the hub moves (api rises): the
    // risen row repaints the glass — the conclusion captured
    // nothing.
    let mut alive = summary("api", State::Alive);
    alive.pid = Some(99);
    alive.active_preset = Some(PresetName::new("default"));
    sender
        .send(Some(Outcome::Succeeded))
        .expect("the pump fires the watch");
    let risen = vec![alive];
    terminal
        .draw(|frame| {
            let _ = render_dialog(&mut dialog, frame, &risen, &Glyphs::ASCII);
        })
        .expect("the risen dialog renders");
    let risen_screen = screen(&terminal);
    assert!(
        risen_screen
            .iter()
            .any(|row| row.contains("● api · [default] · alive · pid 99")),
        "the rows kept tracking past the conclusion: {risen_screen:?}"
    );

    // And the world keeps moving: a death repaints too.
    let corpse = vec![summary(
        "api",
        State::Crashed(crate::entity::CrashReason::Exited(Some(1))),
    )];
    terminal
        .draw(|frame| {
            let _ = render_dialog(&mut dialog, frame, &corpse, &Glyphs::ASCII);
        })
        .expect("the corpse dialog renders");
    let corpse_row = screen(&terminal);
    assert!(
        corpse_row.iter().any(|row| row.contains("api · crashed")),
        "the rows speak the world's further motion: {corpse_row:?}"
    );
}

/// The pulse: `advance` counts while the walk runs and reports
/// done the moment the conclusion lands — the loop disarms and
/// the quiet world draws nothing.
#[test]
fn the_pulse_counts_while_live_and_stills_at_the_conclusion() {
    assert_eq!(
        THROB_STEP.as_millis(),
        120,
        "the cadence is the dialog's own"
    );
    let (dialog_seed, sender) = seed("restart", &["api"]);
    let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);
    assert!(dialog.advance(), "live");
    assert!(dialog.advance(), "live");

    sender
        .send(Some(Outcome::Failed))
        .expect("the pump fires the watch");
    assert!(!dialog.advance(), "the conclusion disarms the pulse");
}

/// The glass: content-fit and centered — the choosers'
/// arithmetic, no highlight gutter — and the world outside it
/// untouched.
#[test]
fn the_glass_is_content_fit_and_centered() {
    let (dialog_seed, _sender) = seed("pin", &["api"]);
    let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);
    let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("the test terminal");
    let summaries = vec![summary("api", State::Idle)];
    let frame = terminal
        .draw(|frame| {
            let _ = render_dialog(&mut dialog, frame, &summaries, &Glyphs::ASCII);
        })
        .expect("the dialog renders");
    let screen = frame.buffer;

    // One row of body + borders = 3 rows, centered in 8 → glass
    // rows 2..5: the title rides row 2, the topmost and
    // bottommost rows stay bare.
    assert_eq!(screen[(0, 0)].symbol(), " ");
    assert_eq!(screen[(0, 7)].symbol(), " ");
    let title: String = (0..screen.area.width)
        .map(|x| screen[(x, 2)].symbol())
        .collect();
    assert!(
        title.contains("╓") && title.contains("╖") && title.contains("- pin · api"),
        "the glass fits its content, the throbber in the border: {title:?}"
    );
}

/// The close hint: `esc close` rides the bottom border's right
/// corner, dim like the rows' facts — and stays through the
/// conclusion (Esc is the close, live walk or not).
#[test]
fn the_bottom_border_hints_esc_close() {
    let (dialog_seed, sender) = seed("pin", &["api"]);
    let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);
    let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("the test terminal");
    let summaries = vec![summary("api", State::Idle)];

    let hint_row = |dialog: &mut Dialog, terminal: &mut Terminal<TestBackend>| {
        terminal
            .draw(|frame| {
                let _ = render_dialog(dialog, frame, &summaries, &Glyphs::ASCII);
            })
            .expect("the dialog renders");
        let screen = screen(terminal);
        let y = screen
            .iter()
            .position(|row| row.contains('╙'))
            .expect("the bottom border row");
        (screen[y].clone(), y)
    };

    let (row, y) = hint_row(&mut dialog, &mut terminal);
    assert!(
        row.trim_end().ends_with("esc close ╜"),
        "the hint rides the bottom border's right corner: {row:?}"
    );
    // The template's own face: the key speaks white, the action
    // recedes dim — the hint guides, it does not shout.
    let at = row.find("esc close").expect("the hint's first byte");
    // The box glyphs before the hint are one CELL each though
    // multi-BYTE — the buffer wants the cell index.
    let x = row[..at].chars().count() as u16;
    assert_eq!(
        terminal.backend().buffer()[(x, y as u16)].style().fg,
        Some(ratatui::style::Color::White),
        "the key speaks white: {:?}",
        terminal.backend().buffer()[(x, y as u16)].style()
    );
    let action = x + "esc ".chars().count() as u16;
    assert!(
        terminal.backend().buffer()[(action, y as u16)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the action recedes dim: {:?}",
        terminal.backend().buffer()[(action, y as u16)].style()
    );

    // The conclusion swaps the throbber to its terminal, not the hint.
    sender
        .send(Some(Outcome::Failed))
        .expect("the pump fires the watch");
    let (row, _) = hint_row(&mut dialog, &mut terminal);
    assert!(
        row.trim_end().ends_with("esc close ╜"),
        "the hint outlives the conclusion: {row:?}"
    );
}

/// A dropped conclusion sender (a pump that died without its
/// verdict) is a story that will never continue: the throbber swaps
/// to the failure terminal rather than spinning over a dead walk —
/// the honest face for a story that ended without its ending.
/// (`has_changed` serves as the closed-sentinel only — the value
/// read beside it is the truth.)
#[tokio::test]
async fn a_dropped_pump_lands_the_failure_terminal() {
    let (dialog_seed, sender) = seed("pin", &["api"]);
    let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);
    drop(sender);
    assert!(!dialog.advance(), "the dropped pump disarmed the pulse");
    let outcome = dialog.outcome();
    assert_eq!(
        outcome,
        Some(Outcome::Failed),
        "the dropped pump wears the failure face"
    );
}

/// THE BRACKET TEMPLATE (item 57): the row fact speaks `[<name>]` —
/// the shared builder (the dashboard's tree rows are the SAME rows),
/// the `preset ` prefix retired from every TUI surface; the pin
/// suffix still hugs the name ahead of the bracketed fact.
#[test]
fn the_row_facts_speak_the_bracket_template() {
    let mut api = summary("api", State::Alive);
    api.pinned = true;
    api.pid = Some(4211);
    api.active_preset = Some(PresetName::new("production"));

    let text = name(&summary_row(&api, 0, &Glyphs::ASCII, 0, false));
    assert!(
        text.contains("api * · [production] · alive"),
        "the pinned row's fact wears brackets: {text:?}"
    );
    assert!(
        !text.contains("preset"),
        "the prefix dialect is gone from the row: {text:?}"
    );
}

/// THE CAPPED GLASS AND SCROLL SEAT: a tall walk caps at 20 cells
/// (18 inner rows) on a tall screen and clamps to `area.height` on a
/// short one; overflowing advertises `↑/↓ scroll · esc close` (with
/// clickable Up/Down/Esc hint targets), windows the rows by `scroll`,
/// and clamps over-scrolling to the tail.
#[test]
fn the_progress_dialog_caps_at_twenty_and_scrolls_when_overflowing() {
    let names: Vec<String> = (0..25).map(|i| format!("svc-{i:02}")).collect();
    let root_refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let summaries: Vec<ProcessSummary> = names.iter().map(|n| summary(n, State::Alive)).collect();

    let (dialog_seed, _sender) = seed("pin", &root_refs);
    let mut dialog = Dialog::new(dialog_seed, &Glyphs::ASCII);

    // Tall screen (40 rows): caps at 20 cells (18 inner rows),
    // overflowing advertises scroll + close and records Up/Down/Esc.
    let mut terminal = Terminal::new(TestBackend::new(80, 40)).expect("the test terminal");
    let mut hits = Vec::new();
    terminal
        .draw(|frame| {
            hits = render_dialog(&mut dialog, frame, &summaries, &Glyphs::ASCII);
        })
        .expect("render");
    let glass = dialog.glass.expect("glass recorded");
    assert_eq!(
        glass.height,
        crate::tui::modal::DIALOG_MAX_HEIGHT,
        "25 rows cap at 20 cells on a 40-row screen"
    );
    let rows_0 = screen(&terminal);
    assert_eq!(
        terminal.backend().buffer()[(glass.right() - 1, glass.y)].symbol(),
        "\u{2512}"
    );
    let body_0 = &rows_0[(glass.y as usize + 1)..(glass.y + glass.height - 1) as usize];
    assert_eq!(body_0.len(), 18, "20-cell glass holds 18 inner rows");
    assert!(
        body_0.iter().any(|r| r.contains("svc-00")),
        "top row visible at scroll 0"
    );
    assert!(
        body_0.iter().any(|r| r.contains("svc-16")),
        "18th row visible at scroll 0"
    );
    assert!(
        body_0.iter().all(|r| !r.contains("svc-17")),
        "19th row lies below the capped viewport"
    );
    assert!(
        rows_0[(glass.y + glass.height - 1) as usize]
            .trim_end()
            .ends_with("↑/↓ scroll · esc close ╜"),
        "overflowing corner advertises scroll + close: {rows_0:?}"
    );
    let keys: Vec<crossterm::event::KeyCode> = hits.iter().map(|(_, h)| h.key).collect();
    assert_eq!(
        keys,
        vec![
            crossterm::event::KeyCode::Up,
            crossterm::event::KeyCode::Down,
            crossterm::event::KeyCode::Esc,
        ],
        "overflowing progress corner records Up/Down/Esc targets"
    );

    // Over-scroll clamps to the tail (26 - 18 = 8), revealing svc-24
    // and hiding svc-00..svc-06 in the body.
    dialog.scroll = 999;
    terminal
        .draw(|frame| {
            let _ = render_dialog(&mut dialog, frame, &summaries, &Glyphs::ASCII);
        })
        .expect("render clamped");
    assert_eq!(dialog.scroll, 8, "scroll clamps to rows - view");
    let rows_tail = screen(&terminal);
    let body_tail = &rows_tail[(glass.y as usize + 1)..(glass.y + glass.height - 1) as usize];
    assert!(
        body_tail.iter().any(|r| r.contains("svc-07")),
        "first visible tail row"
    );
    assert!(
        body_tail.iter().any(|r| r.contains("svc-24")),
        "last row visible at tail"
    );
    assert!(
        body_tail.iter().all(|r| !r.contains("svc-06")),
        "scrolled-past rows hidden from the body"
    );

    // Short screen (10 rows): clamps to area.height (8 inner rows).
    let mut short = Terminal::new(TestBackend::new(80, 10)).expect("short terminal");
    dialog.scroll = 0;
    short
        .draw(|frame| {
            let _ = render_dialog(&mut dialog, frame, &summaries, &Glyphs::ASCII);
        })
        .expect("render short");
    assert_eq!(
        dialog.glass.expect("glass").height,
        10,
        "clamps to area.height when shorter than 20"
    );

    // Fitting walk (18 rows = 20 cells): no overflow, esc close alone.
    let fit_names: Vec<&str> = root_refs[..17].to_vec();
    let (fit_seed, _sender) = seed("pin", &fit_names);
    let mut fit_dialog = Dialog::new(fit_seed, &Glyphs::ASCII);
    let mut fit_hits = Vec::new();
    terminal
        .draw(|frame| {
            fit_hits = render_dialog(&mut fit_dialog, frame, &summaries, &Glyphs::ASCII);
        })
        .expect("render exact fit");
    assert_eq!(fit_dialog.glass.expect("glass").height, 20);
    let rows_fit = screen(&terminal);
    assert!(
        rows_fit.iter().all(|r| !r.contains("↑/↓ scroll")),
        "exact 18-row fit does not advertise scroll"
    );
    assert_eq!(
        fit_hits.iter().map(|(_, h)| h.key).collect::<Vec<_>>(),
        vec![crossterm::event::KeyCode::Esc],
        "non-overflowing progress records Esc alone"
    );
}

#[test]
fn summary_row_marks_deferred_processes_in_dim() {
    let mut sidecar = summary("sidecar", State::Alive);
    sidecar.deferred = true;
    let line = super::summary_row(&sidecar, 0, &Glyphs::ASCII, 0, false);
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(text, "● sidecar · alive · deferred");
    let deferred_span = line
        .spans
        .iter()
        .find(|s| s.content.as_ref() == "deferred")
        .expect("deferred span");
    assert!(
        deferred_span
            .style
            .add_modifier
            .contains(ratatui::style::Modifier::DIM),
        "deferred marker wears DIM"
    );
}
