//! The operations feed's and summary dialog's unit pins — the
//! fact wakes, the seed, the heading law, the terminal glyph, the
//! separator, the glass — extracted beside the module (the house
//! tests-file pattern) so the file law holds.

use super::FeedWake;
use super::OperationView;
use super::OperationsFeed;
use crate::error::client::ClientError;
use crate::rpc::sse::SseEvent;

/// The registry entry's JSON, exactly as the daemon writes it —
/// a restart over `api`, the stage-less registered instant.
fn operation_json(id: u64) -> String {
    format!(
        r#"{{"id":{id},"kind":"restart","targets":[{{"name":"api","preset":null}}],"stage":null,"registered_at":"2026-01-01T00:00:00Z"}}"#
    )
}

fn sse(name: &str, data: &str) -> Result<SseEvent, ClientError> {
    Ok(SseEvent {
        name: String::from(name),
        data: String::from(data),
    })
}

fn feed(frames: Vec<Result<SseEvent, ClientError>>) -> OperationsFeed {
    OperationsFeed::new(Box::pin(tokio_stream::iter(frames)))
}

/// The entry behind the JSON — the parsed [`OperationView`] the
/// wakes carry, so the pins compare facts not strings.
fn view(id: u64) -> OperationView {
    serde_json::from_str(&operation_json(id)).expect("the fixture decodes")
}

/// THE SUMMARY DIALOG'S fixture: a registry entry over `api` —
/// the section pins' stand-in (the feed's own JSON shape).
fn entry(id: u64, kind: &str, targets: &[&str]) -> OperationView {
    let targets = targets
        .iter()
        .map(|name| format!(r#"{{"name":"{name}","preset":null}}"#))
        .collect::<Vec<_>>()
        .join(",");
    serde_json::from_str(&format!(
        r#"{{"id":{id},"kind":"{kind}","targets":[{targets}],"stage":null,"registered_at":"2026-01-01T00:00:00Z"}}"#
    ))
    .expect("the fixture decodes")
}

/// THE SEED-ON-CONNECT AND THE MEMBERSHIP'S WALK: the snapshot
/// frame seeds the entries whole (an operation already running
/// when the window boots seeds from frame one), a registration
/// pushes, a conclusion removes, and the stream's end retires the
/// arm — the wake the loop empties its mirror on.
#[tokio::test]
async fn the_snapshot_seeds_the_entries_and_the_changes_walk_them() {
    let mut operations = feed(vec![
        sse(
            "operations-snapshot",
            &format!("[{},{}]", operation_json(1), operation_json(2)),
        ),
        sse(
            "operations",
            &format!(
                r#"{{"type":"registered","operation":{}}}"#,
                operation_json(3)
            ),
        ),
        sse(
            "operations",
            r#"{"type":"concluded","id":1,"terminal":{"success":{"restart":{"name":"api","attempt":2}}}}"#,
        ),
    ]);

    assert_eq!(
        operations.wait().await,
        FeedWake::Seeded {
            entries: vec![view(1), view(2)],
            opened: true,
        },
        "the seed is the snapshot's whole list — the session's opening"
    );
    assert_eq!(
        operations.wait().await,
        FeedWake::Registered {
            entry: view(3),
            opened: false,
        },
        "a registration pushes — the same session's face"
    );
    assert_eq!(
        operations.wait().await,
        FeedWake::Concluded {
            id: 1,
            terminal: crate::wire::WalkProgress::Success(crate::wire::WalkReceipt::Restart(
                crate::wire::RestartResponse {
                    name: crate::entity::ProcessName::new("api"),
                    attempt: 2,
                }
            )),
        },
        "a conclusion removes the entry, the terminal riding whole"
    );
    assert_eq!(
        operations.wait().await,
        FeedWake::Ended,
        "the stream's end retires the arm"
    );
}

/// A STAGE FRAME MOVES NOTHING AND A LYING FRAME STRANDS
/// NOTHING: two progress frames and an undecodable frame between
/// the seed and the next true change produce NO wake of their
/// own — the next fact the loop hears is the registration's.
/// A conclusion for an already-forgotten id removes nothing —
/// the mirror never strands. And the registry risen from empty
/// AGAIN opens a NEW session — the walk-face's second roll.
#[tokio::test]
async fn a_progress_frame_moves_nothing_and_a_lying_frame_strands_nothing() {
    let mut operations = feed(vec![
        sse("operations-snapshot", &format!("[{}]", operation_json(1))),
        sse(
            "operations",
            r#"{"type":"progress","id":1,"stage":"waiting-kill"}"#,
        ),
        sse(
            "operations",
            r#"{"type":"progress","id":1,"stage":"waiting-spawn"}"#,
        ),
        sse("operations", "{not json"),
        sse(
            "operations",
            &format!(
                r#"{{"type":"registered","operation":{}}}"#,
                operation_json(2)
            ),
        ),
        sse(
            "operations",
            r#"{"type":"concluded","id":99,"terminal":{"failure":{"node":"api","reason":"the check lied"}}}"#,
        ),
        // The registry EMPTIES for real — both entries conclude —
        // so the next registration rises from empty: the second
        // session's opening, the walk-face's second roll.
        sse(
            "operations",
            r#"{"type":"concluded","id":1,"terminal":{"success":{"restart":{"name":"api","attempt":1}}}}"#,
        ),
        sse(
            "operations",
            r#"{"type":"concluded","id":2,"terminal":{"success":{"restart":{"name":"api","attempt":2}}}}"#,
        ),
        sse(
            "operations",
            &format!(
                r#"{{"type":"registered","operation":{}}}"#,
                operation_json(3)
            ),
        ),
    ]);

    assert_eq!(
        operations.wait().await,
        FeedWake::Seeded {
            entries: vec![view(1)],
            opened: true,
        },
        "the seed"
    );
    // The two stage frames and the lie are consumed INSIDE this
    // wait: the next wake is the registration's fact, not a
    // stage echo.
    assert_eq!(
        operations.wait().await,
        FeedWake::Registered {
            entry: view(2),
            opened: false,
        },
        "progress wakes nothing; a lying frame is warned and skipped"
    );
    assert_eq!(
        operations.wait().await,
        FeedWake::Concluded {
            id: 99,
            terminal: crate::wire::WalkProgress::Failure {
                node: crate::entity::ProcessName::new("api"),
                reason: String::from("the check lied"),
            },
        },
        "the forgotten id's conclusion removes nothing, the verdict riding"
    );
    assert_eq!(
        operations.wait().await,
        FeedWake::Concluded {
            id: 1,
            terminal: crate::wire::WalkProgress::Success(crate::wire::WalkReceipt::Restart(
                crate::wire::RestartResponse {
                    name: crate::entity::ProcessName::new("api"),
                    attempt: 1,
                }
            )),
        },
        "a real conclusion removes its entry"
    );
    assert_eq!(
        operations.wait().await,
        FeedWake::Concluded {
            id: 2,
            terminal: crate::wire::WalkProgress::Success(crate::wire::WalkReceipt::Restart(
                crate::wire::RestartResponse {
                    name: crate::entity::ProcessName::new("api"),
                    attempt: 2,
                }
            )),
        },
        "the registry empties — the session retires"
    );
    assert_eq!(
        operations.wait().await,
        FeedWake::Registered {
            entry: view(3),
            opened: true,
        },
        "the registry risen from empty again — a NEW session opens"
    );
}

/// AN EMPTY SEED OPENS NOTHING: the snapshot's empty list plants
/// the mirror at empty with no session behind it — the boundary
/// stays shut, the walk-face unrolled. The FIRST registration
/// onto that empty registry is the opening the arm re-rolls on.
#[tokio::test]
async fn an_empty_seed_opens_nothing_and_the_first_registration_opens() {
    let mut operations = feed(vec![
        sse("operations-snapshot", "[]"),
        sse(
            "operations",
            &format!(
                r#"{{"type":"registered","operation":{}}}"#,
                operation_json(1)
            ),
        ),
    ]);

    assert_eq!(
        operations.wait().await,
        FeedWake::Seeded {
            entries: Vec::new(),
            opened: false,
        },
        "the empty registry seeds no session"
    );
    assert_eq!(
        operations.wait().await,
        FeedWake::Registered {
            entry: view(1),
            opened: true,
        },
        "the first registration opens the session"
    );
}

// ==== THE OPERATION SUMMARY DIALOG'S PINS ====

use super::Outcome;
use super::Summary;
use crate::cli::glyphs::Glyphs;
use crate::entity::State;
use crate::tui::progress;
use crate::wire::ProcessSummary;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

/// A summary fixture: one process, its state, its dep edges —
/// the rows' world.
fn proc(name: &str, state: State, deps: &[&str]) -> ProcessSummary {
    ProcessSummary {
        name: crate::entity::ProcessName::new(name),
        state,
        health: crate::entity::Health::None,
        geometry: crate::wire::ScreenGeometry {
            rows: 24,
            cols: 80,
            scrollback: 1000,
        },
        pid: None,
        uptime_ms: None,
        restarts: 0,
        last_death: None,
        pinned: false,
        active_preset: None,
        default_pin_preset: crate::entity::PresetName::new("default"),
        default_dep_preset: crate::entity::PresetName::new("default"),
        presets: vec![crate::entity::PresetName::new("default")],
        depends_on: deps
            .iter()
            .map(|dep| crate::entity::ProcessName::new(*dep))
            .collect(),
        cwd: None,
    }
}

/// The summary painted whole onto a test glass — the screen text
/// row by row, the pins' reading.
fn paint(summary: &mut Summary, summaries: &[ProcessSummary], tick: usize) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| summary.render(frame, frame.area(), summaries, &Glyphs::ASCII, tick))
        .expect("the summary paints");
    let screen = frame.buffer;
    (0..24usize)
        .map(|y| {
            (0..80usize)
                .map(|x| screen[(x as u16, y as u16)].symbol())
                .collect::<String>()
        })
        .collect()
}

/// THE SEED: one live section per entry — the id, the verb word
/// (the local dialog's own words), the affected set — and the
/// EMPTY seed builds none (the refusal never reaches the glass).
#[test]
fn the_seed_builds_one_live_section_per_entry() {
    let summary = Summary::seed(
        &[entry(1, "restart", &["api"]), entry(2, "pin", &["api"])],
        &Glyphs::ASCII,
    );
    assert_eq!(summary.sections.len(), 2, "one section per operation");
    assert_eq!(summary.sections[0].id, 1);
    assert_eq!(summary.sections[0].verb, "restart");
    assert_eq!(summary.sections[0].targets.len(), 1);
    assert_eq!(summary.sections[1].verb, "pin", "the local dialog's word");
    assert!(
        summary.sections.iter().all(|section| section.is_live()),
        "a seeded section is live"
    );
    assert!(
        Summary::seed(&[], &Glyphs::ASCII).sections.is_empty(),
        "the empty registry seeds no sections"
    );
}

/// THE HEADING LAW: the section's glyph rides first — the plain
/// cycle's stroke for the world tick in the face's CYAN (the
/// unification law: the plain face spins colored like every
/// face), the verb and the affected set bare beside it — and the
/// glyph TURNS with the tick (the same cadence).
#[test]
fn the_heading_speaks_the_glyph_and_the_verb() {
    let summary = Summary::seed(&[entry(1, "restart", &["api", "web"])], &Glyphs::ASCII);
    let section = &summary.sections[0];

    let heading = section.heading(0);
    assert_eq!(
        heading.spans[0].content,
        crate::cli::throb::glyph(crate::cli::throb::CYCLE, 0),
        "the face's first stroke at tick 0"
    );
    assert_eq!(
        heading.spans[0].style.fg,
        Some(ratatui::style::Color::Cyan),
        "pending is CYAN, the plain face included"
    );
    assert_eq!(
        heading.spans[1].content, " restart · api, web ",
        "the verb and the affected set, the local dialog's own words"
    );

    let turned = section.heading(1);
    assert_eq!(
        turned.spans[0].content,
        crate::cli::throb::glyph(crate::cli::throb::CYCLE, 1),
        "the glyph turns by the world's shared tick"
    );
}

/// THE CONCLUSION WEARS THE TERMINAL: the section keeps the
/// verdict's terminal glyph from the stroke on — success GREEN,
/// failure RED, a later world tick moving nothing — and a
/// conclusion for an id the dialog never met is a no-op.
#[test]
fn the_conclusion_wears_the_terminal_glyph() {
    let mut summary = Summary::seed(&[entry(1, "restart", &["api"])], &Glyphs::ASCII);
    summary.freeze(1, Outcome::Succeeded);

    let landed = summary.sections[0].heading(9);
    assert_eq!(
        landed.spans[0].content, "\u{2714}",
        "the success terminal swapped in"
    );
    assert_eq!(
        landed.spans[0].style.fg,
        Some(ratatui::style::Color::Green),
        "success is GREEN"
    );
    assert!(
        !summary.sections[0].is_live(),
        "the landed section no longer animates"
    );

    // An unmet id's conclusion freezes nothing — the verdict
    // stays success, the glyph stays the check.
    summary.freeze(99, Outcome::Failed);
    let landed = summary.sections[0].heading(9);
    assert_eq!(
        landed.spans[0].content, "\u{2714}",
        "the unmet id's conclusion freezes nothing"
    );
    assert_eq!(
        landed.spans[0].style.fg,
        Some(ratatui::style::Color::Green),
        "and the color stays GREEN"
    );

    // A failure wears the same face's failure terminal, RED —
    // the glyph swapped in place, whatever the tick.
    let mut failed_summary = Summary::seed(&[entry(2, "restart", &["web"])], &Glyphs::ASCII);
    failed_summary.freeze(2, Outcome::Failed);
    let failed = failed_summary.sections[0].heading(41);
    assert_eq!(failed.spans[0].content, "\u{10102}", "the failure terminal");
    assert_eq!(
        failed.spans[0].style.fg,
        Some(ratatui::style::Color::Red),
        "failure is RED"
    );
}

/// THE SEPARATOR: exactly one rule-fill line between two
/// adjacent sections — never before the first, never after the
/// last — and none over a single section. Each operation reads
/// as one distinct block; two adjacent operations never blur.
#[test]
fn the_separator_splits_adjacent_sections_and_nothing_else() {
    let world = [
        proc("api", State::Alive, &[]),
        proc("web", State::Alive, &[]),
    ];
    let mut summary = Summary::seed(
        &[entry(1, "restart", &["api"]), entry(2, "restart", &["web"])],
        &Glyphs::ASCII,
    );
    let screen = paint(&mut summary, &world, 0);

    let filled: Vec<usize> = screen
        .iter()
        .enumerate()
        .filter(|(_, row)| row.contains("════"))
        .map(|(y, _)| y)
        .collect();
    assert_eq!(filled.len(), 1, "exactly one separator line: {screen:?}");

    // The separator sits BETWEEN the headings — the api heading
    // above it, the web heading below.
    let api_row = screen
        .iter()
        .position(|row| row.contains(" restart · api "))
        .expect("the api section's heading");
    let web_row = screen
        .iter()
        .position(|row| row.contains(" restart · web "))
        .expect("the web section's heading");
    assert!(
        api_row < filled[0] && filled[0] < web_row,
        "the separator splits the blocks: api at {api_row}, rule at {}, web at {web_row}",
        filled[0]
    );

    // A single section carries no separator at all.
    let mut alone = Summary::seed(&[entry(1, "restart", &["api"])], &Glyphs::ASCII);
    let screen = paint(&mut alone, &world, 0);
    assert!(
        screen.iter().all(|row| !row.contains("════")),
        "one section, no rule between"
    );
}

/// THE ROWS ARE THE PROGRESS DIALOG'S OWN TREE: a section's body
/// is the dialog's own composer — roots = the affected set, the
/// closure nested from the snapshot's dep edges (dep edges among
/// the affected set render the hierarchy; a cast that is only
/// roots stays flat, the familiar shape law) — so a foreign
/// operation renders exactly as the local one.
#[test]
fn the_rows_are_the_progress_dialogs_own_tree() {
    let world = [
        proc("api", State::Alive, &["db"]),
        proc("db", State::Idle, &[]),
    ];
    // The affected set carries BOTH names — the dep edge among
    // them renders the hierarchy (the tree shape).
    let mut summary = Summary::seed(&[entry(1, "restart", &["api", "db"])], &Glyphs::ASCII);
    let screen = paint(&mut summary, &world, 0);

    // The root row speaks the summary_row vocabulary; the dep
    // nests INDENTED beneath it.
    let api_row = screen
        .iter()
        .find(|row| row.contains("api · alive"))
        .expect("the root row");
    assert!(api_row.contains("api"), "the root speaks: {api_row:?}");
    let db_row = screen
        .iter()
        .find(|row| row.contains("◌ db · idle"))
        .expect("the nested dep row");
    assert!(
        db_row.contains("  ◌ db · idle"),
        "the closure nests: {db_row:?}"
    );

    // And the body IS the dialog's composer, line for line.
    let roots = &[
        crate::entity::ProcessName::new("api"),
        crate::entity::ProcessName::new("db"),
    ];
    let expected = progress::rows(
        &world,
        roots,
        progress::shape_for("restart", &world, roots),
        &progress::Face {
            glyphs: &Glyphs::ASCII,
            throb: 0,
        },
    );
    let expected_words: Vec<String> = expected
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        })
        .collect();
    for word in &expected_words {
        assert!(
            screen.iter().any(|row| row.contains(word.as_str())),
            "the dialog's own row rides the glass: {word:?}"
        );
    }

    // A cast that is only roots stays FLAT — the familiar shape
    // law: the restarted rite's single name renders no deps.
    let mut flat = Summary::seed(&[entry(2, "restart", &["web"])], &Glyphs::ASCII);
    let wide = [
        proc("api", State::Alive, &["db"]),
        proc("db", State::Idle, &[]),
        proc("web", State::Alive, &[]),
    ];
    let screen = paint(&mut flat, &wide, 0);
    assert!(
        screen.iter().all(|row| !row.contains("db")),
        "the bystander dep is never cast"
    );
}

/// A REGISTRATION GROWS THE GLASS: the appended section arrives
/// live, its own face rolled — sections appear as operations
/// register.
#[test]
fn append_grows_the_glass_with_a_fresh_live_section() {
    let mut summary = Summary::seed(&[entry(1, "restart", &["api"])], &Glyphs::ASCII);
    summary.append(&entry(2, "restart", &["web"]), &Glyphs::ASCII);
    assert_eq!(summary.sections.len(), 2);
    assert_eq!(summary.sections[1].id, 2);
    assert!(summary.sections[1].is_live(), "the arrival is live");
}
