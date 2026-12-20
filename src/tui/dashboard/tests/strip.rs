//! The strip's warning tenant: the resize-lock contest's walked
//! chunk — the page gate, the WARN voice, the window's own clamp,
//! and the labels' click targets standing untouched beside it.

use ratatui::layout::Rect;
use ratatui::style::Modifier;
use unicode_width::UnicodeWidthStr;

use crate::entity::ProcessName;
use crate::tui::note::Note;

use super::Tab;
use super::strip;
use super::strip_note_window;
use super::strip_warning;

fn row(width: u16) -> Rect {
    Rect {
        x: 0,
        y: 0,
        width,
        height: 1,
    }
}

fn hermit() -> ProcessName {
    ProcessName::new("hermit")
}

/// A standing warning at the head breath — the arrival's face, the
/// fixture every pin below walks.
fn fresh_warning() -> Note {
    Note::new(strip_warning(&hermit()), tokio::time::Instant::now())
}

/// THE CONTESTED MONITOR STRIP: the labels stand first, then the
/// seam, then the walked chunk wearing the warning yellow — the
/// warning after the label, the label's own style untouched (the
/// active bold stays on the label only). At the head breath the
/// chunk is the sentence's opening, clamped to the row's free
/// window ([`strip_note_window`]).
#[test]
fn the_contested_monitor_strip_walks_its_warning() {
    let chosen = Some(&hermit());
    let note = fresh_warning();
    let (spans, _) = strip(Tab::Monitor, chosen, Some(&note), row(100));
    let text: Vec<String> = spans.iter().map(|span| span.to_string()).collect();
    assert!(
        text.join("")
            .starts_with(" NECROPROC  [1] dashboard · [2] monitor: hermit"),
        "the labels lead, byte-for-byte as ever: {:?}",
        text.join("")
    );

    // THE TAIL SPAN: after the labels and their two-cell seam, the
    // sentence's head — window-clamped — in the WARN yellow.
    let tail = spans.last().expect("the warning rides last");
    let window = strip_note_window(100, chosen);
    let expected: String = strip_warning(&hermit()).chars().take(window).collect();
    assert_eq!(tail.to_string(), expected, "the head breath's chunk");
    assert_eq!(
        tail.style.fg,
        Some(crate::tui::theme::warn()),
        "the warning yellow — the log line's WARN severity voice"
    );
    assert!(
        !tail.style.add_modifier.contains(Modifier::BOLD),
        "the bold stays on the label only"
    );

    // THE WALK: three steps past the head breath — the chunk reads
    // from the sentence's third char on (the machine's own scroll;
    // the strip only ever reads the current seat).
    let mut note = fresh_warning();
    note.advance(window, tokio::time::Instant::now());
    note.advance(window, tokio::time::Instant::now());
    note.advance(window, tokio::time::Instant::now());
    let (spans, _) = strip(Tab::Monitor, chosen, Some(&note), row(100));
    let walked = spans.last().expect("the warning rides last");
    let expected: String = strip_warning(&hermit())
        .chars()
        .skip(2)
        .take(window)
        .collect();
    assert_eq!(walked.to_string(), expected, "the walk where it stands");
}

/// THE PAGE GATE: the same standing note, the DASHBOARD active — the
/// row keeps today's plain labels whole (the warning speaks on the
/// monitor page only); the walk itself continues behind the scenes,
/// the gate being the display's, not the walker's.
#[test]
fn the_dashboard_strip_keeps_its_plain_labels_while_contested() {
    let chosen = Some(&hermit());
    let plain = strip(Tab::Dashboard, chosen, None, row(100));
    let gated = strip(Tab::Dashboard, chosen, Some(&fresh_warning()), row(100));
    assert_eq!(
        gated.0.len(),
        plain.0.len(),
        "the gate drops the tail whole — no seam, no chunk"
    );
    let gated_text: String = gated.0.iter().map(|span| span.to_string()).collect();
    let plain_text: String = plain.0.iter().map(|span| span.to_string()).collect();
    assert_eq!(gated_text, plain_text, "the row byte-identical to today's");
    assert!(
        !gated_text.contains("Warning"),
        "the contest's sentence nowhere on the row"
    );
}

/// THE ADVANCE GATE AT THE STRIP: a row wide enough that the whole
/// sentence fits the free window speaks it STATIC — the full prose,
/// no seam loss, no walk owed; a narrow row reads only the head
/// breath's clamp; a rowless window (the labels alone overrun the
/// row) speaks no tail at all.
#[test]
fn the_windows_gate_decides_static_clamped_and_silent() {
    let chosen = Some(&hermit());
    let warning = strip_warning(&hermit());

    // The wide row: the window out-measures the sentence — static.
    let note = fresh_warning();
    let (spans, _) = strip(Tab::Monitor, chosen, Some(&note), row(240));
    let tail = spans.last().expect("the warning rides last");
    assert_eq!(
        tail.to_string(),
        warning,
        "the full prose, unwalked, in one span"
    );

    // The narrow row: the head clamp — exactly the window's cells.
    let note = fresh_warning();
    let window = strip_note_window(100, chosen);
    assert!(window < warning.width(), "the sentence out-measures it");
    let (spans, _) = strip(Tab::Monitor, chosen, Some(&note), row(100));
    let tail = spans.last().expect("the warning rides last");
    let expected: String = warning.chars().take(window).collect();
    assert_eq!(tail.to_string(), expected, "the head breath's clamp");

    // The windowless row: zero free cells — no seam, no tail span.
    let note = fresh_warning();
    let (spans, _) = strip(Tab::Monitor, chosen, Some(&note), row(24));
    let text: String = spans.iter().map(|span| span.to_string()).collect();
    assert!(
        !text.contains("Warning"),
        "the labels alone overrun the row — the tail stays silent"
    );
}

/// THE CLICK TARGETS: one rect per label, exactly the cells the
/// label spends — the warning tail display-only, inert to the
/// mouse; a standing note never adds, moves, or widens a target.
#[test]
fn the_click_targets_stay_the_labels_cells() {
    let chosen = Some(&hermit());
    let plain = strip(Tab::Monitor, chosen, None, row(100));
    let contested = strip(Tab::Monitor, chosen, Some(&fresh_warning()), row(100));
    assert_eq!(
        contested.1, plain.1,
        "the hits byte-identical with the warning standing"
    );
    assert_eq!(contested.1.len(), 4, "one click rect per label");
}
