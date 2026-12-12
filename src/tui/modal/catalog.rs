//! The keybind catalog — the `?` glass's static truth: every keybind
//! and its action, grouped by surface, one listing per full window
//! page. THE LISTING IS THE LAW: the catalog deliberately does NOT
//! derive from the live hint machinery — the canonical list is
//! unconditional (`R revive` always, `p pin/unpin` the slash-joined
//! form), the footers keep their state gates and yield order. The
//! rows speak the hint template's own face ([`crate::tui::hint::leg`]
//! unhovered) — the key white, the action dim — and the page shares
//! ONE key column: every key left-aligned in the column the page's
//! widest key opens, the actions (and the separators' headers, at the
//! render) meeting at the column's shared edge. Pure and static, so
//! the words stay pinned byte-for-byte.

use ratatui::text::Line;

use crate::tui::driver::Tab;

/// One surface's block: the header the separator flanks, the page's
/// key column (the actions' and headers' shared left edge), and the
/// rows `key<pad> action` in the hint template's face.
pub(in crate::tui) struct Section {
    pub(in crate::tui) header: &'static str,
    pub(in crate::tui) keycol: usize,
    pub(in crate::tui) rows: Vec<Line<'static>>,
}

/// One catalog row: `<key><pad> <action>` — the key white with its
/// column padding riding the same span, the action dim behind it
/// (the joining space rides the action's span, [`crate::tui::hint::leg`]'s
/// own shape), the unhovered hint leg's exact face.
fn row(key: &str, action: &str, keycol: usize) -> Line<'static> {
    let pad = keycol.saturating_sub(unicode_width::UnicodeWidthStr::width(key));
    Line::from(crate::tui::hint::leg(
        &format!("{key}{}", " ".repeat(pad)),
        action,
        false,
    ))
}

/// One page: its sections under ONE key column — the page's widest
/// key measures the column, every key left-aligned inside it, so the
/// actions meet at one shared edge the page's separators indent to
/// ([`super::render::render_hints`]'s own arithmetic).
fn page(sections: &[(&'static str, &[(&'static str, &'static str)])]) -> Vec<Section> {
    let keycol = sections
        .iter()
        .flat_map(|(_, legs)| legs.iter().copied())
        .map(|(key, _)| unicode_width::UnicodeWidthStr::width(key))
        .max()
        .unwrap_or(0);
    sections
        .iter()
        .map(|(header, legs)| Section {
            header,
            keycol,
            rows: legs
                .iter()
                .map(|(key, action)| row(key, action, keycol))
                .collect(),
        })
        .collect()
}

/// The page's catalog: the dashboard speaks its navigation, the
/// category sidebar, the tree, and the table; the monitor speaks its
/// page and the output pane. The groupings and the words are
/// user-settled — a revision revises this one function and its pins.
pub(super) fn for_page(tab: Tab) -> Vec<Section> {
    match tab {
        Tab::Dashboard => page(&[
            (
                "Dashboard",
                &[
                    ("q", "quit"),
                    ("tab/←/→", "focus"),
                    ("R", "revive"),
                    ("D", "debug"),
                    ("s", "shutdown"),
                    ("c", "rescan"),
                    ("?", "hint"),
                ],
            ),
            (
                "Categories",
                &[("↑/↓", "select"), ("p", "pin"), ("P", "unpin")],
            ),
            ("Tree", &[("↑/↓", "scroll")]),
            (
                "Table",
                &[
                    ("↑/↓", "select"),
                    ("enter", "menu"),
                    ("p", "pin/unpin"),
                    ("r", "restart"),
                    ("space", "presets"),
                ],
            ),
        ]),
        Tab::Monitor => page(&[
            (
                "Monitor",
                &[
                    ("q", "quit"),
                    ("tab", "procs"),
                    ("R", "revive"),
                    ("z", "freeze"),
                    ("D", "debug"),
                    ("s", "shutdown"),
                    ("c", "rescan"),
                    ("g", "category"),
                    ("?", "hint"),
                ],
            ),
            (
                "Output",
                &[
                    ("space", "presets"),
                    ("p", "pin/unpin"),
                    ("r", "restart"),
                    ("↑/↓", "scroll"),
                    ("G", "tail"),
                ],
            ),
        ]),
    }
}
